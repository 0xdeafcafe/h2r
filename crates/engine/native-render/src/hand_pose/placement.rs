//! Placement in world space. Input positions are in world units. The hand
//! orientation is the controller's aim orientation, including roll.
use super::{GunHand, apply_nodes, apply_rows, frame, hand_frame, inverse, retail_grip};
use frame_scene::{Camera, NodeMatrix, Row};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArmPolicy {
    #[default]
    Rigid,
    Hide,
    HideUntracked,
}

/// Where a dual-wielded left gun is drawn. The slot 1 gun is a separate
/// weapon object; render only, shot rays never read it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LeftGun {
    /// At the left controller with the mirrored grip while it is tracked;
    /// with the right gun's transform while it is not.
    #[default]
    LeftHand,
    /// Always with the right gun's transform.
    WithRight,
}

/// What a first-person arms node is, for the placement and the arm IK
/// ([`super::arms`]): a bone of an arm's chain, another node of a side (the
/// fingers, which ride the hand), or the body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Another `l_*`/`r_*` node: a finger, riding its hand.
    Left,
    Right,
    /// A left finger root, used to locate the posed palm on either skeleton.
    LeftFingerRoot,
    /// A `*_upperarm` node: the shoulder and the sleeve down to the elbow.
    /// Hidden at the hand unless the arm IK poses its side
    /// ([`Placement::hides_arm_node`]).
    LeftUpper,
    RightUpper,
    /// A `*_forearm` node: the elbow to the wrist.
    LeftFore,
    RightFore,
    /// A `*_hand` node: the wrist.
    LeftHand,
    RightHand,
    /// The `base` node.
    Base,
}

impl Side {
    /// L0 found these model names match the graph's left flag 0x20.
    pub fn from_node_name(name: &str) -> Option<Self> {
        let left = if name.starts_with("l_") {
            true
        } else if name.starts_with("r_") {
            false
        } else {
            return (name == "base").then_some(Self::Base);
        };
        Some(match (&name[2..], left) {
            ("upperarm", true) => Self::LeftUpper,
            ("upperarm", false) => Self::RightUpper,
            ("forearm", true) => Self::LeftFore,
            ("forearm", false) => Self::RightFore,
            ("hand", true) => Self::LeftHand,
            ("hand", false) => Self::RightHand,
            (finger, true) if finger.ends_with("_low") => Self::LeftFingerRoot,
            (_, true) => Self::Left,
            (_, false) => Self::Right,
        })
    }

    /// The node belongs to the left arm: the dual-wield left arm moves with
    /// the left hand.
    pub fn is_left(self) -> bool {
        matches!(self, Self::Left | Self::LeftFingerRoot | Self::LeftUpper | Self::LeftFore | Self::LeftHand)
    }

    /// The node is the shoulder or the body: with the rig at the hand it is
    /// not drawn unless the arm IK poses it. The forearm, hand and fingers stay.
    pub fn is_body(self) -> bool {
        matches!(self, Self::LeftUpper | Self::RightUpper | Self::Base)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grip {
    /// Contact point in its anchor frame. The tip and axis use the barrel anchor.
    pub point: [f32; 3],
    pub tip: Option<[f32; 3]>,
    pub support: Option<agent_proto::vr_grip::VrGripSupport>,
    pub axis: [f32; 3],
    /// Positive angles rotate local left towards up about barrel forward.
    pub roll_deg: f32,
    pub left_arm: ArmPolicy,
    pub right_arm: ArmPolicy,
    pub left_gun: LeftGun,
}

impl Default for Grip {
    fn default() -> Self {
        Self {
            point: [0.; 3],
            tip: None,
            support: None,
            axis: [1., 0., 0.],
            roll_deg: 0.,
            left_arm: ArmPolicy::Rigid,
            right_arm: ArmPolicy::Rigid,
            left_gun: LeftGun::LeftHand,
        }
    }
}

impl Grip {
    /// The grip a left hand takes on the slot 1 gun: retail reparents that
    /// gun's root to `l_hand` with local Y negated, so the contact point,
    /// barrel axis and roll mirror across the gun's own left axis. The tip
    /// is a physical point on the unmirrored model and stays.
    pub fn mirrored(&self) -> Self {
        let flip = |mut v: [f32; 3]| {
            v[1] = -v[1];
            v
        };
        Self {
            point: flip(self.point),
            axis: flip(self.axis),
            roll_deg: -self.roll_deg,
            ..*self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Arms,
    RightWeapon,
    LeftWeapon,
    Body,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: NodeMatrix,
    pub retail_grip: NodeMatrix,
    /// The weapon's contact anchor (its root) as drawn at the hand: root-local
    /// points of the weapon's data (a muzzle, an eyepiece) stand at
    /// `root.point(p)` in the world.
    pub root: NodeMatrix,
    pub grip: [f32; 3],
    pub barrel_direction: [f32; 3],
    pub muzzle: Option<[f32; 3]>,
    /// Placed foregrip edit in world axes; zero keeps the full retail animation.
    pub support_offset: Option<[f32; 3]>,
    /// Launchers seat the actual palm here, including rigs with a dangling retail hand.
    pub launcher_palm: Option<[f32; 3]>,
    hide_left: bool,
    hide_right: bool,
    /// The arm IK posed the side's chain this extract: its upper arm draws.
    ik_left: bool,
    ik_right: bool,
}

/// The resolved world frames of the authored contact and barrel anchors.
#[derive(Clone, Copy)]
pub struct Anchors<'a> {
    pub contact: Option<&'a NodeMatrix>,
    pub barrel: Option<&'a NodeMatrix>,
}

impl<'a> Anchors<'a> {
    pub fn root(root: Option<&'a NodeMatrix>) -> Self {
        Self {
            contact: root,
            barrel: root,
        }
    }
}

/// X moves the complete posed grip frame onto the controller. An absent
/// right hand releases the whole rig, including visibility overrides.
pub fn place(
    camera: &Camera,
    anchors: Anchors<'_>,
    hand: Option<&GunHand>,
    left_tracked: bool,
    grip: &Grip,
) -> Option<Placement> {
    let hand = hand.filter(|h| super::finite(h))?;
    if !camera.position.iter().all(|v| v.is_finite())
        || grip.tip.is_some_and(|p| !p.iter().all(|v| v.is_finite()))
    {
        return None;
    }
    let w = hand_frame(camera, hand)?;
    let r = retail_grip(camera, anchors.barrel)?;
    let contact_rigid = retail_grip(camera, anchors.contact)?;
    let contact = anchors
        .contact
        .filter(|n| n.is_finite())
        .unwrap_or(&contact_rigid);
    let barrel = anchors.barrel.filter(|n| n.is_finite()).unwrap_or(&r);
    let point = if grip.point == [0.; 3] {
        contact_rigid.position
    } else {
        contact.point(grip.point)
    };
    // Preserve the retail identity path bit for bit, including its rounding.
    let g = if grip.axis == [1., 0., 0.] && grip.roll_deg == 0. {
        NodeMatrix {
            position: point,
            ..r
        }
    } else {
        let local = frame(grip.axis, [0., 0., 1.], [0.; 3])
            .or_else(|| frame(grip.axis, [0., 1., 0.], [0.; 3]))?;
        let (s, c) = grip.roll_deg.to_radians().sin_cos();
        let up = std::array::from_fn(|i| c * local.up[i] - s * local.left[i]);
        frame(r.vector(local.forward), r.vector(up), point)?
    };
    if !g.is_finite() {
        return None;
    }
    let x = w.compose(&inverse(&g));
    let root = x.compose(contact);
    Some(Placement {
        x,
        retail_grip: g,
        root,
        grip: x.point(point),
        barrel_direction: x.vector(g.forward),
        muzzle: grip.tip.map(|p| x.point(barrel.point(p))),
        launcher_palm: grip.support.filter(|s| s.shoulder.is_some()).map(|s| root.point(s.palm())),
        support_offset: grip.support.map(|s| root.vector(s.offset).map(|d| d * root.scale)),
        hide_left: grip.left_arm == ArmPolicy::Hide
            || (grip.left_arm == ArmPolicy::HideUntracked && !left_tracked),
        hide_right: grip.right_arm == ArmPolicy::Hide,
        ik_left: false,
        ik_right: false,
    })
}

impl Kind {
    /// The row keeps the weapon object's identity even when both guns share a model.
    pub fn from_owner(moved: bool, owner: u32, unit: u32, right_weapon: Option<u32>) -> Self {
        if !moved {
            Self::Body
        } else if owner == unit {
            Self::Arms
        } else if Some(owner) == right_weapon {
            Self::RightWeapon
        } else {
            Self::LeftWeapon
        }
    }

    pub fn drawn(self, placement: Option<&Placement>) -> bool {
        self != Self::Body || placement.is_none()
    }
}

impl Placement {
    pub fn hides_arm_node(&self, side: Option<Side>) -> bool {
        match side {
            Some(Side::Base) => true,
            Some(s) if s.is_left() => self.hide_left || (s.is_body() && !self.ik_left),
            Some(s) => self.hide_right || (s.is_body() && !self.ik_right),
            None => false,
        }
    }

    /// Whether the side's arm is drawn at all (its policy does not hide it):
    /// the arm IK poses only a drawn arm.
    pub fn arm_drawn(&self, left: bool) -> bool {
        !(if left { self.hide_left } else { self.hide_right })
    }

    /// Marks the sides the arm IK posed this extract: their upper arms draw.
    pub fn set_arm_ik(&mut self, left: bool, right: bool) {
        self.ik_left = left && !self.hide_left;
        self.ik_right = right && !self.hide_right;
    }

    /// The placed gun moved by `m` (a rigid world motion): the arm layer's
    /// retail weapon motion laid on the tracked pose.
    pub fn moved_by(&self, m: &NodeMatrix) -> Self {
        Self {
            x: m.compose(&self.x),
            grip: m.point(self.grip),
            barrel_direction: m.vector(self.barrel_direction),
            muzzle: self.muzzle.map(|p| m.point(p)),
            launcher_palm: self.launcher_palm.map(|p| m.point(p)),
            support_offset: self.support_offset.map(|v| m.vector(v)),
            ..*self
        }
    }

    pub fn move_nodes(&self, kind: Kind, nodes: &mut [NodeMatrix], sides: &[Option<Side>]) {
        apply_nodes(&self.x, nodes);
        if kind == Kind::Arms {
            for (node, side) in nodes.iter_mut().zip(sides) {
                if self.hides_arm_node(*side) {
                    *node = NodeMatrix {
                        scale: 0.,
                        position: self.grip,
                        ..NodeMatrix::IDENTITY
                    };
                }
            }
        }
    }

    /// Section palette indices can differ from model node indices. Every
    /// vertex of a hidden triangle must collapse to the same point.
    pub fn move_rows(&self, kind: Kind, rows: &mut [Row], sides: &[Option<Side>], remap: &[u8]) {
        apply_rows(&self.x, rows);
        if kind == Kind::Arms {
            for (i, matrix) in rows.chunks_exact_mut(3).enumerate() {
                let node = remap.get(i).map_or(i, |n| usize::from(*n));
                if self.hides_arm_node(sides.get(node).copied().flatten()) {
                    for (row, t) in matrix.iter_mut().zip(self.grip) {
                        *row = [0., 0., 0., t];
                    }
                }
            }
        }
    }
}
