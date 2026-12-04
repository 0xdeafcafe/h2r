//! Where the held gun points and where its shots start (docs/extensions/game/vr-head-look.md,
//! "Aiming from the gun"): the pure part.
//!
//! The first-person gun is drawn with its fist on the controller's grip and
//! its barrel along the controller's aim. Its muzzle is a point of the
//! weapon's grip data (`barrel.tip` of `content/vr/grips`), a little off the
//! barrel's axis, so a ray from the controller's own position runs beside the
//! bore. [`Gun`] holds that point in the controller's frame; [`muzzle`]
//! places it, and the shot's ray starts there.
//!
//! A long gun held in both hands points along the line between them: with the
//! off-hand's grip near the barrel ahead of the right fist, [`aim_q`] turns
//! the controller's orientation toward that line, by a weight that eases in
//! and out with the hand's distance from the barrel (no switch to jump
//! between). The drawn gun takes the same orientation, so the shot goes where
//! the gun is seen to point. Everything here is a function of the poses and
//! the tuning, nothing remembered.
//!
//! Frames are OpenXR LOCAL (x right, y up, -z forward, metres).

use std::sync::Mutex;

use crate::hand_aim::rotate;

type V = [f32; 3];

fn tune() -> frame_types::vr_tuning::HandAim {
    frame_types::vr_tuning::get().hand_aim
}

/// The held gun's barrel, from its grip data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gun {
    /// The muzzle's offset from the right fist in the controller's frame
    /// (x right, y up, -z forward), metres.
    pub muzzle: V,
    /// The left slot holds no weapon, so the left hand may steady this gun.
    pub left_free: bool,
}

impl Gun {
    /// The gun of a grip: contact `point`, barrel `axis` and `roll_deg`, and
    /// muzzle `tip`, all in the weapon's root frame in world units
    /// (`native_render::hand_pose::Grip`), `metres_per_unit` a unit long.
    /// `None` without a muzzle point or with an unusable axis.
    pub fn from_grip(point: V, tip: Option<V>, axis: V, roll_deg: f32, metres_per_unit: f32, left_free: bool) -> Option<Self> {
        let tip = tip?;
        if !(metres_per_unit.is_finite() && metres_per_unit > 0.0) || !tip.iter().chain(&point).all(|v| v.is_finite()) {
            return None;
        }
        // The barrel frame `hand_pose::place` builds: forward the axis, up
        // the root's z turned by the roll about forward.
        let f = norm(axis)?;
        let l0 = norm(cross([0.0, 0.0, 1.0], f)).or_else(|| norm(cross([0.0, 1.0, 0.0], f)))?;
        let u0 = cross(f, l0);
        let (s, c) = roll_deg.to_radians().sin_cos();
        let up = [0, 1, 2].map(|i| c * u0[i] - s * l0[i]);
        let l = norm(cross(up, f))?;
        let u = cross(f, l);
        let d = sub(tip, point);
        let (fc, lc, uc) = (dot(d, f), dot(d, l), dot(d, u));
        // The weapon's left is the controller's -x.
        let muzzle = [-lc, uc, -fc].map(|v| v * metres_per_unit);
        Some(Self { muzzle, left_free })
    }

    /// How far the muzzle stands ahead of the fist, metres.
    pub fn barrel_m(&self) -> f32 {
        -self.muzzle[2]
    }

    /// Whether the gun is long enough, and the left hand free, to be steadied
    /// by the off-hand (`hand_aim.two_hand_min_barrel_m`).
    pub fn two_handed(&self) -> bool {
        self.left_free && self.barrel_m() >= tune().two_hand_min_barrel_m
    }
}

static GUN: Mutex<Option<Gun>> = Mutex::new(None);

/// The gun the tick found in the right hand, for the draw's
/// [`aim_q`] (`None` with none, or once hand aim ends).
pub fn set_gun(gun: Option<Gun>) {
    *GUN.lock().unwrap_or_else(|e| e.into_inner()) = gun;
}

/// The gun last set.
pub fn gun() -> Option<Gun> {
    *GUN.lock().unwrap_or_else(|e| e.into_inner())
}

/// The muzzle in LOCAL for a fist at `grip` held at orientation `q`.
pub fn muzzle(gun: &Gun, grip: V, q: [f32; 4]) -> V {
    add(grip, rotate(q, gun.muzzle))
}

/// How far the off-hand is on the barrel, 0 to 1: it is near the line of the
/// barrel from the right fist, and ahead of the fist but not past the muzzle.
/// Each edge eases by a smoothstep (`hand_aim.fore_grip_in_m` and
/// `fore_grip_out_m` across the barrel, `fore_min_ahead_m` and `fore_fade_m`
/// along it). 0 for a gun that is not [`two_handed`](Gun::two_handed).
pub fn fore_grip_weight(gun: &Gun, right: V, aim_q: [f32; 4], left: V) -> f32 {
    if !gun.two_handed() {
        return 0.0;
    }
    let t = tune();
    let f = rotate(aim_q, [0.0, 0.0, -1.0]);
    let rel = sub(left, right);
    let ahead = dot(rel, f);
    let perp = len(sub(rel, f.map(|v| v * ahead)));
    let across = 1.0 - smooth((perp - t.fore_grip_in_m) / (t.fore_grip_out_m - t.fore_grip_in_m).max(1e-4));
    let from = smooth((ahead - t.fore_min_ahead_m) / t.fore_fade_m.max(1e-4));
    let to = 1.0 - smooth((ahead - gun.barrel_m()) / t.fore_fade_m.max(1e-4));
    (across * from * to).clamp(0.0, 1.0)
}

/// The orientation the gun is held and aimed at: the controller's `aim_q`,
/// turned by the shortest arc toward the line from the right fist `right` to
/// the left `left` by [`fore_grip_weight`]. `aim_q` itself with no gun, no
/// off-hand or no weight.
pub fn aim_q(gun: Option<&Gun>, right: V, aim_q: [f32; 4], left: Option<V>) -> [f32; 4] {
    let (Some(gun), Some(left)) = (gun, left) else { return aim_q };
    let w = fore_grip_weight(gun, right, aim_q, left);
    if w <= 0.0 {
        return aim_q;
    }
    let f = rotate(aim_q, [0.0, 0.0, -1.0]);
    let Some(line) = norm(sub(left, right)) else { return aim_q };
    let Some(want) = norm([0, 1, 2].map(|i| f[i] * (1.0 - w) + line[i] * w)) else { return aim_q };
    qmul(arc(f, want), normalised(aim_q))
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn normalised(q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 1e-6 { q.map(|x| x / n) } else { [0.0, 0.0, 0.0, 1.0] }
}

/// The rotation by the shortest arc from unit `a` to unit `b`.
fn arc(a: V, b: V) -> [f32; 4] {
    let d = dot(a, b);
    if d < -0.9999 {
        // Opposite: a half turn about anything across `a`.
        let axis = norm(cross(a, [1.0, 0.0, 0.0])).or_else(|| norm(cross(a, [0.0, 1.0, 0.0]))).unwrap_or([0.0, 1.0, 0.0]);
        return [axis[0], axis[1], axis[2], 0.0];
    }
    let c = cross(a, b);
    normalised([c[0], c[1], c[2], 1.0 + d])
}

/// The Hamilton product: the rotation by `b` first, then by `a`.
fn qmul(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn len(a: V) -> f32 {
    dot(a, a).sqrt()
}
fn norm(a: V) -> Option<V> {
    let l = len(a);
    (l.is_finite() && l > 1e-9).then(|| a.map(|v| v / l))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
    const GRIP: V = [0.2, -0.3, -0.3];

    fn close(a: V, b: V, eps: f32) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < eps)
    }

    /// The battle rifle's measured contact (1, -4, 2) cm and muzzle
    /// (59, 0, 14) cm, in world units of 3.048 m.
    fn battle_rifle(left_free: bool) -> Gun {
        let cm = |v: [f32; 3]| v.map(|c| c / 304.8);
        Gun::from_grip(cm([1.0, -4.0, 2.0]), Some(cm([59.0, 0.0, 14.0])), [1.0, 0.0, 0.0], 0.0, 3.048, left_free).unwrap()
    }

    /// A rotation of `deg` degrees left about up.
    fn left(deg: f32) -> [f32; 4] {
        let h = deg.to_radians() / 2.0;
        [0.0, h.sin(), 0.0, h.cos()]
    }

    #[test]
    fn the_muzzle_stands_where_the_grip_data_puts_it_in_the_controllers_frame() {
        let g = battle_rifle(true);
        // 58 cm ahead, 12 cm above, 4 cm to the left of the fist.
        assert!(close(g.muzzle, [-0.04, 0.12, -0.58], 1e-4), "{:?}", g.muzzle);
        assert!((g.barrel_m() - 0.58).abs() < 1e-4);
        assert!(Gun::from_grip([0.0; 3], None, [1.0, 0.0, 0.0], 0.0, 3.048, true).is_none(), "no muzzle point, no gun");
    }

    #[test]
    fn the_barrel_ray_starts_at_the_muzzle_and_runs_beside_the_controllers() {
        let g = battle_rifle(true);
        // Held level: the muzzle is ahead of and above the fist.
        let m = muzzle(&g, GRIP, ID);
        assert!(close(m, [0.16, -0.18, -0.88], 1e-4), "{m:?}");
        // Turned 90 degrees left, the offset turns with the gun: 58 cm along
        // -x, 12 cm up, and the 4 cm of left becomes 4 cm toward +z.
        let m = muzzle(&g, GRIP, left(90.0));
        assert!(close(m, [GRIP[0] - 0.58, GRIP[1] + 0.12, GRIP[2] + 0.04], 1e-4), "{m:?}");
        // Both rays point the same way; the barrel's is the controller's
        // shifted by the muzzle's distance from the axis.
        let forward = rotate(left(90.0), [0.0, 0.0, -1.0]);
        let rel = sub(m, GRIP);
        let across = len(sub(rel, forward.map(|v| v * dot(rel, forward))));
        assert!((across - 0.04f32.hypot(0.12)).abs() < 1e-4, "{across}");
    }

    #[test]
    fn the_barrel_axis_and_roll_turn_the_muzzle_offset() {
        // A muzzle 0.5 m along the barrel with the barrel along the root's +y
        // (left): in the controller's frame it is still straight ahead.
        let g = Gun::from_grip([0.0; 3], Some([0.0, 0.5 / 3.048, 0.0]), [0.0, 1.0, 0.0], 0.0, 3.048, true).unwrap();
        assert!(close(g.muzzle, [0.0, 0.0, -0.5], 1e-4), "{:?}", g.muzzle);
        // 90 degrees of roll about the barrel takes the root's up (0.1 m) to
        // the controller's side.
        let g = Gun::from_grip([0.0; 3], Some([0.5 / 3.048, 0.0, 0.1 / 3.048]), [1.0, 0.0, 0.0], 90.0, 3.048, true).unwrap();
        assert!((g.muzzle[2] + 0.5).abs() < 1e-4 && g.muzzle[1].abs() < 1e-4 && (g.muzzle[0].abs() - 0.1).abs() < 1e-4, "{:?}", g.muzzle);
    }

    #[test]
    fn a_hand_on_the_barrel_aims_along_the_line_between_the_hands() {
        let g = battle_rifle(true);
        let hand = [GRIP[0] - 0.05, GRIP[1] + 0.03, GRIP[2] - 0.35];
        let line = norm(sub(hand, GRIP)).unwrap();
        let q = aim_q(Some(&g), GRIP, ID, Some(hand));
        assert!(close(rotate(q, [0.0, 0.0, -1.0]), line, 1e-4), "forward is the line");
        // The roll is kept: the gun's up stays on the side of the hand's up.
        assert!(rotate(q, [0.0, 1.0, 0.0])[1] > 0.98);
        // The rotation is unit and a pure turn of the hand's own frame.
        assert!((q.iter().map(|v| v * v).sum::<f32>() - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_line_is_not_used_without_a_long_gun_a_free_hand_or_a_hand_on_the_barrel() {
        let hand = [GRIP[0] - 0.05, GRIP[1] + 0.03, GRIP[2] - 0.35];
        let q = left(10.0);
        assert_eq!(aim_q(Some(&battle_rifle(false)), GRIP, q, Some(hand)), q, "a weapon in the left slot");
        assert_eq!(aim_q(Some(&battle_rifle(true)), GRIP, q, None), q, "no left hand");
        assert_eq!(aim_q(None, GRIP, q, Some(hand)), q, "no gun data");
        let far = [GRIP[0] - 0.5, GRIP[1], GRIP[2] - 0.35];
        assert_eq!(aim_q(Some(&battle_rifle(true)), GRIP, ID, Some(far)), ID, "a hand off to the side");
        let behind = [GRIP[0], GRIP[1], GRIP[2] + 0.1];
        assert_eq!(aim_q(Some(&battle_rifle(true)), GRIP, ID, Some(behind)), ID, "a hand behind the fist");
        let past = [GRIP[0], GRIP[1], GRIP[2] - 1.0];
        assert_eq!(aim_q(Some(&battle_rifle(true)), GRIP, ID, Some(past)), ID, "a hand past the muzzle");
        // A pistol's barrel is too short to be steadied.
        let cm = |v: [f32; 3]| v.map(|c| c / 304.8);
        let magnum = Gun::from_grip(cm([1.0, -4.0, -2.0]), Some(cm([17.0, 0.0, 8.0])), [1.0, 0.0, 0.0], 0.0, 3.048, true).unwrap();
        assert!(!magnum.two_handed());
        assert_eq!(aim_q(Some(&magnum), GRIP, ID, Some(hand)), ID);
    }

    #[test]
    fn the_hand_leaving_the_barrel_eases_the_aim_back_a_little_at_a_time() {
        let g = battle_rifle(true);
        // Slide the off-hand away from the barrel 0.5 mm at a time: the
        // aimed direction never steps by more than half a degree.
        let mut last = rotate(aim_q(Some(&g), GRIP, ID, Some([GRIP[0], GRIP[1], GRIP[2] - 0.35])), [0.0, 0.0, -1.0]);
        let mut weights = vec![];
        for n in 1..=700 {
            let x = GRIP[0] - 0.0005 * n as f32;
            let hand = [x, GRIP[1], GRIP[2] - 0.35];
            let now = rotate(aim_q(Some(&g), GRIP, ID, Some(hand)), [0.0, 0.0, -1.0]);
            let step = dot(last, now).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(step < 0.5, "step {step} at {n}");
            last = now;
            weights.push(fore_grip_weight(&g, GRIP, ID, hand));
        }
        assert!(weights.windows(2).all(|w| w[1] <= w[0] + 1e-6), "the weight only falls as the hand moves away");
        assert_eq!(weights[0], 1.0, "on the barrel the line is the whole aim");
        assert_eq!(*weights.last().unwrap(), 0.0, "off the barrel, the controller's own aim");
    }

    #[test]
    fn the_arc_rotation_and_product_follow_their_conventions() {
        let a = [0.0, 0.0, -1.0];
        let b = norm([1.0, 1.0, -1.0]).unwrap();
        assert!(close(rotate(arc(a, b), a), b, 1e-5));
        // qmul(a, b) turns by b first.
        let q = qmul(left(90.0), [(0.5f32).sin(), 0.0, 0.0, (0.5f32).cos()]);
        let by_parts = rotate(left(90.0), rotate([(0.5f32).sin(), 0.0, 0.0, (0.5f32).cos()], [0.0, 0.0, -1.0]));
        assert!(close(rotate(q, [0.0, 0.0, -1.0]), by_parts, 1e-5));
        let opposite = arc([0.0, 0.0, -1.0], [0.0, 0.0, 1.0]);
        assert!(close(rotate(opposite, [0.0, 0.0, -1.0]), [0.0, 0.0, 1.0], 1e-5));
    }
}
