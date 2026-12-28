//! What a camera sees, at any size and shape.
//!
//! ```text
//!        wide               square       tall
//!   ┌──┬───────┬──┐       ┌───────┐    ┌───────┐
//!   │  │ `lens`│  │       │ `lens`│    ├───────┤
//!   │  │ across│  │       │       │    │ `lens`│
//!   └──┴───────┴──┘       └───────┘    ├───────┤
//!                                      └───────┘
//! ```
//!
//! The middle square is the same in all three, so a shot that is right in
//! one is right in the others.

use crate::math::{Axes, Vec3, about, add, along, cross, dot, scale, sub, unit};
use crate::moment::{Camera, Shake};

/// The camera at one moment, for a picture of one shape.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub eye: Vec3,
    /// Forward, left and up, each one long.
    pub axes: Axes,
    /// From the picture's foot to its top, radians.
    pub fov_y: f32,
    /// How many times as wide as it is high.
    pub aspect: f32,
}

/// The narrowest and the widest lens, degrees.
pub const LENS: [f32; 2] = [2.0, 120.0];

/// A slow wander with a tremble in it, about -1 to 1. Each `lane` its own.
fn wander(seconds: f64, seed: u32, lane: u32) -> f32 {
    // Rates with no common beat, so it never repeats in a film.
    const RATES: [(f64, f64); 5] = [(0.31, 0.42), (0.73, 0.28), (1.37, 0.16), (2.89, 0.09), (6.13, 0.05)];
    let mut state = (u64::from(seed) << 32 | u64::from(lane)).wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut next = || {
        state = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        state = (state ^ (state >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        state ^= state >> 31;
        (state >> 11) as f64 / (1u64 << 53) as f64
    };
    RATES.iter().map(|(rate, much)| ((seconds * rate + next()) * std::f64::consts::TAU).sin() * much).sum::<f64>() as f32
}

/// How far a hand moves the camera: its turn (up, left, over; radians) and
/// its place, world units, along its own axes.
fn shaken(shake: Shake, seconds: f64) -> ([f32; 3], Vec3) {
    let amount = shake.amount.clamp(0.0, 1.0);
    let at = |lane| wander(seconds, shake.seed, lane) * amount;
    let turn = [at(0) * 0.030, at(1) * 0.034, at(2) * 0.018];
    (turn, [at(3) * 0.010, at(4) * 0.022, at(5) * 0.020])
}

impl View {
    /// `camera` at `seconds` of the film, for a picture `size` pixels large.
    pub fn of(camera: &Camera, seconds: f64, size: [u32; 2]) -> Self {
        let forward = unit(sub(camera.toward, camera.at)).unwrap_or([1.0, 0.0, 0.0]);
        // Straight up or down there is no level left hand: it keeps +y.
        let left = unit(cross([0.0, 0.0, 1.0], forward)).unwrap_or([0.0, 1.0, 0.0]);
        let mut axes = [forward, left, cross(forward, left)];
        let ([up, side, over], moved) = shaken(camera.shake, seconds);
        let turn = |axes: Axes, about_axis: Vec3, by: f32| {
            let turned = about(about_axis, by);
            axes.map(|v| along(&turned, v))
        };
        axes = turn(axes, axes[1], up);
        axes = turn(axes, axes[2], side);
        axes = turn(axes, axes[0], camera.tilt.to_radians() + over);
        let eye = add(camera.at, along(&axes, moved));
        let [width, height] = size.map(|v| v.max(1) as f32);
        let aspect = width / height;
        let half = (camera.lens.clamp(LENS[0], LENS[1]).to_radians() * 0.5).tan();
        let half = if aspect >= 1.0 { half } else { half / aspect };
        Self { eye, axes, fov_y: half.atan() * 2.0, aspect }
    }

    fn half(&self) -> [f32; 2] {
        let high = (self.fov_y * 0.5).tan();
        [high * self.aspect, high]
    }

    /// Where `p` is in the picture, 0 to 1 from its top left, and how far
    /// before the camera. None behind it.
    pub fn project(&self, p: Vec3) -> Option<([f32; 2], f32)> {
        let [ahead, left, up] = crate::math::against(&self.axes, sub(p, self.eye));
        let [wide, high] = self.half();
        (ahead > 1e-4).then(|| ([0.5 - left / ahead / wide * 0.5, 0.5 - up / ahead / high * 0.5], ahead))
    }

    /// The way from the eye through a place of the picture, one long.
    pub fn ray(&self, at: [f32; 2]) -> Vec3 {
        let [wide, high] = self.half();
        let across = scale(self.axes[1], (1.0 - at[0] * 2.0) * wide);
        let up = scale(self.axes[2], (1.0 - at[1] * 2.0) * high);
        unit(add(self.axes[0], add(across, up))).unwrap_or(self.axes[0])
    }

    /// How far before the camera `p` is, along the way it looks.
    pub fn depth(&self, p: Vec3) -> f32 {
        dot(self.axes[0], sub(p, self.eye))
    }

    /// The same camera on a stage that stands at `stage` of a level.
    pub fn carried(&self, stage: &crate::math::Frame) -> Self {
        Self { eye: stage.point(self.eye), axes: self.axes.map(|v| along(&stage.axes, v)), ..*self }
    }
}

/// The part of a picture between its black bars: the first and the last row,
/// 0 to 1.
pub fn between_bars(aspect: f32, bars: Option<f32>) -> [f32; 2] {
    match bars {
        Some(bars) if bars > aspect && bars.is_finite() => {
            let part = aspect / bars;
            [(1.0 - part) * 0.5, (1.0 + part) * 0.5]
        }
        _ => [0.0, 1.0],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::math::{far, near};

    const SHAPES: [[u32; 2]; 3] = [[1920, 1080], [1080, 1080], [1080, 1920]];

    #[test]
    fn the_middle_square_is_the_same_in_every_shape() {
        let camera = Camera::default();
        let p = [0.1, 0.25, 0.7];
        let from_middle = SHAPES.map(|size| {
            let (at, _) = View::of(&camera, 0.0, size).project(p).unwrap();
            let short = size[0].min(size[1]) as f32;
            [(at[0] - 0.5) * size[0] as f32 / short, (at[1] - 0.5) * size[1] as f32 / short]
        });
        for other in &from_middle[1..] {
            assert!((from_middle[0][0] - other[0]).abs() < 1e-4 && (from_middle[0][1] - other[1]).abs() < 1e-4);
        }
    }

    #[test]
    fn a_ray_goes_through_what_it_was_projected_from() {
        let camera = Camera { tilt: 12.0, shake: Shake { amount: 1.0, seed: 4 }, ..Camera::default() };
        for size in SHAPES {
            let view = View::of(&camera, 3.7, size);
            let p = [0.2, -0.3, 0.9];
            let (at, _) = view.project(p).unwrap();
            assert!(near(add(view.eye, scale(view.ray(at), far(p, view.eye))), p));
        }
    }

    #[test]
    fn what_is_to_the_left_and_above_is_drawn_there() {
        let camera = Camera { at: [-3.0, 0.0, 0.0], toward: [0.0; 3], ..Camera::default() };
        let (at, ahead) = View::of(&camera, 0.0, [800, 600]).project([0.0, 0.5, 0.5]).unwrap();
        assert!(at[0] < 0.5 && at[1] < 0.5 && (ahead - 3.0).abs() < 1e-4);
        assert!(View::of(&camera, 0.0, [800, 600]).project([-4.0, 0.0, 0.0]).is_none());
        // Tilted to the right, the top of a thing leans to the left.
        let tilted = Camera { tilt: 20.0, ..camera };
        assert!(View::of(&tilted, 0.0, [800, 600]).project([0.0, 0.0, 0.5]).unwrap().0[0] < 0.5);
    }

    #[test]
    fn a_hand_shakes_a_little_the_same_way_each_time() {
        let steady = Camera::default();
        let held = Camera { shake: Shake { amount: 1.0, seed: 1 }, ..steady };
        let size = SHAPES[0];
        assert_eq!(View::of(&held, 2.0, size), View::of(&held, 2.0, size));
        assert_ne!(View::of(&held, 2.0, size), View::of(&held, 2.1, size));
        let most = (0..600).map(|i| {
            let (a, b) = (View::of(&held, f64::from(i) / 60.0, size), View::of(&steady, 0.0, size));
            crate::math::angle(a.axes[0], b.axes[0]).to_degrees()
        });
        let most = most.fold(0.0, f32::max);
        assert!((0.5..4.0).contains(&most), "{most}");
    }

    #[test]
    fn bars_are_only_where_the_picture_is_higher_than_they_leave() {
        assert_eq!(between_bars(16.0 / 9.0, None), [0.0, 1.0]);
        assert_eq!(between_bars(2.4, Some(2.35)), [0.0, 1.0]);
        let [top, foot] = between_bars(16.0 / 9.0, Some(2.35));
        assert!((foot - top - 16.0 / 9.0 / 2.35).abs() < 1e-5 && (top + foot - 1.0).abs() < 1e-5);
    }
}
