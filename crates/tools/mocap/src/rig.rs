use glam::{Mat3, Quat, Vec3};

use crate::{Bone, Clean, Foot, Hand, Joint, Map, Part, Skeleton};

impl Map {
    pub fn guess(skeleton: &Skeleton) -> Self {
        let names: Vec<_> = skeleton
            .bones
            .iter()
            .map(|bone| node_name(&bone.name))
            .collect();
        let mut map = Self::default();
        for part in Joint::ALL {
            let names_for_part = aliases(part);
            let match_ = names_for_part
                .iter()
                .find_map(|name| names.iter().position(|node| node == name));
            if let Some(node) = match_ {
                map.bones.insert(part, node);
            } else {
                map.missing.push(part);
            }
        }
        map
    }

    /// The missing parts he is the worse for. The crown of the head goes with
    /// the head: no character of the game has a bone for it.
    pub fn lacks(&self) -> impl Iterator<Item = Part> + '_ {
        let head = self.bones.contains_key(&Joint::CenterHead);
        self.missing.iter().copied().filter(move |part| *part != Joint::TopHead || !head)
    }

    /// Edit one assignment and keep the list of missing parts in joint order.
    /// A node previously assigned to another part moves to this one.
    pub fn set(&mut self, part: Part, node: Option<usize>) {
        self.bones.remove(&part);
        if let Some(node) = node {
            self.bones.retain(|_, assigned| *assigned != node);
            self.bones.insert(part, node);
        }
        self.missing = Joint::ALL
            .into_iter()
            .filter(|part| !self.bones.contains_key(part))
            .collect();
    }
}

fn node_name(name: &str) -> String {
    let name = name.trim().to_ascii_lowercase();
    let name = name
        .strip_prefix("bip01 ")
        .or_else(|| name.strip_prefix("bip01_"))
        .unwrap_or(&name);
    name.replace([' ', '-'], "_")
}

fn aliases(joint: Joint) -> &'static [&'static str] {
    use Joint::*;
    match joint {
        Root => &["pelvis", "hips", "root", "base", "bip01"],
        Spine => &["spine", "spine0", "spine_0", "spine1", "spine_1"],
        CenterShoulder => &[
            "neck", "neck0", "neck_0", "neck1", "neck_1", "spine2", "chest",
        ],
        CenterHead => &["head", "head1", "head_1"],
        TopHead => &["head_tip", "head_top", "head_end", "crown"],
        LeftShoulder => &["l_upperarm", "l_upper_arm", "left_upper_arm", "l_shoulder"],
        LeftElbow => &[
            "l_forearm",
            "l_lowerarm",
            "l_lower_arm",
            "left_forearm",
            "l_elbow",
        ],
        LeftWrist => &["l_hand", "left_hand", "l_wrist"],
        RightShoulder => &["r_upperarm", "r_upper_arm", "right_upper_arm", "r_shoulder"],
        RightElbow => &[
            "r_forearm",
            "r_lowerarm",
            "r_lower_arm",
            "right_forearm",
            "r_elbow",
        ],
        RightWrist => &["r_hand", "right_hand", "r_wrist"],
        LeftHip => &["l_thigh", "left_thigh", "l_hip", "l_upperleg"],
        LeftKnee => &["l_calf", "l_shin", "left_calf", "l_knee", "l_lowerleg"],
        LeftAnkle => &["l_foot", "left_foot", "l_ankle"],
        RightHip => &["r_thigh", "right_thigh", "r_hip", "r_upperleg"],
        RightKnee => &["r_calf", "r_shin", "right_calf", "r_knee", "r_lowerleg"],
        RightAnkle => &["r_foot", "right_foot", "r_ankle"],
    }
}

pub(super) const METRES_PER_WORLD_UNIT: f32 = 3.048;
pub(super) const HUMAN_HEIGHT: f32 = 1.8;
pub(super) type Joints = [Option<Vec3>; crate::JOINTS];

/// X forward, Y left, Z up.
pub(super) fn game_axes([x, y, z]: [f32; 3]) -> Vec3 {
    Vec3::new(z, x, y)
}

#[derive(Clone, Copy, Default)]
struct Transform {
    p: Vec3,
    q: Quat,
}

impl Transform {
    fn then(self, local: Self) -> Self {
        Self {
            p: self.p + self.q * local.p,
            q: (self.q * local.q).normalize(),
        }
    }
}

pub(super) struct Rig {
    local: Vec<Transform>,
    rest: Vec<Transform>,
    parent: Vec<Option<usize>>,
    order: Vec<usize>,
    nodes: [Option<usize>; crate::JOINTS],
    limbs: [Option<Limb>; 4],
    fingers: Vec<(usize, Foot, Vec3)>,
    torso: Option<Quat>,
    height: Option<f32>,
}

#[derive(Clone, Copy)]
struct Limb {
    joints: [Joint; 3],
    nodes: [usize; 3],
    upper: Vec3,
    lower: Vec3,
    pole: Vec3,
    /// The rest knee chooses the flexion side, including reverse-bent rigs.
    knee_sign: f32,
    foot: Option<Foot>,
}

#[derive(Clone)]
pub(super) struct Fitted {
    pub root: Vec3,
    pub rotations: Vec<Quat>,
}

impl Rig {
    pub fn new(skeleton: &Skeleton, map: &Map) -> Self {
        let local: Vec<_> = skeleton.bones.iter().map(local_transform).collect();
        let mut parent: Vec<_> = skeleton
            .bones
            .iter()
            .enumerate()
            .map(|(node, bone)| {
                bone.parent
                    .filter(|&parent| parent != node && parent < local.len())
            })
            .collect();

        // Walk each ancestry once. Break malformed cycles so permissive previews
        // still give one finite pose per node in the original graph order.
        let mut order = Vec::with_capacity(local.len());
        let mut state = vec![0; local.len()];
        for initial in 0..local.len() {
            let mut chain = Vec::new();
            let mut node = initial;
            while state[node] == 0 {
                state[node] = 1;
                chain.push(node);
                match parent[node] {
                    Some(next) if state[next] != 1 => node = next,
                    Some(_) => {
                        parent[node] = None;
                        break;
                    }
                    None => break,
                }
            }
            for node in chain.into_iter().rev() {
                state[node] = 2;
                order.push(node);
            }
        }
        let nodes = Joint::ALL.map(|part| {
            map.bones
                .get(&part)
                .copied()
                .filter(|&node| node < local.len())
        });
        let mut rig = Self {
            rest: local.clone(),
            local,
            parent,
            order,
            nodes,
            limbs: [None; 4],
            fingers: Vec::new(),
            torso: None,
            height: None,
        };
        rig.rest = rig.world(
            &rig.local.iter().map(|t| t.q).collect::<Vec<_>>(),
            Vec3::ZERO,
        );
        let positions = nodes.map(|node| node.map(|n| rig.rest[n].p));
        rig.torso = chest(&positions);
        rig.height = rig.rest_height();
        use Joint::*;
        for (index, (joints, foot)) in [
            ([LeftShoulder, LeftElbow, LeftWrist], None),
            ([RightShoulder, RightElbow, RightWrist], None),
            ([LeftHip, LeftKnee, LeftAnkle], Some(Foot::Left)),
            ([RightHip, RightKnee, RightAnkle], Some(Foot::Right)),
        ]
        .into_iter()
        .enumerate()
        {
            rig.limbs[index] = rig.limb(joints, foot);
        }
        rig.fingers = rig.finger_axes(skeleton);
        rig
    }

    pub fn scale(&self, height: f32) -> f32 {
        let height = if height.is_finite() && height > 0.1 {
            height
        } else {
            HUMAN_HEIGHT
        };
        self.height
            .map_or(1.0 / METRES_PER_WORLD_UNIT, |rest| rest / height)
    }

    fn rest_height(&self) -> Option<f32> {
        use Joint::*;
        let position = |joint: Joint| self.nodes[joint as usize].map(|n| self.rest[n].p.z);
        let ankles = [position(LeftAnkle), position(RightAnkle)]
            .into_iter()
            .flatten()
            .min_by(f32::total_cmp)?;
        let top = position(TopHead).or_else(|| {
            let height = position(CenterHead)?;
            let neck = position(CenterShoulder).unwrap_or(height);
            Some(height + (height - neck).max(0.0) * 0.5)
        })?;
        (top > ankles + 1e-4).then_some(top - ankles)
    }

    pub fn len(&self) -> usize {
        self.local.len()
    }

    pub fn node(&self, joint: Joint) -> Option<usize> {
        self.nodes[joint as usize]
    }

    pub fn parent(&self, node: usize) -> Option<usize> {
        self.parent[node]
    }

    pub fn root(&self) -> Option<usize> {
        self.parent.iter().position(Option::is_none)
    }

    /// Every node after the one it hangs from.
    pub fn order(&self) -> &[usize] {
        &self.order
    }

    /// Which way each node is turned in the character's space.
    pub fn turns(&self, pose: &Fitted) -> Vec<Quat> {
        self.world(&pose.rotations, pose.root).into_iter().map(|t| t.q).collect()
    }

    /// The right wrist and what hangs from it, held as `his` holds them.
    pub fn hold_grip(&self, pose: &mut Fitted, his: &Fitted) {
        self.hold_hand(pose, his, Joint::RightWrist);
    }

    fn hold_hand(&self, pose: &mut Fitted, his: &Fitted, wrist: Joint) {
        let Some(hand) = self.node(wrist) else { return };
        for node in 0..self.len() {
            if node == hand || self.is_descendant(node, hand) {
                pose.rotations[node] = his.rotations[node];
            }
        }
    }

    /// The left hand where `his` has it from the right hand: on the weapon the
    /// right hand holds.
    pub fn hold_barrel(&self, pose: &mut Fitted, his: &Fitted) {
        let (Some(limb), Some(right)) = (self.limbs[0], self.node(Joint::RightWrist)) else { return };
        let [shoulder, elbow, left] = limb.nodes;
        self.hold_hand(pose, his, Joint::LeftWrist);
        let theirs = self.world(&his.rotations, his.root);
        let mine = self.world(&pose.rotations, pose.root);
        let back = theirs[right].q.conjugate();
        let held = Transform {
            p: back * (theirs[left].p - theirs[right].p),
            q: back * theirs[left].q,
        };
        let target = mine[right].then(held);
        let axis = (target.p - mine[shoulder].p).normalize_or_zero();
        let bent = reject(mine[elbow].p - mine[shoulder].p, axis);
        let pole = bent.try_normalize().unwrap_or(limb.pole);
        self.reach(pose, limb, target.p, pole, 2.67, Some(target.q));
    }

    fn is_descendant(&self, child: usize, ancestor: usize) -> bool {
        let mut next = self.parent[child];
        while let Some(node) = next {
            if node == ancestor {
                return true;
            }
            next = self.parent[node];
        }
        false
    }

    fn limb(&self, joints: [Joint; 3], foot: Option<Foot>) -> Option<Limb> {
        let [a, b, c] = joints.map(|joint| self.nodes[joint as usize]);
        let [a, b, c] = [a?, b?, c?];
        if !self.is_descendant(b, a) || !self.is_descendant(c, b) {
            return None;
        }
        let upper = self.rest[b].p - self.rest[a].p;
        // A horselink and its local transform are retained inside this span.
        let lower = self.rest[c].p - self.rest[b].p;
        let reach = (upper + lower).try_normalize()?;
        if upper.length_squared().min(lower.length_squared()) < 1e-10 {
            return None;
        }
        let forward = self.torso.map_or(Vec3::X, |basis| basis * Vec3::X);
        let bent = reject(upper, reach).try_normalize();
        let pole = bent.unwrap_or_else(|| perpendicular(forward, reach));
        let knee_sign = if foot.is_some() && pole.dot(forward) < -0.15 {
            -1.0
        } else {
            1.0
        };
        Some(Limb {
            joints,
            nodes: [a, b, c],
            upper,
            lower,
            pole,
            knee_sign,
            foot,
        })
    }

    fn finger_axes(&self, skeleton: &Skeleton) -> Vec<(usize, Foot, Vec3)> {
        let mut axes = Vec::new();
        for (foot, hand, side) in [
            (Foot::Left, Joint::LeftWrist, "l_"),
            (Foot::Right, Joint::RightWrist, "r_"),
        ] {
            let Some(hand) = self.nodes[hand as usize] else {
                continue;
            };
            for (node, bone) in skeleton.bones.iter().enumerate() {
                let name = node_name(&bone.name);
                let Some(digit) = name.strip_prefix(side) else {
                    continue;
                };
                if ![
                    "finger", "thumb", "index", "middle", "ring", "pinky", "little",
                ]
                .iter()
                .any(|label| digit.starts_with(label))
                    || !self.is_descendant(node, hand)
                {
                    continue;
                }
                let next = self.parent.iter().position(|&parent| parent == Some(node));
                let base = self.rest[node];
                let end = next.map_or(
                    base.p - self.rest[self.parent[node].unwrap_or(hand)].p,
                    |n| self.rest[n].p - base.p,
                );
                let direction = end.normalize_or_zero();
                if direction == Vec3::ZERO {
                    continue;
                }
                // Rest rig has no finger measurement. Curl out of the palm
                // plane with the same basis as the character's forward axis.
                let forward = self.torso.map_or(Vec3::X, |basis| basis * Vec3::X);
                let axis = direction
                    .cross(perpendicular(forward, direction))
                    .normalize();
                axes.push((node, foot, base.q.conjugate() * axis));
            }
        }
        axes
    }

    fn world(&self, rotations: &[Quat], offset: Vec3) -> Vec<Transform> {
        let mut world = vec![Transform::default(); self.local.len()];
        let root = self.parent.iter().position(Option::is_none);
        for &node in &self.order {
            let local = Transform {
                q: rotations[node],
                ..self.local[node]
            };
            world[node] = self.parent[node].map_or(
                Transform {
                    p: local.p
                        + if Some(node) == root {
                            offset
                        } else {
                            Vec3::ZERO
                        },
                    ..local
                },
                |parent| world[parent].then(local),
            );
        }
        world
    }

    pub fn set_world(&self, pose: &mut Fitted, node: usize, q: Quat) {
        let parent = self.parent[node].map_or(Quat::IDENTITY, |parent| {
            let mut q = pose.rotations[parent];
            let mut ancestor = self.parent[parent];
            while let Some(next) = ancestor {
                q = pose.rotations[next] * q;
                ancestor = self.parent[next];
            }
            q.normalize()
        });
        pose.rotations[node] = (parent.conjugate() * q).normalize();
    }

    /// Aim a rest span at a captured direction and recover twist from the
    /// bend plane or the body basis.
    fn aim_span(&self, pose: &mut Fitted, span: [usize; 2], target: Vec3, orientation: Quat) {
        let [node, end] = span;
        let rest = self.rest[end].p - self.rest[node].p;
        if let Some((rest, target)) = rest.try_normalize().zip(target.try_normalize()) {
            let rest_axis = orientation * rest;
            let turn = Quat::from_rotation_arc(rest_axis, target);
            self.set_world(pose, node, turn * orientation * self.rest[node].q);
        }
    }

    pub fn fit(&self, joints: &Joints, mut root: Vec3, clean: &Clean) -> Fitted {
        if clean.stay_on_spot {
            root = Vec3::new(0.0, 0.0, root.z);
        }
        let mut pose = Fitted {
            root,
            rotations: self.local.iter().map(|t| t.q).collect(),
        };
        let observed = chest(joints).zip(self.torso);
        let body = observed.map_or(Quat::IDENTITY, |(now, rest)| now * rest.conjugate());
        let hip = pelvis(joints).zip(self.torso).map_or(body, |(now, rest)| {
            (now * rest.conjugate()).slerp(body, 0.35)
        });
        let node = |joint: Joint| self.nodes[joint as usize];
        let at = |joint: Joint| joints[joint as usize];
        use Joint::*;
        if let Some(root) = node(Root) {
            self.set_world(&mut pose, root, hip * self.rest[root].q);
        }
        for (from, to, tilt) in [
            (Spine, CenterShoulder, body),
            (CenterShoulder, CenterHead, body),
            (CenterHead, TopHead, body),
        ] {
            let (Some(a), Some(direction)) = (node(from), at(from).zip(at(to)).map(|(a, b)| b - a))
            else {
                continue;
            };
            if let Some(b) = node(to) {
                self.aim_span(&mut pose, [a, b], direction, tilt);
            } else if from == CenterHead
                && let Some(direction) = direction.try_normalize()
            {
                let up = self.torso.map_or(Vec3::Z, |basis| basis * Vec3::Z);
                let q = Quat::from_rotation_arc(tilt * up, direction) * tilt;
                self.set_world(&mut pose, a, q * self.rest[a].q);
            }
        }
        for limb in self.limbs.iter().flatten() {
            self.fit_limb(
                &mut pose,
                *limb,
                joints,
                if limb.foot.is_some() { hip } else { body },
                clean,
            );
        }
        for &(node, side, axis) in &self.fingers {
            let hand = match side {
                Foot::Left => clean.left_hand,
                Foot::Right => clean.right_hand,
            };
            let curl = match hand {
                Hand::Open => -0.22,
                Hand::Relaxed => 0.0,
                Hand::Closed => 0.95,
            };
            pose.rotations[node] *= Quat::from_axis_angle(axis, curl);
        }
        pose
    }

    fn fit_limb(&self, pose: &mut Fitted, limb: Limb, joints: &Joints, body: Quat, clean: &Clean) {
        let [Some(a), Some(b), Some(c)] = limb.joints.map(|j| joints[j as usize]) else {
            return;
        };
        let upper = b - a;
        let lower = c - b;
        let Some((upper_unit, lower_unit)) = upper.try_normalize().zip(lower.try_normalize())
        else {
            return;
        };
        let Some(mut axis) = (c - a).try_normalize().or_else(|| upper.try_normalize()) else {
            return;
        };
        let lengths = [limb.upper.length(), limb.lower.length()];
        let flex = upper_unit.angle_between(lower_unit);
        let max_flex: f32 = if clean.limit_bends { 2.67 } else { 3.09 };
        let flex = flex.min(max_flex);
        let range =
            (lengths[0].powi(2) + lengths[1].powi(2) + 2.0 * lengths[0] * lengths[1] * flex.cos())
                .sqrt();

        let rest_axis = (limb.upper + limb.lower).normalize();
        let rest_pole = Quat::from_rotation_arc(body * rest_axis, axis) * (body * limb.pole);
        let observed = reject(upper, axis).try_normalize();
        let mut pole = observed.map_or(rest_pole, |pole| pole * limb.knee_sign);
        if limb.foot.is_some() && clean.limit_bends && pole.dot(rest_pole) < 0.0 {
            pole = rest_pole;
        }
        // Keep the reconstructed wrist out of the shoulder/hip volume.
        let world = self.world(&pose.rotations, pose.root);
        let start = world[limb.nodes[0]].p;
        if limb.foot.is_none() && clean.keep_arms_out {
            let side = if limb.joints[0] == Joint::LeftShoulder {
                1.0
            } else {
                -1.0
            };
            let right = body * -Vec3::Y;
            let forward = body * Vec3::X;
            let offset = axis * range;
            let cross = offset.dot(right) * side;
            let torso_width = lengths[0] * 0.45;
            let reach_forward = offset.dot(forward);
            if cross > torso_width && reach_forward.abs() < torso_width {
                let adjusted = offset + forward * (torso_width - reach_forward);
                axis = adjusted.normalize();
            }
        }
        self.reach(pose, limb, start + axis * range, pole, max_flex, None);
    }

    pub fn foot(&self, pose: &Fitted, foot: Foot) -> Option<(Vec3, Quat)> {
        let limb = self.leg(foot)?;
        let t = self.world(&pose.rotations, pose.root)[limb.nodes[2]];
        Some((t.p, t.q))
    }

    fn leg(&self, foot: Foot) -> Option<Limb> {
        self.limbs[match foot {
            Foot::Left => 2,
            Foot::Right => 3,
        }]
    }

    /// Project the pelvis into the reach spheres of the held feet, then fit
    /// both legs to their targets with their existing knee planes.
    pub fn lock_feet(
        &self,
        pose: &mut Fitted,
        contacts: &[(Foot, Vec3, Quat, f32)],
        clean: &Clean,
    ) {
        if contacts.is_empty() {
            return;
        }
        let world = self.world(&pose.rotations, pose.root);
        let mut shift = Vec3::ZERO;
        for _ in 0..8 {
            for &(foot, target, _, weight) in contacts {
                let Some(leg) = self.leg(foot) else { continue };
                let delta = target - (world[leg.nodes[0]].p + shift);
                let reach = (leg.upper.length() + leg.lower.length()) * 0.999;
                let length = delta.length();
                if length > reach {
                    let correction = delta * ((length - reach) / length) * weight;
                    shift += if clean.stay_on_spot {
                        Vec3::Z * correction.z
                    } else {
                        correction
                    };
                }
            }
        }
        pose.root += shift;
        for &(foot, target, rotation, weight) in contacts {
            let Some(leg) = self.leg(foot) else { continue };
            let world = self.world(&pose.rotations, pose.root);
            let [a, b, c] = leg.nodes.map(|node| world[node]);
            let axis = (c.p - a.p).normalize_or_zero();
            let pole = reject(b.p - a.p, axis).try_normalize().unwrap_or_else(|| {
                world[leg.nodes[0]].q * self.rest[leg.nodes[0]].q.conjugate() * leg.pole
            });
            let max_flex = if clean.limit_bends { 2.67 } else { 3.09 };
            self.reach(
                pose,
                leg,
                c.p.lerp(target, weight),
                pole,
                max_flex,
                Some(c.q.slerp(rotation, weight)),
            );
        }
    }

    /// Analytic two-bone IK. An interstitial rest node, such as a
    /// horselink, contributes to the second span without stretching it.
    fn reach(
        &self,
        pose: &mut Fitted,
        limb: Limb,
        target: Vec3,
        pole: Vec3,
        max_flex: f32,
        end_rotation: Option<Quat>,
    ) {
        let [upper, lower, end] = limb.nodes;
        let start = self.world(&pose.rotations, pose.root)[upper].p;
        let [a, b] = [limb.upper.length(), limb.lower.length()];
        let min = (a * a + b * b + 2.0 * a * b * max_flex.cos()).sqrt();
        let delta = target - start;
        let axis = delta
            .try_normalize()
            .unwrap_or_else(|| (limb.upper + limb.lower).normalize());
        let max = a + b;
        let distance = delta.length().clamp(min.min(max), max);
        let along = (a * a + distance * distance - b * b) / (2.0 * distance);
        let across = (a * a - along * along).max(0.0).sqrt();
        let pole = perpendicular(pole, axis);
        let elbow = axis * along + pole * across;
        let wrist = axis * distance - elbow;

        for (node, rest, goal) in [(upper, limb.upper, elbow), (lower, limb.lower, wrist)] {
            if let Some((from, to)) = span_basis(rest, limb.pole).zip(span_basis(goal, pole)) {
                let q = to * from.conjugate() * self.rest[node].q;
                self.set_world(pose, node, q);
            }
        }
        if let Some(q) = end_rotation {
            self.set_world(pose, end, q);
        }
    }
}

fn local_transform(bone: &Bone) -> Transform {
    let q = Quat::from_array(bone.rotation);
    let p = Vec3::from_array(bone.translation);
    Transform {
        q: if q.is_finite() && q.length_squared() > 1e-10 {
            q.normalize()
        } else {
            Quat::IDENTITY
        },
        p: if p.is_finite() { p } else { Vec3::ZERO },
    }
}

fn reject(vector: Vec3, axis: Vec3) -> Vec3 {
    vector - axis * vector.dot(axis)
}

fn perpendicular(wanted: Vec3, axis: Vec3) -> Vec3 {
    reject(wanted, axis)
        .try_normalize()
        .unwrap_or_else(|| axis.any_orthonormal_vector())
}

fn span_basis(direction: Vec3, pole: Vec3) -> Option<Quat> {
    let x = direction.try_normalize()?;
    let y = perpendicular(pole, x);
    Some(Quat::from_mat3(&Mat3::from_cols(x, y, x.cross(y))).normalize())
}

fn anatomical_basis(left: Vec3, up: Vec3) -> Option<Quat> {
    let left = left.try_normalize()?;
    let forward = left.cross(up).try_normalize()?;
    Some(Quat::from_mat3(&Mat3::from_cols(forward, left, forward.cross(left))).normalize())
}

fn chest(joints: &Joints) -> Option<Quat> {
    use Joint::*;
    let at = |joint: Joint| joints[joint as usize];
    let left = at(LeftShoulder)? - at(RightShoulder)?;
    let hips = at(Root)?;
    let shoulders = at(CenterShoulder).unwrap_or((at(LeftShoulder)? + at(RightShoulder)?) * 0.5);
    anatomical_basis(left, shoulders - hips)
}

fn pelvis(joints: &Joints) -> Option<Quat> {
    use Joint::*;
    let at = |joint: Joint| joints[joint as usize];
    let left = at(LeftHip)? - at(RightHip)?;
    let facing = left.cross(Vec3::Z);
    anatomical_basis(left, facing.cross(left))
}
