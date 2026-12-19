//! The device's shape: one vertex buffer, one index buffer, and a list of named parts.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};

static GLB: &[u8] = include_bytes!("../../assets/device/device.glb");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// How open the studio is to it, baked into the model: 1 in the open, 0 shut in.
    pub occlusion: f32,
}

/// What a surface is made of, as the shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Material {
    pub color: [f32; 3],
    pub roughness: f32,
    pub metal: f32,
    pub coat: f32,
    pub grain: f32,
    /// 0 plain, 1 the screen, 2 the signature.
    pub kind: f32,
}

#[derive(Clone)]
pub struct Part {
    pub name: String,
    pub parent: Option<usize>,
    /// Where it sits on its parent when nothing is pressed.
    pub rest: Mat4,
    /// Its extent on the resting device.
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Clone)]
pub struct Draw {
    pub part: u32,
    pub material: u32,
    pub first: u32,
    pub count: u32,
}

pub struct Model {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub materials: Vec<Material>,
    pub parts: Vec<Part>,
    pub draws: Vec<Draw>,
    pub min: Vec3,
    pub max: Vec3,
}

impl Model {
    pub fn load() -> Result<Self, gltf::Error> {
        Self::from_glb(GLB)
    }

    /// A device from any exported model file, for trying designs out.
    pub fn from_glb(glb: &[u8]) -> Result<Self, gltf::Error> {
        let gltf = gltf::Gltf::from_slice(glb)?;
        let blob = gltf.blob.as_deref().unwrap_or_default();
        let mut model = Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            materials: gltf
                .materials()
                .map(|material| surface(&material))
                .collect(),
            parts: Vec::new(),
            draws: Vec::new(),
            min: Vec3::MAX,
            max: Vec3::MIN,
        };
        for scene in gltf.scenes() {
            for node in scene.nodes() {
                model.add(&node, None, Mat4::IDENTITY, blob);
            }
        }
        for part in &model.parts {
            model.min = model.min.min(part.min);
            model.max = model.max.max(part.max);
        }
        Ok(model)
    }

    fn add(&mut self, node: &gltf::Node, parent: Option<usize>, above: Mat4, blob: &[u8]) {
        let rest = Mat4::from_cols_array_2d(&node.transform().matrix());
        let world = above * rest;
        let index = self.parts.len();
        self.parts.push(Part {
            name: node.name().unwrap_or_default().to_owned(),
            parent,
            rest,
            min: Vec3::MAX,
            max: Vec3::MIN,
        });
        for primitive in node.mesh().iter().flat_map(gltf::Mesh::primitives) {
            let reader = primitive.reader(|_| Some(blob));
            let (Some(positions), Some(normals), Some(indices)) = (
                reader.read_positions(),
                reader.read_normals(),
                reader.read_indices(),
            ) else {
                continue;
            };
            let base = self.vertices.len() as u32;
            let mut uvs = reader.read_tex_coords(0).map(|uvs| uvs.into_f32());
            let mut colors = reader.read_colors(0).map(|colors| colors.into_rgb_f32());
            for (position, normal) in positions.zip(normals) {
                let uv = uvs.as_mut().and_then(Iterator::next).unwrap_or_default();
                let occlusion = colors
                    .as_mut()
                    .and_then(Iterator::next)
                    .map_or(1.0, |[r, ..]| r);
                let placed = world.transform_point3(position.into());
                self.parts[index].min = self.parts[index].min.min(placed);
                self.parts[index].max = self.parts[index].max.max(placed);
                self.vertices.push(Vertex {
                    position,
                    normal,
                    uv,
                    occlusion,
                });
            }
            let first = self.indices.len() as u32;
            self.indices
                .extend(indices.into_u32().map(|vertex| base + vertex));
            self.draws.push(Draw {
                part: index as u32,
                material: primitive.material().index().unwrap_or(0) as u32,
                first,
                count: self.indices.len() as u32 - first,
            });
        }
        for child in node.children() {
            self.add(&child, Some(index), world, blob);
        }
    }

    pub fn part(&self, name: &str) -> Option<usize> {
        self.parts.iter().position(|part| part.name == name)
    }
}

fn surface(material: &gltf::Material) -> Material {
    let name = material.name().unwrap_or_default();
    let pbr = material.pbr_metallic_roughness();
    let [r, g, b, _] = pbr.base_color_factor();
    Material {
        color: [r, g, b],
        roughness: if name == "foot" {
            crate::design::number("material.foot.roughness")
        } else {
            pbr.roughness_factor()
        },
        metal: pbr.metallic_factor(),
        coat: if matches!(name, "knob" | "glass") {
            0.15
        } else {
            0.0
        },
        grain: if matches!(name, "aluminium" | "satin" | "milled" | "deck") {
            1.0
        } else {
            0.0
        },
        kind: match name {
            "screen" => 1.0,
            "signature" => 2.0,
            _ => 0.0,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_control_is_there() {
        let model = Model::load().unwrap();
        for pad in 0..16 {
            assert!(model.part(&format!("pad-{pad}")).is_some());
            assert!(model.part(&format!("led-pad-{pad}")).is_some());
        }
        for name in [
            "screen",
            "fader-cap",
            "knob-select",
            "key-shift",
            "signature",
            "frame",
        ] {
            assert!(model.part(name).is_some(), "{name}");
        }
        let size = model.max - model.min;
        assert!((0.2..0.3).contains(&size.x) && (0.2..0.3).contains(&size.z));
    }

    #[test]
    fn the_gaps_are_baked_darker_than_the_open() {
        let model = Model::load().unwrap();
        let open = |vertex: &Vertex| vertex.occlusion;
        assert!(
            model
                .vertices
                .iter()
                .map(open)
                .all(|o| (0.0..=1.0).contains(&o))
        );
        assert!(model.vertices.iter().map(open).any(|o| o < 0.5));
        assert!(model.vertices.iter().map(open).any(|o| o > 0.95));
    }
}
