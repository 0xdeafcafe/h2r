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
//! An authored support palm admits the off hand. The tick filters the line
//! between the hands once and publishes it for both eyes. Shoulder weapons
//! place their authored stock contact on the right shoulder in LOCAL.
//!
//! Frames are OpenXR LOCAL (x right, y up, -z forward, metres).

use std::sync::Mutex;

use crate::hand_aim::rotate;

type V = [f32; 3];

fn tune() -> vr_tuning::HandAim {
    vr_tuning::get().hand_aim
}

/// The held gun's barrel, from its grip data.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gun {
    /// The muzzle's offset from the right fist in the controller's frame
    /// (x right, y up, -z forward), metres.
    pub muzzle: V,
    /// The left slot holds no weapon, so the left hand may steady this gun.
    pub left_free: bool,
    pub support: Option<Support>,
}

/// Authored contacts converted to offsets from the trigger palm, LOCAL metres.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    pub palm: V,
    pub shoulder: Option<V>,
    pub settle_s: f32,
}

impl Gun {
    /// The gun of a grip: contact `point`, barrel `axis` and `roll_deg`, and
    /// muzzle `tip`, all in the weapon's root frame in world units
    /// (`native_render::hand_pose::Grip`), `metres_per_unit` a unit long.
    /// `None` without a muzzle point or with an unusable axis.
    pub fn from_grip(point: V, tip: Option<V>, axis: V, roll_deg: f32, metres_per_unit: f32, left_free: bool, support: Option<Support>) -> Option<Self> {
        let tip = tip?;
        if !(metres_per_unit.is_finite() && metres_per_unit > 0.0) || !tip.iter().chain(&point).all(|v| v.is_finite()) {
            return None;
        }
        let [f, l, u] = barrel_frame(axis, roll_deg)?;
        let offset = |p| {
            let d = sub(p, point);
            [-dot(d, l), dot(d, u), -dot(d, f)].map(|v| v * metres_per_unit)
        };
        let support = support.map(|s| Support {
            palm: offset(s.palm),
            shoulder: s.shoulder.map(offset),
            settle_s: s.settle_s,
        });
        Some(Self { muzzle: offset(tip), left_free, support })
    }

    /// How far the muzzle stands ahead of the fist, metres.
    pub fn barrel_m(&self) -> f32 {
        -self.muzzle[2]
    }

    pub fn two_handed(&self) -> bool {
        self.left_free && self.support.is_some()
    }

    /// The direction in the controller's frame that the line between the
    /// hands lays the gun along: from the trigger palm (or the stock, for a
    /// shouldered gun) to the support palm. A launcher's support palm stands
    /// off the bore, so laying the bore itself on that line would aim it
    /// that far off where the hands point.
    pub fn support_axis(&self) -> V {
        self.support
            .and_then(|s| norm(sub(s.palm, s.shoulder.unwrap_or([0.0; 3]))))
            .unwrap_or([0.0, 0.0, -1.0])
    }

    /// Shoulder in LOCAL metres and the model contact relative to the trigger palm.
    pub fn shoulder_anchor(&self, head: Option<([f32; 4], V)>) -> Option<(V, V)> {
        let stock = self.support.and_then(|s| s.shoulder).filter(|_| self.left_free)?;
        let (head_q, head_p) = head?;
        let yaw = crate::hand_aim::head_heading(head_q)?;
        let metres = frame_types::world_scale::unit_m();
        let [forward, out, up] = vr_tuning::get().arm_ik.shoulder_in_head.map(|v| v * metres);
        let (s, c) = yaw.sin_cos();
        let shoulder = add(head_p, [out * c - forward * s, up, -out * s - forward * c]);
        Some((shoulder, stock))
    }

    pub fn grip_position(&self, head: Option<([f32; 4], V)>, right: V, q: [f32; 4]) -> V {
        self.shoulder_anchor(head).map_or(right, |(shoulder, stock)| sub(shoulder, rotate(q, stock)))
    }

    /// Place the trigger hand after the draw's head-relative aim and roll
    /// limits, so the final rotation also pivots about the shoulder.
    pub fn draw_frame(&self, rig: f32, head: Option<([f32; 4], V)>, right: V, q: [f32; 4]) -> (V, V, V) {
        let (grip, forward, up) = crate::hand_limits::gun_frame(rig, head, right, q);
        let Some((shoulder, stock)) = self.shoulder_anchor(head) else { return (grip, forward, up) };
        let shoulder = crate::hand_aim::to_world(rig, shoulder);
        let side = cross(forward, up);
        let metres = frame_types::world_scale::unit_m();
        let grip = std::array::from_fn(|i|
            (shoulder[i] - stock[0] * side[i] - stock[1] * up[i] + stock[2] * forward[i]) / metres);
        (grip, forward, up)
    }
}

/// The barrel's forward, left and up in the weapon's root frame, as
/// `hand_pose::place` has them: forward the axis, up the root's z turned by
/// the roll about forward. `None` for an axis with no direction.
pub fn barrel_frame(axis: V, roll_deg: f32) -> Option<[V; 3]> {
    let f = norm(axis)?;
    let l0 = norm(cross([0.0, 0.0, 1.0], f)).or_else(|| norm(cross([0.0, 1.0, 0.0], f)))?;
    let u0 = cross(f, l0);
    let (s, c) = roll_deg.to_radians().sin_cos();
    let up = [0, 1, 2].map(|i| c * u0[i] - s * l0[i]);
    let l = norm(cross(up, f))?;
    Some([f, l, cross(f, l)])
}

/// `to` from `from`, both in the world, as an offset in the root frame of a
/// gun drawn with its barrel along `forward` and its top to `up`.
pub fn in_root(from: V, to: V, forward: V, up: V, barrel: [V; 3]) -> V {
    let d = sub(to, from);
    let along = [dot(d, forward), dot(d, cross(up, forward)), dot(d, up)];
    std::array::from_fn(|i| (0..3).map(|n| along[n] * barrel[n][i]).sum())
}

/// Last supported orientation. Updated by the tick, read-only on a draw.
#[derive(Default, Debug, Clone, Copy)]
pub struct HeldAim {
    pub gun: Option<Gun>,
    pub orientation: Option<[f32; 4]>,
}

impl HeldAim {
    pub fn step(&mut self, gun: Option<Gun>, head: Option<([f32; 4], V)>, right: V, q: [f32; 4], left: Option<V>, dt: f32) -> [f32; 4] {
        let previous = self.orientation.filter(|_| self.gun == gun);
        self.gun = gun;
        self.orientation = None;
        let (Some(gun), Some(left)) = (gun, left) else { return q };
        let Some(support) = gun.support.filter(|_| gun.left_free) else { return q };
        // Test the controller's contact on acquisition, and the held gun's
        // contact too. Rolling the trigger wrist cannot knock the other palm
        // off a stock it is still touching.
        let at = previous.unwrap_or(q);
        let grip = gun.grip_position(head, right, at);
        let weight = fore_grip_weight(&gun, right, q, left)
            .max(fore_grip_weight(&gun, grip, at, left));
        // A shouldered gun pivots on the shoulder, so the left hand points it
        // from there; a held one from the trigger hand.
        let from = gun.shoulder_anchor(head).map_or(right, |(shoulder, _)| shoulder);
        let Some(line) = norm(sub(left, from)).filter(|_| weight > 0.0) else { return q };
        let target = along_line(q, gun.support_axis(), line, weight);
        let held = match previous {
            Some(prev) if support.settle_s > 0.0 => {
                let alpha = -(-dt / support.settle_s).exp_m1();
                // Follow the shortest quaternion arc, including through +/-180 degrees.
                let sign = if prev.iter().zip(target).map(|(a,b)| a*b).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
                normalised(std::array::from_fn(|i| prev[i] + alpha * (sign * target[i] - prev[i])))
            }
            _ => target,
        };
        self.orientation = Some(held);
        held
    }
}

static HELD: Mutex<HeldAim> = Mutex::new(HeldAim { gun: None, orientation: None });

pub fn publish(held: HeldAim) {
    *HELD.lock().unwrap_or_else(|e| e.into_inner()) = held;
}

pub fn held() -> HeldAim {
    *HELD.lock().unwrap_or_else(|e| e.into_inner())
}

/// The muzzle in LOCAL for a fist at `grip` held at orientation `q`.
pub fn muzzle(gun: &Gun, grip: V, q: [f32; 4]) -> V {
    add(grip, rotate(q, gun.muzzle))
}

/// The off-hand grip's distance to the authored palm. The full-lock radius
/// and release radius are physical metres, independent of weapon length.
pub fn fore_grip_weight(gun: &Gun, right: V, aim_q: [f32; 4], left: V) -> f32 {
    let Some(support) = gun.support.filter(|_| gun.left_free) else { return 0.0 };
    let t = tune();
    let distance = len(sub(left, add(right, rotate(aim_q, support.palm))));
    1.0 - smooth((distance - t.fore_grip_in_m) / (t.fore_grip_out_m - t.fore_grip_in_m))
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
    let Some(line) = norm(sub(left, right)) else { return aim_q };
    along_line(aim_q, gun.support_axis(), line, w)
}

/// `aim_q` turned so its `axis` (controller frame) leans onto `line` by `w`.
fn along_line(aim_q: [f32; 4], axis: V, line: V, w: f32) -> [f32; 4] {
    let f = rotate(aim_q, axis);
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
        Gun::from_grip(cm([1.0, -4.0, 2.0]), Some(cm([59.0, 0.0, 14.0])), [1.0, 0.0, 0.0], 0.0, 3.048, left_free,
            Some(Support { palm: cm([36.0, -4.0, 2.0]), shoulder: None, settle_s: 0.045 })).unwrap()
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
        assert!(Gun::from_grip([0.0; 3], None, [1.0, 0.0, 0.0], 0.0, 3.048, true, None).is_none(), "no muzzle point, no gun");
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
        let g = Gun::from_grip([0.0; 3], Some([0.0, 0.5 / 3.048, 0.0]), [0.0, 1.0, 0.0], 0.0, 3.048, true, None).unwrap();
        assert!(close(g.muzzle, [0.0, 0.0, -0.5], 1e-4), "{:?}", g.muzzle);
        // 90 degrees of roll about the barrel takes the root's up (0.1 m) to
        // the controller's side.
        let g = Gun::from_grip([0.0; 3], Some([0.5 / 3.048, 0.0, 0.1 / 3.048]), [1.0, 0.0, 0.0], 90.0, 3.048, true, None).unwrap();
        assert!((g.muzzle[2] + 0.5).abs() < 1e-4 && g.muzzle[1].abs() < 1e-4 && (g.muzzle[0].abs() - 0.1).abs() < 1e-4, "{:?}", g.muzzle);
    }

    #[test]
    fn a_place_beside_the_hand_is_found_on_the_gun_however_it_is_turned() {
        // Facing +y with the head up: left is -x.
        let (forward, up) = ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]);
        let plain = barrel_frame([1.0, 0.0, 0.0], 0.0).unwrap();
        let p = in_root([1.0, 1.0, 1.0], [0.9, 1.5, 1.2], forward, up, plain);
        assert!(close(p, [0.5, 0.1, 0.2], 1e-5), "{p:?}");
        // A gun modelled along its root's +y points the same way.
        let along_y = barrel_frame([0.0, 1.0, 0.0], 0.0).unwrap();
        let p = in_root([1.0, 1.0, 1.0], [0.9, 1.5, 1.2], forward, up, along_y);
        assert!(close(p, [-0.1, 0.5, 0.2], 1e-5), "{p:?}");
        // What is found is put back by the frame the shots use.
        let g = Gun::from_grip([0.0; 3], Some(p), [0.0, 1.0, 0.0], 0.0, 1.0, true, None).unwrap();
        assert!(close(g.muzzle, [-0.1, 0.2, -0.5], 1e-5), "{:?}", g.muzzle);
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
        let magnum = Gun::from_grip(cm([1.0, -4.0, -2.0]), Some(cm([17.0, 0.0, 8.0])), [1.0, 0.0, 0.0], 0.0, 3.048, true, None).unwrap();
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
    fn supported_aim_filters_heavies_more_and_reseeds_after_release() {
        let response = |tau| {
            let mut gun = battle_rifle(true);
            gun.support.as_mut().unwrap().settle_s = tau;
            let mut held = HeldAim::default();
            let at = add(GRIP, gun.support.unwrap().palm);
            let dt = 1.0 / 30.0;
            assert_eq!(held.step(Some(gun), None, GRIP, ID, Some(at), dt), ID);
            let moved = add(at, [0.05, 0.0, 0.0]);
            let q = held.step(Some(gun), None, GRIP, ID, Some(moved), dt);
            // The previous gun still meets the support palm through a wrist twist.
            held.step(Some(gun), None, GRIP, left(70.0), Some(moved), dt);
            assert!(held.orientation.is_some());
            assert_eq!(held.step(Some(gun), None, GRIP, ID, None, dt), ID);
            assert!(held.orientation.is_none());
            let fresh = held.step(Some(gun), None, GRIP, ID, Some(moved), dt);
            let axis = |q| rotate(q, [0.0, 0.0, -1.0])[0];
            assert!(axis(q) > 0.0 && axis(q) < axis(fresh));
            assert!(close(rotate(fresh, [0.0, 0.0, -1.0]), norm(sub(moved, GRIP)).unwrap(), 1e-5));
            axis(q)
        };
        assert!(response(0.12) < response(0.045));
    }

    /// The rocket launcher's grip data: its support palm stands 14 degrees
    /// left of and above the bore from the trigger palm.
    fn launcher(shoulder: bool) -> Gun {
        Gun::from_grip([0.105, -0.0164, -0.0295], Some([0.282, -0.0131, 0.0361]), [1.0, 0.0, 0.0], 0.0, 3.048, true,
            Some(Support { palm: [0.25, 0.02, -0.018], shoulder: shoulder.then_some([0.0; 3]), settle_s: 0.0 }))
            .unwrap()
    }

    #[test]
    fn hands_on_a_launchers_contacts_aim_its_bore_where_they_point() {
        for shouldered in [false, true] {
            let gun = launcher(shouldered);
            let mut held = HeldAim::default();
            // The hands on the authored contacts with the gun held level:
            // the bore stays level and straight ahead.
            let head = Some((ID, [0.0, 0.0, 0.0]));
            let grip = gun.grip_position(head, GRIP, ID);
            let left = add(grip, gun.support.unwrap().palm);
            let q = held.step(Some(gun), head, grip, ID, Some(left), 1.0 / 30.0);
            let bore = rotate(q, [0.0, 0.0, -1.0]);
            assert!(close(bore, [0.0, 0.0, -1.0], 1e-3), "shouldered {shouldered}: {bore:?}");
        }
    }

    #[test]
    fn the_stock_contact_stays_on_the_shoulder_when_the_hands_turn() {
        let mut gun = battle_rifle(true);
        let stock = [0.02, 0.1, 0.32];
        gun.support.as_mut().unwrap().shoulder = Some(stock);
        let head = Some((left(30.0), [0.1, 0.2, -0.3]));
        let anchor = add(gun.grip_position(head, GRIP, ID), stock);
        for q in [left(-30.0), left(45.0)] {
            let grip = gun.grip_position(head, GRIP, q);
            assert!(close(add(grip, rotate(q, stock)), anchor, 1e-5));
            assert!(close(muzzle(&gun, grip, q), add(anchor, rotate(q, sub(gun.muzzle, stock))), 1e-5));
        }
        let rig = 0.5;
        let (grip, forward, up) = gun.draw_frame(rig, head, GRIP, left(155.0));
        let metres = frame_types::world_scale::unit_m();
        let side = cross(forward, up);
        let drawn = std::array::from_fn(|i| grip[i] * metres + side[i] * stock[0] + up[i] * stock[1] - forward[i] * stock[2]);
        assert!(close(drawn, crate::hand_aim::to_world(rig, anchor), 1e-5));
        gun.left_free = false;
        assert_eq!(gun.grip_position(head, GRIP, ID), GRIP);
        assert_eq!(battle_rifle(true).grip_position(head, GRIP, ID), GRIP);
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
