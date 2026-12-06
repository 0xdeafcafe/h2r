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
    frame(head_heading(head), [0.0, 0.0, 1.0], head.position)
}

/// The head's heading across the floor (not unit).
fn head_heading(head: &NodeMatrix) -> V {
    let flat = |v: V| [v[0], v[1], 0.0];
    if head.forward[2].abs() < 0.99 {
        flat(head.forward)
    } else if head.forward[2] < 0.0 {
        flat(head.up)
    } else {
        flat(scale(head.up, -1.0))
    }
}

/// The yaw of `v` across the floor (radians about +z, from +x toward +y),
/// `None` for a vertical or zero `v`.
fn yaw_of(v: V) -> Option<f32> {
    (v[0].hypot(v[1]) > 1e-6).then(|| v[1].atan2(v[0]))
}

/// `a` in (-pi, pi].
fn wrap(a: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let a = a.rem_euclid(TAU);
    if a > PI { a - TAU } else { a }
}

fn smoothstep(from: f32, to: f32, x: f32) -> f32 {
    if to <= from {
        return if x >= to { 1.0 } else { 0.0 };
    }
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The angle between unit vectors `a` and `b`.
fn angle(a: V, b: V) -> f32 {
    dot(a, b).clamp(-1.0, 1.0).acos()
}

/// Unit `a` turned toward unit `b` by `by` radians (at most onto `b`).
fn turn_toward(a: V, b: V, by: f32) -> V {
    let whole = angle(a, b);
    if whole <= by || whole < 1e-6 {
        return b;
    }
    let axis = norm(cross(a, b)).unwrap_or_else(|| across([0.0, 0.0, 1.0], a));
    let (sin, cos) = by.sin_cos();
    norm(add(scale(a, cos), scale(cross(axis, a), sin))).unwrap_or(b)
}

/// One arm's state between extracts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct ArmState {
    /// The pole drawn last (unit, world).
    pole: Option<V>,
    /// The pole wanted last, before smoothing (unit, world).
    wanted: Option<V>,
    /// The upper arm's confidence last drawn, 0 to 1.
    confidence: Option<f32>,
}

/// The render-side body the arms hang from: a heading that lags the head's
/// yaw (a dead zone, then a rate) and leans toward the tracked hands, and
/// each arm's smoothed elbow pole and confidence. One per hold
/// (docs/extensions/game/vr-head-look.md, "Arms from the hands").
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Torso {
    /// The heading's yaw, radians about +z from +x.
    yaw: Option<f32>,
    /// Right, then left.
    arms: [ArmState; 2],
}

impl Torso {
    /// Steps the heading `dt` seconds for the head `head` and the tracked
    /// hands `hands` (right, left; world), and returns the body frame at
    /// the head. The first step takes the aim at once.
    pub fn step(&mut self, head: &NodeMatrix, hands: [Option<V>; 2], dt: f32, t: &ArmIk) -> Option<NodeMatrix> {
        let head_yaw = yaw_of(head_heading(head))?;
        let tracked: Vec<V> = hands.into_iter().flatten().filter(|h| finite(*h)).collect();
        let lean = if tracked.is_empty() {
            None
        } else {
            let mid = scale(tracked.iter().fold([0.0; 3], |a, h| add(a, *h)), 1.0 / tracked.len() as f32);
            let d = sub(mid, head.position);
            let flat = [d[0], d[1], 0.0];
            if length(flat) >= t.hand_lean_min { yaw_of(flat) } else { None }
        };
        // Hands behind the head lean no further than square to it.
        let quarter = std::f32::consts::FRAC_PI_2;
        let aim = match lean {
            Some(hands) => head_yaw + wrap(hands - head_yaw).clamp(-quarter, quarter) * t.hand_lean,
            None => head_yaw,
        };
        let yaw = match self.yaw {
            None => aim,
            Some(mut yaw) => {
                let off = wrap(aim - yaw);
                let dead = t.heading_dead_deg.to_radians();
                if off.abs() > dead {
                    yaw += off.signum() * (off.abs() - dead).min(t.heading_rate_dps.to_radians() * dt.max(0.0));
                }
                let lag = wrap(head_yaw - yaw);
                let most = t.heading_max_lag_deg.to_radians();
                if lag.abs() > most {
                    yaw = head_yaw - lag.signum() * most;
                }
                wrap(yaw)
            }
        };
        self.yaw = Some(yaw);
        self.body(head)
    }

    /// The body frame at `head`: the heading's yaw, else the head's own.
    pub fn body(&self, head: &NodeMatrix) -> Option<NodeMatrix> {
        match self.yaw {
            Some(yaw) => frame([yaw.cos(), yaw.sin(), 0.0], [0.0, 0.0, 1.0], head.position),
            None => body_frame(head),
        }
    }

    /// The heading across the floor (unit), once stepped.
    pub fn heading(&self) -> Option<V> {
        self.yaw.map(|yaw| [yaw.cos(), yaw.sin(), 0.0])
    }

    /// The drawn pole for arm `i` (0 right, 1 left) following `wanted` over
    /// `dt`: smoothed over `pole_smooth_s`, never faster than
    /// `pole_max_dps`. Returns it and how fast the wanted pole turned
    /// (degrees a second).
    fn follow_pole(&mut self, i: usize, wanted: V, dt: f32, t: &ArmIk) -> (V, f32) {
        let arm = &mut self.arms[i];
        let rate = match arm.wanted {
            Some(last) if dt > 1e-4 => angle(last, wanted).to_degrees() / dt,
            _ => 0.0,
        };
        arm.wanted = Some(wanted);
        let pole = match arm.pole {
            None => wanted,
            Some(last) => {
                let gap = angle(last, wanted);
                let share = 1.0 - (-dt.clamp(0.0, 0.25) / t.pole_smooth_s).exp();
                turn_toward(last, wanted, (gap * share).min(t.pole_max_dps.to_radians() * dt.max(0.0)))
            }
        };
        arm.pole = Some(pole);
        (pole, rate)
    }

    /// Arm `i`'s confidence following `wanted` over `dt`: down over
    /// `fade_out_s`, up over `fade_in_s`; the first takes it at once.
    fn follow_confidence(&mut self, i: usize, wanted: f32, dt: f32, t: &ArmIk) -> f32 {
        let arm = &mut self.arms[i];
        let c = match arm.confidence {
            None => wanted,
            Some(last) => {
                let tau = if wanted < last { t.fade_out_s } else { t.fade_in_s };
                last + (wanted - last) * (1.0 - (-dt.clamp(0.0, 0.25) / tau).exp())
            }
        };
        let c = c.clamp(0.0, 1.0);
        arm.confidence = Some(c);
        c
    }
}

/// `[forward, out, up]` of side `left` in a frame whose second axis is left.
fn sided(v: V, left: bool) -> V {
    [v[0], if left { v[1] } else { -v[1] }, v[2]]
}

/// `at` pushed back along the head's forward until it stands
/// `shoulder_behind_eye` behind the eye plane, so it is never in view.
fn behind_eye(head: &NodeMatrix, at: V, t: &ArmIk) -> Option<V> {
    let forward = norm(head.forward)?;
    let ahead = dot(sub(at, head.position), forward);
    Some(if ahead > -t.shoulder_behind_eye { sub(at, scale(forward, ahead + t.shoulder_behind_eye)) } else { at })
}

/// The shoulder of side `left`: `shoulder_in_head` in the body frame `body`
/// (the heading at the head), then pushed back behind the eye plane.
pub fn shoulder(head: &NodeMatrix, body: &NodeMatrix, left: bool, t: &ArmIk) -> Option<V> {
    behind_eye(head, body.point(sided(t.shoulder_in_head, left)), t)
}

/// `shoulder` moved toward `target` as the reach nears the arm's full
/// length `full`: from `reach_shift_from` of it, by up to `reach_forward`
/// toward the hand and `reach_raise` up, still behind the eye plane.
pub fn reach_shoulder(head: &NodeMatrix, shoulder: V, target: V, full: f32, t: &ArmIk) -> V {
    let d = sub(target, shoulder);
    let (Some(dir), true) = (norm(d), full > 1e-6) else { return shoulder };
    let k = smoothstep(t.reach_shift_from, 1.0, length(d) / full);
    if k <= 0.0 {
        return shoulder;
    }
    let moved = add(shoulder, add(scale(dir, t.reach_forward * k), [0.0, 0.0, t.reach_raise * k]));
    behind_eye(head, moved, t).unwrap_or(shoulder)
}

/// The elbow's pole for side `left`: `elbow_pole` in the body frame, plus
/// `pole_raised`, `pole_across` and `pole_behind` by how far the hand is
/// raised above its shoulder, across the midline and behind the shoulder
/// (`reach`: the hand from the shoulder in the body frame, forward, left,
/// up, in arm lengths), then turned by `pole_bias` toward the hand's down
/// (`hand_up` negated).
pub fn pole(body: &NodeMatrix, left: bool, reach: Option<V>, hand_up: Option<V>, t: &ArmIk) -> V {
    let mut p = norm(t.elbow_pole).unwrap_or([0.0, 0.0, -1.0]);
    if let Some(r) = reach.filter(|r| finite(*r)) {
        let r = sided(r, left);
        let (raised, across, behind) = (r[2].clamp(0.0, 1.0), (-r[1]).clamp(0.0, 1.0), (-r[0]).clamp(0.0, 1.0));
        p = add(p, add(scale(t.pole_raised, raised), add(scale(t.pole_across, across), scale(t.pole_behind, behind))));
    }
    let base = norm(body.vector(sided(p, left)))
        .or_else(|| norm(body.vector(sided(t.elbow_pole, left))))
        .unwrap_or([0.0, 0.0, -1.0]);
    match hand_up.and_then(norm) {
        Some(up) => norm(add(scale(base, 1.0 - t.pole_bias), scale(up, -t.pole_bias))).unwrap_or(base),
        None => base,
    }
}

/// How sure an arm's pose is, 0 to 1: the least of its stretch (`stretch`,
/// the share of the stretch range used; a clamp is 0), the hand `behind`
/// the shoulder's plane, and the wanted pole's turn rate `pole_dps`.
pub fn confidence(stretch: f32, clamped: bool, behind: f32, pole_dps: f32, t: &ArmIk) -> f32 {
    let reach = if clamped { 0.0 } else { 1.0 - smoothstep(t.fade_stretch_from, 1.0, stretch) };
    let back = 1.0 - smoothstep(0.0, t.fade_behind, behind);
    let turn = 1.0 - smoothstep(t.fade_pole_from_dps, t.fade_pole_to_dps, pole_dps);
    reach.min(back).min(turn)
}

/// The twist of `m`'s turn about its forward axis (radians), from its
/// swing-twist split.
fn twist_about_forward(m: &NodeMatrix) -> f32 {
    let q = quat(m);
    let q = if q[3] < 0.0 { q.map(|v| -v) } else { q };
    wrap(2.0 * q[0].atan2(q[3]))
}

/// A turn by `a` radians about the forward axis.
fn about_forward(a: f32) -> NodeMatrix {
    let (s, c) = a.sin_cos();
    NodeMatrix { scale: 1.0, forward: [1.0, 0.0, 0.0], left: [0.0, c, s], up: [0.0, -s, c], position: [0.0; 3] }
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

/// `m` with its turn cut to at most `max` radians about the same axis; its
/// move kept.
pub fn limit_turn(m: &NodeMatrix, max: f32) -> NodeMatrix {
    let q = quat(m);
    let q = if q[3] < 0.0 { q.map(|v| -v) } else { q };
    let angle = 2.0 * q[3].clamp(-1.0, 1.0).acos();
    let Some(axis) = norm([q[0], q[1], q[2]]).filter(|_| angle > max.max(0.0)) else { return *m };
    let (s, c) = (max.max(0.0) / 2.0).sin_cos();
    NodeMatrix { scale: m.scale, ..of_quat([axis[0] * s, axis[1] * s, axis[2] * s, c], m.position) }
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

/// `arm_ik.free_hand_turn_deg` (about the hand's forward, left and up, in
/// that order) as a turn in the controller's frame; mirrored for the right.
fn free_hand_turn(deg: [f32; 3], left: bool) -> NodeMatrix {
    let [x, y, z] = if left { deg } else { [-deg[0], deg[1], -deg[2]] }.map(f32::to_radians);
    let about = |axis: V, a: f32| {
        let (s, c) = (a / 2.0).sin_cos();
        [axis[0] * s, axis[1] * s, axis[2] * s, c]
    };
    let mul = |a: [f32; 4], b: [f32; 4]| {
        [
            a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
            a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
            a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
            a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
        ]
    };
    let q = mul(about([0.0, 0.0, 1.0], z), mul(about([0.0, 1.0, 0.0], y), about([1.0, 0.0, 0.0], x)));
    of_quat(q, [0.0; 3])
}

/// A free (gunless) hand at a controller: the wrist `wrist_from_grip` from
/// the grip, the hand's turn the retail rest's turn in the camera
/// (`rest_in_camera`) carried by the controller as if it were the camera,
/// then the retail motion `layer` in the hand's frame; the node's `scale`.
pub fn free_hand(controller: &NodeMatrix, rest_in_camera: &NodeMatrix, layer: &NodeMatrix, left: bool, scale: f32, t: &ArmIk) -> NodeMatrix {
    let controller = rigid(controller);
    let wrist = controller.point(sided(t.wrist_from_grip, left));
    let turned = controller.compose(&free_hand_turn(t.free_hand_turn_deg, left)).compose(&NodeMatrix { position: [0.0; 3], ..rigid(rest_in_camera) });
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
    /// The own body's shoulder sockets (right, left; world): its arm
    /// roots where the body hangs this extract
    /// ([`super::body::BodyRig::shoulders`]). An arm with one roots there;
    /// one with none takes the head's rule ([`shoulder`]).
    pub shoulders: [Option<V>; 2],
}

/// Which arms the IK posed, and where the off hand went.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Posed {
    pub left: bool,
    pub right: bool,
    pub left_hold: Hold,
    /// A solved arm could not reach its hand, which stopped short.
    pub clamped: bool,
    /// Each posed arm's upper-arm confidence (right, left; 0 to 1): the
    /// upper arm is drawn shrunk toward the elbow by it, gone below
    /// `collapse_below`.
    pub confidence: [f32; 2],
    /// Each posed arm's root (right, left; world), and whether it is the
    /// body's shoulder socket (else the head's rule).
    pub shoulders: [Option<V>; 2],
    pub from_body: [bool; 2],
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
/// drawn, keeps its pose. `torso` holds the body heading (stepped by the
/// caller; unstepped, the head's yaw) and each arm's pole and confidence,
/// which follow over `dt` seconds.
pub fn pose_with(scene: &Scene, t: &ArmIk, torso: &mut Torso, dt: f32, nodes: &mut [NodeMatrix], sides: &[Option<Side>]) -> Posed {
    let mut posed = Posed::default();
    if !t.enabled || !scene.x.is_finite() {
        return posed;
    }
    let Some(body) = torso.body(&scene.head) else { return posed };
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
        let i = usize::from(left);
        // The body's socket, else the head's rule.
        let socket = scene.shoulders[i].filter(|p| finite(*p));
        let Some(rest) = socket.or_else(|| shoulder(&scene.head, &body, left, t)) else { continue };
        let (s0, e0, w0) = (upper.position, fore.position, hand.position);
        let (upper_len, fore_len) = (length(sub(e0, s0)), length(sub(w0, e0)));
        let full = (upper_len + fore_len) * t.max_reach;
        // A socket stays on the body; the head's shoulder leans toward a
        // far hand.
        let s = if socket.is_some() { rest } else { reach_shoulder(&scene.head, rest, target.position, full, t) };
        let reach = (upper_len + fore_len > 1e-6).then(|| inverse(&body).vector(scale(sub(target.position, s), 1.0 / (upper_len + fore_len))));
        let (smoothed, pole_dps) = torso.follow_pole(i, pole(&body, left, reach, up, t), dt, t);
        let Some(arm) = solve_two_bone(s, target.position, upper_len, fore_len, smoothed, t.max_reach, t.stretch_max) else { continue };
        let stretch = if full > 1e-6 { (length(sub(target.position, s)) / full - 1.0).max(0.0) / (t.stretch_max - 1.0).max(1e-3) } else { 0.0 };
        let behind = -dot(sub(target.position, s), body.forward);
        let sure = torso.follow_confidence(i, confidence(stretch, arm.clamped, behind, pole_dps, t), dt, t);
        let sure = if sure < t.collapse_below || !t.upper_arm { 0.0 } else { sure };
        posed.confidence[i] = sure;
        // A locked gun contact owns the wrist. If the stock puts that
        // contact beyond the arm's stretch, let the shoulder reach forward
        // by the residual, keeping the solved bones and fingers together.
        let pin = scene.support_offset.is_some() && !scene.dual && matches!(hold, Hold::Gun | Hold::ForeGrip);
        // From a body socket, a hand past the stretch leads: the solved
        // arm (bent by `max_reach`, never locked straight) follows it by
        // what it fell short.
        let lead = socket.is_some() && arm.clamped && dot(sub(target.position, arm.wrist), sub(arm.wrist, s)) > 0.0;
        let residual = if pin || lead { sub(target.position, arm.wrist) } else { [0.0; 3] };
        let (s, elbow, wrist) = (add(s, residual), add(arm.elbow, residual), add(arm.wrist, residual));
        let old_normal = bend(s0, e0, w0, upper.up);
        let frames = (
            frame(sub(e0, s0), old_normal, s0).zip(frame(sub(elbow, s), arm.normal, s)),
            frame(sub(w0, e0), old_normal, e0).zip(frame(sub(wrist, elbow), arm.normal, elbow)),
        );
        let ((Some((u0, u1)), Some((f0, f1))), true) = (frames, hand.is_finite()) else { continue };
        let hand_to = NodeMatrix { position: wrist, ..rigid(&target) };
        // The forearm takes `forearm_twist` of the hand's twist about it,
        // measured against the retail hand's turn on its forearm.
        let on_old = inverse(&f0).compose(&rigid(&hand));
        let on_new = inverse(&f1).compose(&hand_to);
        let twist = twist_about_forward(&on_new.compose(&inverse(&on_old)));
        let f1 = f1.compose(&about_forward(twist * t.forearm_twist));
        // A poor pose shrinks the upper arm toward the elbow.
        let shrink = NodeMatrix { scale: sure, position: scale(elbow, 1.0 - sure), ..NodeMatrix::IDENTITY };
        let moves = [
            shrink.compose(&u1.compose(&inverse(&u0))),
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
        posed.shoulders[i] = Some(s);
        posed.from_body[i] = socket.is_some();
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

    /// One extract from a fresh hold: the heading is the head's yaw.
    fn pose(scene: &Scene, t: &ArmIk, nodes: &mut [NodeMatrix], sides: &[Option<Side>]) -> Posed {
        pose_with(scene, t, &mut Torso::default(), 0.0, nodes, sides)
    }

    /// The head at the origin looking along yaw `deg` (degrees), level.
    fn head_at(deg: f32) -> NodeMatrix {
        let a = deg.to_radians();
        frame([a.cos(), a.sin(), 0.0], [0.0, 0.0, 1.0], [0.0; 3]).unwrap()
    }

    fn heading_deg(torso: &Torso) -> f32 {
        let h = torso.heading().unwrap();
        h[1].atan2(h[0]).to_degrees()
    }

    #[test]
    fn a_layers_turn_is_cut_to_its_most_about_the_same_axis_and_its_move_kept() {
        // 40 degrees about up, moved 2 cm: cut to 3 degrees about up.
        let m = NodeMatrix { position: [0.02, 0.0, 0.0], ..of_quat([0.0, 0.0, (20f32).to_radians().sin(), (20f32).to_radians().cos()], [0.0; 3]) };
        let cut = limit_turn(&m, (3f32).to_radians());
        assert!((angle(cut.forward, [1.0, 0.0, 0.0]).to_degrees() - 3.0).abs() < 1e-3);
        assert!(cut.forward[1] > 0.0, "the same way round");
        assert!((cut.up[2] - 1.0).abs() < 1e-6, "about the same axis");
        assert_eq!(cut.position, m.position);
        // A turn within the most is left as it is.
        let small = of_quat([0.0, 0.0, (1f32).to_radians().sin(), (1f32).to_radians().cos()], [0.0; 3]);
        assert_eq!(limit_turn(&small, (3f32).to_radians()), small);
    }

    #[test]
    fn the_heading_holds_inside_its_dead_zone_then_follows_at_its_rate_and_never_lags_too_far() {
        let t = t();
        let mut torso = Torso::default();
        assert_eq!(torso.body(&head_at(30.0)), body_frame(&head_at(30.0)), "unstepped, the head's own yaw");
        torso.step(&head_at(0.0), [None, None], 0.0, &t).unwrap();
        assert!(heading_deg(&torso).abs() < 1e-4);
        // A glance inside the dead zone leaves the shoulders square.
        torso.step(&head_at(15.0), [None, None], 0.011, &t);
        assert!(heading_deg(&torso).abs() < 1e-4, "{}", heading_deg(&torso));
        // Past it, the heading turns at the rate, not at once.
        torso.step(&head_at(40.0), [None, None], 0.011, &t);
        assert!((heading_deg(&torso) - t.heading_rate_dps * 0.011).abs() < 1e-3, "{}", heading_deg(&torso));
        // Held, it comes to rest the dead zone behind the head.
        for _ in 0..200 {
            torso.step(&head_at(40.0), [None, None], 0.011, &t);
        }
        assert!((heading_deg(&torso) - (40.0 - t.heading_dead_deg)).abs() < 1e-3);
        // A snap turn of the head carries it along at once.
        torso.step(&head_at(150.0), [None, None], 0.011, &t);
        assert!((heading_deg(&torso) - (150.0 - t.heading_max_lag_deg)).abs() < 1e-3, "{}", heading_deg(&torso));
        // Across the back of the circle the heading takes the short way.
        let mut torso = Torso::default();
        torso.step(&head_at(170.0), [None, None], 0.0, &t);
        torso.step(&head_at(-160.0), [None, None], 0.011, &t);
        let h = heading_deg(&torso);
        assert!(h > 170.0 || h < -170.0, "{h}");
    }

    #[test]
    fn the_heading_leans_toward_the_hands() {
        let t = t();
        let mut torso = Torso::default();
        // Both hands ahead and 45 degrees left: the heading leans hand_lean of that.
        let hand = [0.2, 0.2, -0.1];
        torso.step(&head_at(0.0), [Some(hand), Some(hand)], 0.0, &t);
        assert!((heading_deg(&torso) - 45.0 * t.hand_lean).abs() < 1e-3, "{}", heading_deg(&torso));
        // Hands at the chest (inside hand_lean_min across the floor) give no lean.
        let mut torso = Torso::default();
        torso.step(&head_at(0.0), [Some([0.01, 0.01, -0.2]), None], 0.0, &t);
        assert!(heading_deg(&torso).abs() < 1e-4);
        // Hands behind lean no further than square.
        let mut torso = Torso::default();
        torso.step(&head_at(0.0), [Some([-0.2, 0.01, -0.1]), None], 0.0, &t);
        assert!((heading_deg(&torso) - 90.0 * t.hand_lean).abs() < 0.5, "{}", heading_deg(&torso));
    }

    #[test]
    fn the_pole_follows_a_raised_a_crossing_and_a_reaching_back_hand() {
        let body = body_frame(&head_at(0.0)).unwrap();
        let t = t();
        let base = pole(&body, false, Some([1.0, 0.0, 0.0]), None, &t);
        // Raised: the right elbow goes more out (-y) and less down.
        let raised = pole(&body, false, Some([0.3, -0.2, 0.8]), None, &t);
        assert!(raised[2] > base[2] + 0.2 && raised[1] < base[1], "{raised:?} vs {base:?}");
        // Across the body (the right hand left of the midline): more forward.
        let across = pole(&body, false, Some([0.5, 0.6, 0.0]), None, &t);
        assert!(across[0] > base[0] + 0.2, "{across:?}");
        // Behind the shoulder: back.
        let behind = pole(&body, false, Some([-0.5, -0.3, 0.0]), None, &t);
        assert!(behind[0] < base[0] - 0.2, "{behind:?}");
        // The left side mirrors the right.
        let left = pole(&body, true, Some([0.3, 0.2, 0.8]), None, &t);
        assert!(near(left, [raised[0], -raised[1], raised[2]], 1e-5));
    }

    #[test]
    fn the_drawn_pole_never_flips_between_frames() {
        let t = t();
        let mut torso = Torso::default();
        let (first, rate) = torso.follow_pole(0, [0.0, -1.0, 0.0], 0.0, &t);
        assert_eq!((first, rate), ([0.0, -1.0, 0.0], 0.0), "the first is taken at once");
        // The wanted pole flips to the other side in one frame.
        let dt = 0.011;
        let (drawn, rate) = torso.follow_pole(0, [0.0, 1.0, 0.0], dt, &t);
        assert!(angle(drawn, [0.0, -1.0, 0.0]).to_degrees() <= t.pole_max_dps * dt + 1e-3, "{drawn:?}");
        assert!((rate - 180.0 / dt).abs() < 1.0, "the wanted pole's rate: {rate}");
        // Held, it gets there.
        let mut drawn = drawn;
        for _ in 0..200 {
            drawn = torso.follow_pole(0, [0.0, 1.0, 0.0], dt, &t).0;
        }
        assert!(near(drawn, [0.0, 1.0, 0.0], 1e-4), "{drawn:?}");
    }

    #[test]
    fn the_shoulder_moves_toward_the_hand_only_near_full_reach() {
        let t = t();
        let head = head_at(0.0);
        let s = shoulder(&head, &body_frame(&head).unwrap(), false, &t).unwrap();
        let full = 0.2;
        let near_target = add(s, [0.1, 0.0, 0.0]);
        assert_eq!(reach_shoulder(&head, s, near_target, full, &t), s, "half reach: still");
        // At full reach: toward the hand and up, by the tuned amounts. The
        // hand is out to the side, so the eye plane does not push it back.
        let far = add(s, [0.0, -full, 0.0]);
        let moved = reach_shoulder(&head, s, far, full, &t);
        assert!(near(moved, add(s, [0.0, -t.reach_forward, t.reach_raise]), 1e-6), "{moved:?}");
        // Straight ahead it moves up but stays behind the eye plane.
        let ahead = reach_shoulder(&head, s, add(s, [full, 0.0, 0.0]), full, &t);
        assert!(ahead[0] <= -t.shoulder_behind_eye + 1e-6 && ahead[2] > s[2]);
    }

    #[test]
    fn confidence_falls_for_a_stretch_a_hand_behind_and_a_spinning_pole() {
        let t = t();
        assert_eq!(confidence(0.0, false, -0.1, 0.0, &t), 1.0);
        assert_eq!(confidence(0.0, true, -0.1, 0.0, &t), 0.0, "a clamped arm");
        assert_eq!(confidence(1.0, false, -0.1, 0.0, &t), 0.0, "fully stretched");
        assert!(confidence(0.75, false, -0.1, 0.0, &t) < 1.0);
        assert_eq!(confidence(0.0, false, t.fade_behind, 0.0, &t), 0.0, "behind the shoulder");
        assert_eq!(confidence(0.0, false, 0.0, t.fade_pole_to_dps, &t), 0.0, "a spinning pole");
        assert_eq!(confidence(0.0, false, 0.0, t.fade_pole_from_dps, &t), 1.0);
        // It fades out quickly and comes back slowly.
        let mut torso = Torso::default();
        assert_eq!(torso.follow_confidence(0, 1.0, 0.0, &t), 1.0);
        let down = torso.follow_confidence(0, 0.0, 0.011, &t);
        let mut other = Torso::default();
        other.follow_confidence(0, 0.0, 0.0, &t);
        let up = other.follow_confidence(0, 1.0, 0.011, &t);
        assert!(1.0 - down > up, "out {down}, in {up}");
    }

    #[test]
    fn a_hand_behind_the_shoulder_collapses_the_upper_arm_and_keeps_the_forearm_and_hand() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        // The right hand reaches back past the shoulder (as to a hip holster).
        let behind = NodeMatrix { position: [-0.15, -0.1, -0.12], ..NodeMatrix::IDENTITY };
        nodes[3] = inverse(&x).compose(&behind);
        nodes[4] = inverse(&x).compose(&NodeMatrix { position: [-0.13, -0.1, -0.12], ..NodeMatrix::IDENTITY });
        let posed = pose(&scene(x), &t(), &mut nodes, &sides);
        assert!(posed.right && posed.confidence[0] == 0.0, "{posed:?}");
        let w = |i: usize| x.compose(&nodes[i]);
        assert!(w(1).scale.abs() < 1e-6, "the upper arm is collapsed");
        assert!(near(w(1).position, w(2).position, 1e-5), "onto the elbow");
        assert!(near(w(3).position, behind.position, 1e-5), "the hand stays");
        assert!(w(2).scale > 0.5, "the forearm stays");
        // A good pose draws the upper arm whole.
        let (mut nodes, _) = arms(&x);
        let posed = pose(&scene(x), &t(), &mut nodes, &sides);
        assert_eq!(posed.confidence[0], 1.0);
        assert!((x.compose(&nodes[1]).scale - x.compose(&arms(&x).0[1]).scale).abs() < 1e-6);
    }

    /// The signed turn from `a`'s axes to `b`'s about the unit `axis`, degrees.
    fn turn_about(a: &NodeMatrix, b: &NodeMatrix, axis: V) -> f32 {
        let q = quat(&rigid(b).compose(&inverse(&rigid(a))));
        let q = if q[3] < 0.0 { q.map(|v| -v) } else { q };
        (2.0 * dot([q[0], q[1], q[2]], axis).atan2(q[3])).to_degrees()
    }

    #[test]
    fn the_forearm_takes_its_share_of_the_wrist_twist() {
        let x = x();
        let (base, sides) = arms(&x);
        let w = |n: &[NodeMatrix], i: usize| x.compose(&n[i]);
        let forearm = |n: &[NodeMatrix], share: f32| {
            let mut n = n.to_vec();
            pose(&scene(x), &ArmIk { forearm_twist: share, ..t() }, &mut n, &sides);
            (w(&n, 2), w(&n, 3))
        };
        // The wrist twisted 60 degrees: the gun holds the hand, so the twist
        // is the retail arm's bend plane turned the other way about the
        // retail forearm (the shoulder swung about the elbow-wrist line;
        // the bone lengths, the target and so the solve are unchanged).
        // Turning the hand node instead turns the target with it: the
        // hand's turn on its retail forearm, and so the twist, is the same.
        let (e, h) = (w(&base, 2), w(&base, 3));
        let along = norm(sub(h.position, e.position)).unwrap();
        let about = frame(along, [0.0, 0.0, 1.0], e.position).unwrap();
        let turn = about.compose(&about_forward(60f32.to_radians())).compose(&inverse(&about));
        let mut twisted = base.clone();
        twisted[1] = inverse(&x).compose(&turn.compose(&w(&base, 1)));
        let ((f0, h0), (f_half, h_half), (f1, _)) = (forearm(&twisted, 0.0), forearm(&twisted, 0.5), forearm(&twisted, 1.0));
        assert!(near(h0.position, h_half.position, 1e-6) && near(h0.forward, h_half.forward, 1e-6), "the hand does not move");
        let bone = norm(sub(h0.position, f0.position)).unwrap();
        let (half, whole) = (turn_about(&f0, &f_half, bone), turn_about(&f0, &f1, bone));
        assert!((half - whole / 2.0).abs() < 0.05, "half {half}, whole {whole}");
        // Against the untwisted hand, the whole share adds the 60 degrees.
        let ((g0, _), (g1, _)) = (forearm(&base, 0.0), forearm(&base, 1.0));
        assert!(((whole - turn_about(&g0, &g1, bone)) - 60.0).abs() < 0.5, "{whole}");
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
        let right = pole(&body, false, None, None, &t());
        let left = pole(&body, true, None, None, &t());
        assert!(right[2] < -0.5 && left[2] < -0.5, "down");
        assert!(right[1] < 0.0 && left[1] > 0.0, "out on each side (+y is left)");
        assert!(right[0] < 0.0, "a little back");
        // The bias turns it toward the hand's down: a hand rolled onto its side.
        let rolled = pole(&body, false, None, Some([0.0, 1.0, 0.0]), &ArmIk { pole_bias: 1.0, ..t() });
        assert!(near(rolled, [0.0, -1.0, 0.0], 1e-5));
    }

    #[test]
    fn a_shoulder_stays_behind_the_eye_however_the_head_turns() {
        for forward in [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.3, 0.2, -0.93], [0.0, 1.0, 0.9], [-1.0, 0.0, -0.2]] {
            let up_hint = if forward[2] < -0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
            let head = frame(forward, up_hint, [1.0, 2.0, 0.6]).unwrap();
            for left in [false, true] {
                let s = shoulder(&head, &body_frame(&head).unwrap(), left, &t()).unwrap();
                let ahead = dot(sub(s, head.position), head.forward);
                assert!(ahead <= -t().shoulder_behind_eye + 1e-6, "{forward:?} {left}: {ahead}");
            }
        }
        // Level, the shoulders sit below, apart and a little back.
        let head = frame([1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0; 3]).unwrap();
        let (r, l) = (shoulder(&head, &body_frame(&head).unwrap(), false, &t()).unwrap(), shoulder(&head, &body_frame(&head).unwrap(), true, &t()).unwrap());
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
            shoulders: [None; 2],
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
        let posed = pose(&scene(x), &t(), &mut nodes, &sides);
        assert!(posed.right && posed.left && !posed.clamped);
        let w = |i: usize| x.compose(&nodes[i]);
        // The hand and its finger did not move: the gun holds them.
        assert!(near(w(3).position, x.compose(&before[3]).position, 1e-5));
        assert!(near(w(4).position, x.compose(&before[4]).position, 1e-5));
        // The upper arm starts at the head's shoulder; the bones keep their lengths.
        let head = scene(x).head;
        assert!(near(w(1).position, shoulder(&head, &body_frame(&head).unwrap(), false, &t()).unwrap(), 1e-5));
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

    /// With the body's shoulder sockets, each upper arm roots on its
    /// socket, not the head's shoulder, and the hand stays on the gun; a
    /// hand past the stretch leads, the arm following it bent.
    #[test]
    fn the_arms_root_at_the_bodys_shoulder_sockets_and_a_far_hand_leads() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let before = nodes.clone();
        let sockets = [[-0.04, -0.08, -0.1], [-0.04, 0.08, -0.1]];
        let s = Scene { shoulders: sockets.map(Some), ..scene(x) };
        let posed = pose(&s, &t(), &mut nodes, &sides);
        assert!(posed.right && posed.left);
        assert_eq!(posed.from_body, [true, true]);
        let w = |n: &[NodeMatrix], i: usize| x.compose(&n[i]).position;
        assert!(near(w(&nodes, 1), sockets[0], 1e-5), "{:?}", w(&nodes, 1));
        assert!(near(posed.shoulders[0].unwrap(), sockets[0], 1e-6));
        assert!(near(w(&nodes, 3), x.compose(&before[3]).position, 1e-5), "the hand on the gun");
        // A right socket far behind: the hand still reaches the gun, the
        // root follows it off the socket, and the elbow stays bent.
        let mut far = before.clone();
        let s = Scene { shoulders: [Some([-0.6, -0.08, -0.1]), None], ..scene(x) };
        let posed = pose(&s, &t(), &mut far, &sides);
        assert!(posed.clamped && posed.from_body == [true, false]);
        // The clamped arm's upper arm collapses toward the elbow (confidence
        // 0), so the bend is read from the solved shoulder.
        let (sh, el, wr) = (posed.shoulders[0].unwrap(), w(&far, 2), w(&far, 3));
        assert_eq!(posed.confidence[0], 0.0, "a clamped arm's upper arm collapses");
        assert!(near(wr, x.compose(&before[3]).position, 1e-4), "the hand leads: {wr:?}");
        assert!(length(cross(sub(el, sh), sub(wr, el))) > 1e-6, "bent, not locked straight");
        // No socket: the head's rule.
        let mut head = before.clone();
        let posed = pose(&scene(x), &t(), &mut head, &sides);
        assert_eq!(posed.from_body, [false, false]);
    }

    #[test]
    fn the_off_hand_takes_the_fore_grip_of_a_two_handed_gun() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let on_gun = x.compose(&nodes[7]);
        // Untracked: the retail hand on the gun is the fore-grip.
        let posed = pose(&scene(x), &t(), &mut nodes, &sides);
        assert_eq!(posed.left_hold, Hold::ForeGrip);
        assert!(near(x.compose(&nodes[7]).position, on_gun.position, 1e-5));
        assert!(near(x.compose(&nodes[7]).forward, on_gun.forward, 1e-5));
        // A tracked left hand near the fore-grip takes it too.
        let (mut nodes, _) = arms(&x);
        let wrist_back = sided(t().wrist_from_grip, true);
        let near_grip = NodeMatrix { position: sub(add(on_gun.position, [0.0, 0.02, 0.0]), wrist_back), ..NodeMatrix::IDENTITY };
        let s = Scene { left_controller: Some(near_grip), ..scene(x) };
        assert_eq!(pose(&s, &t(), &mut nodes, &sides).left_hold, Hold::ForeGrip);
        assert!(near(x.compose(&nodes[7]).position, on_gun.position, 1e-5));
        // Taken away from the gun, it follows the controller.
        let (mut nodes, _) = arms(&x);
        let away = NodeMatrix { position: [0.1, 0.15, -0.1], ..NodeMatrix::IDENTITY };
        let s = Scene { left_controller: Some(away), ..scene(x) };
        assert_eq!(pose(&s, &t(), &mut nodes, &sides).left_hold, Hold::Free);
        assert!(near(x.compose(&nodes[7]).position, away.point(wrist_back), 1e-5));
        // The finger keeps its 2 cm from the hand, turned with it.
        let finger = sub(x.compose(&nodes[8]).position, away.point(wrist_back));
        assert!((length(finger) - 0.02).abs() < 1e-5, "the finger rides the hand: {finger:?}");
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
        let posed = pose(&s, &t(), &mut nodes, &sides);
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
        let posed = pose(&s, &t(), &mut nodes, &sides);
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
        let posed = pose(&scene(x), &t(), &mut nodes, &sides);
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
        let w = |n: &[NodeMatrix], i: usize| x.compose(&n[i]).position;
        // The left gun is just past the arm's reach: the shoulder the solve
        // starts from is the head's, moved toward the hand (`reach_shoulder`).
        let full = (length(sub(w(&nodes, 6), w(&nodes, 5))) + length(sub(w(&nodes, 7), w(&nodes, 6)))) * t().max_reach;
        let rest = shoulder(&s.head, &body_frame(&s.head).unwrap(), true, &t()).unwrap();
        let reached = reach_shoulder(&s.head, rest, left_gun_hand.position, full, &t());
        assert!(length(sub(reached, rest)) > 1e-3, "the reach moves it");
        let posed = pose(&s, &t(), &mut nodes, &sides);
        assert!(posed.left && posed.right && posed.left_hold == Hold::Gun);
        assert_eq!(posed.confidence[1], 1.0, "a sure pose: the upper arm is whole");
        assert!(near(w(&nodes, 7), left_gun_hand.position, 1e-5));
        // The drawn upper arm starts at the shoulder the solve used.
        assert!(near(w(&nodes, 5), reached, 1e-5), "{:?} vs {reached:?}", w(&nodes, 5));
    }

    /// `upper_arm: false` collapses a sure pose's upper arms outright.
    #[test]
    fn no_upper_arm_collapses_a_sure_pose() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let sure = pose(&scene(x), &t(), &mut nodes.clone(), &sides);
        assert_eq!(sure.confidence[0], 1.0);
        let posed = pose(&scene(x), &ArmIk { upper_arm: false, ..t() }, &mut nodes, &sides);
        assert!(posed.right && posed.confidence[0] == 0.0, "{posed:?}");
        assert!(x.compose(&nodes[1]).scale.abs() < 1e-6, "the upper arm is collapsed");
        assert!(x.compose(&nodes[2]).scale > 0.5, "the forearm stays");
    }

    #[test]
    fn off_or_hidden_arms_are_not_posed() {
        let x = x();
        let (mut nodes, sides) = arms(&x);
        let before = nodes.clone();
        assert_eq!(pose(&scene(x), &ArmIk { enabled: false, ..t() }, &mut nodes, &sides), Posed::default());
        let s = Scene { right_drawn: false, left_drawn: false, ..scene(x) };
        assert!(!pose(&s, &t(), &mut nodes, &sides).right);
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
