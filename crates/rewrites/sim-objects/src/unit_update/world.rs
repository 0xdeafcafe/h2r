//! The unit's frame and world-turn leaves, as the values retail computes:
//! the unit's world frame `b9fc0`, the frame matrix `1420f0`, the
//! perpendicular `11d000`, the angle `11ce20`, the projection `1201a0` and
//! the world turn `11f0d0`. The SSE sequences keep retail's operation
//! order (each product and sum rounded to single precision); the x87 steps
//! run on [`Fx`] under the game thread's control word. The host answers
//! only the image's constants and the parent's node matrix.

use guest_layout::Datum;

use super::AimConstants;
use super::clamp::{body_f32, left_of};
use super::fx::{Fx, normalise};
use super::movement::{AIM_VELOCITY, LOOK_VELOCITY, set_vec};
use super::{UnitHost, rec, rec_mut};
use crate::{ObjectCore, UnitPart};

type V3 = [f32; 3];

/// A vector turned by a node matrix' nine floats (`m[0..3]` the first row,
/// from the matrix' `+4`): the sums run z, y, x.
fn through(m: &[f32; 9], [x, y, z]: V3) -> V3 {
    [
        m[6] * z + m[3] * y + m[0] * x,
        m[7] * z + m[4] * y + m[1] * x,
        m[8] * z + m[5] * y + m[2] * x,
    ]
}

/// `b9fc0`: the unit's world frame, `(forward, up)`. The unit's own two
/// vectors, turned by the matrix of the parent's node it rides when it has
/// a parent.
pub fn unit_frame<H: UnitHost>(h: &H, unit: Datum) -> (V3, V3) {
    let r = rec(h.table(), "unit_frame", unit.raw());
    let (forward, up) = (r.field(ObjectCore::FORWARD), r.field(ObjectCore::UP));
    let parent = r.field(ObjectCore::PARENT);
    if parent.is_none() {
        return (forward, up);
    }
    let m = h.node_matrix(parent, r.field(ObjectCore::PARENT_NODE));
    (through(&m, forward), through(&m, up))
}

/// `1420f0`: the frame's matrix as thirteen floats: the scale 1, the
/// forward, the left (the up crossed with the forward), the up and the
/// position `position`.
pub fn frame_matrix(up: V3, forward: V3, position: V3) -> [f32; 13] {
    let mut m = [1.0f32; 13];
    m[1..4].copy_from_slice(&forward);
    m[4..7].copy_from_slice(&left_of(up, forward));
    m[7..10].copy_from_slice(&up);
    m[10..13].copy_from_slice(&position);
    m
}

/// `11d000`: a vector perpendicular to `v`: the axis of its smallest
/// component (the first of equals; an unordered compare takes the later
/// branch) is the one left out, the other two swapped, one negated as `0 -
/// x`.
pub fn perpendicular([x, y, z]: V3) -> V3 {
    let (a, b, c) = (x.abs(), y.abs(), z.abs());
    // `fcomip b, a; jb`, then `comiss c, a; jb`: below, or unordered.
    let below = |p: f32, q: f32| !(p >= q);
    if !below(b, a) && !below(c, a) {
        [0.0, z, 0.0 - y]
    } else if !below(c, b) {
        [0.0 - z, 0.0, x]
    } else {
        [y, 0.0 - x, 0.0]
    }
}

/// `11ce20`: the angle between two vectors. Zero when the product of the
/// squared lengths is zero; otherwise half the arc cosine of the clamped
/// `2 cos^2 - 1`, taken from `pi` when the dot is negative (`pi` is the
/// image's `[0x5476c4]`).
pub fn angle(k: &AimConstants, pi: f32, a: V3, b: V3) -> f32 {
    let sq = |v: V3| (v[0] * v[0] + v[1] * v[1]) + v[2] * v[2];
    let prod = sq(b) * sq(a);
    if prod == 0.0 {
        return 0.0;
    }
    let dot = (b[2] * a[2] + b[1] * a[1]) + b[0] * a[0];
    let c = dot / prod * dot * k.two - k.one;
    let c = if k.neg_one > c {
        k.neg_one
    } else if c > k.one {
        k.one
    } else {
        c
    };
    let mut x = Fx::new();
    x.acos(c);
    x.fmul(k.half);
    let turned = x.fstp_f32();
    if dot < 0.0 { pi - turned } else { turned }
}

/// `1201a0`: `v` made unit by its length on the x87; a vector shorter than
/// `small` (the unrounded length) is replaced by `axis`.
pub fn project(v: V3, axis: V3, small: f32) -> V3 {
    let mut x = Fx::new();
    x.fld(v[2]);
    x.fld(v[1]);
    x.fld(v[0]);
    x.fld_st(0);
    x.mul_st(1);
    x.fld_st(2);
    x.mul_st(3);
    x.faddp();
    x.fld_st(3);
    x.mul_st(4);
    x.faddp();
    x.fsqrt();
    x.fstp_st(3);
    x.fstp_st(0);
    x.fstp_st(0);
    let len = x.fst_f32();
    x.fabs();
    x.fld(small);
    // `fcomip; ja`: `small` above the length (ordered).
    let short = x.fcomip(1) & 0x41 == 0;
    x.fstp_st(0);
    if short {
        return axis;
    }
    let inv = 1.0f32 / len;
    [v[0] * inv, inv * v[1], inv * v[2]]
}

/// `11f0d0`: turns the unit's aim (or with `look` its look) toward its
/// desired one in the world, at `tick` and the two rates, and leaves its
/// velocity. With neither rate above zero the desired direction is taken
/// and the velocity is the constant vector. Otherwise the turn's axis is
/// the cross of the two, its step the lesser of the rate and the square
/// root of twice the angle times the pitch rate, the velocity moves toward
/// the step along the axis (a quick path when the pitch rate's reach is
/// within the factor), and the direction is rotated about the velocity's
/// direction by the velocity's length times the tick.
pub fn turn<H: UnitHost>(h: &mut H, unit: Datum, look: bool, tick: f32, yaw: f32, pitch: f32) {
    let u = unit.raw();
    let (desired_at, current_at, velocity_at) = if look {
        (UnitPart::DESIRED_LOOK, UnitPart::LOOK, LOOK_VELOCITY)
    } else {
        (UnitPart::DESIRED_AIM, UnitPart::AIM, AIM_VELOCITY)
    };
    let (d, c, v) = {
        let r = rec(h.table(), "turn", u);
        let at = |o: i64| body_f32(r, "turn", velocity_at as i64 + o);
        (r.unit_field(desired_at), r.unit_field(current_at), [at(0), at(4), at(8)])
    };
    let zero = h.vector_a4();
    // `comiss 0, rate; jb`: a rate above zero, or unordered, runs the turn.
    if pitch <= 0.0 && yaw <= 0.0 {
        let r = rec_mut(h.table_mut(), "turn", u);
        set_vec(r, velocity_at, zero);
        r.set_unit_field(current_at, d);
        return;
    }
    let k = h.aim_constants();
    let small = h.small();
    let dot = (d[2] * c[2] + d[1] * c[1]) + c[0] * d[0];
    let dot = if k.neg_one > dot {
        k.neg_one
    } else if dot > k.one {
        k.one
    } else {
        dot
    };
    // The arc's reach: twice the angle times the pitch rate against the
    // yaw rate squared.
    let mut x = Fx::new();
    x.acos(dot);
    x.fmul(pitch);
    x.add_st(0);
    x.fld(yaw);
    x.fmul(yaw);
    x.fld_st(1);
    let below = x.fcomip(1) & 1 != 0;
    x.fstp_st(0);
    let step = if below {
        x.fsqrt();
        x.fstp_f32()
    } else {
        x.fstp_st(0);
        yaw
    };
    let cross = [d[2] * c[1] - c[2] * d[1], d[0] * c[2] - d[2] * c[0], c[0] * d[1] - d[0] * c[1]];
    let (axis, _) = normalise(cross, small);
    let along = [axis[0] * step, axis[1] * step, axis[2] * step];
    let delta = [along[0] - v[0], along[1] - v[1], along[2] - v[2]];
    let reach = (delta[2] * delta[2] + delta[1] * delta[1]) + delta[0] * delta[0];
    let rate = tick * pitch;
    let limit = rate * rate * h.turn_factor();
    let velocity = if limit > reach {
        if rate > step {
            // Too far for this step: the desired direction, at rest.
            let r = rec_mut(h.table_mut(), "turn", u);
            set_vec(r, velocity_at, zero);
            r.set_unit_field(current_at, d);
            return;
        }
        along
    } else {
        // The velocity moves by `rate / |delta|` of the way (x87).
        x.fld(reach);
        x.fsqrt();
        x.fld(rate);
        x.fxch(1);
        x.fdivp();
        let mut out = [0.0f32; 3];
        for i in 0..3 {
            x.fld(delta[i]);
            x.mul_st(1);
            x.fadd(v[i]);
            out[i] = x.fstp_f32();
        }
        x.fstp_st(0);
        out
    };
    set_vec(rec_mut(h.table_mut(), "turn", u), velocity_at, velocity);

    // The direction rotates about the velocity's direction by its length
    // times the tick, unless that is exactly the threshold.
    let (n, len) = normalise(velocity, small);
    let a = len * tick;
    let mut current = c;
    if a != h.clamp_threshold() {
        let mut x = Fx::new();
        x.fld(a);
        x.fsin();
        let sin = x.fstp_f32();
        x.fld(a);
        x.fcos();
        let cos = x.fstp_f32();
        let dotn = (c[2] * n[2] + c[1] * n[1]) + c[0] * n[0];
        let kk = dotn * (k.one - cos);
        let a1 = c[2] * n[0] - c[0] * n[2];
        let a2 = c[0] * n[1] - c[1] * n[0];
        let a0 = c[1] * n[2] - c[2] * n[1];
        current = [
            (c[0] * cos + n[0] * kk) - a0 * sin,
            (c[1] * cos + n[1] * kk) - a1 * sin,
            (c[2] * cos + n[2] * kk) - a2 * sin,
        ];
        current = normalise(current, small).0;
    }
    rec_mut(h.table_mut(), "turn", u).set_unit_field(current_at, current);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_perpendicular_leaves_out_the_smallest_component() {
        assert_eq!(perpendicular([0.5, 2.0, 3.0]), [0.0, 3.0, -2.0]);
        assert_eq!(perpendicular([2.0, 0.5, 3.0]), [-3.0, 0.0, 2.0]);
        assert_eq!(perpendicular([2.0, 3.0, 0.5]), [3.0, -2.0, 0.0]);
        // Equals take the first branch.
        assert_eq!(perpendicular([1.0, 1.0, 1.0]), [0.0, 1.0, -1.0]);
    }

    #[test]
    fn a_projection_is_unit_or_the_axis() {
        assert_eq!(project([0.0, 3.0, 4.0], [9.0; 3], 0.001), [0.0, 0.6, 0.8]);
        assert_eq!(project([0.0, 1.0e-5, 0.0], [9.0, 8.0, 7.0], 0.001), [9.0, 8.0, 7.0]);
    }

    #[test]
    fn the_frame_matrix_is_scale_forward_left_up_position() {
        let m = frame_matrix([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [5.0, 6.0, 7.0]);
        assert_eq!(m, [1.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 5.0, 6.0, 7.0]);
    }

    fn k() -> AimConstants {
        AimConstants {
            tau: std::f32::consts::TAU,
            wrap_span: 0.0,
            one: 1.0,
            neg_one: -1.0,
            small: 1.0e-4,
            hi: 0.0,
            lo: 0.0,
            half: 0.5,
            two: 2.0,
            c10: 0.0,
            tiny: 0.0,
        }
    }

    #[test]
    fn the_angle_is_zero_for_a_zero_vector_and_a_quarter_turn_for_a_right_angle() {
        let pi = std::f32::consts::PI;
        assert_eq!(angle(&k(), pi, [0.0; 3], [1.0, 0.0, 0.0]), 0.0);
        let a = angle(&k(), pi, [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]);
        assert!((a - std::f32::consts::FRAC_PI_2).abs() < 1e-6, "{a}");
        let same = angle(&k(), pi, [1.0, 0.0, 0.0], [1.0, 0.0, 0.0]);
        assert!(same.abs() < 1e-3, "{same}");
        let opposite = angle(&k(), pi, [1.0, 0.0, 0.0], [-1.0, 0.0, 0.0]);
        assert!((opposite - pi).abs() < 1e-3, "{opposite}");
    }
}
