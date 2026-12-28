//! The faces of what stands on the stage as this moment has them, for what
//! the game's renderer does not work out: the mouse, the shadows on the
//! stage's floor and the outline round the picked thing.

use film_stage::What;
use film_stage::math::Vec3;
use native_render::model::Model;

use crate::pose::Standing;

pub struct Shape {
    pub what: What,
    pub faces: Vec<[Vec3; 3]>,
}

pub fn shape(standing: &Standing) -> Shape {
    Shape { what: standing.what, faces: faces(&standing.thing.model, &standing.nodes) }
}

fn faces(model: &Model, nodes: &[frame_scene::NodeMatrix]) -> Vec<[Vec3; 3]> {
    let places: Vec<Vec3> = model.vertices.iter().map(|v| model.skin(v, nodes)).collect();
    let mut out = Vec::new();
    for draw in &model.draws {
        let first = draw.first_index as usize;
        let Some(indices) = model.indices.get(first..first + draw.index_count as usize) else { continue };
        for corners in indices.chunks_exact(3) {
            let at = |i: usize| places.get(corners[i] as usize).copied();
            if let (Some(a), Some(b), Some(c)) = (at(0), at(1), at(2)) {
                out.push([a, b, c]);
            }
        }
    }
    out
}

/// The corners of all of `shapes`, three floats each.
pub fn corners<'a>(shapes: impl Iterator<Item = &'a Shape>) -> Vec<Vec3> {
    shapes.flat_map(|s| s.faces.iter().flatten().copied()).collect()
}
