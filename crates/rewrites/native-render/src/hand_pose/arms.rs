//! The first-person arms posed from the tracked hands: each arm a two-bone
//! IK chain (`*_upperarm`, `*_forearm`, `*_hand`) from a shoulder the head
//! sets to its hand, the bone lengths the arms model's own posed bones, and
//! the retail animation laid on top (docs/extensions/game/vr-head-look.md,
//! "Arms from the hands"). Render only: nothing here reaches the sim.
//!
//! Frames are world frames unless named; "retail space" is the pose the
//! guest made, before the placement's `x` moves it to the hand.

use frame_scene::NodeMatrix;
use frame_types::vr_tuning::ArmIk;

use super::{cross, frame, inverse, norm, Placement, Side};

type V = [f32; 3];

fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V, s: f32) -> V {
    a.map(|v| v * s)
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

fn finite(v: V) -> bool {
    v.iter().all(|x| x.is_finite())
}

/// `m` without its scale: the rigid frame of a posed node.
fn rigid(m: &NodeMatrix) -> NodeMatrix {
    NodeMatrix { scale: 1.0, ..*m }
}

/// One solved arm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TwoBone {
    pub elbow: V,
    /// The hand's place: the target, or the nearest point the arm reaches.
    pub wrist: V,
    /// The bone lengths drawn, stretched up to `stretch_max` for a far target.
    pub upper: f32,
    pub fore: f32,
    /// The bend plane's normal, `pole x reach` (unit).
    pub normal: V,
    /// The target was out of reach (past the stretch) or inside the
    /// shortest fold: the wrist stops short of it.
    pub clamped: bool,
}

/// The component of `v` across `dir` (unit), or any direction across `dir`
/// when `v` lies along it.
fn across(v: V, dir: V) -> V {
    norm(sub(v, scale(dir, dot(v, dir))))
        .or_else(|| norm(cross(dir, [0.0, 0.0, 1.0])))
        .or_else(|| norm(cross(dir, [1.0, 0.0, 0.0])))
        .unwrap_or([0.0, 1.0, 0.0])
}

/// Solves a two-bone chain from `shoulder` toward `target`: bones `upper`
/// and `fore` long, the elbow in the plane of the reach and `pole`, on the
/// pole's side. A target farther than `max_reach` of the arm's length
/// stretches the bones by up to `stretch_max`, then the wrist stops on the
/// line to the target; one nearer than the shortest fold stops there.
pub fn solve_two_bone(shoulder: V, target: V, upper: f32, fore: f32, pole: V, max_reach: f32, stretch_max: f32) -> Option<TwoBone> {
    if !(upper > 1e-6 && fore > 1e-6 && upper.is_finite() && fore.is_finite()) || ![shoulder, target, pole].iter().all(|v| finite(*v)) {
        return None;
    }
    let d = sub(target, shoulder);
    let distance = length(d);
    let dir = norm(d).or_else(|| norm(pole))?;
    let wanted = distance / ((upper + fore) * max_reach);
    let stretch = wanted.clamp(1.0, stretch_max.max(1.0));
    let (upper, fore) = (upper * stretch, fore * stretch);
    // A stretch inside the limit reaches the target by construction (its
    // rounding must not call that a clamp).
    let longest = if wanted <= stretch_max { ((upper + fore) * max_reach).max(distance) } else { (upper + fore) * max_reach };
    let shortest = ((upper - fore).abs() * 1.001).max(1e-5).min(longest);
    let reach = distance.clamp(shortest, longest);
    let a = (upper * upper - fore * fore + reach * reach) / (2.0 * reach);
    let h = (upper * upper - a * a).max(0.0).sqrt();
    let p = across(pole, dir);
    let elbow = add(add(shoulder, scale(dir, a)), scale(p, h));
    let wrist = if reach == distance { target } else { add(shoulder, scale(dir, reach)) };
    Some(TwoBone { elbow, wrist, upper, fore, normal: norm(cross(p, dir))?, clamped: reach != distance })
}

/// The body under `head`: the head's yaw only (world +z up), at the head.
/// Looking straight up or down, the head's up gives the heading.
pub fn body_frame(head: &NodeMatrix) -> Option<NodeMatrix> {
    let flat = |v: V| [v[0], v[1], 0.0];
    let heading = if head.forward[2].abs() < 0.99 {
        flat(head.forward)
    } else if head.forward[2] < 0.0 {
        flat(head.up)
    } else {
        flat(scale(head.up, -1.0))
    };
    frame(heading, [0.0, 0.0, 1.0], head.position)
}

/// `[forward, out, up]` of side `left` in a frame whose second axis is left.
fn sided(v: V, left: bool) -> V {
    [v[0], if left { v[1] } else { -v[1] }, v[2]]
}

/// The shoulder of side `left`: `shoulder_in_head` in the levelled body,
/// then pushed back along the head's forward until it stands
/// `shoulder_behind_eye` behind the eye plane, so it is never in view.
pub fn shoulder(head: &NodeMatrix, left: bool, t: &ArmIk) -> Option<V> {
    let body = body_frame(head)?;
    let forward = norm(head.forward)?;
    let at = body.point(sided(t.shoulder_in_head, left));
    let ahead = dot(sub(at, head.position), forward);
    Some(if ahead > -t.shoulder_behind_eye { sub(at, scale(forward, ahead + t.shoulder_behind_eye)) } else { at })
}

/// The elbow's pole for side `left`: `elbow_pole` in the body frame, turned
/// by `pole_bias` toward the hand's down (`hand_up` negated).
pub fn pole(body: &NodeMatrix, left: bool, hand_up: Option<V>, t: &ArmIk) -> V {
    let base = norm(body.vector(sided(t.elbow_pole, left))).unwrap_or([0.0, 0.0, -1.0]);
    match hand_up.and_then(norm) {
        Some(up) => norm(add(scale(base, 1.0 - t.pole_bias), scale(up, -t.pole_bias))).unwrap_or(base),
        None => base,
    }
}

/// The unit quaternion `[x, y, z, w]` of `m`'s axes.
fn quat(m: &NodeMatrix) -> [f32; 4] {
    let (f, l, u) = (m.forward, m.left, m.up);
    let (m00, m01, m02, m10, m11, m12, m20, m21, m22) = (f[0], l[0], u[0], f[1], l[1], u[1], f[2], l[2], u[2]);
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let s = (trace + 1.0).sqrt() * 2.0;
        [(m21 - m12) / s, (m02 - m20) / s, (m10 - m01) / s, 0.25 * s]
    } else if m00 > m11 && m00 > m22 {
        let s = (1.0 + m00 - m11 - m22).sqrt() * 2.0;
        [0.25 * s, (m01 + m10) / s, (m02 + m20) / s, (m21 - m12) / s]
    } else if m11 > m22 {
        let s = (1.0 + m11 - m00 - m22).sqrt() * 2.0;
        [(m01 + m10) / s, 0.25 * s, (m12 + m21) / s, (m02 - m20) / s]
    } else {
        let s = (1.0 + m22 - m00 - m11).sqrt() * 2.0;
        [(m02 + m20) / s, (m12 + m21) / s, 0.25 * s, (m10 - m01) / s]
    };
    unit_quat(q)
}

fn unit_quat(q: [f32; 4]) -> [f32; 4] {
    let n = q.iter().map(|v| v * v).sum::<f32>().sqrt();
    if n.is_finite() && n > 1e-9 { q.map(|v| v / n) } else { [0.0, 0.0, 0.0, 1.0] }
}

fn rotate(q: [f32; 4], v: V) -> V {
    let u = [q[0], q[1], q[2]];
    let t = scale(cross(u, v), 2.0);
    add(add(v, scale(t, q[3])), cross(u, t))
}

/// The frame of quaternion `q` at `position`, scale 1.
fn of_quat(q: [f32; 4], position: V) -> NodeMatrix {
    NodeMatrix { scale: 1.0, forward: rotate(q, [1.0, 0.0, 0.0]), left: rotate(q, [0.0, 1.0, 0.0]), up: rotate(q, [0.0, 0.0, 1.0]), position }
}

/// `a` toward `b` by `t`, the short way.
fn nlerp(a: [f32; 4], b: [f32; 4], t: f32) -> [f32; 4] {
    let sign = if a.iter().zip(&b).map(|(x, y)| x * y).sum::<f32>() < 0.0 { -1.0 } else { 1.0 };
    unit_quat(std::array::from_fn(|i| a[i] * (1.0 - t) + b[i] * sign * t))
}

/// One retail motion laid on a tracked pose: the retail frame (in the
/// retail camera's frame) against its rest, a slow follower of it. A motion
/// quicker than `layer_settle_s` (a recoil, a melee, a throw, a switch)
/// shows as the frame's departure from the rest; a held pose becomes the
/// rest and fades out.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layer {
    rest: Option<NodeMatrix>,
}

impl Layer {
    /// Takes the newest retail frame `sample` (rigid, retail camera frame)
    /// `dt` seconds after the last. Returns the rest it was read against
    /// and the motion, in the rest's own frame, weighted by `weight` and
    /// limited to `layer_max` of travel: identity on the first sample.
    pub fn step(&mut self, sample: &NodeMatrix, dt: f32, weight: f32, t: &ArmIk) -> (NodeMatrix, NodeMatrix) {
        let sample = rigid(sample);
        if !sample.is_finite() {
            return (self.rest.unwrap_or(NodeMatrix::IDENTITY), NodeMatrix::IDENTITY);
        }
        let Some(rest) = self.rest else {
            self.rest = Some(sample);
            return (sample, NodeMatrix::IDENTITY);
        };
        let delta = inverse(&rest).compose(&sample);
        let mut moved = scale(delta.position, weight);
        let travel = length(moved);
        if travel > t.layer_max {
            moved = scale(moved, t.layer_max / travel);
        }
        let motion = of_quat(nlerp([0.0, 0.0, 0.0, 1.0], quat(&delta), weight), moved);
        let alpha = 1.0 - (-dt.clamp(0.0, 0.25) / t.layer_settle_s).exp();
        let position = std::array::from_fn(|i| rest.position[i] + (sample.position[i] - rest.position[i]) * alpha);
        self.rest = Some(of_quat(nlerp(quat(&rest), quat(&sample), alpha), position));
        (rest, motion)
    }

    pub fn clear(&mut self) {
        self.rest = None;
    }
}

/// Whether `m` moves nothing (to within rounding).
pub fn is_identity(m: &NodeMatrix) -> bool {
    let q = quat(m);
    length(m.position) < 1e-6 && length([q[0], q[1], q[2]]) < 1e-6
}

/// The motion `layer` (in the gun's own grip frame) laid on `placement`:
/// the grip turns and moves by it about the tracked grip, so the gun kicks
/// and swings at the hand as the retail gun does in the camera.
pub fn layer_gun(placement: &Placement, layer: &NodeMatrix) -> Placement {
    if is_identity(layer) {
        return *placement;
    }
    let at_hand = placement.x.compose(&placement.retail_grip);
    placement.moved_by(&at_hand.compose(layer).compose(&inverse(&at_hand)))
}

/// A free (gunless) hand at a controller: the wrist `wrist_from_grip` from
/// the grip, the hand's turn the retail rest's turn in the camera
/// (`rest_in_camera`) carried by the controller as if it were the camera,
/// then the retail motion `layer` in the hand's frame; the node's `scale`.
pub fn free_hand(controller: &NodeMatrix, rest_in_camera: &NodeMatrix, layer: &NodeMatrix, left: bool, scale: f32, t: &ArmIk) -> NodeMatrix {
    let controller = rigid(controller);
    let wrist = controller.point(sided(t.wrist_from_grip, left));
    let turned = controller.compose(&NodeMatrix { position: [0.0; 3], ..rigid(rest_in_camera) });
    let at = NodeMatrix { position: wrist, ..turned }.compose(layer);
    NodeMatrix { scale, ..at }
}

/// Where the off hand of a single gun goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Hold {
    /// Not posed: the arm keeps the retail pose at the gun (no tracked
    /// left hand on a one-handed gun).
    #[default]
    Retail,
    /// On a gun: the right hand, or a dual-wielded left gun's hand.
    Gun,
    /// On the fore-grip of a two-handed gun: where the retail animation
    /// puts the left hand on the gun (so a reload or a pump still moves it).
    ForeGrip,
    /// At the tracked left controller, the retail motion laid on.
    Free,
}

/// What the arms are posed from, for one arms model this extract.
#[derive(Clone, Copy, Debug)]
pub struct Scene {
    /// Retail space to the world at the hands (the right gun's placement).
    pub x: NodeMatrix,
    /// The tracked head.
    pub head: NodeMatrix,
    /// The tracked left controller's grip frame, if tracked.
    pub left_controller: Option<NodeMatrix>,
    /// The right controller's up, the gun's up.
    pub right_up: Option<V>,
    /// The left nodes already stand at the dual-wielded left gun.
    pub dual: bool,
    pub support_engaged: bool,
    pub support_blocked: bool,
    /// Artist's displacement of the animated support palm, in world axes.
    pub support_offset: Option<V>,
    /// The free left hand's retail rest and motion ([`Layer::step`] on
    /// `l_hand` in the retail camera's frame).
    pub left_rest: NodeMatrix,
    pub left_layer: NodeMatrix,
    /// Each arm is drawn (its policy does not hide it).
    pub left_drawn: bool,
    pub right_drawn: bool,
}

/// Which arms the IK posed, and where the off hand went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Posed {
    pub left: bool,
    pub right: bool,
    pub left_hold: Hold,
    /// A solved arm could not reach its hand, which stopped short.
    pub clamped: bool,
}

/// An arm's bones, by node index.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Chain {
    upper: usize,
    fore: usize,
    hand: usize,
}

fn chain(sides: &[Option<Side>], left: bool) -> Option<Chain> {
    let find = |want: Side| sides.iter().position(|s| *s == Some(want));
    let (u, f, h) = if left { (Side::LeftUpper, Side::LeftFore, Side::LeftHand) } else { (Side::RightUpper, Side::RightFore, Side::RightHand) };
    Some(Chain { upper: find(u)?, fore: find(f)?, hand: find(h)? })
}

/// The bend normal of a posed chain, `fallback` for a straight one.
fn bend(s: V, e: V, w: V, fallback: V) -> V {
    let (a, b) = (sub(e, s), sub(w, e));
    let n = cross(a, b);
    if length(n) > 1e-4 * length(a) * length(b) { n } else { fallback }
}

/// The placed idle or animated palm on the actual first-person skeleton.
pub(super) fn palm_centre(nodes: &[NodeMatrix], sides: &[Option<Side>], x: &NodeMatrix) -> Option<V> {
    let mut sum = [0.0; 3];
    let mut count = 0;
    for (node, side) in nodes.iter().zip(sides) {
        if *side == Some(Side::LeftFingerRoot) {
            sum = add(sum, node.position);
            count += 1;
        }
    }
    (count > 0).then(|| x.point(scale(sum, 1.0 / count as f32)))
}

/// The left hand's target for a single gun: the retail hand on the gun
/// (`on_gun`), or the free hand at the controller.
fn left_hold(scene: &Scene, t: &ArmIk, on_gun: &NodeMatrix, right_hand: Option<V>) -> (Hold, Option<NodeMatrix>) {
    let mut target = *on_gun;
    if let Some(delta) = scene.support_offset {
        target.position = add(target.position, delta);
    }
    let two_handed = scene.support_offset.is_some() || right_hand.is_some_and(|r| length(sub(on_gun.position, r)) < t.two_hand_span);
    match scene.left_controller {
        Some(c) => {
            let free = free_hand(&c, &scene.left_rest, &scene.left_layer, true, on_gun.scale, t);
            let at_wrist = rigid(&c).point(sided(t.wrist_from_grip, true));
            if !scene.support_blocked && two_handed &&
                (scene.support_engaged || length(sub(at_wrist, target.position)) <= t.fore_grip_reach) {
                (Hold::ForeGrip, Some(target))
            } else {
                (Hold::Free, Some(free))
            }
        }
        None if two_handed && !scene.support_blocked => (Hold::ForeGrip, Some(target)),
        None => (Hold::Retail, None),
    }
}

/// Poses the arms model's `nodes` (retail space, the dual wield's left arm
/// already at its gun) so each drawn arm reaches its hand from its
/// shoulder; the nodes stay in retail space, so the placement's `x` still
/// takes them to the hand. A side without the three named bones, or not
/// drawn, keeps its pose.
pub fn pose_with(scene: &Scene, t: &ArmIk, nodes: &mut [NodeMatrix], sides: &[Option<Side>]) -> Posed {
    let mut posed = Posed::default();
    if !t.enabled || !scene.x.is_finite() {
        return posed;
    }
    let Some(body) = body_frame(&scene.head) else { return posed };
    let back = inverse(&scene.x);
    let world = |n: &NodeMatrix| scene.x.compose(n);
    let right_chain = chain(sides, false);
    let right_hand = right_chain.and_then(|c| nodes.get(c.hand)).map(|n| world(n).position);
    for left in [false, true] {
        let drawn = if left { scene.left_drawn } else { scene.right_drawn };
        let Some(c) = chain(sides, left).filter(|_| drawn) else { continue };
        let get = |i: usize| nodes.get(i).map(world);
        let (Some(upper), Some(fore), Some(hand)) = (get(c.upper), get(c.fore), get(c.hand)) else { continue };
        let (hold, target, up) = if !left {
            (Hold::Gun, Some(hand), scene.right_up)
        } else if scene.dual {
            (Hold::Gun, Some(hand), scene.left_controller.map(|c| c.up))
        } else {
            let (hold, target) = left_hold(scene, t, &hand, right_hand);
            let up = if hold == Hold::Free { scene.left_controller.map(|c| c.up) } else { scene.right_up };
            (hold, target, up)
        };
        if left {
            posed.left_hold = hold;
        }
        let Some(target) = target.filter(NodeMatrix::is_finite) else { continue };
        let Some(s) = shoulder(&scene.head, left, t) else { continue };
        let (s0, e0, w0) = (upper.position, fore.position, hand.position);
        let Some(arm) = solve_two_bone(s, target.position, length(sub(e0, s0)), length(sub(w0, e0)), pole(&body, left, up, t), t.max_reach, t.stretch_max) else { continue };
        // A locked gun contact owns the wrist. If the stock puts that
        // contact beyond the arm's stretch, let the shoulder reach forward
        // by the residual, keeping the solved bones and fingers together.
        let pin = scene.support_offset.is_some() && !scene.dual && matches!(hold, Hold::Gun | Hold::ForeGrip);
        let residual = if pin { sub(target.position, arm.wrist) } else { [0.0; 3] };
        let (s, elbow, wrist) = (add(s, residual), add(arm.elbow, residual), add(arm.wrist, residual));
        let old_normal = bend(s0, e0, w0, upper.up);
        let frames = (
            frame(sub(e0, s0), old_normal, s0).zip(frame(sub(elbow, s), arm.normal, s)),
            frame(sub(w0, e0), old_normal, e0).zip(frame(sub(wrist, elbow), arm.normal, elbow)),
        );
        let ((Some((u0, u1)), Some((f0, f1))), true) = (frames, hand.is_finite()) else { continue };
        let hand_to = NodeMatrix { position: wrist, ..rigid(&target) };
        let moves = [
            u1.compose(&inverse(&u0)),
            f1.compose(&inverse(&f0)),
            hand_to.compose(&inverse(&rigid(&hand))),
        ];
        if !moves.iter().all(NodeMatrix::is_finite) {
            continue;
        }
        for (node, side) in nodes.iter_mut().zip(sides) {
            let Some(side) = *side else { continue };
            if side.is_left() != left || side == Side::Base {
                continue;
            }
            let m = match side {
                Side::LeftUpper | Side::RightUpper => &moves[0],
                Side::LeftFore | Side::RightFore => &moves[1],
                _ => &moves[2],
            };
            *node = back.compose(&m.compose(&world(node)));
        }
        posed.clamped |= arm.clamped;
        if left {
            posed.left = true;
        } else {
            posed.right = true;
        }
    }
    posed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn near(a: V, b: V, eps: f32) -> bool {
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < eps)
    }

    fn t() -> ArmIk {
        ArmIk::default()
    }

    #[test]
    fn a_reachable_target_is_met_with_both_bones_at_length() {
        let (s, target) = ([0.0, 0.0, 0.0], [0.08, 0.02, -0.05]);
        let arm = solve_two_bone(s, target, 0.07, 0.06, [0.0, 0.0, -1.0], 0.995, 1.0).unwrap();
        assert!(!arm.clamped);
        assert_eq!(arm.wrist, target, "the wrist is the target exactly");
        assert!((length(sub(arm.elbow, s)) - 0.07).abs() < 1e-5, "upper arm at length");
        assert!((length(sub(arm.wrist, arm.elbow)) - 0.06).abs() < 1e-5, "forearm at length");
    }

    #[test]
    fn an_out_of_reach_target_stretches_then_stops_on_the_line_to_it() {
        let s = [0.0; 3];
        // Just past the arm: the bones stretch and the hand still arrives.
        let a = solve_two_bone(s, [0.135, 0.0, 0.0], 0.07, 0.06, [0.0, 0.0, -1.0], 0.995, 1.1).unwrap();
        assert!(!a.clamped && a.wrist == [0.135, 0.0, 0.0]);
        assert!(a.upper > 0.07 && a.upper <= 0.07 * 1.1 + 1e-6);
        // Far past the stretch: the wrist stops at the longest reach, on the line.
        let far = [0.3, 0.4, 0.0];
        let b = solve_two_bone(s, far, 0.07, 0.06, [0.0, 0.0, -1.0], 0.995, 1.1).unwrap();
        assert!(b.clamped);
        let longest = 0.13 * 1.1 * 0.995;
        assert!((length(b.wrist) - longest).abs() < 1e-5, "{}", length(b.wrist));
        assert!(near(norm(b.wrist).unwrap(), norm(far).unwrap(), 1e-5), "on the shoulder-target line");
        assert!((length(sub(b.elbow, s)) - b.upper).abs() < 1e-5 && (length(sub(b.wrist, b.elbow)) - b.fore).abs() < 1e-5);
        // Inside the shortest fold: stops at the fold, also on the line.
        let c = solve_two_bone(s, [0.001, 0.0, 0.0], 0.07, 0.03, [0.0, 0.0, -1.0], 0.995, 1.0).unwrap();
        assert!(c.clamped && (length(c.wrist) - 0.04 * 1.001).abs() < 1e-5);
    }

    #[test]
    fn the_elbow_bends_toward_the_pole() {
        let (s, target) = ([0.0; 3], [0.1, 0.0, 0.0]);
        for pole in [[0.0, 0.0, -1.0], [0.0, -1.0, 0.0], [0.3, 0.5, 0.8]] {
            let arm = solve_two_bone(s, target, 0.07, 0.06, pole, 0.995, 1.0).unwrap();
            let p = across(pole, [1.0, 0.0, 0.0]);
            let off = sub(arm.elbow, [arm.elbow[0], 0.0, 0.0]);
            assert!(dot(off, p) > 0.03, "{pole:?}: elbow {:?}", arm.elbow);
            assert!(dot(off, cross([1.0, 0.0, 0.0], p)).abs() < 1e-5, "in the pole's plane");
        }
        // A pole along the reach still bends, to some side.
        let arm = solve_two_bone(s, target, 0.07, 0.06, [1.0, 0.0, 0.0], 0.995, 1.0).unwrap();
        assert!(length(sub(arm.elbow, [arm.elbow[0], 0.0, 0.0])) > 0.03);
    }

    #[test]
    fn the_natural_pole_points_down_and_out_on_each_side() {
        let head = frame([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]).unwrap();
        let body = body_frame(&head).unwrap();
        let right = pole(&body, false, None, &t());
        let left = pole(&body, true, None, &t());
        assert!(right[2] < -0.5 && left[2] < -0.5, "down");
        assert!(right[1] < 0.0 && left[1] > 0.0, "out on each side (+y is left)");
        assert!(right[0] < 0.0, "a little back");
        // The bias turns it toward the hand's down: a hand rolled onto its side.
        let rolled = pole(&body, false, Some([0.0, 1.0, 0.0]), &ArmIk { pole_bias: 1.0, ..t() });
        assert!(near(rolled, [0.0, -1.0, 0.0], 1e-5));
    }

    #[test]
    fn a_shoulder_stays_behind_the_eye_however_the_head_turns() {
        for forward in [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.3, 0.2, -0.93], [0.0, 1.0, 0.9], [-1.0, 0.0, -0.2]] {
            let up_hint = if forward[2] < -0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
            let head = frame(forward, up_hint, [1.0, 2.0, 0.6]).unwrap();
            for left in [false, true] {
                let s = shoulder(&head, left, &t()).unwrap();
                let ahead = dot(sub(s, head.position), head.forward);
                assert!(ahead <= -t().shoulder_behind_eye + 1e-6, "{forward:?} {left}: {ahead}");
            }
        }
        // Level, the shoulders sit below, apart and a little back.
        let head = frame([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]).unwrap();
        let (r, l) = (shoulder(&head, false, &t()).unwrap(), shoulder(&head, true, &t()).unwrap());
        assert!(near(r, [-0.03, -0.065, -0.085], 1e-6) && near(l, [-0.03, 0.065, -0.085], 1e-6));
    }

    /// A Chief-like arms model in retail space: base, each side's upper arm,
    /// forearm, hand and a finger, the arm hanging from a shoulder by the
    /// camera toward a gun ahead.
    fn arms(x: &NodeMatrix) -> (Vec<NodeMatrix>, Vec<Option<Side>>) {
        let names = ["base", "r_upperarm", "r_forearm", "r_hand", "r_index_low", "l_upperarm", "l_forearm", "l_hand", "l_index_low"];
        let sides: Vec<_> = names.iter().map(|n| Side::from_node_name(n)).collect();
        let at = |p: V| NodeMatrix { position: p, ..NodeMatrix::IDENTITY };
        // Retail positions are given in the world at the hand, then taken back.
        let world = [
            at([0.0, 0.0, 0.0]),
            at([0.0, -0.06, -0.05]),
            at([0.04, -0.1, -0.12]),
            at([0.12, -0.04, -0.06]),
            at([0.14, -0.04, -0.06]),
            at([0.0, 0.06, -0.05]),
            at([0.08, 0.05, -0.09]),
            at([0.22, -0.02, -0.04]),
            at([0.24, -0.02, -0.04]),
        ];
        let back = inverse(x);
        (world.iter().map(|w| back.compose(w)).collect(), sides)
    }

    fn scene(x: NodeMatrix) -> Scene {
        Scene {
            x,
            head: frame([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]).unwrap(),
            left_controller: None,
            right_up: Some([0.0, 0.0, 1.0]),
            dual: false,
            support_engaged: false,
            support_blocked: false,
            support_offset: None,
            left_rest: NodeMatrix::IDENTITY,
            left_layer: NodeMatrix::IDENTITY,
            left_drawn: true,
            right_drawn: true,
        }
    }

    fn x() -> NodeMatrix {
        frame([0.9, 0.1, 0.1], [0.0, 0.1, 1.0], [0.02, -0.01, 0.01]).unwrap()
    }

    #[test]
    fn the_gun_hand_stays_on_the_gun_and_the_arm_reaches_it_from_the_shoulder() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let before = nodes.clone();
        let posed = pose_with(&scene(x), &t(), &mut nodes, &sides);
        assert!(posed.right && posed.left && !posed.clamped);
        let w = |i: usize| x.compose(&nodes[i]);
        // The hand and its finger did not move: the gun holds them.
        assert!(near(w(3).position, x.compose(&before[3]).position, 1e-5));
        assert!(near(w(4).position, x.compose(&before[4]).position, 1e-5));
        // The upper arm starts at the head's shoulder; the bones keep their lengths.
        let head = scene(x).head;
        assert!(near(w(1).position, shoulder(&head, false, &t()).unwrap(), 1e-5));
        let old = |i: usize| x.compose(&before[i]).position;
        assert!((length(sub(w(2).position, w(1).position)) - length(sub(old(2), old(1)))).abs() < 1e-5);
        assert!((length(sub(w(3).position, w(2).position)) - length(sub(old(3), old(2)))).abs() < 1e-5);
        // The elbow hangs below the shoulder-hand line and out to the right.
        assert!(w(2).position[2] < w(1).position[2] && w(2).position[1] < w(1).position[1] + 0.01);
        // The base is untouched; the nodes stay rigid.
        assert_eq!(nodes[0], before[0]);
        for n in &nodes {
            assert!((length(n.forward) - 1.0).abs() < 1e-4 && dot(n.forward, n.left).abs() < 1e-4);
        }
    }

    #[test]
    fn the_off_hand_takes_the_fore_grip_of_a_two_handed_gun() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let on_gun = x.compose(&nodes[7]);
        // Untracked: the retail hand on the gun is the fore-grip.
        let posed = pose_with(&scene(x), &t(), &mut nodes, &sides);
        assert_eq!(posed.left_hold, Hold::ForeGrip);
        assert!(near(x.compose(&nodes[7]).position, on_gun.position, 1e-5));
        assert!(near(x.compose(&nodes[7]).forward, on_gun.forward, 1e-5));
        // A tracked left hand near the fore-grip takes it too.
        let (mut nodes, _) = arms(&x);
        let wrist_back = sided(t().wrist_from_grip, true);
        let near_grip = NodeMatrix { position: sub(add(on_gun.position, [0.0, 0.02, 0.0]), wrist_back), ..NodeMatrix::IDENTITY };
        let s = Scene { left_controller: Some(near_grip), ..scene(x) };
        assert_eq!(pose_with(&s, &t(), &mut nodes, &sides).left_hold, Hold::ForeGrip);
        assert!(near(x.compose(&nodes[7]).position, on_gun.position, 1e-5));
        // Taken away from the gun, it follows the controller.
        let (mut nodes, _) = arms(&x);
        let away = NodeMatrix { position: [0.1, 0.15, -0.1], ..NodeMatrix::IDENTITY };
        let s = Scene { left_controller: Some(away), ..scene(x) };
        assert_eq!(pose_with(&s, &t(), &mut nodes, &sides).left_hold, Hold::Free);
        assert!(near(x.compose(&nodes[7]).position, away.point(wrist_back), 1e-5));
        assert!(near(x.compose(&nodes[8]).position, add(away.point(wrist_back), [0.02, 0.0, 0.0]), 1e-5), "the finger rides the hand");
    }

    #[test]
    fn an_authored_foregrip_keeps_the_animated_wrist_even_outside_the_old_span() {
        let mut s = scene(x());
        s.left_controller = Some(NodeMatrix::IDENTITY);
        let wrist = NodeMatrix { position: [0.22, -0.02, -0.04], ..NodeMatrix::IDENTITY };
        let shift = [0.01, 0.02, -0.01];
        s.support_offset = Some(shift);
        s.support_engaged = true;
        let (hold, target) = left_hold(&s, &t(), &wrist, None);
        assert_eq!(hold, Hold::ForeGrip);
        assert_eq!(target.unwrap().position, add(wrist.position, shift));
        s.support_blocked = true;
        assert_eq!(left_hold(&s, &t(), &wrist, None).0, Hold::Free);
    }

    #[test]
    fn a_launcher_seats_its_actual_fingers_even_when_the_retail_palm_hangs_below_it() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let finger_index = sides.iter().position(|s| *s == Some(Side::LeftFingerRoot)).unwrap();
        let dangling = palm_centre(&nodes, &sides, &x).unwrap();
        let grip = add(dangling, [0.0, -0.10, 0.18]);
        let s = Scene { support_offset: Some(sub(grip, dangling)), ..scene(x) };
        let posed = pose_with(&s, &t(), &mut nodes, &sides);
        assert_eq!(posed.left_hold, Hold::ForeGrip);
        assert!(near(x.compose(&nodes[finger_index]).position, grip, 1e-5));
    }

    #[test]
    fn a_launcher_beyond_normal_reach_keeps_the_hand_and_fingers_on_its_grip() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let before = nodes.clone();
        let delta = [0.2, 0.0, 0.0];
        let s = Scene { support_offset: Some(delta), ..scene(x) };
        let posed = pose_with(&s, &t(), &mut nodes, &sides);
        assert!(posed.clamped && posed.left_hold == Hold::ForeGrip);
        for i in [7, 8] {
            assert!(near(x.compose(&nodes[i]).position, add(x.compose(&before[i]).position, delta), 1e-5));
        }
    }

    #[test]
    fn a_one_handed_gun_leaves_an_untracked_off_hand_alone() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        // The retail left hand far from the right: a one-handed hold.
        nodes[7] = inverse(&x).compose(&NodeMatrix { position: [0.05, 0.25, -0.2], ..NodeMatrix::IDENTITY });
        let before = nodes.clone();
        let posed = pose_with(&scene(x), &t(), &mut nodes, &sides);
        assert_eq!((posed.left, posed.left_hold), (false, Hold::Retail));
        assert_eq!(&nodes[5..], &before[5..]);
    }

    #[test]
    fn dual_wield_drives_each_arm_to_its_own_gun() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        // The split moved the left arm to the left gun: its hand far from the right.
        let left_gun_hand = NodeMatrix { position: [0.12, 0.08, -0.06], ..NodeMatrix::IDENTITY };
        nodes[7] = inverse(&x).compose(&left_gun_hand);
        let s = Scene { dual: true, left_controller: Some(left_gun_hand), ..scene(x) };
        let posed = pose_with(&s, &t(), &mut nodes, &sides);
        assert!(posed.left && posed.right && posed.left_hold == Hold::Gun);
        assert!(near(x.compose(&nodes[7]).position, left_gun_hand.position, 1e-5));
        assert!(near(x.compose(&nodes[5]).position, shoulder(&s.head, true, &t()).unwrap(), 1e-5));
    }

    #[test]
    fn off_or_hidden_arms_are_not_posed() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let before = nodes.clone();
        assert_eq!(pose_with(&scene(x), &ArmIk { enabled: false, ..t() }, &mut nodes, &sides), Posed::default());
        let s = Scene { right_drawn: false, left_drawn: false, ..scene(x) };
        assert!(!pose_with(&s, &t(), &mut nodes, &sides).right);
        assert_eq!(nodes, before);
    }

    #[test]
    fn a_layer_shows_a_quick_motion_and_fades_a_held_one() {
        let t = t();
        let rest = frame([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.13, -0.05, -0.06]).unwrap();
        let mut layer = Layer::default();
        let (_, first) = layer.step(&rest, 0.011, 1.0, &t);
        assert_eq!(first, NodeMatrix::IDENTITY, "the first sample is the rest");
        // A recoil: the gun back 2 cm and pitched up.
        let kicked = frame([0.98, 0.0, 0.2], [0.0, 0.0, 1.0], [0.123, -0.05, -0.06]).unwrap();
        let (_, kick) = layer.step(&kicked, 0.011, 1.0, &t);
        assert!(kick.position[0] < -0.006, "back along the barrel: {:?}", kick.position);
        assert!(kick.forward[2] > 0.15, "pitched up");
        let (_, half) = Layer { rest: Some(rest) }.step(&kicked, 0.011, 0.5, &t);
        assert!((half.position[0] - kick.position[0] * 0.5).abs() < 1e-4, "the weight scales it");
        // Held for seconds, the pose becomes the rest.
        let mut held = kick;
        for _ in 0..400 {
            held = layer.step(&kicked, 0.011, 1.0, &t).1;
        }
        assert!(length(held.position) < 1e-5 && held.forward[2].abs() < 1e-3, "{held:?}");
        // A switch drops the gun far: the travel is capped.
        let mut layer = Layer { rest: Some(rest) };
        let dropped = NodeMatrix { position: [0.1, -0.05, -0.5], ..rest };
        assert!((length(layer.step(&dropped, 0.011, 1.0, &t).1.position) - t.layer_max).abs() < 1e-6);
    }

    #[test]
    fn the_layered_gun_moves_about_the_tracked_grip() {
        use super::super::{place, Anchors, Grip, GunHand};
        let cam = frame_scene::Camera { position: [0.0; 3], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], fov: 1.0,
            projection_xy: None, viewport: [0, 0, 640, 480], near: 0.1, far: 512.0 };
        let hand = GunHand { offset: [0.15, -0.05, -0.08], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        let root = frame([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.2, -0.07, -0.09]).unwrap();
        let grip = Grip { tip: Some([0.2, 0.0, 0.0]), ..Grip::default() };
        let p = place(&cam, Anchors::root(Some(&root)), Some(&hand), false, &grip).unwrap();
        assert_eq!(layer_gun(&p, &NodeMatrix::IDENTITY), p, "no motion, the same placement");
        let back = NodeMatrix { position: [-0.01, 0.0, 0.0], ..NodeMatrix::IDENTITY };
        let kicked = layer_gun(&p, &back);
        assert!(near(kicked.grip, [0.14, -0.05, -0.08], 1e-6), "the grip back along the barrel");
        assert!(near(kicked.muzzle.unwrap(), sub(p.muzzle.unwrap(), [0.01, 0.0, 0.0]), 1e-6), "the muzzle with it");
    }
}
