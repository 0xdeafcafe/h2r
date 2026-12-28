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
