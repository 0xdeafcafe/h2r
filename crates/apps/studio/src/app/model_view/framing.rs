//! What of a piece is in Studio's offline preview stages. The camera that
//! frames it is `tag_pictures::framing`'s.

use native_render::model::{Model, ModelDraw};
use scenario_edit::native_view::preview::{Matrix, Piece};
pub(crate) use tag_pictures::framing::{Bounds, FILL, angles, bounds, clipped, corners, fit, middle, navigate};

/// Skin just the vertices reached by the selected permutations' draws.
pub(crate) fn visible(piece: &Piece, nodes: &[Matrix], points: &mut Vec<[f32; 3]>) {
    let model = &piece.model.model;
    drawn_vertices(model, model.draws.iter().chain(&model.transparents), nodes, points);
}

/// Skin the opaque draws when the offline picture lacks the blended part.
pub(crate) fn visible_opaque(piece: &Piece, nodes: &[Matrix], points: &mut Vec<[f32; 3]>) {
    let model = &piece.model.model;
    drawn_vertices(model, &model.draws, nodes, points);
}

pub(crate) const SWORD_BLADE_MISSING: &str = "The blade needs the game. Showing the hilt";

/// The stock sword's blended blade is absent in the hosted picture at
/// rest. Keep the opaque hilt in frame. Other models can draw beyond their
/// opaque parts, so keep their blended geometry in the fit.
pub(crate) fn sword_at_rest(name: &str, piece: &Piece) -> bool {
    let model = &piece.model.model;
    let stock = ["objects", "weapons", "melee", "energy_blade", "energy_blade"];
    let mut parts = name.split(['\\', '/']);
    !model.draws.is_empty()
        && !model.transparents.is_empty()
        && stock.into_iter().all(|word| parts.next().is_some_and(|p| word.eq_ignore_ascii_case(p)))
        && parts.next().is_none()
}

fn drawn_vertices<'a>(
    model: &Model,
    draws: impl IntoIterator<Item = &'a ModelDraw>,
    nodes: &[Matrix],
    points: &mut Vec<[f32; 3]>,
) {
    let indices = draws.into_iter().filter_map(|draw| {
        let start = draw.first_index as usize;
        let end = start.checked_add(draw.index_count as usize)?;
        model.indices.get(start..end)
    }).flatten();
    let mut seen = vec![false; model.vertices.len()];
    for &index in indices {
        let i = index as usize;
        if let Some(seen) = seen.get_mut(i)
            && !std::mem::replace(seen, true)
        {
            let vertex = &model.vertices[i];
            let p = if model.inverse_binds.is_empty() {
                nodes
                    .first()
                    .map_or(vertex.position, |node| node.point(vertex.position))
            } else {
                model.skin(vertex, nodes)
            };
            if p.iter().all(|v| v.is_finite()) {
                points.push(p);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::TagId;
    use native_render::model::ModelVertex;
    use scenario_edit::native_view::NativeModel;

    #[test]
    fn a_blade_that_does_not_draw_cannot_centre_or_shrink_its_hilt() {
        let hilt = [[0.0, -0.1, 0.0], [0.0, 0.1, 0.0], [0.0, 0.0, 0.3]];
        let blade = [[0.0, -0.1, 0.1], [1.0, -0.1, 0.1], [0.0, 0.0, 0.2]];
        let vertices = hilt.into_iter().chain(blade).map(|position| ModelVertex { position, ..Default::default() }).collect();
        let model = Model {
            vertices,
            indices: vec![0, 1, 2, 3, 4, 5],
            draws: vec![ModelDraw { material: 0, first_index: 0, index_count: 3 }],
            transparents: vec![ModelDraw { material: 1, first_index: 3, index_count: 3 }],
            ..Default::default()
        };
        let piece = Piece {
            model: NativeModel::of_model(TagId(1), model),
            mode: TagId(1),
            untextured: Vec::new(),
            picked: Vec::new(),
            left_off: Vec::new(),
            skeleton: Vec::new(),
            node_names: Vec::new(),
        };
        assert!(sword_at_rest("objects/weapons/melee/energy_blade/energy_blade", &piece));
        assert!(!sword_at_rest("custom/energy_blade/energy_blade", &piece));
        let mut points = Vec::new();
        visible_opaque(&piece, &[Matrix::IDENTITY], &mut points);
        assert_eq!(points.as_slice(), hilt.as_slice());
        points.clear();
        visible(&piece, &[Matrix::IDENTITY], &mut points);
        assert!(points.contains(&blade[1]));
    }
}
