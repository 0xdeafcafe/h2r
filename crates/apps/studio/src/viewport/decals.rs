//! The level's placed decals in the viewport (docs/apps/studio/rich-editors.md,
//! "Effects, particles, decals and sky"): while a `deca` is shown in the
//! Tags tool (its **Decal** tab or fields), every place the open level
//! puts it (`scnr` `decals`, `app::fx::level_decals`) is marked with its
//! way it faces; while the scenario's `decals[i]` is shown,
//! that one is. Nothing else draws, so the level stays clean.
use dear_imgui_rs::Ui;
use scenario_edit::geometry::Camera;

use super::desk::Desk;
use crate::app::fx;
use crate::theme;

/// The decals to mark: those of the shown `deca`, or the shown element of
/// the scenario's `decals`.
fn marked(desk: &Desk<'_>) -> Vec<(fx::Placed, f32)> {
    // The Tags tool's ids are the browsed map's while one is browsed.
    if desk.browsing.is_some() {
        return Vec::new();
    }
    let Some((nav, shown)) = desk.location().and_then(|nav| Some((nav, nav.tag()?))) else {
        return Vec::new();
    };
    let doc = desk.tags;
    let Some(entry) = doc.tag(shown) else {
        return Vec::new();
    };
    let all = || fx::level_decals(doc);
    if entry.group == fx::DECA {
        let radius = match fx::read(doc, shown) {
            Ok(fx::Read::Decal(d)) => d.radius[1].max(d.radius[0]),
            _ => 0.25,
        };
        let radius = if radius.is_finite() && radius > 0.0 { radius } else { 0.25 };
        return all()
            .into_iter()
            .filter(|p| p.decal == shown)
            .map(|p| (p, radius))
            .collect();
    }
    if entry.group == fx::SCNR {
        let index = nav
            .path
            .as_deref()
            .or(nav.element.as_deref())
            .and_then(|p| p.strip_prefix("decals["))
            .and_then(|p| p.split(']').next())
            .and_then(|i| i.parse::<u32>().ok());
        if let Some(i) = index {
            return all()
                .into_iter()
                .filter(|p| p.index == i)
                .map(|p| (p, 0.25))
                .collect();
        }
    }
    Vec::new()
}

/// The marked decals in world space, for the game to draw
/// (`super::world_marks`): the line along the facing of
/// [`overlay`].
pub(super) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    for (p, r) in marked(desk) {
        let n = p.normal();
        let tip: [f32; 3] = std::array::from_fn(|i| p.position[i] + n[i] * r.max(0.25));
        marks.line(p.position, tip, theme::WARN, 1.5);
    }
}

/// Draw the marked decals over the viewport image at `rect` (origin and
/// size) with their facing and index.
pub(super) fn overlay(ui: &Ui, desk: &Desk<'_>, cam: &Camera, rect: [f32; 4], by_game: bool) {
    let marked = marked(desk);
    if marked.is_empty() {
        return;
    }
    let aspect = rect[2] / rect[3].max(1.0);
    let screen = |p: [f32; 3]| {
        cam.project(p, aspect)
            .map(|[x, y]| [rect[0] + x * rect[2], rect[1] + y * rect[3]])
    };
    let dl = ui.get_window_draw_list();
    let _clip = dl.push_clip_rect([rect[0], rect[1]], [rect[0] + rect[2], rect[1] + rect[3]], true);
    for (p, r) in &marked {
        let n = p.normal();
        let tip: [f32; 3] = std::array::from_fn(|i| p.position[i] + n[i] * r.max(0.25));
        if let (Some(a), Some(b)) = (screen(p.position), screen(tip)) {
            if !by_game {
                dl.add_line(a, b, theme::WARN).thickness(1.5).build();
            }
            dl.add_text([a[0] + 6.0, a[1] - 16.0], theme::ACCENT, format!("decal {}", p.index));
        }
    }
}
