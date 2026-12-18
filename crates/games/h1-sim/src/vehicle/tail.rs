//! The vehicle update's common tail and its at-rest coast
//! (docs/games/h1/physics.md, "Vehicle step"): the routines `0x39450`
//! calls after the type control (`0x39a01..0x39a44`) and, at rest, before
//! its end (`0x39b9c..0x39bb1`). Each reads the tick's mass point records
//! or the pose, changes the vehicle's own words and hands the host what
//! it plays ([`StepEvent`]).
//!
//! | Routine | Halo 1 | Here |
//! |---|---|---|
//! | material effects | `0x37330` | [`material_effects`]: a surface effect at each grounded point sliding faster than 0.03 |
//! | suspension | `0x369f0` | [`suspension`]: each suspension animation's compression from a ray along the point's up, and the suspension sound on a sharp rise |
//! | crash | `0x37520` | [`crash`]: the collision damage and crash sound on a sharp velocity change while grounded |
//! | contact counters | `0x35630` | [`counters`]: the air and ground tick counts |
//! | at-rest coast | `0x36870` | [`coast`]: the velocities damped and the pose moved by them while the rest timer runs |

use h1_contract::physics::h2_materials::h2_material;
use h1_contract::physics::phys::Phys;
use h1_contract::physics::tail::TailWords;
use sim_core::det::X87;
use sim_objects::steps::{StepEvent, StepSound};

use crate::biped::vector::TINY;
use crate::physics::matrix::Matrix;
use crate::physics::record::{Record, flag};
use crate::physics::single::frame;
use crate::physics::{Pose, ld, st};
use crate::state::VehicleState;
use crate::world::World;

/// The x87 control word of the tick ([`crate::physics`], "Arithmetic").
const CONTROL: u16 = 0x027f;

/// `0x1f0fcc`: what the coast keeps of each velocity a tick.
const COAST: f32 = f32::from_bits(0x3f55_c28f);
/// `0x1f0a98`: `1 / 255`, a suspension byte to its fraction.
const BYTE: f32 = f32::from_bits(0x3b80_8081);
/// `0x1f0bc0`: the rise in compression past which the sound plays.
const SOUND_RISE: f32 = f32::from_bits(0x3e99_999a);
/// `0x1f103c`: the sound's scale of the rise past it (`1 / 0.6`).
const SOUND_SCALE: f32 = f32::from_bits(0x3fd5_5556);
/// `0x1f0ccc`: the velocity change past which a grounded vehicle crashes.
const CRASH: f32 = f32::from_bits(0x3ca3_d70a);
/// `0x1f11a4`: the crash's scale of the change past it (`1 / 0.022`).
const CRASH_SCALE: f32 = f32::from_bits(0x4235_d174);
/// `0x1f0be8`: the slide past which a point plays its material effect.
const SLIDE: f32 = f32::from_bits(0x3cf5_c28f);
/// `0x1f1090`: the effect's scale of the slide past it (`1 / 0.22`).
const SLIDE_SCALE: f32 = f32::from_bits(0x4091_745d);
/// `0x1f0ea4`: how far above the surface the effect sits.
const LIFT: f32 = f32::from_bits(0x3b44_9ba6);
/// `0x1f0d20`: `cos 30`, the effect direction's share of the slide.
const SLIDE_SHARE: f32 = f32::from_bits(0x3f5d_b3d7);
/// The most suspension bytes the vehicle holds (`+0x44c..+0x453`).
pub const SUSPENSION_BYTES: usize = 8;
/// Halo 1's ticks a second: the step's velocities are per tick, the
/// speeds a material effect carries per second (Halo 2's).
const TICKS: f64 = crate::gravity::TICKS_PER_SECOND;

/// `0x35ec8`'s clamp, as the tail inlines it: below 0 is 0, above 1 is 1,
/// and NaN passes (both compares are false).
fn clamp01(x: f64) -> f64 {
    if x < 0.0 {
        0.0
    } else if x > 1.0 {
        1.0
    } else {
        x
    }
}

/// `0x35630` (**E**): the air ticks count up to 255; a grounded point
/// zeroes them, counts the ground ticks up to 255 and ends the routine; a
/// point the antigravity holds up zeroes the air ticks. With no grounded
/// point the ground ticks are zeroed.
pub fn counters(state: &mut VehicleState, records: &[Record]) {
    state.air_ticks = state.air_ticks.saturating_add(1);
    for r in records {
        if r.flags & flag::GROUND != 0 {
            state.air_ticks = 0;
            state.ground_ticks = state.ground_ticks.saturating_add(1);
            return;
        }
        if r.flags & flag::HOVER != 0 {
            state.air_ticks = 0;
        }
    }
    state.ground_ticks = 0;
}

/// `0xb0700` (**E**) with the range 0 to 1: `v` to a byte, `v * 255`
/// truncated, then lowered while `v` is below the byte's own fraction.
pub fn quantize(v: f32) -> u8 {
    let scaled = ld(v) * 255.0;
    // `0x1d150` truncates to a qword; the byte is its low one. NaN and
    // the out-of-range values give the integer indefinite, low byte 0.
    let mut c = if scaled.is_nan() || scaled.abs() >= 9_223_372_036_854_775_808.0 { 0 } else { (scaled.trunc() as i64) as u8 };
    while c > 0 {
        let at = if c == u8::MAX { 1.0 } else { (f64::from(c) * ld(BYTE)) * 1.0 + 0.0 };
        if ld(v) < at {
            c -= 1;
        } else {
            break;
        }
    }
    c
}

/// A suspension byte's fraction (`0x36b05`): 255 is exactly 1.
fn fraction(byte: u8) -> f64 {
    if byte == u8::MAX { 1.0 } else { ld(st(f64::from(byte) * ld(BYTE))) }
}

/// `0x369f0` (**E**): each suspension animation's compression. A ray
/// from the point, along its up, from `compression - centre of mass z`
/// above it through twice the travel (`extension - compression`), finds
/// the ground; the compression is `2 (1 - t)` clamped to 0 to 1, and the
/// byte is the mean of it and the last tick's. The largest rise above the
/// last tick's plays the suspension sound past 0.3; the routine answers
/// whether it did. A vehicle with no `phys` reads no point (Halo 1 reads
/// the absent tag's count).
pub fn suspension(
    state: &mut VehicleState,
    pose: &Pose,
    phys: Option<&Phys>,
    tail: &TailWords,
    world: &dyn World,
    events: &mut Vec<StepEvent>,
) -> bool {
    if !tail.graph || tail.suspension.is_empty() {
        return false;
    }
    let m = frame(pose);
    let mut max = 0.0f32;
    let points = phys.map_or(&[][..], |p| &p.points[..]);
    for (i, s) in tail.suspension.iter().enumerate().take(SUSPENSION_BYTES) {
        let Some(mp) = usize::try_from(s.point).ok().and_then(|p| points.get(p)) else { continue };
        if s.animation == -1 {
            continue;
        }
        let com_z = phys.map_or(0.0, |p| p.center_of_mass[2]);
        let prev = fraction(state.suspension[i]);
        let p = m.transform(mp.position);
        let u = m.rotate(mp.up);
        let a = ld(s.extension) - ld(s.compression);
        let b = ld(s.compression) - ld(com_z);
        let origin = std::array::from_fn(|k| st(ld(u[k]) * (b - a) + ld(p[k])));
        let delta = std::array::from_fn(|k| st(ld(u[k]) * (a + a)));
        let t = world.ray(origin, delta).map_or(1.0, |h| h.t);
        let x = clamp01((1.0 - ld(t)) * 2.0);
        let d = x - prev;
        if d > ld(max) {
            max = st(d);
        }
        let v = st((x + prev) * 0.5);
        state.suspension[i] = quantize(v);
    }
    if tail.suspension_sound && ld(max) > ld(SOUND_RISE) {
        let scale = st(clamp01((ld(max) - ld(SOUND_RISE)) * ld(SOUND_SCALE)));
        events.push(StepEvent::Sound { sound: StepSound::Suspension, scale });
        return true;
    }
    false
}

/// `0x37520` (**E**): the change of velocity over the tick against
/// `saved` (the velocity before the type control); past 0.02 with a
/// grounded point, the globals' collision damage and the crash sound, each
/// scaled by the change past it.
pub fn crash(pose: &Pose, saved: [f32; 3], records: &[Record], tail: &TailWords, events: &mut Vec<StepEvent>) {
    if !tail.crash_damage && !tail.crash_sound {
        return;
    }
    let (v, s) = (pose.velocity.map(ld), saved.map(ld));
    let dx = ld(st(v[0] - s[0]));
    let dy = ld(st(v[1] - s[1]));
    let z = v[2] - s[2];
    let d = ((z * ld(st(z)) + dy * dy) + dx * dx).sqrt();
    if !(d > ld(CRASH)) || !records.iter().any(|r| r.flags & flag::GROUND != 0) {
        return;
    }
    let s = st((ld(st(d)) - ld(CRASH)) * ld(CRASH_SCALE));
    let scale = st(clamp01(ld(s)));
    if tail.crash_damage {
        events.push(StepEvent::CollisionDamage { scale });
    }
    if tail.crash_sound {
        events.push(StepEvent::Sound { sound: StepSound::Crash, scale });
    }
}

/// `0x37330` (**E**): for each grounded point sliding faster than 0.03
/// along the ground (record `+0x54`), the material effect of its surface
/// at the contact, just above the surface, facing half the normal plus
/// the slide's direction times `cos 30`.
///
/// Each effect names its mass point and carries what Halo 2's contact
/// holds sort a friction point by (`0x228f30`): the point's ordinal among
/// the points that ride a ground friction powered mass point with no
/// antigravity ([`is_wheel`]: the wheels and treads, the points Halo 2
/// gives friction points; a hull point or a hover vehicle's lifting point
/// has none), its slide
/// across its forward (`+0x10`) and the vehicle's speed, both per second.
/// Halo 1 plays every point alike. This is the skid measure: the state's
/// `slide` is the driver's sideways throttle (`0x3977a`), which a wheeled
/// vehicle's turn leaves at 0.
pub fn material_effects(records: &[Record], phys: &Phys, velocity: [f32; 3], tail: &TailWords, events: &mut Vec<StepEvent>) {
    if !tail.material_effects {
        return;
    }
    let v = velocity.map(f64::from);
    let speed = ((v[0] * v[0] + v[1] * v[1]) + v[2] * v[2]).sqrt() * TICKS;
    let mut wheels = 0u8;
    for (i, (r, mp)) in records.iter().zip(&phys.points).enumerate() {
        let wheel = is_wheel(phys, mp.powered).then(|| {
            wheels += 1;
            wheels - 1
        });
        if r.flags & flag::GROUND == 0 {
            continue;
        }
        let t = r.tangent.map(ld);
        let s = st(((t[1] * t[1] + t[2] * t[2]) + t[0] * t[0]).sqrt());
        if !(ld(s) > ld(SLIDE)) {
            continue;
        }
        let k = (ld(s) - ld(SLIDE)) * ld(SLIDE_SCALE);
        let e = (ld(r.depth) - ld(mp.radius)) + ld(LIFT);
        let position = std::array::from_fn(|i| st(e * ld(r.plane[i]) + ld(r.position[i])));
        let inv = ld(SLIDE_SHARE) / ld(s);
        let direction = [
            st(ld(r.plane[0]) * 0.5 + inv * t[0]),
            st(ld(r.plane[1]) * 0.5 + ld(st(inv * t[1]))),
            st(ld(r.plane[2]) * 0.5 + ld(st(inv * t[2]))),
        ];
        events.push(StepEvent::MaterialEffect {
            point: i as u8,
            material: h2_material(r.material),
            position,
            direction,
            scale: st(clamp01(k)),
            wheel,
            slip: (across(t, r.forward.map(ld)) * TICKS) as f32,
            speed: speed as f32,
            // `0x37330`: kind 10 for a metallic point, else 9.
            metallic: mp.flags & METALLIC != 0,
        });
    }
}

/// Whether a mass point riding powered mass point `powered` is a wheel or
/// tread: the powered point has ground friction (flags bit 0) and no
/// antigravity (bit 6), so Halo 2 gives it a friction point.
fn is_wheel(phys: &Phys, powered: i16) -> bool {
    usize::try_from(powered).ok().and_then(|i| phys.powered.get(i)).is_some_and(|p| p.flags & GROUND_FRICTION != 0 && p.flags & ANTIGRAVITY == 0)
}

/// Mass point flags (`phys::point::FLAGS`): bit 0 metallic, which
/// `0x37330` plays the material effects' kind 10 for, not 9.
const METALLIC: u32 = 1;
/// Powered mass point flags (`phys::powered::FLAGS`): ground friction, antigravity.
const GROUND_FRICTION: u32 = 1;
const ANTIGRAVITY: u32 = 1 << 6;

/// The length of `t` less its part along `f` (a unit vector).
fn across(t: [f64; 3], f: [f64; 3]) -> f64 {
    let along = (t[0] * f[0] + t[1] * f[1]) + t[2] * f[2];
    let c: [f64; 3] = std::array::from_fn(|i| t[i] - along * f[i]);
    ((c[0] * c[0] + c[1] * c[1]) + c[2] * c[2]).sqrt()
}

/// `0x36870` (**E**): one tick of the at-rest coast. The rest timer
/// counts down; the velocities are kept at 0.835 each; the pose moves by
/// the velocity and turns by the angular velocity (`0xb6090`, `0xb5e40`,
/// forward and up not renormalised); the tick the timer runs out the
/// velocities are zeroed.
pub fn coast(state: &mut VehicleState, pose: &mut Pose) {
    state.rest_ticks = state.rest_ticks.wrapping_sub(1);
    pose.velocity = pose.velocity.map(|v| st(ld(v) * ld(COAST)));
    pose.angular = pose.angular.map(|w| st(ld(w) * ld(COAST)));
    let position: [f32; 3] = std::array::from_fn(|i| st(ld(pose.velocity[i]) + ld(pose.position[i])));
    let (forward, up) = turned(pose.angular, pose.forward, pose.up);
    if state.rest_ticks == 0 {
        pose.velocity = [0.0; 3];
        pose.angular = [0.0; 3];
    }
    pose.position = position;
    pose.forward = forward;
    pose.up = up;
}

/// `0x368d8..0x369b3` (**E**): forward and up turned by `angular`, the
/// axis normalised by `0x11120` (a length under 1e-4 or 0 leaves them),
/// the sine and cosine of the length the register holds.
fn turned(angular: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let x = X87::new(CONTROL);
    let a = angular.map(|v| x.load32(v.to_bits()));
    let len = x.sqrt(x.add(x.add(x.mul(a[0], a[0]), x.mul(a[1], a[1])), x.mul(a[2], a[2])));
    let tiny = x.load32(st(TINY).to_bits());
    if x.compare(x.abs(len), tiny, false) == Some(std::cmp::Ordering::Less) {
        return (forward, up);
    }
    let inv = x.div(x.load32(1f32.to_bits()), len);
    let axis = a.map(|c| f32::from_bits(x.store32(x.mul(inv, c))));
    let cos = f32::from_bits(x.store32(x.cos(len)));
    let sin = f32::from_bits(x.store32(x.sin(len)));
    let m = Matrix::axis_angle(axis, sin, cos);
    (m.rotate_scaled(forward), m.rotate_scaled(up))
}

#[cfg(test)]
mod tests;
