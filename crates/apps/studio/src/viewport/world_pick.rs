//! Anything drawn under the pointer (docs/apps/studio/world-pick.md): the
//! paired game's `world.pick` record for the pointer's point
//! (`app::world_pick`), outlined from the geometry of the cluster, instance
//! or decal, with a chip naming it at the cursor. A click on nothing of
//! Studio's own selects the record and opens its source in the Inspector.

use dear_imgui_rs::Ui;
use scenario_edit::geometry::Camera;

use super::{Over, Pointer, StageAction};
use super::bsp_area::{self, AreaOutline, AreaOutlines, CHIP_FILL, CHIP_TEXT};
use super::picture_depth::Depth;
use super::selection_outline::Style;
use super::stage::Stage;
use agent_proto_render::{PickKind, PickRecord};
use crate::app::world_pick::Source;

/// The hover and the pick over the picture. `live` is a free pointer over it.
pub(super) fn overlay(
    outlines: &mut AreaOutlines,
    ui: &Ui,
    stage: &mut dyn Stage,
    over: &Over<'_>,
    uv: [f32; 2],
    live: bool,
    depth: Option<&Depth>,
) {
    let (origin, size, camera) = (over.origin, over.size, over.camera);
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    if let Some(p) = stage.live().and_then(|live| live.picked()).cloned() {
        draw_record(&mut outlines.selected, ui, stage, camera, over.rect(), &p.source, &p.record, Style::Selected, depth);
    }
    if !live {
        return;
    }
    let Some(game) = stage.live_mut() else { return };
    let Some(record) = game.seen_at(uv).cloned() else { return };
    let source = game.source_of(&record);
    let picked = game.picked().is_some_and(|p| same_owner(&p.record, &record));
    if !picked {
        draw_record(&mut outlines.hovered, ui, stage, camera, over.rect(), &source, &record, Style::Hovered, depth);
    }
    // What a click picks, at the cursor.
    let text = if source.label.is_empty() { record.label.clone() } else { source.label.clone() };
    let m = ui.io().mouse_pos();
    let at = [m[0] + 14.0, m[1] + 16.0];
    let [w, h] = ui.calc_text_size(&text);
    list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], CHIP_FILL).filled(true).rounding(4.0).build();
    list.add_text(at, CHIP_TEXT, &text);
}

fn same_owner(a: &PickRecord, b: &PickRecord) -> bool {
    a.key == b.key || (a.kind == b.kind && a.bsp == b.bsp && match a.pick_kind() {
        Some(PickKind::Cluster) => a.cluster == b.cluster,
        Some(PickKind::Instance) => a.instance == b.instance,
        _ => false,
    })
}

fn draw_record(
    outline: &mut AreaOutline,
    ui: &Ui,
    stage: &mut dyn Stage,
    camera: &Camera,
    rect: [f32; 4],
    source: &Source,
    record: &PickRecord,
    style: Style,
    depth: Option<&Depth>,
) {
    if !record.quads.is_empty() {
        use std::hash::{DefaultHasher, Hash, Hasher};
        let mut key = DefaultHasher::new();
        stage.desk().session.world_rev().hash(&mut key);
        record.id.hash(&mut key);
        for quad in &record.quads {
            quad.map(|p| p.map(f32::to_bits)).hash(&mut key);
        }
        let triangles = record.quads.iter().flat_map(|&[a, b, c, d]| [[a, b, c], [a, c, d]]);
        bsp_area::draw_triangles(&mut outline.mask, ui, camera, rect, key.finish(), style, depth, || triangles);
        return;
    }
    if let Some(target) = source.area {
        if stage.desk().areas.mode != crate::app::bsp_areas::AreaMode::Objects {
            return;
        }
        if target.kind == geometry_edit::TargetKind::Cluster {
            let desk = stage.desk_mut();
            desk.areas.geoms(desk.session);
        }
        let part = record.part.filter(|_| record.pick_kind() == Some(PickKind::Water));
        outline.draw(ui, &stage.desk(), camera, rect, (target, record.instance, part), style, depth);
    } else if record.pick_kind().is_some_and(PickKind::point_like) {
        draw_point(&mut outline.mask, ui, camera, rect, record, style, depth);
    }
}

fn draw_point(
    outline: &mut super::selection_outline::Outline,
    ui: &Ui,
    camera: &Camera,
    rect: [f32; 4],
    record: &PickRecord,
    style: Style,
    depth: Option<&Depth>,
) {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let [_, _, w, h] = rect;
    let [x, y, z] = record.point;
    let center = scenario_edit::geometry::transform(&camera.view_proj(w / h.max(1.0)), [x, y, z, 1.0]);
    if center[3] <= 0.0 {
        return;
    }
    let shown = depth.is_none_or(|d| d.visible_clip(center));
    let mut key = DefaultHasher::new();
    center.map(f32::to_bits).hash(&mut key);
    shown.hash(&mut key);
    outline.update(key.finish(), [w.round().max(1.0) as u32, h.round().max(1.0) as u32], |outline| {
        outline.enable_depth();
        outline.push_disc(center, 9.0);
        outline.apply_visibility(|_| shown);
    });
    outline.draw(ui, rect, style);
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
    let Some(seen) = live.taken_at(pointer.uv) else {
        if live.hovering() {
            live.click_at(pointer.uv);
        } else {
            live.drop_pick();
        }
        return;
    };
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
