//! Editable model recipes (docs/tools/mesh-recipe/recipe.md).
//! All coordinates are in world units, +X ahead, +Y left and +Z up.
//! Only the caller reads files, chooses a writer or starts work on a thread.

mod cut;
mod glb;
mod primitives;
mod recipe;
mod sheet;
pub mod steps;
mod surface;

pub use glb::glb;
pub use recipe::{Kind, build};
pub use sheet::{Difference, SheetViews, compare, paint};

#[derive(Debug, Clone)]
pub struct Mesh {
    pub parts: Vec<Part>,
}

impl Mesh {
    pub fn triangles(&self) -> usize {
        self.parts.iter().map(|p| p.triangles.len()).sum()
    }

    /// Move the finished model from the sheet's centred coordinates to the
    /// Model page's ground plane. The pivot of each part travels with it.
    /// Compare and paint in the original coordinates before doing this.
    pub fn stand(&mut self) {
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for part in &self.parts {
            for triangle in &part.triangles {
                for v in triangle.vertices {
                    for i in 0..3 {
                        min[i] = min[i].min(v.position[i]);
                        max[i] = max[i].max(v.position[i]);
                    }
                }
            }
        }
        if !min[2].is_finite() {
            return;
        }
        let centre = |k: usize| min[k] * 0.5 + max[k] * 0.5;
        let foot = [centre(0), centre(1), min[2]];
        for part in &mut self.parts {
            part.info.pivot = mesh_edit::math::sub(part.info.pivot, foot);
            for triangle in &mut part.triangles {
                for v in &mut triangle.vertices {
                    v.position = mesh_edit::math::sub(v.position, foot);
                }
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct Part {
    pub info: asset_flow::Part,
    pub triangles: Vec<Triangle>,
}

#[derive(Debug, Clone)]
pub struct Triangle {
    pub vertices: [Vertex; 3],
    pub material: String,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub tangent: [f32; 4],
    pub uv: [f32; 2],
}

#[derive(Debug, Clone)]
pub(crate) struct Face {
    pub points: [[f32; 3]; 3],
    pub material: String,
}

#[cfg(test)]
mod tests;
