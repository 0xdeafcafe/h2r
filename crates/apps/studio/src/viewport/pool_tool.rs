//! The Water tool over the water a level has of its own
//! (docs/apps/studio/water-and-sky.md, "The Water tool").
//!
//! ```text
//!  press on nothing, drag ─► a sheet            press on water ─► picks it
//!  press (Fill the ground) ─► fills the hollow  drag what is picked ─► moves it
//!  presses, Return (Stream) ─► a stream         its corners, bends and arrow drag
//! ```
//!
//! What a gesture makes of a body is `app::pools`; a drag changes the
//! document each frame, which is one step of Undo, and the picture follows.

use dear_imgui_rs::{Key, MouseButton, Ui};
use geometry_edit::mesh_edit::math::{dot, sub};
use scenario_edit::geometry::{Camera, Vec3};
use water_edit::{Body, Shape};

use super::stage::{Pools, Stage};
use super::{Pointer, Press};
use crate::app::pools::{self, Drag, Way};
use crate::app::rays::{axis_param, ground_hit};
use crate::app::water::snap;
use crate::theme::{ACCENT, faded};

const OUTLINE: [f32; 4] = [0.45, 0.80, 1.0, 0.7];
const FILL: [f32; 4] = [0.20, 0.55, 0.85, 0.35];
const WORDS: [f32; 4] = [1.0; 4];
const BEHIND: [f32; 4] = [0.05, 0.06, 0.07, 0.8];
/// How near a corner, a bend or an arrow's tip the pointer is to take it, and
/// how near an edge for a corner to go in it, in points.
const REACH: f32 = 10.0;
const EDGE: f32 = 7.0;
/// How far a press moves before it draws or moves something.
const SLOP: f32 = 4.0;
/// How long the height's arrow is.
const ARROW: f32 = 46.0;
/// A height this near to one where the water would run over stops there.
const HOLD: f32 = 0.12;
/// How far one notch of Shift and the wheel moves the height, in world units.
const NOTCH: f32 = 0.125;
/// The bar's tools in its order. `app::shortcuts` lists them.
const TOOLS: [Key; 5] = [Key::Key1, Key::Key2, Key::Key3, Key::Key4, Key::Key5];

pub(super) struct Screen<'a> {
    pub camera: &'a Camera,
    pub aspect: f32,
    pub origin: [f32; 2],
    pub size: [f32; 2],
}

impl Screen<'_> {
    pub fn at(&self, p: Vec3) -> Option<[f32; 2]> {
        let s = self.camera.project(p, self.aspect)?;
        Some([self.origin[0] + s[0] * self.size[0], self.origin[1] + s[1] * self.size[1]])
    }
}

pub(super) fn apart(a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

/// How far `p` is from the line `a` to `b`, and how far along it, 0 to 1.
pub(super) fn off_line(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> (f32, f32) {
    let d = [b[0] - a[0], b[1] - a[1]];
    let whole = d[0] * d[0] + d[1] * d[1];
    let t = if whole > 0.0 { (((p[0] - a[0]) * d[0] + (p[1] - a[1]) * d[1]) / whole).clamp(0.0, 1.0) } else { 0.0 };
    (apart(p, [a[0] + d[0] * t, a[1] + d[1] * t]), t)
}

/// The corners of `shape` where they are in the level: at its height, or on
/// the ground a stream runs down.
fn placed(pools: &dyn Pools, shape: &Shape) -> Vec<Vec3> {
    let z = |p: [f32; 2]| shape.z().or_else(|| pools.on_ground(p).map(|g| g[2])).unwrap_or(0.0);
    pools::corners(shape).into_iter().map(|p| [p[0], p[1], z(p)]).collect()
}

/// Where the arrow of its height stands; a stream has none.
fn stem(shape: &Shape) -> Option<Vec3> {
    let [x, y] = pools::middle(shape);
    shape.z().map(|z| [x, y, z])
}

fn wheel_target(pools: &dyn Pools) -> Option<(&Body, f32)> {
    let body = pools.picked()?;
    Some((body, body.shape.z()?))
}

/// The water tool has first use of Shift + wheel over the picture.
pub(super) fn takes_wheel(ui: &Ui, stage: &mut dyn Stage) -> bool {
    let io = ui.io();
    let desk = stage.desk();
    if !desk.water.on || !io.key_shift() || io.mouse_wheel() == 0.0 {
        return false;
    }
    desk.water.drag.is_some() || desk.water.pools.drag.is_some()
        || super::water_tool::wheel_target(&desk).is_some()
        || stage.pools().is_some_and(|pools| wheel_target(pools).is_some())
}

/// The corners each side goes between.
fn sides(count: usize, closed: bool) -> impl Iterator<Item = (usize, usize)> {
    let all = if closed { count } else { count.saturating_sub(1) };
    (0..all).map(move |n| (n, (n + 1) % count))
}

/// The pointer while the Water tool is in hand. Answers whether the tool took
/// it. `press.double` is the second press of a double click.
pub(super) fn input(ui: &Ui, stage: &mut dyn Stage, pointer: &Pointer, press: Press, hovered: bool, size: [f32; 2]) -> bool {
    let desk = stage.desk();
    if !desk.water.on {
        return false;
    }
    let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
    let ray = &pointer.ray;
    let surface = desk.session.surface_hit_visible(ray, desk.layers);
    let sheet = desk.terrain.sheet().and_then(|_| desk.terrain.hit(ray));
    let ground = match (sheet, surface) {
        (Some(a), Some(b)) if dot(sub(b, a), ray.dir) >= 0.0 => Some(a),
        (sheet, surface) => surface.or(sheet),
    };
    let way = desk.water.pools.way;
    let under_way = stage.desk_mut().water.pools.drag.take();
    if let Some(drag) = under_way {
        let down = ui.is_mouse_down(MouseButton::Left) && !press.released;
        let next = follow(stage, pointer, drag, ground, pixel);
        if down {
            stage.desk_mut().water.pools.drag = Some(next);
        } else {
            finish(stage, pointer, next, ground, way);
        }
        crate::perf::keep_drawing("water gesture");
        return true;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    let drawing = !stage.desk().water.pools.stream.is_empty();
    if drawing && !ui.io().want_text_input() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)) {
        if let Some(pools) = stage.pools() {
            pools.run();
        }
        return true;
    }
    if press.cancel || !inside {
        return false;
    }
    let io = ui.io();
    if !io.want_text_input() && !io.key_ctrl() && !io.key_super() && !io.key_alt() {
        for (key, way) in TOOLS.into_iter().zip(Way::ALL) {
            if ui.is_key_pressed_with_repeat(key, false)
                && let Some(pools) = stage.pools()
            {
                pools.take(way);
                return true;
            }
        }
    }
    if (ui.is_key_pressed(Key::Delete) || ui.is_key_pressed(Key::Backspace)) && !ui.io().want_text_input() {
        if drawing {
            stage.desk_mut().water.pools.stream.pop();
            return true;
        }
        if let Some(pools) = stage.pools().filter(|p| p.picked().is_some()) {
            pools.remove();
            return true;
        }
    }
    let wheel = ui.io().mouse_wheel();
    if ui.io().key_shift()
        && wheel != 0.0
        && let Some(pools) = stage.pools()
        && let Some((body, z)) = wheel_target(pools)
    {
        let shape = pools::at_height(&body.shape, z + wheel.signum() * NOTCH);
        let body = body.clone();
        pools.put(Body { shape, ..body });
        return true;
    }
    if !press.pressed {
        return false;
    }
    if drawing || (way == Way::Stream && press.double) {
        return bend(stage, press, ground);
    }
    stage.desk_mut().water.pools.gesture += 1;
    if !way.makes() {
        // A line or a press may begin on the picked water: nothing of it moves.
        let from = ground.map(|p| [snap(p[0]), snap(p[1]), p[2]]);
        stage.desk_mut().water.pools.drag = Some(Drag::Press { from, to: from, pixel, moved: false });
        return true;
    }
    if grip(stage, pointer, press, pixel, size) {
        return true;
    }
    let pick = stage.pools().and_then(|pools| {
        let picked = pools.picked()?.clone();
        (pools.at(&pointer.ray, ground).as_ref() == Some(&picked.id)).then_some(picked)
    });
    let drag = match pick.and_then(|body| Some((plane(pointer, &body.shape, ground)?, body))) {
        Some((from, body)) => Drag::Move { from, pixel, was: body.shape, moved: false },
        None => {
            let from = ground.map(|p| [snap(p[0]), snap(p[1]), p[2]]);
            Drag::Press { from, to: from, pixel, moved: false }
        }
    };
    stage.desk_mut().water.pools.drag = Some(drag);
    true
}

/// Where the pointer meets the plane `shape` lies in, or the ground a stream
/// lies on.
fn plane(pointer: &Pointer, shape: &Shape, ground: Option<Vec3>) -> Option<Vec3> {
    match shape.z() {
        Some(z) => ground_hit(&pointer.ray, z),
        None => ground,
    }
}

/// One more bend, or the end of the stream with the second press of two.
fn bend(stage: &mut dyn Stage, press: Press, ground: Option<Vec3>) -> bool {
    if press.double {
        if let Some(pools) = stage.pools() {
            pools.run();
        }
    } else if let Some(p) = ground {
        stage.desk_mut().water.pools.stream.push([snap(p[0]), snap(p[1]), p[2]]);
    }
    true
}

/// A press on a corner, a bend, an edge or the arrow of the picked body.
fn grip(stage: &mut dyn Stage, pointer: &Pointer, press: Press, pixel: [f32; 2], size: [f32; 2]) -> bool {
    let screen = Screen { camera: &pointer.camera, aspect: pointer.aspect, origin: [0.0; 2], size };
    let gesture = stage.desk().water.pools.gesture;
    let Some(pools) = stage.pools() else { return false };
    let Some(body) = pools.picked().cloned() else { return false };
    let drag = 'found: {
        if let Some(at) = stem(&body.shape)
            && let Some([x, y]) = screen.at(at)
            && off_line(pixel, [x, y], [x, y - ARROW]).0 <= REACH
        {
            let [px, py, _] = at;
            let holds = if matches!(body.shape, Shape::Lake { .. }) { pools.holds([px, py]) } else { Vec::new() };
            break 'found axis_param(&pointer.ray, at, [0.0, 0.0, 1.0]).map(|grab| Drag::Height { at, grab, holds });
        }
        let places = placed(pools, &body.shape);
        let on: Vec<Option<[f32; 2]>> = places.iter().map(|p| screen.at(*p)).collect();
        if let Some(n) = on.iter().position(|p| p.is_some_and(|p| apart(p, pixel) <= REACH)) {
            break 'found Some(Drag::Corner(n));
        }
        if press.double {
            let near = sides(on.len(), pools::closed(&body.shape)).find_map(|(a, b)| {
                let (off, t) = off_line(pixel, on[a]?, on[b]?);
                (off <= EDGE).then_some((a, t))
            });
            if let Some((n, _)) = near
                && let Some(p) = plane(pointer, &body.shape, pools.on_ground([places[n][0], places[n][1]]).or(Some(places[n])))
            {
                let shape = pools::with_more(&body.shape, n, [snap(p[0]), snap(p[1])]);
                pools.put_drag(Body { shape, ..body }, gesture);
                break 'found Some(Drag::Corner(n + 1));
            }
        }
        None
    };
    let Some(drag) = drag else { return false };
    let mut desk = stage.desk_mut();
    let tool = &mut desk.water.pools;
    tool.corner = if let Drag::Corner(n) = drag { Some(n) } else { None };
    tool.drag = Some(drag);
    true
}

/// `drag` with the pointer where it is now, done to the body it is of.
fn follow(stage: &mut dyn Stage, pointer: &Pointer, drag: Drag, ground: Option<Vec3>, pixel: [f32; 2]) -> Drag {
    let gesture = stage.desk().water.pools.gesture;
    if let Drag::Press { from, to, pixel: began, moved } = drag {
        let to = ground.map(|p| [snap(p[0]), snap(p[1]), p[2]]).or(to);
        return Drag::Press { from, to, pixel: began, moved: moved || apart(pixel, began) > SLOP };
    }
    let Some(pools) = stage.pools() else { return drag };
    let Some(body) = pools.picked().cloned() else { return drag };
    let (shape, drag) = match drag {
        Drag::Height { at, grab, holds } => {
            let shape = axis_param(&pointer.ray, at, [0.0, 0.0, 1.0]).map(|along| {
                let z = at[2] + along - grab;
                let z = holds.iter().copied().find(|h| (h - z).abs() < HOLD).unwrap_or_else(|| snap(z));
                pools::at_height(&body.shape, z)
            });
            (shape, Drag::Height { at, grab, holds })
        }
        Drag::Corner(n) => {
            let shape = plane(pointer, &body.shape, ground).map(|p| pools::with_corner(&body.shape, n, [snap(p[0]), snap(p[1])]));
            (shape, Drag::Corner(n))
        }
        Drag::Move { from, pixel: began, was, moved } => {
            let moved = moved || apart(pixel, began) > SLOP;
            let to = plane(pointer, &was, ground).filter(|_| moved);
            let shape = to.map(|p| pools::moved(&was, [snap(p[0] - from[0]), snap(p[1] - from[1])]));
            (shape, Drag::Move { from, pixel: began, was, moved })
        }
        Drag::Press { .. } => return drag,
    };
    if let Some(shape) = shape.filter(|s| *s != body.shape) {
        pools.put_drag(Body { shape, ..body }, gesture);
    }
    drag
}

/// The button came up.
fn finish(stage: &mut dyn Stage, pointer: &Pointer, drag: Drag, ground: Option<Vec3>, way: Way) {
    let Drag::Press { from, to, moved, .. } = drag else { return };
    if moved && way == Way::Sheet {
        if let Some(shape) = from.zip(to).and_then(|(from, to)| pools::sheet(from, to))
            && let Some(pools) = stage.pools()
        {
            pools.lay(shape);
        }
        return;
    }
    let Some(pools) = stage.pools() else { return };
    if moved && way == Way::Mirror {
        if let Some((a, b)) = from.zip(to) {
            pools.mirror([a[0], a[1]], [b[0], b[1]]);
        }
        return;
    }
    let on = pools.at(&pointer.ray, ground);
    if way == Way::Look {
        if let Some(id) = on {
            pools.take_look(&id);
        }
        return;
    }
    let nothing = on.is_none();
    pools.pick(on);
    match (way, from) {
        (Way::Fill, Some(at)) if nothing => pools.fill(at),
        (Way::Stream, Some(at)) if nothing => stage.desk_mut().water.pools.stream.push([snap(at[0]), snap(at[1]), at[2]]),
        // The game says whether the level's own water is there.
        _ if nothing => stage.desk_mut().water.pick_ray = Some(pointer.ray),
        _ => {}
    }
}

/// The outlines of the level's own water, and the handles of the picked one,
/// over the picture `camera` drew.
pub(super) fn overlay(ui: &Ui, stage: &mut dyn Stage, camera: &Camera, origin: [f32; 2], size: [f32; 2]) {
    if !stage.desk().water.on {
        return;
    }
    let tool = stage.desk().water.pools.clone();
    let Some(pools) = stage.pools() else { return };
    let pools: &dyn Pools = pools;
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let lines = |places: &[Vec3], closed: bool, colour: [f32; 4]| {
        let on: Vec<Option<[f32; 2]>> = places.iter().map(|p| s.at(*p)).collect();
        for (a, b) in sides(on.len(), closed) {
            if let (Some(a), Some(b)) = (on[a], on[b]) {
                list.add_line(a, b, colour).thickness(2.0).build();
            }
        }
    };
    let say = |at: [f32; 2], words: &str| {
        let [w, h] = ui.calc_text_size(words);
        let at = [at[0] + 14.0, at[1] - h - 10.0];
        list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], BEHIND).filled(true).rounding(3.0).build();
        list.add_text(at, WORDS, words);
        crate::ui::kit::overlay::record_overlay(words, at, [w, h]);
    };
    for body in pools.waters().map_or(&[][..], |w| &w.bodies) {
        let picked = tool.picked.as_deref() == Some(body.id.as_str());
        lines(&placed(pools, &body.shape), pools::closed(&body.shape), if picked { ACCENT } else { OUTLINE });
    }
    if let Some(body) = pools.picked() {
        for (n, p) in placed(pools, &body.shape).iter().enumerate() {
            let Some([x, y]) = s.at(*p) else { continue };
            let half = if tool.corner == Some(n) { 6.0 } else { 4.0 };
            list.add_rect([x - half, y - half], [x + half, y + half], ACCENT).filled(true).build();
            crate::ui::kit::overlay::record_overlay_block("water corner", [x - half, y - half], [2.0 * half; 2]);
        }
        if let Some(at) = stem(&body.shape)
            && let Some([x, y]) = s.at(at)
        {
            let tip = y - ARROW;
            list.add_line([x, y], [x, tip + 6.0], ACCENT).thickness(2.0).build();
            list.add_triangle([x, tip - 6.0], [x + 6.0, tip + 6.0], [x - 6.0, tip + 6.0], ACCENT).filled(true).build();
            crate::ui::kit::overlay::record_overlay_block("water height", [x - 7.0, tip - 7.0], [14.0; 2]);
            if matches!(tool.drag, Some(Drag::Height { .. })) {
                say([x, tip], &format!("{:.2} high", at[2]));
            }
        }
    }
    match &tool.drag {
        Some(Drag::Press { from: Some(from), to: Some(to), moved: true, .. }) if tool.way == Way::Sheet => {
            if let Some(shape) = pools::sheet(*from, *to) {
                let places = placed(pools, &shape);
                let on: Vec<[f32; 2]> = places.iter().filter_map(|p| s.at(*p)).collect();
                if let [a, b, c, d] = on[..] {
                    list.add_triangle(a, b, c, FILL).filled(true).build();
                    list.add_triangle(a, c, d, FILL).filled(true).build();
                }
                lines(&places, true, ACCENT);
                if let Some(at) = s.at(*to) {
                    say(at, &size_words(&shape));
                }
            }
        }
        Some(Drag::Press { from: Some(from), to: Some(to), moved: true, .. }) if tool.way == Way::Mirror => {
            lines(&[*from, *to], false, WORDS);
            let copy = pools.picked().and_then(|b| pools::mirrored(&b.shape, [from[0], from[1]], [to[0], to[1]]));
            if let Some(shape) = copy {
                lines(&placed(pools, &shape), pools::closed(&shape), faded(ACCENT, 0.6));
            }
        }
        Some(Drag::Corner(_)) => {
            let shape = pools.picked().map(|b| &b.shape).filter(|shape| matches!(shape, Shape::Rectangle { .. }));
            if let (Some(shape), Some(n)) = (shape, tool.corner)
                && let Some(at) = placed(pools, shape).get(n).and_then(|p| s.at(*p))
            {
                say(at, &size_words(shape));
            }
        }
        _ => {}
    }
    if !tool.stream.is_empty() {
        lines(&tool.stream, false, ACCENT);
        for p in tool.stream.iter().filter_map(|p| s.at(*p)) {
            list.add_circle(p, 4.0, ACCENT).filled(true).build();
        }
        // On to the pointer, where the next bend would be.
        let mouse = ui.io().mouse_pos();
        let over = (0..2).all(|a| mouse[a] >= origin[a] && mouse[a] <= origin[a] + size[a]);
        if let Some(last) = tool.stream.last().and_then(|p| s.at(*p)).filter(|_| over) {
            list.add_line(last, mouse, faded(ACCENT, 0.5)).thickness(2.0).build();
        }
    }
}

fn size_words(shape: &Shape) -> String {
    let Shape::Rectangle { size: [w, d], z, .. } = shape else { return String::new() };
    format!("{w:.1} \u{d7} {d:.1} units, {z:.2} high")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shape_goes_round_and_a_stream_ends() {
        assert_eq!(sides(4, true).collect::<Vec<_>>(), [(0, 1), (1, 2), (2, 3), (3, 0)]);
        assert_eq!(sides(3, false).collect::<Vec<_>>(), [(0, 1), (1, 2)]);
        assert_eq!(sides(0, false).count(), 0);
    }

    #[test]
    fn a_place_near_an_edge_is_so_far_along_it() {
        assert_eq!(off_line([5.0, 3.0], [0.0, 0.0], [10.0, 0.0]), (3.0, 0.5));
        assert_eq!(off_line([13.0, 4.0], [0.0, 0.0], [10.0, 0.0]), (5.0, 1.0), "past its end");
        assert_eq!(off_line([3.0, 4.0], [0.0, 0.0], [0.0, 0.0]), (5.0, 0.0));
    }
}
