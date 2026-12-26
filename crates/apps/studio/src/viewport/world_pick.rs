//! Anything drawn under the pointer (docs/apps/studio/world-pick.md): the
//! paired game's `world.pick` record for the pointer's point
//! (`app::world_pick`), drawn as an outline of its cluster or instance,
//! or a ring at its point, with a chip naming it at the cursor; the
//! picked record's area keeps a solid outline. A click on nothing of
//! Studio's own selects the record and opens its source in the Inspector.

use dear_imgui_rs::Ui;
use geometry_edit::Target;
use geometry_edit::areas;
use scenario_edit::geometry::Camera;

use super::{Pointer, StageAction};
use super::bsp_area::{CHIP_FILL, CHIP_TEXT, screen_points};
use super::stage::Stage;
use agent_proto_render::{PickKind, PickRecord};

/// The hovered area's outline keeps this much of its kind's colour.
const HOVER_ALPHA: f32 = 0.85;
/// The ring round a light, flare, object or decal point, in points.
const RING: f32 = 9.0;

/// The hover and the pick over the picture drawn by `camera`. `uv` is
/// the pointer on the picture; `live` that the pointer is over it, free.
pub(super) fn overlay(ui: &Ui, stage: &mut dyn Stage, camera: &Camera, origin: [f32; 2], size: [f32; 2], uv: [f32; 2], live: bool) {
    let aspect = size[0] / size[1].max(1.0);
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let outline = |stage: &mut dyn Stage, t: Target, alpha: f32, width: f32| {
        let desk = stage.desk_mut();
        desk.areas.geoms(desk.session);
        let Some(g) = desk.areas.geom(t) else { return };
        let [r, g2, b, a] = desk.read().geometry_kind(t).outline();
        let hull = areas::convex_hull(&screen_points(g, camera, aspect, origin, size));
        for k in 0..hull.len() {
            list.add_line(hull[k], hull[(k + 1) % hull.len()], [r, g2, b, a * alpha]).thickness(width).build();
        }
    };
    let ring = |r: &PickRecord, colour: [f32; 4]| {
        if let Some(s) = camera.project(r.point, aspect) {
            list.add_circle([origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]], RING, colour).thickness(1.5).build();
        }
    };
    // The pick, while the Inspector still shows it: solid.
    if let Some(p) = stage.live().and_then(|live| live.picked()).cloned() {
        match p.source.area {
            Some(t) if stage.desk().areas.mode == crate::app::bsp_areas::AreaMode::Objects => outline(stage, t, 1.0, 2.5),
            Some(_) => {}
            None => ring(&p.record, crate::theme::TEXT),
        }
    }
    if !live {
        return;
    }
    let Some(game) = stage.live_mut() else { return };
    let Some(record) = game.seen_at(uv).cloned() else {
        return;
    };
    let source = game.source_of(&record);
    let picked = game.picked().is_some_and(|p| p.record.key == record.key);
    match (source.area, record.pick_kind()) {
        (Some(t), _) if !picked => outline(stage, t, HOVER_ALPHA, 1.0),
        (None, Some(k)) if !matches!(k, PickKind::Cluster | PickKind::Instance | PickKind::Water) => {
            ring(&record, crate::theme::BOX_HOVER)
        }
        _ => {}
    }
    // What a click picks, at the cursor.
    let text = if source.label.is_empty() { record.label.clone() } else { source.label.clone() };
    let m = ui.io().mouse_pos();
    let at = [m[0] + 14.0, m[1] + 16.0];
    let [w, h] = ui.calc_text_size(&text);
    list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], CHIP_FILL).filled(true).rounding(4.0).build();
    list.add_text(at, CHIP_TEXT, &text);
}

/// A click that picked nothing of Studio's own (`actions[before..]` is
/// just `Select(None)`): the hovered record under it is selected in its
/// place; a click again on the same spot (`skip`) takes the next record
/// under it. With no answer for the point yet the click is asked of the
/// game and selected when it answers. A click that picked something of
/// Studio's lets go of the pick.
pub(super) fn click(stage: &mut dyn Stage, pointer: &Pointer, skip: usize, actions: &mut Vec<StageAction>, before: usize) {
    let objects = stage.desk().areas.mode == crate::app::bsp_areas::AreaMode::Objects;
    let Some(live) = stage.live_mut() else { return };
    if !matches!(&actions[before..], [StageAction::Select(None)]) {
        live.drop_pick();
        return;
    }
    if !objects {
        return;
    }
    let Some(answer) = live.answer_at(pointer.uv).cloned() else {
        if live.hovering() {
            live.click_at(pointer.uv);
        } else {
            live.drop_pick();
        }
        return;
    };
    let seen: Vec<PickRecord> = answer.hit.iter().chain(answer.under.iter().filter(|r| !r.hidden)).cloned().collect();
    let Some(record) = seen.get(skip % seen.len().max(1)).cloned() else {
        live.drop_pick();
        return;
    };
    if record.pick_kind() == Some(PickKind::Sky) {
        // The viewport's own sky pick answers open sky.
        live.drop_pick();
        return;
    }
    actions.truncate(before);
    let under = seen.into_iter().filter(|r| r.key != record.key).collect();
    live.pick_record(record, under);
}
