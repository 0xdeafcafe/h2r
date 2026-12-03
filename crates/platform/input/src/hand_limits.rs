//! Limits on the gun and arms frame (docs/extensions/game/vr-head-look.md,
//! "Limits on the gun"): the hand frame is bent back toward the head's own
//! frame before the gun is placed, so the first-person arms never roll upside
//! down, point behind the head or sit inside it.
//!
//! All in LOCAL (OpenXR: x right, y up, -z forward; metres), the head's frame
//! as the hands are posted in. Every limit is a smooth clamp ([`soft_limit`]):
//! the value passes through unchanged until a knee below the limit, then eases
//! onto the limit with no corner, and holds it.

use crate::hand_aim::rotate;

/// The gun's roll about its own forward, relative to the head's up, stays within this, degrees.
pub const ROLL_MAX_DEG: f32 = 70.0;
/// The width of the roll's easing below its limit, degrees.
pub const ROLL_KNEE_DEG: f32 = 15.0;
/// The gun's aim stays within this angle of the head's forward, degrees.
pub const AIM_MAX_DEG: f32 = 110.0;
/// The width of the gun aim's easing below its limit, degrees.
pub const AIM_KNEE_DEG: f32 = 15.0;
/// The shot's ray (not the gun) is bent back only past this angle from the
/// head's forward, degrees: behind the head.
pub const RAY_MAX_DEG: f32 = 90.0;
/// The width of the ray's easing below its limit, degrees.
pub const RAY_KNEE_DEG: f32 = 10.0;
/// The grip stays outside a sphere of this radius around the eyes, metres.
pub const EYE_RADIUS_M: f32 = 0.18;
/// The width of the sphere's easing, metres.
pub const EYE_KNEE_M: f32 = 0.04;
/// The grip stays below eye height plus this, metres.
pub const GRIP_ABOVE_EYE_M: f32 = 0.10;
/// The width of the ceiling's easing, metres.
pub const CEILING_KNEE_M: f32 = 0.04;

/// `x` clamped from above at `limit` with an easing knee: `x` for
/// `x <= limit - knee`, `limit` for `x >= limit + knee`, and between them a
/// parabola that meets both with the same slope (1, then 0). Continuous and
/// monotone; never above `limit`.
pub fn soft_limit(x: f32, limit: f32, knee: f32) -> f32 {
    if knee <= 0.0 {
        return x.min(limit);
    }
    let s = limit - knee;
    if x <= s {
        x
    } else if x >= limit + knee {
        limit
    } else {
        x - (x - s) * (x - s) / (4.0 * knee)
    }
}

/// [`soft_limit`] from below: `x` held at or above `limit`.
fn soft_floor(x: f32, limit: f32, knee: f32) -> f32 {
    -soft_limit(-x, -limit, knee)
}

type V = [f32; 3];

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn norm(a: V) -> Option<V> {
    let l = dot(a, a).sqrt();
    (l.is_finite() && l > 1e-6).then(|| a.map(|v| v / l))
}
#[cfg(test)]
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn mad(a: V, s: f32, b: V) -> V {
    [a[0] + s * b[0], a[1] + s * b[1], a[2] + s * b[2]]
}

/// `v` turned by `angle` about the unit `axis`.
fn turn(v: V, axis: V, angle: f32) -> V {
    let (s, c) = angle.sin_cos();
    let k = cross(axis, v);
    let d = dot(axis, v) * (1.0 - c);
    [0, 1, 2].map(|i| v[i] * c + k[i] * s + axis[i] * d)
}

/// Any unit vector perpendicular to the unit `v`.
fn perpendicular(v: V) -> V {
    let a = if v[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    norm(cross(v, a)).unwrap_or([0.0, 1.0, 0.0])
}

/// The turn that brings `forward` back toward `toward` so they are at most
/// `max` radians apart (eased by `knee`): `(axis, angle)`, or `None` when
/// they already are.
fn aim_turn(forward: V, toward: V, max: f32, knee: f32) -> Option<(V, f32)> {
    let a = dot(forward, toward).clamp(-1.0, 1.0).acos();
    let eased = soft_limit(a, max, knee);
    if a - eased <= 0.0 {
        return None;
    }
    let axis = norm(cross(forward, toward)).unwrap_or_else(|| perpendicular(forward));
    Some((axis, a - eased))
}

/// The head's forward, up and right in LOCAL.
fn head_axes(head_q: [f32; 4]) -> (V, V, V) {
    (rotate(head_q, [0.0, 0.0, -1.0]), rotate(head_q, [0.0, 1.0, 0.0]), rotate(head_q, [1.0, 0.0, 0.0]))
}

/// The gun frame in LOCAL.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gun {
    pub grip_p: V,
    pub forward: V,
    pub up: V,
}

/// The hand's frame (grip position, aim forward and up, LOCAL) with the
/// limits applied, for the head at `head_p` with orientation `head_q`:
///
/// 1. the aim stays within [`AIM_MAX_DEG`] of the head's forward (past that
///    it is turned back toward it, the up turning with it);
/// 2. the roll about the aim, measured from the head's up, stays within
///    [`ROLL_MAX_DEG`];
/// 3. the grip stays below `eye + GRIP_ABOVE_EYE_M` and outside
///    [`EYE_RADIUS_M`] of the eyes (pushed out sideways, so it never lifts
///    over the ceiling).
///
/// A frame within every limit (past the knees) comes back unchanged. A frame
/// that is not usable comes back as it was.
pub fn limit_gun(head_p: V, head_q: [f32; 4], grip_p: V, forward: V, up: V) -> Gun {
    let raw = Gun { grip_p, forward, up };
    let (Some(f), Some(u)) = (norm(forward), norm(up)) else { return raw };
    if !head_p.iter().chain(&head_q).chain(&grip_p).all(|v| v.is_finite()) {
        return raw;
    }
    let (hf, hu, _) = head_axes(head_q);
    let (mut f, mut u) = (f, u);

    if let Some((axis, angle)) = aim_turn(f, hf, AIM_MAX_DEG.to_radians(), AIM_KNEE_DEG.to_radians()) {
        f = turn(f, axis, angle);
        u = turn(u, axis, angle);
    }

    // The head's up as seen from the aim: the roll's zero. Looking along the
    // head's up, the roll is measured from the head's back instead.
    let reference = norm(mad(hu, -dot(hu, f), f)).or_else(|| norm(mad(hf.map(|v| -v), dot(hf, f), f)));
    if let Some(r) = reference {
        let roll = dot(cross(r, u), f).atan2(dot(r, u));
        let eased = roll.signum() * soft_limit(roll.abs(), ROLL_MAX_DEG.to_radians(), ROLL_KNEE_DEG.to_radians());
        if eased != roll {
            u = turn(u, f, eased - roll);
        }
    }

    // The grip.
    let dy = soft_limit(grip_p[1] - head_p[1], GRIP_ABOVE_EYE_M, CEILING_KNEE_M);
    let (hx, hz) = (grip_p[0] - head_p[0], grip_p[2] - head_p[2]);
    let rho = hx.hypot(hz);
    let min = (EYE_RADIUS_M * EYE_RADIUS_M - dy * dy).max(0.0).sqrt();
    let rho2 = soft_floor(rho, min, EYE_KNEE_M.min(min));
    let dir = if rho > 1e-4 {
        [hx / rho, hz / rho]
    } else {
        // Straight above or below the eyes: out along where the head looks.
        let h = hf[0].hypot(hf[2]);
        if h > 1e-4 { [hf[0] / h, hf[2] / h] } else { [0.0, -1.0] }
    };
    let grip = [head_p[0] + dir[0] * rho2, head_p[1] + dy, head_p[2] + dir[1] * rho2];

    Gun { grip_p: grip, forward: f, up: norm(u).unwrap_or(up) }
}

fn quat_mul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    let (av, bv) = ([a[0], a[1], a[2]], [b[0], b[1], b[2]]);
    let c = cross(av, bv);
    let w = a[3] * b[3] - dot(av, bv);
    [a[3] * bv[0] + b[3] * av[0] + c[0], a[3] * bv[1] + b[3] * av[1] + c[1], a[3] * bv[2] + b[3] * av[2] + c[2], w]
}

/// The aim pose the shot is cast along: the hand's own, unless it points
/// behind the head: then turned back (eased) so it is within [`RAY_MAX_DEG`]
/// of the head's forward.
pub fn limit_ray(head_q: [f32; 4], aim_q: [f32; 4]) -> [f32; 4] {
    if !head_q.iter().chain(&aim_q).all(|v| v.is_finite()) {
        return aim_q;
    }
    let f = rotate(aim_q, [0.0, 0.0, -1.0]);
    let (hf, _, _) = head_axes(head_q);
    let Some((axis, angle)) = aim_turn(f, hf, RAY_MAX_DEG.to_radians(), RAY_KNEE_DEG.to_radians()) else {
        return aim_q;
    };
    let (s, c) = (angle / 2.0).sin_cos();
    let delta = [axis[0] * s, axis[1] * s, axis[2] * s, c];
    let q = quat_mul(delta, aim_q);
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n > 1e-6 { q.map(|v| v / n) } else { aim_q }
}

/// [`crate::hand_aim::gun_frame`] with the limits: the grip's offset from
/// the retail camera and the aim's forward and up in the world through the
/// rig heading `rig`. `head` is the head's `(orientation, position)` in
/// LOCAL; `None` leaves the hand's frame as it is.
pub fn gun_frame(rig: f32, head: Option<([f32; 4], V)>, grip_p: V, aim_q: [f32; 4]) -> (V, V, V) {
    let Some((head_q, head_p)) = head else { return crate::hand_aim::gun_frame(rig, grip_p, aim_q) };
    let g = limit_gun(
        head_p,
        head_q,
        grip_p,
        rotate(aim_q, [0.0, 0.0, -1.0]),
        rotate(aim_q, [0.0, 1.0, 0.0]),
    );
    let offset = crate::hand_aim::to_world(rig, g.grip_p).map(|v| v / frame_types::world_scale::unit_m());
    (offset, crate::hand_aim::to_world(rig, g.forward), crate::hand_aim::to_world(rig, g.up))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    const EYE: V = [0.0, 1.6, 0.0];
    const FWD: V = [0.0, 0.0, -1.0];
    const UP: V = [0.0, 1.0, 0.0];

    fn deg(d: f32) -> f32 {
        d.to_radians()
    }
    fn angle(a: V, b: V) -> f32 {
        dot(a, b).clamp(-1.0, 1.0).acos()
    }
    /// The roll of `up` about `f` from the head's up (ID head: +y).
    fn roll_of(f: V, u: V) -> f32 {
        let r = norm(mad(UP, -dot(UP, f), f)).unwrap();
        dot(cross(r, u), f).atan2(dot(r, u))
    }
    fn at_roll(r: f32) -> V {
        turn(UP, FWD, r)
    }
    fn grip_ok() -> V {
        [0.25, 1.3, -0.3]
    }

    #[test]
    fn the_soft_limit_is_continuous_monotone_and_reaches_its_limit() {
        let (l, k) = (1.0, 0.25);
        assert_eq!(soft_limit(0.5, l, k), 0.5);
        assert_eq!(soft_limit(2.0, l, k), l);
        let mut prev = soft_limit(0.0, l, k);
        for i in 1..=300 {
            let y = soft_limit(i as f32 * 0.01, l, k);
            assert!(y >= prev - 1e-6 && y - prev <= 0.0101, "{prev} -> {y}");
            assert!(y <= l + 1e-6);
            prev = y;
        }
    }

    #[test]
    fn a_hand_inside_every_limit_is_unchanged() {
        let f = norm([0.2, 0.0, -1.0]).unwrap();
        let g = limit_gun(EYE, ID, grip_ok(), f, turn(UP, f, deg(20.0)));
        assert_eq!(g.grip_p, grip_ok());
        assert_eq!(g.forward, f);
        assert!((roll_of(f, g.up) - deg(20.0)).abs() < 1e-4);
    }

    #[test]
    fn a_roll_of_180_is_held_at_70_either_way() {
        for sign in [1.0, -1.0] {
            let g = limit_gun(EYE, ID, grip_ok(), FWD, at_roll(sign * deg(180.0)));
            // Exactly 180 is the wrap: either side is 70 in size.
            let r = roll_of(g.forward, g.up);
            assert!((r.abs() - deg(70.0)).abs() < 1e-3, "{r}");
            let g = limit_gun(EYE, ID, grip_ok(), FWD, at_roll(sign * deg(179.0)));
            assert!((roll_of(g.forward, g.up) - sign * deg(70.0)).abs() < 1e-3);
            assert_eq!(g.forward, FWD, "the aim is untouched by the roll");
        }
        // Past the limit by a little: held too.
        let g = limit_gun(EYE, ID, grip_ok(), FWD, at_roll(deg(100.0)));
        assert!((roll_of(g.forward, g.up) - deg(70.0)).abs() < 1e-3);
    }

    #[test]
    fn the_roll_is_continuous_across_its_limit() {
        let mut prev = roll_of(FWD, limit_gun(EYE, ID, grip_ok(), FWD, at_roll(0.0)).up);
        for i in 1..=359 {
            let r = deg(i as f32 * 0.5);
            let g = limit_gun(EYE, ID, grip_ok(), FWD, at_roll(r));
            let out = roll_of(FWD, g.up);
            assert!(out >= prev - 1e-4 && out - prev <= deg(0.5) + 1e-4, "{prev} -> {out} at {}", i);
            assert!(out <= deg(70.0) + 1e-4);
            if r < deg(55.0) {
                assert!((out - r).abs() < 1e-4, "untouched below the knee");
            }
            prev = out;
        }
    }

    #[test]
    fn an_aim_behind_the_head_is_clamped_to_110() {
        let behind = [0.0, 0.0, 1.0];
        let g = limit_gun(EYE, ID, grip_ok(), behind, UP);
        assert!((angle(g.forward, FWD) - deg(110.0)).abs() < 1e-3, "{}", angle(g.forward, FWD).to_degrees());
        // Straight above and straight at the side are inside.
        let side = limit_gun(EYE, ID, grip_ok(), [1.0, 0.0, 0.0], UP);
        assert_eq!(side.forward, [1.0, 0.0, 0.0]);
    }

    #[test]
    fn the_aim_is_continuous_across_its_limit() {
        let mut prev = 0.0;
        for i in 0..=360 {
            let a = deg(i as f32 * 0.5);
            let f = [a.sin(), 0.0, -a.cos()];
            let g = limit_gun(EYE, ID, grip_ok(), f, UP);
            let out = angle(g.forward, FWD);
            assert!(out >= prev - 1e-4 && out - prev <= deg(0.5) + 1e-4, "{prev} -> {out}");
            assert!(out <= deg(110.0) + 1e-4);
            if a < deg(90.0) {
                assert!((out - a).abs() < 1e-4);
            }
            prev = out;
        }
    }

    #[test]
    fn the_ray_stays_the_hands_unless_it_points_behind_the_head() {
        let q = |a: f32| {
            let (s, c) = (a / 2.0).sin_cos();
            [0.0, s, 0.0, c] // turned left by a about up
        };
        for d in [0.0, 30.0, 60.0, 75.0] {
            assert_eq!(limit_ray(ID, q(deg(d))), q(deg(d)), "{d}");
        }
        let back = limit_ray(ID, q(deg(170.0)));
        let f = rotate(back, FWD);
        assert!((angle(f, FWD) - deg(90.0)).abs() < 1e-3, "{}", angle(f, FWD).to_degrees());
        // Continuous across the limit.
        let mut prev = 0.0;
        for i in 0..=360 {
            let a = deg(i as f32 * 0.5);
            let out = angle(rotate(limit_ray(ID, q(a)), FWD), FWD);
            assert!(out >= prev - 1e-4 && out - prev <= deg(0.5) + 1e-4, "{prev} -> {out}");
            prev = out;
        }
    }

    #[test]
    fn a_grip_inside_the_head_sphere_is_pushed_out_and_one_above_the_ceiling_is_lowered() {
        // On the eyes' level, 5 cm in front.
        let g = limit_gun(EYE, ID, [0.0, 1.6, -0.05], FWD, UP);
        let d = sub(g.grip_p, EYE);
        assert!(dot(d, d).sqrt() >= EYE_RADIUS_M - 1e-4, "{d:?}");
        assert!(g.grip_p[2] < -0.05, "pushed out forward");
        // Dead on the eyes: out along the gaze.
        let g = limit_gun(EYE, ID, EYE, FWD, UP);
        assert!(dot(sub(g.grip_p, EYE), sub(g.grip_p, EYE)).sqrt() >= EYE_RADIUS_M - 1e-4);
        // Above: lowered to eye + 0.10, outside the sphere.
        let g = limit_gun(EYE, ID, [0.0, 2.4, -0.5], FWD, UP);
        assert!((g.grip_p[1] - (EYE[1] + GRIP_ABOVE_EYE_M)).abs() < 1e-4);
        // Above and inside: lowered and still outside the sphere.
        let g = limit_gun(EYE, ID, [0.02, 1.9, 0.0], FWD, UP);
        let d = sub(g.grip_p, EYE);
        assert!(d[1] <= GRIP_ABOVE_EYE_M + 1e-4);
        assert!(dot(d, d).sqrt() >= EYE_RADIUS_M - 1e-4, "{d:?}");
        // A grip clear of both is unchanged.
        assert_eq!(limit_gun(EYE, ID, grip_ok(), FWD, UP).grip_p, grip_ok());
    }

    #[test]
    fn the_grip_is_continuous_across_the_sphere_and_the_ceiling() {
        // Walk a grip straight at the eyes along the gaze.
        let mut prev = limit_gun(EYE, ID, [0.0, 1.6, -0.5], FWD, UP).grip_p;
        for i in 1..=100 {
            let z = -0.5 + i as f32 * 0.005;
            let p = limit_gun(EYE, ID, [0.0, 1.6, z], FWD, UP).grip_p;
            let d = sub(p, EYE);
            assert!(dot(d, d).sqrt() >= EYE_RADIUS_M - 1e-4);
            assert!(dot(sub(p, prev), sub(p, prev)).sqrt() <= 0.0051, "{prev:?} -> {p:?}");
            prev = p;
        }
        // Lift a grip up past the ceiling.
        let mut prev = limit_gun(EYE, ID, [0.3, 1.5, -0.3], FWD, UP).grip_p;
        for i in 1..=100 {
            let y = 1.5 + i as f32 * 0.005;
            let p = limit_gun(EYE, ID, [0.3, y, -0.3], FWD, UP).grip_p;
            assert!(p[1] <= EYE[1] + GRIP_ABOVE_EYE_M + 1e-5);
            assert!(dot(sub(p, prev), sub(p, prev)).sqrt() <= 0.0051, "{prev:?} -> {p:?}");
            prev = p;
        }
    }

    #[test]
    fn an_unusable_frame_comes_back_as_it_was() {
        let g = limit_gun(EYE, ID, grip_ok(), [0.0; 3], UP);
        assert_eq!((g.forward, g.up), ([0.0; 3], UP));
        let g = limit_gun(EYE, ID, [f32::NAN, 0.0, 0.0], FWD, UP);
        assert!(g.grip_p[0].is_nan());
    }
}
