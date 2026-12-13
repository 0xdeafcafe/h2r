//! The Pogo Stick's pose (docs/live/superbounce/pogo-stick.md, "The pose"): a rider's
//! and a stick's node rows from the rider's [`Sample`].
//!
//! Pure: [`pose`] takes a [`Skeleton`] (a model's nodes at rest, with the
//! roles the keys name found in it), the rows the game has for the biped
//! and the stick, the sample, the stick's [`Rig`] and the [`Keys`]
//! (`content/pogo/data/poses.yaml`), and gives the rows to draw.
//! [`crate::pogo_pose_glue`] reads and writes the game around it.
//!
//! **The body frame.** Its origin is the pelvis joint where the game has
//! it; its facing is the yaw of the game's pelvis row, upright. Everything
//! is laid out in that frame and turned into the world at the end.
//!
//! **Mounted.** The stick stands upright ahead of the pelvis, handlebar
//! across the body. The pelvis, spine, neck and head take keyed pitches by
//! forward kinematics. Each leg and arm is a two-bone solve
//! ([`two_bone`]): the foot's sole point on its peg, the hand's palm point
//! on its grip. A target out of reach leaves the limb straight toward it.
//!
//! **A row** is a rigid turn of the node's rest frame: the row's axes are
//! the turn times the rest axes, its position the joint. The rest frames
//! come from the model's inverse rest frames, so no quaternion convention
//! is read.
//!
//! **Compress** brings the frame, the pegs and the rider down by the
//! piston's travel and slides the piston up the frame by the same, so the
//! foot stays where it is. **Tuck** brings the pegs up toward the pelvis.
//!
//! **Squash** moves the pelvis against the stick and bends or opens the
//! back, the feet and hands staying where they are: the rider absorbs a
//! landing and stretches out of a bounce. **Lean** turns the whole of the
//! rider and the stick about the left axis through the pelvis joint.
//!
//! **Tricks** load, extend and catch on separate beats. Tilt the rig and its
//! contact targets together before releasing individual hands or feet.
//! Whole turns carry that articulated pose about the pelvis.
//!
//! **Carry** folds the right arm around the shaft, keeping the runner's
//! stride. Mount and dismount ease between this pose and the mounted one.

use std::sync::OnceLock;

use frame_scene::NodeMatrix;
use pogo::Rig;
use serde::Deserialize;

use crate::pogo::{Sample, Trick};

type V3 = [f32; 3];
/// A rotation, `m[row][column]`.
type M3 = [[f32; 3]; 3];

/// The left side's index in a pair.
pub const LEFT: usize = 0;
/// The right side's.
pub const RIGHT: usize = 1;
/// The camera pull eases over this share at either end of a trick.
pub const TRICK_EASE: f32 = 0.26;
/// How far the pelvis drops toward the stick at full squash.
pub const SQUASH_DROP: f32 = 0.045;
/// How far the pelvis rises off it at full stretch.
pub const STRETCH_RISE: f32 = 0.022;
/// The back's extra bend at each spine segment at full squash, degrees,
/// and the head's lift against it.
pub const SQUASH_SPINE: f32 = 8.0;
pub const SQUASH_HEAD: f32 = -6.0;
/// The back's arch at each spine segment at full stretch, degrees.
pub const STRETCH_SPINE: f32 = 5.0;
/// The pitch of the rider and the stick at full lean, degrees.
pub const LEAN_PITCH: f32 = 14.0;
/// The Heel Clicker's left foot joint, from the pelvis joint.
const HEEL_CLICK: V3 = [0.211, 0.023, 0.156];
/// And the arch of its back at each spine segment, degrees.
const HEEL_CLICK_SPINE: f32 = -6.0;
/// The node rows a stick has: the frame and the piston.
pub const STICK_NODES: usize = 2;

const IDENT: M3 = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

// ---- vectors ----

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn scale(a: V3, s: f32) -> V3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn len(a: V3) -> f32 {
    dot(a, a).sqrt()
}

fn unit(a: V3) -> Option<V3> {
    let l = len(a);
    (l.is_finite() && l > 1e-6).then(|| scale(a, 1.0 / l))
}

fn lerp(a: V3, b: V3, t: f32) -> V3 {
    add(a, scale(sub(b, a), t))
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn clamp01(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        0.0
    }
}

/// 0 to 1 over 0 to 1, still at both ends.
fn ease(t: f32) -> f32 {
    let t = clamp01(t);
    t * t * (3.0 - 2.0 * t)
}

/// A side's copy of a vector given for the left: the right's is mirrored.
pub fn mirror(v: V3, side: usize) -> V3 {
    if side == RIGHT {
        [v[0], -v[1], v[2]]
    } else {
        v
    }
}

// ---- rotations ----

fn m_mul(a: M3, b: M3) -> M3 {
    let mut out = [[0.0; 3]; 3];
    for (r, row) in out.iter_mut().enumerate() {
        for (c, v) in row.iter_mut().enumerate() {
            *v = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

fn m_vec(m: M3, v: V3) -> V3 {
    [dot(m[0], v), dot(m[1], v), dot(m[2], v)]
}

fn m_t(m: M3) -> M3 {
    [
        [m[0][0], m[1][0], m[2][0]],
        [m[0][1], m[1][1], m[2][1]],
        [m[0][2], m[1][2], m[2][2]],
    ]
}

/// The rotation whose columns are `x`, `y`, `z`.
fn cols(x: V3, y: V3, z: V3) -> M3 {
    [[x[0], y[0], z[0]], [x[1], y[1], z[1]], [x[2], y[2], z[2]]]
}

/// A pitch: about the left axis (+Y), positive leaning forward (+X goes
/// toward -Z, +Z toward +X).
fn ry(a: f32) -> M3 {
    let (s, c) = a.sin_cos();
    [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]]
}

fn rx(a: f32) -> M3 {
    let (s, c) = a.sin_cos();
    [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]]
}

/// A yaw: about the up axis, +X toward +Y.
fn rz(a: f32) -> M3 {
    let (s, c) = a.sin_cos();
    [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]]
}

/// A row's axes as a rotation.
fn axes(row: &NodeMatrix) -> M3 {
    cols(row.forward, row.left, row.up)
}

/// The unit vector nearest `pole` that is square to the unit `dir`; when
/// `pole` runs along `dir`, the nearest to up, forward or left.
fn square_to(dir: V3, pole: V3) -> V3 {
    for p in [pole, [0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
        let across = sub(p, scale(dir, dot(p, dir)));
        if len(across) > 1e-3
            && let Some(u) = unit(across)
        {
            return u;
        }
    }
    [0.0, 0.0, 1.0]
}

/// The frame of a bone that runs along `dir` and faces `pole`: +X along
/// the bone, +Y toward the pole.
fn frame(dir: V3, pole: V3) -> M3 {
    let x = unit(dir).unwrap_or([0.0, 0.0, -1.0]);
    let y = square_to(x, pole);
    cols(x, y, cross(x, y))
}

/// The turn that takes a bone at rest (running `rest_dir`, facing
/// `rest_pole`) to one running `dir` and facing `pole`.
fn bone_turn(dir: V3, pole: V3, rest_dir: V3, rest_pole: V3) -> M3 {
    m_mul(frame(dir, pole), m_t(frame(rest_dir, rest_pole)))
}

/// A two-bone limb from `root` toward `target`, its bones `l1` and `l2`
/// long, bending toward `pole`: where the middle joint and the end joint
/// go. The end is on the target when it is in reach; a target too far
/// leaves the limb straight toward it, one too near folds it as far as it
/// goes.
pub fn two_bone(root: V3, target: V3, l1: f32, l2: f32, pole: V3) -> (V3, V3) {
    let to = sub(target, root);
    let dir = unit(to).unwrap_or([0.0, 0.0, -1.0]);
    let near = (l1 - l2).abs() + 1e-5;
    let far = (l1 + l2 - 1e-5).max(near);
    let dist = len(to);
    let reach = if dist.is_finite() {
        dist.clamp(near, far)
    } else {
        far
    };
    let along = (l1 * l1 - l2 * l2 + reach * reach) / (2.0 * reach);
    let out = (l1 * l1 - along * along).max(0.0).sqrt();
    let bend = square_to(dir, pole);
    (
        add(root, add(scale(dir, along), scale(bend, out))),
        add(root, scale(dir, reach)),
    )
}

// ---- the keys ----

/// `content/pogo/data/poses.yaml`; the file's header says what each field is.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Keys {
    pub bones: BoneNames,
    pub mounted: Mounted,
    pub tricks: Tricks,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BoneNames {
    pub pelvis: Vec<String>,
    #[serde(default)]
    pub spine: Vec<Vec<String>>,
    #[serde(default)]
    pub neck: Vec<String>,
    #[serde(default)]
    pub head: Vec<String>,
    pub left: SideNames,
    pub right: SideNames,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct SideNames {
    pub thigh: Vec<String>,
    pub calf: Vec<String>,
    pub foot: Vec<String>,
    pub upper_arm: Vec<String>,
    pub forearm: Vec<String>,
    pub hand: Vec<String>,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Mounted {
    pub pelvis_over_pegs: f32,
    pub stick_forward: f32,
    pub tuck_lift: f32,
    pub pelvis_pitch: f32,
    pub spine_pitch: f32,
    pub neck_pitch: f32,
    pub head_pitch: f32,
    pub sole: V3,
    pub palm: V3,
    pub hand_yaw: f32,
    pub knee: V3,
    pub elbow: V3,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Tricks {
    pub no_hander: NoHander,
    pub can_can: CanCan,
    pub bar_spin: BarSpin,
    pub superman: Superman,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct NoHander {
    pub hand: V3,
    pub spine_pitch: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CanCan {
    pub foot: V3,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct BarSpin {
    pub hand_lift: V3,
    pub hop: f32,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Superman {
    pub pelvis: V3,
    pub pelvis_pitch: f32,
    pub spine_pitch: f32,
    pub head_pitch: f32,
    pub foot_pitch: f32,
    pub foot: V3,
}

/// The keys' source, embedded.
pub const KEYS_YAML: &str = include_str!("../../../../content/pogo/data/poses.yaml");

impl Keys {
    pub fn parse(yaml: &str) -> Result<Keys, String> {
        serde_yaml_ng::from_str(yaml).map_err(|e| e.to_string())
    }
}

/// The embedded keys, parsed once; `Err` says why they do not parse (a
/// test keeps that from shipping).
pub fn keys() -> Result<&'static Keys, &'static str> {
    static KEYS: OnceLock<Result<Keys, String>> = OnceLock::new();
    KEYS.get_or_init(|| Keys::parse(KEYS_YAML))
        .as_ref()
        .map_err(String::as_str)
}

// ---- the skeleton ----

/// A node at rest.
#[derive(Clone, Debug, PartialEq)]
pub struct Bone {
    pub name: String,
    pub parent: Option<usize>,
    /// The node's frame in model space.
    pub rest: NodeMatrix,
}

/// A node's rest frame from the model's inverse rest frame (`mode` node
/// `+0x28`, thirteen floats in a row's layout): the transpose of its
/// axes, and the position they take back. `None` when it is not finite.
pub fn rest_of(inverse: &[f32]) -> Option<NodeMatrix> {
    let w: &[f32; 13] = inverse.get(..13)?.try_into().ok()?;
    let inv = NodeMatrix::from_words(w);
    if !inv.is_finite() {
        return None;
    }
    let r = m_t(axes(&inv));
    let col = |c: usize| [r[0][c], r[1][c], r[2][c]];
    Some(NodeMatrix {
        scale: 1.0,
        forward: col(0),
        left: col(1),
        up: col(2),
        position: scale(m_vec(r, inv.position), -1.0),
    })
}

/// A two-bone limb: its three nodes and its two lengths at rest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Limb {
    pub root: usize,
    pub mid: usize,
    pub end: usize,
    pub l1: f32,
    pub l2: f32,
}

/// The nodes the pose moves.
#[derive(Clone, Debug, PartialEq)]
pub struct Roles {
    pub pelvis: usize,
    pub spine: Vec<usize>,
    pub neck: Option<usize>,
    pub head: Option<usize>,
    /// By [`LEFT`] and [`RIGHT`].
    pub legs: [Limb; 2],
    pub arms: [Limb; 2],
}

/// A model's nodes at rest, with the keys' roles found among them.
#[derive(Clone, Debug, PartialEq)]
pub struct Skeleton {
    bones: Vec<Bone>,
    /// Every node, parents before children.
    order: Vec<usize>,
    roles: Result<Roles, String>,
    carry_grip: Option<CarryGrip>,
}

impl Skeleton {
    /// `bones` in the model's node order. A parent that is out of range,
    /// or the node itself, is no parent.
    pub fn new(mut bones: Vec<Bone>, keys: &Keys) -> Skeleton {
        let n = bones.len();
        for (i, b) in bones.iter_mut().enumerate() {
            b.name = b.name.to_ascii_lowercase();
            b.parent = b.parent.filter(|&p| p < n && p != i);
        }
        let mut order = Vec::with_capacity(n);
        let mut placed = vec![false; n];
        for _ in 0..n {
            let before = order.len();
            for (i, b) in bones.iter().enumerate() {
                if !placed[i] && b.parent.is_none_or(|p| placed[p]) {
                    placed[i] = true;
                    order.push(i);
                }
            }
            if order.len() == before {
                break;
            }
        }
        let mut s = Skeleton {
            bones,
            order,
            roles: Err(String::new()),
            carry_grip: None,
        };
        s.roles = if s.order.len() != n {
            Err("its nodes' parents loop".into())
        } else if s.bones.iter().any(|b| !b.rest.is_finite()) {
            Err("a node's rest frame is not finite".into())
        } else {
            s.find_roles(&keys.bones)
        };
        if let Ok(roles) = &s.roles {
            s.carry_grip = CarryGrip::bind(&s, roles.arms[RIGHT].end);
        }
        s
    }

    pub fn len(&self) -> usize {
        self.bones.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bones.is_empty()
    }

    pub fn bones(&self) -> &[Bone] {
        &self.bones
    }

    /// The node named by the first of `names` the model has, lower case.
    pub fn find(&self, names: &[String]) -> Option<usize> {
        names.iter().find_map(|n| {
            let n = n.to_ascii_lowercase();
            self.bones.iter().position(|b| b.name == n)
        })
    }

    /// The roles, or why the model is not posed.
    pub fn roles(&self) -> Result<&Roles, &str> {
        self.roles.as_ref().map_err(String::as_str)
    }

    fn descends(&self, node: usize, from: usize) -> bool {
        let mut at = self.bones[node].parent;
        // The order holds every node, so the parents do not loop.
        while let Some(p) = at {
            if p == from {
                return true;
            }
            at = self.bones[p].parent;
        }
        false
    }

    fn limb(&self, what: &str, names: [&[String]; 3]) -> Result<Limb, String> {
        let mut nodes = [0usize; 3];
        for (slot, list) in nodes.iter_mut().zip(names) {
            *slot = self.find(list).ok_or_else(|| {
                format!(
                    "no {what} node ({})",
                    list.first().map_or("unnamed", String::as_str)
                )
            })?;
        }
        let [root, mid, end] = nodes;
        if !self.descends(mid, root) || !self.descends(end, mid) {
            return Err(format!("the {what}'s nodes are not one chain"));
        }
        let at = |i: usize| self.bones[i].rest.position;
        let (l1, l2) = (len(sub(at(mid), at(root))), len(sub(at(end), at(mid))));
        if !(l1 > 1e-4 && l2 > 1e-4) {
            return Err(format!("the {what} has a bone of no length"));
        }
        Ok(Limb {
            root,
            mid,
            end,
            l1,
            l2,
        })
    }

    fn find_roles(&self, names: &BoneNames) -> Result<Roles, String> {
        let pelvis = self.find(&names.pelvis).ok_or("no pelvis node")?;
        let side = |s: &SideNames, name: &str| -> Result<(Limb, Limb), String> {
            let leg = self.limb(&format!("{name} leg"), [&s.thigh, &s.calf, &s.foot])?;
            let arm = self.limb(&format!("{name} arm"), [&s.upper_arm, &s.forearm, &s.hand])?;
            for limb in [leg, arm] {
                if !self.descends(limb.root, pelvis) {
                    return Err(format!("the {name} side does not hang off the pelvis"));
                }
            }
            Ok((leg, arm))
        };
        let (left_leg, left_arm) = side(&names.left, "left")?;
        let (right_leg, right_arm) = side(&names.right, "right")?;
        Ok(Roles {
            pelvis,
            spine: names.spine.iter().filter_map(|s| self.find(s)).collect(),
            neck: self.find(&names.neck),
            head: self.find(&names.head),
            legs: [left_leg, right_leg],
            arms: [left_arm, right_arm],
        })
    }
}

// ---- the layout ----

/// Where the knee points at rest, model space: forward.
const REST_KNEE: V3 = [1.0, 0.0, 0.0];
/// Where the elbow points at rest: back.
const REST_ELBOW: V3 = [-1.0, 0.0, 0.0];

/// The rider and the stick laid out in the body frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Plan {
    /// The pelvis joint.
    pelvis: V3,
    /// Radians.
    pelvis_pitch: f32,
    spine_pitch: f32,
    neck_pitch: f32,
    head_pitch: f32,
    spine_yaw: f32,
    look: f32,
    knee: [V3; 2],
    elbow: [V3; 2],
    foot: [M3; 2],
    hand: [M3; 2],
    tilt: M3,
    /// The stick's origin with no spin.
    stick: V3,
    /// The frame's turn about the shaft, radians.
    spin: f32,
    /// The feet's joints, by side.
    ankle: [V3; 2],
    /// The hands' joints.
    wrist: [V3; 2],
    /// The whole pose's pitch about the pelvis joint, radians.
    flip: f32,
    /// The whole pose's turn about the up axis through the pelvis joint,
    /// radians.
    whirl: f32,
}

/// The shaft's line in the stick's space: its Y.
fn shaft_y(rig: &Rig) -> f32 {
    (rig.peg_l[1] + rig.peg_r[1]) * 0.5
}

/// The hand's turn from its rest pose, body frame.
fn hand_turn(keys: &Keys, side: usize) -> M3 {
    let yaw = keys.mounted.hand_yaw.to_radians();
    rz(if side == RIGHT { -yaw } else { yaw })
}

/// Camera weight at `progress`: in over the first [`TRICK_EASE`], out
/// over the last.
pub fn trick_weight(progress: f32) -> f32 {
    let p = clamp01(progress);
    ease(p / TRICK_EASE) * ease((1.0 - p) / TRICK_EASE)
}

/// Smooth steps in normalized trick time. Separate entry and exit windows
/// let a limb lead the body on release and trail it on the catch.
fn ramp(t: f32, start: f32, end: f32) -> f32 {
    ease((t - start) / (end - start))
}

fn beat(t: f32, start: f32, peak: f32, release: f32, end: f32) -> f32 {
    ramp(t, start, peak) * (1.0 - ramp(t, release, end))
}

impl Plan {
    /// Tip the shaft about the middle of the bar. Move the four targets
    /// and their local palm/sole offsets in exactly the same frame.
    fn move_rig(&mut self, rig: &Rig, shift: V3, pitch: f32, bank: f32) {
        let pivot = add(self.stick, scale(add(rig.grip_l, rig.grip_r), 0.5));
        let tilt = m_mul(rx(bank.to_radians()), ry(pitch.to_radians()));
        let move_point = |v| add(add(pivot, shift), m_vec(tilt, sub(v, pivot)));
        self.tilt = tilt;
        self.stick = move_point(self.stick);
        for side in [LEFT, RIGHT] {
            self.wrist[side] = move_point(self.wrist[side]);
            self.ankle[side] = move_point(self.ankle[side]);
            self.hand[side] = m_mul(tilt, self.hand[side]);
            self.foot[side] = tilt;
        }
    }
}

fn plan(keys: &Keys, rig: &Rig, sample: &Sample) -> Plan {
    let k = &keys.mounted;
    let pelvis = [0.0, 0.0, -rig.travel * clamp01(sample.compress)];
    let over = k.pelvis_over_pegs - clamp01(sample.tuck) * k.tuck_lift;
    let peg_z = (rig.peg_l[2] + rig.peg_r[2]) * 0.5;
    let stick = add(pelvis, [k.stick_forward, -shaft_y(rig), -over - peg_z]);
    let pegs = [rig.peg_l, rig.peg_r];
    let grips = [rig.grip_l, rig.grip_r];
    let mut p = Plan {
        pelvis,
        pelvis_pitch: k.pelvis_pitch.to_radians(),
        spine_pitch: k.spine_pitch.to_radians(),
        neck_pitch: k.neck_pitch.to_radians(),
        head_pitch: k.head_pitch.to_radians(),
        spine_yaw: 0.0,
        look: 0.0,
        knee: std::array::from_fn(|s| mirror(k.knee, s)),
        elbow: std::array::from_fn(|s| mirror(k.elbow, s)),
        foot: [IDENT; 2],
        hand: std::array::from_fn(|s| hand_turn(keys, s)),
        tilt: IDENT,
        stick,
        spin: 0.0,
        ankle: std::array::from_fn(|s| sub(add(stick, pegs[s]), mirror(k.sole, s))),
        wrist: std::array::from_fn(|s| {
            sub(
                add(stick, grips[s]),
                m_vec(hand_turn(keys, s), mirror(k.palm, s)),
            )
        }),
        flip: 0.0,
        whirl: 0.0,
    };
    // Against the stick, laid out above: the limbs take it up.
    let squash = if sample.squash.is_finite() {
        sample.squash.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if squash > 0.0 {
        p.pelvis[2] -= squash * SQUASH_DROP;
        p.spine_pitch += squash * SQUASH_SPINE.to_radians();
        p.head_pitch += squash * SQUASH_HEAD.to_radians();
    } else {
        p.pelvis[2] -= squash * STRETCH_RISE;
        p.spine_pitch += squash * STRETCH_SPINE.to_radians();
    }
    if sample.lean.is_finite() {
        p.flip = sample.lean.clamp(-1.0, 1.0) * LEAN_PITCH.to_radians();
    }
    let Some((trick, progress)) = sample.trick else {
        return p;
    };
    let u = clamp01(progress);
    if u == 0.0 || u == 1.0 {
        return p;
    }
    let t = &keys.tricks;
    let tucked = clamp01(sample.tuck);
    // Load into the pegs, open, then absorb the catch. The timing is
    // local to each move, so shortened flights still get all three beats.
    let (wind, open, hold, catch) = match trick {
        Trick::NoHander => (0.13, 0.39, 0.62, 0.88),
        Trick::CanCan => (0.16, 0.42, 0.56, 0.86),
        Trick::BarSpin => (0.10, 0.28, 0.71, 0.90),
        Trick::Superman => (0.14, 0.44, 0.65, 0.91),
        Trick::HeelClicker => (0.12, 0.38, 0.61, 0.89),
        Trick::Backflip => (0.13, 0.40, 0.56, 0.83),
        Trick::DoubleBackflip => (0.09, 0.30, 0.69, 0.91),
        Trick::FrontFlip => (0.11, 0.34, 0.54, 0.81),
        Trick::ThreeSixty => (0.17, 0.41, 0.63, 0.86),
        Trick::Flair => (0.13, 0.36, 0.60, 0.87),
    };
    let load = beat(u, 0.0, wind, wind, open);
    let show = beat(u, wind, open, hold, catch);
    let land = beat(u, hold, catch, catch, 1.0);
    let bend = load + 0.78 * land;
    p.pelvis[2] -= 0.021 * bend;
    p.spine_pitch += (5.0 * bend).to_radians();
    p.head_pitch -= (8.0 * bend).to_radians();
    for side in [LEFT, RIGHT] {
        p.knee[side] = add(p.knee[side], mirror([0.0, 0.36 * bend, 0.0], side));
    }
    match trick {
        Trick::NoHander => {
            // Pop the bar forward and fan the hands up, left first.
            p.move_rig(
                rig,
                [0.035 * show, 0.0, -0.032 * show],
                8.0 * show,
                -3.0 * show,
            );
            p.spine_pitch += show * t.no_hander.spine_pitch.to_radians();
            p.spine_yaw = (8.0 * show - 5.0 * load).to_radians();
            for (side, sign) in [(LEFT, 1.0), (RIGHT, -1.0)] {
                let reach = beat(
                    u,
                    wind - sign * 0.04,
                    open - sign * 0.04,
                    hold + sign * 0.035,
                    catch + sign * 0.035,
                );
                let target = add(
                    mirror(t.no_hander.hand, side),
                    [-0.065 * sign, 0.0, 0.105 + 0.024 * sign],
                );
                p.wrist[side] = lerp(p.wrist[side], add(p.pelvis, target), reach);
                p.wrist[side][1] += sign * 0.18 * reach * (1.0 - reach);
                p.hand[side] = m_mul(rx(sign * reach * 0.8), p.hand[side]);
                p.elbow[side] = lerp(p.elbow[side], [-0.8, 0.32 * sign, -1.0], reach);
                p.knee[side][1] += sign * 0.52 * show;
            }
        }
        Trick::CanCan => {
            // Chamber outside the right grip. Cross only once the boot
            // is ahead of the shaft. Reverse that route to find the peg.
            let chamber = beat(u, 0.085, 0.30, 0.70, 0.92);
            let kick = beat(u, 0.28, 0.45, 0.58, 0.73);
            p.move_rig(
                rig,
                [0.01 * show, -0.018 * show, 0.012 * show],
                4.0 * show,
                -5.0 * show,
            );
            p.spine_yaw = (8.0 * load - 11.0 * show).to_radians();
            p.look = 0.52 * show;
            p.knee[LEFT][1] += 0.85 * show;
            p.knee[RIGHT] = lerp(p.knee[RIGHT], [0.8, -0.85, 0.48], chamber);
            let across = add(t.can_can.foot, [0.018, 0.060, 0.125]);
            let boot = lerp([0.19, -0.148, -0.052], across, kick);
            p.ankle[RIGHT] = lerp(p.ankle[RIGHT], add(p.pelvis, boot), chamber);
            p.foot[RIGHT] = m_mul(m_mul(rz(0.71 * kick), ry(-0.51 * chamber)), p.tilt);
        }
        Trick::BarSpin => {
            // Throw with the right, float in a split stance, catch left.
            p.spin = std::f32::consts::TAU * ramp(u, 0.20, 0.80);
            p.spine_yaw = (12.0 * load - 9.0 * show + 7.0 * land).to_radians();
            p.spine_pitch -= 0.16 * show;
            p.look = 0.32 * show;
            for (side, sign) in [(LEFT, 1.0), (RIGHT, -1.0)] {
                let release = beat(
                    u,
                    0.085 - sign * 0.035,
                    0.25 - sign * 0.035,
                    0.75 - sign * 0.035,
                    0.915 - sign * 0.035,
                );
                let sweep = add(
                    mirror(t.bar_spin.hand_lift, side),
                    [0.065 * sign, 0.066 * sign, 0.035 - sign * 0.032],
                );
                p.wrist[side] = add(p.wrist[side], scale(sweep, release));
                p.ankle[side] = add(
                    p.ankle[side],
                    scale(
                        [
                            0.075 * sign,
                            0.117 * sign,
                            t.bar_spin.hop + 0.04 + sign * 0.026,
                        ],
                        show,
                    ),
                );
                p.foot[side] = m_mul(rz(0.44 * sign * show), ry(-sign * 0.55 * show));
                p.hand[side] = m_mul(rz(sign * 0.85 * release), p.hand[side]);
            }
        }
        Trick::Superman => {
            // Hips lead the launch. Sweep the boots out round the pegs
            // before trailing them in a long, slightly split line.
            let s = &t.superman;
            let sweep = beat(u, 0.08, 0.32, 0.72, 0.93);
            p.move_rig(
                rig,
                [0.0, 0.0, 0.065 * (1.0 - tucked) * show],
                -13.0 * show,
                9.0 * show,
            );
            p.pelvis = add(p.pelvis, scale(s.pelvis, show));
            p.pelvis_pitch = mix(p.pelvis_pitch, s.pelvis_pitch.to_radians(), show);
            p.spine_pitch = mix(p.spine_pitch, s.spine_pitch.to_radians(), show);
            p.head_pitch = mix(p.head_pitch, s.head_pitch.to_radians(), show);
            for (side, sign) in [(LEFT, 1.0), (RIGHT, -1.0)] {
                let trail = beat(
                    u,
                    0.21 - sign * 0.035,
                    0.48 - sign * 0.035,
                    0.61 + sign * 0.035,
                    0.84 + sign * 0.035,
                );
                let boot = add(mirror(s.foot, side), [0.008, sign * 0.042, sign * 0.061]);
                let path = lerp([-0.088, sign * 0.161, -0.125], boot, trail);
                p.ankle[side] = lerp(p.ankle[side], add(p.pelvis, path), sweep);
                p.foot[side] = m_mul(ry(s.foot_pitch.to_radians() * trail), p.tilt);
                p.knee[side] = lerp(p.knee[side], [0.1, sign * 0.55, -1.0], sweep);
            }
        }
        Trick::HeelClicker => {
            // Wide straddle first, then a short click with toes splayed.
            let click = beat(u, 0.345, 0.475, 0.535, 0.67);
            let split = beat(u, 0.095, 0.36, 0.65, 0.90);
            p.move_rig(rig, [0.015 * show, 0.0, -0.022 * show], 7.0 * show, 0.0);
            p.spine_pitch += show * HEEL_CLICK_SPINE.to_radians();
            p.head_pitch += 0.28 * show;
            for side in [LEFT, RIGHT] {
                let boot = lerp([0.16, 0.222, 0.06], HEEL_CLICK, click);
                p.ankle[side] = lerp(p.ankle[side], add(p.pelvis, mirror(boot, side)), split);
                p.knee[side] = lerp(p.knee[side], mirror([0.5, 1.0, 0.22], side), split);
                let yaw = if side == LEFT { 0.48 } else { -0.48 };
                p.foot[side] = m_mul(m_mul(rz(yaw * split), ry(-0.70 * split)), p.tilt);
            }
        }
        Trick::Backflip
        | Trick::DoubleBackflip
        | Trick::FrontFlip
        | Trick::ThreeSixty
        | Trick::Flair => {
            // Let the shoulders initiate the turn and the head spot the
            // landing. Bank the bar relative to the chest, even inverted.
            let turn = ramp(u, wind * 0.46, 1.0 - wind * 0.46);
            p.flip -= std::f32::consts::TAU * trick.flips() * turn;
            p.whirl = std::f32::consts::TAU * trick.spins() * turn;
            let spot = beat(u, 0.55, 0.75, 0.80, 0.97);
            let mut forward = 0.018 * show;
            let (lift, pitch, bank, curl, twist, spread) = match trick {
                Trick::Backflip => {
                    // Throw the head back, draw knees in and open early.
                    p.head_pitch -= 0.36 * load + 0.42 * spot;
                    p.pelvis_pitch -= 0.23 * load;
                    (0.039, -10.0, 4.0, 5.0, 3.0, 0.68)
                }
                Trick::DoubleBackflip => {
                    // Squeeze twice, briefly opening through upright.
                    let squeeze = beat(u, 0.14, 0.29, 0.33, 0.49) + beat(u, 0.51, 0.66, 0.71, 0.86);
                    p.pelvis_pitch += 0.17 * squeeze;
                    p.head_pitch -= 0.49 * spot;
                    p.spine_pitch += 0.09 * squeeze;
                    // Follow the shoulders through both curls. Otherwise
                    // the raised grips pass inside the arms' folded reach.
                    forward += 0.045 * squeeze;
                    (0.041 + 0.023 * squeeze, -6.0, -3.0, 8.0, -3.0, 1.04)
                }
                Trick::FrontFlip => {
                    // Dive over the bar then kick the piston forward.
                    p.pelvis_pitch += 0.21 * load;
                    p.head_pitch += 0.24 * show - 0.65 * spot;
                    (0.045, -13.0, -6.0, 8.0, -5.0, 0.80)
                }
                Trick::ThreeSixty => {
                    // Wind opposite the spin and extend into a long carve.
                    p.whirl -= 0.43 * load;
                    p.look = 0.55 * (load + spot);
                    p.spine_yaw -= 0.17 * load;
                    (-0.030 * tucked, 4.0, 13.0, -4.0, 12.0, 0.36)
                }
                Trick::Flair => {
                    // Delay the twist until the back tuck has started.
                    p.whirl = std::f32::consts::TAU * ramp(u, 0.18, 0.94);
                    p.look = 0.47 * (show + spot);
                    p.head_pitch -= 0.38 * spot;
                    p.spine_yaw -= 0.19 * load;
                    (0.032, -8.0, -18.0, 3.0, 14.0, 0.84)
                }
                _ => unreachable!(),
            };
            p.spine_pitch += (curl * show).to_radians();
            p.spine_yaw += (twist * show).to_radians();
            p.move_rig(
                rig,
                [forward, 0.0, lift * show],
                pitch * show,
                bank * show,
            );
            for (side, sign) in [(LEFT, 1.0), (RIGHT, -1.0)] {
                p.knee[side][1] += (sign * spread + bank * 0.022) * show;
                p.elbow[side][2] += sign * twist * 0.044 * show - 0.45 * load;
            }
        }
    }
    p
}

/// Every node's turn and joint in the body frame, before the flip.
fn solve(sk: &Skeleton, roles: &Roles, p: &Plan) -> Vec<(M3, V3)> {
    let bones = &sk.bones;
    let at = |i: usize| bones[i].rest.position;
    let pelvis_rest = at(roles.pelvis);
    let mut out = vec![(IDENT, [0.0; 3]); bones.len()];
    // Turns a limb's root set for its other two nodes.
    let mut set: Vec<Option<M3>> = vec![None; bones.len()];
    for &b in &sk.order {
        let (mut q, mut j) = match bones[b].parent {
            Some(parent) => {
                let (pq, pj) = out[parent];
                (pq, add(pj, m_vec(pq, sub(at(b), at(parent)))))
            }
            // A node over the pelvis, or beside it: carried with it,
            // upright.
            None => (IDENT, add(p.pelvis, sub(at(b), pelvis_rest))),
        };
        if b == roles.pelvis {
            q = ry(p.pelvis_pitch);
            j = p.pelvis;
        } else if let Some(turn) = set[b] {
            q = turn;
        } else if roles.spine.contains(&b) {
            q = m_mul(rz(p.spine_yaw), m_mul(ry(p.spine_pitch), q));
        } else if roles.neck == Some(b) {
            q = m_mul(ry(p.neck_pitch), q);
        } else if roles.head == Some(b) {
            q = m_mul(rz(p.look), m_mul(ry(p.head_pitch), q));
        } else {
            for side in [LEFT, RIGHT] {
                let (limb, target, pole, rest_pole, end) = if roles.legs[side].root == b {
                    (
                        roles.legs[side],
                        p.ankle[side],
                        p.knee[side],
                        REST_KNEE,
                        p.foot[side],
                    )
                } else if roles.arms[side].root == b {
                    (
                        roles.arms[side],
                        p.wrist[side],
                        p.elbow[side],
                        REST_ELBOW,
                        p.hand[side],
                    )
                } else {
                    continue;
                };
                let (mid, tip) = two_bone(j, target, limb.l1, limb.l2, pole);
                // Use one bend plane for both segments. Projecting the
                // original pole onto each bone separately can turn a
                // deeply folded thigh or forearm inside out mid-kick.
                let axis = unit(sub(tip, j)).unwrap_or([0.0, 0.0, -1.0]);
                let pole = square_to(axis, pole);
                q = bone_turn(
                    sub(mid, j),
                    pole,
                    sub(at(limb.mid), at(limb.root)),
                    rest_pole,
                );
                set[limb.mid] = Some(bone_turn(
                    sub(tip, mid),
                    pole,
                    sub(at(limb.end), at(limb.mid)),
                    rest_pole,
                ));
                set[limb.end] = Some(end);
                break;
            }
        }
        out[b] = (q, j);
    }
    out
}

/// The body's yaw from the game's pelvis row: where the model's forward
/// points, flattened; its left when the body is pitched on end.
fn body_yaw(row: &NodeMatrix, rest: &NodeMatrix) -> Option<f32> {
    let turn = m_mul(axes(row), m_t(axes(rest)));
    let forward = m_vec(turn, [1.0, 0.0, 0.0]);
    if forward[0].hypot(forward[1]) > 0.2 {
        return Some(forward[1].atan2(forward[0]));
    }
    let left = m_vec(turn, [0.0, 1.0, 0.0]);
    (left[0].hypot(left[1]) > 0.2).then(|| left[1].atan2(left[0]) - std::f32::consts::FRAC_PI_2)
}

/// `a` to `b` by `t`: the position straight, the axes blended and made
/// square again, `a`'s scale.
fn blend(a: &NodeMatrix, b: &NodeMatrix, t: f32) -> NodeMatrix {
    if t >= 1.0 {
        return NodeMatrix {
            scale: a.scale,
            ..*b
        };
    }
    let forward = unit(lerp(a.forward, b.forward, t));
    let left = forward.and_then(|f| {
        let l = lerp(a.left, b.left, t);
        unit(sub(l, scale(f, dot(l, f))))
    });
    let (forward, left) = match (forward, left) {
        (Some(f), Some(l)) => (f, l),
        // Opposed axes have no half way: the far side's.
        _ => (b.forward, b.left),
    };
    NodeMatrix {
        scale: a.scale,
        forward,
        left,
        up: cross(forward, left),
        position: lerp(a.position, b.position, t),
    }
}

/// The piston's row for a frame row: the frame's child at the rig's
/// place, slid up the frame by the travel times `compress`.
pub fn piston_row(frame: &NodeMatrix, rig: &Rig, compress: f32) -> NodeMatrix {
    NodeMatrix {
        position: frame.point(add(rig.piston, [0.0, 0.0, rig.travel * clamp01(compress)])),
        ..*frame
    }
}

/// Where a point fixed to a node is: `offset` from the node's joint in
/// model space, carried by the row's turn from the rest frame.
pub fn attach(row: &NodeMatrix, rest: &NodeMatrix, offset: V3) -> V3 {
    add(
        row.position,
        m_vec(m_mul(axes(row), m_t(axes(rest))), offset),
    )
}

/// The rows to draw.
#[derive(Clone, Debug, PartialEq)]
pub struct Posed {
    /// One a node, in the skeleton's order.
    pub biped: Vec<NodeMatrix>,
    /// The frame and the piston.
    pub stick: [NodeMatrix; STICK_NODES],
}

/// The right hand in model space. Bind once per skeleton. Node indices
/// need not be contiguous or in parent order.
#[derive(Clone, Debug, PartialEq)]
struct CarryGrip {
    palm: V3,
    across: V3,
    distal: V3,
    /// Absolute turns from rest, in parent order, before turning the hand.
    fingers: Vec<(usize, M3)>,
}

impl CarryGrip {
    fn bind(sk: &Skeleton, hand: usize) -> Option<Self> {
        let at = |i: usize| sk.bones[i].rest.position;
        let mut roots = Vec::new();
        let mut thumb = None;
        let mut index = None;
        let mut sum = [0.0; 3];
        for (i, bone) in sk.bones.iter().enumerate() {
            if bone.parent != Some(hand) {
                continue;
            }
            let name = bone.name.as_str();
            // Bip01 numbers the thumb and index 0 and 1. Some rigs
            // separate the digit and link numbers with underscores.
            let number = name
                .split_once("finger")
                .and_then(|(_, suffix)| suffix.trim_start_matches(['_', ' ']).chars().next());
            if name.contains("thumb") || number == Some('0') {
                thumb = Some(i);
            } else if ["index", "middle", "ring", "pinky", "little", "finger"]
                .iter()
                .any(|&digit| name.contains(digit))
                || name.ends_with("_low")
            {
                if name.contains("index") || number == Some('1') {
                    index = Some(i);
                }
                sum = add(sum, at(i));
                roots.push(i);
            }
        }
        if roots.is_empty() {
            return None;
        }
        let knuckles = scale(sum, 1.0 / roots.len() as f32);
        let distal = unit(sub(knuckles, at(hand)))?;
        // The index end of the knuckle line points along the bar. A
        // grouped finger and thumb also define a palm on simpler rigs.
        let edge = index
            .filter(|_| roots.len() > 1)
            .or(thumb)
            .unwrap_or(roots[0]);
        let across = square_to(distal, sub(at(edge), knuckles));
        let inward = cross(across, distal);
        // The three grip profiles have radii of 0.0075–0.0095.
        // Allow for the glove between the rubber and the knuckles.
        let palm = add(
            sub(knuckles, at(hand)),
            add(scale(distal, -0.005), scale(inward, 0.011)),
        );
        let mut fingers = Vec::new();
        for root in roots.into_iter().chain(thumb) {
            let mut joint = root;
            let mut last = distal;
            for (link, angle) in [57_f32, 125.0, 183.0].into_iter().enumerate() {
                let next = sk.bones.iter().position(|b| b.parent == Some(joint));
                // Terminal bones have no end marker. Continue the last
                // rest segment, so the weighted fingertip also turns in.
                let rest = next
                    .and_then(|i| unit(sub(at(i), at(joint))))
                    .unwrap_or(last);
                let (dir, pole) = if Some(root) == thumb {
                    // Oppose the fingers on the wrist side of the bar.
                    let sweep = [0.25, 0.9, 1.6][link];
                    (
                        sub(add(inward, scale(distal, 0.35)), scale(across, sweep)),
                        distal,
                    )
                } else {
                    let (sin, cos) = angle.to_radians().sin_cos();
                    (add(scale(distal, cos), scale(inward, sin)), across)
                };
                fingers.push((joint, bone_turn(dir, pole, rest, pole)));
                let Some(child) = next else { break };
                last = rest;
                joint = child;
            }
        }
        Some(Self {
            palm,
            across,
            distal,
            fingers,
        })
    }
}

const CARRY_PITCH: f32 = 60_f32.to_radians();
const CARRY_ROLL: f32 = 119_f32.to_radians();

/// Keep the elbow inside the trailing shaft. Roll the bar outboard and
/// slope the piston down behind the runner, clear of the hip.
fn carry(sk: &Skeleton, roles: &Roles, keys: &Keys, rig: &Rig, yaw: M3, out: &mut Posed) {
    let arm = roles.arms[RIGHT];
    let shoulder = out.biped[arm.root].position;
    let reach = arm.l1 + arm.l2;
    let target = add(shoulder, m_vec(yaw, scale([0.55, -0.40, -0.47], reach)));
    let pole = m_vec(yaw, [-0.7, 0.25, -1.0]);
    let (elbow, wrist) = two_bone(shoulder, target, arm.l1, arm.l2, pole);
    let at = |i: usize| sk.bones[i].rest.position;
    let upper = bone_turn(
        sub(elbow, shoulder),
        pole,
        sub(at(arm.mid), at(arm.root)),
        REST_ELBOW,
    );
    let lower = bone_turn(
        sub(wrist, elbow),
        pole,
        sub(at(arm.end), at(arm.mid)),
        REST_ELBOW,
    );
    let turn = m_mul(yaw, m_mul(ry(CARRY_PITCH), rz(CARRY_ROLL)));
    let (hand, offset) = match &sk.carry_grip {
        Some(grip) => (
            bone_turn(m_t(turn)[1], sub(wrist, elbow), grip.across, grip.distal),
            grip.palm,
        ),
        None => (
            m_mul(yaw, rz(std::f32::consts::FRAC_PI_2)),
            mirror(keys.mounted.palm, RIGHT),
        ),
    };
    for &i in &sk.order {
        let (q, joint) = if i == arm.end {
            (hand, wrist)
        } else if sk.descends(i, arm.end) {
            let parent = sk.bones[i].parent.unwrap();
            let parent_turn = m_mul(axes(&out.biped[parent]), m_t(axes(&sk.bones[parent].rest)));
            let joint = add(
                out.biped[parent].position,
                m_vec(parent_turn, sub(at(i), at(parent))),
            );
            let q = sk
                .carry_grip
                .as_ref()
                .and_then(|g| g.fingers.iter().find(|(node, _)| *node == i))
                .map_or(parent_turn, |(_, curl)| m_mul(hand, *curl));
            (q, joint)
        } else if i == arm.mid || sk.descends(i, arm.mid) {
            (lower, add(elbow, m_vec(lower, sub(at(i), at(arm.mid)))))
        } else if i == arm.root || sk.descends(i, arm.root) {
            (upper, add(shoulder, m_vec(upper, sub(at(i), at(arm.root)))))
        } else {
            continue;
        };
        let row = &mut out.biped[i];
        [row.forward, row.left, row.up] = m_t(m_mul(q, axes(&sk.bones[i].rest)));
        row.position = joint;
    }
    let palm = add(wrist, m_vec(hand, offset));
    let frame = &mut out.stick[0];
    [frame.forward, frame.left, frame.up] = m_t(turn);
    frame.position = sub(palm, m_vec(turn, scale(rig.grip_r, frame.scale)));
}

/// The rider's and the stick's rows for `sample`, world space, from the
/// rows the game has (`biped`, one a node of `sk`; `stick`, the frame and
/// the piston).
///
/// `None` leaves the game's rows as they are: a non-finite mount,
/// a model the keys' roles are not all found in
/// ([`Skeleton::roles`] says which), a row count that is not the
/// skeleton's, or rows that are not finite.
pub fn pose(
    sk: &Skeleton,
    keys: &Keys,
    rig: &Rig,
    biped: &[NodeMatrix],
    stick: &[NodeMatrix; STICK_NODES],
    sample: &Sample,
) -> Option<Posed> {
    if !sample.mounted.is_finite() {
        return None;
    }
    let roles = sk.roles().ok()?;
    if biped.len() != sk.len() || !biped.iter().chain(stick).all(NodeMatrix::is_finite) {
        return None;
    }
    let weight = ease(sample.mounted);
    let mut out = Posed {
        biped: biped.to_vec(),
        stick: *stick,
    };
    let pelvis = &biped[roles.pelvis];
    let yaw = rz(body_yaw(pelvis, &sk.bones[roles.pelvis].rest)?);
    if weight < 1.0 {
        carry(sk, roles, keys, rig, yaw, &mut out);
    }
    if weight > 0.0 {
        let plan = plan(keys, rig, sample);
        let flip = m_mul(rz(plan.whirl), ry(plan.flip));
        let turn = m_mul(yaw, flip);
        // A body-frame point in the world: flipped and spun about the
        // pelvis joint, turned to the body's yaw, at the game's pelvis.
        let place = |v: V3| {
            add(
                pelvis.position,
                m_vec(yaw, add(plan.pelvis, m_vec(flip, sub(v, plan.pelvis)))),
            )
        };
        for (b, (q, j)) in solve(sk, roles, &plan).into_iter().enumerate() {
            let r = m_mul(m_mul(turn, q), axes(&sk.bones[b].rest));
            let mounted = NodeMatrix {
                scale: biped[b].scale,
                forward: [r[0][0], r[1][0], r[2][0]],
                left: [r[0][1], r[1][1], r[2][1]],
                up: [r[0][2], r[1][2], r[2][2]],
                position: place(j),
            };
            out.biped[b] = blend(&out.biped[b], &mounted, weight);
        }
        // Unwind the wrist around the palm's vertical axis. Blending
        // the model's arbitrary hand axes can tip the palm off the grip.
        if weight < 1.0 && sample.trick.is_none() && sk.carry_grip.is_none() {
            let i = roles.arms[RIGHT].end;
            let wrist_yaw = mix(
                std::f32::consts::FRAC_PI_2,
                -keys.mounted.hand_yaw.to_radians(),
                weight,
            );
            let q = m_mul(m_mul(yaw, ry(plan.flip * weight)), rz(wrist_yaw));
            let hand = &mut out.biped[i];
            [hand.forward, hand.left, hand.up] = m_t(m_mul(q, axes(&sk.bones[i].rest)));
        }
        // The frame: turned about the shaft by the spin.
        let spin = rz(plan.spin);
        let shaft = [0.0, shaft_y(rig), 0.0];
        // Swing the shaft down in the sagittal plane while unrolling
        // the bar. Blending the two sets of axes sweeps the piston
        // sideways through the runner's legs.
        let r = if weight < 1.0 {
            let pitch = mix(CARRY_PITCH, plan.flip, weight);
            let roll = mix(CARRY_ROLL, plan.spin, weight);
            m_mul(
                m_mul(yaw, rz(weight * plan.whirl)),
                m_mul(ry(pitch), rz(roll)),
            )
        } else {
            m_mul(turn, m_mul(plan.tilt, spin))
        };
        let grip = place(add(
            plan.stick,
            m_vec(plan.tilt, sub(shaft, m_vec(spin, shaft))),
        ));
        let frame = NodeMatrix {
            scale: stick[0].scale,
            forward: [r[0][0], r[1][0], r[2][0]],
            left: [r[0][1], r[1][1], r[2][1]],
            up: [r[0][2], r[1][2], r[2][2]],
            position: if weight < 1.0 {
                lerp(out.stick[0].position, grip, weight)
            } else {
                grip
            },
        };
        out.stick[0] = frame;
    }
    if weight > 0.0
        && weight < 1.0
        && sample.trick.is_none()
        && let Some(grip) = &sk.carry_grip
    {
        // During the handover, keep each joint on its parent's rotated
        // link and the bar on the palm as it opens into the mounted pose.
        let i = roles.arms[RIGHT].end;
        let offset = lerp(grip.palm, mirror(keys.mounted.palm, RIGHT), weight);
        let palm = attach(&out.biped[i], &sk.bones[i].rest, offset);
        let frame = &mut out.stick[0];
        frame.position = sub(palm, m_vec(axes(frame), scale(rig.grip_r, frame.scale)));
        for &(finger, _) in &grip.fingers {
            let parent = sk.bones[finger].parent.unwrap();
            let rest = &sk.bones[parent].rest;
            let link = sub(sk.bones[finger].rest.position, rest.position);
            out.biped[finger].position = attach(&out.biped[parent], rest, link);
        }
    }
    out.stick[1] = piston_row(&out.stick[0], rig, sample.compress);
    out.biped
        .iter()
        .chain(&out.stick)
        .all(NodeMatrix::is_finite)
        .then_some(out)
}

#[cfg(test)]
#[path = "pogo_pose_tests.rs"]
pub mod tests;
