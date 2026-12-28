//! The Path tool over the World (docs/tools/path-array/studio-path-tool.md):
//! a click on the ground adds a point, a drag moves a point or a handle
//! (Shift: its height), Delete takes the picked point out and Enter places
//! the path. A click on a placed path's curve picks it; each gesture on a
//! picked path is written when it ends. The state and the writes are
//! `app::path_tool`, the pane is `ui::screens::world::path`.

use dear_imgui_rs::{Key, MouseButton, Ui};
use path_array::{ControlPoint, Curve, PathRecipe};
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::{Desk, DeskMut};
use super::world_marks::Marks;
use super::{Pointer, Press};
use crate::app::path_tool::{Drag, Grip, PathDoc, is_smooth};
use crate::app::rays::{axis_param, ground_hit};
use crate::theme::{self, ACCENT, DIM, WARN, faded};
use crate::ui::kit::{feedback::badge, marks, overlay as overlay_kit, tips::Tip, tokens, touch};

const POINT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];
/// How near a point, a handle or a curve the pointer is to take it, pixels.
const REACH: f32 = 9.0;
/// How far the pointer goes before a press on a point is a drag, pixels.
const SLACK: f32 = 3.0;
const LABEL_HEIGHT: f32 = tokens::size::BUTTON;

/// The picture the overlay is over.
struct Screen<'a> {
    camera: &'a Camera,
    aspect: f32,
    origin: [f32; 2],
    size: [f32; 2],
}

impl Screen<'_> {
    fn uv(&self, p: Vec3) -> Option<[f32; 2]> {
        self.camera.project(p, self.aspect).filter(|s| s.iter().all(|v| v.is_finite()))
    }

    fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let s = self.uv(p)?;
        Some([self.origin[0] + s[0] * self.size[0], self.origin[1] + s[1] * self.size[1]])
    }

    fn contains(&self, at: [f32; 2], size: [f32; 2]) -> bool {
        (0..2).all(|i| at[i] >= self.origin[i] && at[i] + size[i] <= self.origin[i] + self.size[i])
    }
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far `p` is from the segment `a` to `b`.
fn dist_to_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (near, _) = along_segment(p, a, b);
    dist(p, near)
}

fn along_segment(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> ([f32; 2], f32) {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let whole = dx * dx + dy * dy;
    let t = if whole > 0.0 { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / whole).clamp(0.0, 1.0) } else { 0.0 };
    ([a[0] + dx * t, a[1] + dy * t], t)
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

#[derive(Clone, Copy)]
enum Trim {
    Start,
    End,
}

impl Trim {
    const BOTH: [Self; 2] = [Self::Start, Self::End];

    fn id(self) -> &'static str {
        match self {
            Self::Start => "##path-trim-start",
            Self::End => "##path-trim-end",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Start => "Start trim",
            Self::End => "End trim",
        }
    }

    fn offset(self, recipe: &PathRecipe) -> f64 {
        match self {
            Self::Start => recipe.start_offset,
            Self::End => recipe.end_offset,
        }
    }

    /// Convert between the offset from this end and distance from the start.
    fn distance(self, offset: f64, length: f64) -> f64 {
        match self {
            Self::Start => offset,
            Self::End => length - offset,
        }
        .clamp(0.0, length)
    }

    fn set(self, recipe: &mut PathRecipe, length: f64, offset: f64) {
        let value = (offset.clamp(0.0, length) * 1e4).round() / 1e4;
        match self {
            Self::Start => recipe.start_offset = value.min(length),
            Self::End => recipe.end_offset = value.min(length),
        }
    }
}

struct TrimLabel {
    end: Trim,
    at: [f32; 2],
    min: [f32; 2],
    size: [f32; 2],
    text: String,
}

impl TrimLabel {
    fn new(ui: &Ui, screen: &Screen<'_>, curve: &Curve, recipe: &PathRecipe, end: Trim) -> Option<Self> {
        let at = screen.at(small(curve.frame_at(end.distance(end.offset(recipe), curve.length())).position))?;
        if !screen.contains(at, [0.0; 2]) {
            return None;
        }
        let name = match end {
            Trim::Start => "Start",
            Trim::End => "End",
        };
        let text = format!("{name} {:.2}", end.offset(recipe));
        let size = [(ui.calc_text_size(&text)[0].ceil() + 2.0 * tokens::space::WORD).max(LABEL_HEIGHT), LABEL_HEIGHT];
        let margin = 4.0;
        let high = [0, 1].map(|i| screen.origin[i] + screen.size[i] - size[i] - margin);
        let low = screen.origin.map(|v| v + margin);
        if (0..2).any(|i| high[i] < low[i]) {
            return None;
        }
        // The labels straddle the curve even when the two marks share a point.
        let y = match end {
            Trim::Start => at[1] - LABEL_HEIGHT - 8.0,
            Trim::End => at[1] + 8.0,
        };
        let min = [(at[0] - size[0] * 0.5).clamp(low[0], high[0]), y.clamp(low[1], high[1])];
        Some(Self { end, at, min, size, text })
    }

    fn max(&self) -> [f32; 2] {
        [0, 1].map(|i| self.min[i] + self.size[i])
    }

    fn hit(&self, at: [f32; 2]) -> bool {
        let max = self.max();
        (0..2).all(|i| (self.min[i]..=max[i]).contains(&at[i]))
    }
}

fn samples(curve: &Curve, begin: f64, end: f64) -> impl Iterator<Item = (f64, Vec3)> + '_ {
    let resolution = (curve.segment_count() * 32).clamp(32, 1200);
    let count = (((end - begin) / curve.length()) * resolution as f64).ceil().max(1.0) as usize;
    (0..=count).map(move |i| {
        let distance = begin + (end - begin) * i as f64 / count as f64;
        (distance, small(curve.frame_at(distance).position))
    })
}

fn trim_labels(ui: &Ui, screen: &Screen<'_>, curve: &Curve, recipe: &PathRecipe) -> [Option<TrimLabel>; 2] {
    let [start, mut end] = Trim::BOTH.map(|side| TrimLabel::new(ui, screen, curve, recipe, side));
    if let (Some(a), Some(b)) = (&start, &mut end)
        && (0..2).all(|i| a.min[i] < b.max()[i] && b.min[i] < a.max()[i])
    {
        let [right, bottom] = a.max();
        let candidates = [
            [b.min[0], bottom + 2.0],
            [b.min[0], a.min[1] - b.size[1] - 2.0],
            [right + 2.0, b.min[1]],
            [a.min[0] - b.size[0] - 2.0, b.min[1]],
        ];
        if let Some(at) = candidates.into_iter().find(|&at| screen.contains(at, b.size)) {
            b.min = at;
        }
    }
    [start, end]
}

type Projected = (f64, Option<([f32; 2], f32)>);

fn nearest_distance(line: &[Projected], cursor: [f32; 2], previous: f64) -> Option<f64> {
    line.windows(2)
        .filter_map(|pair| {
            let [(a, Some((from, near_w))), (b, Some((to, far_w)))] = [pair[0], pair[1]] else { return None };
            if from == to {
                return None;
            }
            let (near, fraction) = along_segment(cursor, from, to);
            // Screen fractions are perspective-divided. Undo that divide
            // before interpolating distance along the world-space chord.
            let f = f64::from(fraction);
            let (near_w, far_w) = (f64::from(near_w), f64::from(far_w));
            let along = f * near_w / ((1.0 - f) * far_w + f * near_w);
            let distance = a + (b - a) * along;
            // At a crossing, favour the branch already under the handle.
            Some((dist(cursor, near), (distance - previous).abs(), distance))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, _, distance)| distance)
}

/// The viewport's projection for a drag. The app's ordinary path drag
/// owns the document snapshot, so Escape and path changes cancel either.
pub(crate) struct TrimDrag {
    end: Trim,
    mark: [f32; 2],
    pressed_at: [f32; 2],
    length: f64,
    previous: f64,
    line: Vec<Projected>,
}

impl TrimDrag {
    fn new(label: &TrimLabel, curve: &Curve, screen: &Screen<'_>, recipe: &PathRecipe, pressed_at: [f32; 2]) -> Self {
        let length = curve.length();
        let view_proj = screen.camera.view_proj(screen.aspect);
        Self {
            end: label.end,
            mark: label.at,
            pressed_at,
            previous: label.end.distance(label.end.offset(recipe), length),
            length,
            line: samples(curve, 0.0, length).map(|(s, p)| {
                let clip = scenario_edit::geometry::transform(&view_proj, [p[0], p[1], p[2], 1.0]);
                (s, screen.at(p).map(|at| (at, clip[3])))
            }).collect(),
        }
    }

    fn update(&mut self, recipe: &mut PathRecipe, mouse: [f32; 2]) {
        // Keep the grab offset so a press on a label does not shift its mark.
        let at = [0, 1].map(|i| self.mark[i] + mouse[i] - self.pressed_at[i]);
        if let Some(distance) = nearest_distance(&self.line, at, self.previous) {
            self.previous = distance;
            self.end.set(recipe, self.length, self.end.distance(distance, self.length));
        }
    }
}

fn finish_drag(desk: &mut DeskMut<'_>) {
    if desk.path_tool.drag.take().is_some_and(|d| d.before != desk.path_tool.doc) {
        desk.path_tool.touch();
        desk.path_settle();
    }
}

/// The pointer while the Path tool is in hand. Answers whether the tool
/// took it (the ordinary tools then skip this frame).
pub(crate) fn input(
    ui: &Ui,
    desk: &mut DeskMut<'_>,
    pointer: &Pointer,
    press: Press,
    hovered: bool,
    size: [f32; 2],
    trim: &mut Option<TrimDrag>,
) -> bool {
    if !desk.path_tool.on || desk.path_tool.drag.is_none() {
        *trim = None;
    }
    if !desk.path_tool.on {
        return false;
    }
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    if let Some(drag) = &desk.path_tool.drag {
        if press.cancel {
            desk.path_tool.cancel_drag();
            *trim = None;
            return true;
        }
        let travel = dist(drag.from, here);
        let (grip, moving) = (drag.grip, drag.moving || travel > SLACK);
        if moving {
            if let Some(trim) = trim {
                trim.update(&mut desk.path_tool.doc.recipe, here);
            } else if let Some(to) = follow(&desk.read(), pointer, grip, ui.io().key_shift()) {
                move_grip(&mut desk.path_tool.doc.recipe, grip, to);
            }
        }
        if let Some(drag) = &mut desk.path_tool.drag {
            drag.moving = moving;
        }
        if press.released || !ui.is_mouse_down(MouseButton::Left) {
            finish_drag(desk);
            *trim = None;
        }
        crate::perf::keep_drawing("path gesture");
        return true;
    }
    if press.cancel || !hovered || !pointer.uv.iter().all(|c| (0.0..=1.0).contains(c)) {
        return false;
    }
    if crate::ui::kit::popup_anchor::enter_pressed(ui) && desk.path_tool.id.is_none() {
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

    let screen = Screen { camera: &pointer.camera, aspect: pointer.aspect, origin: [0.0; 2], size };
    let spot = |p: Vec3| screen.at(p);
    let doc = &desk.path_tool.doc;
    if let Ok(curve) = doc.recipe.curve()
        && let Some(label) = trim_labels(ui, &screen, &curve, &doc.recipe).into_iter().rev().flatten()
            .find(|label| label.hit(here))
    {
        if !press.released {
            let last = doc.recipe.points.len() - 1;
            let grip = Grip::Point(match label.end { Trim::Start => 0, Trim::End => last });
            *trim = Some(TrimDrag::new(&label, &curve, &screen, &doc.recipe, here));
            desk.path_tool.drag = Some(Drag { grip, before: doc.clone(), from: here, moving: false });
        }
        return true;
    }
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

/// The other paths' curves, the curve in hand and its tangent arms.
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
}

fn trim_lines(curve: &Curve, recipe: &PathRecipe, mut line: impl FnMut(Vec3, Vec3)) {
    let length = curve.length();
    for (begin, end) in [
        (0.0, Trim::Start.distance(recipe.start_offset, length)),
        (Trim::End.distance(recipe.end_offset, length), length),
    ] {
        if end > begin {
            let mut points = samples(curve, begin, end).map(|(_, p)| p);
            let Some(first) = points.next() else { continue };
            let mut last = first;
            for next in points {
                line(last, next);
                last = next;
            }
        }
    }
}

/// The curves and the pieces for the game to draw in its own frame
/// (`super::world_marks`).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut Marks) {
    if desk.path_tool.on {
        super::path_mesh::world(desk, marks);
        lines(desk, |a, b, colour, width| marks.line(a, b, colour, width));
        let recipe = &desk.path_tool.doc.recipe;
        if (recipe.start_offset > 0.0 || recipe.end_offset > 0.0)
            && let Ok(curve) = recipe.curve()
        {
            trim_lines(&curve, recipe, |a, b| marks.line(a, b, WARN, 3.0));
        }
    }
}

/// The curves, points, handles and trim labels of the path in hand,
/// over the picture `camera` drew. With the tool away it only follows the
/// open level, so its saved recipes are read as it opens.
pub(crate) fn overlay(ui: &Ui, desk: &mut DeskMut<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    desk.paths_follow();
    if !desk.path_tool.on {
        return;
    }
    desk.path_preview();
    super::path_mesh::overlay(ui, &desk.read(), camera, origin, size, by_game);
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let paint = theme::paint();
    let _clip = paint.clip(origin, [origin[0] + size[0], origin[1] + size[1]]);
    let over = marks::Over::new(origin, size);
    let t = &desk.path_tool;
    let recipe = &t.doc.recipe;
    let curve = recipe.curve().ok();
    if !by_game {
        let stroke = |a, b, colour, picked| {
            if let (Some(a), Some(b)) = (s.uv(a), s.uv(b)) {
                over.lines(&[[a, b]], colour, picked);
            }
        };
        lines(&desk.read(), |a, b, colour, width| stroke(a, b, colour, width > 1.5));
        if let Some(curve) = &curve {
            trim_lines(curve, recipe, |a, b| stroke(a, b, WARN, true));
        }
    }
    let mut dots = Vec::new();
    for (_, at) in handles(&t.doc, t.point) {
        if let Some(p) = s.at(at) {
            badge::dot(&paint, p, 4.0, theme::ink(ACCENT), true);
            let min = p.map(|x| x - 4.0);
            overlay_kit::record_overlay_block("path handle", min, [8.0; 2]);
            dots.push((min, [8.0; 2]));
        }
    }
    let mut picked = None;
    let mut ask_point = None;
    for (i, point) in recipe.points.iter().enumerate() {
        let Some(p) = s.at(small(point.position)) else { continue };
        let (r, colour) = if t.point == Some(i) {
            picked = Some((i + 1, p));
            (6.0, ACCENT)
        } else {
            (4.5, POINT)
        };
        let min = p.map(|x| x - r);
        if ui.is_window_hovered() && ui.is_mouse_clicked(MouseButton::Right)
            && dist(p, ui.io().mouse_pos()) <= REACH && t.drag.is_none()
        {
            ask_point = Some(i);
        }
        // Round where the curve runs through, square at a corner.
        if is_smooth(point) {
            badge::dot(&paint, p, r, theme::ink(colour), true);
        } else {
            touch::fill(&paint, min, p.map(|x| x + r), colour);
        }
        overlay_kit::record_overlay_block("path point", min, [2.0 * r; 2]);
        dots.push((min, [2.0 * r; 2]));
    }

    let mut nudge = None;
    if let Some(curve) = &curve {
        let cursor = ui.cursor_screen_pos();
        for label in trim_labels(ui, &s, curve, recipe).into_iter().flatten() {
            let end = label.end;
            over.held([0, 1].map(|i| (label.at[i] - origin[i]) / size[i]));
            let tip = Tip::new(end.name(), "Drag along the path or use the arrow keys to change the trim. Hold Shift for finer steps.");
            ui.set_cursor_screen_pos(label.min);
            let hit = touch::touch(ui, end.id(), label.size, &tip);
            touch::plate(&paint, label.min, label.max());
            if hit.hovered || hit.held {
                touch::line(&paint, label.min, label.max(), WARN);
            }
            // Its name is grey and its number gold.
            let (name, number) = label.text.split_once(' ').unwrap_or(("", &label.text));
            let name = format!("{name} ");
            let (left, name_w) = (label.min[0] + tokens::space::WORD, ui.calc_text_size(&name)[0]);
            let room = label.size[0] - 2.0 * tokens::space::WORD + 1.0;
            touch::text(ui, &paint, left, label.min[1], LABEL_HEIGHT, room, tokens::DIM, &name);
            touch::text(ui, &paint, left + name_w, label.min[1], LABEL_HEIGHT, room - name_w, WARN, number);
            hit.ring(ui, &paint, false);
            let text_size = ui.calc_text_size(&label.text);
            let text_at = [label.min[0] + tokens::space::WORD, touch::mid(label.min[1], LABEL_HEIGHT, text_size[1])];
            overlay_kit::record_overlay(&label.text, text_at, text_size);
            dots.push((label.min, label.size));
            if t.drag.is_none() && !ui.io().want_text_input() && !ui.io().key_alt() && !ui.io().key_super() && !ui.io().key_ctrl() {
                let more = hit.key(ui, Key::RightArrow) || hit.key(ui, Key::UpArrow);
                let less = hit.key(ui, Key::LeftArrow) || hit.key(ui, Key::DownArrow);
                if more != less {
                    let step = if ui.io().key_shift() { 0.01 } else { 0.1 };
                    let offset = end.offset(recipe) + if more { step } else { -step };
                    nudge = Some((end, curve.length(), offset));
                }
            }
        }
        ui.set_cursor_screen_pos(cursor);
    }

    if let Some((number, p)) = picked.filter(|(_, p)| s.contains(*p, [0.0; 2])) {
        let text = format!("Point {number} of {}", desk.path_tool.doc.recipe.points.len());
        let size = [badge::width(ui, &text), tokens::size::BADGE];
        let candidates = [
            [p[0] + 9.0, p[1] - size[1] * 0.5],
            [p[0] - size[0] - 9.0, p[1] - size[1] * 0.5],
            [p[0] - size[0] * 0.5, p[1] - size[1] - 8.0],
            [p[0] - size[0] * 0.5, p[1] + 8.0],
            // Past the corner of whatever lies beside it.
            [p[0] + 9.0, p[1] + 8.0],
            [p[0] - size[0] - 9.0, p[1] + 8.0],
            [p[0] + 9.0, p[1] - size[1] - 8.0],
            [p[0] - size[0] - 9.0, p[1] - size[1] - 8.0],
        ];
        if let Some(at) = candidates.into_iter().find(|&at| {
            s.contains(at, size) && dots.iter().all(|&(other, span)| {
                (0..2).any(|i| at[i] + size[i] <= other[i] || other[i] + span[i] <= at[i])
            })
        }) {
            touch::plate(&paint, at, [0, 1].map(|i| at[i] + size[i]));
            badge::at(ui, at, POINT, &text);
            overlay_kit::record_overlay(&text, at, size);
        }
    }
    drop(_clip);
    point_menu(ui, desk, &s, ask_point);
    if let Some((end, length, offset)) = nudge {
        let before = end.offset(&desk.path_tool.doc.recipe);
        end.set(&mut desk.path_tool.doc.recipe, length, offset);
        if before != end.offset(&desk.path_tool.doc.recipe) {
            desk.path_tool.touch();
            desk.path_settle();
        }
    }
}

fn point_menu(ui: &Ui, desk: &mut DeskMut<'_>, screen: &Screen<'_>, asked: Option<usize>) {
    use crate::app::path_tool::{auto_handles, split};
    use crate::ui::kit::{menu::{self, MenuRow}, popup_anchor::Rect};
    let t = &mut *desk.path_tool;
    if asked.is_some() {
        t.point = asked;
    }
    let Some(i) = t.point else { return };
    let recipe = &mut t.doc.recipe;
    let Some(point) = recipe.points.get(i) else { return };
    let Some(p) = screen.at(small(point.position)) else { return };
    let rect = Rect { min: p.map(|x| x - REACH), max: p.map(|x| x + REACH) };
    let Some(_menu) = menu::context_at(ui, "path-dot", rect, asked.is_some()) else { return };
    let n = recipe.points.len();
    let closed = recipe.closed;
    let smooth = is_smooth(point);
    if closed || (i > 0 && i + 1 < n) {
        for (id, name, curve) in [("path-corner", "Corner", false), ("path-curve", "Curve", true)] {
            if MenuRow::new(id, name).radio(smooth == curve).does("Changes how the path bends at this point").show(ui) && smooth != curve {
                auto_handles(&mut recipe.points, i, closed, curve);
                t.touch();
                desk.path_settle();
                return;
            }
        }
    }
    let last = (n < 2 || !closed && i + 1 == n).then_some("There is no point after this one");
    if MenuRow::new("path-after", "Add one after").does("Splits the next section in half").off(last).show(ui) {
        t.point = split(&mut recipe.points, closed, i);
        t.touch();
        desk.path_settle();
        return;
    }
    let short = (t.id.is_some() && n <= 2).then_some("A placed path needs two points");
    if MenuRow::new("path-delete-dot", "Remove point").does("Takes this point out of the curve").off(short).show(ui) {
        match t.remove_point() {
            Ok(()) => desk.path_settle(),
            Err(why) => desk.info(why),
        }
    }
}

/// What the next click or key does, for the status bar.
pub(crate) fn hint(desk: &Desk<'_>) -> String {
    let t = &desk.path_tool;
    let n = t.doc.recipe.points.len();
    if t.drag.is_some() {
        return "Esc cancels the drag. Hold Shift to lift a point or its tangent handle".into();
    }
    if let Some(id) = &t.id {
        return format!("{id}: drag a point. {} and a click adds one, Delete takes the picked one away", host_shell::words::command());
    }
    match (n, t.preview_made().map(|p| (p.off(), &p.layout))) {
        (0, _) => "Click the ground to start a path. Esc puts the tool away".into(),
        (1, _) => "Click again to draw the curve".into(),
        (_, Some((Some(why), _))) => why.to_owned(),
        (_, Some((None, Ok(l)))) => format!("{} pieces on {:.1} units. Return places them, a click adds a point", l.placements.len(), l.length),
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

    #[test]
    fn a_trim_distance_follows_the_bend_and_skips_hidden_segments() {
        let at = |x, y| Some(([x, y], 1.0));
        let line = [(0.0, at(0.0, 0.0)), (10.0, at(10.0, 0.0)), (20.0, at(10.0, 10.0))];
        assert_eq!(nearest_distance(&line, [9.0, 5.0], 10.0), Some(15.0));
        assert_eq!(nearest_distance(&[(0.0, line[0].1), (10.0, None), (20.0, line[2].1)], [9.0, 5.0], 10.0), None);
        let crossing = [
            (0.0, at(0.0, 0.0)),
            (10.0, at(10.0, 10.0)),
            (20.0, at(0.0, 10.0)),
            (30.0, at(10.0, 0.0)),
        ];
        assert_eq!(nearest_distance(&crossing, [5.0, 5.0], 24.0), Some(25.0));
    }

    #[test]
    fn trim_distance_accounts_for_perspective_along_the_chord() {
        let line = [(0.0, Some(([0.0, 0.0], 1.0))), (12.0, Some(([10.0, 0.0], 3.0)))];
        assert_eq!(nearest_distance(&line, [5.0, 0.0], 0.0), Some(3.0));
    }

    #[test]
    fn the_end_trim_counts_back_from_the_end() {
        let mut recipe = PathRecipe::polyline(&[[0.0, 0.0, 0.0], [10.0, 0.0, 0.0]], false);
        let mut drag = TrimDrag {
            end: Trim::End,
            mark: [100.0, 0.0],
            pressed_at: [100.0, 12.0],
            length: 10.0,
            previous: 10.0,
            line: vec![(0.0, Some(([0.0, 0.0], 1.0))), (10.0, Some(([100.0, 0.0], 1.0)))],
        };
        drag.update(&mut recipe, [75.0, 12.0]);
        assert_eq!((recipe.start_offset, recipe.end_offset), (0.0, 2.5));
        drag.update(&mut recipe, [105.0, 12.0]);
        assert_eq!(recipe.end_offset, 0.0);
    }

    #[cfg(feature = "native")]
    #[test]
    fn dragging_a_trim_label_previews_then_commits_one_undo_step() {
        use crate::app::shell_tests::Temp;
        use crate::app::{Action, App};
        use crate::headless::{Headless, ONE_CONTEXT};
        use scenario_edit::{BlockKind, fixture};

        const SIZE: [f32; 2] = [640.0, 480.0];
        const ORIGIN: [f32; 2] = [20.0; 2];
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([720.0, 560.0], 1.0) else { return };
        let temp = Temp::new("path-trim-label");
        let map = temp.0.join("arena.map");
        std::fs::write(&map, fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(temp.0.join("data"));
        app.session.build_scenes = false;
        app.dispatch(Action::OpenSource(map));
        app.dispatch(Action::SetAllowGrowth(true));
        let (piece, spec) = app.desk().path_piece(BlockKind::Weapons, 0).unwrap();
        let mut recipe = PathRecipe::polyline(&[[0.0, 0.0, 0.0], [8.0, 0.0, 0.0]], false);
        recipe.pieces = vec![spec];
        let id = app.desk_mut().path_add(None, PathDoc { recipe: recipe.clone(), pieces: vec![piece] }).unwrap();
        app.dispatch(Action::PathTool(true));
        assert!(app.path_tool.on);
        app.desk_mut().path_select(Some(&id)).unwrap();
        app.path_tool.point = Some(0);

        let camera = Camera { target: [4.0, 0.0, 0.0], ..Camera::default() };
        let aspect = SIZE[0] / SIZE[1];
        let screen = Screen { camera: &camera, aspect, origin: ORIGIN, size: SIZE };
        let curve = recipe.curve().unwrap();
        let mut grab = [0.0; 2];
        h.draw(|ui| {
            let label = TrimLabel::new(ui, &screen, &curve, &recipe, Trim::Start).unwrap();
            grab = [0, 1].map(|i| label.min[i] + label.size[i] * 0.5);
        }).unwrap();
        let at = screen.at([2.0, 0.0, 0.0]).unwrap();
        let start = screen.at([0.0; 3]).unwrap();
        let pull = [0, 1].map(|i| grab[i] + at[i] - start[i]);
        let mut trim = None;
        let mut frame = |app: &mut App, mouse: [f32; 2], down, press| {
            h.mouse(mouse, down);
            h.draw(|ui| {
                ui.window("Path trim picture").position([0.0; 2], dear_imgui_rs::Condition::Always)
                    .size([720.0, 560.0], dear_imgui_rs::Condition::Always).build(|| {
                        let pointer = Pointer::at(camera, [0, 1].map(|i| (mouse[i] - ORIGIN[i]) / SIZE[i]), aspect);
                        let mut desk = app.desk_mut();
                        input(ui, &mut desk, &pointer, press, true, SIZE, &mut trim);
                        overlay(ui, &mut desk, &camera, ORIGIN, SIZE, true);
                    });
            }).unwrap();
        };

        frame(&mut app, grab, true, Press { pressed: true, ..Press::default() });
        frame(&mut app, pull, true, Press::default());
        assert_eq!(app.path_tool.doc.recipe.start_offset, 2.0);
        assert_eq!(app.path_tool.doc_of(app.path_tool.find(&id).unwrap()).recipe.start_offset, 0.0);
        frame(&mut app, pull, true, Press { cancel: true, ..Press::default() });
        assert_eq!(app.path_tool.doc.recipe.start_offset, 0.0);
        frame(&mut app, pull, false, Press { released: true, ..Press::default() });

        frame(&mut app, grab, true, Press { pressed: true, ..Press::default() });
        frame(&mut app, pull, true, Press::default());
        frame(&mut app, pull, false, Press { released: true, ..Press::default() });
        assert_eq!(app.path_tool.doc_of(app.path_tool.find(&id).unwrap()).recipe.start_offset, 2.0);
        let shown = overlay_kit::overlay_texts();
        let label = shown.iter().find(|label| label.text == "Start 2.00").unwrap();
        assert!(shown.iter().any(|label| label.text == "Point 1 of 2"));
        let grab = [0, 1].map(|i| (label.rect[i] + label.rect[i + 2]) * 0.5);
        let end = screen.at([8.0, 0.0, 0.0]).unwrap();
        let pull = [0, 1].map(|i| grab[i] + (end[i] - at[i]) * 1.1);
        frame(&mut app, grab, true, Press { pressed: true, ..Press::default() });
        frame(&mut app, pull, true, Press::default());
        frame(&mut app, pull, false, Press { released: true, ..Press::default() });
        assert_eq!(app.path_tool.doc.recipe.start_offset, 2.0, "a trim that leaves no room for a piece is refused");
        app.dispatch(Action::Undo);
        // The viewport and path API refresh the placed recipes from the level.
        app.desk_mut().paths_follow();
        assert_eq!(app.path_tool.doc_of(app.path_tool.find(&id).unwrap()).recipe, recipe);
    }
}
