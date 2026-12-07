//! Type 4, hover (the ghost and the wraith): Halo 1's hover control
//! `0x37ff0` (**E**, docs/games/h1/physics.md, "Vehicle step"; slice 11),
//! called by the vehicle update as (handle, the head's turn angle, the
//! powered inputs, the mass point records), `ret 0x10` (`0x39b3f`).
//!
//! | Part | Halo 1 | What it does |
//! |---|---|---|
//! | inputs | `0x38097..0x380c8` | every powered mass point's antigravity scale (`+0x18`) is the driver's power, its orientation `(0, 0, 0, 1)` |
//! | water, upside down | `0x380ca..0x380e9` | 0.5 or more under water (`0x58020`), or the up's z at most -0.2: no force or torque of its own |
//! | drive | `0x38130..0x3823e` | the local velocity pushed toward the throttle times the top speed, by at most the acceleration, as a force times the mass and the hover word |
//! | yaw | `0x38242..0x38357` | a torque about up toward the turn angle (`sqrt(|a| * 0.00698)`, or half the angle), damped by the spin about up, clamped to 0.2 degrees a tick |
//! | air | `0x3835b..0x38707` | below a full hover word: pitch and roll by the throttle and the strafe, levelling toward flat, scaled by one minus the hover word |
//! | brake | `0x3870b..0x38930` | the brake bit: the nose up and a lift, by the speed along forward over the top speed; while the tail's count (`+0x428`) runs, a push along the level forward and up |
//! | power | `0x38932..0x3897f` | the force and torque times the driver's power |
//! | physics | `0x3899e` | `0x84d40` with the inputs, the force and the torque |
//! | hover word | `0x389a3..0x38aa3` | object `+0x444` toward the share of powered points whose antigravity ray hit, by at most 0.1 |
//! | thrusters | `0x38aaa`, `0x36d20` | the effects at the `hover thrusters` markers: a named gap ([`THRUSTERS`]) |
//!
//! Chains run at the executable's 53-bit precision: `f64` between a load
//! and a store, [`st`] where the routine stores a dword (`crate::physics`,
//! "Arithmetic").

use crate::biped::vector::{normalize, normalize2};
use crate::physics::entry::{self, Inputs};
use crate::physics::forces::NO_WATER;
use crate::physics::matrix::Matrix;
use crate::physics::record::flag;
use crate::physics::single;
use crate::physics::{Powered, ld, st};
use crate::state::vehicle_flag;

use super::Pieces;

/// `0x36d20`: the hover thrusters' effects, which the update reaches after
/// the hover control's physics; they change no physics word.
pub const THRUSTERS: &str =
    "the Halo 1 hover thrusters' effects (0x36d20, the `hover thrusters` markers) are not ported (docs/games/h1/physics.md, slice 17)";

/// `0x206f60`, `0x206f9c`: the world's up; `0x206f90`: the zero vector the
/// force and torque start from.
const WORLD_UP: [f32; 3] = [0.0, 0.0, 1.0];
const ZERO: [f32; 3] = [0.0; 3];
/// `0x1f0aa0`: the water depth at which the hover gives up (and the half
/// of the angle the yaw takes for a small turn).
const HALF: f32 = 0.5;
/// `0x1f0ef0`: the up's z at or below which the vehicle is upside down.
const UPSIDE_DOWN: f32 = f32::from_bits(0xbe4c_cccd);
/// `0x1f0bcc`: the top speed's share while braking.
const BRAKING: f32 = f32::from_bits(0x3f4c_cccd);
/// `0x1f0e88` (a double, the `f32` pi / 4): the turn angle past which the
/// acceleration is cut by object `+0x42b`.
const SHARP_TURN: f64 = f64::from_bits(0x3fe9_21fb_6000_0000);
/// `0x1f0b0c`, `0x1f0da0`: the cut a count of `+0x42b`, and its most.
const CUT: f32 = f32::from_bits(0x3d4c_cccd);
const MOST_CUT: f32 = f32::from_bits(0x3f7a_e148);
/// `0x1f11e0` (a double, an `f32` widened): the yaw's target is
/// `sqrt(|angle| * YAW_GAIN)`.
const YAW_GAIN: f64 = f64::from_bits(0x3f7c_9871_2000_0000);
/// `0x1f0af8`: the smallest yaw target the routine divides by.
const TINY: f64 = f64::from_bits(0x3f1a_36e2_e000_0000);
/// `0x1f0b04`: the angle over the target below which half the angle is
/// taken.
const TWICE: f32 = 2.0;
/// `0x1f11d8`, `0x1f11d4`: the yaw's change a tick, clamped (0.2 degrees).
const YAW_LOW: f32 = f32::from_bits(0xbb64_c389);
const YAW_HIGH: f32 = f32::from_bits(0x3b64_c389);
/// `0x1f0b6c`: the levelling's damping of the spin.
const LEVEL_DAMPING: f32 = 15.0;
/// `0x1f0bc0`, `0x1f0be0`: the throttle's tilt scale, clamped.
const TILT_LOW: f32 = f32::from_bits(0x3e99_999a);
const TILT_HIGH: f32 = 2.5;
/// `0x1f11d0`: the throttle's pitch and roll rate.
const TILT: f32 = f32::from_bits(0x3acb_5879);
/// `0x1f11cc`: the levelling rate by one minus the up's z.
const LEVEL: f32 = f32::from_bits(0x3b7e_2e97);
/// `0x1f11c8`: the brake's pitch about left (negative: the nose rises).
const BRAKE_PITCH: f32 = f32::from_bits(0xbbbe_a2f1);
/// `0x1f11c4`: the brake's lift along the world's up.
const BRAKE_LIFT: f32 = f32::from_bits(0x3b83_126f);
/// `0x1f0aac`: a thirtieth, the tail count's fall a tick.
const PER_TICK: f32 = f32::from_bits(0x3d08_8889);
/// `0x1f11c0`, `0x1f0b10`: the braking push along the level forward and
/// up while the tail's count runs.
const PUSH_AHEAD: f32 = f32::from_bits(0x3b03_126f);
const PUSH_UP: f32 = f32::from_bits(0x3a83_126f);
/// `0x1f0bdc`: the least up's z the hover word's target takes.
const LEAST_UP: f32 = f32::from_bits(0x3ecc_cccd);
/// `0x1f0ac4`, `0x1f0eb4`: the hover word's most change a tick.
const STEP_UP: f32 = f32::from_bits(0x3dcc_cccd);
const STEP_DOWN: f32 = f32::from_bits(0xbdcc_cccd);

/// The routine's clamp of a register: below `low` (ordered) is `low`, above
/// `high` is `high` (`fcom`, `test ah,5; jp`, then `test ah,41h; jne`).
fn clamp(v: f64, low: f32, high: f32) -> f64 {
    if v < ld(low) {
        ld(low)
    } else if v > ld(high) {
        ld(high)
    } else {
        v
    }
}

/// `fcom 0`: 0 for zero, -1 below, 1 above (the integer `fimul` takes).
fn sign(v: f64) -> f64 {
    if v == 0.0 {
        0.0
    } else if v < 0.0 {
        -1.0
    } else {
        1.0
    }
}

/// `0xb5cf0` (**E**): `v` in the frame's axes, `(z r[2] + y r[1]) + x r[0]`
/// for each axis row. The frame of `0xb68b0` has scale 1, so its division
/// by the scale never runs.
fn into_frame(m: &Matrix, v: [f32; 3]) -> [f32; 3] {
    let (x, y, z) = (ld(v[0]), ld(v[1]), ld(v[2]));
    let r = m.rotation.map(ld);
    std::array::from_fn(|i| st((z * r[3 * i + 2] + y * r[3 * i + 1]) + x * r[3 * i]))
}

/// `0x119f0` (**E**): `v` scaled down to the length `most` when it is
/// longer; whether it was.
pub(super) fn limit(v: &mut [f32; 3], most: f32) -> bool {
    let [x, y, z] = v.map(ld);
    let length2 = (x * x + y * y) + z * z;
    let m = ld(most);
    if !(length2 > m * m) {
        return false;
    }
    let k = m / length2.sqrt();
    *v = [st(k * x), st(k * y), st(k * z)];
    true
}

/// `up x forward`, each component one chain, stored (`0x38372..0x383d2`,
/// `0x38763..0x38799`).
fn left(forward: [f32; 3], up: [f32; 3]) -> [f32; 3] {
    let (f, u) = (forward.map(ld), up.map(ld));
    [st(u[1] * f[2] - f[1] * u[2]), st(u[2] * f[0] - u[0] * f[2]), st(u[0] * f[1] - f[0] * u[1])]
}

/// `0x37ff0`: the hover control, then the physics entry; the entry's flags.
pub fn hover(p: &mut Pieces<'_>) -> Result<u32, entry::Error> {
    let power = p.control.power[0];
    let [tf, tl] = p.control.throttle;
    // `0x38097..0x380c8`: the other scales are the update's stack, which no
    // routine reads for an antigravity-only point (every hover `phys`).
    let mut inputs = vec![Powered::NONE; p.phys.powered.len()];
    for i in &mut inputs {
        i.scales[6] = power;
        i.orientation = [0.0, 0.0, 0.0, 1.0];
    }
    let mut force = ZERO;
    let mut torque = ZERO;
    let pose = *p.pose;
    let h = p.state.hover;

    let depth = p.world.water_depth(pose.position).unwrap_or(NO_WATER);
    if ld(depth) < ld(HALF) && ld(pose.up[2]) > ld(UPSIDE_DOWN) {
        let frame = single::frame(&pose);
        let local = into_frame(&frame, pose.velocity);
        let (f, u, w) = (pose.forward, pose.up, pose.angular);

        // `0x38130`: drive toward the throttle.
        if ld(h) > 0.0 {
            let mut top = ld(p.words.maximum_forward_speed);
            if p.state.flags & vehicle_flag::BRAKE != 0 {
                top *= ld(BRAKING);
            }
            let mut acceleration = p.words.speed_acceleration;
            let strafe = st(top * ld(tl));
            let mut d = [st(top * ld(tf) - ld(local[0])), st(ld(strafe) - ld(local[1])), 0.0];
            if p.state.spare != 0 && ld(p.angle).abs() > SHARP_TURN {
                let mut k = f64::from(p.state.spare) * ld(CUT);
                if k > ld(MOST_CUT) {
                    k = ld(MOST_CUT);
                }
                acceleration = st((1.0 - k) * ld(acceleration));
            }
            limit(&mut d, acceleration);
            let d = frame.rotate_scaled(d);
            let mh = ld(p.phys.mass) * ld(h);
            force[0] = st(ld(d[0]) * mh + ld(force[0]));
            force[1] = st(ld(d[1]) * mh + ld(force[1]));
            force[2] = st(mh * ld(d[2]) + ld(force[2]));
        }

        // `0x38242`: yaw toward the turn angle.
        if ld(h) > 0.0 {
            let spin = (ld(u[2]) * ld(w[2]) + ld(u[1]) * ld(w[1])) + ld(w[0]) * ld(u[0]);
            let a = ld(p.angle);
            let mut target = (a.abs() * YAW_GAIN).sqrt() * sign(a);
            if target.abs() > TINY && a / target < ld(TWICE) {
                target = a * ld(HALF);
            }
            let e = clamp(target - spin, YAW_LOW, YAW_HIGH);
            let t = (e * ld(p.phys.moments[2])) * ld(h);
            for k in 0..3 {
                torque[k] = st(t * ld(u[k]) + ld(torque[k]));
            }
        }

        // `0x3835b`: in the air, pitch and roll by the throttle.
        if ld(h) < 1.0 {
            let l = left(f, u);
            let mut flat_forward = [f[0], f[1], 0.0];
            normalize2(&mut flat_forward);
            let mut flat_left = [l[0], l[1], 0.0];
            normalize2(&mut flat_left);
            let (pitch, roll) = if ld(u[2]) > 0.0 {
                // `0x3846c`: the flat axes' rise along up and their spin.
                let (ff, fl) = (flat_forward.map(ld), flat_left.map(ld));
                let rise_forward = ff[1] * ld(u[1]) + ff[0] * ld(u[0]);
                let rise_left = fl[1] * ld(u[1]) + fl[0] * ld(u[0]);
                let spin_left = st(fl[1] * ld(w[1]) + fl[0] * ld(w[0]));
                let spin_forward = st(-(ff[1] * ld(w[1]) + ff[0] * ld(w[0])));
                let p0 = st(ld(WORLD_UP[0]) - rise_forward);
                let q0 = ld(WORLD_UP[1]) - rise_left;
                let level_pitch = st(ld(p0) - ld(spin_left) * ld(LEVEL_DAMPING));
                let level_roll = st(q0 - ld(spin_forward) * ld(LEVEL_DAMPING));
                // `0x384fb`: the throttle tilts more when it is against the
                // levelling.
                let tilt_pitch = ld(level_pitch).abs() * sign(ld(level_pitch) * ld(tf));
                let tilt_roll = st(ld(level_roll).abs() * sign(ld(level_roll) * ld(tl)));
                let pitch = (clamp(tilt_pitch + 1.0, TILT_LOW, TILT_HIGH) * ld(tf)) * ld(TILT) + ld(WORLD_UP[0]);
                let roll = st((clamp(ld(tilt_roll) + 1.0, TILT_LOW, TILT_HIGH) * ld(tl)) * ld(TILT) + ld(WORLD_UP[1]));
                // `0x3861b`: levelling by one minus the up's z.
                let g = (1.0 - ld(u[2])) * ld(LEVEL);
                let pitch = pitch + g * ld(level_pitch);
                let roll = ld(st(g)) * ld(level_roll) + ld(roll);
                (pitch, roll)
            } else {
                // `0x3863e`.
                (ld(tf) * ld(TILT) + ld(WORLD_UP[0]), ld(tl) * ld(TILT) + ld(WORLD_UP[1]))
            };
            // `0x3865a`: about left by the pitch, about forward by the
            // roll, through the moments; times one minus the hover word.
            let pitch = pitch * ld(p.phys.moments[1]);
            let v = std::array::from_fn::<f32, 3, _>(|k| st(ld(l[k]) * pitch + ld(ZERO[k])));
            let roll = -(roll * ld(p.phys.moments[0]));
            let vx = roll * ld(f[0]) + ld(v[0]);
            let vy = st(roll * ld(f[1]) + ld(v[1]));
            let vz = st(roll * ld(f[2]) + ld(v[2]));
            let air = st(1.0 - ld(h));
            torque[0] = st(vx * ld(air) + ld(torque[0]));
            torque[1] = st(ld(vy) * ld(air) + ld(torque[1]));
            torque[2] = st(ld(vz) * ld(air) + ld(torque[2]));
        }

        // `0x3870b`: the brake.
        if p.state.flags & vehicle_flag::BRAKE != 0 {
            let v = pose.velocity;
            let along = (ld(f[2]) * ld(v[2]) + ld(f[1]) * ld(v[1])) + ld(f[0]) * ld(v[0]);
            let r = clamp(along / ld(p.words.maximum_forward_speed), 0.0, 1.0);
            let l = left(f, u);
            if r > 0.0 {
                let t = ((ld(p.phys.moments[1]) * ld(h)) * r) * ld(BRAKE_PITCH);
                for k in 0..3 {
                    torque[k] = st(ld(l[k]) * t + ld(torque[k]));
                }
                let lift = (r * (ld(p.phys.mass) * ld(h))) * ld(BRAKE_LIFT);
                for k in 0..3 {
                    force[k] = st(lift * ld(WORLD_UP[k]) + ld(force[k]));
                }
            }
            // `0x38820`: while the tail's count (`+0x428`) runs, a push
            // along `left x up` (the level forward) and up, by the mass
            // off the hover, fading over 30 ticks.
            if p.state.tail_ticks != 0 {
                let z = WORLD_UP.map(ld);
                let (lx, ly, lz) = (ld(l[0]), ld(l[1]), ld(l[2]));
                let mut n = [st(ly * z[2] - lz * z[1]), st(lz * z[0] - lx * z[2]), st(lx * z[1] - ly * z[0])];
                if normalize(&mut n) > 0.0 {
                    let k = clamp(1.0 - f64::from(p.state.tail_ticks) * ld(PER_TICK), 0.0, 1.0);
                    let push = k * ((1.0 - ld(h)) * ld(p.phys.mass));
                    let ahead = ld(PUSH_AHEAD) * push;
                    force[0] = st(ld(n[0]) * ahead + ld(force[0]));
                    force[1] = st(ld(n[1]) * ahead + ld(force[1]));
                    let fz = ahead * ld(n[2]) + ld(force[2]);
                    let up = push * ld(PUSH_UP);
                    force[0] = st(up * z[0] + ld(force[0]));
                    force[1] = st(up * z[1] + ld(force[1]));
                    force[2] = st(up * z[2] + fz);
                }
            }
        }

        // `0x38932`: everything by the driver's power.
        for v in force.iter_mut().chain(torque.iter_mut()) {
            *v = st(ld(*v) * ld(power));
        }
    }

    // `0x38983`.
    let motion = entry::entry(
        p.handle,
        &mut *p.pose,
        &mut *p.queued,
        p.phys,
        p.materials,
        Inputs { powered: Some(&mut inputs), force: Some(force), torque: Some(torque) },
        &mut *p.records,
        &mut *p.world,
    )?;

    // `0x389a3`: the hover word toward the share of powered points held up.
    let up = ld(p.pose.up[2]);
    let tilt = if ld(LEAST_UP) > up { ld(LEAST_UP) } else { up };
    let (mut powered, mut held) = (0u16, 0u16);
    for (point, record) in p.phys.points.iter().zip(p.records.iter()) {
        if point.powered != -1 {
            powered += 1;
            if record.flags & flag::HOVER != 0 {
                held += 1;
            }
        }
    }
    let share = if powered > 0 { f64::from(held) / f64::from(powered) } else { 0.0 };
    let target = clamp(tilt * share, 0.0, 1.0);
    let d = target - ld(h);
    p.state.hover = if d > ld(STEP_UP) {
        st(ld(h) + ld(STEP_UP))
    } else if d < ld(STEP_DOWN) {
        st(ld(h) - ld(STEP_UP))
    } else {
        st(target)
    };
    Ok(motion.flags)
}

#[cfg(test)]
mod tests;
