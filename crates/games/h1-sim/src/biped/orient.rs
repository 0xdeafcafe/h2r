//! `0x478d0` (**E**, the handle in `eax`): a biped's forward and up for
//! the tick, by its kind. `0x4c980` calls it first for a biped with no
//! parent; the flying branch of `0x48090` calls it again.
//!
//! | Biped | Branch | Forward and up |
//! |---|---|---|
//! | flying, not limp | `0x4791a` | up square to forward and the world's up, turned about forward by the bank angle `+0x468` |
//! | climbing, not limp | `0x47a61` | up turned toward the surface normal `+0x46c` by at most 10 degrees a tick, forward square to it |
//! | limp, not airborne | `0x47d35` | both turned so up meets the surface normal |
//! | otherwise | `0x47e09` | forward flattened, up the world's |

use sim_core::det::{St, X87};

use super::vector::{TINY, cross, normalize};
use super::{Biped, Definition, definition_flag, flag};
use crate::physics::single::rotate;
use crate::physics::{cmp, ld, st};

/// The x87 control word of the tick ([`crate::physics`]).
const CONTROL: u16 = 0x027f;
/// `0x206f94`, `0x206f98`, `0x206f9c`: the world's forward, left and up.
pub const FORWARD: [f32; 3] = [1.0, 0.0, 0.0];
pub const LEFT: [f32; 3] = [0.0, 1.0, 0.0];
pub const UP: [f32; 3] = [0.0, 0.0, 1.0];
/// `0x1f0d68`, a double: the most a climbing biped's up turns in a tick
/// (10 degrees). Its low 29 bits are zero, so it is this `f32` widened.
pub const CLIMB_TURN: f32 = f32::from_bits(0x3e32_b8c2);

/// `0x478d0` on `b`.
pub fn orient(b: &mut Biped, def: &Definition) {
    let limp = b.frame.limp;
    if def.flags & definition_flag::FLYING != 0 && !limp {
        flying(b);
    } else if def.flags & definition_flag::CLIMBS != 0 && !limp {
        climbing(b);
    } else if limp && b.state.flags & flag::AIRBORNE == 0 {
        settle(b);
    } else {
        upright(b);
    }
}

/// `0x47e09`: forward's z cleared and forward normalised (the world's
/// forward when it has no length), up the world's.
pub fn upright(b: &mut Biped) {
    let f = &mut b.frame.forward;
    f[2] = 0.0;
    if normalize(f) == 0.0 {
        *f = FORWARD;
    }
    b.frame.up = UP;
}

/// `0x4791a` to `0x47a49`.
fn flying(b: &mut Biped) {
    let x = X87::new(CONTROL);
    let (f, g) = (b.frame.forward.map(ld), UP.map(ld));
    // The left vector, forward x the world's up, stored.
    let mut left = [st(f[1] * g[2] - f[2] * g[1]), st(f[2] * g[0] - f[0] * g[2]), st(f[0] * g[1] - g[0] * f[1])];
    let l = left.map(ld);
    let mut up = [st(l[1] * f[2] - l[2] * f[1]), st(l[2] * f[0] - l[0] * f[2]), st(l[0] * f[1] - l[1] * f[0])];
    if normalize(&mut up) == 0.0 {
        up = FORWARD;
        left = LEFT;
    }
    // `0x479d8`: the cosine stays in a register, the sine is stored.
    let bank = x.load32(b.state.bank.to_bits());
    let cos = x.cos(bank);
    let sin = st32(&x, x.sin(bank));
    let up = up.map(|u| st32(&x, x.mul(x.load32(u.to_bits()), cos)));
    normalize(&mut left);
    for i in 0..3 {
        b.frame.up[i] = st(ld(left[i]) * ld(sin) + ld(up[i]));
    }
}

fn st32(x: &X87, v: St) -> f32 {
    f32::from_bits(x.store32(v))
}

/// `(n x v)` as the routines inline it into three registers: each
/// component `n[j] v[k] - n[k] v[j]` with the products in the order the
/// code loads them, then `n x (that)` stored. Both climbing passes use it
/// (`0x47bdb`, `0x47c5c`), the first with the operands swapped.
fn square_to(n: [f64; 3], abc: [f64; 3]) -> [f32; 3] {
    let [a, b, c] = abc;
    [st(n[1] * c - b * n[2]), st(n[2] * a - c * n[0]), st(b * n[0] - n[1] * a)]
}

/// `0x47a61` to `0x47d1f`.
fn climbing(b: &mut Biped) {
    let u = b.frame.up;
    let normal = if b.state.ground == u32::MAX { u } else { toward(b.frame.up, b.state.normal, b.frame.forward) };
    let n = normal.map(ld);
    let f = b.frame.forward.map(ld);
    // `0x47bdb`: forward made square to the new up.
    let abc = [n[2] * f[1] - n[1] * f[2], n[0] * f[2] - n[2] * f[0], n[1] * f[0] - n[0] * f[1]];
    let mut forward = square_to(n, abc);
    let (up, forward) = if normalize(&mut forward) != 0.0 {
        (normal, forward)
    } else {
        // `0x47c5c`: from the old up instead.
        let o = u.map(ld);
        let abc = [n[1] * o[2] - n[2] * o[1], n[2] * o[0] - n[0] * o[2], n[0] * o[1] - n[1] * o[0]];
        let mut forward = square_to(n, abc);
        if normalize(&mut forward) != 0.0 { (normal, forward) } else { (UP, FORWARD) }
    };
    b.frame.up = up;
    b.frame.forward = forward;
}

/// `0x47a81` to `0x47bd7`: `up` turned toward `normal` by at most
/// [`CLIMB_TURN`]; `normal` itself when the turn would pass it.
fn toward(up: [f32; 3], normal: [f32; 3], forward: [f32; 3]) -> [f32; 3] {
    let (u, n) = (up.map(ld), normal.map(ld));
    let mut axis = [st(n[2] * u[1] - n[1] * u[2]), st(n[0] * u[2] - n[2] * u[0]), st(n[1] * u[0] - n[0] * u[1])];
    if normalize(&mut axis) == 0.0 {
        // Parallel: the same way is the normal, the opposite way turns
        // about forward.
        let d = (n[2] * u[2] + n[1] * u[1]) + n[0] * u[0];
        if cmp::gt(d, 0.0) {
            return normal;
        }
        axis = forward;
    }
    let x = X87::new(CONTROL);
    let angle = x.load32(CLIMB_TURN.to_bits());
    let cos = st32(&x, x.cos(angle));
    let sin = st32(&x, x.sin(angle));
    let v = rotate(up, axis, sin, cos);
    let (vv, c) = (v.map(ld), axis.map(ld));
    let p = vv[1] * n[2] - vv[2] * n[1];
    let q = vv[2] * n[0] - n[2] * vv[0];
    let r = n[1] * vv[0] - vv[1] * n[0];
    let s = (c[2] * r + q * c[1]) + p * c[0];
    if cmp::gt(s, 0.0) { v } else { normal }
}

/// `0x47d35` to `0x47e08`: a limp biped on the ground turns up onto the
/// surface normal, and forward with it.
fn settle(b: &mut Biped) {
    let (u, n) = (b.frame.up.map(ld), b.state.normal.map(ld));
    let d = (n[2] * u[2] + n[1] * u[1]) + n[0] * u[0];
    let d32 = st(d);
    // `0x47d61`: already there.
    if cmp::lt((d - 1.0).abs(), TINY) {
        return;
    }
    let x = X87::new(CONTROL);
    let angle = x.acos(x.load32(d32.to_bits()));
    let angle32 = x.store32(angle);
    if x.compare(angle, x.load32(0), false) == Some(std::cmp::Ordering::Equal) {
        return;
    }
    let mut axis = cross(b.frame.up, b.state.normal);
    if normalize(&mut axis) == 0.0 {
        return;
    }
    let a = x.load32(angle32);
    let cos = st32(&x, x.cos(a));
    let sin = st32(&x, x.sin(a));
    b.frame.up = rotate(b.frame.up, axis, sin, cos);
    b.frame.forward = rotate(b.frame.forward, axis, sin, cos);
    normalize(&mut b.frame.up);
    normalize(&mut b.frame.forward);
}
