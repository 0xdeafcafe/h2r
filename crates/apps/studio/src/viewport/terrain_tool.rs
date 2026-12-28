//! Ground and Paint over the World (docs/apps/studio/ground.md, "In the
//! editor"): the pointer that draws on the level's height sheet, the ring it
//! is drawn with, the last hill's arrow, and the line of a ramp, a cut or a
//! mirror with the handles on it. What a press does is `app::terrain`'s.
//!
//! The ground itself is the game's picture (`play::terrain`), or the page's
//! (`viewport::ground_picture`). With no game drawing the level, the sheet's
//! own lines are drawn here.

use dear_imgui_rs::{Key, MouseButton, Ui};
use ground_edit::{Dug, Ground, Op, Resize};
use scenario_edit::geometry::{Camera, Vec3};

use super::desk::{Desk, DeskMut};
use super::{Pointer, Press};
use crate::app::rays::{axis_param, ground_hit};
use crate::app::terrain::edges::{Edge, Ends};
use crate::app::terrain::grips::{Grip, Which};
use crate::app::terrain::{CoatTool, Held, Holding, ShapeTool, TerrainTool};
use crate::theme;
use crate::ui::kit::{layout::Area, tokens::{self as t, size, space}};

const SHAPE: [f32; 4] = [1.0, 1.0, 1.0, 0.95];
const COAT: [f32; 4] = [1.0, 0.62, 0.20, 0.95];
const FROM: [f32; 4] = theme::ACCENT;
/// The caves that are not in hand, and an edge where it was.
const CAVES: [f32; 4] = [1.0, 1.0, 1.0, 0.45];
const ARROW: [f32; 4] = theme::MARK_GREEN;
const SHEET: [f32; 4] = [0.75, 0.80, 0.85, 0.35];
const UP: Vec3 = [0.0, 0.0, 1.0];
/// How near the arrow the pointer is to take it, pixels.
const HANDLE_REACH: f32 = 9.0;
/// The corners of a ring.
const ROUND: usize = 48;
/// How far over the ground its marks are, so it does not cut them.
const OVER: f32 = 0.06;
/// Between the sheet's lines round the pointer, and how far they go.
const GRID: f32 = 2.0;
const GRID_REACH: f32 = 24.0;
/// Paint's tools in the order of the bar. `app::shortcuts` lists them.
const TOOLS: [Key; 6] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5, Key::Key6];

/// A mark on the ground.
struct Line {
    points: Vec<Vec3>,
    closed: bool,
    /// Every other piece is left out.
    dashed: bool,
    colour: [f32; 4],
}

fn dist(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far `p` is from the line between `a` and `b`.
pub(super) fn off(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let d = [b[0] - a[0], b[1] - a[1]];
    let len = d[0] * d[0] + d[1] * d[1];
    let t = if len > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / len).clamp(0.0, 1.0) } else { 0.0 };
    dist(p, [a[0] + d[0] * t, a[1] + d[1] * t])
}

/// The two ends of the head of an arrow from `a` to `b`, as it shows.
pub(super) fn head(a: [f32; 2], b: [f32; 2]) -> [[f32; 2]; 2] {
    let long = dist(a, b).max(1.0);
    let (x, y) = ((b[0] - a[0]) / long, (b[1] - a[1]) / long);
    [-1.0, 1.0].map(|s| [b[0] - x * 10.0 + y * 6.0 * s, b[1] - y * 10.0 - x * 6.0 * s])
}

/// Whether the ground has the pointer: another tool of the World that was
/// taken over it has it first.
fn on(desk: &Desk<'_>) -> bool {
    if desk.path_tool.on {
        return false;
    }
    if desk.water.on {
        return false;
    }
    desk.terrain.holding != Holding::Nothing
}

/// A place a little over the ground.
fn over(tool: &TerrainTool, at: [f32; 2]) -> Option<Vec3> {
    let p = tool.on_ground(at)?;
    Some([p[0], p[1], p[2] + OVER])
}

fn ring(tool: &TerrainTool, at: [f32; 2], radius: f32) -> Vec<Vec3> {
    (0..ROUND)
        .filter_map(|k| {
            let (s, c) = (std::f32::consts::TAU * k as f32 / ROUND as f32).sin_cos();
            over(tool, [at[0] + radius * c, at[1] + radius * s])
        })
        .collect()
}

/// The straight way from `a` to `b`, over hill and hollow.
fn along(tool: &TerrainTool, a: [f32; 2], b: [f32; 2]) -> Vec<Vec3> {
    let n = (dist(a, b) / 1.0).ceil().clamp(1.0, 256.0) as usize;
    (0..=n)
        .filter_map(|k| {
            let t = k as f32 / n as f32;
            over(tool, [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
        })
        .collect()
}

/// An arrow straight up from `at`, from its foot to its tip.
fn arrow(tool: &TerrainTool, at: Vec3) -> [Vec3; 2] {
    let long = (tool.bristles().size * 0.5).clamp(1.5, 8.0);
    [at, [at[0], at[1], at[2] + long]]
}

/// A handle of the last step as it is on the picture: a dot, or an arrow
/// with its foot and tip.
enum Hold {
    Dot(Vec3),
    Arrow([Vec3; 2]),
}

/// The handles, the dots first: a dot at an arrow's foot is taken before it.
fn holds(tool: &TerrainTool) -> Vec<(Grip, Hold)> {
    let mut out: Vec<(Grip, Hold)> = tool
        .grips()
        .into_iter()
        .map(|g| (g, if g.which.upright() { Hold::Arrow(arrow(tool, g.at)) } else { Hold::Dot([g.at[0], g.at[1], g.at[2] + OVER]) }))
        .collect();
    out.sort_by_key(|(g, _)| g.which.upright());
    out
}

/// Every so many rings of a cave one is drawn over it.
const ARCHES: usize = 4;

/// The shape of a cave: its walls as they run under the ground, seen on it
/// from above, the edges of its floor, and its rock at its ends and every few
/// units.
fn burrow(tool: &TerrainTool, dug: &Dug, colour: [f32; 4]) -> Vec<Line> {
    let rings = dug.lining.rings();
    let last = rings.len().saturating_sub(1);
    let foot = |k: usize| -> Vec<Vec3> { rings.iter().map(|r| r.arch()[k]).collect() };
    let line = |points: Vec<Vec3>, dashed: bool| Line { points, closed: false, dashed, colour };
    let end = rings.first().map_or(0, |r| r.arch().len() - 1);
    let sides = [foot(0), foot(end)];
    let above = sides.iter().map(|side| line(side.iter().filter_map(|p| over(tool, [p[0], p[1]])).collect(), true)).collect::<Vec<_>>();
    let arches = rings.iter().enumerate().filter(|(k, _)| k % ARCHES == 0 || *k == last).map(|(_, r)| line(r.arch().to_vec(), false));
    let arches: Vec<Line> = arches.collect();
    above.into_iter().chain(sides.map(|side| line(side, false))).chain(arches).collect()
}

/// The way from `a` to `b` along an edge of the sheet, as it is or as it
/// would be: past the ground it is as high as the nearest of it.
fn rim(ground: &Ground, a: [f32; 2], b: [f32; 2]) -> Vec<Vec3> {
    let [lo, hi] = Resize::of(ground).corners();
    let n = (dist(a, b) / 2.0).ceil().clamp(1.0, 256.0) as usize;
    let at = |k: usize| {
        let t = k as f32 / n as f32;
        let p = [0, 1].map(|i| a[i] + (b[i] - a[i]) * t);
        let z = ground.sheet_at([0, 1].map(|i| p[i].clamp(lo[i], hi[i])))?.z;
        Some([p[0], p[1], z + OVER])
    };
    (0..=n).filter_map(at).collect()
}

/// The four sides of the sheet, the ones in hand in another colour; and while
/// they are dragged where they were, dashed.
fn border(ground: &Ground, edge: &Edge) -> Vec<Line> {
    let sides = |of: Resize| {
        let [[w, s], [e, n]] = of.corners();
        [([-1, 0], [w, s], [w, n]), ([1, 0], [e, s], [e, n]), ([0, -1], [w, s], [e, s]), ([0, 1], [w, n], [e, n])]
    };
    let held = |side: Ends| (0..2).any(|a| side[a] != 0 && side[a] == edge.ends[a]);
    let mut out: Vec<Line> = sides(edge.to)
        .into_iter()
        .map(|(side, a, b)| Line { points: rim(ground, a, b), closed: false, dashed: false, colour: if held(side) { COAT } else { SHAPE } })
        .collect();
    if edge.to != edge.now {
        out.extend(sides(edge.now).map(|(_, a, b)| Line { points: rim(ground, a, b), closed: false, dashed: true, colour: CAVES }));
    }
    out
}

/// What the pointer shows on the ground.
fn lines(tool: &TerrainTool) -> Vec<Line> {
    let mut out = Vec::new();
    let colour = if tool.holding == Holding::Coat { COAT } else { SHAPE };
    let b = tool.bristles();
    if let (Some(at), true) = (tool.cursor, tool.rings()) {
        let at = [at[0], at[1]];
        let ragged = |points: &Vec<Vec3>| points.len() < ROUND;
        let outer = ring(tool, at, b.size);
        out.push(Line { closed: !ragged(&outer), points: outer, dashed: false, colour });
        let inner = b.size * (1.0 - b.soft);
        if b.soft > 0.0 && inner > 0.1 {
            let inner = ring(tool, at, inner);
            out.push(Line { closed: !ragged(&inner), points: inner, dashed: true, colour });
        }
    }
    if tool.caving() {
        if let Some(at) = tool.cursor {
            let points = ring(tool, [at[0], at[1]], tool.ways.cave.wide / 2.0);
            out.push(Line { closed: points.len() == ROUND, points, dashed: false, colour });
        }
        let own = tool.cave().map(|c| c.id.clone());
        for dug in tool.caves() {
            out.extend(burrow(tool, dug, if own.as_ref() == Some(&dug.cave.id) { COAT } else { CAVES }));
        }
    }
    if let (Some(edge), Some(sheet)) = (tool.edge(), tool.sheet()) {
        out.extend(border(sheet.ground(), &edge));
    }
    if let (Holding::Coat, CoatTool::Stamp, Some(from)) = (tool.holding, tool.coat, tool.stamp_from) {
        out.push(Line { points: ring(tool, from, b.size), closed: true, dashed: true, colour: FROM });
    }
    if let (Holding::Shape, ShapeTool::Copy, Some(from)) = (tool.holding, tool.tool, tool.source) {
        out.push(Line { points: ring(tool, from, b.size), closed: true, dashed: true, colour: FROM });
    }
    let line = match tool.marked() {
        Some(Op::Ramp(r)) => r.path.windows(2).flat_map(|w| [w[0], w[1]]).map(|p| [p[0], p[1], p[2] + OVER]).collect(),
        Some(Op::Slice(s)) => along(tool, s.line[0], s.line[1]),
        Some(Op::Mirror(m)) => along(tool, m.line[0], m.line[1]),
        // The way a slope rises.
        Some(Op::Stroke(s)) => match (s.path.first(), tool.grips().first()) {
            (Some(from), Some(rim)) => along(tool, *from, [rim.at[0], rim.at[1]]),
            _ => Vec::new(),
        },
        // From the middle of the copy to where it is turned by.
        Some(Op::Stamp(_)) => match tool.grips()[..] {
            [a, b] => along(tool, [a.at[0], a.at[1]], [b.at[0], b.at[1]]),
            _ => Vec::new(),
        },
        _ => Vec::new(),
    };
    if !line.is_empty() {
        out.push(Line { points: line, closed: false, dashed: false, colour: COAT });
    }
    out
}

/// The pairs of points to join.
fn pieces(line: &Line) -> impl Iterator<Item = [Vec3; 2]> + '_ {
    let n = line.points.len();
    let last = if line.closed { n } else { n.saturating_sub(1) };
    (0..last).filter(|k| !line.dashed || k % 2 == 0).map(move |k| [line.points[k], line.points[(k + 1) % n]])
}

/// The sheet's own lines: the edges of its blocks, and a finer grid round the
/// pointer.
fn sheet(tool: &TerrainTool) -> Vec<Vec<Vec3>> {
    let Some(ground) = tool.sheet().map(|s| s.ground()) else { return Vec::new() };
    let side = ground_edit::sheet::SIZE as f32;
    let from = ground.at().map(|a| a as f32 * side);
    let size = ground.size();
    let mut out = Vec::new();
    let mut run = |a: [f32; 2], b: [f32; 2], step: f32| {
        let n = (dist(a, b) / step).ceil().max(1.0) as usize;
        let at = |k: usize| {
            let t = k as f32 / n as f32;
            over(tool, [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
        };
        out.push((0..=n).filter_map(at).collect());
    };
    for i in 0..=ground.blocks()[0] {
        let x = from[0] + i as f32 * side;
        run([x, from[1]], [x, from[1] + size[1]], 4.0);
    }
    for j in 0..=ground.blocks()[1] {
        let y = from[1] + j as f32 * side;
        run([from[0], y], [from[0] + size[0], y], 4.0);
    }
    if let Some(at) = tool.cursor {
        let lo = [0, 1].map(|a| ((at[a] - GRID_REACH) / GRID).round() * GRID);
        let ends = [0, 1].map(|a| [lo[a].max(from[a]), (lo[a] + 2.0 * GRID_REACH).min(from[a] + size[a])]);
        for k in 0..=(2.0 * GRID_REACH / GRID) as usize {
            let at = lo.map(|v| v + k as f32 * GRID);
            if (ends[0][0]..=ends[0][1]).contains(&at[0]) {
                run([at[0], ends[1][0]], [at[0], ends[1][1]], 1.0);
            }
            if (ends[1][0]..=ends[1][1]).contains(&at[1]) {
                run([ends[0][0], at[1]], [ends[0][1], at[1]], 1.0);
            }
        }
    }
    out
}

/// The pointer while Ground or Paint has it. Answers whether it was taken.
pub(crate) fn input(ui: &Ui, desk: &mut DeskMut<'_>, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    if !on(&desk.read()) {
        return false;
    }
    let io = ui.io();
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let held = Held { other: press.extend, smooth: io.key_shift(), take: io.key_alt() };
    desk.terrain.held = held;

    if desk.terrain.dragging() {
        // The ground comes up under a pointer that is still: only a move of
        // it draws on.
        if io.mouse_delta() != [0.0, 0.0] {
            let to = match (desk.terrain.upright(), desk.terrain.level()) {
                (Some(p), _) => axis_param(&pointer.ray, p, UP).map(|t| [p[0], p[1], p[2] + t]),
                (_, Some(z)) => ground_hit(&pointer.ray, z),
                _ => desk.terrain.hit(&pointer.ray),
            };
            if let Some(to) = to {
                desk.terrain_drag(to);
                if desk.terrain.upright().is_none() {
                    desk.terrain.cursor = Some(to);
                }
            }
        }
        if press.released || !ui.is_mouse_down(MouseButton::Left) {
            desk.terrain_up();
        }
        desk.terrain.look_under();
        crate::perf::keep_drawing("ground stroke");
        return true;
    }

    desk.terrain.cursor = if inside { desk.terrain.hit(&pointer.ray) } else { None };
    desk.terrain.look_under();
    if !inside {
        return false;
    }
    if !io.want_text_input() {
        if ui.is_key_pressed_with_repeat(Key::Period, false) && desk.terrain.holding == Holding::Shape {
            if let Err(why) = desk.terrain_again() {
                desk.info(why);
            }
        }
        if desk.terrain.holding == Holding::Coat && !io.key_ctrl() && !io.key_super() && !io.key_alt() {
            for (key, tool) in TOOLS.into_iter().zip(CoatTool::ALL) {
                if ui.is_key_pressed_with_repeat(key, false) {
                    desk.terrain.coat = tool;
                }
            }
        }
        for (key, up) in [(Key::LeftBracket, false), (Key::RightBracket, true)] {
            if ui.is_key_pressed(key) {
                if desk.terrain.caving() {
                    desk.terrain.ways.cave.resize(up);
                    continue;
                }
                let b = desk.terrain.bristles_mut();
                if held.smooth { b.press_harder(up) } else { b.resize(up) }
            }
        }
    }
    let can_dab = match desk.terrain.holding {
        Holding::Shape => matches!(desk.terrain.tool, ShapeTool::Raise | ShapeTool::Dig | ShapeTool::Erode),
        Holding::Coat => desk.terrain.coat.brushes(),
        Holding::Nothing => false,
    };
    if can_dab && ui.is_window_focused() && !io.want_text_input() && !io.key_ctrl() && !io.key_super()
        && !press.pressed && !ui.is_mouse_down(MouseButton::Left)
        && let Some(at) = desk.terrain.cursor
        && (ui.is_key_pressed_with_repeat(Key::Enter, false) || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false))
    {
        desk.terrain_down(at, held);
        desk.terrain_up();
        return true;
    }
    if !press.pressed {
        return false;
    }
    let here = [pointer.uv[0] * size[0], pointer.uv[1] * size[1]];
    let place = |p: Vec3| pointer.camera.project(p, pointer.aspect).map(|s| [s[0] * size[0], s[1] * size[1]]);
    let near = |[foot, tip]: [Vec3; 2]| match (place(foot), place(tip)) {
        (Some(a), Some(b)) if off(here, a, b) <= HANDLE_REACH => axis_param(&pointer.ray, foot, UP).map(|t| foot[2] + t),
        _ => None,
    };
    if let Some(z) = desk.terrain.hill().and_then(|(top, _)| near(arrow(desk.terrain, top))) {
        desk.terrain_lift(z);
        return true;
    }
    let taken = holds(desk.terrain).into_iter().find_map(|(grip, hold)| match hold {
        Hold::Arrow(line) => near(line).map(|z| (grip.which, [grip.at[0], grip.at[1], z])),
        Hold::Dot(at) => {
            place(at).filter(|p| dist(*p, here) <= HANDLE_REACH)?;
            ground_hit(&pointer.ray, grip.at[2]).map(|p| (grip.which, p))
        }
    });
    if let Some((which, from)) = taken {
        desk.terrain_grip(which, from);
        return true;
    }
    match desk.terrain.cursor {
        Some(at) => desk.terrain_down(at, held),
        // A press on no ground says why there is none.
        None => {
            if let Err(why) = desk.terrain_ready() {
                desk.info(why);
            }
        }
    }
    true
}

/// The ring and the lines, for the game to draw in its own frame
/// (`super::world_marks`).
pub(crate) fn world(desk: &Desk<'_>, marks: &mut super::world_marks::Marks) {
    if !on(desk) {
        return;
    }
    for line in lines(desk.terrain) {
        for [a, b] in pieces(&line) {
            marks.line(a, b, line.colour, 2.0);
        }
    }
}

/// The arrow and what is said of the ground under the brush, over the picture
/// `camera` drew; and the ground's lines where no game draws them.
pub(crate) fn overlay(ui: &Ui, desk: &Desk<'_>, camera: &Camera, origin: [f32; 2], size: [f32; 2], by_game: bool) {
    if !on(desk) {
        return;
    }
    let tool = desk.terrain;
    let aspect = size[0] / size[1].max(1.0);
    let place = |p: Vec3| {
        let s = camera.project(p, aspect)?;
        Some([origin[0] + s[0] * size[0], origin[1] + s[1] * size[1]])
    };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let join = |a: Vec3, b: Vec3, colour: [f32; 4], width: f32| {
        if let (Some(a), Some(b)) = (place(a), place(b)) {
            list.add_line(a, b, colour).thickness(width).build();
        }
    };
    if !by_game {
        for run in sheet(tool) {
            for w in run.windows(2) {
                join(w[0], w[1], SHEET, 1.0);
            }
        }
        for line in lines(tool) {
            for [a, b] in pieces(&line) {
                join(a, b, line.colour, 2.0);
            }
        }
    }
    let raises = |name: &str, [foot, tip]: [Vec3; 2]| {
        let (Some(a), Some(b)) = (place(foot), place(tip)) else { return };
        list.add_line(a, b, ARROW).thickness(3.0).build();
        for side in head(a, b) {
            list.add_line(b, side, ARROW).thickness(3.0).build();
        }
        crate::ui::kit::overlay::record_overlay_block(name, [b[0] - 8.0, b[1] - 8.0], [16.0, 16.0]);
    };
    if let Some((top, _)) = tool.hill() {
        raises("hill arrow", arrow(tool, top));
    }
    for (grip, hold) in holds(tool) {
        let name = format!("ground handle {}", grip.which.id());
        match hold {
            Hold::Arrow(line) => raises(&name, line),
            Hold::Dot(at) => {
                let Some(p) = place(at) else { continue };
                list.add_circle(p, 6.0, theme::SHADOW).filled(true).build();
                list.add_circle(p, 4.5, if grip.which == Which::Turn { FROM } else { ARROW }).filled(true).build();
                crate::ui::kit::overlay::record_overlay_block(&name, [p[0] - 8.0, p[1] - 8.0], [16.0, 16.0]);
            }
        }
    }
    let picture = Area::new(origin, size);
    let chip = |at, ink, words: &str| super::picture_marks::tool_readout(ui, picture, at, words, ink);
    if let Some((grip, words)) = tool.gripped() {
        if let Some(p) = place(grip.at) {
            chip([p[0] + size::ICON, p[1] + space::WORD], t::TEXT, &words);
        }
        return;
    }
    if let (Some((words, warns)), Some(p)) = (tool.cave_says().or_else(|| tool.edge_says()), tool.cursor.and_then(place)) {
        chip([p[0] + size::ICON, p[1] + space::WORD], if warns { t::GOLD } else { t::TEXT }, &words);
        return;
    }
    let (Some(at), Some(under)) = (tool.cursor, tool.under()) else { return };
    if tool.holding != Holding::Shape || under.shape.is_empty() {
        return;
    }
    // Beside the ring, where the brush does not cover it.
    let Some(mut p) = place(at) else { return };
    let edge = place([at[0] + tool.bristles().size, at[1], at[2]]).map_or(0.0, |e| dist(p, e));
    p[0] += edge.min(size[0] * 0.25) + size::ICON;
    if let Some(words) = &under.blocks {
        if size[1] < 2.0 * size::TOOL + 3.0 * space::ICON {
            chip(p, t::GOLD, &format!("{} · {words}", under.shape));
            return;
        }
        let pitch = size::TOOL + space::ICON;
        p[1] = p[1].clamp(origin[1] + space::ICON, origin[1] + size[1] - pitch - size::TOOL - space::ICON);
        chip(p, t::TEXT, &under.shape);
        chip([p[0], p[1] + pitch], t::GOLD, words);
    } else {
        chip(p, t::TEXT, &under.shape);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dashed_ring_leaves_out_every_other_piece() {
        let points: Vec<Vec3> = (0..8).map(|k| [k as f32, 0.0, 0.0]).collect();
        let line = |closed, dashed| Line { points: points.clone(), closed, dashed, colour: SHAPE };
        assert_eq!(pieces(&line(true, false)).count(), 8);
        assert_eq!(pieces(&line(false, false)).count(), 7);
        assert_eq!(pieces(&line(true, true)).count(), 4);
        assert_eq!(pieces(&line(true, false)).last(), Some([points[7], points[0]]));
        assert_eq!(pieces(&Line { points: Vec::new(), ..line(true, true) }).count(), 0);
    }

    #[test]
    fn the_sides_in_hand_stand_out_and_the_old_edge_is_dashed() {
        let ground = Ground::flat([0, 0], [2, 1], 3.0).unwrap();
        let now = Resize::of(&ground);
        let still = border(&ground, &Edge { now, to: now, ends: [1, 0] });
        assert_eq!(still.iter().filter(|l| l.colour == COAT).count(), 1);
        assert!(still.len() == 4 && still.iter().all(|l| !l.dashed));
        let out = border(&ground, &Edge { now, to: Resize { at: [0, 0], blocks: [3, 2] }, ends: [1, 1] });
        assert_eq!((out.len(), out.iter().filter(|l| l.dashed).count(), out.iter().filter(|l| l.colour == COAT).count()), (8, 4, 2));
        let ends = &out[1].points;
        assert_eq!((ends[0], ends[ends.len() - 1]), ([96.0, 0.0, 3.0 + OVER], [96.0, 64.0, 3.0 + OVER]), "past the ground, as high as its edge");
    }

    #[test]
    fn the_arrow_is_taken_along_its_whole_length() {
        assert_eq!(off([5.0, 3.0], [0.0, 0.0], [10.0, 0.0]), 3.0);
        assert_eq!(off([13.0, 4.0], [0.0, 0.0], [10.0, 0.0]), 5.0);
        assert_eq!(off([3.0, 4.0], [0.0, 0.0], [0.0, 0.0]), 5.0);
    }
}
