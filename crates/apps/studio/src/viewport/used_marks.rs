//! The placements of a tag whose uses were asked for (`App::outline_uses`,
//! `tag.uses highlight`), each in a frame over the picture
//! (docs/apps/studio/design/world.md, "Where a tag is used"). A frame shows
//! through walls and never gets smaller than [`LEAST`], so one far off or
//! in another room is found too.
use dear_imgui_rs::Ui;
use scenario_edit::gameplay_view::box_corners;
use scenario_edit::geometry::{Bounds, Camera, Marker};

use super::desk::Desk;
use super::gizmo_look::{self, Picture};
use crate::theme;

/// Half the side of the smallest frame, in points.
const LEAST: f32 = 9.0;
const WIDTH: f32 = 1.5;
/// Round what has no model, in world units.
const GLYPH: Bounds = Bounds { min: [-0.3, -0.3, 0.0], max: [0.3, 0.3, 0.6] };

/// Where the box `local` round `marker` is on the picture. None behind the
/// eye or off the picture's edges.
fn frame(picture: &Picture, marker: &Marker, local: &Bounds) -> Option<[f32; 4]> {
    let round = box_corners(marker, local)
        .into_iter()
        .filter_map(|corner| picture.at(corner))
        .fold(None, |r: Option<[f32; 4]>, p| {
            let r = r.unwrap_or([p[0], p[1], p[0], p[1]]);
            Some([r[0].min(p[0]), r[1].min(p[1]), r[2].max(p[0]), r[3].max(p[1])])
        })?;
    let r = gizmo_look::at_least(round, 2.0 * LEAST);
    let ([x, y], [w, h]) = (picture.origin, picture.size);
    (r[2] >= x && r[0] <= x + w && r[3] >= y && r[1] <= y + h).then_some(r)
}

/// The frames, over the picture at `rect` (origin and size).
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, camera: &Camera, rect: [f32; 4]) {
    if desk.highlighted.is_empty() {
        return;
    }
    let (origin, size) = ([rect[0], rect[1]], [rect[2], rect[3]]);
    let picture = Picture::new(camera, origin, size);
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    for m in desk.session.markers().iter().filter(|m| desk.highlighted.contains(&(m.block, m.index))) {
        let local = desk.session.placement_bounds(m).unwrap_or(GLYPH);
        if let Some(r) = frame(&picture, m, &local) {
            gizmo_look::draw_bracket(&list, r, theme::WARN, WIDTH);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use scenario_edit::BlockKind;

    #[test]
    fn a_placement_has_a_frame_that_is_found_from_afar_and_none_behind_the_eye() {
        let camera = Camera::default();
        let picture = Picture::new(&camera, [100.0, 50.0], [800.0, 600.0]);
        let at = |position| Marker {
            block: BlockKind::Weapons,
            index: 0,
            position,
            axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            scale: 1.0,
            object: None,
        };
        let ahead = |by: f32| {
            let eye = camera.eye();
            std::array::from_fn(|k| eye[k] + (camera.target[k] - eye[k]) * by)
        };
        let r = frame(&picture, &at(ahead(0.5)), &GLYPH).unwrap();
        assert!(r[0] < 500.0 && r[2] > 500.0 && r[1] < 350.0 && r[3] > 350.0, "round the middle of the picture: {r:?}");
        let far = frame(&picture, &at(ahead(400.0)), &GLYPH).unwrap();
        assert!((far[2] - far[0] - 2.0 * LEAST).abs() < 0.01, "no smaller than it can be seen: {far:?}");
        assert_eq!(frame(&picture, &at(ahead(-3.0)), &GLYPH), None);
    }
}
