//! `c7840`, the aim update, and its callees `c7300`, `c75d0` and `c7750`,
//! as the values retail computes (docs/rewrites/sim-world/sim-world-design.md, slice
//! K1). The movement ([`super::movement`]) turns a unit's aim or look
//! toward its desired one in the unit's frame with it: both are taken into
//! the frame, their yaw and pitch are held inside the limits record, and
//! the angles between them are walked by a speed profile per axis at the
//! two rates, so the aim arrives with a velocity that stops it.
//!
//! * `c7300` ([`profile`]): the profile that takes an angle `p` moving at
//!   `v` to rest, an acceleration phase, a cruise and a deceleration, with
//!   the two rates as its bounds. A `done` profile has nothing to walk.
//! * `c75d0` ([`sync`]): when the two axes' profiles differ in length, the
//!   longer axis's first phase is shortened.
//! * `c7750` ([`advance`]): walks a profile for `t` seconds.
//! * `c7840` ([`aim_update`]): the whole, over the unit's vectors.
//!
//! The SSE steps are `f32` arithmetic in retail's order; the trigonometry
//! and the square roots are x87 steps ([`super::fx`]), stored as binary32
//! where retail stores them. The guest's `_CIacos` (`322bd8`) is
//! [`Fx::acos`]. The form without a frame (`esi` zero), which only the
//! animation's callers use, is not typed: the frame is a parameter.

use super::AimConstants;
use super::fx::{Fx, jbe, normalise};
use crate::sse::Sse;

type V3 = [f32; 3];

/// `c7300`'s record: the profile of one axis. `p` and `v` are the angle
/// and speed it was made for (`+4`, `+8`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Profile {
    pub done: bool,
    pub p: f32,
    pub v: f32,
    /// The acceleration of the first phase (`+0xc`) and its seconds
    /// (`+0x10`), the seconds of the cruise (`+0x14`), the acceleration of
    /// the last phase (`+0x18`) and its seconds (`+0x1c`).
    pub acc1: f32,
    pub dur1: f32,
    pub dur2: f32,
    pub acc3: f32,
    pub dur3: f32,
}

/// Whether `limit` is above `|x|` on the x87 (`fld x; fabs; fld limit;
/// fcompi; jbe` not taken).
fn below(x: f32, limit: f32) -> bool {
    let mut f = Fx::new();
    f.fld(x);
    f.fabs();
    f.fld(limit);
    let flags = f.fcomip(1);
    f.fstp_st(0);
    !jbe(flags)
}

/// `c7300 (p, v, a, b, record)`: the profile that takes an angle `p`
/// moving at `v` to rest, for the rates `a` and `b`.
pub(crate) fn profile(c: &AimConstants, p: f32, v: f32, a: f32, b: f32) -> Profile {
    let mut r = Profile { p, v, ..Default::default() };
    if below(p, c.tiny) && below(v, c.tiny) {
        r.done = true;
        return r;
    }
    // `1 / b`, and the speed's seconds `|v| / b`, on the x87.
    let inv = {
        let mut x = Fx::new();
        x.fld(c.one);
        x.fdiv(b);
        x.fstp_f32()
    };
    let u = {
        let mut x = Fx::new();
        x.fld(v);
        x.fabs();
        x.fmul(inv);
        x.fstp_f32()
    };
    let rising = v > 0.0;
    let (half, two) = (c.half, c.two);
    let end = (((u * half) * v) * half) + p;
    if 0.0 > end {
        // The mirror: the same profile for the negated angle and speed,
        // its accelerations negated back.
        let mut s = profile(c, 0.0 - p, 0.0 - v, a, b);
        s.p *= c.neg_one;
        s.v *= c.neg_one;
        s.acc1 *= c.neg_one;
        s.acc3 *= c.neg_one;
        return s;
    }
    let reach = ((v * half) * u) + p;
    if 0.0 > reach {
        // Too late to stop in time: one deceleration over the whole way.
        let scaled = p * two;
        let acc = (v * v) / scaled;
        let secs = v / acc;
        r.acc3 = acc;
        r.dur3 = 0.0 - secs;
        return r;
    }
    let t = if rising {
        let mut x = Fx::new();
        x.fld(inv);
        x.fmul(reach);
        x.fsqrt();
        x.fstp_f32()
    } else {
        let neg_b = 0.0 - b;
        let lead = v * two;
        let tail = (neg_b * reach) * c.c10;
        let disc = {
            let mut x = Fx::new();
            x.fld((lead * lead) - tail);
            x.fsqrt();
            x.fstp_f32()
        };
        let den = neg_b * two;
        let lo = ((0.0 - lead) - disc) / den;
        let hi = (disc - lead) / den;
        // `jb` is taken by a NaN too.
        let lo_below = lo < 0.0 || lo.is_nan();
        if !lo_below && (0.0 > hi || hi > lo) {
            lo
        } else if 0.0 > hi {
            0.0
        } else {
            hi
        }
    };
    let t2 = if a > 0.0 {
        let mut s = if rising { inv * a } else { (v + a) * inv };
        if 0.0 > s {
            s = 0.0;
        }
        if t > s { s } else { t }
    } else {
        t
    };
    let neg_b = 0.0 - b;
    let t3 = t2 + u;
    r.acc3 = b;
    r.acc1 = neg_b;
    if rising {
        r.dur1 = t3;
        r.dur3 = t2;
    } else {
        r.dur1 = t2;
        r.dur3 = t3;
    }
    r.dur2 = if t > t2 {
        let rest = t - t2;
        let k = (neg_b * r.dur1) + v;
        (((rest * k) * two) - ((rest * rest) * b)) / k
    } else {
        0.0
    };
    r
}

/// `c75d0 (first, second, s)`: when both profiles are running and one
/// axis is longer than the other, the longer axis's first phase is
/// shortened by what the quadratic over the time `s` allows.
pub(crate) fn sync(c: &AimConstants, first: &mut Profile, second: &mut Profile, s: f32) {
    if first.done || second.done {
        return;
    }
    let (mut x0, mut x1) = (first.dur3, second.dur3);
    x0 += first.dur2;
    x1 += second.dur2;
    x0 += first.dur1;
    x1 += second.dur1;
    let (longer, d) = if first.dur1 > 0.0 && x1 > x0 {
        (&mut *first, x1 - x0)
    } else if second.dur1 > 0.0 && x0 > x1 {
        (&mut *second, x0 - x1)
    } else {
        return;
    };
    shorten(c, longer, d, s);
}

/// The first phase of `r` made shorter by the quadratic over `d` seconds
/// and the time `s`.
fn shorten(c: &AimConstants, r: &mut Profile, d: f32, s: f32) {
    let mut x = Fx::new();
    x.fld(d);
    x.fadd(r.dur2);
    x.fmul(s);
    x.fld_st(0);
    x.mul_st(1);
    x.fld(r.dur1);
    x.fmul(r.acc1);
    x.fadd(r.v);
    x.fabs();
    x.fxch(1);
    x.fxch(1);
    x.fmul(d);
    x.fchs();
    x.fmul(s);
    x.fmul(c.c10);
    x.fsubp();
    x.fsqrt();
    x.sub_st(1);
    x.fld(s);
    x.add_st(0);
    x.fdivp();
    let q = x.fstp_f32();
    x.fstp_st(0);
    // The most the phases give: the shorter of the first and the last.
    let most = if r.dur1 > r.dur3 { r.dur3 } else { r.dur1 };
    let q = if q > most { most } else { q };
    if !(q > 0.0) {
        return;
    }
    let first = r.dur1 - q;
    let v = (first * r.acc1) + r.v;
    if below(v, c.small) {
        r.done = true;
        r.dur1 = 0.0;
        r.dur3 = 0.0;
        r.dur2 = 0.0;
        return;
    }
    r.dur1 = first;
    r.dur3 -= q;
    r.dur2 = (((r.acc1 * q) + (v * c.two)) * q) / v;
}

/// `c7750 (record, t, v, p)`: walks the profile for `t` seconds from the
/// angle `p` moving at `v`. Answers whether the profile ends inside the
/// time (a `done` profile always does), and the angle and speed reached.
pub(crate) fn advance(c: &AimConstants, r: &Profile, t: f32, v: f32, p: f32) -> (bool, f32, f32) {
    let mut done = r.done;
    let (mut at, mut speed) = (p, v);
    let mut t = t;
    if !r.done && t > 0.0 {
        let half = c.half;
        if r.dur1 > 0.0 {
            let d = if t > r.dur1 { r.dur1 } else { t };
            let a = r.acc1 * d;
            at = (((a * half) + v) * d) + p;
            speed = a + v;
            t -= d;
        }
        if t > 0.0 {
            if r.dur2 > 0.0 {
                let d = if t > r.dur2 { r.dur2 } else { t };
                at = (d * speed) + at;
                t -= d;
            }
            if t > 0.0 {
                if r.dur3 > 0.0 {
                    let d = if t > r.dur3 { r.dur3 } else { t };
                    let a = r.acc3 * d;
                    let n_at = (((a * half) + speed) * d) + at;
                    let n_speed = a + speed;
                    at = n_at;
                    speed = n_speed;
                    t -= d;
                }
                if t > 0.0 {
                    done = true;
                }
            }
        }
    }
    (done, at, speed)
}

/// What `c7840` takes: the unit's desired and current direction, its
/// velocity vector, the frame (scale, forward, left, up, position), the
/// limits record's four floats (yaw minimum and maximum, pitch minimum and
/// maximum), the tick and the two rates, and the constant vector it leaves
/// as the velocity on arrival.
pub struct AimIn {
    pub desired: V3,
    pub current: V3,
    pub velocity: V3,
    pub frame: [f32; 13],
    pub limits: [f32; 4],
    pub tick: f32,
    pub rate_a: f32,
    pub rate_b: f32,
    pub zero: V3,
}

/// The direction `c7840` leaves, and its velocity.
#[derive(Debug, PartialEq)]
pub struct AimOut {
    pub aim: V3,
    pub velocity: V3,
}

/// `a * b + c * d + e * f`, summed left to right under SSE's rules (an
/// invalid operation gives SSE's NaN, not the host's).
fn sum3(a: (f32, f32), b: (f32, f32), c: (f32, f32)) -> f32 {
    let mut s = Sse::new();
    let (p, q, r) = (s.mul(a.0, a.1), s.mul(b.0, b.1), s.mul(c.0, c.1));
    let pq = s.add(p, q);
    s.add(pq, r)
}

/// A vector into the frame's basis, the sums in retail's order: the
/// current direction's.
fn project_current(m: &[f32; 13], [x, y, z]: V3) -> V3 {
    [
        sum3((m[1], x), (m[3], z), (m[2], y)),
        sum3((m[5], y), (x, m[4]), (m[6], z)),
        sum3((m[7], x), (m[9], z), (m[8], y)),
    ]
}

/// The desired direction's, whose second component sums in another order.
fn project_desired(m: &[f32; 13], [x, y, z]: V3) -> V3 {
    [
        sum3((m[1], x), (m[3], z), (m[2], y)),
        sum3((x, m[4]), (m[6], z), (m[5], y)),
        sum3((m[7], x), (m[9], z), (m[8], y)),
    ]
}

/// A vector out of the frame's basis into the world.
fn to_world(m: &[f32; 13], [x, y, z]: V3) -> V3 {
    [
        sum3((m[7], z), (m[4], y), (m[1], x)),
        sum3((m[8], z), (m[5], y), (m[2], x)),
        sum3((m[9], z), (m[6], y), (m[3], x)),
    ]
}

/// The yaw and the pitch of a vector, on the x87.
fn angles([x, y, z]: V3) -> (f32, f32) {
    let mut f = Fx::new();
    f.fld(y);
    f.fld(x);
    f.fpatan();
    let yaw = f.fstp_f32();
    f.fld(z);
    f.fld(y);
    f.fmul(y);
    f.fld(x);
    f.fmul(x);
    f.faddp();
    f.fsqrt();
    f.fxch(1);
    f.fxch(1);
    f.fpatan();
    (yaw, f.fstp_f32())
}

/// The direction of a yaw and a pitch, on the x87.
fn direction(yaw: f32, pitch: f32) -> V3 {
    let mut x = Fx::new();
    x.fld(pitch);
    x.fcos();
    x.fld(yaw);
    x.fcos();
    x.mul_st(1);
    let dx = x.fstp_f32();
    x.fld(yaw);
    x.fsin();
    x.mul_st(1);
    let dy = x.fstp_f32();
    x.fstp_st(0);
    x.fld(pitch);
    x.fsin();
    [dx, dy, x.fstp_f32()]
}

/// A yaw held inside its limits: wrapped by a turn when the limits span
/// one, clamped to them when not. Answers the yaw and whether it clamped.
fn hold_yaw(c: &AimConstants, wrap: bool, lim: &[f32; 4], yaw: f32) -> (f32, bool) {
    if wrap {
        if lim[0] > yaw {
            (yaw + c.tau, false)
        } else if yaw > lim[1] {
            (yaw - c.tau, false)
        } else {
            (yaw, false)
        }
    } else if lim[0] > yaw {
        (lim[0], true)
    } else if yaw > lim[1] {
        (lim[1], true)
    } else {
        (yaw, false)
    }
}

/// A pitch held inside its limits, and whether it clamped.
fn hold_pitch(lim: &[f32; 4], pitch: f32) -> (f32, bool) {
    if lim[2] > pitch {
        (lim[2], true)
    } else if pitch > lim[3] {
        (lim[3], true)
    } else {
        (pitch, false)
    }
}

/// `c7840`: turns the current direction toward the desired one inside the
/// limits, at the rates, over one tick.
pub fn aim_update(c: &AimConstants, i: &AimIn) -> AimOut {
    let (m, lim, tick) = (&i.frame, &i.limits, i.tick);
    let current = project_current(m, i.current);
    let desired = project_desired(m, i.desired);
    let wrap = ((lim[1] - lim[0]) - c.tau) > c.wrap_span;
    let (yaw_a, pitch_a) = angles(current);
    let (yaw_d, pitch_d) = angles(desired);
    // The desired angles, held inside the limits. The direction is rebuilt
    // from them when either clamped (a wrapped yaw does not rebuild it).
    let (yaw_d, yaw_clamped) = hold_yaw(c, wrap, lim, yaw_d);
    let (pitch_d, pitch_clamped) = hold_pitch(lim, pitch_d);
    let target = if yaw_clamped || pitch_clamped {
        normalise(to_world(m, direction(yaw_d, pitch_d)), c.small).0
    } else {
        i.desired
    };

    // The current velocity's turn: its speed, and the rate the current
    // direction turns at if it keeps going for a tick.
    let v = i.velocity;
    let (speed, flags) = {
        let mut x = Fx::new();
        x.fld(v[0]);
        x.fmul(v[0]);
        x.fld(v[2]);
        x.fmul(v[2]);
        x.faddp();
        x.fld(v[1]);
        x.fmul(v[1]);
        x.faddp();
        x.fsqrt();
        let speed = x.fst_f32();
        x.fabs();
        x.fld(c.small);
        let flags = x.fcomip(1);
        x.fstp_st(0);
        (speed, flags)
    };
    let (turn_yaw, turn_pitch) = if flags & 0x41 == 0 || speed == 0.0 {
        (0.0, 0.0)
    } else {
        turn_of(c, current, v, speed, tick, yaw_a, pitch_a)
    };

    // The angles still to walk.
    let mut dy = yaw_a - yaw_d;
    let dp = pitch_a - pitch_d;
    if wrap {
        if dy > c.hi {
            dy -= c.tau;
        } else if c.lo > dy {
            dy += c.tau;
        }
    }
    let mut yaw_profile = profile(c, dy, turn_yaw, i.rate_a, i.rate_b);
    let mut pitch_profile = profile(c, dp, turn_pitch, i.rate_a, i.rate_b);
    sync(c, &mut yaw_profile, &mut pitch_profile, i.rate_b);
    let (yaw_done, yaw_at, yaw_speed) = advance(c, &yaw_profile, tick, turn_yaw, dy);
    let (pitch_done, pitch_at, pitch_speed) = advance(c, &pitch_profile, tick, turn_pitch, dp);
    if yaw_done && pitch_done {
        return AimOut { aim: target, velocity: i.zero };
    }

    // Still turning: the angles one step on, held inside the limits again.
    let yaw = yaw_at + yaw_d;
    let pitch = pitch_at + pitch_d;
    let (yaw, _) = hold_yaw(c, wrap, lim, yaw);
    let (pitch, _) = hold_pitch(lim, pitch);
    let step = direction(yaw, pitch);
    // The direction the speeds would carry it to, and the axis and angle
    // between the two.
    let mut x = Fx::new();
    x.fld(yaw_speed);
    x.fmul(tick);
    x.fadd(yaw);
    x.fld(pitch_speed);
    x.fmul(tick);
    x.fadd(pitch);
    x.fld_st(0);
    x.fcos();
    x.fld_st(2);
    x.fcos();
    x.mul_st(1);
    let bx = x.fstp_f32();
    x.fxch(2);
    x.fsin();
    x.mul_st(2);
    let by = x.fstp_f32();
    x.fstp_st(1);
    x.fsin();
    let bz = x.fstp_f32();
    let [dx, dy_, dz] = step;
    let mut dot = sum3((bx, dx), (bz, dz), (by, dy_));
    if c.neg_one > dot {
        dot = c.neg_one;
    } else if dot > c.one {
        dot = c.one;
    }
    let axis = {
        let mut s = Sse::new();
        let mut cross = |a: f32, b: f32, c: f32, d: f32| {
            let (p, q) = (s.mul(a, b), s.mul(c, d));
            s.sub(p, q)
        };
        [cross(bz, dy_, by, dz), cross(dz, bx, bz, dx), cross(by, dx, dy_, bx)]
    };
    let axis = normalise(axis, c.small).0;
    let angle = {
        let mut f = Fx::new();
        f.acos(dot);
        f.fdiv(tick);
        f.fstp_f32()
    };
    let limit = {
        let mut f = Fx::new();
        f.fld(i.rate_a);
        f.fld(angle);
        let flags = f.fcomip(1);
        f.fstp_st(0);
        if flags & 0x41 == 0 { i.rate_a } else { angle }
    };
    AimOut {
        aim: normalise(to_world(m, step), c.small).0,
        velocity: {
            let mut s = Sse::new();
            [s.mul(axis[0], limit), s.mul(axis[1], limit), s.mul(axis[2], limit)]
        },
    }
}

/// The yaw and pitch rates of the current direction turning about the
/// velocity's axis at its speed for one tick (Rodrigues' rotation), from
/// the angles it has now.
fn turn_of(c: &AimConstants, current: V3, v: V3, speed: f32, tick: f32, yaw_a: f32, pitch_a: f32) -> (f32, f32) {
    let inv = c.one / speed;
    let (nx, ny, nz) = (inv * v[0], v[1] * inv, v[2] * inv);
    let [ax, ay, az] = current;
    let mut x = Fx::new();
    x.fld(speed);
    x.fmul(tick);
    x.fld_st(0);
    x.fsin();
    let sin = x.fstp_f32();
    x.fcos();
    let cos = x.fstp_f32();
    let dot = ((ax * nx) + (az * nz)) + (ay * ny);
    let along = dot * (c.one - cos);
    let rx = ((ax * cos) + (along * nx)) - (((ay * nz) - (az * ny)) * sin);
    let ry = ((ny * along) + (ay * cos)) - (((az * nx) - (nz * ax)) * sin);
    let rz = ((nz * along) + (az * cos)) - (((ny * ax) - (ay * nx)) * sin);
    let mut f = Fx::new();
    f.fld(ry);
    f.fld(rx);
    f.fpatan();
    let yaw = f.fstp_f32();
    f.fld(rz);
    f.fld(rx);
    f.fmul(rx);
    f.fld(ry);
    f.fmul(ry);
    f.faddp();
    f.fsqrt();
    f.fxch(1);
    f.fxch(1);
    f.fpatan();
    let pitch = f.fstp_f32();
    let inv_tick = c.one / tick;
    ((yaw - yaw_a) * inv_tick, (pitch - pitch_a) * inv_tick)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn constants() -> AimConstants {
        AimConstants {
            tau: std::f32::consts::TAU,
            wrap_span: 0.0,
            one: 1.0,
            neg_one: -1.0,
            small: 1.0e-4,
            hi: std::f32::consts::PI,
            lo: -std::f32::consts::PI,
            half: 0.5,
            two: 2.0,
            c10: 4.0,
            tiny: 1.0e-4,
        }
    }

    #[test]
    fn nothing_to_walk_is_a_done_profile_that_stays_put() {
        let c = constants();
        let r = profile(&c, 0.0, 0.0, 2.0, 2.0);
        assert!(r.done);
        assert_eq!(advance(&c, &r, 0.033, 0.0, 0.0), (true, 0.0, 0.0));
    }

    #[test]
    fn a_profile_walks_its_phases_in_order_and_ends_when_the_time_is_spent() {
        let c = constants();
        let r = Profile { acc1: 2.0, dur1: 1.0, dur2: 1.0, acc3: -2.0, dur3: 1.0, ..Default::default() };
        // Inside the first phase: speed 2 * 0.5, and the angle half of it.
        let (done, at, speed) = advance(&c, &r, 0.5, 0.0, 0.0);
        assert!(!done);
        assert_eq!((at, speed), (0.25, 1.0));
        // Past all three phases: done, at rest.
        let (done, _, speed) = advance(&c, &r, 4.0, 0.0, 0.0);
        assert!(done);
        assert_eq!(speed, 0.0);
    }

    #[test]
    fn the_frame_projections_keep_a_world_axis_in_an_identity_frame() {
        let mut m = [0.0f32; 13];
        m[1] = 1.0;
        m[5] = 1.0;
        m[9] = 1.0;
        assert_eq!(project_current(&m, [0.5, 0.25, -1.0]), [0.5, 0.25, -1.0]);
        assert_eq!(project_desired(&m, [0.5, 0.25, -1.0]), [0.5, 0.25, -1.0]);
    }
}
