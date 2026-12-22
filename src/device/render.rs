//! Draws the device on its table: shadow, studio light, glow, tone.

use crate::design;
use bytemuck::{Pod, Zeroable};
use glam::camera::rh::{proj::directx, view::look_at_mat4};
use glam::{Mat4, Vec3, Vec4};
use wgpu::util::DeviceExt;

use super::camera::Pose;
use super::model::{Draw, Model, Vertex};

pub const SCREEN: (u32, u32) = (1270, 600);
const HDR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const TABLE: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;
const TABLE_SIZE: u32 = 4096;
const SAMPLES: u32 = 4;
const SHADOW_SIZE: u32 = 2048;
const BLOOM_LEVELS: u32 = 5;
/// The smallest share of the window's width and height a moving view is drawn at, when the
/// graphics card can't keep up at full size.
pub const SMALLEST: f32 = 0.5;
/// How many pictures a still view is refined over: each one a fraction of a pixel aside, its soft
/// shadow sampled afresh, all of them averaged, so fine detail stops shimmering.
pub const REFINE: u32 = 16;
static SIGNATURE: &[u8] = include_bytes!("../../assets/device/signature.png");

/// One part of the device as it is right now.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct PartState {
    pub world: Mat4,
    /// Colour and strength of its light.
    pub glow: Vec4,
    /// For a knob's ring: centre x and z, share lit, sweep in radians (0 for anything else).
    pub ring: Vec4,
    /// An LED's lens on the part, in the part's own frame: centre x and z, half width and depth.
    /// On a cap holding an LED it is that LED's, and `glow` is the light it spills into the cap.
    pub lamp: Vec4,
    /// What the part is made of beyond its material: a [`Finish`] as a number; then, on a cap
    /// holding an LED, how hard that LED is flashing from a hit (0 at rest, up to 2); then, on a
    /// pad, the middle of its top in its own frame, x and z, where fingers have worn it.
    pub finish: Vec4,
}

/// How a part's surface is drawn, beyond its material.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Finish {
    Plain = 0,
    /// A silicone pad: soft, translucent, with a velvet sheen.
    Silicone = 1,
    /// A hard moulded key, knob or fader cap, with a fine texture.
    Moulded = 2,
    /// An LED's smoked lens.
    Lens = 3,
}

impl Finish {
    pub fn code(self) -> Vec4 {
        Vec4::new(self as u8 as f32, 0.0, 0.0, 0.0)
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Softbox {
    centre: Vec4,
    right: Vec4,
    up: Vec4,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Scene {
    view: Mat4,
    light: Mat4,
    eye: Vec4,
    sun: Vec4,
    device: Mat4,
    half_size: Vec4,
    boxes: [Softbox; 4],
    soft: [Vec4; 3],
}

/// The studio: big soft lamps round the device. Position, half width and height, brightness.
const LAMPS: [([f32; 3], f32, f32, f32); 4] = [
    ([-0.45, 1.35, -0.95], 0.85, 0.5, 4.4),
    ([-1.6, 0.7, 0.2], 0.175, 0.8, 2.4),
    ([1.6, 0.5, -0.4], 0.15, 0.6, 1.4),
    ([0.0, 0.25, 1.6], 1.5, 0.3, 1.6),
];
const SUN: Vec3 = Vec3::new(-0.5, 0.3, -0.36);

/// The images that depend on the window's size.
struct Targets {
    size: (u32, u32),
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    flat: wgpu::TextureView,
    /// The pictures of a still view, averaged.
    history: wgpu::TextureView,
    keep: wgpu::BindGroup,
    bloom: Vec<wgpu::TextureView>,
    shrink: Vec<wgpu::BindGroup>,
    grow: Vec<wgpu::BindGroup>,
    finish: wgpu::BindGroup,
}

pub struct Renderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    draws: Vec<Draw>,
    signature: usize,
    scene: wgpu::Buffer,
    parts: wgpu::Buffer,
    screen: wgpu::Texture,
    shadow_map: wgpu::TextureView,
    sampler: wgpu::Sampler,
    scene_group: wgpu::BindGroup,
    shadow_group: wgpu::BindGroup,
    post_layout: wgpu::BindGroupLayout,
    solid: wgpu::RenderPipeline,
    overlay: wgpu::RenderPipeline,
    table: wgpu::RenderPipeline,
    shadow: wgpu::RenderPipeline,
    shining: wgpu::RenderPipeline,
    shrink: wgpu::RenderPipeline,
    grow: wgpu::RenderPipeline,
    finish: wgpu::RenderPipeline,
    keep: wgpu::RenderPipeline,
    /// How many pictures in a row have shown the same thing, and what that was.
    still: u32,
    last: Vec<u8>,
    /// A new picture on the device's screen since the last one was drawn.
    new_screen: bool,
    /// Whether the last picture moved, and was drawn smaller for it.
    moved: bool,
    quick: bool,
    /// The share of the window's width and height a moving view is drawn at.
    scale: f32,
    /// What the shadow map was last drawn from: the sun's view and every part's place.
    shadowed: Vec<u8>,
    /// The full-window screen, drawn instead of the device while it is open.
    panel_pipeline: wgpu::RenderPipeline,
    panel: Option<((u32, u32), wgpu::Texture, wgpu::BindGroup)>,
    targets: Option<Targets>,
    /// The same, at `scale`, for moving views.
    quick_targets: Option<Targets>,
    boxes: [Softbox; 4],
    soft: [Vec4; 3],
}

/// Where the device is, for its shadow and its shade on the table.
pub struct Placement {
    pub world: Mat4,
    pub centre: Vec3,
    pub size: Vec3,
    /// 0 on the table, 1 fully lifted.
    pub lifted: f32,
}

impl Renderer {
    pub fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        output: wgpu::TextureFormat,
        model: &Model,
    ) -> Self {
        let filled = |label, contents: &[u8], usage| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let vertices = filled(
            "vertices",
            bytemuck::cast_slice(&model.vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let indices = filled(
            "indices",
            bytemuck::cast_slice(&model.indices),
            wgpu::BufferUsages::INDEX,
        );
        let materials = filled(
            "materials",
            bytemuck::cast_slice(&model.materials),
            wgpu::BufferUsages::STORAGE,
        );
        let empty = |label, size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let scene = empty("scene", size_of::<Scene>(), wgpu::BufferUsages::UNIFORM);
        let parts = empty(
            "parts",
            size_of::<PartState>() * model.parts.len(),
            wgpu::BufferUsages::STORAGE,
        );
        let screen = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("screen"),
            size: extent(SCREEN),
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let signature = signature(&device, &queue);
        let (table_texture, levels) = table_texture(&device);
        let shadow_map = target(&device, (SHADOW_SIZE, SHADOW_SIZE), DEPTH, 1, 1);
        let shadow_map = shadow_map.create_view(&Default::default());
        let linear = wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        };
        let sampler = device.create_sampler(&linear);
        let compare = device.create_sampler(&wgpu::SamplerDescriptor {
            compare: Some(wgpu::CompareFunction::LessEqual),
            anisotropy_clamp: 1,
            ..linear
        });

        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let storage = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let uniform = wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let image = |sample_type| wgpu::BindingType::Texture {
            sample_type,
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let color = image(wgpu::TextureSampleType::Float { filterable: true });
        let filter = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let layout = |types: &[wgpu::BindingType]| {
            let entries: Vec<_> = types
                .iter()
                .enumerate()
                .map(|(binding, ty)| wgpu::BindGroupLayoutEntry {
                    binding: binding as u32,
                    visibility: both,
                    ty: *ty,
                    count: None,
                })
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &entries,
            })
        };
        let scene_layout = layout(&[
            uniform, storage, storage, filter, color, color, color, filter,
        ]);
        let shadow_layout = layout(&[
            image(wgpu::TextureSampleType::Depth),
            wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
        ]);
        let post_layout = layout(&[color, color, filter]);
        let scene_group = bind(
            &device,
            &scene_layout,
            &[
                scene.as_entire_binding(),
                parts.as_entire_binding(),
                materials.as_entire_binding(),
                wgpu::BindingResource::Sampler(&sampler),
                wgpu::BindingResource::TextureView(&screen.create_view(&Default::default())),
                wgpu::BindingResource::TextureView(&signature),
                wgpu::BindingResource::TextureView(&table_texture.create_view(&Default::default())),
                wgpu::BindingResource::Sampler(&device.create_sampler(&wgpu::SamplerDescriptor {
                    address_mode_u: wgpu::AddressMode::MirrorRepeat,
                    address_mode_v: wgpu::AddressMode::MirrorRepeat,
                    ..linear
                })),
            ],
        );
        let shadow_group = bind(
            &device,
            &shadow_layout,
            &[
                wgpu::BindingResource::TextureView(&shadow_map),
                wgpu::BindingResource::Sampler(&compare),
            ],
        );

        let lit = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader.wgsl"),
            source: wgpu::ShaderSource::Wgsl(lit_source().into()),
        });
        let post = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post.wgsl"),
            source: wgpu::ShaderSource::Wgsl(post_source().into()),
        });
        let pipeline = |spec: Spec| {
            let groups: Vec<_> = spec.groups.iter().map(|group| Some(*group)).collect();
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &groups,
                immediate_size: 0,
            });
            let buffers = [Some(wgpu::VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32],
            })];
            let targets: Vec<_> = spec
                .targets
                .iter()
                .map(|(format, blend)| {
                    Some(wgpu::ColorTargetState {
                        format: *format,
                        blend: *blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })
                })
                .collect();
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(spec.vertex),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: spec.module,
                    entry_point: Some(spec.vertex),
                    compilation_options: Default::default(),
                    buffers: if spec.mesh { &buffers } else { &[] },
                },
                primitive: wgpu::PrimitiveState {
                    topology: spec.topology,
                    ..Default::default()
                },
                depth_stencil: spec.depth.map(|(write, constant)| wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(write),
                    depth_compare: Some(wgpu::CompareFunction::LessEqual),
                    stencil: Default::default(),
                    bias: wgpu::DepthBiasState {
                        constant,
                        slope_scale: constant as f32,
                        clamp: 0.0,
                    },
                }),
                multisample: wgpu::MultisampleState {
                    count: spec.samples,
                    ..Default::default()
                },
                fragment: spec.fragment.map(|entry| wgpu::FragmentState {
                    module: spec.module,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let surface = Spec {
            module: &lit,
            vertex: "device_vertex",
            fragment: Some("device_fragment"),
            groups: &[&scene_layout, &shadow_layout],
            targets: &[(HDR, None)],
            mesh: true,
            topology: wgpu::PrimitiveTopology::TriangleList,
            depth: Some((true, 0)),
            samples: SAMPLES,
        };
        let solid = pipeline(surface);
        let overlay = pipeline(Spec {
            targets: &[(
                HDR,
                Some(wgpu::BlendState {
                    color: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::SrcAlpha,
                        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                        operation: wgpu::BlendOperation::Add,
                    },
                    alpha: wgpu::BlendComponent {
                        src_factor: wgpu::BlendFactor::Zero,
                        dst_factor: wgpu::BlendFactor::Zero,
                        operation: wgpu::BlendOperation::Add,
                    },
                }),
            )],
            depth: Some((false, -2)),
            ..surface
        });
        let table = pipeline(Spec {
            vertex: "table_vertex",
            fragment: Some("table_fragment"),
            mesh: false,
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..surface
        });
        let shadow = pipeline(Spec {
            vertex: "shadow_vertex",
            fragment: None,
            groups: &[&scene_layout],
            targets: &[],
            samples: 1,
            ..surface
        });
        let page = Spec {
            module: &post,
            vertex: "page",
            fragment: Some("shrink"),
            groups: &[&post_layout],
            targets: &[(HDR, None)],
            mesh: false,
            depth: None,
            samples: 1,
            ..surface
        };
        let add = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::One,
            operation: wgpu::BlendOperation::Add,
        };
        let shining = pipeline(Spec {
            fragment: Some("shining"),
            ..page
        });
        let shrink = pipeline(page);
        paint_table(
            &device,
            &queue,
            (&table_texture, levels),
            &pipeline(Spec {
                module: &lit,
                vertex: "paint_vertex",
                fragment: Some("table_paint"),
                groups: &[],
                targets: &[(TABLE, None)],
                ..page
            }),
            &pipeline(Spec {
                targets: &[(TABLE, None)],
                ..page
            }),
            |view| {
                bind(
                    &device,
                    &post_layout,
                    &[
                        wgpu::BindingResource::TextureView(view),
                        wgpu::BindingResource::TextureView(view),
                        wgpu::BindingResource::Sampler(&sampler),
                    ],
                )
            },
        );
        let grow = pipeline(Spec {
            fragment: Some("grow"),
            targets: &[(
                HDR,
                Some(wgpu::BlendState {
                    color: add,
                    alpha: add,
                }),
            )],
            ..page
        });
        let finish = pipeline(Spec {
            fragment: Some("finish"),
            targets: &[(output, None)],
            ..page
        });
        let mix = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Constant,
            dst_factor: wgpu::BlendFactor::OneMinusConstant,
            operation: wgpu::BlendOperation::Add,
        };
        let keep = pipeline(Spec {
            fragment: Some("keep"),
            targets: &[(
                HDR,
                Some(wgpu::BlendState {
                    color: mix,
                    alpha: mix,
                }),
            )],
            ..page
        });
        let panel_pipeline = pipeline(Spec {
            fragment: Some("panel"),
            targets: &[(output, None)],
            ..page
        });
        let boxes = softboxes();
        let draws: Vec<Draw> = model.draws.clone();
        let signature = draws
            .iter()
            .position(|draw| model.materials[draw.material as usize].kind == 2.0)
            .unwrap_or(draws.len());
        Self {
            vertices,
            indices,
            draws,
            signature,
            scene,
            parts,
            screen,
            shadow_map,
            sampler,
            scene_group,
            shadow_group,
            post_layout,
            solid,
            overlay,
            table,
            shadow,
            shining,
            shrink,
            grow,
            finish,
            keep,
            still: 0,
            last: Vec::new(),
            new_screen: false,
            moved: false,
            quick: false,
            scale: 1.0,
            shadowed: Vec::new(),
            panel_pipeline,
            panel: None,
            targets: None,
            quick_targets: None,
            soft: soft(&boxes),
            boxes,
            device,
            queue,
        }
    }

    /// Shows a new picture on the device's screen, as straight RGBA.
    pub fn show(&mut self, pixels: &[u8]) {
        upload(&self.queue, &self.screen, 0, SCREEN, pixels);
        self.new_screen = true;
    }

    /// Whether the last picture showed the device or the camera moving.
    pub fn moved(&self) -> bool {
        self.moved
    }

    /// Draws moving views at `scale` of the window's width and height: smaller when the
    /// graphics card can't keep up, so movement stays smooth. Still views are always refined
    /// at full size.
    pub fn set_scale(&mut self, scale: f32) {
        self.scale = scale.clamp(SMALLEST, 1.0);
    }

    /// Whether the last picture was of a still view that further pictures would still refine.
    pub fn refining(&self) -> bool {
        self.still < REFINE && !self.last.is_empty()
    }

    /// Shows a new full-window screen, as straight RGBA the size of the window.
    pub fn show_panel(&mut self, size: (u32, u32), pixels: &[u8]) {
        if self.panel.as_ref().is_none_or(|(had, ..)| *had != size) {
            let texture = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("panel"),
                size: extent(size),
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            let view = texture.create_view(&Default::default());
            let group = bind(
                &self.device,
                &self.post_layout,
                &[
                    wgpu::BindingResource::TextureView(&view),
                    wgpu::BindingResource::TextureView(&view),
                    wgpu::BindingResource::Sampler(&self.sampler),
                ],
            );
            self.panel = Some((size, texture, group));
        }
        if let Some((_, texture, _)) = &self.panel {
            upload(&self.queue, texture, 0, size, pixels);
        }
    }

    /// Draws the full-window screen shown last.
    pub fn draw_panel(&self, output: &wgpu::TextureView) {
        let Some((_, _, group)) = &self.panel else {
            return;
        };
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = pass(&mut encoder, &[(output, None, true)], None);
            pass.set_pipeline(&self.panel_pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        }
        self.queue.submit([encoder.finish()]);
    }

    pub fn draw(
        &mut self,
        output: &wgpu::TextureView,
        size: (u32, u32),
        pose: &Pose,
        place: &Placement,
        parts: &[PartState],
    ) {
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        let view = pose.matrix(aspect);
        let mut seen = bytemuck::bytes_of(&view).to_vec();
        seen.extend_from_slice(bytemuck::cast_slice(parts));
        seen.extend_from_slice(bytemuck::bytes_of(&place.world));
        self.moved = seen != self.last;
        let quick = self.moved && self.scale < 1.0;
        // Moved, a new screen, or the first full-size picture after small ones: start afresh.
        if self.moved || self.new_screen || self.quick {
            self.still = 0;
        } else {
            self.still = (self.still + 1).min(REFINE);
        }
        self.last = seen;
        self.new_screen = false;
        self.quick = quick;
        let drawn = if quick {
            let shrunk = |length: u32| ((length as f32 * self.scale).round() as u32).max(1);
            (shrunk(size.0), shrunk(size.1))
        } else {
            size
        };
        let slot = if quick {
            &self.quick_targets
        } else {
            &self.targets
        };
        if slot.as_ref().is_none_or(|targets| targets.size != drawn) {
            let made = Some(self.targets_for(drawn));
            if quick {
                self.quick_targets = made;
            } else {
                self.targets = made;
            }
        }
        // Each refining picture a fraction of a pixel aside, spread evenly over the pixel.
        let aside = if self.still == 0 {
            Vec3::ZERO
        } else {
            Vec3::new(
                (halton(self.still, 2) - 0.5) * 2.0 / drawn.0 as f32,
                (halton(self.still, 3) - 0.5) * 2.0 / drawn.1.max(1) as f32,
                0.0,
            )
        };
        let targets = if quick {
            &self.quick_targets
        } else {
            &self.targets
        };
        let Some(targets) = targets else { return };
        let reach = 0.2 + 0.08 * place.lifted;
        let middle = place.world.transform_point3(place.centre);
        let light = directx::orthographic(-reach, reach, -reach, reach, 0.1, 1.4)
            * look_at_mat4(middle + SUN, middle, Vec3::Y);
        let scene = Scene {
            view: Mat4::from_translation(aside) * view,
            light,
            // w: which refining picture this is, so each samples the soft shadow afresh.
            eye: pose.eye.extend(self.still as f32),
            sun: SUN.normalize().extend(design::number("studio.keyLight")),
            device: Mat4::from_translation(-place.centre) * place.world.inverse(),
            half_size: (place.size / 2.0).extend((4.0 + 10.0 * place.lifted) / SHADOW_SIZE as f32),
            boxes: self.boxes,
            soft: self.soft,
        };
        self.queue
            .write_buffer(&self.scene, 0, bytemuck::bytes_of(&scene));
        self.queue
            .write_buffer(&self.parts, 0, bytemuck::cast_slice(parts));

        let mut encoder = self.device.create_command_encoder(&Default::default());
        // The shadows only move when something does: a still view being refined, or a new
        // picture on the screen, keeps the map it has.
        let mut shadowed = bytemuck::bytes_of(&light).to_vec();
        // Only where a part is: a light that changes moves no shadow.
        for part in parts {
            shadowed.extend_from_slice(bytemuck::bytes_of(&part.world));
        }
        if shadowed != self.shadowed {
            self.shadowed = shadowed;
            let mut pass = pass(&mut encoder, &[], Some(&self.shadow_map));
            pass.set_pipeline(&self.shadow);
            pass.set_bind_group(0, &self.scene_group, &[]);
            self.mesh(&mut pass, |index| index != self.signature);
        }
        {
            let color = [(&targets.color, Some(&targets.flat), true)];
            let mut pass = pass(&mut encoder, &color, Some(&targets.depth));
            pass.set_bind_group(0, &self.scene_group, &[]);
            pass.set_bind_group(1, &self.shadow_group, &[]);
            pass.set_pipeline(&self.solid);
            self.mesh(&mut pass, |index| index != self.signature);
            pass.set_pipeline(&self.table);
            pass.draw(0..4, 0..1);
            pass.set_pipeline(&self.overlay);
            self.mesh(&mut pass, |index| index == self.signature);
        }
        {
            // A moving view shows only its latest picture; a still one, the average so far.
            let mut pass = pass(&mut encoder, &[(&targets.history, None, false)], None);
            pass.set_pipeline(&self.keep);
            pass.set_bind_group(0, &targets.keep, &[]);
            pass.set_blend_constant(wgpu::Color {
                r: 1.0 / f64::from(self.still + 1),
                g: 1.0 / f64::from(self.still + 1),
                b: 1.0 / f64::from(self.still + 1),
                a: 1.0 / f64::from(self.still + 1),
            });
            pass.draw(0..3, 0..1);
        }
        let mut page = |pipeline, group, to, clear| {
            let mut pass = pass(&mut encoder, &[(to, None, clear)], None);
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.draw(0..3, 0..1);
        };
        for (level, (group, to)) in targets.shrink.iter().zip(&targets.bloom).enumerate() {
            let pipeline = if level == 0 {
                &self.shining
            } else {
                &self.shrink
            };
            page(pipeline, group, to, true);
        }
        for level in (1..targets.bloom.len()).rev() {
            page(
                &self.grow,
                &targets.grow[level],
                &targets.bloom[level - 1],
                false,
            );
        }
        page(&self.finish, &targets.finish, output, true);
        self.queue.submit([encoder.finish()]);
    }

    fn mesh(&self, pass: &mut wgpu::RenderPass, wanted: impl Fn(usize) -> bool) {
        pass.set_vertex_buffer(0, self.vertices.slice(..));
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint32);
        for (_, draw) in self
            .draws
            .iter()
            .enumerate()
            .filter(|(index, _)| wanted(*index))
        {
            let ids = draw.part << 8 | draw.material;
            pass.draw_indexed(draw.first..draw.first + draw.count, 0, ids..ids + 1);
        }
    }

    fn targets_for(&self, size: (u32, u32)) -> Targets {
        let view = |size, format, samples| {
            target(&self.device, size, format, samples, 1).create_view(&Default::default())
        };
        let flat = view(size, HDR, 1);
        let history = view(size, HDR, 1);
        let bloom: Vec<_> = (1..=BLOOM_LEVELS)
            .map(|level| view(((size.0 >> level).max(1), (size.1 >> level).max(1)), HDR, 1))
            .collect();
        let group = |image: &wgpu::TextureView, glow: &wgpu::TextureView| {
            bind(
                &self.device,
                &self.post_layout,
                &[
                    wgpu::BindingResource::TextureView(image),
                    wgpu::BindingResource::TextureView(glow),
                    wgpu::BindingResource::Sampler(&self.sampler),
                ],
            )
        };
        Targets {
            size,
            color: view(size, HDR, SAMPLES),
            depth: view(size, DEPTH, SAMPLES),
            shrink: std::iter::once(&history)
                .chain(&bloom)
                .map(|from| group(from, from))
                .collect(),
            grow: bloom.iter().map(|from| group(from, from)).collect(),
            finish: group(&history, &bloom[0]),
            keep: group(&flat, &flat),
            flat,
            history,
            bloom,
        }
    }
}

#[derive(Clone, Copy)]
struct Spec<'a> {
    module: &'a wgpu::ShaderModule,
    vertex: &'a str,
    fragment: Option<&'a str>,
    groups: &'a [&'a wgpu::BindGroupLayout],
    targets: &'a [(wgpu::TextureFormat, Option<wgpu::BlendState>)],
    mesh: bool,
    topology: wgpu::PrimitiveTopology,
    /// Whether it writes depth, and how far it is pulled towards the camera.
    depth: Option<(bool, i32)>,
    samples: u32,
}

fn extent((width, height): (u32, u32)) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn target(
    device: &wgpu::Device,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    samples: u32,
    levels: u32,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent(size),
        mip_level_count: levels,
        sample_count: samples,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
        texture_binding_view_dimension: None,
    })
}

fn bind(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(binding, resource)| wgpu::BindGroupEntry {
            binding: binding as u32,
            resource: resource.clone(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

/// Starts a pass onto these images: where to draw, where to resolve, and whether to start clean.
fn pass<'a>(
    encoder: &'a mut wgpu::CommandEncoder,
    colors: &[(&wgpu::TextureView, Option<&wgpu::TextureView>, bool)],
    depth: Option<&wgpu::TextureView>,
) -> wgpu::RenderPass<'a> {
    let colors: Vec<_> = colors
        .iter()
        .map(|(view, resolve, clear)| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: *resolve,
                ops: wgpu::Operations {
                    load: if *clear {
                        wgpu::LoadOp::Clear(wgpu::Color::BLACK)
                    } else {
                        wgpu::LoadOp::Load
                    },
                    store: if resolve.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })
        })
        .collect();
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &colors,
        depth_stencil_attachment: depth.map(|view| wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                // Only the shadow map is read again.
                store: if colors.is_empty() {
                    wgpu::StoreOp::Store
                } else {
                    wgpu::StoreOp::Discard
                },
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    })
}

fn upload(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    level: u32,
    size: (u32, u32),
    pixels: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            mip_level: level,
            ..texture.as_image_copy()
        },
        pixels,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.0 * 4),
            rows_per_image: None,
        },
        extent(size),
    );
}

/// The maker's drawn signature; only its shape is used.
fn signature(device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(SIGNATURE));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().expect("the bundled signature is a PNG");
    let mut pixels = vec![0; reader.output_buffer_size().unwrap_or_default()];
    let info = reader
        .next_frame(&mut pixels)
        .expect("the bundled signature is whole");
    let mut size = (info.width, info.height);
    let levels = size.0.max(size.1).ilog2();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("signature"),
        size: extent(size),
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    for level in 0..levels {
        upload(queue, &texture, level, size, &pixels);
        (pixels, size) = halve(&pixels, size);
    }
    texture.create_view(&Default::default())
}

/// The same picture at half the size, so it stays smooth from far away.
fn halve(pixels: &[u8], (width, height): (u32, u32)) -> (Vec<u8>, (u32, u32)) {
    let size = ((width / 2).max(1), (height / 2).max(1));
    let at = |x: u32, y: u32, channel: u32| {
        u32::from(pixels[((y.min(height - 1) * width + x.min(width - 1)) * 4 + channel) as usize])
    };
    let mut half = Vec::with_capacity((size.0 * size.1 * 4) as usize);
    for y in 0..size.1 {
        for x in 0..size.0 {
            for c in 0..4 {
                let (x, y) = (x * 2, y * 2);
                let sum = at(x, y, c) + at(x + 1, y, c) + at(x, y + 1, c) + at(x + 1, y + 1, c);
                half.push((sum / 4) as u8);
            }
        }
    }
    (half, size)
}

fn softboxes() -> [Softbox; 4] {
    LAMPS.map(|(position, width, height, brightness)| {
        let centre = Vec3::from(position);
        let facing = -centre.normalize();
        let right = Vec3::Y.cross(facing).normalize();
        Softbox {
            centre: centre.extend(brightness),
            right: right.extend(width),
            up: facing.cross(right).extend(height),
        }
    })
}

/// What the lamps give a matt surface, as nine numbers the shader can read in any direction
/// (second-order spherical harmonics, already spread over the half-sphere).
fn soft(boxes: &[Softbox; 4]) -> [Vec4; 3] {
    const GRID: i32 = 16;
    let mut sum = [0.0f32; 9];
    for lamp in boxes {
        let (centre, right, up) = (
            lamp.centre.truncate(),
            lamp.right.truncate(),
            lamp.up.truncate(),
        );
        let facing = right.cross(up);
        let area = 4.0 * lamp.right.w * lamp.up.w / (GRID * GRID) as f32;
        for cell in 0..GRID * GRID {
            let across = |index: i32| (index as f32 + 0.5) / GRID as f32 * 2.0 - 1.0;
            let point = centre
                + right * lamp.right.w * across(cell % GRID)
                + up * lamp.up.w * across(cell / GRID);
            let way = point.normalize();
            let light = lamp.centre.w * area * facing.dot(-way).max(0.0) / point.length_squared();
            let basis = [
                1.0,
                way.x,
                way.y,
                way.z,
                way.x * way.y,
                way.y * way.z,
                3.0 * way.z * way.z - 1.0,
                way.x * way.z,
                way.x * way.x - way.y * way.y,
            ];
            for (total, value) in sum.iter_mut().zip(basis) {
                *total += light * value;
            }
        }
    }
    // Each band's normalisation squared, times how much of it a matt surface keeps.
    const FIRST: f32 = 0.079_577;
    const SECOND: f32 = 0.238_732 * 2.0 / 3.0;
    const THIRD: f32 = 1.092_548 / 4.0;
    let [a, x, y, z, xy, yz, zz, xz, xx] = sum;
    [
        Vec4::new(a * FIRST, x * SECOND, y * SECOND, z * SECOND),
        Vec4::new(xy * THIRD, yz * THIRD, zz * 0.099_472 / 4.0, xz * THIRD),
        Vec4::new(xx * 0.273_137 / 4.0, 0.0, 0.0, 0.0),
    ]
}

fn table_texture(device: &wgpu::Device) -> (wgpu::Texture, u32) {
    let levels = TABLE_SIZE.ilog2() - 2;
    (
        target(device, (TABLE_SIZE, TABLE_SIZE), TABLE, 1, levels),
        levels,
    )
}

/// Paints the concrete once, and its smaller copies for looking from far away.
fn paint_table(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    (texture, levels): (&wgpu::Texture, u32),
    paint: &wgpu::RenderPipeline,
    shrink: &wgpu::RenderPipeline,
    group: impl Fn(&wgpu::TextureView) -> wgpu::BindGroup,
) {
    let views: Vec<_> = (0..levels)
        .map(|level| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    let mut encoder = device.create_command_encoder(&Default::default());
    for (level, view) in views.iter().enumerate() {
        let mut pass = pass(&mut encoder, &[(view, None, true)], None);
        if level == 0 {
            pass.set_pipeline(paint);
        } else {
            pass.set_pipeline(shrink);
            pass.set_bind_group(0, &group(&views[level - 1]), &[]);
        }
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
}

/// The device's shader, its finishes taken from the design system rather than written into it.
fn lit_source() -> String {
    let number = |path: &str| format!("{:?}", design::number(path));
    let [r, g, b] = design::linear("material.engraving.color");
    let [lr, lg, lb] = design::linear("material.lens.color");
    let rgb = |path: &str| {
        let [r, g, b] = design::linear(path);
        format!("vec3f({r:?}, {g:?}, {b:?})")
    };
    let tokens = [
        ("GRAIN_SIZE", number("material.frame.grain.size")),
        ("GRAIN_STRENGTH", number("material.frame.grain.strength")),
        (
            "GRAIN_JITTER",
            number("material.frame.grain.roughnessJitter"),
        ),
        ("ENGRAVE_COLOR", format!("vec3f({r:?}, {g:?}, {b:?})")),
        ("ENGRAVE_ROUGHNESS", number("material.engraving.roughness")),
        ("TILE", number("material.table.tile")),
        ("TABLE_ROUGHNESS", number("material.table.roughness")),
        ("TABLE_TONE", number("material.table.tone")),
        ("TABLE_CLOUDS", number("material.table.clouds")),
        ("TABLE_MOTTLE", number("material.table.mottle")),
        ("OCCLUSION", number("material.occlusion.strength")),
        ("SCREEN_GLASS", number("material.glass.reflection")),
        ("SCREEN_GLOW", number("material.glass.glow")),
        ("SMUDGE", number("material.glass.smudge.share")),
        ("SMUDGE_BLUR", number("material.glass.smudge.blur")),
        ("SMUDGE_HAZE", number("material.glass.smudge.haze")),
        ("ROOM_TONE", number("studio.room")),
        ("LENS_COLOR", format!("vec3f({lr:?}, {lg:?}, {lb:?})")),
        ("LENS_ROUGHNESS", number("material.lens.roughness")),
        ("LENS_TINT", number("material.lens.tint")),
        ("LENS_CORE", number("material.lens.core")),
        ("LENS_EDGE", number("material.lens.edge")),
        ("SPILL", number("material.lens.spill")),
        ("SPILL_REACH", number("material.lens.reach")),
        ("HIT_REACH", number("material.lens.hit.reach")),
        ("HIT_WASH", number("material.lens.hit.wash")),
        ("HIT_EDGE", number("material.lens.hit.edge")),
        ("PLASTIC_SIZE", number("material.plastic.size")),
        ("PLASTIC_STRENGTH", number("material.plastic.strength")),
        ("PLASTIC_JITTER", number("material.plastic.roughnessJitter")),
        ("PLASTIC_SATIN", number("material.plastic.satin")),
        (
            "PAD_TRANSLUCENCY",
            number("material.plastic.translucency.pad"),
        ),
        (
            "CAP_TRANSLUCENCY",
            number("material.plastic.translucency.cap"),
        ),
        ("PAD_SHEEN", number("material.plastic.sheen")),
        ("WEAR_RADIUS", number("material.plastic.wear.radius")),
        ("WEAR_POLISH", number("material.plastic.wear.polish")),
        ("WEAR_DARKEN", number("material.plastic.wear.darken")),
        ("DUST", number("material.dirt.dust.share")),
        ("DUST_SIZE", number("material.dirt.dust.size")),
        ("DUST_COLOR", rgb("material.dirt.dust.color")),
        ("GRIME", number("material.dirt.grime.share")),
        ("GRIME_COLOR", rgb("material.dirt.grime.color")),
        ("SPECK_CELL", number("material.dirt.specks.cell")),
        ("SPECK_SHARE", number("material.dirt.specks.share")),
        ("SPECK_SIZE", number("material.dirt.specks.size")),
        ("PRINT_SHARE", number("material.dirt.prints.share")),
        ("PRINT_CELL", number("material.dirt.prints.cell")),
        ("PRINT_RIDGE", number("material.dirt.prints.ridge")),
        ("PRINT", number("material.dirt.prints.strength")),
        ("SCRATCH_SHARE", number("material.dirt.scratches.share")),
        ("SCRATCH_CELL", number("material.dirt.scratches.cell")),
        ("SCRATCH_WIDTH", number("material.dirt.scratches.width")),
        ("SCRATCH", number("material.dirt.scratches.strength")),
        ("EDGE_WEAR", number("material.dirt.edges.strength")),
        ("EDGE_COLOR", rgb("material.dirt.edges.color")),
        ("AGE", number("material.dirt.age")),
        ("KEY_RADIUS", number("material.dirt.keys.radius")),
        ("KEY_POLISH", number("material.dirt.keys.polish")),
        ("KEY_DARKEN", number("material.dirt.keys.darken")),
        ("GLASS_DUST", number("material.dirt.glass.dust")),
        ("GLASS_SCRATCH", number("material.dirt.glass.scratches")),
        ("RING_HOTSPOTS", number("material.ringLight.hotspots")),
        ("RING_RIPPLE", number("material.ringLight.ripple")),
        ("RING_LEAK", number("material.ringLight.leak")),
        ("POOL_SIZE", number("studio.pool.size")),
        ("POOL_EDGE", number("studio.pool.edge")),
    ];
    let mut source: String = tokens
        .iter()
        .map(|(name, value)| format!("const {name} = {value};\n"))
        .collect();
    source.push_str(include_str!("shader.wgsl"));
    source
}

/// The finishing pass, its exposure and contrast taken from the design system.
fn post_source() -> String {
    format!(
        "const EXPOSURE = {:?};\nconst CONTRAST = {:?};\n{}",
        design::number("studio.exposure"),
        design::number("studio.contrast"),
        include_str!("post.wgsl")
    )
}

/// The `index`th number of the Halton sequence in this base: evenly spread over 0 to 1.
fn halton(mut index: u32, base: u32) -> f32 {
    let (mut result, mut part) = (0.0, 1.0);
    while index > 0 {
        part /= base as f32;
        result += part * (index % base) as f32;
        index /= base;
    }
    result
}

/// A GPU to draw with, matched to a window's surface if there is one.
pub fn gpu(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface>,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), Box<dyn std::error::Error>> {
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        compatible_surface: surface,
        // A laptop with two graphics cards runs this on the fast one, not the built-in one.
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))?;
    Ok((adapter, device, queue))
}
