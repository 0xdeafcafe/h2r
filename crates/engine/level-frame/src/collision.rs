//! The collision stage (docs/apps/studio/frame.md, "One World"): a level's
//! collision BSP drawn by the game's model pass
//! (`native_render::model_gpu::GpuModels`, the frame graph's bodies
//! stage's), lit by the frame's sun and ambient (`models.wgsl`), with the
//! frame's camera, depth and post. Studio's Collision look draws it in place
//! of the world.
//!
//! ```text
//!  collision surfaces (triangles) -> collision_model -> GpuModels (once)
//!                                                         |
//!  the frame's attachments  <- prepare + encode at rest <-+
//! ```

use frame_types::RenderCamera;
use native_render::gpu::{DepthRule, Image, PassViewport};
use native_render::instances::ObjectInput;
use native_render::model::{Model, ModelDraw, ModelVertex, NodeMatrix};
use native_render::model_gpu::GpuModels;
use native_render::program::ViewInputs;
use native_render::world::Aabb;

use crate::{Attached, LevelLayer};

/// The colour the collision surfaces are drawn in, before the frame's light.
pub const SURFACE: [u8; 4] = [168, 182, 196, 255];

/// A level's collision surfaces as one model: each triangle with its own
/// three vertices and its face normal (flat-shaded), in one draw of
/// material 0 bound to node 0. `None` with no triangle.
pub fn collision_model(triangles: &[[[f32; 3]; 3]]) -> Option<Model> {
    let mut vertices = Vec::with_capacity(triangles.len() * 3);
    let mut bounds = Aabb::EMPTY;
    for t in triangles {
        let normal = face_normal(t);
        for &position in t {
            bounds.add(position);
            vertices.push(ModelVertex { position, normal, weights: [1.0, 0.0, 0.0, 0.0], ..Default::default() });
        }
    }
    let count = u32::try_from(vertices.len()).ok().filter(|&n| n > 0)?;
    Some(Model {
        vertices,
        indices: (0..count).collect(),
        draws: vec![ModelDraw { material: 0, first_index: 0, index_count: count }],
        bounds: Some(bounds),
        ..Default::default()
    })
}

/// The unit normal of `t` (counter-clockwise front), zero for a
/// degenerate triangle.
fn face_normal(t: &[[f32; 3]; 3]) -> [f32; 3] {
    let a: [f32; 3] = std::array::from_fn(|k| t[1][k] - t[0][k]);
    let b: [f32; 3] = std::array::from_fn(|k| t[2][k] - t[0][k]);
    let n = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if len > 1e-12 { n.map(|v| v / len) } else { [0.0; 3] }
}

/// The sphere `model`'s bounds lie in: its box's centre and half diagonal.
fn sphere(model: &Model) -> ([f32; 3], f32) {
    let Some(b) = model.bounds.filter(|b| !b.is_empty()) else { return ([0.0; 3], 0.0) };
    let centre = std::array::from_fn(|k| (b.min[k] + b.max[k]) * 0.5);
    let half = (0..3).map(|k| (b.max[k] - b.min[k]).powi(2)).sum::<f32>().sqrt() * 0.5;
    (centre, half)
}

/// The depth rule the stage writes: the W depth the world's programs and
/// the bodies stage write.
const DEPTH: DepthRule = DepthRule::D24;

/// The stage: the surfaces, uploaded on the frame's device at the first
/// draw and drawn at rest every frame.
pub struct CollisionStage {
    triangles: Vec<[[f32; 3]; 3]>,
    /// The pass, the model's index in it (none with no triangle) and the
    /// sphere it is culled by.
    uploaded: Option<(GpuModels, Option<u32>, ([f32; 3], f32))>,
    pool: gfx::ring::UploadPool,
}

impl CollisionStage {
    pub fn new(triangles: Vec<[[f32; 3]; 3]>) -> Self {
        Self { triangles, uploaded: None, pool: Default::default() }
    }

    /// How many triangles it draws.
    pub fn triangles(&self) -> usize {
        self.triangles.len()
    }
}

impl LevelLayer for CollisionStage {
    fn name(&self) -> &'static str {
        "collision"
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &RenderCamera, _: &ViewInputs) -> usize {
        let triangles = &self.triangles;
        let (gpu, index, culled) = self.uploaded.get_or_insert_with(|| {
            let mut gpu = GpuModels::new(&on.device, &on.queue);
            let model = collision_model(triangles);
            let culled = model.as_ref().map_or(([0.0; 3], 0.0), sphere);
            let index = model.map(|m| gpu.add_model(&on.device, &on.queue, m, &mut |_| Some(Image::solid(SURFACE))));
            (gpu, index, culled)
        });
        let Some(index) = *index else { return 0 };
        let nodes = [NodeMatrix::IDENTITY];
        let objects = [ObjectInput { model: index, nodes: &nodes, sphere: *culled, highlight: [0; 4] }];
        let arena = self.pool.begin();
        {
            let mut uploads = gfx::ring::EncoderUploads { device: &on.device, queue: &on.queue, encoder: &mut *encoder, arena: &arena };
            gpu.prepare(&on.device, &mut uploads, camera, DEPTH, &objects);
        }
        let viewport = PassViewport { x: 0.0, y: 0.0, width: on.size.0 as f32, height: on.size.1 as f32 };
        let drawn = gpu.encode(&on.device, encoder, &on.color, on.color_format, &on.depth, on.depth_format, viewport);
        // The uploads go to the queue ahead of the frame's encoder.
        let patches = arena.upload_commands(&on.queue);
        on.queue.submit(patches);
        on.queue.on_submitted_work_done(move || drop(arena));
        drawn
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each triangle keeps its own corners and its face normal, in one draw
    /// over all of them; no triangle is no model.
    #[test]
    fn the_collision_model_draws_every_triangle_flat_shaded() {
        let tris = [
            [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            [[0.0, 0.0, 2.0], [0.0, 1.0, 2.0], [1.0, 0.0, 2.0]],
        ];
        let m = collision_model(&tris).expect("two triangles");
        assert_eq!(m.vertices.len(), 6);
        assert_eq!(m.indices, (0..6).collect::<Vec<u32>>());
        assert_eq!(m.draws.len(), 1);
        assert_eq!((m.draws[0].first_index, m.draws[0].index_count), (0, 6));
        assert_eq!(m.vertices[0].normal, [0.0, 0.0, 1.0]);
        assert_eq!(m.vertices[3].normal, [0.0, 0.0, -1.0]);
        assert_eq!(m.vertices[4].position, [0.0, 1.0, 2.0]);
        let b = m.bounds.unwrap();
        assert_eq!((b.min, b.max), ([0.0; 3], [1.0, 1.0, 2.0]));
        let (centre, radius) = sphere(&m);
        assert_eq!(centre, [0.5, 0.5, 1.0]);
        assert!((radius - (6.0f32).sqrt() * 0.5).abs() < 1e-6);
        assert!(collision_model(&[]).is_none());
        assert_eq!(face_normal(&[[0.0; 3]; 3]), [0.0; 3]);
    }
}
