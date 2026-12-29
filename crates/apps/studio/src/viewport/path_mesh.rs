//! The unplaced pieces of a path, using the geometry of the chosen models
//! and the same transforms as the level's placements.

use std::collections::HashMap;

use dear_imgui_rs::Ui;
use native_render::model::Model;
use scenario_edit::geometry::{self, Camera, Marker, Vec3};
use scenario_edit::scene::{self, Mesh};

use super::desk::Desk;
use super::picture_marks::{Prim, project_batches};
use super::world_marks::Marks;
use crate::app::path_tool::{Preview, PreviewMeshes};
use crate::app::piece_models;
use crate::theme::{self, ACCENT_BRIGHT, WARN, faded};
use crate::ui::kit::marks;
use crate::ui::kit::tokens::{size as kit_size, space};

/// Keep the paired overlay small enough to send during a drag. A piece is
/// included whole, so a complex model never appears cut along index order.
const TRIANGLE_LIMIT: usize = 24_000;

enum Shape {
    Ready(Vec<[Vec3; 3]>),
    Loading,
    Missing,
    OverLimit,
}

fn indexed<'a>(indices: &'a [u32], point: impl Fn(u32) -> Option<Vec3> + 'a) -> impl Iterator<Item = [Vec3; 3]> + 'a {
    indices.chunks_exact(3).filter_map(move |t| Some([point(t[0])?, point(t[1])?, point(t[2])?]))
}

fn scene_triangles(mesh: &Mesh) -> Vec<[Vec3; 3]> {
    mesh.batches.iter().flat_map(|b| indexed(&b.indices, move |i| b.vertices.get(i as usize).map(|v| v.position))).collect()
}

fn model_shape(model: &Model) -> Shape {
    if model.indices.len() / 3 > TRIANGLE_LIMIT {
        return Shape::OverLimit;
    }
    // At rest, the render model's joint transforms cancel its inverse binds.
    Shape::Ready(indexed(&model.indices, |i| model.vertices.get(i as usize).map(|v| v.position)).collect())
}

fn shape(desk: &Desk<'_>, marker: &Marker) -> Shape {
    if let Some(scene) = desk.session.scene()
        && let Some(mesh) = scene.model_of(marker).and_then(|i| scene.models.get(i))
        && mesh.triangle_count() > 0
    {
        return if mesh.triangle_count() > TRIANGLE_LIMIT {
            Shape::OverLimit
        } else {
            Shape::Ready(scene_triangles(mesh))
        };
    }
    let Some(tag) = marker.object else { return Shape::Missing };
    if desk.session.native_loaded()
        && let Some(model) = desk.session.native_models().and_then(|models| models.of(tag))
        && !model.model.indices.is_empty()
    {
        return model_shape(&model.model);
    }
    match desk.path_tool.preview_models.get(&tag) {
        Some(piece_models::Model::Ready(piece)) => model_shape(&piece.model.model),
        Some(piece_models::Model::Reading) => Shape::Loading,
        _ => Shape::Missing,
    }
}

fn add_piece(marks: &mut Marks, marker: &Marker, triangles: &[[Vec3; 3]], ink: [f32; 4]) {
    for t in triangles {
        let [a, b, c] = t.map(|p| scene::model_to_world(marker, p));
        let normal = geometry::normalize(geometry::cross(geometry::sub(b, a), geometry::sub(c, a)));
        let light = 0.6 + 0.4 * geometry::dot(normal, [0.36, -0.48, 0.8]).abs();
        let [r, g, b_ink, alpha] = ink;
        marks.tri(a, b, c, [r * light, g * light, b_ink * light, alpha]);
    }
}

fn build(desk: &Desk<'_>, preview: &Preview) -> PreviewMeshes {
    let ink = faded(if preview.off().is_some() { WARN } else { ACCENT_BRIGHT }, 0.55);
    let mut models = HashMap::new();
    let mut out = PreviewMeshes::default();
    let mut room = TRIANGLE_LIMIT;
    for put in &preview.puts {
        let Some(marker) = desk.path_preview_marker(put) else {
            out.missing += 1;
            continue;
        };
        let model = models.entry(marker.object).or_insert_with(|| shape(desk, &marker));
        match model {
            Shape::Loading => out.loading += 1,
            Shape::Missing => out.missing += 1,
            Shape::OverLimit => out.over_limit += 1,
            Shape::Ready(triangles) if triangles.is_empty() => out.missing += 1,
            Shape::Ready(triangles) if triangles.len() > room => out.over_limit += 1,
            Shape::Ready(triangles) => {
                room -= triangles.len();
                add_piece(&mut out.marks, &marker, triangles, ink);
            }
        }
    }
    out
}

/// The same draft is reused between rendering passes and across camera moves.
pub(super) fn preview<'a>(desk: &Desk<'a>) -> Option<&'a PreviewMeshes> {
    let preview = desk.path_tool.mesh_preview()?;
    Some(preview.meshes.get_or_init(|| build(desk, preview)))
}

/// Submit world triangles to the paired game's depth-tested overlay.
pub(super) fn world(desk: &Desk<'_>, marks: &mut Marks) {
    if let Some(preview) = preview(desk) {
        marks.add_fills(&preview.marks);
    }
}

/// Report any mesh gaps. Studio also projects the same triangles itself
/// when looking at a paired game without world marks. The browser's own
/// picture draws the triangles in its depth-tested pass.
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    let Some(preview) = preview(desk) else { return };
    if cfg!(feature = "native") && !by_game {
        let mut prims = Vec::new();
        project_batches(&mut prims, preview.marks.batches(), camera, size, None, 0.0);
        let paint = theme::paint();
        let at = |p: [f32; 2]| [p[0] + origin[0], p[1] + origin[1]];
        let _clip = paint.clip(origin, at(size));
        for prim in prims {
            if let Prim::Tri([a, b, c], ink) = prim {
                paint.add_fan(at(a), ink, &[(at(b), ink), (at(c), ink)]);
            }
        }
    }
    let notice = if preview.missing > 0 {
        "Some path models are unavailable"
    } else if preview.loading > 0 {
        "Loading path models"
    } else if preview.over_limit > 0 {
        "Some path pieces exceed the preview limit"
    } else {
        return;
    };
    if ui.calc_text_size(notice)[0] + 3.0 * space::WORD <= size[0] && size[1] >= kit_size::TOOL + space::WORD {
        let cursor = ui.cursor_screen_pos();
        marks::Over::new(origin, size).hint(ui, notice);
        ui.set_cursor_screen_pos(cursor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::BlockKind;

    #[test]
    fn preview_faces_keep_the_models_triangle_under_the_placement_transform() {
        let marker = Marker {
            block: BlockKind::Scenery,
            index: usize::MAX,
            position: [10.0, 20.0, 30.0],
            axes: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 2.0,
            object: None,
        };
        let triangle = [[0.0; 3], [3.0, 0.0, 0.0], [0.0, 1.0, 2.0]];
        let mut marks = Marks::default();
        add_piece(&mut marks, &marker, &[triangle], ACCENT_BRIGHT);
        let fills = marks.geometry().fills;
        assert_eq!(fills.len(), 3);
        assert_eq!(fills[0][..3], [10.0, 20.0, 30.0]);
        assert_eq!(fills[1][..3], [10.0, 26.0, 30.0]);
        assert_eq!(fills[2][..3], [8.0, 20.0, 34.0]);
    }
}
