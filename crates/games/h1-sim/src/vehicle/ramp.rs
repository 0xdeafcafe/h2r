//! The routines the head of `0x39450` moves the vehicle's speed, slide and
//! turn with (**E**): `0x80e10` (toward a target by acceleration), its
//! step `0x80c10`, and `0x80e80` (toward a target by a fixed step) with
//! `0x80bb0` (the direction) and `0x80d00` (the clamped step).
//!
//! Each chain runs in `f64` in the executable's order and is rounded to
//! `f32` where it stores a dword ([`super::super::physics`], "Arithmetic").
//! A compare keeps the branch the executable's flags give an unordered
//! operand.

use crate::physics::{ld, st};

/// `0x1f0aa0`: half, `0x80bb0`'s wrap test.
const HALF: f64 = 0.5;

/// Four words a ramp reads: the largest and smallest value (`+0`, `+4`),
/// the acceleration (`+8`) and the deceleration (`+0xc`), as the vehicle
/// definition lays them out (`vehi +0x2f8`, `+0x330`; `+0x308` has the
/// first two only).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Words {
    pub max: f32,
    pub min: f32,
    pub acceleration: f32,
    pub deceleration: f32,
}

/// `fcomp` then `test ah,1`: C0, set for `a < b` or unordered.
fn c0(a: f64, b: f64) -> bool {
    !(a >= b)
}

/// `0x80c10` (`ecx` the value, `edx` the words; stack `a`; `ret 4`): one
/// tick of acceleration `a`, a signed fraction of the words' rates. A
/// positive `a` raises the value: by the deceleration while it is below
/// minus the deceleration, blended toward the acceleration between that
/// and 0, by the acceleration above 0; at most `|a| * max`. A negative `a`
/// lowers it the same way, at least `-(|a| * min)`. Zero (or a NaN) leaves
/// it.
pub fn accelerate(v: &mut f32, w: &Words, a: f32) {
    let abs = ld(a).abs();
    let up = st(abs * ld(w.acceleration));
    let down = st(abs * ld(w.deceleration));
    let x = ld(*v);
    if ld(a) > 0.0 {
        // `0x80c3c`: `-down` against the value.
        let r = if c0(-ld(down), x) {
            if c0(x, 0.0) { (x / ld(down) + 1.0) * ld(up) } else { ld(up) + x }
        } else {
            ld(down) + x
        };
        *v = st(r);
        // `0x80c7c`: `fcom` then `test ah,5; jnp`: the limit when it is below.
        let limit = abs * ld(w.max);
        if limit < ld(*v) {
            *v = st(limit);
        }
    } else if ld(a) < 0.0 {
        // `0x80ca4`: the value against `down`.
        let r = if c0(x, ld(down)) {
            // `test ah,41h; jp`: above 0 or unordered.
            if !(x <= 0.0) { (x / ld(down) - 1.0) * ld(up) } else { x - ld(up) }
        } else {
            x - ld(down)
        };
        *v = st(r);
        // `0x80cde`: `test ah,41h; je`: the limit when it is above.
        let limit = -(abs * ld(w.min));
        if limit > ld(*v) {
            *v = st(limit);
        }
    }
}

/// `0x80e10` (`ecx` the value, `edx` the words; stack target, rate;
/// `ret 8`): the value accelerated toward `target` at `rate`
/// ([`accelerate`]), and set to it when it reaches or passes it. Answers
/// whether it is there (`al`).
pub fn toward(v: &mut f32, w: &Words, target: f32, rate: f32) -> bool {
    if !(ld(*v) > ld(target)) {
        // `0x80e48`: equal or unordered is there already.
        if !(ld(*v) < ld(target)) {
            return true;
        }
        accelerate(v, w, rate);
        if c0(ld(*v), ld(target)) {
            return false;
        }
    } else {
        accelerate(v, w, -rate);
        // `test ah,41h; jp`: still above, or unordered.
        if !(ld(*v) <= ld(target)) {
            return false;
        }
    }
    *v = target;
    true
}

/// `0x80bb0` (`ecx` the words; stack value, wrap, target; `ret 0xc`): the
/// way from `v` to `target`, 1 or -1, or their difference when it is 0.
/// With `wrap`, a difference more than half the range goes the other way.
fn direction(w: &Words, v: f32, wrap: bool, target: f32) -> f64 {
    let mut d = ld(target) - ld(v);
    if d == 0.0 {
        return d;
    }
    if wrap && (ld(w.max) - ld(w.min)) * HALF < d.abs() {
        d = -d;
    }
    if d > 0.0 { 1.0 } else { -1.0 }
}

/// `0x80d00` (`ecx` the words, `edx` the value, `bl` wrap; stack the step;
/// `ret 4`): the value moved by `step`, clamped to the words' range, or
/// wrapped around it.
fn advance(w: &Words, v: &mut f32, wrap: bool, step: f32) {
    let t = st(ld(step) + ld(*v));
    *v = t;
    if ld(t) < ld(w.min) {
        *v = if wrap { st((ld(w.max) - ld(w.min)) + ld(t)) } else { w.min };
        return;
    }
    if ld(t) > ld(w.max) {
        *v = if wrap { st(ld(t) - (ld(w.max) - ld(w.min))) } else { w.max };
    }
}

/// `0x80e80` (`edx` the value, `esi` the words; stack wrap, target, rate;
/// `ret 0xc`): the value moved toward `target` by `rate` a tick, set to it
/// when it gets there or passes it. Answers whether it is there.
pub fn step_toward(v: &mut f32, w: &Words, wrap: bool, target: f32, rate: f32) -> bool {
    let sign = st(direction(w, *v, wrap, target));
    if ld(sign) == 0.0 {
        *v = target;
        return true;
    }
    advance(w, v, wrap, st(ld(sign) * ld(rate)));
    let again = direction(w, *v, wrap, target);
    // `0x80ece`: `test ah,44h; jp`: the direction changed.
    if again != ld(sign) {
        *v = target;
        return true;
    }
    false
}
