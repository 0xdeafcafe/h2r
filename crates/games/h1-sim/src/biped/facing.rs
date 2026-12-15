//! `0x48090` (**E**, stack: the handle, the requests): a biped's forward
//! turned toward its desired facing `+0x1d4`. `0x4c980` calls it for a
//! biped that is not limp.
//!
//! The animation state byte `+0x257` at 0 turns nothing. Otherwise the
//! wanted direction is the desired facing flattened (square to up for a
//! biped that climbs), and the sine and cosine of the angle from it to
//! forward pick what happens:
//!
//! | Case | What `0x48090` does |
//! |---|---|
//! | turn mode `+0x42a` 1, or `bipd` flag bit 0 | forward turns by the moving turning speed `bipd +0x2f0` (a tick's share), and snaps to the wanted direction when it passes it |
//! | turn mode 0, the cosine under the stationary threshold `bipd +0x4c8` (0.99 with control flag bit 5) | the request byte is 3 (the wanted direction is clockwise) or 2, for the animation; forward does not move |
//! | otherwise | nothing |
//!
//! The request is held back by animation state 5, unit flag bit 14,
//! control flag bit 8 and the `bipd`'s unit flag bit 20; the turn by
//! control flag bit 8. A wanted direction almost behind forward (cosine
//! under -0.9) takes its side from the animation turn byte (3 one way, 2
//! the other).
//!
//! A flying biped that is not limp takes the head of the routine
//! (`0x480e0` to `0x483cf`, [`flying`]) instead:
//!
//! | Step | What it does |
//! |---|---|
//! | the target `0x480e0` | forward when the biped is all but still and already faces its desired facing past the stationary threshold; otherwise the desired facing, its z raised by the pitch ratio `bipd +0x330` times the throttle's z and normalised |
//! | the bank `0x4823d` | the side the desired facing lies on (`(up x forward) . d`), times 10/3 and the throttle's x, less its y, at most 1.5, times the bank angle `bipd +0x324`: the bank `+0x468` eases to it over the apply `+0x328` and decay `+0x32c` times |
//! | the turn `0x4832c` | `0x3d320` ([`steer`]): forward and the angular velocity `+0x3c` turned toward the target within a tick's share of the angular velocity and acceleration maxima `bipd +0x344`, `+0x348`; no acceleration takes the target at once |
//!
//! It ends with `0x478d0` ([`super::orient::orient`]).

use std::cmp::Ordering::{Greater, Less};

use sim_core::det::{St, X87};

use super::vector::{cross, normalize, normalize2, square};
use super::{Biped, Definition, Requests, definition_flag, orient};
use crate::physics::single::rotate;
use crate::physics::{cmp, ld, st};

const CONTROL: u16 = 0x027f;
/// `0x1f0aac`: a tick's seconds.
const TICK: f32 = f32::from_bits(0x3d08_8889);
/// `0x1f0d70`: the cosine below which the wanted direction is behind.
const BEHIND: f32 = -0.9;
/// `0x1f0d74`: the stationary threshold's cosine under control flag bit 5.
const PRECISE: f32 = 0.99;

/// `0x1f0d54`, `0x1f0d7c`, `0x1f0d78`: the squared speed, angular speed
/// and throttle under which a flying biped is still.
const STILL_SPEED: f32 = f32::from_bits(0x3991_a2b4);
const STILL_SPIN: f32 = f32::from_bits(0x35b5_b61c);
const STILL_THROTTLE: f32 = f32::from_bits(0x3c23_d70b);
/// `0x1f0d40`: the desired facing's side to the bank's share (10/3).
const BANK_GAIN: f32 = f32::from_bits(0x4055_5555);
/// `0x1f0bd8`: the bank's share at most.
const BANK_MOST: f32 = 1.5;
/// `0x1f0aa8`: ticks a second.
const TICKS: f32 = 30.0;
/// `0x1f0c18`: a tick's seconds squared (1/900).
const TICK_SQUARED: f32 = f32::from_bits(0x3a91_a2b4);
/// The yaw and pitch limits `0x48090` hands `0x3d320` (`0x4832c`): a
/// whole turn of yaw, pitch to straight up and straight down.
pub const LIMITS: [f32; 4] = [
    f32::from_bits(0xc049_0fdb),
    f32::from_bits(0x4049_0fdb),
    f32::from_bits(0xbfc9_0fdb),
    f32::from_bits(0x3fc9_0fdb),
];
/// `0x1f0b20`, `0x1f0b28`, `0x1f0b24`: -pi, pi and 2 pi.
const NEG_PI: f32 = f32::from_bits(0xc049_0fdb);
const PI: f32 = f32::from_bits(0x4049_0fdb);
const TAU: f32 = f32::from_bits(0x40c9_0fdb);
/// `0x1f0c24`: a yaw span within this of a whole turn wraps.
const WRAP_SLACK: f32 = f32::from_bits(0xb8d1_b717);
/// `0x1f0b48`, a double (the `f32` 0.001 widened): an error and rate
/// both under it are settled (`0x3c230`).
const SETTLED: f64 = f64::from_bits(0x3f50_624d_e000_0000);

/// `0x48090` on `b`, writing the turn request to `requests[0]`.
pub fn facing(b: &mut Biped, def: &Definition, requests: &mut Requests) {
    if def.flags & definition_flag::FLYING != 0 && !b.frame.limp {
        flying(b, def);
    } else {
        ground(b, def, requests);
    }
}

/// `0x480e0` to `0x483cf`: a flying biped's target, bank and turn, then
/// `0x478d0`.
pub fn flying(b: &mut Biped, def: &Definition) {
    let f = &b.frame;
    // `0x480e0`: all but still, and facing the desired facing already.
    let mut target = None;
    if cmp::lt(square(f.velocity), ld(STILL_SPEED))
        && cmp::lt(square(f.angular), ld(STILL_SPIN))
        && cmp::lt(square(f.throttle), ld(STILL_THROTTLE))
    {
        let threshold = if f.control_flags & (1 << 5) != 0 { PRECISE } else { def.stationary_turning };
        let (d, w) = (f.desired_facing.map(ld), f.forward.map(ld));
        if cmp::gt((d[2] * w[2] + d[1] * w[1]) + d[0] * w[0], ld(threshold)) {
            target = Some(f.forward);
        }
    }
    // `0x481cc`: the desired facing, pitched by the throttle's z.
    let target = target.unwrap_or_else(|| {
        let lift = ld(def.flight[3]) * ld(f.throttle[2]);
        let mut d = f.desired_facing;
        if cmp::ne(lift, 0.0) {
            d[2] = st(ld(d[2]) + lift);
            if normalize(&mut d) == 0.0 {
                d = f.desired_facing;
            }
        }
        d
    });
    // `0x4823d`: the bank, eased toward the side of the desired facing.
    let (u, w, d, t) = (f.up.map(ld), f.forward.map(ld), f.desired_facing.map(ld), f.throttle.map(ld));
    let a = u[2] * w[1] - u[1] * w[2];
    let c = u[0] * w[2] - u[2] * w[0];
    let e = u[1] * w[0] - w[1] * u[0];
    let side = (e * d[2] + c * d[1]) + a * d[0];
    let mut share = side * ld(BANK_GAIN) * t[0] - t[1];
    if cmp::gt(share, ld(BANK_MOST)) {
        share = ld(BANK_MOST);
    }
    let goal = share * ld(def.flight[0]);
    let bank = ld(b.state.bank);
    let k = if cmp::le(goal * bank, 0.0) {
        1.0
    } else {
        let mut q = bank / goal;
        if cmp::gt(q, 1.0) {
            q = 1.0;
        }
        1.0 - q
    };
    let rate = (1.0 - k) * ld(def.flight[2]) + k * ld(def.flight[1]);
    b.state.bank = if cmp::gt(rate, 0.0) { st((goal - bank) / (rate * ld(TICKS)) + bank) } else { st(goal) };
    // `0x4832c`: the turn, a tick's share of the maxima.
    let turn = st(ld(def.angular_maximum[0]) * ld(TICK));
    let accel = ld(def.angular_maximum[1]) * ld(TICK_SQUARED);
    if cmp::ne(accel, 0.0) {
        steer(&mut b.frame.forward, &mut b.frame.angular, target, LIMITS, turn, st(accel));
    } else {
        b.frame.forward = target;
    }
    orient::orient(b, def);
}

/// `0x3d320` (**E**; `ecx` the target, `esi` a frame, null from
/// `0x48090`; stack: forward, the angular velocity, the yaw and pitch
/// limits, the most a tick's turn, a tick's angular acceleration; `ret
/// 14h`): forward's yaw and pitch errors to the target, each with its
/// rate (the angle the angular velocity turns forward in a tick), run
/// through a bang-bang [`Profile`] for one tick, the two profiles made to
/// end together. When both end within the tick, forward is the target and
/// the angular velocity zero; otherwise forward is the tick's yaw and
/// pitch and the angular velocity the turn to the next tick's, at most
/// `turn`. The frame's branches (`esi` not null: the vectors taken into
/// and out of the frame) are not here: `0x48090` passes none.
pub fn steer(forward: &mut [f32; 3], angular: &mut [f32; 3], target: [f32; 3], limits: [f32; 4], turn: f32, accel: f32) {
    let x = X87::new(CONTROL);
    let l = |v: f32| x.load32(v.to_bits());
    let s = |v: St| f32::from_bits(x.store32(v));
    let order = |a: St, b: St| x.compare(a, b, false);
    let flat = |v: [f32; 3]| x.sqrt(x.add(x.mul(l(v[0]), l(v[0])), x.mul(l(v[1]), l(v[1]))));
    let f = *forward;
    let mut d = target;
    // `0x3d3f4`: a span of a whole turn wraps the yaw; otherwise clamps.
    let wraps = order(x.sub(x.sub(l(limits[1]), l(limits[0])), l(TAU)), l(WRAP_SLACK)) == Some(Greater);
    let yaw_f = s(x.patan(l(f[1]), l(f[0])));
    let pitch_f = s(x.patan(l(f[2]), flat(f)));
    let mut yaw_d = s(x.patan(l(d[1]), l(d[0])));
    let mut pitch_d = s(x.patan(l(d[2]), flat(d)));
    // `0x3d483`: the target's yaw into the limits; a clamp moves it (`bl`).
    let mut kept = true;
    if wraps {
        if order(l(yaw_d), l(limits[0])) == Some(Less) {
            yaw_d = s(x.add(l(yaw_d), l(TAU)));
        } else if order(l(yaw_d), l(limits[1])) == Some(Greater) {
            yaw_d = s(x.sub(l(yaw_d), l(TAU)));
        }
    } else if order(l(yaw_d), l(limits[0])) == Some(Less) {
        yaw_d = limits[0];
        kept = false;
    } else if order(l(yaw_d), l(limits[1])) == Some(Greater) {
        yaw_d = limits[1];
        kept = false;
    }
    // `0x3d4dc`: its pitch; a moved target is rebuilt from the angles.
    if order(l(pitch_d), l(limits[2])) == Some(Less) {
        pitch_d = limits[2];
        kept = false;
    } else if order(l(pitch_d), l(limits[3])) == Some(Greater) {
        pitch_d = limits[3];
        kept = false;
    }
    if !kept {
        d = angles(&x, l(yaw_d), l(pitch_d));
    }
    // `0x3d587`: the rates, the angles of forward turned by the angular
    // velocity for a tick (`0xb11a0`) less forward's.
    let (mut rate_yaw, mut rate_pitch) = (0.0, 0.0);
    let mut axis = *angular;
    if normalize(&mut axis) != 0.0 {
        let a = *angular;
        let len = x.sqrt(x.add(x.add(x.mul(l(a[0]), l(a[0])), x.mul(l(a[1]), l(a[1]))), x.mul(l(a[2]), l(a[2]))));
        let v = rotate(f, axis, s(x.sin(len)), s(x.cos(len)));
        let flat_v = x.sqrt(x.add(x.mul(l(v[1]), l(v[1])), x.mul(l(v[0]), l(v[0]))));
        rate_yaw = s(x.sub(x.patan(l(v[1]), l(v[0])), l(yaw_f)));
        rate_pitch = s(x.sub(x.patan(l(v[2]), flat_v), l(pitch_f)));
    }
    // `0x3d67a`: the errors, the yaw's within a half turn when it wraps.
    let mut err_yaw = s(x.sub(l(yaw_f), l(yaw_d)));
    let err_pitch = s(x.sub(l(pitch_f), l(pitch_d)));
    if wraps {
        if order(l(err_yaw), l(PI)) == Some(Greater) {
            err_yaw = s(x.sub(l(err_yaw), l(TAU)));
        } else if order(l(err_yaw), l(NEG_PI)) == Some(Less) {
            err_yaw = s(x.add(l(err_yaw), l(TAU)));
        }
    }
    // `0x3d6d2`: the two profiles (`0x3c230`), ended together
    // (`0x3c0e0`), each run a tick (`0x3b1b0`).
    let mut py = Profile::build(err_yaw, rate_yaw, turn, accel);
    let mut pp = Profile::build(err_pitch, rate_pitch, turn, accel);
    sync(&mut py, &mut pp, accel);
    let (yaw_done, err_yaw, rate_yaw) = py.run(1.0, err_yaw, rate_yaw);
    let (pitch_done, err_pitch, rate_pitch) = pp.run(1.0, err_pitch, rate_pitch);
    if yaw_done && pitch_done {
        *forward = d;
        *angular = [0.0; 3];
        return;
    }
    // `0x3d7ad`: the tick's yaw (in a register) and pitch.
    let mut yaw = x.add(l(err_yaw), l(yaw_d));
    let mut pitch = s(x.add(l(err_pitch), l(pitch_d)));
    if wraps {
        if order(yaw, l(limits[0])) == Some(Less) {
            yaw = x.add(yaw, l(TAU));
        } else if order(yaw, l(limits[1])) == Some(Greater) {
            yaw = x.sub(yaw, l(TAU));
        }
    } else if order(yaw, l(limits[0])) == Some(Less) {
        yaw = l(limits[0]);
    } else if order(yaw, l(limits[1])) == Some(Greater) {
        yaw = l(limits[1]);
    }
    if order(l(pitch), l(limits[2])) == Some(Less) {
        pitch = limits[2];
    } else if order(l(pitch), l(limits[3])) == Some(Greater) {
        pitch = limits[3];
    }
    let n = angles(&x, yaw, l(pitch));
    // `0x3d86f`: the next tick's direction `a` (its z kept in a register),
    // and the angular velocity `n x a` scaled to the angle between them.
    let yaw2 = x.add(yaw, l(rate_yaw));
    let pitch2 = x.add(l(rate_pitch), l(pitch));
    let cp = x.cos(pitch2);
    let ax = s(x.mul(x.cos(yaw2), cp));
    let ay = s(x.mul(x.sin(yaw2), cp));
    let az = x.sin(pitch2);
    let dot = x.add(x.add(x.mul(l(n[2]), az), x.mul(l(ay), l(n[1]))), x.mul(l(ax), l(n[0])));
    let mut cos = s(dot);
    if order(dot, l(-1.0)) == Some(Less) {
        cos = -1.0;
    } else if order(l(cos), l(1.0)) == Some(Greater) {
        cos = 1.0;
    }
    let mut w = [
        s(x.sub(x.mul(l(n[1]), az), x.mul(l(ay), l(n[2])))),
        s(x.sub(x.mul(l(n[2]), l(ax)), x.mul(az, l(n[0])))),
        s(x.sub(x.mul(l(ay), l(n[0])), x.mul(l(n[1]), l(ax)))),
    ];
    normalize(&mut w);
    // `0x3d92f`: `0x1d05c`, the arc cosine.
    let mut angle = x.acos(l(cos));
    if order(angle, l(turn)) == Some(Greater) {
        angle = l(turn);
    }
    *angular = w.map(|c| s(x.mul(angle, l(c))));
    *forward = n;
}

/// The direction of a yaw and pitch, `(cos p cos y, cos p sin y, sin p)`,
/// stored (`0x3d4f5`, `0x3d849`).
fn angles(x: &X87, yaw: St, pitch: St) -> [f32; 3] {
    let s = |v: St| f32::from_bits(x.store32(v));
    let cp = x.cos(pitch);
    [s(x.mul(x.cos(yaw), cp)), s(x.mul(x.sin(yaw), cp)), s(x.sin(pitch))]
}

/// The bang-bang profile `0x3c230` builds (32 bytes): from an error `x0`
/// and its rate `v0`, accelerate by `a1` for `t1`, coast for `coast`, then
/// accelerate by `a2` for `t2`, so the error ends at 0 at rest, within
/// the rate's and acceleration's maxima.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Profile {
    /// `+0x00`: the error and rate were settled already.
    pub done: bool,
    /// `+0x04`, `+0x08`.
    pub x0: f32,
    pub v0: f32,
    /// `+0x0c`, `+0x10`.
    pub a1: f32,
    pub t1: f32,
    /// `+0x14`.
    pub coast: f32,
    /// `+0x18`, `+0x1c`.
    pub a2: f32,
    pub t2: f32,
}

impl Profile {
    /// `0x3c230` (**E**; `ecx` the profile; stack: the error, its rate,
    /// the most rate, the acceleration; `ret 10h`). An error whose
    /// stopping point is below 0 is built mirrored: the profile of the
    /// negated error and rate, its `x0`, `v0`, `a1` and `a2` negated.
    pub fn build(x0: f32, v0: f32, vmax: f32, amax: f32) -> Profile {
        let mut p = Profile { x0, v0, ..Profile::default() };
        let (x, v, vm, am) = (ld(x0), ld(v0), ld(vmax), ld(amax));
        p.done = cmp::lt(x.abs(), SETTLED) && cmp::lt(v.abs(), SETTLED);
        if p.done {
            return p;
        }
        let t = ld(st(v.abs() / am));
        let rising = cmp::gt(v, 0.0);
        if cmp::lt(((t * 0.5) * v) * 0.5 + x, 0.0) {
            // `0x3c2df`.
            let mut p = Profile::build(-x0, -v0, vmax, amax);
            // Kept as the retail multiply by -1.0, not a negation (bit-exact port).
            #[allow(clippy::neg_multiply)]
            let neg = |c: f32| st(ld(c) * -1.0);
            (p.x0, p.v0, p.a1, p.a2) = (neg(p.x0), neg(p.v0), neg(p.a1), neg(p.a2));
            return p;
        }
        // `0x3c339`: where the error stops at full deceleration.
        let stop = (v * 0.5) * t + x;
        let stop32 = ld(st(stop));
        if cmp::lt(stop, 0.0) {
            let a = (v * v) / (x + x);
            p.a2 = st(a);
            p.t2 = st(-(v / a));
            return p;
        }
        // `0x3c388`: the time to the turning point.
        let root = if rising {
            (stop32 / am).sqrt()
        } else {
            let neg_a = -am;
            let two_v = v + v;
            let disc = (two_v * two_v - (neg_a * stop32) * 4.0).sqrt();
            let two_neg_a = neg_a + neg_a;
            let r1 = ld(st((-two_v - disc) / two_neg_a));
            let r2 = ld(st((disc - two_v) / two_neg_a));
            if r1 >= 0.0 && (cmp::lt(r2, 0.0) || cmp::lt(r1, r2)) {
                r1
            } else if cmp::gt(0.0, r2) {
                0.0
            } else {
                r2
            }
        };
        // `0x3c42d`: held to the time the most rate allows.
        let m = if cmp::gt(vm, 0.0) {
            let mut u = if rising { vm / am } else { (v + vm) / am };
            if cmp::gt(0.0, u) {
                u = 0.0;
            }
            if cmp::gt(root, u) { u } else { root }
        } else {
            root
        };
        p.a1 = -amax;
        p.a2 = amax;
        if rising {
            p.t1 = st(m + t);
            p.t2 = st(m);
        } else {
            p.t1 = st(m);
            p.t2 = st(m + t);
        }
        // `0x3c4a7`: the coast, when the most rate cut the turn short.
        if cmp::lt(m, root) {
            let w = ld(st(ld(p.a1) * ld(p.t1) + v));
            let gap = root - m;
            p.coast = st(((gap * w) + (gap * w) - (gap * gap) * am) / w);
        }
        p
    }

    /// `0x3b1b0` (**E**; `ecx` the profile; stack: the time, the error,
    /// its out, the rate, its out; `ret 14h`): the error and rate after
    /// `dt` of the profile, and whether the profile ends within it (or
    /// was settled).
    pub fn run(&self, dt: f32, x0: f32, v0: f32) -> (bool, f32, f32) {
        if self.done {
            return (true, x0, v0);
        }
        let mut rem = ld(dt);
        if !cmp::gt(rem, 0.0) {
            return (false, x0, v0);
        }
        let (mut x, mut v) = (ld(x0), v0);
        if cmp::gt(ld(self.t1), 0.0) {
            let tau = ld(if cmp::gt(rem, ld(self.t1)) { self.t1 } else { dt });
            let at = tau * ld(self.a1);
            x = ((at * 0.5) + ld(v0)) * tau + ld(x0);
            v = st(ld(st(at)) + ld(v0));
            rem -= tau;
        }
        if !cmp::gt(rem, 0.0) {
            return (false, st(x), v);
        }
        if cmp::gt(ld(self.coast), 0.0) {
            let c = if cmp::gt(rem, ld(self.coast)) { ld(self.coast) } else { rem };
            x += ld(v) * c;
            rem -= c;
        }
        if !cmp::gt(rem, 0.0) {
            return (false, st(x), v);
        }
        if cmp::gt(ld(self.t2), 0.0) {
            let tau = if cmp::gt(rem, ld(self.t2)) { ld(self.t2) } else { rem };
            let at = tau * ld(self.a2);
            x += (0.5 * at + ld(v)) * tau;
            v = st(at + ld(v));
            rem -= tau;
        }
        (cmp::gt(rem, 0.0), st(x), v)
    }
}

/// `0x3c0e0` (**E**; `ecx`, `edx` the two profiles; stack: the most rate,
/// unread, and the acceleration; `ret 8`): the profile that ends first
/// while still accelerating is slowed so both end together, its two
/// accelerations shortened by `h` and its coast lengthened.
pub fn sync(p: &mut Profile, q: &mut Profile, accel: f32) {
    if p.done || q.done {
        return;
    }
    let tp = ld(st((ld(p.t2) + ld(p.coast)) + ld(p.t1)));
    let tq = ld(st((ld(q.t2) + ld(q.coast)) + ld(q.t1)));
    let (r, gap) = if cmp::gt(ld(p.t1), 0.0) && cmp::lt(tp, tq) {
        (p, tq - tp)
    } else if cmp::gt(ld(q.t1), 0.0) && cmp::lt(tq, tp) {
        (q, tp - tq)
    } else {
        return;
    };
    let a = ld(accel);
    let k = (gap + ld(r.coast)) * a;
    let k32 = ld(st(k));
    let v1 = (ld(r.t1) * ld(r.a1) + ld(r.v0)).abs();
    let mut h = ((k * k32 - ((v1 * -gap) * a) * 4.0).sqrt() - k32) / (a + a);
    let shortest = ld(if cmp::gt(ld(r.t1), ld(r.t2)) { r.t2 } else { r.t1 });
    if cmp::gt(h, shortest) {
        h = shortest;
    }
    if !cmp::gt(h, 0.0) {
        return;
    }
    let t1 = ld(r.t1) - h;
    let v = ld(st(t1 * ld(r.a1) + ld(r.v0)));
    r.t1 = st(t1);
    r.t2 = st(ld(r.t2) - h);
    r.coast = st(((h * ld(r.a1) + (v + v)) * h) / v);
}

/// `0x483d2` to `0x487b7`.
fn ground(b: &mut Biped, def: &Definition, requests: &mut Requests) {
    let state = b.frame.animation_state;
    if state == 0 {
        return;
    }
    let held = state == 5;
    let climbs = def.flags & definition_flag::CLIMBS != 0;
    let (f, u) = (b.frame.forward.map(ld), b.frame.up.map(ld));
    // The wanted direction `r`, and the sine (in a register) and cosine
    // (stored) of the angle from it to forward.
    let (r, sin, cos) = if climbs {
        // `0x483fd`: the desired facing made square to up, `(up x d) x up`.
        let d = b.frame.desired_facing.map(ld);
        let a = u[1] * d[2] - d[1] * u[2];
        let bb = u[2] * d[0] - u[0] * d[2];
        let c = d[1] * u[0] - u[1] * d[0];
        let mut r = [st(bb * u[2] - c * u[1]), st(c * u[0] - a * u[2]), st(a * u[1] - bb * u[0])];
        if normalize(&mut r) == 0.0 {
            r = b.frame.forward;
        }
        let rr = r.map(ld);
        let p = rr[1] * f[2] - rr[2] * f[1];
        let q = rr[2] * f[0] - rr[0] * f[2];
        let w = rr[0] * f[1] - rr[1] * f[0];
        let sin = (w * u[2] + q * u[1]) + p * u[0];
        let cos = st((rr[1] * f[1] + rr[2] * f[2]) + rr[0] * f[0]);
        (r, sin, cos)
    } else {
        // `0x484e8`: the desired facing's x and y.
        let d = b.frame.desired_facing;
        let mut r = [d[0], d[1], 0.0];
        if normalize2(&mut r) == 0.0 {
            r = b.frame.forward;
        }
        let rr = r.map(ld);
        let sin = rr[0] * f[1] - rr[1] * f[0];
        let cos = st(rr[1] * f[1] + rr[0] * f[0]);
        (r, sin, cos)
    };
    // `0x48554`: clockwise when the sine is positive; behind, the
    // animation turn byte says.
    let mut clockwise = cmp::gt(sin, 0.0);
    if cmp::lt(ld(cos), ld(BEHIND)) {
        match b.frame.animation_turn {
            3 => clockwise = true,
            2 => clockwise = false,
            _ => {}
        }
    }
    if b.state.turn_mode == 1 || def.flags & definition_flag::TURNS_FREELY != 0 {
        turn(b, def, r, clockwise, climbs);
        return;
    }
    // `0x485b5`: the turn request.
    if b.state.turn_mode != 0
        || held
        || b.frame.unit_flags & (1 << 14) != 0
        || b.frame.control_flags & (1 << 8) != 0
    {
        return;
    }
    let threshold = if b.frame.control_flags & (1 << 5) != 0 { PRECISE } else { def.stationary_turning };
    if !cmp::lt(ld(cos), ld(threshold)) || def.unit_flags & (1 << 20) != 0 {
        return;
    }
    requests[0] = if clockwise { 3 } else { 2 };
}

/// `0x48638` to `0x487b0`: forward turned by a tick of the moving turning
/// speed toward `r`, snapped onto it when the turn passes it.
fn turn(b: &mut Biped, def: &Definition, r: [f32; 3], clockwise: bool, climbs: bool) {
    if b.frame.control_flags & (1 << 8) != 0 {
        return;
    }
    let x = X87::new(CONTROL);
    let angle = x.mul(x.load32(def.moving_turning_speed.to_bits()), x.load32(TICK.to_bits()));
    let cos = f32::from_bits(x.store32(x.cos(angle)));
    let mut sin = f32::from_bits(x.store32(x.sin(angle)));
    if clockwise {
        sin = -sin;
    }
    let rr = r.map(ld);
    let after = if climbs {
        b.frame.forward = rotate(b.frame.forward, b.frame.up, sin, cos);
        let (f, u) = (b.frame.forward.map(ld), b.frame.up.map(ld));
        let p = rr[1] * f[2] - rr[2] * f[1];
        let q = rr[2] * f[0] - rr[0] * f[2];
        let w = rr[0] * f[1] - rr[1] * f[0];
        (w * u[2] + q * u[1]) + p * u[0]
    } else {
        let f = b.frame.forward.map(ld);
        let (c, s) = (ld(cos), ld(sin));
        let y = st(s * f[0] + c * f[1]);
        let fx = st(c * f[0] - s * f[1]);
        b.frame.forward[0] = fx;
        b.frame.forward[1] = y;
        rr[0] * ld(y) - rr[1] * ld(fx)
    };
    // `0x48703`: the turn passed `r` when the sine changed sign.
    let passed = if clockwise { cmp::lt(after, 0.0) } else { cmp::gt(after, 0.0) };
    if !passed {
        return;
    }
    if climbs {
        // `0x48738`: forward square to up, toward `r`.
        let mut side = cross(b.frame.up, r);
        if cmp::gt(normalize(&mut side), 0.0) {
            b.frame.forward = cross(side, b.frame.up);
        }
    } else {
        b.frame.forward = [r[0], r[1], 0.0];
        b.frame.up = super::orient::UP;
    }
    normalize(&mut b.frame.forward);
}
