//! The vehicle's function export: Halo 1's `0x35a70` (**E**,
//! docs/games/h1/physics.md, "Outputs"), the vehicle type definition's
//! export slot. It fills the object's four function inputs A to D
//! (object `+0xd4..+0xe0`) from the sources the definition names
//! (`vehi +0x31c`, four `i16`), each 0 to 1 for the model's functions.
//!
//! | Source | Value (before the 0 to 1 clamp of `0x35ec8`) |
//! |---|---|
//! | 0 | the slot keeps its value |
//! | 1, 28 to 31 | the speed over the larger speed limit |
//! | 2 | the speed over the forward limit, 0 backing up |
//! | 3 | the speed over the reverse limit, 0 going forward |
//! | 4, 5, 6 | the slide over the larger, the left, the right slide limit |
//! | 7 | the larger of 1 and 4 |
//! | 8, 9, 10 | the turn over the larger, the left, the right turn limit |
//! | 11, 12 | the crouch and brake bits, 1 or 0 (no clamp) |
//! | 13 | 0 (no clamp) |
//! | 14 | the velocity's length over the larger speed limit |
//! | 15, 16 | the same in water (object flags `& 0x1c`), on the ground (`& 2`), else 0 (no clamp) |
//! | 17, 18 and 19 | the velocity along the forward, along the up, over the larger speed limit |
//! | 20, 21 | the left and right tread travel over the wheel circumference |
//! | 22, 23 | the speed less the turn, the speed plus the turn, over the larger speed limit |
//! | 24 to 27 | the wheels' travel over the wheel circumference |
//! | 32 | the square of the velocity across the forward times 3.33 |
//! | 33, 34 | the hover and thrust words |
//! | 35 | 14's forward share blended toward 2's by the air ticks |
//! | 36 | the velocity's length over the forward limit, times the thrust, less 0.05, times 1.18 |
//! | other | 0 (no clamp) |
//!
//! Each value is the register's, divided at 53 bits, and stored as `f32`.

use h1_contract::physics::vehicle::Vehicle;

use crate::physics::{Pose, ld, st};
use crate::state::{VehicleState, vehicle_flag};

/// `0x1f0d40`: the scale of the velocity across the forward (source 32).
const ACROSS: f32 = f32::from_bits(0x4055_5555);
/// `0x1f0a9c`: source 35's weight of an air tick.
const AIR_TICK: f32 = f32::from_bits(0x3e4c_cccd);
/// `0x1f0b0c` and `0x1f0d64`: source 36's offset and scale.
const THRUST_OFFSET: f32 = f32::from_bits(0x3d4c_cccd);
const THRUST_SCALE: f32 = f32::from_bits(0x3f96_9697);
/// The object flag bits sources 15 and 16 test (object `+0x04`).
const WATER: u32 = 0x1c;
const GROUND: u32 = 0x02;

/// `0x35ec8` (**E**): below 0 is 0, above 1 is 1, NaN passes.
fn clamp01(x: f64) -> f64 {
    if x < 0.0 {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    }
}

/// `0x35aa7..0x35b4e`: `|a|` and `|b|`, each stored, and the first of them
/// when it is greater, else the second.
fn limits(a: f32, b: f32) -> (f32, f32, f32) {
    let (a, b) = (st(ld(a).abs()), st(ld(b).abs()));
    (if ld(a) > ld(b) { a } else { b }, a, b)
}

/// `0x111d0` (**E**): `sqrt((x x + y y) + z z)`, the register's.
fn length(v: [f32; 3]) -> f64 {
    let [x, y, z] = v.map(ld);
    ((x * x + y * y) + z * z).sqrt()
}

/// `(a.z b.z + a.y b.y) + a.x b.x`, as sources 17 to 19 and 35 sum it.
fn along(v: [f32; 3], axis: [f32; 3]) -> f64 {
    let (v, a) = (v.map(ld), axis.map(ld));
    (v[2] * a[2] + v[1] * a[1]) + v[0] * a[0]
}

/// `0xb1050` (**E**) with `ecx` the forward, `edx` the velocity: the
/// velocity less its part along the forward, each component stored.
fn across(v: [f32; 3], f: [f32; 3]) -> [f32; 3] {
    let (vv, ff) = (v.map(ld), f.map(ld));
    let d = (vv[1] * ff[1] + ff[2] * vv[2]) + vv[0] * ff[0];
    let parallel = ff.map(|c| st(d * c));
    std::array::from_fn(|i| st(vv[i] - ld(parallel[i])))
}

/// `0x35a70`: the four function inputs from the vehicle's `state`, its
/// `pose` and object `flags`, by the definition's sources; `previous` is
/// what the slots held, which a source of 0 keeps.
pub fn export(state: &VehicleState, pose: &Pose, flags: u32, words: &Vehicle, previous: [f32; 4]) -> [f32; 4] {
    let (s14, s18, s1c) = limits(words.maximum_forward_speed, words.maximum_reverse_speed);
    let (s28, s20, s24) = limits(words.maximum_left_slide, words.maximum_right_slide);
    let (s38, s2c, s30) = limits(words.maximum_left_turn, words.maximum_right_turn);
    let (s14, s18, s1c, s20, s24, s28, s2c, s30, s38) =
        (ld(s14), ld(s18), ld(s1c), ld(s20), ld(s24), ld(s28), ld(s2c), ld(s30), ld(s38));
    let speed = ld(state.speed);
    let slide = ld(state.slide);
    let turn = ld(state.turn);
    let circumference = ld(words.wheel_circumference);

    let mut out = previous;
    for (slot, &source) in out.iter_mut().zip(&words.function_inputs) {
        let source = source as i16;
        if source == 0 {
            continue;
        }
        // `Some` is clamped (`0x35ec8`), `None` stored as is.
        let (x, clamp) = match source {
            1 | 28..=31 => (speed.abs() / s14, true),
            2 => (if speed < 0.0 { 0.0 / s18 } else { speed / s18 }, true),
            3 => (if speed > 0.0 { 0.0 / s1c } else { speed.abs() / s1c }, true),
            4 => (slide.abs() / s28, true),
            5 => (slide.abs() / s20, true),
            6 => (slide.abs() / s24, true),
            7 => {
                let a = speed.abs() / s14;
                let b = slide.abs() / s28;
                (if a > b { a } else { b }, true)
            }
            8 => (turn.abs() / s38, true),
            9 => (turn.abs() / s2c, true),
            10 => (turn.abs() / s30, true),
            11 => (if state.flags & vehicle_flag::CROUCH != 0 { 1.0 } else { 0.0 }, false),
            12 => (if state.flags & vehicle_flag::BRAKE != 0 { 1.0 } else { 0.0 }, false),
            13 => (0.0, false),
            14 => (length(pose.velocity) / s14, true),
            15 | 16 => {
                let bits = if source == 15 { WATER } else { GROUND };
                if flags & bits != 0 { (length(pose.velocity) / s14, true) } else { (0.0, false) }
            }
            17 => (along(pose.velocity, pose.forward).abs() / s14, true),
            18 | 19 => (along(pose.velocity, pose.up).abs() / s14, true),
            20 => (ld(state.travel[1]) / circumference, true),
            21 => (ld(state.travel[2]) / circumference, true),
            22 => ((speed - turn).abs() / s14, true),
            23 => ((turn + speed).abs() / s14, true),
            24..=27 => (ld(state.travel[0]) / circumference, true),
            32 => {
                let l = length(across(pose.velocity, pose.forward)) * ld(ACROSS);
                (l * l, true)
            }
            33 => (ld(state.hover), true),
            34 => (ld(state.flight), true),
            35 => {
                let a = along(pose.velocity, pose.forward).abs() / s14;
                let b = speed.abs() / s18;
                let c = clamp01((f64::from(state.air_ticks) * ld(AIR_TICK) + 1.0) * 0.5);
                (a * (1.0 - c) + c * b, true)
            }
            36 => {
                let x = (length(pose.velocity) / ld(words.maximum_forward_speed)) * ld(state.flight);
                ((x - ld(THRUST_OFFSET)) * ld(THRUST_SCALE), true)
            }
            _ => (0.0, false),
        };
        *slot = st(if clamp { clamp01(x) } else { x });
    }
    out
}

#[cfg(test)]
mod tests;
