//! The routines Halo 1's flying type controls share (the plane `0x38ac0`
//! and the fighter's two branches `0x37760` and `0x37ab0`,
//! docs/games/h1/physics.md, "Vehicle step"; slice 12), each ported from
//! the executable (**E**):
//!
//! | Here | Halo 1 | What |
//! |---|---|---|
//! | [`level`], [`level_from_up`] | inline in each control | the world's up made square to the driver's facing and normalised (`0x11120`); `(1, 0, 0)` when it has no length |
//! | [`turn_about`] | `0xb2780` | a vector turned about an axis square to it by the angle whose sine and cosine are given |
//! | [`pitch`] | `0xb26f0` | two square vectors turned together in their plane |
//! | [`frame`] | `0xb68b0` | scale 1, forward, left `up x forward`, up, no position |
//! | [`inverse`] | `0xb6210` | a scale-1 frame's rotation transposed |
//! | [`quaternion`] | `0xb6620` (a frame's rotation), `0xb6350` (a 3x3) | the rotation's quaternion |
//! | [`axis_angle`] | `0xb42c0` | the quaternion's unit axis and angle, within pi |
//! | [`chase`] | `0x35fb0` | the change toward a target velocity, held to a rate between two |
//!
//! Chains run at the executable's 53-bit precision: `f64` between a load
//! and a store, [`st`] where the routine stores a dword; `fsin`, `fcos`
//! and `fpatan` on `sim-core`'s x87 model (`crate::physics`,
//! "Arithmetic").

use sim_core::det::{St, X87};

use super::CONTROL;
use crate::biped::vector::normalize;
use crate::physics::matrix::Matrix;
use crate::physics::{GRAVITY, ld, st};

/// `0x1f0a78`.
const ONE: f32 = 1.0;
/// `0x1f0aa0`.
const HALF: f32 = 0.5;
/// `0x1f0b28`, `0x1f0b24`: pi and two pi, as `f32`.
const PI: f32 = f32::from_bits(0x4049_0fdb);
const TWO_PI: f32 = f32::from_bits(0x40c9_0fdb);
/// `[0x206f9c]` (`0x1eaebc`): the world's up.
pub const WORLD_UP: [f32; 3] = [0.0, 0.0, 1.0];
/// `[0x206f94]` (`0x1eaea4`): the world's forward, the level vector of a
/// driver facing straight up or down.
pub const WORLD_FORWARD: [f32; 3] = [1.0, 0.0, 0.0];
/// `[0x206fb4]` (`0x1eaf08`): the identity quaternion the fighter's
/// powered inputs take.
pub const IDENTITY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
/// `0x207100` and `0x207108` (each `i16[3]`): the next axis after one.
const NEXT: [usize; 3] = [1, 2, 0];
/// `0x1f0b08`: the least dot of the change and the target that lets the
/// chase take the acceleration (`0x35ff2`).
const CHASE_ALONG: f32 = f32::from_bits(0x38d1_b717);

/// The x87 the trigonometry runs on.
pub(super) fn x87() -> X87 {
    X87::new(CONTROL)
}

/// A dword onto the model's stack.
pub(super) fn load(x: &X87, v: f32) -> St {
    x.load32(v.to_bits())
}

/// `fcos` and `fsin` of one register, each stored (the routines' `fld st;
/// fcos; fstp; fsin; fstp`): the sine, the cosine.
pub(super) fn sin_cos(x: &X87, a: St) -> (f32, f32) {
    let c = f32::from_bits(x.store32(x.cos(a)));
    let s = f32::from_bits(x.store32(x.sin(a)));
    (s, c)
}

/// The fallback when the level vector has no length (`fcomp` of
/// `0x11120`'s answer against 0, `test ah,44h; jp`).
fn normalized_or_forward(mut v: [f32; 3]) -> [f32; 3] {
    if normalize(&mut v) == 0.0 { WORLD_FORWARD } else { v }
}

/// `0x38c1d..0x38c6d` (the plane) and `0x377d6..0x3784c` (the fighter of a
/// positive radius): `(-(fx fz), -(fy fz), 1 - fz fz)`, normalised, or the
/// world's forward.
pub fn level(facing: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = facing.map(ld);
    normalized_or_forward([st(-(x * z)), st(-(y * z)), st(ld(ONE) - z * z)])
}

/// `0x37bed..0x37c4f` (the fighter of a staged `phys`): the world's up
/// plus the facing times `-fz`, each component one chain, normalised, or
/// the world's forward.
pub fn level_from_up(facing: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = facing.map(ld);
    let k = -z;
    let u = WORLD_UP.map(ld);
    normalized_or_forward([st(x * k + u[0]), st(y * k + u[1]), st(k * z + u[2])])
}

/// `0xb2780` (`eax` `v`, `ecx` `axis`, then the sine and the cosine): `v`
/// turned about `axis` as `cos v + sin (axis x v)`, with no part along the
/// axis (the callers' `v` is square to it). The cross product's x and y
/// stay on the stack, its z is stored.
pub fn turn_about(v: &mut [f32; 3], axis: [f32; 3], sin: f32, cos: f32) {
    let (a, b) = (axis.map(ld), v.map(ld));
    let (s, c) = (ld(sin), ld(cos));
    let cx = a[1] * b[2] - b[1] * a[2];
    let cy = b[0] * a[2] - a[0] * b[2];
    let cz = st(b[1] * a[0] - b[0] * a[1]);
    *v = [st(c * b[0] + cx * s), st(c * b[1] + cy * s), st(ld(cz) * s + c * b[2])];
}

/// `0xb26f0` (`eax` `a`, `ecx` `b`, then the sine and the cosine): the two
/// turned together, `b` to `cos b + sin a` and `a` to `cos a - sin b`
/// (the old `b`, negated on the stack; its z stored).
pub fn pitch(a: &mut [f32; 3], b: &mut [f32; 3], sin: f32, cos: f32) {
    let (s, c) = (ld(sin), ld(cos));
    let (oa, ob) = (a.map(ld), b.map(ld));
    let nb = [-ob[0], -ob[1], ld(st(-ob[2]))];
    *b = std::array::from_fn(|i| st(c * ob[i] + s * oa[i]));
    *a = std::array::from_fn(|i| st(c * oa[i] + nb[i] * s));
}

/// `0xb68b0` (`edx` forward, `eax` up, `ecx` the matrix): scale 1, the
/// forward, the left `up x forward` (one rounding a component), the up,
/// and a zero position.
pub fn frame(forward: [f32; 3], up: [f32; 3]) -> Matrix {
    let (f, u) = (forward.map(ld), up.map(ld));
    let left = [st(f[2] * u[1] - u[2] * f[1]), st(u[2] * f[0] - f[2] * u[0]), st(f[1] * u[0] - f[0] * u[1])];
    Matrix {
        scale: 1.0,
        rotation: [forward[0], forward[1], forward[2], left[0], left[1], left[2], up[0], up[1], up[2]],
        position: [0.0; 3],
    }
}

/// `0xb6210` for a frame whose scale word is exactly 1.0 (every frame
/// [`frame`] builds): the rotation transposed, scale 1. The routine's
/// position (the old one turned back and negated) is zero for a frame of
/// zero position and is never read after: [`quaternion`] reads the
/// rotation only. A zero scale (`0xb62d7`) is not reached.
pub fn inverse(m: &Matrix) -> Matrix {
    let r = m.rotation;
    Matrix { scale: 1.0, rotation: [r[0], r[3], r[6], r[1], r[4], r[7], r[2], r[5], r[8]], position: [0.0; 3] }
}

/// `0xb6620` (a matrix's rotation, its words from `+0x04`) and `0xb6350`
/// (a 3x3, from `+0x00`): the quaternion `(x, y, z, w)` of the rotation
/// `r`, rows forward, left, up. A positive trace takes its square root;
/// otherwise the largest diagonal word's (ordered `>`, first wins) with
/// the next two axes from `NEXT`.
pub fn quaternion(r: &[f32; 9]) -> [f32; 4] {
    let r64 = r.map(ld);
    let trace = (r64[0] + r64[4]) + r64[8];
    if trace > 0.0 {
        let s = (trace + ld(ONE)).sqrt();
        let w = st(ld(HALF) * s);
        let k = ld(HALF) / s;
        return [st((r64[7] - r64[5]) * k), st((r64[2] - r64[6]) * k), st((r64[3] - r64[1]) * k), w];
    }
    let mut i = 0;
    if r64[4] > r64[0] {
        i = 1;
    }
    if r64[8] > r64[4 * i] {
        i = 2;
    }
    let j = NEXT[i];
    let k = NEXT[j];
    let s = ((r64[4 * i] - (r64[4 * k] + r64[4 * j])) + ld(ONE)).sqrt();
    let mut q = [0f32; 4];
    q[i] = st(ld(HALF) * s);
    // `test ah,44h; jnp`: a zero root is not divided by.
    let f = if s == 0.0 { s } else { ld(HALF) / s };
    q[j] = st((r64[3 * i + j] + r64[3 * j + i]) * f);
    q[k] = st((r64[3 * i + k] + r64[3 * k + i]) * f);
    q[3] = st((r64[3 * k + j] - r64[3 * j + k]) * f);
    q
}

/// `0xb42c0` (`eax` the quaternion, `esi` the axis, `edi` the angle): the
/// axis is the quaternion's vector normalised (`0x11120`, left as it is
/// and of length 0 when shorter than 1e-4), the angle twice `fpatan` of
/// that length over `w`, stored. Past pi the axis is negated and the
/// angle is two pi less the stored angle.
pub fn axis_angle(q: [f32; 4]) -> ([f32; 3], f32) {
    let x = x87();
    let mut axis = [q[0], q[1], q[2]];
    let [a, b, c] = axis.map(|v| load(&x, v));
    // The same chain as `normalize`'s, held on the model for `fpatan`; a
    // length under 1e-4 is answered as the 0.0 `0x1f0a68` loads.
    let length = x.sqrt(x.add(x.add(x.mul(a, a), x.mul(b, b)), x.mul(c, c)));
    let length = if normalize(&mut axis) == 0.0 { x.int(0) } else { length };
    let half = x.patan(length, load(&x, q[3]));
    let angle = x.add(half, half);
    let stored = f32::from_bits(x.store32(angle));
    if x.compare(angle, load(&x, PI), false) == Some(std::cmp::Ordering::Greater) {
        let negated = axis.map(|v| st(-ld(v)));
        return (negated, st(ld(TWO_PI) - ld(stored)));
    }
    (axis, stored)
}

/// `0x35fb0` (`eax` the velocity, `ecx` the target, `esi` the change,
/// then two rates; `ret 8`): the change from `velocity` to `target` with a
/// tick of gravity added back to its z, held (`0x119f0`) to a length
/// between `slow` and `fast` by the square of the cosine between the
/// change and the target: `fast` straight toward it, `slow` square to it,
/// and `slow` when the change runs against the target (a dot of at most
/// 1e-4).
pub fn chase(velocity: [f32; 3], target: [f32; 3], fast: f32, slow: f32) -> [f32; 3] {
    let (v, t) = (velocity.map(ld), target.map(ld));
    let mut out = [st(t[0] - v[0]), st(t[1] - v[1]), st((t[2] - v[2]) + ld(GRAVITY))];
    let o = out.map(ld);
    let along = (t[0] * o[0] + o[2] * t[2]) + t[1] * o[1];
    let most = if along > ld(CHASE_ALONG) {
        let d = ld(st(along));
        let change = (o[2] * o[2] + o[0] * o[0]) + o[1] * o[1];
        let aim = (t[2] * t[2] + t[1] * t[1]) + t[0] * t[0];
        let cos2 = ((d * d) / change) / aim;
        st(cos2 * (ld(fast) - ld(slow)) + ld(slow))
    } else {
        slow
    };
    super::hover::limit(&mut out, most);
    out
}

#[cfg(test)]
mod tests;
