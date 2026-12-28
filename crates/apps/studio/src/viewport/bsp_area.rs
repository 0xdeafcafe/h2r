//! The geometry mode's picture of BSP areas (docs/tools/mesh-edit/modeling.md,
//! "Picking an area"): the pointer picks the one cluster under it, the
//! hovered area gets one thin outline and a one-line name chip at the
//! cursor, the selected one a solid outline. What is picked is said by the
//! World's own chip (`ui::screens::world::geometry`). Nothing else is boxed.
//! The picking, names and outline are `geometry_edit::areas`; the state is
//! `app::bsp_areas`.

use dear_imgui_rs::Ui;
use geometry_edit::Target;
use geometry_edit::areas::{self, AreaGeom};
use scenario_edit::geometry::Camera;

use super::desk::{Desk, DeskMut};
use super::{Pointer, Press, StageAction, ViewportView};
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::bsp_edit::BspAction;
use crate::app::geometry_kind::GeometryKind;
use crate::app::level_tab::LevelTab;

/// The Map home's Geometry tool is the one shown: a click in the World
/// edits the level's geometry.
pub(crate) fn bsp_tab(desk: &Desk<'_>) -> bool {
    desk.level_tab == Some(LevelTab::Geometry)
}

/// How much of its kind's colour the hovered area's thin outline keeps.
const HOVER_ALPHA: f32 = 0.85;
/// A chip on the picture: the hover chip here, and the kind labels of edit
/// mode and the sculpt brush.
pub(super) const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
pub(super) const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// The twelve edges of a box, as pairs of corners; corner `i` takes the
/// high value on axis `k` where bit `k` of `i` is set.
const BOX_EDGES: [(usize, usize); 12] =
    [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)];
/// The most vertices one outline projects; a bigger area is sampled.
const OUTLINE_POINTS: usize = 3000;

/// The screen points of the area's vertices, sampled down to
/// [`OUTLINE_POINTS`], for its outline.
pub(super) fn screen_points(g: &AreaGeom, camera: &Camera, aspect: f32, origin: [f32; 2], size: [f32; 2]) -> Vec<[f32; 2]> {
    let step = (g.tris.len() * 3).div_ceil(OUTLINE_POINTS).max(1);
    g.tris
        .iter()
        .flatten()
        .step_by(step)
        .filter_map(|p| camera.project(*p, aspect))
        .map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
        .collect()
}

/// The selected and the hovered area, and the collision box the tool would
/// add, in world space for the game to draw (`super::world_marks`): each
/// area as the box round it, in its kind's colours and the widths
/// [`ViewportView::area_overlay`] outlines it with (that one is the
/// screen-space hull of the area, which has no place in the world).
pub(super) fn world(desk: &Desk<'_>, frame: usize, marks: &mut super::world_marks::Marks) {
    if desk.areas.mode != AreaMode::Geometry && !bsp_tab(desk) {
        return;
    }
    let mut outline = |t: Target, colour: [f32; 4], width: f32| {
        if let Some(g) = desk.areas.geom(t) {
            marks.aabb(g.min, g.max, colour, width);
        }
    };
    if let Some(t) = desk.areas.selected {
        let kind = desk.geometry_kind(t);
        if let Some(second) = kind.second_outline() {
            outline(t, second, 5.0);
        }
        outline(t, kind.outline(), 2.5);
    }
    let hover = desk.areas.hover.or(desk.areas.list_hover_at(frame));
    if let Some(t) = hover.filter(|t| Some(*t) != desk.areas.selected) {
        let [r, g, b, a] = desk.geometry_kind(t).outline();
        outline(t, [r, g, b, a * HOVER_ALPHA], if desk.areas.hover.is_some() { 1.0 } else { 2.0 });
    }
    if let Some((lo, hi)) = desk.areas.box_preview_at(frame) {
        marks.aabb(lo, hi, crate::theme::geo::COLLISION, 2.0);
    }
}

impl ViewportView {
    /// One frame of the pointer in the geometry mode with nothing open:
    /// the area under it becomes the hover, and a press selects it (and
    /// opens it for editing); a press on nothing clears the selection.
    pub(crate) fn area_input(&mut self, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, actions: &mut Vec<StageAction>) {
        if !pointer.uv.iter().all(|c| (0.0..=1.0).contains(c)) {
            desk.areas.hover = None;
            return;
        }
        let hit = desk.areas.hover_at(desk.session, pointer.ray.origin, pointer.ray.dir);
        if !press.pressed {
            return;
        }
        // In the BSP tab one click opens the area and picks its element
        // under the pointer (docs/apps/studio/bsp-editing.md).
        if bsp_tab(&desk.read()) && hit.is_some() {
            actions.push(StageAction::Bsp(BspAction::Pick {
                origin: pointer.ray.origin,
                dir: pointer.ray.dir,
                extend: press.extend,
                mode: None,
            }));
        } else {
            actions.push(StageAction::Area(AreaAction::Select(hit.map(|h| h.0))));
        }
    }

    /// The hovered and selected areas over the picture drawn by `camera`.
    pub(crate) fn area_overlay(&self, ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
        if desk.areas.mode != AreaMode::Geometry && !bsp_tab(desk) {
            return;
        }
        let aspect = size[0] / size[1].max(1.0);
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        let outline = |t: Target, colour: [f32; 4], width: f32| {
            // The game draws it (`world`).
            if by_game {
                return;
            }
            let Some(g) = desk.areas.geom(t) else {
                return;
            };
            let hull = areas::convex_hull(&screen_points(g, camera, aspect, origin, size));
            for k in 0..hull.len() {
                list.add_line(hull[k], hull[(k + 1) % hull.len()], colour).thickness(width).build();
            }
        };
        // A chip leads with its geometry kind's dot (two for both).
        let chip = |at: [f32; 2], text: &str, kind: GeometryKind| {
            let [w, h] = ui.calc_text_size(text);
            let lead = if kind.second_outline().is_some() { 26.0 } else { 16.0 };
            list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + lead + w + 5.0, at[1] + h + 3.0], CHIP_FILL)
                .filled(true)
                .rounding(4.0)
                .build();
            list.add_circle([at[0] + 5.0, at[1] + h * 0.5], 4.0, kind.outline()).filled(true).build();
            if let Some(second) = kind.second_outline() {
                list.add_circle([at[0] + 15.0, at[1] + h * 0.5], 4.0, second).filled(true).build();
            }
            list.add_text([at[0] + lead, at[1]], CHIP_TEXT, text);
        };
        // Each area wears its kind's colours (`app::geometry_kind`): the
        // selected one solid, with collision's line round it when an edit
        // rebuilds collision too; the hovered one thin.
        if let Some(t) = desk.areas.selected {
            let kind = desk.geometry_kind(t);
            if let Some(second) = kind.second_outline() {
                outline(t, second, 5.0);
            }
            outline(t, kind.outline(), 2.5);
        }
        // The area under the pointer, in the World or in the picker's grid.
        let now = ui.frame_count();
        // A whole-level gesture belongs to the edited mesh. Keep the
        // structure list and collision tool's own previews available.
        let under_pointer = desk.areas.hover.filter(|_| desk.bsp.whole.is_none());
        let hover = under_pointer.or(desk.areas.list_hover_at(now));
        if let Some(t) = hover.filter(|t| Some(*t) != desk.areas.selected) {
            let [r, g, b, a] = desk.geometry_kind(t).outline();
            outline(t, [r, g, b, a * HOVER_ALPHA], if under_pointer.is_some() { 1.0 } else { 2.0 });
        }
        // The collision box its tool would add, while the tool is hovered.
        if let Some((lo, hi)) = desk.areas.box_preview_at(now).filter(|_| !by_game) {
            let corner = |i: usize| -> Option<[f32; 2]> {
                let p = std::array::from_fn(|k| if (i >> k) & 1 == 1 { hi[k] } else { lo[k] });
                camera.project(p, aspect).map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
            };
            for (a, b) in BOX_EDGES {
                if let (Some(a), Some(b)) = (corner(a), corner(b)) {
                    list.add_line(a, b, crate::theme::geo::COLLISION).thickness(2.0).build();
                }
            }
        }
        // What a click picks, at the cursor.
        if let Some((t, text)) = under_pointer.and_then(|t| Some((t, desk.areas.chip(t)?))) {
            let kind = desk.geometry_kind(t);
            let m = ui.io().mouse_pos();
            chip([m[0] + 14.0, m[1] + 16.0], &kind.hover_label(&text), kind);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use geometry_edit::TargetKind;
    use map::TagId;

    #[test]
    fn a_big_area_is_sampled_down_for_its_outline() {
        let tri = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let g = AreaGeom::new(Target::new(TargetKind::Cluster, TagId(1), 0), vec![tri; 5000]);
        let camera = Camera { target: [0.3, 0.3, 0.0], distance: 5.0, ..Camera::default() };
        let points = screen_points(&g, &camera, 1.0, [0.0, 0.0], [100.0, 100.0]);
        assert!(!points.is_empty() && points.len() <= OUTLINE_POINTS, "{}", points.len());
    }
}
