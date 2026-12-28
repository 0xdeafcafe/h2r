//! The Fog tool's handles in the picture
//! (docs/apps/studio/design/fog.md, "Handles in the picture").
//!
//! ```text
//!  the ring round the eye ─► how far one sees      drag it nearer or further
//!  the arrow before it    ─► how high the mist is  drag it up or down
//!  the gold arrow         ─► how its patches go by drag its tip: longer is faster
//! ```
//!
//! The thin blue line is where the mist's top meets the ground and the walls.
//!
//! A drag changes the level's air or its mist each frame, which is one step
//! of Undo, and the picture follows.

use ::content::fog_doc::Drift;
use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use super::pool_tool::{Screen, apart, off_line};
use super::stage::Stage;
use super::{Pointer, Press};
use crate::app::rays::{axis_param, ground_hit};
use crate::theme::{ACCENT, faded};

const GOLD: [f32; 4] = [0.95, 0.80, 0.45, 0.8];
const WORDS: [f32; 4] = [1.0; 4];
const SHORE: [f32; 4] = [0.45, 0.80, 1.0, 0.9];
const BEHIND: [f32; 4] = [0.05, 0.06, 0.07, 0.8];
/// How near a handle the pointer is to take it, in points.
const REACH: f32 = 11.0;
/// How long the arrow is, and how far from its middle the square on the mist
/// goes, in world units.
const ARROW: f32 = 46.0;
const SQUARE: f32 = 2.0;
/// The points of the ring.
const ROUND: usize = 96;
/// The ring lies so far under an eye that is lower than what it looks at.
const UNDER: f32 = 1.0;
/// How long the drift's arrow is at one unit a second, and with no drift, in
/// world units. It grows with the root of the speed, so both a breath and a
/// gale fit on the screen.
const LONG: f32 = 4.0;
const STUB: f32 = 0.6;
/// The fastest there is.
const FASTEST: f32 = 20.0;
/// How far to the right of what the camera looks at the arrow begins, for
/// mist that is all over the level.
const BESIDE: f32 = 3.0;
/// With Shift it turns by so many degrees.
const TURN: f32 = 15.0;
/// The pieces of a dashed line, in points.
const DASH: f32 = 5.0;

/// A handle that is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drag {
    /// The mist's height: where the arrow stands, how high it was, and where
    /// along it the pointer took it.
    Height { at: Vec3, grab: f32 },
    /// The ring, which lies at `z`.
    Sight { z: f32 },
    /// The tip of the drift's arrow, which begins at `at`.
    Drift { at: Vec3 },
}

/// How long the arrow of a drift is, and the drift whose arrow is as long.
fn long(speed: f32) -> f32 {
    (LONG * speed.max(0.0).sqrt()).max(STUB)
}

fn speed(long: f32) -> f32 {
    let speed = if long > STUB { (long / LONG).powi(2) } else { 0.0 };
    ((speed * 100.0).round() / 100.0).min(FASTEST)
}

/// The place the arrow of `drift` ends.
fn tip(at: Vec3, drift: Drift) -> Vec3 {
    let (sin, cos) = drift.towards.to_radians().sin_cos();
    let long = long(drift.speed);
    [at[0] + cos * long, at[1] + sin * long, at[2]]
}

/// The drift whose arrow goes from `at` to `to`.
fn drawn(at: Vec3, to: Vec3, shift: bool) -> Drift {
    let way = [to[0] - at[0], to[1] - at[1]];
    let step = if shift { TURN } else { 1.0 };
    let towards = (way[1].atan2(way[0]).to_degrees() / step).round() * step;
    Drift { towards, speed: speed(way[0].hypot(way[1])), wind: None }
}

/// The way something goes, in words: 0 degrees is north and 90 west.
fn compass(towards: f32) -> &'static str {
    const WAYS: [&str; 8] = ["north", "north-west", "west", "south-west", "south", "south-east", "east", "north-east"];
    WAYS[((towards / 45.0).round() as i32).rem_euclid(8) as usize]
}

/// Where the drift's arrow begins, for mist with no middle.
fn beside(camera: &Camera, z: f32) -> Vec3 {
    let to = camera.forward();
    let long = to[0].hypot(to[1]).max(1e-6);
    [camera.target[0] + to[1] / long * BESIDE, camera.target[1] - to[0] / long * BESIDE, z]
}

/// The height the ring lies at for an eye: on the ground it looks at.
fn ring_z(camera: &Camera) -> f32 {
    camera.target[2].min(camera.eye()[2] - UNDER)
}

/// How wide a ring at `z` is whose every place is `far` from the eye; `None`
/// where all of it is nearer than the ground.
fn ring(eye: Vec3, z: f32, far: f32) -> Option<f32> {
    let down = eye[2] - z;
    (far > down.abs()).then(|| (far * far - down * down).sqrt())
}

/// The place of the ring straight ahead, where it is held.
fn ahead(camera: &Camera, z: f32, wide: f32) -> Vec3 {
    let (eye, to) = (camera.eye(), camera.forward());
    let long = to[0].hypot(to[1]).max(1e-6);
    [eye[0] + to[0] / long * wide, eye[1] + to[1] / long * wide, z]
}

/// Where the arrow stands: over what the camera looks at.
fn stem(camera: &Camera, height: f32) -> Vec3 {
    [camera.target[0], camera.target[1], height]
}

fn apart3(a: Vec3, b: Vec3) -> f32 {
    (0..3).map(|i| (a[i] - b[i]) * (a[i] - b[i])).sum::<f32>().sqrt()
}

/// The pointer while the Fog tool is in hand. Answers whether the tool took
/// it.
pub(super) fn input(
    ui: &Ui,
    stage: &mut dyn Stage,
    pointer: &Pointer,
    press: Press,
    hovered: bool,
    size: [f32; 2],
) -> bool {
    let Some(fogs) = stage.fogs() else { return false };
    if let Some(drag) = fogs.held() {
        match drag {
            Drag::Height { at, grab } => {
                if let Some(now) = axis_param(&pointer.ray, at, [0.0, 0.0, 1.0]) {
                    fogs.set_mist_height(at[2] + now - grab);
                }
            }
            // Over the horizon it stays where it was.
            Drag::Sight { z } => {
                if let Some(hit) = ground_hit(&pointer.ray, z) {
                    fogs.set_sight(apart3(hit, pointer.camera.eye()));
                }
            }
            Drag::Drift { at } => {
                if let Some(hit) = ground_hit(&pointer.ray, at[2]) {
                    fogs.set_drift(drawn(at, hit, ui.io().key_shift()));
                }
            }
        }
        if !ui.is_mouse_down(MouseButton::Left) || press.released {
            fogs.hold(None);
        }
        crate::perf::keep_drawing("fog handle");
        return true;
    }
    let inside = hovered && pointer.uv.iter().all(|c| (0.0..=1.0).contains(c));
    if press.cancel || !inside || !press.pressed {
        return false;
    }
    let pixel: [f32; 2] = std::array::from_fn(|i| pointer.uv[i] * size[i]);
    let camera = &pointer.camera;
    let screen = Screen { camera, aspect: pointer.aspect, origin: [0.0; 2], size };
    let near = |p: Vec3| screen.at(p).is_some_and(|at| apart(pixel, at) <= REACH);
    let on_arrow = |at| screen.at(at).is_some_and(|[x, y]| off_line(pixel, [x, y], [x, y - ARROW]).0 <= REACH);
    if let Some(at) = fogs.mist_height().map(|z| stem(camera, z)).filter(|at| on_arrow(*at))
        && let Some(grab) = axis_param(&pointer.ray, at, [0.0, 0.0, 1.0])
    {
        fogs.hold(Some(Drag::Height { at, grab }));
        return true;
    }
    let z = ring_z(camera);
    if let Some((at, drift)) = fogs.drift().map(|(at, drift)| (at.unwrap_or_else(|| beside(camera, z)), drift))
        && near(tip(at, drift))
    {
        fogs.hold(Some(Drag::Drift { at }));
        return true;
    }
    let wide = fogs.sight().and_then(|far| ring(camera.eye(), z, far));
    if wide.is_some_and(|wide| near(ahead(camera, z, wide))) {
        fogs.hold(Some(Drag::Sight { z }));
        return true;
    }
    false
}

/// The ring, the arrows and the line of the mist's top, over the picture
/// `camera` drew.
pub(super) fn overlay(ui: &Ui, stage: &mut dyn Stage, camera: &Camera, origin: [f32; 2], size: [f32; 2]) {
    let Some(fogs) = stage.fogs() else { return };
    let (height, sight, held) = (fogs.mist_height(), fogs.sight(), fogs.held());
    let s = Screen { camera, aspect: size[0] / size[1].max(1.0), origin, size };
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect(origin, [origin[0] + size[0], origin[1] + size[1]], true);
    let round = |places: &[Vec3], colour: [f32; 4]| {
        let on: Vec<Option<[f32; 2]>> = places.iter().map(|p| s.at(*p)).collect();
        for (n, a) in on.iter().enumerate() {
            if let (Some(a), Some(b)) = (a, on[(n + 1) % on.len()]) {
                list.add_line(*a, b, colour).thickness(2.0).build();
            }
        }
    };
    let say = |at: [f32; 2], words: &str| {
        let [w, h] = ui.calc_text_size(words);
        let at = [at[0] + 14.0, at[1] - h - 10.0];
        list.add_rect([at[0] - 5.0, at[1] - 3.0], [at[0] + w + 5.0, at[1] + h + 3.0], BEHIND)
            .filled(true)
            .rounding(3.0)
            .build();
        list.add_text(at, WORDS, words);
        crate::ui::kit::overlay::record_overlay(words, at, [w, h]);
    };
    let dashed = |[x0, y0]: [f32; 2], [x1, y1]: [f32; 2], colour: [f32; 4]| {
        let count = (apart([x0, y0], [x1, y1]) / DASH).clamp(1.0, 200.0) as usize;
        let on = |n: usize| n as f32 / count as f32;
        for n in (0..count).step_by(2) {
            let ends = [on(n), on(n + 1)].map(|t| [x0 + (x1 - x0) * t, y0 + (y1 - y0) * t]);
            list.add_line(ends[0], ends[1], colour).thickness(1.5).build();
        }
    };
    let z = if let Some(Drag::Sight { z }) = held { z } else { ring_z(camera) };
    let eye = camera.eye();
    for [a, b] in fogs.shore(eye).iter() {
        if let (Some(a), Some(b)) = (s.at(*a), s.at(*b)) {
            list.add_line(a, b, SHORE).thickness(1.5).build();
        }
    }
    if let Some(wide) = fogs.ringed().and_then(|far| ring(eye, z, far)) {
        let turn = |n: usize| (n as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
        let places: Vec<Vec3> = (0..ROUND).map(turn).map(|(sin, cos)| [eye[0] + cos * wide, eye[1] + sin * wide, z]).collect();
        round(&places, faded(WORDS, 0.6));
    }
    if let Some((at, far)) = fogs.within() {
        let [x, y, z] = at.unwrap_or_else(|| [camera.target[0], camera.target[1], ring_z(camera)]);
        let turn = |n: usize| (n as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
        let places: Vec<Vec3> = (0..ROUND).map(turn).map(|(sin, cos)| [x + cos * far, y + sin * far, z]).collect();
        round(&places, WORDS);
        if let Some(at) = s.at([x, y, z]) {
            say(at, &format!("One sees {far:.1} in it"));
        }
    }
    if let Some((at, drift)) = fogs.drift() {
        let at = match held {
            Some(Drag::Drift { at }) => at,
            _ => at.unwrap_or_else(|| beside(camera, ring_z(camera))),
        };
        if let (Some(from), Some([x, y])) = (s.at(at), s.at(tip(at, drift))) {
            list.add_line(from, [x, y], GOLD).thickness(3.0).build();
            list.add_circle(from, 4.0, WORDS).filled(true).build();
            // Its head goes the way the line does on the screen.
            let off = apart(from, [x, y]).max(1e-3);
            let way = [(x - from[0]) / off, (y - from[1]) / off];
            let side = |k: f32| [x - way[0] * 8.0 - way[1] * 6.0 * k, y - way[1] * 8.0 + way[0] * 6.0 * k];
            list.add_triangle([x + way[0] * 6.0, y + way[1] * 6.0], side(1.0), side(-1.0), GOLD).filled(true).build();
            crate::ui::kit::overlay::record_overlay_block("mist drift", [x - 7.0, y - 7.0], [14.0; 2]);
            let words = if drift.wind.is_some() { format!("Drift {:.2}, with the wind", drift.speed) } else if drift.speed > 0.0 { format!("Drift {:.2}, to the {}", drift.speed, compass(drift.towards)) } else { "It stands still".to_owned() };
            say([x, y], &words);
        }
    }
    if let Some((far, wide)) = sight.and_then(|far| Some((far, ring(eye, z, far)?))) {
        let places: Vec<Vec3> = (0..ROUND)
            .map(|n| (n as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos())
            .map(|(sin, cos)| [eye[0] + cos * wide, eye[1] + sin * wide, z])
            .collect();
        round(&places, GOLD);
        if let Some([x, y]) = s.at(ahead(camera, z, wide)) {
            let half = if matches!(held, Some(Drag::Sight { .. })) { 7.0 } else { 5.0 };
            list.add_circle([x, y], half, GOLD).filled(true).build();
            crate::ui::kit::overlay::record_overlay_block("fog sight", [x - half, y - half], [2.0 * half; 2]);
            say([x, y], &format!("You see {far:.0} units"));
        }
    }
    let at = match held {
        Some(Drag::Height { at, .. }) => height.map(|z| [at[0], at[1], z]),
        _ => height.map(|z| stem(camera, z)),
    };
    if let Some(at) = at
        && let Some([x, y]) = s.at(at)
    {
        let square = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
        round(&square.map(|[a, b]| [at[0] + a * SQUARE, at[1] + b * SQUARE, at[2]]), faded(ACCENT, 0.7));
        let tip = y - ARROW;
        list.add_line([x, y], [x, tip + 6.0], ACCENT).thickness(2.0).build();
        list.add_triangle([x, tip - 6.0], [x + 6.0, tip + 6.0], [x - 6.0, tip + 6.0], ACCENT).filled(true).build();
        crate::ui::kit::overlay::record_overlay_block("mist height", [x - 7.0, tip - 7.0], [14.0; 2]);
        let over = fogs.under([at[0], at[1]], at[2]).map(|z| at[2] - z).filter(|over| *over > 0.0);
        if let Some(foot) = over.and_then(|over| s.at([at[0], at[1], at[2] - over])) {
            dashed([x, y], foot, WORDS);
            list.add_line([foot[0] - 5.0, foot[1]], [foot[0] + 5.0, foot[1]], WORDS).thickness(2.0).build();
        }
        let over = over.map(|over| format!(", {over:.2} over the ground")).unwrap_or_default();
        say([x, tip], &format!("Ceiling {:.2}{over}", at[2]));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_drift_is_the_one_its_arrow_was_drawn_for() {
        let at = [2.0, -1.0, 0.5];
        for (towards, speed) in [(0.0, 0.25), (90.0, 1.0), (-135.0, 9.0)] {
            let drift = Drift { towards, speed, wind: None };
            let back = drawn(at, tip(at, drift), false);
            assert!((back.towards - towards).abs() < 1e-3 && (back.speed - speed).abs() < 0.011, "{back:?}");
        }
        assert_eq!(drawn(at, [2.1, -1.0, 0.5], false).speed, 0.0, "a stub stands still");
        assert_eq!(drawn([0.0; 3], [3.0, 1.0, 0.0], true).towards, 15.0);
        assert_eq!([0.0, 90.0, 180.0, -90.0, 359.0, 50.0].map(compass), ["north", "west", "south", "east", "north", "north-west"]);
    }

    #[test]
    fn every_place_of_the_ring_is_as_far_off_as_one_sees() {
        let eye = [1.0, 2.0, 12.0];
        let wide = ring(eye, 0.0, 13.0).unwrap();
        assert!((wide - 5.0).abs() < 1e-4);
        assert!((apart3([1.0 + wide, 2.0, 0.0], eye) - 13.0).abs() < 1e-4);
        assert_eq!(ring(eye, 0.0, 11.0), None, "nothing on the ground is as near");
    }
}
