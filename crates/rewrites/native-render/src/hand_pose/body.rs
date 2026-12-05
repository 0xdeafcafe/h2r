//! The player's own body in VR: retail's look-down body (the first-person
//! body model, posed by the sim's unit nodes, so its legs walk and crouch
//! with the unit) moved under the headset and turned to the arms' body
//! heading, its head and the arms the IK draws folded away, and lowered
//! until none of its skin is near the eye
//! (docs/extensions/game/vr-head-look.md, "The own body"). Render only:
//! nothing here reaches the sim.

use frame_scene::NodeMatrix;
use frame_types::vr_tuning::OwnBody;

use super::BodyAnchor;

type V = [f32; 3];

/// What a node of the look-down body is, by its name alone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyPart {
    /// `head`: the helmet. Never drawn in VR.
    Head,
    /// `neck`: where the body hangs under the headset. Never drawn in VR.
    Neck,
    /// An `l_`/`r_` node from the upper arm to the fingertips: drawn only
    /// where the IK arms do not draw that side.
    Arm { left: bool },
    /// An `l_`/`r_` thigh, calf, foot or toe.
    Leg,
    /// The pelvis, the spine, the clavicles and anything else.
    Torso,
}

impl BodyPart {
    pub fn from_node_name(name: &str) -> Self {
        let name = name.to_ascii_lowercase();
        if name.starts_with("head") {
            return Self::Head;
        }
        if name == "neck" {
            return Self::Neck;
        }
        let left = if name.starts_with("l_") {
            true
        } else if name.starts_with("r_") {
            false
        } else {
            return Self::Torso;
        };
        let rest = &name[2..];
        if ["thigh", "calf", "foot", "toe", "leg", "knee", "ankle", "shin"].iter().any(|p| rest.contains(p)) {
            Self::Leg
        } else if rest.contains("clavicle") {
            Self::Torso
        } else {
            Self::Arm { left }
        }
    }
}

/// One node of a look-down body model: its part and its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BodyNode {
    /// What it is: its name's part, except that every node under a head,
    /// an arm or a leg is that head, arm or leg ([`BodyRig::new`]). `None`
    /// for an unnamed node with no such ancestor.
    pub part: Option<BodyPart>,
    pub parent: Option<usize>,
}

/// One skinned vertex of the body: up to four nodes, each with its weight
/// and the vertex in that node's rest frame (the node's inverse rest
/// matrix applied to the model-space vertex), so a pose's node matrices
/// skin it as the palette does: `Σ weight · node(local)`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkinVertex {
    pub influences: [(u16, f32, V); 4],
    pub count: u8,
}

/// A look-down body model as the own body poses it: its nodes and its
/// skin, read once when the model loads (`native_first_person_load`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BodyRig {
    pub nodes: Vec<BodyNode>,
    pub skin: Vec<SkinVertex>,
}

/// The most skin vertices a rig keeps: beyond it every `n`th is kept.
pub const SKIN_LIMIT: usize = 16384;

impl BodyRig {
    /// The rig of a model whose nodes have `names` and `parents` (`-1` a
    /// root) and inverse rest matrices `inverse_rest`, and whose vertices
    /// are (model-space position, model node indices, weights). A node's
    /// part is its name's ([`BodyPart::from_node_name`]) unless an
    /// ancestor is a head, an arm or a leg: then it is that ancestor's, so
    /// an Elite's mandibles go with its head and every finger, whatever
    /// its name, with its arm. Influences naming no node, or weighing
    /// nothing, are dropped and the rest renormalised.
    pub fn new(
        names: &[Option<&str>],
        parents: &[i16],
        inverse_rest: &[NodeMatrix],
        vertices: impl IntoIterator<Item = (V, [u16; 4], [f32; 4])>,
    ) -> Self {
        let n = names.len();
        let parent = |i: usize| parents.get(i).and_then(|&p| usize::try_from(p).ok()).filter(|&p| p < n && p != i);
        let own: Vec<Option<BodyPart>> = names.iter().map(|name| name.map(BodyPart::from_node_name)).collect();
        let nodes = (0..n)
            .map(|i| {
                // A head at or above the node, else the nearest arm or leg
                // at or above it; the walk stops at a cycle in a broken tag.
                let mut at = Some(i);
                let (mut head, mut limb) = (false, None);
                for _ in 0..n {
                    let Some(j) = at else { break };
                    match own[j] {
                        Some(BodyPart::Head) => head = true,
                        Some(part @ (BodyPart::Arm { .. } | BodyPart::Leg)) => limb = limb.or(Some(part)),
                        _ => {}
                    }
                    at = parent(j);
                }
                let part = if head { Some(BodyPart::Head) } else { limb.or(own[i]) };
                BodyNode { part, parent: parent(i) }
            })
            .collect();
        let mut skin: Vec<SkinVertex> = vertices
            .into_iter()
            .filter_map(|(position, indices, weights)| {
                let mut v = SkinVertex { influences: [(0, 0.0, [0.0; 3]); 4], count: 0 };
                let mut total = 0.0;
                for (&node, &w) in indices.iter().zip(&weights) {
                    let Some(rest) = inverse_rest.get(usize::from(node)).filter(|_| w > 0.0 && w.is_finite()) else { continue };
                    v.influences[usize::from(v.count)] = (node, w, rest.point(position));
                    v.count += 1;
                    total += w;
                }
                if v.count == 0 {
                    return None;
                }
                for influence in &mut v.influences[..usize::from(v.count)] {
                    influence.1 /= total;
                }
                Some(v)
            })
            .collect();
        if skin.len() > SKIN_LIMIT {
            let step = skin.len().div_ceil(SKIN_LIMIT);
            skin = skin.into_iter().step_by(step).collect();
        }
        Self { nodes, skin }
    }

    /// The node the body hangs under the headset by: its neck, else its
    /// head.
    fn neck(&self) -> Option<usize> {
        let find = |want: BodyPart| self.nodes.iter().position(|n| n.part == Some(want));
        find(BodyPart::Neck).or_else(|| find(BodyPart::Head))
    }
}

fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: V) -> f32 {
    dot(a, a).sqrt()
}

/// The yaw of `v` across the floor, `None` for a vertical one.
fn yaw_of(v: V) -> Option<f32> {
    (v[0].hypot(v[1]) > 1e-6).then(|| v[1].atan2(v[0]))
}

/// Where the body's neck goes: `neck_behind_eye` behind the eye along the
/// heading and `neck_below_eye` below it, the height taken only
/// `follow_height` of the way from the unit's own neck `neck`.
pub fn neck_target(neck: V, anchor: &BodyAnchor, t: &OwnBody) -> V {
    let eye = anchor.head.position;
    let h = anchor.heading;
    let z = eye[2] - t.neck_below_eye;
    [eye[0] - h[0] * t.neck_behind_eye, eye[1] - h[1] * t.neck_behind_eye, neck[2] + (z - neck[2]) * t.follow_height]
}

/// The rigid move that takes the unit's body (its neck at `neck`, facing
/// `facing`) to the neck target, turned about the vertical from the unit's
/// facing to the heading.
pub fn place(neck: V, facing: V, anchor: &BodyAnchor, t: &OwnBody) -> Option<NodeMatrix> {
    let turn = yaw_of(anchor.heading)? - yaw_of(facing)?;
    let (s, c) = turn.sin_cos();
    let r = NodeMatrix { scale: 1.0, forward: [c, s, 0.0], left: [-s, c, 0.0], up: [0.0, 0.0, 1.0], position: [0.0; 3] };
    let to = neck_target(neck, anchor, t);
    let turned = r.point(neck);
    let m = NodeMatrix { position: sub(to, turned), ..r };
    m.is_finite().then_some(m)
}

/// A node folded away: no axes and no scale, so every draw (the palette,
/// which multiplies by the scale, and one that reads the axes alone) puts
/// all its skin on `at`.
fn folded(at: V) -> NodeMatrix {
    NodeMatrix { scale: 0.0, forward: [0.0; 3], left: [0.0; 3], up: [0.0; 3], position: at }
}

/// The least `s >= 0` that moves every point of `points` (each relative to
/// the eye) `s` along the unit `d` to at least `r` from the eye. Each
/// point is too near over one open interval of `s` (the roots of
/// `|q + s·d|² = r²`); the answer is the first `s` in none of them.
pub fn clearance(points: impl IntoIterator<Item = V>, d: V, r: f32) -> f32 {
    let mut near: Vec<(f32, f32)> = points
        .into_iter()
        .filter_map(|q| {
            let b = dot(q, d);
            let disc = b * b - (dot(q, q) - r * r);
            (disc > 0.0).then(|| (-b - disc.sqrt(), -b + disc.sqrt()))
        })
        .filter(|&(_, to)| to > 0.0)
        .collect();
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut s = 0.0f32;
    for (from, to) in near {
        if from > s {
            break;
        }
        s = s.max(to);
    }
    s
}

/// Why [`pose`] drew no body.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotPosed {
    /// The rig has no neck or head node, or not one node per pose node.
    NoNeck,
    /// The heading or the unit's facing is vertical, or the move is not
    /// finite.
    NoHeading,
    /// Its skin would come within `near_eye` of the eye unless it were
    /// lowered `needed`, more than `max_drop`.
    TooNear { needed: f32 },
}

/// The own body as [`pose`] left it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Posed {
    /// The rigid move from the unit's pose to the drawn body, its drop
    /// included.
    pub moved: NodeMatrix,
    /// How far it was lowered below the neck target to clear the eye.
    pub drop: f32,
    /// The nearest of its skin to the eye once lowered.
    pub nearest: f32,
}

/// Poses the look-down body's `nodes` (world, as the sim posed the unit)
/// for the headset:
///
/// 1. each moved by [`place`] (`facing` the unit's forward);
/// 2. its head and neck, and the arms of the sides in `hide_arms` (right,
///    left), folded ([`folded`]) onto the joint where they hang from the
///    drawn body (the neck, a shoulder), so the skin they share with it
///    tapers to that joint instead of reaching for a far point;
/// 3. the whole body lowered the least that keeps every vertex of its
///    skin at least `near_eye` from the eye ([`clearance`]), at most
///    `max_drop`.
///
/// The nodes are left untouched when it returns an error.
pub fn pose(nodes: &mut [NodeMatrix], rig: &BodyRig, facing: V, anchor: &BodyAnchor, hide_arms: [bool; 2], t: &OwnBody) -> Result<Posed, NotPosed> {
    if rig.nodes.len() != nodes.len() {
        return Err(NotPosed::NoNeck);
    }
    let neck = rig.neck().ok_or(NotPosed::NoNeck)?;
    let m = place(nodes[neck].position, facing, anchor, t).ok_or(NotPosed::NoHeading)?;
    let hidden = |i: usize| match rig.nodes[i].part {
        Some(BodyPart::Head | BodyPart::Neck) => true,
        Some(BodyPart::Arm { left }) => hide_arms[usize::from(left)],
        _ => false,
    };
    let moved: Vec<NodeMatrix> = nodes.iter().map(|n| m.compose(n)).collect();
    let mut posed = moved.clone();
    for (i, node) in posed.iter_mut().enumerate() {
        if !hidden(i) {
            continue;
        }
        // The topmost hidden node of the chain this one hangs in.
        let mut root = i;
        for _ in 0..nodes.len() {
            match rig.nodes[root].parent.filter(|&p| hidden(p)) {
                Some(p) => root = p,
                None => break,
            }
        }
        *node = folded(moved[root].position);
    }
    let eye = anchor.head.position;
    let skinned = |posed: &[NodeMatrix]| -> Vec<V> {
        if rig.skin.is_empty() {
            // No skin read: the drawn joints stand in for it.
            return (0..posed.len()).filter(|&i| !hidden(i)).map(|i| sub(posed[i].position, eye)).collect();
        }
        rig.skin
            .iter()
            .map(|v| {
                let mut p = [0.0; 3];
                for &(node, w, local) in &v.influences[..usize::from(v.count)] {
                    let q = posed[usize::from(node)].point(local);
                    for k in 0..3 {
                        p[k] += w * q[k];
                    }
                }
                sub(p, eye)
            })
            .collect()
    };
    let points = skinned(&posed);
    let down = [0.0, 0.0, -1.0];
    // A hair past the sphere, so the nearest vertex is not on it.
    let drop = clearance(points.iter().copied(), down, t.near_eye);
    let drop = if drop > 0.0 { drop + 1e-4 } else { 0.0 };
    if drop > t.max_drop {
        return Err(NotPosed::TooNear { needed: drop });
    }
    let nearest = points.iter().map(|q| length([q[0], q[1], q[2] - drop])).fold(f32::INFINITY, f32::min);
    for node in &mut posed {
        node.position[2] -= drop;
    }
    nodes.copy_from_slice(&posed);
    let moved = NodeMatrix { position: [m.position[0], m.position[1], m.position[2] - drop], ..m };
    Ok(Posed { moved, drop, nearest })
}

#[cfg(test)]
mod tests;
