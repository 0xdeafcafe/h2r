//! `0x49600` (**E**, stack: the move block; `ret 4`): a biped's move and
//! slide. `0x4b9d0` fills the block on its stack ([`Move`], its `+0x34`)
//! and calls it once a tick (`0x4c4ab`).
//!
//! | Part | Addresses | What |
//! |---|---|---|
//! | target | `0x49600` to `0x49cfe` | the velocity the biped wants this tick, by the block's flags ([`target`]) |
//! | collide | `0x49cfe` to `0x4a2f4` | the sphere moved by it through `0x172bf0` (features `0x171f10`, slide `0x170c10`), up to 16 contact planes; on none, the ground surface's BSP edges keep a grounded biped on it |
//! | ground | `0x4a2f7` to `0x4a73a` | the ground plane picked among the contacts (the heading, the slope limit `+0x64`), the out flags, the ground object |
//! | riding | `0x4a73a` to `0x4a810` | the object under the feet (`+0x98`, `+0x9c`) |
//! | out | `0x4a810` to `0x4a9bb` | the position and velocity left, the distance moved, and for a player an edge probe (`0x171f10`, `0x864c0`) |
//!
//! [`step`] runs all of it on a [`World`]: the collide part is
//! [`super::collide`]. The riding part and the out flag `0x10` read a
//! record's owner object through [`World::object`]; the structure world's
//! records carry no owner (object contacts are Havok's,
//! docs/games/h1/physics.md, "Havok interplay"), so on it they leave no
//! object (`+0x98`, `+0x9c` -1).
//!
//! Flying bipeds (block flag `0x10`) take the frame of `0x47e60`
//! ([`frame`]) and their own target ([`flying`]).

use super::collide::{self, Record};
use super::orient::{FORWARD, UP};
use super::vector::{cross, normalize, normalize2};
use crate::physics::{GRAVITY, cmp, ld, st};
use crate::world::{Feature, World};

/// `0x1f0b08`: the least ground normal z the walk projects onto.
pub const FLAT: f32 = f32::from_bits(0x38d1_b717);
/// `0x1f0b54`: the scale of a steep move's z.
pub const STEEP: f32 = 5.0;
/// `0x1f0d04`: how far a walk pushes into the ground plane a tick.
pub const PUSH: f32 = 0.007_812_5;

/// The block's flag halfword (`+0x04`), as `0x4b9d0` builds it
/// (`0x4c407` to `0x4c4a1`, **E**; roles **S** from the source).
pub mod flag {
    /// The biped's `+0x424` bit 0: airborne.
    pub const AIRBORNE: u16 = 0x1;
    /// `+0x424` bit 1.
    pub const SECOND: u16 = 0x2;
    /// The crouch `+0x464` is not 0.
    pub const CROUCHING: u16 = 0x4;
    /// Crouching, and the control flags' bit 0 clear.
    pub const CROUCH_ONLY: u16 = 0x8;
    /// A flying `bipd` (flag bit 2), not limp.
    pub const FLYING: u16 = 0x10;
    /// `+0x424` bit 2: the target is the desired velocity turned by
    /// forward, set as it is.
    pub const SET: u16 = 0x20;
    /// `+0x424` bit 3.
    pub const FOURTH: u16 = 0x40;
    /// Limp (`+0xb6` bit 2).
    pub const LIMP: u16 = 0x80;
    /// `bipd` flag bit 5 (passes through other bipeds).
    pub const PASSES: u16 = 0x100;
    /// A `bipd` that climbs (flag bit 6), not limp.
    pub const CLIMBS: u16 = 0x200;
}

/// The out flag halfword `+0xa0` the target leaves.
pub mod out {
    /// The walk hit its acceleration limit with `+0x424` bit 1 set: it
    /// falls this tick (`0x49cec`).
    pub const FALLS: u16 = 0x2;
}

/// The block `0x49600` reads (`0x4b9d0`'s stack from `+0x34`), by its
/// offsets in the block. The ground plane's distance `+0x8c` and the
/// words the move writes from `+0x94` are the collide part's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Move {
    /// `+0x04`: [`flag`].
    pub flags: u16,
    /// `+0x08`: the sphere's centre (`0x487e0`).
    pub position: [f32; 3],
    /// `+0x14`: the frame the desired velocity is in (forward, or the
    /// desired facing for player physics).
    pub forward: [f32; 3],
    /// `+0x20`: forward when the unit's flag bit 11 is set, else the
    /// biped's `+0x1ec` (**S**: the aim).
    pub up: [f32; 3],
    /// `+0x2c`: the velocity at the start of the tick.
    pub velocity: [f32; 3],
    /// `+0x38`: how far the crouch moved the centre this tick while
    /// airborne.
    pub rise: f32,
    /// `+0x3c`: the desired velocity, forward, left and up.
    pub desired: [f32; 3],
    /// `+0x48`: how much of the start velocity is dropped (1 all of it).
    pub blend: f32,
    /// `+0x4c`: the most the velocity changes in a tick on the ground.
    pub acceleration: f32,
    /// `+0x50`: the most it changes in a tick in the air.
    pub air_acceleration: f32,
    /// `+0x54`: the pill's height between its spheres (`0x487e0`).
    pub height: f32,
    /// `+0x58`: the radius.
    pub radius: f32,
    /// `+0x5c`, `+0x60`: FLT_MAX and 0, or 0.1 and 0.5 for an actor's
    /// biped early in a fall (`0x4c32e`, **S**).
    pub ledge: [f32; 2],
    /// `+0x64` to `+0x7c`: the `bipd`'s cosine of the maximum slope
    /// (`+0x4d0`), the negative sines of the downhill falloff and cutoff
    /// (`+0x4d4`, `+0x4d8`), the downhill velocity scale (`+0x364`), the
    /// sines of the uphill falloff and cutoff (`+0x4dc`, `+0x4e0`), the
    /// uphill velocity scale (`+0x370`).
    pub slope: [f32; 7],
    /// `+0x80`: the ground plane's normal (the biped's `+0x46c`).
    pub normal: [f32; 3],
    /// `+0x90`: the ground surface (`+0x430`), -1 for none.
    pub ground: u32,
}

/// What the target leaves: the block's `+0xb8` and `+0xa0`, and the
/// heading `0x49600` keeps on its stack (`+0x40`, `+0x6c`) for the ground
/// part.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// `+0xb8`: the velocity the move carries the sphere by.
    pub velocity: [f32; 3],
    /// `+0xa0`: [`out`].
    pub flags: u16,
    /// The desired velocity's x and y in the world (0 when the branch
    /// sets none).
    pub heading: [f32; 2],
}

/// `0x49600` to `0x49cfe`: the target velocity of `m`.
pub fn target(m: &Move) -> Target {
    let (f, d, v) = (m.forward.map(ld), m.desired.map(ld), m.velocity.map(ld));
    if m.flags & flag::FLYING != 0 {
        return flying(m, d, v);
    }
    if m.flags & flag::SET != 0 {
        // `0x49783`: the desired velocity's x and y turned by forward, its z.
        let x = st(f[0] * d[0] - d[1] * f[1]);
        let y = st(d[1] * f[0] + d[0] * f[1]);
        return Target { velocity: [x, y, m.desired[2]], flags: 0, heading: [x, y] };
    }
    if m.flags & flag::AIRBORNE != 0 {
        return air(m, f, d, v);
    }
    walk(m, f, d, v)
}

/// `0x47e60` (**E**, `edi` forward, `esi` up out, `ebx` left out): the
/// frame about `forward`: left is the world's up crossed with it (the
/// world's forward when that is none, `0x47eb7`), up is forward crossed
/// with left; each normalized (`0x11120`). Answers (left, up).
pub fn frame(forward: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let mut left = cross(UP, forward);
    if normalize(&mut left) == 0.0 {
        left = cross(FORWARD, forward);
        normalize(&mut left);
    }
    let mut up = cross(forward, left);
    normalize(&mut up);
    (left, up)
}

/// `0x4964c` to `0x4977a`: a flying biped's target. The desired velocity
/// (forward, left, up in the frame of `0x47e60`) less the start velocity
/// is the change, held to `+0x4c`; no gravity, and the out flag 1.
fn flying(m: &Move, d: [f64; 3], v: [f64; 3]) -> Target {
    let f = m.forward.map(ld);
    let (l, u) = frame(m.forward);
    let (l, u) = (l.map(ld), u.map(ld));
    let x = (l[0] * d[1] + f[0] * d[0]) + u[0] * d[2];
    let y = (f[1] * d[0] + l[1] * d[1]) + u[1] * d[2];
    let z = st((f[2] * d[0] + l[2] * d[1]) + u[2] * d[2]);
    // `0x496ab`: the kept part; its `f32` is stored at `+0x3c` and the
    // register's value is used once, on x.
    let k = 1.0 - ld(m.blend);
    let k32 = ld(st(k));
    let dv = [st(ld(st(k * x)) - v[0]), st(k32 * y - v[1]), st(k32 * ld(z) - v[2])];
    let mut unit = dv;
    let len = normalize(&mut unit);
    let (p0, p1, p2) = if cmp::gt(len, ld(m.acceleration)) {
        let a = ld(m.acceleration);
        (st(a * ld(unit[0])), st(a * ld(unit[1])), a * ld(unit[2]))
    } else {
        (dv[0], dv[1], ld(dv[2]))
    };
    let velocity = [st(ld(p0) + v[0]), st(ld(p1) + v[1]), st(p2 + v[2])];
    // `0x49764`: out flag 1 set, 2 cleared.
    Target { velocity, flags: moved::NO_GROUND, heading: [0.0; 2] }
}

/// `0x497c9` to `0x49895`, `0x49cf2`: in the air the horizontal change
/// is held to `+0x50` and gravity pulls.
fn air(m: &Move, f: [f64; 3], d: [f64; 3], v: [f64; 3]) -> Target {
    let a = f[0] * d[0] - d[1] * f[1];
    let b = d[1] * f[0] + d[0] * f[1];
    let k = 1.0 - ld(m.blend);
    let x = st(ld(st(k * a)) - v[0]);
    let y = st(k * b - v[1]);
    let mut h = [x, y, 0.0];
    let len = normalize2(&mut h);
    let (dx, dy) = if cmp::gt(len, ld(m.air_acceleration)) {
        let limit = ld(m.air_acceleration);
        (st(limit * ld(h[0])), limit * ld(h[1]))
    } else {
        (x, ld(y))
    };
    let velocity = [st(ld(dx) + v[0]), st(dy + v[1]), st(v[2] - ld(GRAVITY))];
    Target { velocity, flags: m.flags & flag::SECOND, heading: [0.0; 2] }
}

/// `0x111a0` with the scale `-(v . n)` stored (`0x49a53`, `0x49a86`):
/// `v` made square to the plane normal `n`.
fn square(v: [f32; 3], n: [f64; 3]) -> [f32; 3] {
    let w = v.map(ld);
    let s = ld(st(-((w[2] * n[2] + w[1] * n[1]) + w[0] * n[0])));
    [st(s * n[0] + w[0]), st(s * n[1] + w[1]), st(s * n[2] + w[2])]
}

/// `0x4989a` to `0x49cfe`: on the ground (or climbing) the desired
/// velocity is laid on the surface, scaled by the slope, and the change
/// held to `+0x4c`.
fn walk(m: &Move, f: [f64; 3], d: [f64; 3], v: [f64; 3]) -> Target {
    let climbs = m.flags & flag::CLIMBS != 0;
    let speed = st(((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]).sqrt());
    let n = m.normal.map(ld);
    let mut heading = [0.0f32; 2];
    let mut dir = if climbs {
        // `0x498d4`: the side square to the normal and `+0x20`, the world's
        // up, or the world's forward; the way on square to both.
        let mut s = cross(m.normal, m.up);
        if normalize(&mut s) == 0.0 {
            s = cross(m.normal, UP);
            if normalize(&mut s) == 0.0 {
                s = cross(m.normal, FORWARD);
                normalize(&mut s);
            }
        }
        let mut w = cross(s, m.normal);
        normalize(&mut w);
        let (s, w) = (s.map(ld), w.map(ld));
        [st(s[0] * d[1] + w[0] * d[0]), st(s[1] * d[1] + w[1] * d[0]), st((s[2] * d[1] + w[2] * d[0]) + d[2])]
    } else {
        let x = st(f[0] * d[0] - d[1] * f[1]);
        let y = st(d[1] * f[0] + d[0] * f[1]);
        heading = [x, y];
        if cmp::gt(n[2], ld(FLAT)) {
            // `0x499c6`: onto the ground plane.
            let z = d[2] - (ld(y) * n[1] + ld(x) * n[0]) / n[2];
            [x, y, st(z)]
        } else {
            // `0x49a20`: steep or no ground: `+0x20` and the side square to it
            // and the world's up, both square to the normal.
            let mut s = cross(UP, m.up);
            normalize(&mut s);
            let u = square(m.up, n);
            let s = square(s, n);
            let (u, s) = (u.map(ld), s.map(ld));
            let z = st((u[2] * d[0] + s[2] * d[1]) + d[2]);
            [st(s[0] * d[1] + u[0] * d[0]), st(u[1] * d[0] + s[1] * d[1]), st(ld(z) * ld(STEEP))]
        }
    };
    normalize(&mut dir);
    let scaled = if climbs { ld(speed) } else { slope(m, ld(dir[2]), ld(speed)) };
    let k = scaled * (1.0 - ld(m.blend));
    let x = ld(dir[0]) * k;
    let y = st(ld(dir[1]) * k);
    let z = st(ld(dir[2]) * k);
    let dv = [st(x - v[0]), st(ld(y) - v[1]), st(ld(z) - v[2])];
    let mut unit = dv;
    let len = normalize(&mut unit);
    let mut falls = false;
    let (p0, p1, p2) = if cmp::gt(len, ld(m.acceleration)) {
        falls = !climbs && m.flags & flag::SECOND != 0;
        let a = ld(m.acceleration);
        (st(a * ld(unit[0])), st(a * ld(unit[1])), a * ld(unit[2]))
    } else {
        (dv[0], dv[1], ld(dv[2]))
    };
    // `0x49c89`: pushed into the ground plane.
    let push = ld(PUSH);
    let q0 = ld(p0) - n[0] * push;
    let q1 = ld(p1) - n[1] * push;
    let q2 = st(p2 - n[2] * push);
    let mut velocity = [st(q0 + v[0]), st(q1 + v[1]), st(ld(q2) + v[2])];
    if falls {
        velocity[2] = st(ld(velocity[2]) - ld(GRAVITY));
    }
    Target { velocity, flags: if falls { out::FALLS } else { 0 }, heading }
}

/// `0x49b3c` to `0x49bce`: the speed scaled by the slope of the way on,
/// `z`: the downhill scale below the downhill cutoff, the uphill one above
/// the uphill cutoff, a blend toward each from its falloff.
fn slope(m: &Move, z: f64, speed: f64) -> f64 {
    let [_, down_falloff, down_cutoff, down_scale, up_falloff, up_cutoff, up_scale] = m.slope.map(ld);
    if z <= down_cutoff {
        speed * down_scale
    } else if z < down_falloff {
        (((z - down_falloff) * (down_scale - 1.0)) / (down_cutoff - down_falloff) + 1.0) * speed
    } else if z >= up_cutoff {
        speed * up_scale
    } else if z > up_falloff {
        (((z - up_falloff) * (up_scale - 1.0)) / (up_cutoff - up_falloff) + 1.0) * speed
    } else {
        speed
    }
}

/// More out flags `0x49600`'s later parts leave in `+0xa0`.
pub mod moved {
    /// No ground was picked (`0x4a652`).
    pub const NO_GROUND: u16 = 0x1;
    /// The player's head probe met the structure: it cannot stand
    /// (`0x4a9b4`).
    pub const HEAD_BLOCKED: u16 = 0x4;
    /// The slide filled all its records (`0x49d9d`).
    pub const FULL: u16 = 0x8;
    /// A contact's surface has flag bit 3 (`0x4a4ac`).
    pub const TOUCHED: u16 = 0x10;
}

/// `0x172bf0`'s most records (`0x49d6b`).
pub const RECORDS: usize = 16;
/// `0x1fb658`: the ground plane of a biped on none.
pub const NO_PLANE: [f32; 4] = [0.0, 0.0, 1.0, -256.0];
/// `0x1f104c`: the squared heading under which it is none.
const HEADING: f64 = 9.999_999_051_046_87e-9;
/// `0x1f1050`: the edge walk takes a neighbour the velocity meets at
/// most this much.
const EDGE_FACING: f64 = 0.053_333_334_624_767_3;
/// `0x1f1034`, `0x1f0aac`: the velocity's least approach to the
/// neighbour the edge walk lands on, a tick's worth.
const EDGE_PUSH: f64 = -0.033_333_335_071_802_14;
const EDGE_PUSH_BACK: f64 = 0.033_333_335_071_802_14;

/// A player's standing words the out part's head probe reads
/// (`0x4a8b5`): the `bipd`'s standing height and radius (`+0x424`,
/// `+0x42c`). The caller gives none for a biped with no player
/// (`+0x1c8` -1) or a `bipd` with flag bit 3 or 4.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stand {
    pub height: f32,
    pub radius: f32,
}

/// The block's words `0x49600` writes after the target, by offset.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// `+0x80`: the ground plane (normal, then `+0x8c` its distance).
    pub plane: [f32; 4],
    /// `+0x98`, `+0x9c`: the object under the feet and the machine that
    /// lets the biped ride it, -1 for none ([`riding`]).
    pub object: u32,
    pub ride: u32,
    /// `+0xa0`: [`out`] and [`moved`].
    pub flags: u16,
    /// `+0xa4`: the ground surface, -1 for none.
    pub ground: u32,
    /// `+0xa8`: the surface the edge walk stepped onto, -1 for none.
    pub edge: u32,
    /// `+0xac`, `+0xb8`: the position and velocity the move left.
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    /// `+0xc4`: how far the move ran into the ground plane.
    pub depth: f32,
    /// `+0xc8`: how much of the move the contacts took.
    pub lost: f32,
    /// The slide's records (`0x172bf0`'s answer is their count).
    pub records: Vec<Record>,
}

/// The gather flags `0x49cfe` picks: none with block flag `0x40`, the
/// limp kinds, or the walking kinds with or without other bipeds.
fn gather_flags(flags: u16) -> u32 {
    if flags & flag::FOURTH != 0 {
        0
    } else if flags & flag::LIMP != 0 {
        0xc0a0
    } else if flags & flag::PASSES != 0 {
        0xc2a0
    } else {
        0x0020_c3a0
    }
}

/// `0x49600` whole: the target, then the collide (`0x172bf0`), edge walk,
/// ground, riding and out parts on `world`. `stand` is a player's head
/// probe.
pub fn step(m: &Move, stand: Option<Stand>, world: &mut dyn World) -> Moved {
    let t = target(m);
    // `0x49d28`: the move is the target velocity, its z raised by the rise.
    let delta = [t.velocity[0], t.velocity[1], st(ld(t.velocity[2]) + ld(m.rise))];
    let c = collide::collide(world, gather_flags(m.flags), m.position, delta, m.height, m.radius, RECORDS);
    let mut flags = t.flags;
    if c.records.len() >= RECORDS {
        flags |= moved::FULL;
    } else {
        flags &= !moved::FULL;
    }
    let mut records = c.records;
    let mut p = c.position;
    let mut v = c.velocity;
    let mut edge = u32::MAX;
    if records.is_empty() && m.ground != u32::MAX {
        if let Some(r) = edge_walk(m, world, &mut p, &mut v) {
            edge = r.feature.surface;
            records.push(r);
        }
    }
    let d = delta.map(ld);
    let (plane, ground, depth) = match pick(m, &t, &records, edge, delta) {
        Some(i) => {
            flags &= !moved::NO_GROUND;
            let r = records[i];
            let n = r.plane.map(ld);
            let depth = if r.feature.surface != u32::MAX && r.feature.surface == edge {
                0.0
            } else {
                st(-((d[1] * n[1] + d[2] * n[2]) + d[0] * n[0]))
            };
            (r.plane, r.feature.surface, depth)
        }
        None => {
            flags |= moved::NO_GROUND;
            (NO_PLANE, u32::MAX, 0.0)
        }
    };
    // `0x4a464`: a surface with flag bit 3, or an owner object not of
    // type 6.
    let touched = |r: &Record| {
        r.feature.flags & 8 != 0
            || (r.feature.owner != u32::MAX && world.object(r.feature.owner).is_some_and(|o| o.header_type != 6))
    };
    if m.flags & flag::FLYING == 0 && records.iter().any(touched) {
        flags |= moved::TOUCHED;
    }
    let (object, ride) = riding(&records, v, &*world);
    // `0x4a810`: the out words.
    let lost = {
        let a = ld(v[0]) - d[0];
        let b = ld(v[1]) - d[1];
        let c = ld(v[2]) - d[2];
        st(((c * c + b * b) + a * a).sqrt())
    };
    let mut velocity = v;
    velocity[2] = st(ld(v[2]) - ld(m.rise));
    if m.flags & flag::CROUCHING != 0 && m.flags & flag::CROUCH_ONLY != 0 {
        if let Some(s) = stand {
            if head_blocked(m, s, p, world) {
                flags |= moved::HEAD_BLOCKED;
            }
        }
    }
    Moved { plane, object, ride, flags, ground, edge, position: p, velocity, depth, lost, records }
}

/// `0x4a68a` to `0x4a810`: the riding part. The object underfoot
/// (`+0x98`) is the record owner whose velocity is furthest from the
/// biped's `v` (the collide's, before the rise), an owner of kind 1 taken
/// over any other; the ride (`+0x9c`) is the last owner of type 7 whose
/// definition lets the biped ride ([`crate::world::ObjectInfo::rides`]).
pub fn riding(records: &[Record], v: [f32; 3], world: &dyn World) -> (u32, u32) {
    let v = v.map(ld);
    let mut object = u32::MAX;
    let mut kind = 0u16;
    let mut best = 0.0f32;
    for r in records {
        let owner = r.feature.owner;
        if owner == u32::MAX {
            continue;
        }
        let Some(o) = world.object(owner) else {
            continue;
        };
        let a = ld(o.velocity[0]) - v[0];
        let b = ld(o.velocity[1]) - v[1];
        let c = ld(o.velocity[2]) - v[2];
        // `0x4a6ee`: kept in the register, compared with the stored best.
        let d2 = (c * c + b * b) + a * a;
        let take = if object == u32::MAX {
            true
        } else if kind == 1 {
            o.kind == 1 && cmp::gt(d2, ld(best))
        } else {
            o.kind == 1 || cmp::gt(d2, ld(best))
        };
        if take {
            kind = o.kind;
            best = st(d2);
            object = owner;
        }
    }
    let mut ride = u32::MAX;
    for r in records {
        let owner = r.feature.owner;
        if owner != u32::MAX && world.object(owner).is_some_and(|o| o.header_type == 7 && o.rides) {
            ride = owner;
        }
    }
    (object, ride)
}

/// `0x4a8fd` to `0x4a9b4`: a crouched player's head probe: the structure
/// about the standing pill's middle, swept from the feet up the standing
/// height less two radii.
fn head_blocked(m: &Move, s: Stand, p: [f32; 3], world: &mut dyn World) -> bool {
    let half = st(ld(s.height) * 0.5);
    let center = [p[0], p[1], st(ld(p[2]) + ld(half))];
    let flags = if m.flags & flag::LIMP != 0 { 0xc0a0 } else { 0x0020_c3a0 };
    if !world.gather_move(flags, center, half, s.radius, 0.0) {
        return false;
    }
    let reach = ld(s.height) - (ld(s.radius) + ld(s.radius));
    let up = UP.map(ld);
    let delta = [st(reach * up[0]), st(reach * up[1]), st(reach * up[2])];
    world.sweep_feature(p, delta).is_some()
}

/// `0x49dc2` to `0x4a2f2`: a grounded biped whose move met nothing walks
/// its ground surface's edges: the nearest edge to a climbable neighbour
/// (any neighbour for a climber) the velocity runs into, within two
/// radii, takes the biped onto that neighbour and leaves one record on its
/// plane.
fn edge_walk(m: &Move, world: &mut dyn World, p: &mut [f32; 3], v: &mut [f32; 3]) -> Option<Record> {
    let ring = world.surface_ring(m.ground)?;
    let g = world.surface_plane(m.ground)?.map(ld);
    let r = ld(m.radius);
    let pp = p.map(ld);
    let k = -(((pp[0] * g[0] + g[2] * pp[2]) + g[1] * pp[1]) - g[3]);
    let on: [f64; 3] = std::array::from_fn(|i| ld(st(g[i] * k + pp[i])));
    let vv = v.map(ld);
    let climbs = m.flags & flag::CLIMBS != 0;
    let mut best = f32::MAX;
    let mut found: Option<(u32, [f32; 4], f32)> = None;
    for e in &ring {
        if e.other == u32::MAX || (!climbs && e.other_flags & 4 == 0) {
            continue;
        }
        let o = e.other_plane.map(ld);
        let dot = (vv[0] * o[0] + o[1] * vv[1]) + o[2] * vv[2];
        if !(dot > 0.0) {
            continue;
        }
        let s = ((pp[0] * o[0] + o[2] * pp[2]) + o[1] * pp[1]) - o[3];
        if !(r * -0.5 < s) {
            continue;
        }
        let (a, b) = (e.v0.map(ld), e.v1.map(ld));
        let dv = [st(b[0] - a[0]), st(b[1] - a[1]), st(b[2] - a[2])].map(ld);
        let w = [on[0] - a[0], on[1] - a[1], on[2] - a[2]];
        let t = ((w[2] * dv[2] + w[1] * dv[1]) + w[0] * dv[0]) / ((dv[2] * dv[2] + dv[1] * dv[1]) + dv[0] * dv[0]);
        let t32 = ld(st(t));
        let closest = if t < 0.0 {
            e.v0
        } else if t32 > 1.0 {
            e.v1
        } else {
            [st(t32 * dv[0] + a[0]), st(t32 * dv[1] + a[1]), st(t32 * dv[2] + a[2])]
        };
        let q = [ld(closest[0]) - on[0], ld(closest[1]) - on[1], ld(closest[2]) - on[2]];
        let d2 = (q[2] * q[2] + q[1] * q[1]) + q[0] * q[0];
        if !(d2 < ld(best)) {
            continue;
        }
        best = st(d2);
        found = Some((e.other, e.other_plane, st(dot)));
    }
    let (other, plane, dot) = found?;
    let two = r + r;
    if ld(best) > two * two || ld(dot) > EDGE_FACING {
        return None;
    }
    let o = plane.map(ld);
    let s = ((o[0] * pp[0] + o[2] * pp[2]) + o[1] * pp[1]) - (o[3] + r);
    if r * 0.5 < s.abs() {
        return None;
    }
    let vn = (o[0] * vv[0] + o[1] * vv[1]) + o[2] * vv[2];
    let k = -ld(st(s));
    *p = std::array::from_fn(|i| st(o[i] * k + pp[i]));
    if vn > EDGE_PUSH {
        let k = -(vn + EDGE_PUSH_BACK);
        *v = std::array::from_fn(|i| st(o[i] * k + vv[i]));
    }
    let np = p.map(ld);
    Some(Record {
        t: 0.0,
        point: std::array::from_fn(|i| st(o[i] * -r + np[i])),
        plane,
        feature: Feature { owner: u32::MAX, surface: other, flags: 0, breakable: 0, material: 0xffff },
    })
}

/// `0x4a2f7` to `0x4a646`: the ground among the records, or none: a
/// climbable surface the heading does not face away from (the one the
/// target velocity runs into most), else the most upward, within the
/// slope limit, and for an actor's biped early in a fall only near.
fn pick(m: &Move, t: &Target, records: &[Record], edge: u32, delta: [f32; 3]) -> Option<usize> {
    if m.flags & flag::FLYING != 0 || records.is_empty() {
        return None;
    }
    let [mut x, mut y] = t.heading;
    let l = ld(y) * ld(y) + ld(x) * ld(x);
    if l > HEADING {
        let inv = 1.0 / l.sqrt();
        x = st(ld(x) * inv);
        y = st(inv * ld(y));
    }
    let limp = m.flags & flag::LIMP != 0;
    let climbs = m.flags & flag::CLIMBS != 0;
    let (mut best, mut best_cl, mut best_bl) = (None::<usize>, false, false);
    let (mut best_nz, mut best_v) = (-f32::MAX, -f32::MAX);
    let tv = t.velocity.map(ld);
    for (i, r) in records.iter().enumerate() {
        let n = r.plane.map(ld);
        let cl = !limp && (climbs || r.feature.flags & 4 != 0);
        let bl = edge != u32::MAX && best.is_some_and(|b| records[b].feature.surface == edge);
        let v = st(-((n[1] * tv[1] + n[0] * tv[0]) + tv[2] * n[2]));
        let take = if !cl {
            !best_cl && n[2] > ld(best_nz)
        } else if !climbs && (ld(y) * n[1] + ld(x) * n[0]) > 0.5 {
            false
        } else {
            !best_cl || bl || (!best_bl && ld(v) > ld(best_v))
        };
        if take {
            best = Some(i);
            best_cl = cl;
            best_bl = bl;
            best_nz = r.plane[2];
            best_v = v;
        }
    }
    let i = best?;
    if best_cl || best_bl {
        return Some(i);
    }
    if !(ld(best_nz) >= ld(m.slope[0])) {
        return None;
    }
    if m.flags & flag::AIRBORNE == 0 || !(ld(m.ledge[0]) < f64::from(f32::MAX)) {
        return Some(i);
    }
    // `0x4a579`: an actor's biped early in a fall takes a ground only near.
    let n = records[i].plane.map(ld);
    let d = delta.map(ld);
    let dist = ld(st(-((n[1] * d[1] + n[2] * d[2]) + n[0] * d[0])));
    let q = [n[0] * dist + d[0], n[1] * dist + d[1], n[2] * dist + d[2]];
    let l0 = ld(m.ledge[0]);
    if !(l0 * l0 < (q[2] * q[2] + q[1] * q[1]) + q[0] * q[0]) {
        return Some(i);
    }
    let len = ((d[0] * d[0] + d[1] * d[1]) + d[2] * d[2]).sqrt();
    if dist / len < ld(m.ledge[1]) { None } else { Some(i) }
}
