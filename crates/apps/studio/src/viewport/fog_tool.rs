//! The Fog tool's two handles in the picture
//! (docs/apps/studio/design/fog.md, "Handles in the picture").
//!
//! ```text
//!  the ring round the eye ─► how far one sees      drag it nearer or further
//!  the arrow before it    ─► how high the mist is  drag it up or down
//! ```
//!
//! A drag changes the level's air or its mist each frame, which is one step
//! of Undo, and the picture follows.

use dear_imgui_rs::{MouseButton, Ui};
use scenario_edit::geometry::{Camera, Vec3};

use super::pool_tool::{Screen, apart};
use super::stage::Stage;
use super::{Pointer, Press};
use crate::app::blockout::{axis_param, ground_hit};
use crate::theme::{ACCENT, faded};
use crate::ui::controls;

const RING: [f32; 4] = [0.95, 0.80, 0.45, 0.8];
const WORDS: [f32; 4] = [1.0; 4];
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

/// A handle that is held.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Drag {
    /// The mist's height: where the arrow stands, how high it was, and where
    /// along it the pointer took it.
    Height { at: Vec3, grab: f32 },
    /// The ring, which lies at `z`.
    Sight { z: f32 },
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
    let near = |p: Vec3, up: f32| screen.at(p).is_some_and(|[x, y]| apart(pixel, [x, y - up]) <= REACH);
    if let Some(at) = fogs.mist_height().map(|z| stem(camera, z)).filter(|at| near(*at, ARROW))
        && let Some(grab) = axis_param(&pointer.ray, at, [0.0, 0.0, 1.0])
    {
        fogs.hold(Some(Drag::Height { at, grab }));
        return true;
    }
    let z = ring_z(camera);
    let wide = fogs.sight().and_then(|far| ring(camera.eye(), z, far));
    if wide.is_some_and(|wide| near(ahead(camera, z, wide), 0.0)) {
        fogs.hold(Some(Drag::Sight { z }));
        return true;
    }
    false
}

/// The ring and the arrow, over the picture `camera` drew.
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
        controls::record_overlay(words, at, [w, h]);
    };
    let z = if let Some(Drag::Sight { z }) = held { z } else { ring_z(camera) };
    let eye = camera.eye();
    if let Some((far, wide)) = sight.and_then(|far| Some((far, ring(eye, z, far)?))) {
        let places: Vec<Vec3> = (0..ROUND)
            .map(|n| (n as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos())
            .map(|(sin, cos)| [eye[0] + cos * wide, eye[1] + sin * wide, z])
            .collect();
        round(&places, RING);
        if let Some([x, y]) = s.at(ahead(camera, z, wide)) {
            let half = if matches!(held, Some(Drag::Sight { .. })) { 7.0 } else { 5.0 };
            list.add_circle([x, y], half, RING).filled(true).build();
            controls::record_overlay_block("fog sight", [x - half, y - half], [2.0 * half; 2]);
            say([x, y], &format!("One sees {far:.0} units"));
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
        controls::record_overlay_block("mist height", [x - 7.0, tip - 7.0], [14.0; 2]);
        if matches!(held, Some(Drag::Height { .. })) {
            say([x, tip], &format!("Mist up to {:.2}", at[2]));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_place_of_the_ring_is_as_far_off_as_one_sees() {
        let eye = [1.0, 2.0, 12.0];
        let wide = ring(eye, 0.0, 13.0).unwrap();
        assert!((wide - 5.0).abs() < 1e-4);
        assert!((apart3([1.0 + wide, 2.0, 0.0], eye) - 13.0).abs() < 1e-4);
        assert_eq!(ring(eye, 0.0, 11.0), None, "nothing on the ground is as near");
    }
}
