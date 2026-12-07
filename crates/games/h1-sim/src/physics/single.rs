//! `0x824b0` (**E**): the single-routine solver, the physics of a `phys`
//! whose radius word is positive (the branch of `0x84d40` on `phys +0x00`).
//! On the disc it runs the pelican, the Covenant dropship, the fighter
//! bomber, the lifepod and the old-playback banshee
//! (docs/games/h1/notes/2026-12-06-h1-physics-census.md).
//!
//! One routine does what the staged path splits over `0x81900`, `0x83970`
//! and `0x81b90`, with these differences (each cited where it is ported):
//!
//! | Part | Staged path | `0x824b0` |
//! |---|---|---|
//! | Frame | the model origin's matrix (`0x81900`) | forward, left, up at the centre of mass (`0xb68b0`); a point's place is its offset from the centre of mass through it |
//! | Gravity | `GRAVITY * scale` kept in the register | rounded to a dword first (`0x82519`) |
//! | Ground spring | the `matg` terrain rows scale the `phys` ground words | no rows: the `phys` words as they are, only when `phys` ground depth is positive; friction scales times 0.125 on ice (material type 31) |
//! | Antigravity | sets the record's hover bit | sets nothing |
//! | Queued force and torque (object `+0x460..+0x474`) | added and cleared | neither read nor cleared |
//! | Angular velocity | the torque through the world inverse inertia (`phys` inertial matrices) | the torque over one scalar inertia about the torque's own axis, summed from the mass points (point mass, moment scale, the squared distance from the axis plus 0.4 of the squared point radius) |
//! | Move | swept against the structure, up to four passes | placed, unswept: the mass points' ground springs are its only collision |
//! | Turn | `0x81070` | `0xb11a0` on forward and up, then forward normalised and up made square to it |
//! | Object against object | `0x84c00` | none |
//!
//! The arithmetic follows the module's rules (`super`, "Arithmetic").

use std::fmt;

use h1_contract::physics::phys::{MassPoint, Phys, PoweredPoint};
use sim_core::det::X87;

use super::forces::{
    NO_WATER, SLOW_SQUARED, antigravity, drag, friction_scaled, point_motion, powered_ground, powered_input,
    push, set,
};
use super::ground;
use super::integrate::{
    CONTROL, Motion, REST_ANGULAR, REST_ANGULAR_CHANGE, REST_VELOCITY, REST_VELOCITY_CHANGE, TINY, normalize,
    object_flag,
};
use super::matrix::Matrix;
use super::record::{Record, flag};
use super::{GRAVITY, Pose, Powered, cmp, ld, st};
use crate::world::World;

/// A `phys` whose words the routine would read out of bounds.
#[derive(Clone, Debug, PartialEq)]
pub enum Error {
    /// A mass point names a powered mass point the tag does not hold, or
    /// the inputs hold none for.
    Powered { point: usize, powered: i16 },
    /// The records are not one per mass point.
    Records { have: usize, points: usize },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Powered { point, powered } => {
                write!(f, "0x824b0: mass point {point} names powered mass point {powered}, which is not there")
            }
            Error::Records { have, points } => write!(f, "0x824b0: {have} records for {points} mass points"),
        }
    }
}

impl std::error::Error for Error {}

/// Powered mass point flag bits (`phys` powered point `+0x20`), as
/// `0x824b0` tests them (the same bits as `0x83970`'s).
mod powered {
    pub const GROUND_FRICTION: u32 = 1 << 0;
    pub const WATER_FRICTION: u32 = 1 << 1;
    pub const AIR_FRICTION: u32 = 1 << 2;
    pub const WATER_LIFT: u32 = 1 << 3;
    pub const AIR_LIFT: u32 = 1 << 4;
    pub const THRUST: u32 = 1 << 5;
    pub const ANTIGRAVITY: u32 = 1 << 6;
}

/// The Halo 1 material type whose friction scales the routine cuts
/// (`cmp word [record +0x70], 1Fh` at `0x82c70`, **E**): ice (**S**: the
/// type order of `matg`'s material rows, whose row 31 alone holds a
/// terrain friction scale, 0.125).
pub const ICE: i16 = 31;
/// The cut (`0x1f0c20`, **E**).
const ICE_FRICTION: f32 = 0.125;
/// The share of a mass point's squared radius in its moment
/// (`0x1f0bdc`, **E**): a solid sphere's 2/5.
const SPHERE: f32 = f32::from_bits(0x3ecc_cccd);

/// `0x824b0` on the object whose words are `pose`, filling `records` (one
/// per mass point). `powered` is the type control routine's inputs, their
/// matrices already built (`0x825a4` to `0x825ee`, the same loop as the
/// head of `0x84d40`), or `None`; `force` and `torque` the entry's fourth
/// and fifth arguments.
///
/// Object `+0x478` (the staged sweep's hit mask) is not written:
/// [`Motion::hits`] is 0. The placement's cluster bookkeeping (the leaf at
/// the new position `0x17a8b0`, `0x8c9d0`, `0x8e970`, `0x83603` to
/// `0x83677`) is the host's.
pub fn single(
    pose: &mut Pose,
    phys: &Phys,
    powered: Option<&[Powered]>,
    force: Option<[f32; 3]>,
    torque: Option<[f32; 3]>,
    records: &mut [Record],
    world: &mut dyn World,
) -> Result<Motion, Error> {
    if records.len() != phys.points.len() {
        return Err(Error::Records { have: records.len(), points: phys.points.len() });
    }
    // `0x824bd` to `0x82519`: gravity, scaled and stored.
    let gravity = st(ld(GRAVITY) * ld(phys.gravity_scale));
    let frame = frame(pose);

    // `0x82544` to `0x8264e`: the sums start at the body's weight, and the
    // arguments' force and torque are copied in (the force's z added).
    let mut sum_force = [0.0, 0.0, st(-(ld(gravity) * ld(phys.mass)))];
    let mut sum_torque = [0.0f32; 3];
    if let Some(f) = force {
        sum_force = [f[0], f[1], st(ld(sum_force[2]) + ld(f[2]))];
    }
    if let Some(t) = torque {
        sum_torque = t;
    }

    let (mut slow, mut ground, mut foreign, mut water) = (0usize, 0usize, 0usize, 0usize);
    for (i, (point, r)) in phys.points.iter().zip(records.iter_mut()).enumerate() {
        *r = Record::default();
        let input = powered_input(phys, point, powered).map_err(|p| Error::Powered { point: i, powered: p })?;
        point_forces(&frame, pose, phys, point, input, gravity, r, world);
        // `0x83011` to `0x83059`: the flag counts.
        slow += usize::from(r.flags & flag::SLOW != 0);
        ground += usize::from(r.flags & flag::GROUND != 0);
        foreign += usize::from(r.flags & flag::FOREIGN != 0);
        water += usize::from(r.flags & flag::WATER != 0);
        // `0x8338c` to `0x833f5`.
        for k in 0..3 {
            sum_force[k] = st(ld(sum_force[k]) + ld(r.force[k]));
        }
        for k in 0..3 {
            sum_torque[k] = st(ld(sum_torque[k]) + ld(r.torque[k]));
        }
    }

    // `0x833ff` to `0x8343a`: the velocity change, none for no mass.
    let mut dv = [0.0f32; 3];
    if cmp::ne(ld(phys.mass), 0.0) {
        let inv = 1.0 / ld(phys.mass);
        dv = sum_force.map(|f| st(ld(f) * inv));
    }
    let dw = angular_change(phys, sum_torque, records);

    // `0x83598` to `0x835ff`: the velocities, then the position moved by
    // the new velocity.
    for k in 0..3 {
        pose.velocity[k] = st(ld(dv[k]) + ld(pose.velocity[k]));
    }
    for k in 0..3 {
        pose.angular[k] = st(ld(dw[k]) + ld(pose.angular[k]));
    }
    for k in 0..3 {
        pose.position[k] = st(ld(pose.position[k]) + ld(pose.velocity[k]));
    }
    (pose.forward, pose.up) = turn(pose.angular, pose.forward, pose.up);

    Ok(Motion {
        hits: 0,
        flags: object_flags(phys.points.len(), [slow, ground, foreign, water], pose, dv, dw),
    })
}

/// `0xb68b0` (**E**) and the copy after it (`0x8253f` to `0x82566`): scale
/// 1, forward, left `up x forward` (one rounding a component), up, and the
/// object's position (the centre of mass).
pub fn frame(pose: &Pose) -> Matrix {
    let f = pose.forward.map(ld);
    let u = pose.up.map(ld);
    let left = [st(f[2] * u[1] - u[2] * f[1]), st(u[2] * f[0] - f[2] * u[0]), st(f[1] * u[0] - f[0] * u[1])];
    Matrix {
        scale: 1.0,
        rotation: [
            pose.forward[0],
            pose.forward[1],
            pose.forward[2],
            left[0],
            left[1],
            left[2],
            pose.up[0],
            pose.up[1],
            pose.up[2],
        ],
        position: pose.position,
    }
}

/// The body of the loop (`0x82670` to `0x833f9`) for one point.
#[allow(clippy::too_many_arguments)]
fn point_forces(
    frame: &Matrix,
    pose: &Pose,
    phys: &Phys,
    point: &MassPoint,
    input: Option<(&PoweredPoint, &Powered)>,
    gravity: f32,
    r: &mut Record,
    world: &mut dyn World,
) {
    // `0x826d2` to `0x827a7`: the point's offset from the centre of mass
    // through the frame. The x offset stays in its register (`fst`); y and
    // z are reloaded from their dwords. The frame's scale is the 1.0
    // `0xb68b0` wrote, so the branch that scales them (`0x82710`) never
    // runs.
    let dx = ld(point.position[0]) - ld(phys.center_of_mass[0]);
    let dy = ld(st(ld(point.position[1]) - ld(phys.center_of_mass[1])));
    let dz = ld(st(ld(point.position[2]) - ld(phys.center_of_mass[2])));
    let m = frame.rotation.map(ld);
    let at = frame.position.map(ld);
    r.position = std::array::from_fn(|k| st(((dz * m[6 + k] + dy * m[3 + k]) + dx * m[k]) + at[k]));

    // `0x827b0` to `0x829a6`: forward and up through the input's matrix
    // composed onto the frame (`0xb5b40`) for a powered point.
    let axes = match input {
        Some((_, inp)) => frame.compose(&inp.matrix),
        None => *frame,
    };
    r.forward = axes.rotate(point.forward);
    r.up = axes.rotate(point.up);
    (r.leaf, r.cluster) = world.location(r.position);
    point_motion(r, pose);

    ground::probe(r, point, world);
    r.water_depth = world.water_depth(r.position).unwrap_or(NO_WATER);

    let v = r.velocity.map(ld);
    let f = r.forward.map(ld);
    if cmp::gt(ld(r.depth), 0.0) && cmp::gt(ld(phys.ground_depth), 0.0) {
        ground_forces(phys, point, input, r);
    }

    // `0x82cae` to `0x82e69`: water.
    if cmp::gt(ld(r.water_depth), 0.0) {
        let frac = if cmp::lt(ld(r.water_depth), ld(phys.water_depth)) {
            st(ld(r.water_depth) / ld(phys.water_depth))
        } else {
            1.0
        };
        if cmp::gt(ld(point.density), 0.0) && cmp::gt(ld(phys.water_depth), 0.0) {
            let lift = st((((ld(point.mass) / ld(point.density)) * ld(phys.water_density)) * ld(frac)) * ld(gravity));
            r.lift = lift;
            r.lift_force = [0.0, 0.0, lift];
        }
        let scale =
            input.filter(|(pp, inp)| pp.flags & powered::WATER_FRICTION != 0 && cmp::ne(ld(inp.scales[1]), 0.0));
        r.water_friction.force =
            drag(point.mass, phys.water_friction, scale.map(|(_, inp)| inp.scales[1]), &r.forward, &r.velocity);
        let (par, perp) = (point.friction_parallel_scale, point.friction_perpendicular_scale);
        friction_scaled(&mut r.water_friction, point.friction_type, par, perp, &r.forward, &r.up);
        if let Some((_, inp)) =
            input.filter(|(pp, inp)| pp.flags & powered::WATER_LIFT != 0 && cmp::ne(ld(inp.scales[3]), 0.0))
        {
            let s = (((v[2] * f[2] + v[1] * f[1]) + v[0] * f[0]).abs() * ld(inp.scales[3])) * ld(phys.mass) * ld(frac);
            push(&mut r.powered, s, &r.up);
        }
    }

    // `0x82e6f` to `0x82fa6`: air; the lift is `(|v . forward| * input) *
    // mass`.
    let scale = input.filter(|(pp, inp)| pp.flags & powered::AIR_FRICTION != 0 && cmp::ne(ld(inp.scales[2]), 0.0));
    r.air_friction.force =
        drag(point.mass, phys.air_friction, scale.map(|(_, inp)| inp.scales[2]), &r.forward, &r.velocity);
    let (par, perp) = (point.friction_parallel_scale, point.friction_perpendicular_scale);
    friction_scaled(&mut r.air_friction, point.friction_type, par, perp, &r.forward, &r.up);
    if let Some((_, inp)) =
        input.filter(|(pp, inp)| pp.flags & powered::AIR_LIFT != 0 && cmp::ne(ld(inp.scales[4]), 0.0))
    {
        let s = (((v[2] * f[2] + v[1] * f[1]) + v[0] * f[0]).abs() * ld(inp.scales[4])) * ld(phys.mass);
        push(&mut r.powered, s, &r.up);
    }

    // `0x82fac` to `0x83019`: the speed squared summed z first.
    let speed2 = (v[2] * v[2] + v[1] * v[1]) + v[0] * v[0];
    set(&mut r.flags, flag::SLOW, cmp::lt(speed2, ld(SLOW_SQUARED)));
    set(&mut r.flags, flag::GROUND, cmp::gt(ld(r.depth), 0.0));
    set(&mut r.flags, flag::WATER, cmp::gt(ld(r.water_depth), 0.0));

    // `0x83053` to `0x83202`: thrust and antigravity; the antigravity's
    // hit sets no record bit here.
    if let Some((pp, inp)) = input {
        if pp.flags & powered::THRUST != 0 {
            let s = ld(inp.scales[5]) * ld(phys.mass);
            push(&mut r.powered, s, &r.forward);
        }
        if pp.flags & powered::ANTIGRAVITY != 0 {
            antigravity(phys, point, pp, inp, r, world);
        }
    }

    // `0x83204` to `0x83386`: the point's force, and its torque
    // `offset x force`.
    let terms = [
        r.ground_force,
        r.ground_friction.force,
        r.lift_force,
        r.water_friction.force,
        r.air_friction.force,
        r.powered,
    ];
    for t in terms {
        for k in 0..3 {
            r.force[k] = st(ld(r.force[k]) + ld(t[k]));
        }
    }
    let (o, f) = (r.offset.map(ld), r.force.map(ld));
    r.torque = [st(f[2] * o[1] - o[2] * f[1]), st(o[2] * f[0] - f[2] * o[0]), st(f[1] * o[0] - f[0] * o[1])];
}

/// The ground spring and friction (`0x82a92` to `0x82ca9`): the `phys`
/// ground words with no terrain row, the velocity into the plane kept in
/// its register, and the friction scales cut on [`ICE`].
fn ground_forces(phys: &Phys, point: &MassPoint, input: Option<(&PoweredPoint, &Powered)>, r: &mut Record) {
    let n = [r.plane[0], r.plane[1], r.plane[2]].map(ld);
    let v = r.velocity.map(ld);
    let vn = (v[2] * n[2] + v[1] * n[1]) + v[0] * n[0];
    let spring = (((ld(r.depth) / ld(phys.ground_depth)) * ld(GRAVITY)) - vn * ld(phys.ground_damp_fraction))
        * ld(phys.mass);
    r.ground = st(spring);
    r.ground_force = n.map(|c| st(spring * c));
    let fr = st(-(ld(point.mass) * ld(phys.ground_friction)));
    let along = -vn;
    for k in 0..3 {
        r.tangent[k] = st(along * n[k] + v[k]);
    }
    for k in 0..3 {
        r.ground_friction.force[k] = st(ld(fr) * ld(r.tangent[k]));
    }
    if let Some((_, inp)) =
        input.filter(|(pp, inp)| pp.flags & powered::GROUND_FRICTION != 0 && cmp::ne(ld(inp.scales[0]), 0.0))
    {
        powered_ground(r, phys.ground_normal_k0, phys.ground_normal_k1, fr, inp.scales[0]);
    }
    let (mut par, mut perp) = (point.friction_parallel_scale, point.friction_perpendicular_scale);
    if r.material == ICE {
        par = st(ld(par) * ld(ICE_FRICTION));
        perp = st(ld(perp) * ld(ICE_FRICTION));
    }
    friction_scaled(&mut r.ground_friction, point.friction_type, par, perp, &r.forward, &r.up);
}

/// `0x8343c` to `0x83596`: the angular velocity change. A torque shorter
/// than `0x11120`'s 1e-4 (the inline test at `0x83476`) changes nothing.
/// Otherwise its axis, and the body's inertia about it: per mass point,
/// the point's offset less its part along the axis, squared, plus 0.4 of
/// its radius squared, times its mass and the `phys` moment scale, summed
/// in one register. The change is the torque over that inertia (none when
/// it is 0).
fn angular_change(phys: &Phys, torque: [f32; 3], records: &[Record]) -> [f32; 3] {
    let t = torque.map(ld);
    let len = ((t[2] * t[2] + t[1] * t[1]) + t[0] * t[0]).sqrt();
    if len.abs() < ld(TINY) {
        return [0.0; 3];
    }
    let inv = 1.0 / len;
    let axis = torque.map(|c| st(ld(c) * inv));
    if !cmp::ne(len, 0.0) {
        return [0.0; 3];
    }
    let a = axis.map(ld);
    let mut inertia = 0.0f64;
    for (point, r) in phys.points.iter().zip(records) {
        let o = r.offset.map(ld);
        let d = -((a[2] * o[2] + a[1] * o[1]) + a[0] * o[0]);
        let p = [a[0] * d + o[0], a[1] * d + o[1], a[2] * d + o[2]];
        let radius = ld(point.radius);
        let moment = (((p[2] * p[2] + p[1] * p[1]) + (radius * radius) * ld(SPHERE)) + p[0] * p[0])
            * ld(point.mass)
            * ld(phys.moment_scale);
        inertia += moment;
    }
    if !cmp::ne(inertia, 0.0) {
        return [0.0; 3];
    }
    let inv = 1.0 / inertia;
    torque.map(|c| st(ld(c) * inv))
}

/// `0x8367c` to `0x83814`: forward and up turned by the angular velocity
/// `angular`. Its length is stored to a dword (`0x836b0`); a length under
/// 1e-4 (tested before the rounding) or exactly 0 copies them. Otherwise
/// the axis is `angular / length` (the rounded length), the sine and
/// cosine of the rounded length run on the x87 model and are stored, and
/// `0xb11a0` turns forward and up; forward is normalised (`0x11120`
/// inline), up made square to it (`up - (forward . up) forward`, the dot
/// summed z first) and normalised.
pub fn turn(angular: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let w = angular.map(ld);
    let len = ((w[2] * w[2] + w[1] * w[1]) + w[0] * w[0]).sqrt();
    let len32 = st(len);
    if len.abs() < ld(TINY) {
        return (forward, up);
    }
    let inv = 1.0 / ld(len32);
    let axis = angular.map(|c| st(ld(c) * inv));
    if !cmp::ne(ld(len32), 0.0) {
        return (forward, up);
    }
    let x = X87::new(CONTROL);
    let sin = f32::from_bits(x.store32(x.sin(x.load32(len32.to_bits()))));
    let cos = f32::from_bits(x.store32(x.cos(x.load32(len32.to_bits()))));
    let mut f = rotate(forward, axis, sin, cos);
    let mut u = rotate(up, axis, sin, cos);
    normalize(&mut f);
    let (fv, uv) = (f.map(ld), u.map(ld));
    let k = -((fv[2] * uv[2] + fv[1] * uv[1]) + uv[0] * fv[0]);
    for i in 0..3 {
        u[i] = st(k * fv[i] + uv[i]);
    }
    normalize(&mut u);
    (f, u)
}

/// `0xb11a0` (**E**): `v` turned about the unit `axis` by the angle whose
/// sine and cosine are given, `v cos + axis (axis . v)(1 - cos) + (axis x
/// v) sin`, each component from the unturned `v`. The cross product's z
/// is stored to a dword before use (`0xb11d9`); x and y stay in registers.
pub fn rotate(v: [f32; 3], axis: [f32; 3], sin: f32, cos: f32) -> [f32; 3] {
    let (v, a, s, c) = (v.map(ld), axis.map(ld), ld(sin), ld(cos));
    let d = (v[1] * a[1] + a[2] * v[2]) + v[0] * a[0];
    let k = d * (1.0 - c);
    let cy = a[0] * v[2] - v[0] * a[2];
    let cz = st(v[0] * a[1] - v[1] * a[0]);
    let x = st((c * v[0] + k * a[0]) - (v[1] * a[2] - v[2] * a[1]) * s);
    let y = st((c * v[1] + k * a[1]) - cy * s);
    let z = st((k * a[2] + c * v[2]) - ld(cz) * s);
    [x, y, z]
}

/// The tail (`0x83816` to `0x83955`): the object flags from the counts
/// and the tick's velocities. The new velocities' squares are summed x
/// first, the changes' z first.
fn object_flags(points: usize, counts: [usize; 4], pose: &Pose, dv: [f32; 3], dw: [f32; 3]) -> u32 {
    let [slow, ground, foreign, water] = counts;
    let xyz = |a: [f32; 3]| {
        let a = a.map(ld);
        (a[0] * a[0] + a[1] * a[1]) + a[2] * a[2]
    };
    let zyx = |a: [f32; 3]| {
        let a = a.map(ld);
        (a[2] * a[2] + a[1] * a[1]) + a[0] * a[0]
    };
    let rest = slow == points
        && ground >= 3
        && foreign == 0
        && cmp::le(xyz(pose.velocity), ld(REST_VELOCITY))
        && cmp::le(xyz(pose.angular), ld(REST_ANGULAR))
        && cmp::le(zyx(dv), ld(REST_VELOCITY_CHANGE))
        && cmp::le(zyx(dw), ld(REST_ANGULAR_CHANGE));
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
