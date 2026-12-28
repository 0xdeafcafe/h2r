//! Him as a shape: how he is turned, where his eye is on the window, the
//! light in it, and the plain ball with an eye that stands in for him on a
//! computer with no Halo 1. His own model is read from the person's disc by
//! Studio (`app::spark_model`) and is drawn with [`basis`]; nothing of it is
//! here.

use std::f32::consts::{PI, TAU};

use crate::{Pose, Shape, mix};

/// Half his height, in the units of his model.
pub const HALF: f32 = 0.11;
/// The person's eye is this many halves of him away.
pub const AWAY: f32 = 4.0;
/// His picture reaches this many halves of him from his middle.
pub const REACH: f32 = 1.5;
/// His eye from his middle, right, up and towards the person: the model's
/// `glow eye` marker, in halves.
const EYE: P3 = [0.0, 0.08, 0.84];
const EYE_WIDE: f32 = 0.30;

const BLUE: [f32; 3] = [0.38, 0.74, 1.0];
const RED: [f32; 3] = [1.0, 0.22, 0.16];
const METAL: [f32; 3] = [0.56, 0.59, 0.63];
/// Where the light on the ball comes from: over the left shoulder.
const LIGHT: P3 = [-0.48, 0.62, 0.62];
/// How many flat sides a turned part has.
const SIDES: usize = 20;
const BANDS: usize = 10;

/// Right, up and towards the person.
type P3 = [f32; 3];

fn turned(pose: &Pose, [x, y, z]: P3) -> P3 {
    let (s, c) = pose.yaw.sin_cos();
    let [x, z] = [x * c + z * s, z * c - x * s];
    let (s, c) = pose.pitch.sin_cos();
    let [y, z] = [y * c - z * s, z * c + y * s];
    let (s, c) = pose.roll.sin_cos();
    [x * c + y * s, y * c - x * s, z]
}

/// On the window, as the camera of his picture sees it.
fn placed(pose: &Pose, half: f32, p: P3) -> [f32; 2] {
    let [x, y, z] = turned(pose, p);
    let near = AWAY / (AWAY - z);
    [pose.at[0] + x * near * half, pose.at[1] - y * near * half]
}

/// His forward, left and up in Halo's axes (forward, left, up) as somebody
/// sees him who stands along +x and looks back at him.
pub fn basis(pose: &Pose) -> [[f32; 3]; 3] {
    [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].map(|axis| {
        let [right, up, near] = turned(pose, axis);
        [near, right, up]
    })
}

/// Half the angle his picture's camera sees, up and down, in radians.
pub fn half_view() -> f32 {
    (REACH / AWAY).atan()
}

/// The square his picture lies on at `pose`, `size` points tall himself:
/// left, top, right, bottom.
pub fn square(pose: &Pose, size: f32) -> [f32; 4] {
    let r = size * 0.5 * REACH;
    [pose.at[0] - r, pose.at[1] - r, pose.at[0] + r, pose.at[1] + r]
}

/// Where the light leaves his eye, in points.
pub fn eye(pose: &Pose, size: f32) -> [f32; 2] {
    placed(pose, size * 0.5, EYE)
}

fn eye_ink(pose: &Pose) -> [f32; 3] {
    std::array::from_fn(|i| mix(BLUE[i], RED[i], pose.red))
}

fn fan(centre: [f32; 2], round: &[[f32; 2]], inner: [f32; 4], outer: [f32; 4], out: &mut Vec<Shape>) {
    for i in 0..round.len() {
        let next = round[(i + 1) % round.len()];
        out.push(Shape { points: [centre, round[i], next, centre], inks: [inner, outer, outer, inner] });
    }
}

/// The light in his eye, over him: a bright middle that narrows to a slit as
/// `open` goes, and a halo. None when he has turned his back.
pub fn light(pose: &Pose, size: f32) -> Vec<Shape> {
    let half = size * 0.5;
    let facing = turned(pose, [0.0, 0.0, 1.0])[2].clamp(0.0, 1.0);
    let glow = pose.glow * facing.sqrt();
    let mut out = Vec::with_capacity(3 * SIDES);
    if glow <= 0.01 {
        return out;
    }
    let ink = eye_ink(pose);
    let pale = ink.map(|c| mix(c, 1.0, 0.75));
    let centre = eye(pose, size);
    let ring = |r: f32, tall: f32| -> Vec<[f32; 2]> {
        (0..SIDES).map(|i| {
            let (s, c) = (TAU * i as f32 / SIDES as f32).sin_cos();
            placed(pose, half, [EYE[0] + s * r, EYE[1] + c * r * tall, EYE[2]])
        }).collect()
    };
    let solid = |[r, g, b]: [f32; 3], a: f32| [r, g, b, a.clamp(0.0, 1.0)];
    let slit = pose.open.clamp(0.12, 1.0);
    fan(centre, &ring(EYE_WIDE * 3.0, 1.0), solid(ink, 0.42 * glow), solid(ink, 0.0), &mut out);
    fan(centre, &ring(EYE_WIDE, slit), solid(ink, 0.95 * glow), solid(ink, 0.10 * glow), &mut out);
    fan(centre, &ring(EYE_WIDE * 0.5, slit), solid(pale, glow), solid(ink, 0.35 * glow), &mut out);
    out
}

/// The ball with an eye, the furthest sides first, without its [`light`].
pub fn ball(pose: &Pose, size: f32) -> Vec<Shape> {
    let half = size * 0.5;
    let at = |radius: f32, band: usize, side: usize| {
        let (up, round) = (PI * band as f32 / BANDS as f32).sin_cos();
        let (s, c) = (TAU * side as f32 / SIDES as f32).sin_cos();
        // Turned about the way he looks, so that the eye sits in a ring.
        [radius * up * s, radius * up * c, radius * round]
    };
    let mut sides = Vec::with_capacity(BANDS * SIDES / 2);
    for band in 0..BANDS {
        for side in 0..SIDES {
            let corners = [at(0.86, band, side), at(0.86, band, side + 1), at(0.86, band + 1, side + 1), at(0.86, band + 1, side)];
            let seen = corners.map(|p| turned(pose, p));
            let n: P3 = std::array::from_fn(|i| seen.iter().map(|p| p[i]).sum::<f32>() / (4.0 * 0.86));
            if n[2] <= 0.0 {
                continue;
            }
            let lit = n.iter().zip(LIGHT).map(|(a, b)| a * b).sum::<f32>().max(0.0);
            // The socket is dark, and a seam goes round his middle.
            let own = if band < 2 { 0.22 } else if band == BANDS / 2 { 0.6 } else { 1.0 };
            let shade = own * (0.22 + 0.70 * lit) + 0.35 * lit.powi(14);
            let ink = [METAL[0] * shade, METAL[1] * shade, METAL[2] * shade].map(|c| c.min(1.0));
            let shape = Shape { points: corners.map(|p| placed(pose, half, p)), inks: [[ink[0], ink[1], ink[2], 1.0]; 4] };
            sides.push((n[2], shape));
        }
    }
    sides.sort_by(|a, b| a.0.total_cmp(&b.0));
    sides.into_iter().map(|(_, shape)| shape).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pose() -> Pose {
        Pose { at: [100.0, 100.0], yaw: 0.0, pitch: 0.0, roll: 0.0, glow: 1.0, open: 1.0, red: 0.0 }
    }

    #[test]
    fn the_eye_goes_where_he_turns() {
        assert!((eye(&pose(), 60.0)[0] - 100.0).abs() < 1e-3);
        let turned = Pose { yaw: 0.8, ..pose() };
        assert!(eye(&turned, 60.0)[0] > 110.0);
        // His model turns the same way: forward leans to the same side.
        let [forward, left, up] = basis(&turned);
        assert!(forward[1] > 0.5 && forward[0] > 0.5);
        let dot = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        assert!(dot(forward, left).abs() < 1e-5 && dot(left, up).abs() < 1e-5 && (dot(up, up) - 1.0).abs() < 1e-5);
    }

    #[test]
    fn at_rest_his_axes_are_halos() {
        assert_eq!(basis(&pose()), [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    #[test]
    fn his_eye_is_blue_and_red_when_something_is_wrong() {
        let ink = |red: f32| light(&Pose { red, ..pose() }, 60.0)[0].inks[0];
        let [calm, wrong] = [ink(0.0), ink(1.0)];
        assert!(calm[2] > calm[0] && wrong[0] > wrong[2]);
        assert!(light(&Pose { yaw: PI, ..pose() }, 60.0).is_empty(), "it shines through the back of him");
    }

    #[test]
    fn he_stays_in_his_square() {
        for yaw in [0.0, 0.9, -2.0] {
            let pose = Pose { yaw, pitch: 0.4, ..pose() };
            let [l, t, r, b] = square(&pose, 60.0);
            for [x, y] in ball(&pose, 60.0).iter().flat_map(|s| s.points) {
                assert!((l..=r).contains(&x) && (t..=b).contains(&y));
            }
        }
    }
}
