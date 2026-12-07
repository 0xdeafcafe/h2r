//! `0x81b90` (**E**): integrate the body's velocities through the mass and
//! the inertia, sweep each mass point's move against the structure, and
//! place the object. Helpers: `0x81070` (turn forward and up by the angular
//! velocity, with `0x11120`, `0xb6090`, `0xb5e40`), `0xb64a0`, `0xb5780`,
//! `0xb5aa0`, `0xb5710` (the world inverse inertia), `0xb5ea0` (the model
//! origin's matrix), and the ray `0x1721b0` (flags `0xc0a1`) through
//! [`World::ray`].

use std::fmt;

use h1_contract::physics::phys::Phys;
use sim_core::det::X87;

use super::frame::Frame;
use super::matrix::{Matrix, apply3, basis, mul3, transpose3};
use super::record::{Record, flag};
use super::{Pose, cmp, ld, st};
use crate::world::{Hit, World};

/// A `phys` the routine would read out of bounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// `0x81b90` reads the inverse inertia, the second inertial matrix.
    Inertia { have: usize },
    /// The records are not one per mass point.
    Records { have: usize, points: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Inertia { have } => {
                write!(f, "0x81b90: the phys holds {have} inertial matrices; the inverse is the second")
            }
            Error::Records { have, points } => write!(f, "0x81b90: {have} records for {points} mass points"),
        }
    }
}

impl std::error::Error for Error {}

/// The object flag bits `0x81b90` sets or clears (object `+0x04`, `0x82300`
/// to `0x82365`, **E**; names **S**). Bits 2 and 3 both test the count of
/// mass points under water (`dx` at `0x82321` and `0x82331`).
pub mod object_flag {
    /// Some mass point found ground.
    pub const GROUND: u32 = 1 << 1;
    /// Some mass point is under water (bit 2).
    pub const WATER_2: u32 = 1 << 2;
    /// Some mass point is under water (bit 3).
    pub const WATER_3: u32 = 1 << 3;
    /// Every mass point is under water.
    pub const SUBMERGED: u32 = 1 << 4;
    /// At rest: every point slow, three or more on the ground, none on a
    /// foreign surface, and the velocities and their changes small.
    pub const REST: u32 = 1 << 5;
    /// The bits the routine owns.
    pub const MASK: u32 = GROUND | WATER_2 | WATER_3 | SUBMERGED | REST;
}

/// The x87 control word the tick runs under (docs/games/h1/physics.md,
/// "Oracle").
pub(super) const CONTROL: u16 = 0x027f;
/// `0x1f0af8`, a double that is the `f32` `1e-4`: `0x11120`'s smallest
/// length.
pub(super) const TINY: f32 = f32::from_bits(0x38d1_b717);
/// The passes of the sweep (`0x81d46`).
const PASSES: i16 = 4;
/// `0x1f0ff0` and `0x1f0fb0` (doubles): the distance a hit stops short of
/// the surface, over the move's speed into it, and the fraction taken off
/// when the move runs along the surface.
const STANDOFF: f64 = 0.0078125;
const STANDOFF_PARALLEL: f64 = 0.03125;
/// The rest bounds, squared: velocity `0x1f0c18`, angular velocity
/// `0x1f0fec`, the tick's velocity change `0x1f0fe8` and angular velocity
/// change `0x1f0fe4`.
pub(super) const REST_VELOCITY: f32 = f32::from_bits(0x3a91_a2b4);
pub(super) const REST_ANGULAR: f32 = f32::from_bits(0x3b33_abb1);
pub(super) const REST_VELOCITY_CHANGE: f32 = f32::from_bits(0x34a5_b36e);
pub(super) const REST_ANGULAR_CHANGE: f32 = f32::from_bits(0x364c_6ce0);

/// What `0x81b90` leaves on the object beside the pose.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Motion {
    /// Object `+0x478`: bit `i` (mod 32) set when mass point `i`'s ray hit
    /// on the last pass.
    pub hits: u32,
    /// The [`object_flag`] bits, the rest of object `+0x04` untouched.
    pub flags: u32,
}

/// `0x11120` (**E**): normalise in place; the length, or 0 (and `v`
/// untouched) when `|len| < 1e-4`.
pub(super) fn normalize(v: &mut [f32; 3]) -> f64 {
    let [x, y, z] = v.map(ld);
    let len = ((x * x + y * y) + z * z).sqrt();
    if len.abs() < ld(TINY) {
        return 0.0;
    }
    let inv = 1.0 / len;
    *v = [st(inv * x), st(inv * y), st(inv * z)];
    len
}

/// `0x81070` (**E**): forward and up turned by the angular velocity
/// `angular` (radians per tick about its axis), forward normalised and up
/// made square to it and normalised. A zero turn copies them. The length,
/// sine and cosine run on the x87 model (`fsin` and `fcos` round from 64
/// bits, whatever the precision control).
pub fn turn(angular: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let x = X87::new(CONTROL);
    let a = angular.map(|v| x.load32(v.to_bits()));
    let len = x.sqrt(x.add(x.add(x.mul(a[0], a[0]), x.mul(a[1], a[1])), x.mul(a[2], a[2])));
    // `0x11120` answers 0 for a length under 1e-4, and a zero length
    // copies forward and up (`0x810a0`, `0x81128`).
    if x.compare(x.abs(len), x.load32(TINY.to_bits()), false) == Some(std::cmp::Ordering::Less) {
        return (forward, up);
    }
    let inv = x.div(x.load32(1f32.to_bits()), len);
    let axis = a.map(|c| f32::from_bits(x.store32(x.mul(inv, c))));
    let cos = f32::from_bits(x.store32(x.cos(len)));
    let sin = f32::from_bits(x.store32(x.sin(len)));
    let m = Matrix::axis_angle(axis, sin, cos);
    let mut f = m.rotate_scaled(forward);
    let mut u = m.rotate_scaled(up);
    normalize(&mut f);
    let (f64v, u64v) = (f.map(ld), u.map(ld));
    let k = -((f64v[1] * u64v[1] + f64v[0] * u64v[0]) + u64v[2] * f64v[2]);
    for i in 0..3 {
        u[i] = st(k * f64v[i] + u64v[i]);
    }
    normalize(&mut u);
    (f, u)
}

/// `0x81b90`: the forces' sums (`force`, `torque`, with the queued and
/// passed ones added by `0x84d40`) move the body one tick.
///
/// The velocity takes `force / mass`, the angular velocity the torque
/// through the world inverse inertia (`R^T I^-1 R`, `R` the rows forward,
/// left, up); both are written to `pose` at once. Then up to four passes:
/// each mass point's model position is placed by the moved pose and a ray
/// (`0x1721b0`, flags `0xc0a1`) runs from where `0x83970` put the point to
/// there. No hit places the object (`0x8eb90`: position, forward, up). The
/// earliest hit stops the move short of its surface: the fraction
/// `t' = max(t - 0.0078125 / |n . move|, 0)` (0.03125 for a move along
/// the surface) scales the angular velocity, and a velocity into the
/// surface loses `(1 - t')` of its normal part; the next pass tries the
/// shortened move. After a fourth pass that hits, the object stays where
/// it was, its velocities changed.
///
/// `records` are `0x83970`'s for this tick. The placement's cluster
/// bookkeeping (`0x8c9d0`, `0x8ddf0`, `0x8e970`) is the host's. A debug
/// byte at `0x2e360c` (zero in the image, no write to it in the code)
/// skips the sweep; it is not ported.
pub fn integrate(
    phys: &Phys,
    pose: &mut Pose,
    force: [f32; 3],
    torque: [f32; 3],
    records: &[Record],
    world: &dyn World,
) -> Result<Motion, Error> {
    if records.len() != phys.points.len() {
        return Err(Error::Records { have: records.len(), points: phys.points.len() });
    }
    let inverse = phys.inertial_matrices.get(1).ok_or(Error::Inertia { have: phys.inertial_matrices.len() })?;

    let inv_mass = 1.0 / ld(phys.mass);
    let dv = force.map(|f| st(inv_mass * ld(f)));
    let mut v: [f32; 3] = std::array::from_fn(|i| st(ld(dv[i]) + ld(pose.velocity[i])));
    let mut target: [f32; 3] = std::array::from_fn(|i| st(ld(v[i]) + ld(pose.position[i])));

    let r = basis(pose.forward, pose.up);
    let world_inverse = mul3(&transpose3(&r), &mul3(inverse, &r));
    let dw = apply3(&world_inverse, torque);
    let mut w: [f32; 3] = std::array::from_fn(|i| st(ld(dw[i]) + ld(pose.angular[i])));
    let (mut forward, mut up) = turn(w, pose.forward, pose.up);
    pose.velocity = v;
    pose.angular = w;

    let mut passes = PASSES;
    let mut hits;
    loop {
        passes -= 1;
        let moved = Pose { position: target, forward, up, ..*pose };
        let m = Frame::new(0, &moved, phys).matrix;
        let rot = m.rotation.map(ld);
        let origin = m.position.map(ld);
        hits = 0u32;
        let mut best: Option<(Hit, [f32; 3])> = None;
        for (i, (point, rec)) in phys.points.iter().zip(records).enumerate() {
            let [x, y, z] = point.position.map(ld);
            let to = |k: usize| ((rot[3 + k] * y + rot[k] * x) + rot[6 + k] * z) + origin[k];
            let delta = [
                st(ld(st(to(0))) - ld(rec.position[0])),
                st(ld(st(to(1))) - ld(rec.position[1])),
                st(to(2) - ld(rec.position[2])),
            ];
            if let Some(hit) = world.ray(rec.position, delta) {
                hits |= 1 << (i & 31);
                if best.is_none_or(|(b, _)| cmp::gt(ld(b.t), ld(hit.t))) {
                    best = Some((hit, delta));
                }
            }
        }
        let Some((hit, delta)) = best else {
            pose.position = target;
            pose.forward = forward;
            pose.up = up;
            break;
        };
        let n = hit.surface.normal.map(ld);
        let d = delta.map(ld);
        let into = (n[0] * d[0] + n[2] * d[2]) + n[1] * d[1];
        let standoff = if into == 0.0 { STANDOFF_PARALLEL } else { STANDOFF / into.abs() };
        let mut t = ld(hit.t) - standoff;
        if !cmp::gt(t, 0.0) {
            t = 0.0;
        }
        let vv = v.map(ld);
        let vn = (n[2] * vv[2] + n[1] * vv[1]) + n[0] * vv[0];
        if cmp::lt(vn, 0.0) {
            let k = vn * (t - 1.0);
            v = std::array::from_fn(|i| st(n[i] * k + vv[i]));
            pose.velocity = v;
            target = std::array::from_fn(|i| st(ld(v[i]) + ld(pose.position[i])));
        }
        w = w.map(|c| st(ld(c) * t));
        pose.angular = w;
        (forward, up) = turn(w, pose.forward, pose.up);
        if passes <= 0 {
            break;
        }
    }

    Ok(Motion { hits, flags: object_flags(phys.points.len(), records, v, w, dv, dw) })
}

/// The tail of `0x81b90` (`0x821b6` to `0x82370`): the object flags from
/// the records' flags and the tick's velocities.
fn object_flags(points: usize, records: &[Record], v: [f32; 3], w: [f32; 3], dv: [f32; 3], dw: [f32; 3]) -> u32 {
    let count = |bit: u32| records.iter().filter(|r| r.flags & bit != 0).count();
    let (slow, ground, foreign, water) =
        (count(flag::SLOW), count(flag::GROUND), count(flag::FOREIGN), count(flag::WATER));
    let square = |a: [f32; 3]| {
        let a = a.map(ld);
        (a[2] * a[2] + a[1] * a[1]) + a[0] * a[0]
    };
    let rest = slow == points
        && ground >= 3
        && foreign == 0
        && cmp::le(square(v), ld(REST_VELOCITY))
        && cmp::le(square(w), ld(REST_ANGULAR))
        && cmp::le(square(dv), ld(REST_VELOCITY_CHANGE))
        && cmp::le(square(dw), ld(REST_ANGULAR_CHANGE));
    let mut flags = 0;
    if rest {
        flags |= object_flag::REST;
    }
    if ground > 0 {
        flags |= object_flag::GROUND;
    }
    if water > 0 {
        flags |= object_flag::WATER_2 | object_flag::WATER_3;
    }
    if water == points {
        flags |= object_flag::SUBMERGED;
    }
    flags
}
