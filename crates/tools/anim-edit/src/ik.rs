//! Limb IK and look-at, for the Pose page (docs/apps/studio/pose-studio.md,
//! "IK and look") and a clip's foot lock: pure functions over a skeleton's local rotations and
//! translations, in model space, returning the local rotations to key.
//!
//! ```text
//!   a upper ──── b lower (elbow, knee) ──── c end (hand, foot)
//!   target t: where c should be; pole p: the side b bends toward
//!   d = |t − a| clamped to the reach; b′ from the law of cosines in the
//!   plane of (t − a) and (p − a); the upper turns (b − a) onto (b′ − a),
//!   then the lower turns the moved c onto t.
//! ```

use crate::Node;
use crate::skeleton::{parent_of, tree_order};
use crate::turn::{IDENTITY, conj, hamilton, rotate, unit};

/// A two-bone limb a hand or a foot ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limb {
    pub upper: usize,
    pub lower: usize,
    pub end: usize,
}

/// Each node's model-space rotation and position from its local ones,
/// parents first.
pub fn world(nodes: &[Node], local: &[([f32; 4], [f32; 3])]) -> Vec<([f32; 4], [f32; 3])> {
    let mut w = vec![(IDENTITY, [0.0; 3]); nodes.len()];
    for (i, _) in tree_order(nodes) {
        let Some(&(r, t)) = local.get(i) else { continue };
        w[i] = match parent_of(nodes, i) {
            Some(p) => (unit(hamilton(w[p].0, r)), add(w[p].1, rotate(w[p].0, t))),
            None => (r, t),
        };
    }
    w
}

fn lower_name(nodes: &[Node], i: usize) -> Option<String> {
    nodes.get(i)?.name.as_deref().map(str::to_ascii_lowercase)
}

/// The limb `end` ends: a hand under a forearm under an upper arm, or a
/// foot under a calf under a thigh, by name. None for any other bone.
pub fn limb(nodes: &[Node], end: usize) -> Option<Limb> {
    let name = lower_name(nodes, end)?;
    let (mid, top) = if name.contains("hand") {
        ("forearm", "upperarm")
    } else if name.contains("foot") {
        ("calf", "thigh")
    } else {
        return None;
    };
    let lower = parent_of(nodes, end)?;
    let upper = parent_of(nodes, lower)?;
    (lower_name(nodes, lower)?.contains(mid) && lower_name(nodes, upper)?.contains(top)).then_some(Limb { upper, lower, end })
}

/// Every limb of the skeleton.
pub fn limbs(nodes: &[Node]) -> Vec<Limb> {
    (0..nodes.len()).filter_map(|i| limb(nodes, i)).collect()
}

/// Where the pole handle starts: out from the limb's line through its
/// elbow or knee, an upper bone's length away.
pub fn default_pole(world: &[([f32; 4], [f32; 3])], l: Limb) -> [f32; 3] {
    let (a, b, c) = (world[l.upper].1, world[l.lower].1, world[l.end].1);
    let line = sub(c, a);
    let along = norm(line).map_or([0.0; 3], |d| scale(d, dot(sub(b, a), d)));
    let out = norm(sub(sub(b, a), along)).unwrap_or([0.0, 0.0, 1.0]);
    add(b, scale(out, len(sub(b, a)).max(0.05)))
}

/// The angle inside `l`'s elbow or knee, in degrees: 180 is a straight limb.
/// None for a limb of zero-length bones.
pub fn bend(world: &[([f32; 4], [f32; 3])], l: Limb) -> Option<f32> {
    let [a, b, c] = [l.upper, l.lower, l.end].map(|n| world[n].1);
    Some(dot(norm(sub(a, b))?, norm(sub(c, b))?).clamp(-1.0, 1.0).acos().to_degrees())
}

/// Where `l`'s end goes for its elbow or knee to bend to `degrees`: nearer
/// its root or further, on the line they are on.
pub fn bent_to(world: &[([f32; 4], [f32; 3])], l: Limb, degrees: f32) -> Option<[f32; 3]> {
    let [a, b, c] = [l.upper, l.lower, l.end].map(|n| world[n].1);
    let (upper, lower) = (len(sub(b, a)), len(sub(c, b)));
    let far = upper * upper + lower * lower - 2.0 * upper * lower * degrees.to_radians().cos();
    let line = norm(sub(c, a)).or_else(|| norm(sub(b, a)))?;
    Some(add(a, scale(line, far.max(0.0).sqrt())))
}

/// The local rotations of `l`'s upper and lower bones that put its end
/// at `target`, its elbow or knee bent toward `pole` (both model space).
/// A target out of reach stretches the limb straight toward it. None for
/// a limb of zero-length bones.
pub fn solve(nodes: &[Node], local: &[([f32; 4], [f32; 3])], l: Limb, target: [f32; 3], pole: [f32; 3]) -> Option<([f32; 4], [f32; 4])> {
    const EPS: f32 = 1e-5;
    let w = world(nodes, local);
    let (a, b, c) = (w[l.upper].1, w[l.lower].1, w[l.end].1);
    let (l1, l2) = (len(sub(b, a)), len(sub(c, b)));
    if l1 < EPS || l2 < EPS {
        return None;
    }
    let to = sub(target, a);
    let dir = norm(to).or_else(|| norm(sub(c, a)))?;
    let d = len(to).clamp((l1 - l2).abs() + 1e-4, l1 + l2 - 1e-4);
    let toward = sub(pole, a);
    let up = norm(sub(toward, scale(dir, dot(toward, dir))))
        .or_else(|| norm(sub(sub(b, a), scale(dir, dot(sub(b, a), dir)))))
        .unwrap_or_else(|| any_normal(dir));
    let cos_a = ((l1 * l1 + d * d - l2 * l2) / (2.0 * l1 * d)).clamp(-1.0, 1.0);
    let sin_a = (1.0 - cos_a * cos_a).max(0.0).sqrt();
    let elbow = add(a, add(scale(dir, l1 * cos_a), scale(up, l1 * sin_a)));
    let q1 = arc(sub(b, a), sub(elbow, a));
    let upper_world = unit(hamilton(q1, w[l.upper].0));
    let moved_end = add(a, rotate(q1, sub(c, a)));
    let q2 = arc(sub(moved_end, elbow), sub(add(a, scale(dir, d)), elbow));
    let lower_world = unit(hamilton(q2, hamilton(q1, w[l.lower].0)));
    let parent = parent_of(nodes, l.upper).map_or(IDENTITY, |p| w[p].0);
    Some((unit(hamilton(conj(parent), upper_world)), unit(hamilton(conj(upper_world), lower_world))))
}

/// The head and the neck under it, by name, for the Look tool.
pub fn head_and_neck(nodes: &[Node]) -> Option<(usize, Option<usize>)> {
    let head = (0..nodes.len()).find(|&i| lower_name(nodes, i).is_some_and(|n| n.ends_with("head") && !n.contains("fore")))?;
    let neck = parent_of(nodes, head).filter(|&p| lower_name(nodes, p).is_some_and(|n| n.contains("neck")));
    Some((head, neck))
}

/// The share of a look the head takes; the neck takes the rest.
pub const HEAD_SHARE: f32 = 0.7;

/// The local rotations that turn the head (70 %) and the neck (30 %) so
/// that a point at `from` in front of the face swings to `to` (model
/// space): the look is a turn of the face's line, whichever axis the
/// model's head faces down.
pub fn look(nodes: &[Node], local: &[([f32; 4], [f32; 3])], head: usize, neck: Option<usize>, from: [f32; 3], to: [f32; 3]) -> Vec<(usize, [f32; 4])> {
    let w = world(nodes, local);
    let eye = w[head].1;
    let q = arc(sub(from, eye), sub(to, eye));
    let parent_world = |i: usize, placed: &[(usize, [f32; 4])]| {
        parent_of(nodes, i).map_or(IDENTITY, |p| placed.iter().find(|(n, _)| *n == p).map_or(w[p].0, |(_, r)| *r))
    };
    let mut placed: Vec<(usize, [f32; 4])> = Vec::new();
    let mut out = Vec::new();
    let share = if neck.is_some() { HEAD_SHARE } else { 1.0 };
    let q_neck = part(q, 1.0 - share);
    if let Some(n) = neck {
        let world = unit(hamilton(q_neck, w[n].0));
        out.push((n, unit(hamilton(conj(parent_world(n, &placed)), world))));
        placed.push((n, world));
    }
    let head_world = unit(hamilton(part(q, share), hamilton(if neck.is_some() { q_neck } else { IDENTITY }, w[head].0)));
    out.push((head, unit(hamilton(conj(parent_world(head, &placed)), head_world))));
    out
}

/// The shortest turn taking the direction of `u` onto that of `v`.
pub fn arc(u: [f32; 3], v: [f32; 3]) -> [f32; 4] {
    let (Some(u), Some(v)) = (norm(u), norm(v)) else { return IDENTITY };
    let d = dot(u, v);
    if d < -0.999_999 {
        let [x, y, z] = any_normal(u);
        return [x, y, z, 0.0];
    }
    let [x, y, z] = cross(u, v);
    unit([x, y, z, 1.0 + d])
}

/// `t` of the turn `q` about its own axis (0 none, 1 all of it).
pub fn part(q: [f32; 4], t: f32) -> [f32; 4] {
    let q = if q[3] < 0.0 { q.map(|v| -v) } else { q };
    let angle = 2.0 * q[3].clamp(-1.0, 1.0).acos();
    let Some(axis) = norm([q[0], q[1], q[2]]) else { return IDENTITY };
    let (s, c) = (t * angle * 0.5).sin_cos();
    [axis[0] * s, axis[1] * s, axis[2] * s, c]
}

pub(crate) fn any_normal(v: [f32; 3]) -> [f32; 3] {
    let other = if v[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    norm(cross(v, other)).unwrap_or([0.0, 0.0, 1.0])
}

pub(crate) fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub(crate) fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn scale(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

pub(crate) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn len(a: [f32; 3]) -> f32 {
    dot(a, a).sqrt()
}

pub(crate) fn norm(a: [f32; 3]) -> Option<[f32; 3]> {
    let l = len(a);
    (l > 1e-9 && l.is_finite()).then(|| scale(a, 1.0 / l))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(name: &str, parent: i16) -> Node {
        Node { name: Some(name.to_owned()), parent }
    }

    /// An invented arm along +x: shoulder at the origin, one unit to the
    /// elbow, one to the hand.
    fn arm() -> (Vec<Node>, Vec<([f32; 4], [f32; 3])>) {
        let nodes = vec![node("pelvis", -1), node("r upperarm", 0), node("r forearm", 1), node("r hand", 2), node("neck", 0), node("head", 4)];
        let local = vec![
            (IDENTITY, [0.0; 3]),
            (IDENTITY, [0.0; 3]),
            (IDENTITY, [1.0, 0.0, 0.0]),
            (IDENTITY, [1.0, 0.0, 0.0]),
            (IDENTITY, [0.0, 0.0, 1.0]),
            (IDENTITY, [0.0, 0.0, 0.2]),
        ];
        (nodes, local)
    }

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        len(sub(a, b)) < 1e-3
    }

    #[test]
    fn the_hand_reaches_the_target_with_the_elbow_toward_the_pole() {
        let (nodes, mut local) = arm();
        let l = limb(&nodes, 3).expect("the hand ends a limb");
        assert_eq!(l, Limb { upper: 1, lower: 2, end: 3 });
        assert_eq!(limb(&nodes, 2), None, "a forearm ends no limb");
        let target = [1.2, 0.8, 0.0];
        let (upper, lower) = solve(&nodes, &local, l, target, [0.5, 0.0, 1.0]).unwrap();
        local[1].0 = upper;
        local[2].0 = lower;
        let w = world(&nodes, &local);
        assert!(close(w[3].1, target), "the hand at {:?}", w[3].1);
        assert!(w[2].1[2] > 0.1, "the elbow bends toward the pole: {:?}", w[2].1);
        assert!((len(sub(w[2].1, w[1].1)) - 1.0).abs() < 1e-3, "the bones keep their length");
    }

    #[test]
    fn a_target_out_of_reach_stretches_the_arm_toward_it() {
        let (nodes, mut local) = arm();
        let l = limb(&nodes, 3).unwrap();
        let (upper, lower) = solve(&nodes, &local, l, [0.0, 5.0, 0.0], [0.0, 0.0, 1.0]).unwrap();
        local[1].0 = upper;
        local[2].0 = lower;
        let w = world(&nodes, &local);
        assert!(w[3].1[1] > 1.99 && w[3].1[0].abs() < 0.05, "straight up y: {:?}", w[3].1);
    }

    #[test]
    fn a_look_turns_the_head_most_and_the_neck_the_rest() {
        let (nodes, mut local) = arm();
        let (head, neck) = head_and_neck(&nodes).unwrap();
        assert_eq!((head, neck), (5, Some(4)));
        let eye = world(&nodes, &local)[head].1;
        let from = add(eye, [1.0, 0.0, 0.0]);
        let to = add(eye, [0.0, 1.0, 0.0]);
        for (n, r) in look(&nodes, &local, head, neck, from, to) {
            local[n].0 = r;
        }
        let w = world(&nodes, &local);
        let facing = rotate(w[head].0, [1.0, 0.0, 0.0]);
        assert!(close(facing, [0.0, 1.0, 0.0]), "the face turned a quarter: {facing:?}");
        let neck_turn = 2.0 * w[4].0[3].clamp(-1.0, 1.0).acos();
        assert!((neck_turn.to_degrees() - 27.0).abs() < 0.5, "the neck takes 30 %: {}", neck_turn.to_degrees());
    }
}
#[cfg(test)]
mod bend_tests {
    use super::*;

    #[test]
    fn a_limb_bends_to_the_angle_asked_for() {
        let nodes: Vec<Node> = [-1, 0, 1].map(|parent| Node { name: None, parent }).into();
        let mut local = vec![(IDENTITY, [0.0, 0.0, 1.0]), (IDENTITY, [1.0, 0.0, 0.0]), (IDENTITY, [0.6, 0.0, -0.4])];
        let l = Limb { upper: 0, lower: 1, end: 2 };
        for degrees in [35.0, 90.0, 140.0, 175.0] {
            let now = world(&nodes, &local);
            let (to, pole) = (bent_to(&now, l, degrees).unwrap(), default_pole(&now, l));
            let (upper, lower) = solve(&nodes, &local, l, to, pole).unwrap();
            (local[0].0, local[1].0) = (upper, lower);
            let is = bend(&world(&nodes, &local), l).unwrap();
            assert!((is - degrees).abs() < 0.5, "{is} is not {degrees}");
        }
    }
}

