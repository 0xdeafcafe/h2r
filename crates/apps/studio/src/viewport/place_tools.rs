//! Scatter and the launcher over the World (docs/apps/studio/editor-scenario.md,
//! "Scatter" and "Launchers"): the scatter's area and its points before
//! they are placed, and the selected launcher's arc with its landing
//! marker and apex handle. The pointer draws a box or a circle on the
//! level, paints with the brush, sets the launcher's target with a click,
//! and drags the landing marker (the arc solves again under it) or the apex
//! handle (up and down). The state and the writes are `app::place_tools` and
//! `app::brush_tool`.

use dear_imgui_rs::{Key, MouseButton, Ui};
use scenario_edit::geometry::{self, Camera, Vec3};

use super::desk::{Desk, DeskMut};
use super::scatter::{Point, Region};
use super::{Pointer, Press, launch};
use crate::app::brush_tool;
use crate::app::place_tools::{AreaKind, Handle};

const ACCENT: [f32; 4] = crate::theme::ACCENT;
const POINT: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
const ARC: [f32; 4] = [0.55, 0.90, 0.60, 0.95];
const BLOCKED: [f32; 4] = [1.0, 0.35, 0.30, 0.95];
const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// How near a handle the pointer is to take it, pixels.
const HANDLE_REACH: f32 = 9.0;
/// How far under and over the drawn box's corners the ground may be.
const BOX_BELOW: f32 = 2.0;
const BOX_ABOVE: f32 = 6.0;

/// World points to screen points on the picture.
struct Screen<'a> {
    camera: &'a Camera,
    aspect: f32,
    origin: [f32; 2],
    size: [f32; 2],
}

impl Screen<'_> {
    fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let s = self.camera.project(p, self.aspect)?;
        Some([self.origin[0] + s[0] * self.size[0], self.origin[1] + s[1] * self.size[1]])
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// The area a drag from `from` to `to` draws.
pub(crate) fn drawn_region(kind: AreaKind, from: Vec3, to: Vec3) -> Option<Region> {
    match kind {
        AreaKind::Box => Some(Region::Box {
            min: [from[0].min(to[0]), from[1].min(to[1]), from[2].min(to[2]) - BOX_BELOW],
            max: [from[0].max(to[0]), from[1].max(to[1]), from[2].max(to[2]) + BOX_ABOVE],
        }),
        AreaKind::Circle => {
            let radius = (to[0] - from[0]).hypot(to[1] - from[1]);
            Some(Region::Circle { center: from, radius, height: radius.max(BOX_ABOVE) })
        }
        AreaKind::Volume | AreaKind::Flag | AreaKind::Brush => None,
    }
}

/// The pointer while the brush is in hand: it shows what a touch would lay
/// where it rests, a press starts a stroke, a drag paints on, the release
/// places it and Escape drops it. `at` is where the pointer meets the level.
/// Answers whether the brush took the pointer.
pub(crate) fn brush_input(desk: &mut DeskMut<'_>, at: Option<Vec3>, press: Press, inside: bool, down: bool) -> bool {
    if desk.place_tools.scatter.brush.painting() {
        if press.cancel {
            desk.place_tools.scatter.brush.put_away();
            return true;
        }
        if let Some(at) = at {
            desk.brush_drag(at);
        }
        if press.released || !down {
            desk.brush_up();
        }
        crate::perf::keep_drawing("brush stroke");
        return true;
    }
    let at = at.filter(|_| inside);
    if press.pressed && let Some(at) = at {
        desk.brush_down(at);
        return true;
    }
    desk.brush_over(at);
    false
}

/// The pointer while the eraser is in hand: a drag marks the plants it goes
/// over, the release takes them off and Escape leaves them.
pub(crate) fn rub_input(desk: &mut DeskMut<'_>, at: Option<Vec3>, press: Press, inside: bool, down: bool) -> bool {
    let brush = &mut desk.place_tools.scatter.brush;
    if brush.painting() {
        if press.cancel {
            brush.put_away();
            return true;
        }
        if let Some(at) = at {
            brush.rub(at);
        }
        if press.released || !down {
            desk.plants_rubbed();
        }
        crate::perf::keep_drawing("eraser stroke");
        return true;
    }
    let at = at.filter(|_| inside);
    if press.pressed && let Some(at) = at {
        brush.rub(at);
        return true;
    }
    desk.brush_over(at);
    false
}

/// The point on the vertical line through `at` nearest the pointer's ray.
fn on_vertical(pointer: &Pointer, at: Vec3) -> f32 {
    let (o, d) = (pointer.ray.origin, pointer.ray.dir);
    // Closest points of o + t·d and at + s·z.
    let w = geometry::sub(o, at);
    let (b, dd) = (d[2], geometry::dot(d, d));
    let (dw, zw) = (geometry::dot(d, w), w[2]);
    let den = dd - b * b;
    if den.abs() < 1e-6 {
        return at[2];
    }
    at[2] + (dd * zw - b * dw) / den
}

/// The pointer while Scatter is armed or the launcher's arc is shown.
/// Answers whether the tools took it (the ordinary tools then skip this
/// frame).
pub(crate) fn input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let down = ui.is_mouse_down(MouseButton::Left);
    let hit = || desk.session.surface_hit_visible(&pointer.ray, desk.layers);

    // The launcher: pick a target, or drag a handle.
    let launcher = desk.place_tools.launcher;
    if launcher.picking && press.cancel {
        desk.place_tools.launcher.picking = false;
        return true;
    }
    if launcher.picking && press.pressed && inside {
        if let Some(at) = hit() {
            desk.place_tools.launcher.of = desk.session.selected();
            desk.place_tools.launcher.target = Some(at);
            desk.place_tools.launcher.picking = false;
        }
        return true;
    }
    if let Some(handle) = launcher.dragging {
        if press.released || !down {
            desk.place_tools.launcher.dragging = None;
        } else if let (Some(target), Some(t)) = (launcher.target, desk.session.selected_transform()) {
            match handle {
                Handle::Landing => {
                    if let Some(at) = hit() {
                        desk.place_tools.launcher.target = Some(at);
                    }
                }
                Handle::Apex => {
                    let from = launch::launch_point(desk.session.world().0, t.position);
                    let mid = geometry::scale(geometry::add(from, target), 0.5);
                    let z = on_vertical(pointer, mid);
                    let over = (z - from[2].max(target[2])).max(launch::MIN_APEX);
                    desk.place_tools.launcher.apex = Some(over);
                }
            }
        }
        crate::perf::keep_drawing("launcher handle");
        return true;
    }
    let shown = desk.place_tools.shown_launcher(desk.session.selected()).is_some();
    if press.pressed && inside && shown
        && let Some(target) = launcher.target
        && let Some(t) = desk.session.selected_transform()
        && let Ok(plan) = desk.read().launcher_plan(t.position, t.ypr()[0], target, launcher.apex, launcher.axis, launch::GRAVITY)
    {
        let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
        let on = |p: Vec3| {
            pointer
                .camera
                .project(p, pointer.aspect)
                .is_some_and(|s| dist([s[0] * size[0], s[1] * size[1]], here) <= HANDLE_REACH)
        };
        let apex = apex_point(&plan.launch);
        let handle = if on(target) {
            Some(Handle::Landing)
        } else if on(apex) {
            Some(Handle::Apex)
        } else {
            None
        };
        if handle.is_some() {
            desk.place_tools.launcher.dragging = handle;
            return true;
        }
    }

    // Scatter: paint, or drag a box or a circle on the level.
    if desk.place_tools.scatter.brushing() {
        let at = hit();
        desk.place_tools.scatter.brush.eye = Some(pointer.ray.origin);
        let erase = desk.place_tools.scatter.brush.erase;
        let io = ui.io();
        if inside && ui.is_window_focused() && !down && !erase && !desk.place_tools.scatter.brush.painting()
            && !io.want_text_input() && !io.key_ctrl() && !io.key_super()
            && let Some(at) = at
            && desk.terrain.things == Some(true)
            && (ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false))
        {
            desk.brush_down(at);
            desk.brush_up();
            return true;
        }
        return if erase { rub_input(desk, at, press, inside, down) } else { brush_input(desk, at, press, inside, down) };
    }
    desk.place_tools.scatter.brush.put_away();
    let tool = &desk.place_tools.scatter;
    if !tool.armed || !matches!(tool.kind, AreaKind::Box | AreaKind::Circle) {
        return false;
    }
    let kind = tool.kind;
    if let Some(from) = tool.drawing {
        if let Some(to) = hit() {
            desk.place_tools.scatter.region = drawn_region(kind, from, to);
        }
        if press.released || !down {
            desk.place_tools.scatter.drawing = None;
        }
        crate::perf::keep_drawing("scatter area");
        return true;
    }
    if press.pressed && inside
        && let Some(at) = hit()
    {
        desk.place_tools.scatter.drawing = Some(at);
        desk.place_tools.scatter.region = drawn_region(kind, at, at);
        return true;
    }
    false
}

/// The apex of the arc: halfway across, at its height.
fn apex_point(l: &launch::Launch) -> Vec3 {
    // The highest point is where the vertical speed (less the half tick
    // the solve adds) runs out.
    let up = l.velocity[2] - l.gravity * launch::TICK / 2.0;
    let t = (up / l.gravity).max(0.0);
    [l.from[0] + l.velocity[0] * t, l.from[1] + l.velocity[1] * t, l.apex]
}

/// The scatter's area and points, and the launcher's arc, in world space
/// for the game to draw (`super::world_marks`): the area's outline, a dot
/// and a facing line for each point, the arc (red from where it hits the
/// level) and a ring where it is blocked. The landing marker and the apex
/// handle stay Studio's: the pointer drags them ([`overlay`]).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    // A rock shows as itself once it is built in.
    for (at, radius) in desk.place_tools.rocks.marks() {
        marks.ring(at, radius.max(0.1), POINT, 2.0);
        marks.dot(at, 0.05, POINT);
    }
    if desk.place_tools.scatter.brushing() {
        let brush = &desk.place_tools.scatter.brush;
        if let Some(region) = rubbing(brush) {
            marks.polyline(&region.outline(), true, BLOCKED, 2.0);
        } else if let Some(painting) = brush.shown() {
            marks.polyline(&painting.outline(), true, ACCENT, 2.0);
            points_world(&desk.points_marked(), marks);
        }
        for (at, goes) in desk.plants_marked() {
            marks.dot(at, 0.04, if goes { BLOCKED } else { ARC });
        }
    }
    if desk.place_tools.scatter.armed
        && let Some(region) = desk.place_tools.scatter.region.as_ref()
    {
        marks.polyline(&region.outline(), true, ACCENT, 2.0);
        if let Some(points) = desk.place_tools.scatter.preview_made() {
            points_world(&points.points, marks);
        }
    }
    let launcher = desk.place_tools.launcher;
    let shown = desk.place_tools.shown_launcher(desk.session.selected()).is_some();
    if let (true, Some(target), Some(t)) = (shown, launcher.target, desk.session.selected_transform())
        && let Ok(plan) = desk.launcher_plan(t.position, t.ypr()[0], target, launcher.apex, launcher.axis, launch::GRAVITY)
    {
        let red_from = plan.clearance.blocked.map_or(usize::MAX, |(i, _)| i);
        for (i, seg) in plan.path.windows(2).enumerate() {
            marks.line(seg[0], seg[1], if i >= red_from { BLOCKED } else { ARC }, 2.0);
        }
        if let Some((_, at)) = plan.clearance.blocked {
            marks.ring(at, 0.3, BLOCKED, 2.0);
        }
    }
}

/// What the eraser goes over, while it is in hand.
fn rubbing(brush: &brush_tool::BrushTool) -> Option<Region> {
    let at = brush.at().filter(|_| brush.erase)?;
    let line = if brush.rubbed().is_empty() { std::slice::from_ref(&at) } else { brush.rubbed() };
    Some(Region::stroke(line, brush.radius, brush_tool::reach(brush.radius)))
}

/// A dot and a facing line for each point.
fn points_world(points: &[Point], marks: &mut super::world_marks::Marks) {
    for p in points {
        marks.dot(p.at, 0.05, POINT);
        marks.line(p.at, tip(p), POINT, 1.0);
    }
}

/// The end of a point's facing line.
fn tip(p: &Point) -> Vec3 {
    geometry::add(p.at, geometry::scale(geometry::rotation(p.ypr)[0], 0.4))
}

/// The scatter's area and points, and the launcher's arc, over the
/// picture `camera` drew.
pub(crate) fn overlay(ui: &Ui, desk: &mut DeskMut<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let mut chips: Vec<String> = Vec::new();
    let outlined = |outline: Vec<Vec3>| {
        let outline: Vec<[f32; 2]> = outline.into_iter().filter_map(|p| s.at(p)).collect();
        for w in 0..outline.len() {
            let (a, b) = (outline[w], outline[(w + 1) % outline.len()]);
            list.add_line(a, b, ACCENT).thickness(2.0).build();
        }
    };
    let dotted = |points: &[Point]| {
        for p in points {
            if let Some(c) = s.at(p.at) {
                list.add_circle(c, 3.0, POINT).filled(true).build();
                if let Some(tip) = s.at(tip(p)) {
                    list.add_line(c, tip, POINT).thickness(1.0).build();
                }
            }
        }
    };

    if !by_game {
        for (at, radius) in desk.place_tools.rocks.marks() {
            let ring: Vec<[f32; 2]> = Region::stroke(&[at], radius.max(0.1), 0.0).outline().into_iter().filter_map(|p| s.at(p)).collect();
            for w in 0..ring.len() {
                list.add_line(ring[w], ring[(w + 1) % ring.len()], POINT).thickness(2.0).build();
            }
        }
    }
    if desk.place_tools.scatter.brushing() {
        if !desk.place_tools.scatter.brush.erase {
            desk.brush_rest();
        }
        if !by_game {
            for (at, goes) in desk.read().plants_marked() {
                if let Some(c) = s.at(at) {
                    list.add_circle(c, 2.0, if goes { BLOCKED } else { ARC }).filled(true).build();
                }
            }
        }
        let brush = &desk.place_tools.scatter.brush;
        if let Some(region) = rubbing(brush) {
            if !by_game {
                outlined(region.outline());
            }
            let goes = desk.read().plants_marked().iter().filter(|(_, goes)| *goes).count();
            chips.push(format!("Eraser: {goes} plants (Esc leaves them)"));
        } else if let Some(painting) = brush.shown() {
            if !by_game {
                outlined(painting.outline());
                dotted(&desk.read().points_marked());
            }
            chips.push(brush_tool::said(painting, brush.painting()));
        } else if let Some(why) = brush.problem() {
            chips.push(format!("Brush: {why}"));
        }
    }

    if desk.place_tools.scatter.armed
        && let Some(region) = desk.place_tools.scatter.region.clone()
    {
        if !by_game {
            outlined(region.outline());
        }
        let (count, short) = match desk.scatter_preview() {
            Some(points) => {
                if !by_game {
                    dotted(&points.points);
                }
                (points.points.len(), points.short())
            }
            None => (0, None),
        };
        chips.push(short.unwrap_or_else(|| format!("Scatter: {count} points")));
    }

    let launcher = desk.place_tools.launcher;
    let shown = desk.place_tools.shown_launcher(desk.session.selected()).is_some();
    if let (true, Some(target), Some(t)) = (shown, launcher.target, desk.session.selected_transform()) {
        match desk.read().launcher_plan(t.position, t.ypr()[0], target, launcher.apex, launcher.axis, launch::GRAVITY) {
            Ok(plan) => {
                let red_from = plan.clearance.blocked.map_or(usize::MAX, |(i, _)| i);
                for (i, seg) in plan.path.windows(2).enumerate().filter(|_| !by_game) {
                    if let (Some(a), Some(b)) = (s.at(seg[0]), s.at(seg[1])) {
                        let colour = if i >= red_from { BLOCKED } else { ARC };
                        list.add_line(a, b, colour).thickness(2.0).build();
                    }
                }
                if let Some(c) = s.at(target) {
                    list.add_circle(c, 7.0, ACCENT).thickness(2.0).build();
                    list.add_circle(c, 2.5, ACCENT).filled(true).build();
                    crate::ui::kit::overlay::record_overlay_block("landing marker", [c[0] - 7.0, c[1] - 7.0], [14.0, 14.0]);
                }
                if let Some(c) = s.at(apex_point(&plan.launch)) {
                    list.add_rect([c[0] - 4.0, c[1] - 4.0], [c[0] + 4.0, c[1] + 4.0], ACCENT).filled(true).build();
                    crate::ui::kit::overlay::record_overlay_block("apex handle", [c[0] - 4.0, c[1] - 4.0], [8.0, 8.0]);
                }
                if let Some((_, at)) = plan.clearance.blocked
                    && !by_game
                    && let Some(c) = s.at(at)
                {
                    list.add_circle(c, 5.0, BLOCKED).thickness(2.0).build();
                }
                let l = &plan.launch;
                let mut text = format!("{:.2} wu/s at {:.0}°, {:.2} s", l.speed, l.elevation, l.flight);
                if let Some((_, at)) = plan.clearance.blocked {
                    text.push_str(&format!(" · hits the level at {:.1}, {:.1}, {:.1}", at[0], at[1], at[2]));
                }
                chips.push(text);
            }
            Err(e) => chips.push(format!("Launcher: {e}")),
        }
    } else if launcher.picking {
        chips.push("Click the level where the launch should land (Esc stops)".into());
    }

    let room = (size[0] - 30.0).max(40.0);
    let mut y = origin[1] + size[1] - 26.0;
    for text in chips {
        let shown = crate::ui::kit::overlay::fit_text(ui, &text, room);
        let [w, h] = ui.calc_text_size(&shown);
        let at = [origin[0] + 10.0, y];
        list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], CHIP_FILL)
            .filled(true)
            .rounding(4.0)
            .build();
        list.add_text(at, CHIP_TEXT, &shown);
        crate::ui::kit::overlay::record_overlay(&shown, at, [w, h]);
        y -= 24.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drag_draws_a_box_with_room_for_ground_and_a_circle_from_its_centre() {
        let Some(Region::Box { min, max }) = drawn_region(AreaKind::Box, [4.0, 1.0, 2.0], [0.0, 3.0, 1.0]) else {
            panic!("a box");
        };
        assert_eq!(min, [0.0, 1.0, 1.0 - BOX_BELOW]);
        assert_eq!(max, [4.0, 3.0, 2.0 + BOX_ABOVE]);
        let Some(Region::Circle { center, radius, .. }) = drawn_region(AreaKind::Circle, [1.0, 1.0, 0.0], [4.0, 5.0, 0.0]) else {
            panic!("a circle");
        };
        assert_eq!((center, radius), ([1.0, 1.0, 0.0], 5.0));
        assert!(drawn_region(AreaKind::Volume, [0.0; 3], [1.0; 3]).is_none());
        assert!(drawn_region(AreaKind::Brush, [0.0; 3], [1.0; 3]).is_none());
    }
}
