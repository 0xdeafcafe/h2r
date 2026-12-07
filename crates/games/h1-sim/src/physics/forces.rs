//! `0x83970` (**E**): the forces on every mass point, summed into the
//! body's force and torque. Helpers: `0x80f80` (friction along the point's
//! axis), `0xb1050` (split a vector along an axis), `0x12360` (a clamped
//! ramp).

use std::fmt;

use h1_contract::physics::materials::Terrain;
use h1_contract::physics::phys::{MassPoint, Phys, PoweredPoint};

use super::frame::Frame;
use super::ground;
use super::record::{Friction, Record, flag};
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
                write!(f, "0x83970: mass point {point} names powered mass point {powered}, which is not there")
            }
            Error::Records { have, points } => write!(f, "0x83970: {have} records for {points} mass points"),
        }
    }
}

impl std::error::Error for Error {}

/// Powered mass point flag bits (`phys` powered point `+0x20`), as
/// `0x83970` tests them.
mod powered {
    pub const GROUND_FRICTION: u32 = 1 << 0;
    pub const WATER_FRICTION: u32 = 1 << 1;
    pub const AIR_FRICTION: u32 = 1 << 2;
    pub const WATER_LIFT: u32 = 1 << 3;
    pub const AIR_LIFT: u32 = 1 << 4;
    pub const THRUST: u32 = 1 << 5;
    pub const ANTIGRAVITY: u32 = 1 << 6;
}

/// The mass above which a material's friction scale is not applied
/// (`0x1f1054`).
const HEAVY: f32 = 7500.0;
/// A point slower than this, squared, is [`flag::SLOW`] (`0x1f0c18`).
pub(super) const SLOW_SQUARED: f32 = f32::from_bits(0x3a91_a2b4);
/// The antigravity ray's direction (the vector `0x206fa8` points at).
const DOWN: [f32; 3] = [0.0, 0.0, -1.0];
/// A water depth `0x58020` answers where there is no water (`0x1f0af4`).
pub const NO_WATER: f32 = f32::MIN;

/// The body's force and torque, the sums `0x83970` writes through its two
/// last arguments.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sums {
    pub force: [f32; 3],
    pub torque: [f32; 3],
}

/// `0x83970`: fills one record per mass point and returns the sums,
/// gravity included. `powered` is the type control routine's inputs, one
/// per powered mass point, or `None` (the turret's call passes none).
pub fn forces(
    frame: &Frame,
    pose: &Pose,
    phys: &Phys,
    materials: &[Terrain],
    powered: Option<&[Powered]>,
    records: &mut [Record],
    world: &mut dyn World,
) -> Result<Sums, Error> {
    if records.len() != phys.points.len() {
        return Err(Error::Records { have: records.len(), points: phys.points.len() });
    }
    let g = ld(GRAVITY) * ld(phys.gravity_scale);
    let gravity = st(g);
    let mut sums = Sums { force: [0.0, 0.0, st(-(g * ld(phys.mass)))], torque: [0.0; 3] };
    for (i, (point, r)) in phys.points.iter().zip(records.iter_mut()).enumerate() {
        *r = Record::default();
        let input = powered_input(phys, point, powered).map_err(|p| Error::Powered { point: i, powered: p })?;
        point_forces(frame, pose, phys, materials, point, input, gravity, r, world);
        for k in 0..3 {
            sums.force[k] = st(ld(sums.force[k]) + ld(r.force[k]));
        }
        for k in 0..3 {
            sums.torque[k] = st(ld(r.torque[k]) + ld(sums.torque[k]));
        }
    }
    Ok(sums)
}

/// A mass point's powered mass point and input: none for a point that
/// names none (`-1`) or a call with no inputs; `Err` with the index when
/// the tag or the inputs hold no such powered point.
pub(super) fn powered_input<'a>(
    phys: &'a Phys,
    point: &MassPoint,
    powered: Option<&'a [Powered]>,
) -> Result<Option<(&'a PoweredPoint, &'a Powered)>, i16> {
    match (point.powered, powered) {
        (-1, _) | (_, None) => Ok(None),
        (p, Some(inputs)) => {
            let at = usize::try_from(p).ok();
            at.and_then(|at| Some((phys.powered.get(at)?, inputs.get(at)?))).map(Some).ok_or(p)
        }
    }
}

/// The point's offset from the centre of mass and its velocity,
/// `angular x offset + velocity` (`0x83970` and `0x824b0` alike).
pub(super) fn point_motion(r: &mut Record, pose: &Pose) {
    for k in 0..3 {
        r.offset[k] = st(ld(r.position[k]) - ld(pose.position[k]));
    }
    let w = pose.angular.map(ld);
    let o = r.offset.map(ld);
    let spin = [st(w[1] * o[2] - w[2] * o[1]), st(o[0] * w[2] - w[0] * o[2]), st(w[0] * o[1] - o[0] * w[1])];
    for k in 0..3 {
        r.velocity[k] = st(ld(spin[k]) + ld(pose.velocity[k]));
    }
}

/// The body of `0x83970`'s loop (`0x83a10` to `0x846af`) for one point.
#[allow(clippy::too_many_arguments)]
fn point_forces(
    frame: &Frame,
    pose: &Pose,
    phys: &Phys,
    materials: &[Terrain],
    point: &MassPoint,
    input: Option<(&h1_contract::physics::phys::PoweredPoint, &Powered)>,
    gravity: f32,
    r: &mut Record,
    world: &mut dyn World,
) {
    // Where the point is and which way it faces: through the input's
    // matrix composed onto the frame (`0xb5b40`) for a powered point.
    r.position = frame.matrix.transform(point.position);
    let axes = match input {
        Some((_, inp)) => frame.matrix.compose(&inp.matrix),
        None => frame.matrix,
    };
    r.forward = axes.rotate(point.forward);
    r.up = axes.rotate(point.up);
    (r.leaf, r.cluster) = world.location(r.position);

    point_motion(r, pose);

    ground::probe(r, point, world);
    r.water_depth = world.water_depth(r.position).unwrap_or(NO_WATER);

    let v = r.velocity.map(ld);
    let f = r.forward.map(ld);
    if cmp::gt(ld(r.depth), 0.0) {
        ground_forces(phys, materials, point, input, r);
    }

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
        let scale = input.filter(|(pp, inp)| pp.flags & powered::WATER_FRICTION != 0 && cmp::ne(ld(inp.scales[1]), 0.0));
        r.water_friction.force = drag(point.mass, phys.water_friction, scale.map(|(_, inp)| inp.scales[1]), &r.forward, &r.velocity);
        friction(&mut r.water_friction, point, &r.forward, &r.up);
        if let Some((_, inp)) = input.filter(|(pp, inp)| pp.flags & powered::WATER_LIFT != 0 && cmp::ne(ld(inp.scales[3]), 0.0)) {
            let s = (((v[2] * f[2] + v[1] * f[1]) + v[0] * f[0]).abs() * ld(inp.scales[3])) * ld(phys.mass) * ld(frac);
            push(&mut r.powered, s, &r.up);
        }
    }

    let scale = input.filter(|(pp, inp)| pp.flags & powered::AIR_FRICTION != 0 && cmp::ne(ld(inp.scales[2]), 0.0));
    r.air_friction.force = drag(point.mass, phys.air_friction, scale.map(|(_, inp)| inp.scales[2]), &r.forward, &r.velocity);
    friction(&mut r.air_friction, point, &r.forward, &r.up);
    if let Some((_, inp)) = input.filter(|(pp, inp)| pp.flags & powered::AIR_LIFT != 0 && cmp::ne(ld(inp.scales[4]), 0.0)) {
        let s = (((v[2] * f[2] + v[1] * f[1]) + v[0] * f[0]).abs() * ld(phys.mass)) * ld(inp.scales[4]);
        push(&mut r.powered, s, &r.up);
    }

    let speed2 = (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
    set(&mut r.flags, flag::SLOW, cmp::lt(speed2, ld(SLOW_SQUARED)));
    set(&mut r.flags, flag::GROUND, cmp::gt(ld(r.depth), 0.0));
    set(&mut r.flags, flag::WATER, cmp::gt(ld(r.water_depth), 0.0));

    if let Some((pp, inp)) = input {
        if pp.flags & powered::THRUST != 0 {
            let s = ld(inp.scales[5]) * ld(phys.mass);
            push(&mut r.powered, s, &r.forward);
        }
        if pp.flags & powered::ANTIGRAVITY != 0 && antigravity(phys, point, pp, inp, r, world) {
            r.flags |= flag::HOVER;
        }
    }

    // The point's force, and its torque `offset x force`.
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

/// The ground spring and friction (`0x83cbf` to `0x83fb3`): the material
/// type's terrain scales on the `phys` ground words, the spring along the
/// plane's normal, the velocity along the plane and its friction; a
/// powered point's ground friction input pushes along its forward, scaled
/// by how upright it stands on how flat a surface.
fn ground_forces(
    phys: &Phys,
    materials: &[Terrain],
    point: &MassPoint,
    input: Option<(&h1_contract::physics::phys::PoweredPoint, &Powered)>,
    r: &mut Record,
) {
    // `matg`'s row for the type, or the cleared row `0x2d2400` the routine
    // falls back on for none (every scale zero: no scaling).
    let none = Terrain {
        ground_friction_scale: 0.0,
        ground_normal_k1_scale: 0.0,
        ground_normal_k0_scale: 0.0,
        ground_depth_scale: 0.0,
        ground_damp_fraction_scale: 0.0,
    };
    let row = usize::try_from(r.material).ok().and_then(|m| materials.get(m)).copied().unwrap_or(none);
    let scaled = |word: f32, scale: f32| if cmp::gt(ld(scale), 0.0) { ld(word) * ld(scale) } else { ld(word) };
    let friction_k = if cmp::gt(ld(row.ground_friction_scale), 0.0) && cmp::le(ld(phys.mass), ld(HEAVY)) {
        ld(phys.ground_friction) * ld(row.ground_friction_scale)
    } else {
        ld(phys.ground_friction)
    };
    let k1 = st(scaled(phys.ground_normal_k1, row.ground_normal_k1_scale));
    let k0 = st(scaled(phys.ground_normal_k0, row.ground_normal_k0_scale));
    let depth = scaled(phys.ground_depth, row.ground_depth_scale);
    let damp = scaled(phys.ground_damp_fraction, row.ground_damp_fraction_scale);

    let n = [r.plane[0], r.plane[1], r.plane[2]].map(ld);
    let v = r.velocity.map(ld);
    let vn = st((v[2] * n[2] + v[1] * n[1]) + n[0] * v[0]);
    let spring = (((ld(r.depth) / depth) * ld(GRAVITY)) - ld(vn) * damp) * ld(phys.mass);
    r.ground = st(spring);
    r.ground_force = n.map(|c| st(spring * c));
    let fr = st(-(friction_k * ld(point.mass)));
    let along = -ld(vn);
    for k in 0..3 {
        r.tangent[k] = st(along * n[k] + v[k]);
    }
    for k in 0..3 {
        r.ground_friction.force[k] = st(ld(fr) * ld(r.tangent[k]));
    }

    if let Some((_, inp)) =
        input.filter(|(pp, inp)| pp.flags & powered::GROUND_FRICTION != 0 && cmp::ne(ld(inp.scales[0]), 0.0))
    {
        powered_ground(r, k0, k1, fr, inp.scales[0]);
    }
    friction(&mut r.ground_friction, point, &r.forward, &r.up);
}

/// A powered point's ground friction input `scale` (`0x83e81` on in
/// `0x83970`, `0x82b3b` to `0x82c6e` in `0x824b0`): a push along the
/// point's forward, less its part into the ground plane (`r.plane`), added
/// to the velocity along the plane and, scaled by how upright the plane is
/// (`ramp(n.z, k0, k1)`) and how square the point stands on it, to the
/// ground friction as `fr` times it.
pub(super) fn powered_ground(r: &mut Record, k0: f32, k1: f32, fr: f32, scale: f32) {
    let n = [r.plane[0], r.plane[1], r.plane[2]].map(ld);
    let t = ramp(n[2], ld(k0), ld(k1));
    let u = r.up.map(ld);
    let mut c = (u[2] * n[2] + u[1] * n[1]) + u[0] * n[0];
    if cmp::lt(c, 0.0) {
        c = 0.0;
    } else if cmp::gt(c, 1.0) {
        c = 1.0;
    }
    let g = (t * ((c * c) * t)) * ld(fr);
    let a = -ld(scale);
    let f = r.forward.map(ld);
    let px0 = a * f[0];
    let py0 = st(a * f[1]);
    let pz64 = a * f[2];
    let pz0 = st(pz64);
    let into = -((pz64 * n[2] + ld(py0) * n[1]) + px0 * n[0]);
    let into32 = st(into);
    // The push along the forward, less its part into the plane.
    let px = px0 + into * n[0];
    let py = ld(into32) * n[1] + ld(py0);
    let pz = st(ld(into32) * n[2] + ld(pz0));
    r.tangent[0] = st(px + ld(r.tangent[0]));
    r.tangent[1] = st(py + ld(r.tangent[1]));
    r.tangent[2] = st(ld(pz) + ld(r.tangent[2]));
    let fo = &mut r.ground_friction.force;
    fo[0] = st(px * g + ld(fo[0]));
    fo[1] = st(py * g + ld(fo[1]));
    fo[2] = st(ld(pz) * g + ld(fo[2]));
}

/// The water or air drag before `0x80f80` (`0x8403c`, `0x8417c`):
/// `-(mass * friction)` times the point's velocity, or, with a powered
/// input `s`, times the velocity less `s` along the point's forward. Which
/// products the routine keeps on the stack is kept term by term.
pub(super) fn drag(mass: f32, friction: f32, input: Option<f32>, forward: &[f32; 3], velocity: &[f32; 3]) -> [f32; 3] {
    let m = -(ld(mass) * ld(friction));
    match input {
        None => velocity.map(|c| st(m * ld(c))),
        Some(s) => {
            let a = -ld(s);
            let vx = a * ld(forward[0]) + ld(velocity[0]);
            let vy = st(a * ld(forward[1]) + ld(velocity[1]));
            let vz = st(a * ld(forward[2]) + ld(velocity[2]));
            let m32 = st(m);
            [st(m * vx), st(ld(vy) * ld(m32)), st(ld(vz) * ld(m32))]
        }
    }
}

/// `push * axis` added to the powered force, a component at a time.
pub(super) fn push(acc: &mut [f32; 3], s: f64, axis: &[f32; 3]) {
    for k in 0..3 {
        acc[k] = st(s * ld(axis[k]) + ld(acc[k]));
    }
}

pub(super) fn set(flags: &mut u32, bit: u32, on: bool) {
    if on {
        *flags |= bit;
    } else {
        *flags &= !bit;
    }
}

/// The antigravity of a powered point (`0x84376` to `0x844cf`): a ray
/// down from the point (`0x1721b0`, flags `0xc0a0`) as long as the powered
/// point's height plus the point's radius; on a hit, a spring along the
/// surface's normal that fades with the height, damped by the velocity
/// into the surface, scaled by the input and by how upright the point is.
/// Whether the ray hit: `0x83970` then sets [`flag::HOVER`], `0x824b0`
/// sets nothing.
pub(super) fn antigravity(
    phys: &Phys,
    point: &MassPoint,
    pp: &h1_contract::physics::phys::PoweredPoint,
    inp: &Powered,
    r: &mut Record,
    world: &mut dyn World,
) -> bool {
    let [strength, _offset, height, damp, k1, k0] = pp.antigravity;
    let reach = ld(height) + ld(point.radius);
    let delta = DOWN.map(|c| st(reach * ld(c)));
    let Some(hit) = world.ray(r.position, delta) else { return false };
    let above = st(((ld(height) + ld(point.radius)) * ld(hit.t)) - ld(point.radius));
    let upright = ramp(ld(r.up[2]), ld(k0), ld(k1));
    let fade = if cmp::gt(ld(above), 0.0) { 1.0 - ld(above) / ld(height) } else { 1.0 };
    let n = hit.surface.normal.map(ld);
    let v = r.velocity.map(ld);
    let into = (n[1] * v[1] + n[2] * v[2]) + n[0] * v[0];
    let s = ((((fade * fade) * ld(GRAVITY)) - into * ld(damp)) * ld(inp.scales[6]) * ld(strength)) * ld(phys.mass);
    let s = upright * s;
    for k in 0..3 {
        r.powered[k] = st(n[k] * s + ld(r.powered[k]));
    }
    true
}

/// `0x80f80`: the friction `fr.force` split along the point's friction
/// axis (`0xb1050`) by its friction type (0 point: all of it parallel and
/// unscaled; 1 forward; 2 left, `up x forward`; 3 up; any other: no split,
/// so both parts stay cleared), each part scaled by the point's parallel
/// and perpendicular scales, and the force their sum.
fn friction(fr: &mut Friction, point: &MassPoint, forward: &[f32; 3], up: &[f32; 3]) {
    let (parallel, perpendicular) = (point.friction_parallel_scale, point.friction_perpendicular_scale);
    friction_scaled(fr, point.friction_type, parallel, perpendicular, forward, up);
}

/// `0x80f80` with its arguments as the executable passes them: the
/// friction type and the two scales (`0x824b0` scales them on ice).
pub(super) fn friction_scaled(
    fr: &mut Friction,
    kind: u16,
    parallel: f32,
    perpendicular: f32,
    forward: &[f32; 3],
    up: &[f32; 3],
) {
    let axis = match kind as i16 {
        0 => {
            fr.parallel = fr.force;
            fr.perpendicular = [0.0; 3];
            return;
        }
        1 => Some(*forward),
        2 => {
            let (u, f) = (up.map(ld), forward.map(ld));
            Some([st(u[1] * f[2] - f[1] * u[2]), st(f[0] * u[2] - u[0] * f[2]), st(f[1] * u[0] - u[1] * f[0])])
        }
        3 => Some(*up),
        _ => None,
    };
    if let Some(a) = axis {
        split(&fr.force, &a, &mut fr.parallel, &mut fr.perpendicular);
    }
    for k in 0..3 {
        fr.parallel[k] = st(ld(parallel) * ld(fr.parallel[k]));
    }
    for k in 0..3 {
        fr.perpendicular[k] = st(ld(perpendicular) * ld(fr.perpendicular[k]));
    }
    for k in 0..3 {
        fr.force[k] = st(ld(fr.parallel[k]) + ld(fr.perpendicular[k]));
    }
}

/// `0xb1050`: `v` split into its part along the unit `axis` and the rest.
fn split(v: &[f32; 3], axis: &[f32; 3], along: &mut [f32; 3], rest: &mut [f32; 3]) {
    let (v64, a) = (v.map(ld), axis.map(ld));
    let d = (v64[1] * a[1] + a[2] * v64[2]) + v64[0] * a[0];
    for k in 0..3 {
        along[k] = st(d * a[k]);
    }
    for k in 0..3 {
        rest[k] = st(v64[k] - ld(along[k]));
    }
}

/// `0x12360`: where `x` lies from `a` to `b`, clamped to `[0, 1]`, for
/// either order of `a` and `b`; the comparisons are the executable's, so an
/// unordered operand takes the branch its flags give.
pub fn ramp(x: f64, a: f64, b: f64) -> f64 {
    if a < b {
        if x <= a {
            0.0
        } else if x < b || x.is_nan() {
            (x - a) / (b - a)
        } else {
            1.0
        }
    } else if x <= b {
        1.0
    } else if x < a || x.is_nan() {
        (a - x) / (a - b)
    } else {
        0.0
    }
}
