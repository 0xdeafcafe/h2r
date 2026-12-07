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
//! The target is ported. The collide, ground, riding and out parts are
//! the named gap [`MOVE`]: they need `0x172bf0` and the ground surface's
//! edges, which [`crate::world::World`] does not answer yet.
//!
//! Flying bipeds (block flag `0x10`) take `0x47e60` and their own target:
//! the named gap [`FLYING_MOVE`].

use super::orient::{FORWARD, UP};
use super::vector::{cross, normalize, normalize2};
use crate::physics::{GRAVITY, cmp, ld, st};

/// `0x49cfe` on: the collide, ground, riding and out parts.
pub const MOVE: &str = "the Halo 1 biped move after the target (0x49cfe to 0x4a9bb: 0x172bf0, 0x170c10, the ground edges) is not ported (docs/games/h1/physics.md, slice 14)";
/// `0x4964c` to `0x4977a`: a flying biped's target.
pub const FLYING_MOVE: &str = "a flying Halo 1 biped's move (0x49600's 0x10 branch, 0x47e60) is not ported (docs/games/h1/physics.md, slice 14)";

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
pub fn target(m: &Move) -> Result<Target, &'static str> {
    let (f, d, v) = (m.forward.map(ld), m.desired.map(ld), m.velocity.map(ld));
    if m.flags & flag::FLYING != 0 {
        return Err(FLYING_MOVE);
    }
    if m.flags & flag::SET != 0 {
        // `0x49783`: the desired velocity's x and y turned by forward, its z.
        let x = st(f[0] * d[0] - d[1] * f[1]);
        let y = st(d[1] * f[0] + d[0] * f[1]);
        return Ok(Target { velocity: [x, y, m.desired[2]], flags: 0, heading: [x, y] });
    }
    if m.flags & flag::AIRBORNE != 0 {
        return Ok(air(m, f, d, v));
    }
    Ok(walk(m, f, d, v))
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
