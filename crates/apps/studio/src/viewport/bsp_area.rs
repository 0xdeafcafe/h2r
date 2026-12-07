//! The geometry mode's picture of BSP areas (docs/tools/mesh-edit/modeling.md,
//! "Picking an area"): the pointer picks the one cluster under it, the
//! hovered area gets one thin outline and a one-line name chip at the
//! cursor, the selected one a solid outline and a line at the bottom of
//! the viewport. Nothing else is boxed. The picking, names and outline
//! are `geometry_edit::areas`; the state is `app::bsp_areas`.

use dear_imgui_rs::Ui;
use geometry_edit::Target;
use geometry_edit::areas::{self, AreaGeom};
use scenario_edit::geometry::Camera;

use super::{Pointer, Press, ViewportView};
use crate::app::bsp_areas::{AreaAction, AreaMode};
use crate::app::bsp_edit::BspAction;
use crate::app::level_tab::LevelTab;
use crate::app::{Action, App};

/// The Map home's Geometry tool is the one shown: a click in the World
/// edits the level's geometry.
pub(crate) fn bsp_tab(app: &App) -> bool {
    app.level_tab() == Some(LevelTab::Geometry)
}

/// The hovered area's outline: thin and light.
const HOVER: [f32; 4] = [1.0, 1.0, 1.0, 0.85];
/// The selected area's outline: solid, in the accent.
const SELECTED: [f32; 4] = [0.30, 0.62, 1.0, 1.0];
const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// The most vertices one outline projects; a bigger area is sampled.
const OUTLINE_POINTS: usize = 3000;

/// The screen points of the area's vertices, sampled down to
/// [`OUTLINE_POINTS`], for its outline.
fn screen_points(g: &AreaGeom, camera: &Camera, aspect: f32, origin: [f32; 2], size: [f32; 2]) -> Vec<[f32; 2]> {
    let step = (g.tris.len() * 3).div_ceil(OUTLINE_POINTS).max(1);
    g.tris
        .iter()
        .flatten()
        .step_by(step)
        .filter_map(|p| camera.project(*p, aspect))
        .map(|s| [origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
        .collect()
}

impl ViewportView {
    /// One frame of the pointer in the geometry mode with nothing open:
    /// the area under it becomes the hover, and a press selects it (and
    /// opens it for editing); a press on nothing clears the selection.
    pub(crate) fn area_input(&mut self, app: &mut App, pointer: &Pointer, press: Press, actions: &mut Vec<Action>) {
        if !pointer.uv.iter().all(|c| (0.0..=1.0).contains(c)) {
            app.clear_area_hover();
            return;
        }
        let hit = app.hover_area(pointer.ray.origin, pointer.ray.dir);
        if !press.pressed {
            return;
        }
        // In the BSP tab one click opens the area and picks its element
        // under the pointer (docs/apps/studio/bsp-editing.md).
        if bsp_tab(app) && hit.is_some() {
            actions.push(Action::Bsp(BspAction::Pick {
                origin: pointer.ray.origin,
                dir: pointer.ray.dir,
                extend: press.extend,
                mode: None,
            }));
        } else {
            actions.push(Action::Area(AreaAction::Select(hit.map(|h| h.0))));
        }
    }

    /// The hovered and selected areas over the picture drawn by `camera`.
    pub(crate) fn area_overlay(&self, ui: &Ui, app: &App, camera: &Camera, origin: [f32; 2], size: [f32; 2]) {
        if app.areas.mode != AreaMode::Geometry && !bsp_tab(app) {
            return;
        }
        let aspect = size[0] / size[1].max(1.0);
        let list = ui.get_window_draw_list();
        let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
        let outline = |t: Target, colour: [f32; 4], width: f32| {
            let Some(g) = app.areas.geom(t) else {
                return;
            };
            let hull = areas::convex_hull(&screen_points(g, camera, aspect, origin, size));
            for k in 0..hull.len() {
                list.add_line(hull[k], hull[(k + 1) % hull.len()], colour).thickness(width).build();
            }
        };
        let chip = |at: [f32; 2], text: &str| {
            let [w, h] = ui.calc_text_size(text);
            list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], CHIP_FILL)
                .filled(true)
                .rounding(4.0)
                .build();
            list.add_text(at, CHIP_TEXT, text);
        };
        if let Some(t) = app.areas.selected {
            outline(t, SELECTED, 2.5);
        }
        if let Some(t) = app.areas.hover.filter(|t| Some(*t) != app.areas.selected) {
            outline(t, HOVER, 1.0);
        }
        // What a click picks, at the cursor.
        if let Some(text) = app.areas.hover.and_then(|t| app.areas.chip(t)) {
            let m = ui.io().mouse_pos();
            chip([m[0] + 14.0, m[1] + 16.0], &text);
        }
        // What is selected, and what to do, along the bottom.
        let text = match app.areas.selected.and_then(|t| app.areas.chip(t)) {
            Some(chip) => format!("Selected: {chip}"),
            None => "Edit geometry: click an area to pick it".to_owned(),
        };
        chip([origin[0] + 10.0, origin[1] + size[1] - 26.0], &text);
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
