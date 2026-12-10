//! Saves a picture of the device in use, without a window:
//! `still <top|screen|front|back|hold|under|rear|icon> <file.png> <width> <height> [part to click]...`
//!
//! `icon` looks straight down on the sixteen pads and cuts the picture to the rounded square of a
//! macOS icon, on a clear ground: use a square size.

use std::sync::Arc;

use samplermpc::app::App;
use samplermpc::audio::engine::engine;
use samplermpc::device::{
    camera::View,
    model::Model,
    render::{Renderer, gpu},
    stage::{Control, SELECT, Stage},
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [view, path, width, height, clicks @ ..] = args.as_slice() else {
        return Err(
            "use: still <top|screen|front|back> <file.png> <width> <height> [part]...".into(),
        );
    };
    let view = match view.as_str() {
        "screen" => View::Screen,
        "front" => View::Front,
        "back" => View::Back,
        "hold" | "under" | "rear" => View::Hold,
        _ => View::Top,
    };
    let size: (u32, u32) = (width.parse()?, height.parse()?);
    let aspect = size.0 as f32 / size.1 as f32;
    let start = std::time::Instant::now();
    // MODEL=<file.glb> renders another export of the device.
    let model = match std::env::var("MODEL") {
        Ok(file) => Model::from_glb(&std::fs::read(file)?)?,
        Err(_) => Model::load()?,
    };
    println!("model {:?}", start.elapsed());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let (_, device, queue) = gpu(&instance, None)?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let mut renderer = Renderer::new(device, queue, format, &model);
    println!("ready {:?}", start.elapsed());

    let home = std::env::temp_dir().join(format!("samplermpc-still-{}", std::process::id()));
    let (remote, mut engine) = engine(48_000);
    let mut app = App::new(&home, Some(remote), 48_000, &(Arc::new(|| {}) as Arc<_>));
    let mut stage = Stage::new(&model);
    let mut time = 0.0;
    let mut run = |app: &mut App, stage: &mut Stage, frames: usize| {
        for _ in 0..frames {
            let mut block = [[0.0; 2]; 800];
            engine.process(&mut block);
            app.tick();
            stage.follow(app);
            time += 1.0 / 60.0;
            stage.step(time, 1.0 / 60.0);
        }
        time
    };
    // The worker needs a moment for the kit.
    for _ in 0..40 {
        run(&mut app, &mut stage, 1);
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let top = stage.pose(View::Top, aspect);
    for name in clicks {
        let point = stage
            .find(name, &top, aspect)
            .ok_or(format!("no part {name}"))?;
        let touch = stage
            .touch(&top, aspect, point)
            .ok_or(format!("{name} can't be clicked"))?;
        println!("{name}: {touch:?}");
        match touch.control {
            Control::Key(key) => app.press(key),
            Control::Pad(pad) => app.press_pad(pad, 110),
            Control::Knob(SELECT) => drop(app.push_select()),
            Control::Setting(which) => app.set_setting(which, touch.at.x > 0.5),
            Control::Knob(_) | Control::Fader | Control::Screen | Control::Port(_) => {}
        }
        let now = run(&mut app, &mut stage, 1);
        stage.press(touch.control, true, now);
        let now = run(&mut app, &mut stage, 4);
        if name != clicks.last().unwrap_or(name) {
            stage.press(touch.control, false, now);
            if let Control::Pad(pad) = touch.control {
                app.release_pad(pad);
            }
            run(&mut app, &mut stage, 12);
        }
    }
    // Held up in the hand: tipped to show the front, turned over, or turned round to the back.
    let turn = match args[0].as_str() {
        "hold" => Some(glam::Quat::from_rotation_y(-0.45) * glam::Quat::from_rotation_x(0.35)),
        "under" => Some(glam::Quat::from_rotation_y(0.35) * glam::Quat::from_rotation_x(-2.0)),
        "rear" => Some(glam::Quat::from_rotation_y(2.75) * glam::Quat::from_rotation_x(0.42)),
        _ => None,
    };
    if let Some(turn) = turn {
        stage.pick_up(aspect);
        stage.hand.turn(glam::Vec3::Y, 0.0);
        stage.hand.orientation = turn;
        stage.hand.lift = samplermpc::device::motion::Spring::at(1.0);
        stage.look(View::Hold, aspect);
        run(&mut app, &mut stage, 0);
    }
    renderer.show(&samplermpc::screen::draw(&app.page()));
    let icon = args[0] == "icon";
    let mut pose = stage.pose(view, aspect);
    if icon {
        // Straight down over the middle of the pads, the four by four filling the picture.
        let (low, _) = stage.extent("pad-12").ok_or("no pads")?;
        let (_, high) = stage.extent("pad-3").ok_or("no pads")?;
        let middle = (low + high) / 2.0;
        let reach = (high.x - low.x) * 1024.0 / 712.0;
        let distance = reach / (2.0 * (22f32.to_radians() / 2.0).tan());
        pose = samplermpc::device::camera::Pose {
            eye: glam::Vec3::new(middle.x, high.y + distance, middle.z + 0.0001),
            target: glam::Vec3::new(middle.x, high.y, middle.z),
            up: glam::Vec3::NEG_Z,
        };
    }
    let (place, mut parts) = (stage.placement(), stage.states());
    if icon {
        // Only the pads, on the dark floor they sit in.
        for (state, name) in parts.iter_mut().zip(stage.names()) {
            if !(name.starts_with("pad-") || name.starts_with("led-pad-") || name == "frame") {
                state.world = glam::Mat4::ZERO;
            }
            if name.starts_with("led-pad-") {
                state.glow.w *= 2.4;
            }
        }
    }
    std::fs::remove_dir_all(&home)?;
    let extent = wgpu::Extent3d {
        width: size.0,
        height: size.1,
        depth_or_array_layers: 1,
    };
    let picture = renderer.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let target = picture.create_view(&Default::default());
    for _ in 0..20 {
        let start = std::time::Instant::now();
        renderer.draw(&target, size, &pose, &place, &parts);
        renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
        print!("{:.1} ", start.elapsed().as_secs_f32() * 1000.0);
    }
    println!("ms per frame");

    let row = (size.0 * 4).next_multiple_of(256);
    let buffer = renderer.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * size.1),
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let mut encoder = renderer.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        picture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: None,
            },
        },
        extent,
    );
    renderer.queue.submit([encoder.finish()]);
    buffer.map_async(wgpu::MapMode::Read, .., |_| {});
    renderer.device.poll(wgpu::PollType::wait_indefinitely())?;
    let data = buffer.get_mapped_range(..)?;
    let mut pixels: Vec<u8> = data
        .chunks(row as usize)
        .flat_map(|line| line[..size.0 as usize * 4].to_vec())
        .collect();
    if icon {
        pixels = cut_to_icon(&pixels, size.0 as usize);
    }
    let mut encoder = png::Encoder::new(std::fs::File::create(path)?, size.0, size.1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.write_header()?.write_image_data(&pixels)?;
    Ok(())
}

/// The picture cut to a macOS icon: a rounded square 824 of 1024 across, with a soft shadow below.
fn cut_to_icon(pixels: &[u8], side: usize) -> Vec<u8> {
    let scale = side as f32 / 1024.0;
    let (body, round) = (824.0 * scale, 185.4 * scale);
    let centre = side as f32 / 2.0;
    // How far inside the rounded square a point is, in pixels; negative outside.
    let inside = |x: f32, y: f32| {
        let (dx, dy) = (
            (x - centre).abs() - (body / 2.0 - round),
            (y - centre).abs() - (body / 2.0 - round),
        );
        let outer = glam::Vec2::new(dx.max(0.0), dy.max(0.0)).length();
        round - outer - dx.max(dy).min(0.0)
    };
    // Round the pads, the dark floor they sit in, whatever the device has there.
    let grid = 356.0 * scale * 1.004;
    let floor_at = ((centre - grid - 14.0 * scale) as usize * side + side / 2) * 4;
    let floor: [u8; 3] = [pixels[floor_at], pixels[floor_at + 1], pixels[floor_at + 2]];
    let mut out = vec![0u8; pixels.len()];
    for y in 0..side {
        for x in 0..side {
            let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
            let cover = inside(fx, fy).clamp(0.0, 1.0);
            let shade = (inside(fx, fy - 12.0 * scale) / (28.0 * scale)).clamp(-1.0, 1.0);
            let shadow = 0.38 * (1.0 - smooth(-shade));
            let at = (y * side + x) * 4;
            let off_grid = (fx - centre).abs() > grid
                || (fy - centre).abs() > grid
                || fy - centre > 353.8 * scale;
            let colour = if off_grid {
                &floor[..]
            } else {
                &pixels[at..at + 3]
            };
            let alpha = cover + shadow * (1.0 - cover);
            for channel in 0..3 {
                let lit = f32::from(colour[channel]) * cover / alpha.max(1e-4);
                out[at + channel] = lit.round() as u8;
            }
            out[at + 3] = (alpha * 255.0).round() as u8;
        }
    }
    out
}

fn smooth(t: f32) -> f32 {
    let t = (t + 1.0) / 2.0;
    t * t * (3.0 - 2.0 * t)
}
