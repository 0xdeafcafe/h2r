//! The Path tool over the World (docs/tools/path-array/studio-path-tool.md):
//! a click on the ground adds a point, a drag moves a point or a handle
//! (Shift: its height), Delete takes the picked point out and Enter places
//! the path. A click on a placed path's curve picks it; each gesture on a
//! picked path is written when it ends. The state and the writes are
//! `app::path_tool`, the panel is `ui::path_tool`.

use dear_imgui_rs::{Key, MouseButton, Ui};
use path_array::{ControlPoint, PathRecipe};
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::{Desk, DeskMut};
use super::world_marks::{BOX_EDGES, Marks};
use super::{Pointer, Press};
use crate::app::blockout::{axis_param, ground_hit};
use crate::app::path_tool::{Drag, Grip, PathDoc, is_smooth};
use crate::theme::{ACCENT, DIM, WARN, faded};
use crate::ui::controls;

const CHIP_TEXT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
const CHIP_FILL: [f32; 4] = [0.05, 0.06, 0.08, 0.82];
/// How near a point, a handle or a curve the pointer is to take it, pixels.
const REACH: f32 = 9.0;
/// How far the pointer goes before a press on a point is a drag, pixels.
const SLACK: f32 = 3.0;

/// The picture the overlay is over.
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

/// How far `p` is from the segment `a` to `b`.
fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let whole = dx * dx + dy * dy;
    let t = if whole > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / whole).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, [a[0] + dx * t, a[1] + dy * t])
}

fn small(p: [f64; 3]) -> Vec3 {
    p.map(|n| n as f32)
}

fn plus(a: [f64; 3], b: [f64; 3]) -> Vec3 {
    [0, 1, 2].map(|k| (a[k] + b[k]) as f32)
}

/// The picked point's handles.
fn handles(doc: &PathDoc, point: Option<usize>) -> Vec<(Grip, Vec3)> {
    let Some((i, p)) = point.and_then(|i| Some((i, doc.recipe.points.get(i)?))) else { return Vec::new() };
    [(Grip::In(i), p.handle_in), (Grip::Out(i), p.handle_out)]
        .into_iter()
        .filter(|(_, h)| h.iter().any(|n| n.abs() > 1e-6))
        .map(|(grip, h)| (grip, plus(p.position, h)))
        .collect()
}

/// Move `grip` to `to`. A smooth point's other handle turns with the one
/// moved and keeps its length.
pub(crate) fn move_grip(recipe: &mut PathRecipe, grip: Grip, to: Vec3) {
    let (Grip::Point(i) | Grip::In(i) | Grip::Out(i)) = grip;
    let Some(p) = recipe.points.get_mut(i) else { return };
    let to = to.map(f64::from);
    if matches!(grip, Grip::Point(_)) {
        p.position = to;
        return;
    }
    let smooth = is_smooth(p);
    let arm = [0, 1, 2].map(|k| to[k] - p.position[k]);
    let length = |v: [f64; 3]| v.iter().map(|n| n * n).sum::<f64>().sqrt();
    let turned = |other: [f64; 3]| {
        let (long, reach) = (length(arm), length(other));
        if smooth && long > 1e-6 { arm.map(|n| -n / long * reach) } else { other }
    };
    let ControlPoint { handle_in, handle_out, .. } = p;
    if matches!(grip, Grip::In(_)) {
        (*handle_in, *handle_out) = (arm, turned(*handle_out));
    } else {
        (*handle_in, *handle_out) = (turned(*handle_in), arm);
    }
}

/// Where the pointer puts `grip`: a point on the level, a handle level with
/// itself, and with `lift` straight up or down.
fn follow(desk: &Desk<'_>, pointer: &Pointer, grip: Grip, lift: bool) -> Option<Vec3> {
    let doc = &desk.path_tool.doc;
    let (Grip::Point(i) | Grip::In(i) | Grip::Out(i)) = grip;
    let p = doc.recipe.points.get(i)?;
    let now = match grip {
        Grip::Point(_) => small(p.position),
        Grip::In(_) => plus(p.position, p.handle_in),
        Grip::Out(_) => plus(p.position, p.handle_out),
    };
    if lift {
        let up = axis_param(&pointer.ray, now, [0.0, 0.0, 1.0])?;
        return Some([now[0], now[1], now[2] + up]);
    }
    let level = || ground_hit(&pointer.ray, now[2]);
    match grip {
        Grip::Point(_) => desk.session.surface_hit_visible(&pointer.ray, desk.layers).or_else(level),
        _ => level(),
    }
}

/// The pointer while the Path tool is in hand. Answers whether the tool
/// took it (the ordinary tools then skip this frame).
pub(crate) fn input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !desk.path_tool.on {
        return false;
    }
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    if let Some(drag) = &desk.path_tool.drag {
        let (grip, moving) = (drag.grip, drag.moving || dist(drag.from, here) > SLACK);
        if moving && let Some(to) = follow(&desk.read(), pointer, grip, ui.io().key_shift()) {
            move_grip(&mut desk.path_tool.doc.recipe, grip, to);
        }
        if let Some(drag) = &mut desk.path_tool.drag {
            drag.moving = moving;
        }
        if press.released || !ui.is_mouse_down(MouseButton::Left) {
            let moved = desk.path_tool.drag.take().is_some_and(|d| d.before != desk.path_tool.doc);
            if moved {
                desk.path_tool.touch();
                desk.path_settle();
            }
        }
        crate::perf::keep_drawing("path gesture");
        return true;
    }
    // The panel is the tool's: a click on it draws nothing.
    let mouse = ui.io().mouse_pos();
    if desk.path_tool.panel.is_some_and(|(a, b)| (0..2).all(|k| mouse[k] >= a[k] && mouse[k] <= b[k])) {
        return true;
    }
    if press.cancel || !hovered || !pointer.uv.iter().all(|c| (0.0..=1.0).contains(c)) {
        return false;
    }
    if controls::enter_pressed(ui) && desk.path_tool.id.is_none() {
        if let Err(why) = desk.path_place() {
            desk.error(why);
        }
        return true;
    }
    // With a placement picked in the Scene list, Delete is that one's.
    if !ui.io().want_text_input()
        && (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace))
        && desk.session.selection().is_empty()
    {
        match desk.path_tool.remove_point() {
            Ok(()) => desk.path_settle(),
            Err(why) => desk.info(why),
        }
        return true;
    }
    if !press.pressed {
        return false;
    }

    let spot = |p: Vec3| pointer.camera.project(p, pointer.aspect).map(|s| [s[0] * size[0], s[1] * size[1]]);
    // A handle of the picked point first, as it may lie on another point.
    let doc = &desk.path_tool.doc;
    let points = doc.recipe.points.iter().enumerate().map(|(i, p)| (Grip::Point(i), small(p.position)));
    let grip = handles(doc, desk.path_tool.point)
        .into_iter()
        .chain(points)
        .find(|(_, at)| spot(*at).is_some_and(|s| dist(s, here) <= REACH));
    if let Some((grip, _)) = grip {
        let (Grip::Point(i) | Grip::In(i) | Grip::Out(i)) = grip;
        desk.path_tool.point = Some(i);
        desk.path_tool.drag = Some(Drag { grip, before: desk.path_tool.doc.clone(), from: here, moving: false });
        return true;
    }
    // Another path's curve, unless a new path is being drawn over it.
    let drawing = desk.path_tool.id.is_none() && !desk.path_tool.doc.recipe.points.is_empty();
    if !drawing && !press.extend {
        let near = |line: &[Vec3]| {
            line.windows(2).any(|w| matches!((spot(w[0]), spot(w[1])), (Some(a), Some(b)) if dist_to_segment(here, a, b) <= REACH))
        };
        let t = &desk.path_tool;
        let hit = t.placed().iter().find(|p| near(t.line_of(p))).map(|p| p.id.clone());
        if hit.is_some() || t.id.is_some() {
            if hit != t.id
                && let Err(why) = desk.path_select(hit.as_deref())
            {
                desk.error(why);
            }
            return true;
        }
    }
    // Bare ground, or level with the last point where there is none.
    let last = desk.path_tool.doc.recipe.points.last().map(|p| p.position[2] as f32);
    let at = desk
        .session
        .surface_hit_visible(&pointer.ray, desk.layers)
        .or_else(|| ground_hit(&pointer.ray, last?));
    match at {
        Some(at) => {
            desk.path_tool.push_point(at);
            desk.path_settle();
        }
        None => desk.info("Click on the level: there is no ground there to start a path on"),
    }
    true
}

/// Every line the tool draws in the level: the other paths' curves, the
/// curve in hand, its handles and, until they are placed, its pieces' boxes.
fn lines(desk: &Desk<'_>, mut line: impl FnMut(Vec3, Vec3, [f32; 4], f32)) {
    let t = &desk.path_tool;
    let mut run = |points: &[Vec3], colour, width| {
        for w in points.windows(2) {
            line(w[0], w[1], colour, width);
        }
    };
    for p in t.placed().iter().filter(|p| t.id.as_ref() != Some(&p.id)) {
        run(t.line_of(p), faded(DIM, 0.8), 1.5);
    }
    let Some(preview) = t.preview_made() else { return };
    run(&preview.line, ACCENT, 2.5);
    if let Some(p) = t.point.and_then(|i| t.doc.recipe.points.get(i)) {
        for (_, at) in handles(&t.doc, t.point) {
            run(&[small(p.position), at], faded(ACCENT, 0.7), 1.0);
        }
    }
    // A placed path's pieces are in the picture themselves.
    if t.id.is_none() || t.drag.is_some() || t.dirty {
        let colour = if preview.off().is_some() { WARN } else { faded(ACCENT, 0.6) };
        for corners in &preview.boxes {
            for (a, b) in BOX_EDGES {
                run(&[corners[a], corners[b]], colour, 1.0);
            }
        }
    }
}

/// The curves and the pieces for the game to draw in its own frame
/// (`super::world_marks`).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut Marks) {
    if desk.path_tool.on {
        lines(desk, |a, b, colour, width| marks.line(a, b, colour, width));
    }
}

/// The curves, the points and handles of the path in hand and the hint,
/// over the picture `camera` drew. With the tool away it only follows the
/// open level, so its saved recipes are read as it opens.
pub(crate) fn overlay(ui: &Ui, desk: &mut DeskMut<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    desk.paths_follow();
    if !desk.path_tool.on {
        return;
    }
    desk.path_preview();
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    if !by_game {
        lines(&desk.read(), |a, b, colour, width| {
            if let (Some(a), Some(b)) = (s.at(a), s.at(b)) {
                list.add_line(a, b, colour).thickness(width).build();
            }
        });
    }
    let t = &desk.path_tool;
    for (_, at) in handles(&t.doc, t.point) {
        if let Some(p) = s.at(at) {
            list.add_circle(p, 4.0, ACCENT).filled(true).build();
            controls::record_overlay_block("path handle", [p[0] - 4.0, p[1] - 4.0], [8.0, 8.0]);
        }
    }
    for (i, point) in t.doc.recipe.points.iter().enumerate() {
        let Some(p) = s.at(small(point.position)) else { continue };
        let (r, colour) = if t.point == Some(i) { (6.0, ACCENT) } else { (4.5, CHIP_TEXT) };
        // Round where the curve runs through, square at a corner.
        if is_smooth(point) {
            list.add_circle(p, r, colour).filled(true).build();
        } else {
            list.add_rect([p[0] - r, p[1] - r], [p[0] + r, p[1] + r], colour).filled(true).build();
        }
        controls::record_overlay_block("path point", [p[0] - r, p[1] - r], [2.0 * r, 2.0 * r]);
    }
    // Along the top between the tool strip and the panel, as Water's.
    let left = 10.0 + super::palette::WIDTH + 10.0;
    let right = if t.panel.is_some() { crate::ui::path_tool::PANEL_WIDTH + 20.0 } else { 10.0 };
    let shown = controls::fit_text(ui, &hint(&desk.read()), (size[0] - left - right).max(40.0));
    let [tw, th] = ui.calc_text_size(&shown);
    let at = [origin[0] + left, origin[1] + 10.0];
    list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + tw + 5.0, at[1] + th + 3.0], CHIP_FILL).filled(true).rounding(4.0).build();
    list.add_text(at, CHIP_TEXT, &shown);
    controls::record_overlay(&shown, at, [tw, th]);
}

/// What the next click or key does.
fn hint(desk: &Desk<'_>) -> String {
    let t = &desk.path_tool;
    let n = t.doc.recipe.points.len();
    if t.drag.is_some() {
        return "Hold Shift to move it up or down, Esc puts it back".into();
    }
    if let Some(id) = &t.id {
        return format!("{id}: drag a point, Ctrl or Cmd and a click adds one, Delete removes the picked one");
    }
    match (n, t.preview_made().map(|p| (p.off(), &p.layout))) {
        (0, _) => "Path: click the ground to start one (Esc puts the tool away)".into(),
        (1, _) => "Click again to draw the curve".into(),
        (_, Some((Some(why), _))) => why.to_owned(),
        (_, Some((None, Ok(l)))) => format!("{} pieces on {:.1} wu. Enter places them, a click adds a point", l.placements.len(), l.length),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smooth_points_handles_turn_together_and_a_corners_do_not() {
        let mut recipe = PathRecipe {
            points: vec![ControlPoint::smooth([1.0, 1.0, 0.0], [2.0, 0.0, 0.0]), ControlPoint::corner([9.0, 0.0, 0.0])],
            ..Default::default()
        };
        move_grip(&mut recipe, Grip::Out(0), [1.0, 5.0, 0.0]);
        assert_eq!(recipe.points[0].handle_out, [0.0, 4.0, 0.0]);
        assert_eq!(recipe.points[0].handle_in, [0.0, -2.0, 0.0], "the other keeps its length");
        move_grip(&mut recipe, Grip::In(1), [8.0, 0.0, 0.0]);
        assert_eq!((recipe.points[1].handle_in, recipe.points[1].handle_out), ([-1.0, 0.0, 0.0], [0.0; 3]));
        move_grip(&mut recipe, Grip::Point(1), [7.0, 1.0, 2.0]);
        assert_eq!(recipe.points[1].position, [7.0, 1.0, 2.0]);
        assert_eq!(recipe.points[1].handle_in, [-1.0, 0.0, 0.0], "handles move with their point");
    }

    #[test]
    fn a_curve_is_near_along_its_length_only() {
        let (a, b) = ([0.0, 0.0], [10.0, 0.0]);
        assert_eq!(dist_to_segment([5.0, 3.0], a, b), 3.0);
        assert_eq!(dist_to_segment([14.0, 3.0], a, b), 5.0);
        assert_eq!(dist_to_segment([3.0, 4.0], a, a), 5.0);
    }
}
