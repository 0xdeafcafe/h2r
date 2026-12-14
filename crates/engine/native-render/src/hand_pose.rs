//! The retail first-person rig placed at the controller grip, with the physical muzzle offset preserved.

pub mod arms;
pub mod body;
mod defaults;
mod edit;
pub mod fingers;
pub mod package;
mod placement;
pub mod shield;
pub use defaults::{ALIASED_WEAPONS, MEASURED_WEAPONS, UNMEASURED_WEAPONS, measured_grip, set_packaged_grips, stock_grip, stock_or_typical, typical_grip};
pub use edit::{Applied, Refusal, Request, Status, applied as grip_applied, pin as pin_grip, publish_map as publish_weapons, reset as reset_grip, set as set_grip, status as grip_status};
pub use fingers::FingerBone;
pub use placement::{place, Anchors, ArmPolicy, Grip, Kind, LeftGun, Placement, Side};

use std::sync::Mutex;

use frame_scene::{Camera, NodeMatrix, Row};

/// Where the grip is taken to sit in the retail camera frame when the
/// first person holds no weapon root ([`retail_grip`]'s fallback): forward,
/// left and up, world units (10 ft), with the camera's own axes
/// (`hand_pose.grip_in_camera` of `vr_tuning`).
fn grip_in_camera() -> [f32; 3] {
    vr_tuning::get().hand_pose.grip_in_camera
}

/// The right hand as the gun sees it: its grip's offset from the retail
/// camera (world units, the rig's heading applied) and the aim pose's
/// forward and up axes in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GunHand {
    pub offset: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

/// Builds the hand's frame for the draw being extracted (see
/// [`set_provider`]).
pub type Provider = fn() -> Option<DrawHands>;

/// One extrapolated sample for both hands. An untracked right hand releases
/// placement; an untracked left hand is `None`, which sends a dual-wielded
/// left gun back to the right gun's transform.
pub struct DrawHands {
    pub support_engaged: bool,
    pub support_blocked: bool,
    pub right: Option<GunHand>,
    pub left: Option<GunHand>,
    /// The headset in the same frame (`offset` the eye centre from the
    /// retail camera): where the arms' shoulders hang ([`arms::shoulder`]).
    /// `None`: the retail camera stands in.
    pub head: Option<GunHand>,
}

/// The retail motions laid on the tracked pose ([`arms::Layer`]), and when
/// they last stepped.
#[derive(Default)]
struct Layers {
    gun: arms::Layer,
    left_gun: arms::Layer,
    left_hand: arms::Layer,
    /// The body heading the arms hang from, and each arm's pole and
    /// confidence ([`arms::Torso`]), stepped once an extract.
    torso: arms::Torso,
    /// The headset and that heading this extract ([`body_anchor`]).
    anchor: Option<BodyAnchor>,
    /// How far the left hand's fingers are in the middle-finger pose, 0 to 1.
    finger: f32,
    at: Option<timeline::host_clock::Instant>,
    /// Seconds from the extract before the newest one.
    dt: f32,
}

struct State {
    /// How far the gun is drawn back toward the retail viewmodel, 0 (at the
    /// hand) to 1 ([`set_gun_blend`]).
    blend: f32,
    hand: Option<GunHand>,
    /// The hand the newest extract placed the gun at (the provider's, else `hand`).
    applied: Option<GunHand>,
    /// The tracked left hand the newest extract saw (the provider's).
    applied_left: Option<GunHand>,
    /// The headset the newest extract saw (the provider's).
    applied_head: Option<GunHand>,
    support_engaged: bool,
    support_blocked: bool,
    /// The middle-finger gesture is held ([`set_middle_finger`]).
    middle_finger: bool,
    layers: Option<Layers>,
    provider: Option<Provider>,
    /// The transform the newest first-person extract applied.
    last: Option<NodeMatrix>,
    /// The retail camera that transform was made for (`vr.rig`).
    camera: Option<Camera>,
    /// The retail grip frame `R` it moved onto the hand, and whether it was
    /// the weapon's root.
    grip: Option<(NodeMatrix, bool)>,
    /// The weapon's root as the newest extract drew it ([`placed_root`]).
    root: Option<NodeMatrix>,
}

static STATE: Mutex<State> =
    Mutex::new(State {
        blend: 0.0,
        hand: None,
        applied: None,
        applied_left: None,
        applied_head: None,
        support_engaged: false,
        support_blocked: false,
        middle_finger: false,
        layers: None,
        provider: None,
        last: None,
        camera: None,
        grip: None,
        root: None,
    });

/// The headset and the arms' body heading the newest extract posed with:
/// what the player's own body is placed by (`body::place`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BodyAnchor {
    /// The head (the retail camera with no headset), world.
    pub head: NodeMatrix,
    /// The body heading across the floor (unit).
    pub heading: [f32; 3],
}

/// The newest extract's [`BodyAnchor`]; `None` with no hand at the gun.
pub fn body_anchor() -> Option<BodyAnchor> {
    lock().layers.as_ref().and_then(|l| l.anchor)
}

/// What the newest first-person extract applied: the retail camera the rows
/// were composed in, the transform `X`, and where `X` carries the retail
/// grip (it should be the hand's grip, `camera + offset`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LastGun {
    pub camera: Camera,
    pub hand: GunHand,
    pub x: NodeMatrix,
    /// The retail grip `R` in the camera frame (forward, left, up).
    pub grip_in_camera: [f32; 3],
    /// The frame came from the weapon root and its measured grip; `false`: `grip_in_camera`.
    pub from_weapon: bool,
    pub retail_grip_world: [f32; 3],
    pub placed_grip_world: [f32; 3],
    /// The grip table's generation the extract drew with ([`grip_applied`]); 0 before one.
    pub grip_generation: u64,
}

/// The transform the newest extract applied, with its inputs; `None` with
/// no hand or before an extract.
pub fn last_gun() -> Option<LastGun> {
    let s = lock();
    let (camera, hand, x, (grip, from_weapon)) = (s.camera?, s.applied.or(s.hand)?, s.last?, s.grip?);
    let grip_in_camera = inverse(&camera_frame(&camera)?).point(grip.position);
    Some(LastGun {
        camera,
        hand,
        x,
        grip_in_camera,
        from_weapon,
        retail_grip_world: grip.position,
        placed_grip_world: x.point(grip.position),
        grip_generation: grip_applied(),
    })
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Draws the gun `blend` (0 to 1) of the way from the hand to the retail
/// viewmodel, so a hand going to or from rest does not pop
/// (docs/extensions/game/vr-head-look.md, "Hands at rest").
pub fn set_gun_blend(blend: f32) {
    lock().blend = if blend.is_finite() { blend.clamp(0.0, 1.0) } else { 0.0 };
}

/// Whether the middle-finger gesture is held: the free left hand's fingers
/// blend into the pose of [`fingers`] while it is, and out when it is not
/// (docs/extensions/game/vr-head-look.md, "The middle finger").
pub fn set_middle_finger(held: bool) {
    lock().middle_finger = held;
}

/// How far the left hand's fingers are in the middle-finger pose (0 to 1).
pub fn middle_finger_weight() -> f32 {
    lock().layers.as_ref().map_or(0.0, |l| l.finger)
}

/// `x` moved `blend` of the way to the identity (the retail viewmodel's own
/// transform): the position and scale mixed, the axes mixed and made
/// orthonormal again.
pub fn blend_to_retail(x: NodeMatrix, blend: f32) -> NodeMatrix {
    let b = blend.clamp(0.0, 1.0);
    if b <= 0.0 {
        return x;
    }
    let id = NodeMatrix::IDENTITY;
    let mix = |a: [f32; 3], c: [f32; 3]| [0, 1, 2].map(|i| a[i] + (c[i] - a[i]) * b);
    let norm = |v: [f32; 3]| {
        let l = v.iter().map(|t| t * t).sum::<f32>().sqrt();
        if l > 1e-6 { v.map(|t| t / l) } else { v }
    };
    let forward = norm(mix(x.forward, id.forward));
    let up0 = norm(mix(x.up, id.up));
    let d: f32 = (0..3).map(|i| forward[i] * up0[i]).sum();
    let up = norm([0, 1, 2].map(|i| up0[i] - forward[i] * d));
    let left = [up[1] * forward[2] - up[2] * forward[1], up[2] * forward[0] - up[0] * forward[2], up[0] * forward[1] - up[1] * forward[0]];
    NodeMatrix { scale: x.scale + (id.scale - x.scale) * b, forward, left, up, position: mix(x.position, id.position) }
}

/// Sets the hand the gun is drawn at (`None`: the retail viewmodel).
pub fn set_gun_hand(hand: Option<GunHand>) {
    let mut s = lock();
    if s.hand.is_none() {
        // A new hold: the retail motions start from their next pose.
        s.layers = None;
    }
    s.hand = hand.filter(finite);
    if s.hand.is_none() {
        s.applied = None;
        s.applied_left = None;
        s.applied_head = None;
        s.layers = None;
        s.last = None;
        s.camera = None;
        s.grip = None;
        s.root = None;
    }
}

fn finite(h: &GunHand) -> bool {
    h.offset.iter().chain(&h.forward).chain(&h.up).all(|v| v.is_finite())
}

/// Registers the draw-time source of the hand's frame: the game side builds
/// it from the newest hand sample extrapolated to now and the rig heading
/// (`input_hands::hands::at`), as native-render does not see `input`. While hand
/// aim holds a published hand, each extract asks it, so the gun moves with
/// every frame instead of once a tick; a `None` answer keeps the tick's.
pub fn set_provider(provider: Option<Provider>) {
    lock().provider = provider;
}

/// The hand the gun is drawn at, if hand aim holds one.
pub fn gun_hand() -> Option<GunHand> {
    lock().hand
}

fn norm(v: [f32; 3]) -> Option<[f32; 3]> {
    let l = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    (l.is_finite() && l > 1e-9).then(|| v.map(|x| x / l))
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// The frame with forward `f` and up hint `up` at `position`: left is
/// `up x f`, as the camera frame's.
fn frame(f: [f32; 3], up: [f32; 3], position: [f32; 3]) -> Option<NodeMatrix> {
    let f = norm(f)?;
    let l = norm(cross(up, f))?;
    Some(NodeMatrix { scale: 1.0, forward: f, left: l, up: cross(f, l), position })
}

/// `camera`'s frame (forward, left, up and the eye).
pub fn camera_frame(camera: &Camera) -> Option<NodeMatrix> {
    frame(camera.forward, camera.up, camera.position)
}

/// The inverse of the rigid (scale 1) frame `m`.
pub fn inverse(m: &NodeMatrix) -> NodeMatrix {
    let t = |i: usize| [m.forward[i], m.left[i], m.up[i]];
    let mut inv = NodeMatrix { scale: 1.0, forward: t(0), left: t(1), up: t(2), position: [0.0; 3] };
    inv.position = inv.vector([-m.position[0], -m.position[1], -m.position[2]]);
    inv
}

/// The retail grip frame `R` the hand takes the place of: the weapon's
/// root node `weapon_root` (world, as the guest posed it this draw; its
/// scale dropped), or with none the camera's axes at `grip_in_camera()`.
pub fn retail_grip(camera: &Camera, weapon_root: Option<&NodeMatrix>) -> Option<NodeMatrix> {
    if let Some(root) = weapon_root.filter(|r| r.is_finite()).and_then(|r| frame(r.forward, r.up, r.position)) {
        return Some(root);
    }
    let c = camera_frame(camera)?;
    Some(NodeMatrix { position: c.point(grip_in_camera()), ..c })
}

/// The hand's frame `W` in the world for the retail camera `camera`.
pub fn hand_frame(camera: &Camera, hand: &GunHand) -> Option<NodeMatrix> {
    let at = [0, 1, 2].map(|i| camera.position[i] + hand.offset[i]);
    frame(hand.forward, hand.up, at)
}

/// `X = W * R^-1` for the retail camera `camera`, `hand` and the retail
/// weapon root ([`retail_grip`]): the transform that takes a point of the
/// retail first person to its place at the hand. `None` for a camera or
/// hand that is not a frame.
pub fn gun_transform(camera: &Camera, hand: &GunHand, weapon_root: Option<&NodeMatrix>) -> Option<NodeMatrix> {
    place(camera, Anchors::root(weapon_root), Some(hand), false, &Grip::default()).map(|p| p.x)
}

/// Resolve the latched hand once and publish the exact placement used by
/// this extract for muzzle effects and the rig probe.
pub fn current_grip(camera: &Camera, weapon_root: Option<&NodeMatrix>, grip: &Grip) -> Option<Placement> {
    let (published, provider) = {
        let s = lock();
        (s.hand, s.provider)
    };
    // The provider runs outside the lock: it reads other state.
    let sample = published.and_then(|_| provider.and_then(|p| p()));
    let engaged = sample.as_ref().is_some_and(|s| s.support_engaged);
    let blocked = sample.as_ref().is_some_and(|s| s.support_blocked);
    let (hand, left, head) = match sample {
        Some(sample) => (sample.right.filter(finite), sample.left.filter(finite), sample.head.filter(finite)),
        None => (published, None, None),
    };
    let mut s = lock();
    let held = s.middle_finger;
    s.applied = hand;
    s.applied_left = left;
    s.applied_head = head;
    s.support_engaged = engaged;
    s.support_blocked = blocked;
    let placed = place(camera, Anchors::root(weapon_root), hand.as_ref(), left.is_some(), grip);
    let placed = placed.map(|p| {
        let layers = s.layers.get_or_insert_with(Layers::default);
        let now = timeline::host_clock::Instant::now();
        layers.dt = layers.at.map_or(0.0, |at| now.duration_since(at).as_secs_f32());
        layers.at = Some(now);
        // The body heading lags the head and leans toward the hands.
        let t = vr_tuning::get().arm_ik;
        let head = head.and_then(|h| hand_frame(camera, &h)).or_else(|| camera_frame(camera));
        let hands = [hand, left].map(|h| h.and_then(|h| hand_frame(camera, &h)).map(|f| f.position));
        layers.anchor = head.and_then(|head| {
            layers.torso.step(&head, hands, layers.dt, &t)?;
            Some(BodyAnchor { head, heading: layers.torso.heading()? })
        });
        // The retail gun's own motion (recoil, melee, switch) laid on the
        // tracked grip; with no weapon root there is no retail gun.
        let dt = layers.dt;
        let tuning = vr_tuning::get().middle_finger;
        layers.finger = fingers::step_weight(layers.finger, held, dt, tuning.blend_in_s, tuning.blend_out_s);
        if weapon_root.is_some_and(|r| r.is_finite()) { layered(camera, weapon_root, &p, &mut layers.gun, dt) } else { p }
    });
    let blend = s.blend;
    let placed = placed.map(|mut p| {
        p.x = blend_to_retail(p.x, blend);
        p
    });
    s.last = placed.map(|p| p.x);
    s.camera = placed.map(|_| *camera);
    let from_weapon = weapon_root.is_some_and(|r| r.is_finite());
    s.grip = placed.map(|p| (p.retail_grip, from_weapon));
    s.root = placed.map(|p| p.root);
    placed
}

/// Where a dual-wielded left gun (slot 1, rooted at `weapon_root`) is drawn
/// when it follows the left controller: [`current_grip`]'s extract saw a
/// tracked left hand and a right hand, and `grip` (the left gun's own,
/// mirrored here) asks for [`LeftGun::LeftHand`]. `None` leaves the gun
/// with the right gun's transform. The hand names the gun by the weapon
/// object, so crossed hands keep which gun is which.
pub fn current_left_grip(camera: &Camera, weapon_root: Option<&NodeMatrix>, grip: &Grip) -> Option<Placement> {
    let (right, left) = {
        let s = lock();
        (s.applied, s.applied_left)
    };
    if grip.left_gun != LeftGun::LeftHand {
        return None;
    }
    right?;
    let placed = place(camera, Anchors::root(weapon_root), left.as_ref(), true, &grip.mirrored())?;
    let mut s = lock();
    let layers = s.layers.get_or_insert_with(Layers::default);
    let dt = layers.dt;
    Some(layered(camera, weapon_root, &placed, &mut layers.left_gun, dt))
}

/// `p` with its retail gun's motion laid on: the weapon root's frame in the
/// retail camera's frame, against its rest ([`arms::Layer`]), weighted by
/// `arm_ik.gun_layer`, turned into the grip's frame by the grip's fixed
/// offset from the root. The root is read, not the grip, so a live grip edit
/// (`vr.grip.set`) is not a motion of the gun: it draws at once and a reset
/// leaves no trace.
fn layered(camera: &Camera, weapon_root: Option<&NodeMatrix>, p: &Placement, layer: &mut arms::Layer, dt: f32) -> Placement {
    let t = vr_tuning::get().arm_ik;
    let (Some(c), Some(root)) = (camera_frame(camera).filter(|_| t.enabled), retail_grip(camera, weapon_root)) else { return *p };
    let (_, motion) = layer.step(&inverse(&c).compose(&root), dt, t.gun_layer, &t);
    let motion = arms::limit_turn(&motion, t.gun_layer_max_deg.to_radians());
    if arms::is_identity(&motion) {
        return *p;
    }
    let offset = inverse(&root).compose(&p.retail_grip);
    arms::layer_gun(p, &inverse(&offset).compose(&motion).compose(&offset))
}

/// Poses the arms model's `nodes` (retail space, the dual wield's left arm
/// already at its gun) from this extract's tracked hands and head
/// ([`arms::pose_with`]), and marks `placement`'s posed sides so their upper
/// arms draw. Call after [`current_grip`], once an extract.
pub fn pose_arms(camera: &Camera, placement: &mut Placement, nodes: &mut [NodeMatrix], sides: &[Option<Side>], bones: &[Option<FingerBone>], dual: bool, shoulders: [Option<[f32; 3]>; 2]) -> arms::Posed {
    let t = vr_tuning::get().arm_ik;
    let (left, head, right, engaged, blocked, finger) = {
        let s = lock();
        (s.applied_left, s.applied_head, s.applied.or(s.hand), s.support_engaged, s.support_blocked, s.layers.as_ref().map_or(0.0, |l| l.finger))
    };
    let Some(c) = camera_frame(camera) else { return arms::Posed::default() };
    // The free left hand's retail rest and motion: `l_hand` in the retail
    // camera's frame. A dual-wielded left arm holds its own gun.
    let l_hand = sides.iter().position(|s| *s == Some(Side::LeftHand)).and_then(|i| nodes.get(i)).copied();
    let (left_rest, left_layer) = match l_hand {
        Some(n) if !dual => {
            let mut s = lock();
            let layers = s.layers.get_or_insert_with(Layers::default);
            let dt = layers.dt;
            layers.left_hand.step(&inverse(&c).compose(&n), dt, t.hand_layer, &t)
        }
        _ => (NodeMatrix::IDENTITY, NodeMatrix::IDENTITY),
    };
    // An Elite launcher idle can hang the palm well below the tube. Move
    // the whole wrist by the error at the finger roots on this skeleton.
    let support_offset = placement.launcher_palm.and_then(|contact| {
        let palm = arms::palm_centre(nodes, sides, &placement.x)?;
        Some(std::array::from_fn(|i| contact[i] - palm[i]))
    }).or(placement.support_offset);
    let scene = arms::Scene {
        x: placement.x,
        head: head.and_then(|h| hand_frame(camera, &h)).unwrap_or(c),
        left_controller: left.and_then(|h| hand_frame(camera, &h)),
        right_up: right.and_then(|h| hand_frame(camera, &h)).map(|f| f.up),
        dual,
        support_engaged: engaged,
        support_blocked: blocked,
        support_offset,
        left_rest,
        left_layer,
        left_drawn: placement.arm_drawn(true),
        right_drawn: placement.arm_drawn(false),
        shoulders,
    };
    let posed = {
        let mut s = lock();
        let layers = s.layers.get_or_insert_with(Layers::default);
        let dt = layers.dt;
        arms::pose_with(&scene, &t, &mut layers.torso, dt, nodes, sides)
    };
    // The free left hand shows the gesture's fingers over the arm solve's
    // hand: not a hand on a gun, not a dual-wielded one.
    if finger > 0.0 && posed.left && posed.left_hold == arms::Hold::Free && !dual {
        if let Some(hand) = sides.iter().position(|s| *s == Some(Side::LeftHand)) {
            fingers::blend(nodes, bones, hand, finger);
        }
    }
    placement.set_arm_ik(posed.left, posed.right);
    posed
}

/// Where the Jackal shield (the left slot's item, rooted at `weapon_root`)
/// is drawn: the left controller, as a dual-wielded left gun is, whatever
/// the item's authored `left_gun`. `None` while the left or right hand is
/// untracked (the shield keeps the right gun's transform, as a left gun).
pub fn current_shield_grip(camera: &Camera, weapon_root: Option<&NodeMatrix>, grip: &Grip) -> Option<Placement> {
    current_left_grip(camera, weapon_root, &Grip { left_gun: LeftGun::LeftHand, ..*grip })
}

#[cfg(test)]
fn current(camera: &Camera, weapon_root: Option<&NodeMatrix>) -> Option<NodeMatrix> {
    current_grip(camera, weapon_root, &Grip::default()).map(|p| p.x)
}

/// The right weapon's root frame as the newest extract drew it at the hand,
/// in the world: what a root-local point of the weapon's data (the
/// eyepiece of `content/vr/sights`) is placed by. `None` with no hand or
/// before an extract.
pub fn placed_root() -> Option<NodeMatrix> {
    lock().root
}

/// The inverse of the transform the newest extract applied: what moves a
/// first-person system's camera so its births ride with the gun.
pub fn gun_inverse() -> Option<NodeMatrix> {
    lock().last.map(|x| inverse(&x))
}

/// Moves palette `rows` (three registers a matrix, each `[a, b, c, t]`:
/// row `i` of the 3x4) by `x`: `X * M`.
pub fn apply_rows(x: &NodeMatrix, rows: &mut [Row]) {
    for m in rows.chunks_exact_mut(3) {
        let cols: [[f32; 3]; 3] = std::array::from_fn(|j| [m[0][j], m[1][j], m[2][j]]);
        let t = [m[0][3], m[1][3], m[2][3]];
        let cols = cols.map(|c| x.vector(c));
        let t = x.point(t);
        for i in 0..3 {
            m[i] = [cols[0][i], cols[1][i], cols[2][i], t[i]];
        }
    }
}

/// Moves a first-person instance's nodes by `x`.
pub fn apply_nodes(x: &NodeMatrix, nodes: &mut [NodeMatrix]) {
    for n in nodes {
        *n = x.compose(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn camera(position: [f32; 3], forward: [f32; 3]) -> Camera {
        Camera {
            position,
            forward,
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 640, 480],
            near: 0.1,
            far: 512.0,
        }
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-4)
    }

    /// The retail grip point of `camera`, in the world.
    fn grip(camera: &Camera) -> [f32; 3] {
        camera_frame(camera).unwrap().point(grip_in_camera())
    }

    /// The tests share the published hand.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn the_retail_grip_lands_on_the_hand() {
        let cam = camera([10.0, 4.0, 1.5], [0.6, 0.8, 0.0]);
        let hand = GunHand { offset: [0.05, 0.1, -0.12], forward: [0.0, 1.0, 0.2], up: [0.0, 0.0, 1.0] };
        let x = gun_transform(&cam, &hand, None).unwrap();
        let at = [0, 1, 2].map(|i| cam.position[i] + hand.offset[i]);
        assert!(near(x.point(grip(&cam)), at), "{:?} vs {at:?}", x.point(grip(&cam)));
    }

    #[test]
    fn the_barrel_points_where_the_hand_aims_and_the_roll_follows_the_hand() {
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        // A hand aimed left and tilted: forward +y, up toward -x.
        let hand = GunHand { offset: [0.0; 3], forward: [0.0, 1.0, 0.0], up: [-0.3, 0.0, 0.954] };
        let x = gun_transform(&cam, &hand, None).unwrap();
        let f = norm(hand.forward).unwrap();
        assert!(near(x.vector([1.0, 0.0, 0.0]), f), "the camera's forward is the hand's");
        let up = x.vector(camera_frame(&cam).unwrap().up);
        let hf = frame(hand.forward, hand.up, [0.0; 3]).unwrap();
        assert!(near(up, hf.up), "{up:?} vs {:?}", hf.up);
        assert!(up[0].abs() > 0.1, "the roll is not dropped");
    }

    #[test]
    fn the_transform_is_rigid_and_the_inverse_undoes_it() {
        let cam = camera([3.0, -2.0, 0.7], [0.0, -1.0, 0.0]);
        let hand = GunHand { offset: [0.02, 0.07, -0.1], forward: [0.5, 0.5, 0.7], up: [0.0, 0.0, 1.0] };
        let x = gun_transform(&cam, &hand, None).unwrap();
        assert!((x.scale - 1.0).abs() < 1e-6);
        let p = [4.0, -3.0, 1.0];
        assert!(near(inverse(&x).point(x.point(p)), p));
        let (a, b) = ([1.0, 2.0, 3.0], [-2.0, 0.5, 4.0]);
        let d = |u: [f32; 3], v: [f32; 3]| (0..3).map(|i| (u[i] - v[i]).powi(2)).sum::<f32>().sqrt();
        assert!((d(a, b) - d(x.point(a), x.point(b))).abs() < 1e-4, "distances hold");
    }

    #[test]
    fn rows_and_nodes_move_alike() {
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let hand = GunHand { offset: [0.0, 0.1, -0.1], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] };
        let x = gun_transform(&cam, &hand, None).unwrap();
        // A node at the grip with a 90 degree turn, and its palette row.
        let node = NodeMatrix { forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], position: grip(&cam), ..NodeMatrix::IDENTITY };
        let mut rows: Vec<Row> =
            (0..3).map(|i| [node.forward[i], node.left[i], node.up[i], node.position[i]]).collect();
        let mut nodes = [node];
        apply_nodes(&x, &mut nodes);
        apply_rows(&x, &mut rows);
        let moved = nodes[0];
        for i in 0..3 {
            assert!((rows[i][3] - moved.position[i]).abs() < 1e-4);
            assert!((rows[i][0] - moved.forward[i]).abs() < 1e-4);
            assert!((rows[i][1] - moved.left[i]).abs() < 1e-4);
            assert!((rows[i][2] - moved.up[i]).abs() < 1e-4);
        }
    }

    #[test]
    fn no_hand_leaves_the_retail_pose_and_a_published_hand_is_remembered() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        set_gun_hand(None);
        assert!(current(&cam, None).is_none() && gun_inverse().is_none());
        set_gun_hand(Some(GunHand { offset: [0.0, 0.1, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }));
        let x = current(&cam, None).unwrap();
        assert!(near(gun_inverse().unwrap().point(x.point([1.0, 1.0, 1.0])), [1.0, 1.0, 1.0]));
        set_gun_hand(Some(GunHand { offset: [f32::NAN, 0.0, 0.0], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }));
        assert!(gun_hand().is_none(), "a pose that is not a number is no hand");
        set_gun_hand(None);
    }

    #[test]
    fn the_draw_time_provider_moves_the_gun_between_ticks() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let tick = GunHand { offset: [0.0, 0.1, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        set_gun_hand(Some(tick));
        let at_tick = current(&cam, None).unwrap();
        set_provider(Some(|| Some(DrawHands { support_engaged: false, support_blocked: false, right: Some(GunHand { offset: [0.0, 0.3, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }), left: None, head: None })));
        let at_draw = current(&cam, None).unwrap();
        assert!(near(at_draw.point(grip(&cam)), [0.0, 0.3, 0.9]), "{:?}", at_draw.point(grip(&cam)));
        assert!(!near(at_draw.point([0.0; 3]), at_tick.point([0.0; 3])), "the draw's hand, not the tick's");
        assert_eq!(last_gun().unwrap().hand.offset, [0.0, 0.3, -0.1]);
        set_provider(Some(|| Some(DrawHands { support_engaged: false, support_blocked: false, right: None, left: None, head: None })));
        assert!(current(&cam, None).is_none());
        assert!(last_gun().is_none());
        set_provider(Some(|| None));
        assert!(near(current(&cam, None).unwrap().point([0.0; 3]), at_tick.point([0.0; 3])), "no answer keeps the tick's hand");
        set_gun_hand(None);
        assert!(current(&cam, None).is_none(), "the provider never makes a hand hand aim does not hold");
        set_provider(None);
    }

    /// A retail weapon root the guest posed below, right of and ahead of
    /// the camera, its barrel turned 10 degrees off the camera's forward and
    /// rolled, with the node scale the model carries.
    fn posed_root(cam: &Camera) -> NodeMatrix {
        let c = camera_frame(cam).unwrap();
        let (s, k) = 10f32.to_radians().sin_cos();
        let local = frame([k, s, 0.05], [0.0, 0.2, 1.0], [0.21, -0.07, -0.09]).unwrap();
        NodeMatrix { scale: 1.3, ..c.compose(&local) }
    }

    #[test]
    fn measured_contact_and_physical_bore_survive_twenty_posed_frames() {
        let shotgun = measured_grip(r"objects\weapons\rifle\shotgun\shotgun").unwrap();
        assert_eq!(shotgun.point, [-33., -4., -11.].map(|v| v / 304.8));
        assert_eq!(shotgun.tip, Some([52., 0., -1.].map(|v| v / 304.8)));
        let mut seed = 0x8103_000eu32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 8) as f32 / 8388608. - 1.
        };
        for i in 0..20 {
            let cam = camera([random(), random(), random()], [1., random(), random()]);
            let root = NodeMatrix { scale: 1. + random() / 2., ..posed_root(&cam) };
            let hand = GunHand { offset: [random(), random(), random()], forward: [1., random(), random()], up: [0., random(), 1.] };
            let grip = Grip { axis: if i == 0 { [0., 0., 1.] } else { [1., random(), random()] }, roll_deg: random() * 180., ..shotgun };
            let placed = place(&cam, Anchors::root(Some(&root)), Some(&hand), false, &grip).unwrap();
            let at = std::array::from_fn(|j| cam.position[j] + hand.offset[j]);
            assert!(near(placed.x.point(root.point(grip.point)), at));
            let barrel = norm(placed.x.vector(root.vector(grip.axis))).unwrap();
            assert!(near(barrel, norm(hand.forward).unwrap()));
            let length = |v: [f32; 3]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
            let tip = placed.muzzle.unwrap();
            let delta = std::array::from_fn(|j| tip[j] - at[j]);
            let local = std::array::from_fn(|j| grip.tip.unwrap()[j] - grip.point[j]);
            assert!((length(delta) - root.scale * length(local)).abs() < 1e-5);
            // The unmeasured identity record follows the original expression down to the bits.
            let expected = hand_frame(&cam, &hand).unwrap().compose(&inverse(&retail_grip(&cam, Some(&root)).unwrap()));
            let identity = place(&cam, Anchors::root(Some(&root)), Some(&hand), false, &Grip::default()).unwrap();
            let mut rows = [[0.4, -0.5, 1.2, 0.1]; 3];
            let mut original = rows;
            apply_rows(&expected, &mut original);
            identity.move_rows(Kind::Arms, &mut rows, &[], &[]);
            assert_eq!(rows.map(|r| r.map(f32::to_bits)), original.map(|r| r.map(f32::to_bits)));
        }
    }

    #[test]
    fn contact_and_muzzle_can_belong_to_different_posed_nodes() {
        let cam = camera([0.; 3], [1., 0., 0.]);
        let contact = NodeMatrix { scale: 1.5, ..posed_root(&cam) };
        let barrel = frame([0., 0., 1.], [1., 0., 0.], [0.2, 0.1, -0.3]).unwrap();
        let hand = GunHand { offset: [0.15, 0., -0.1], forward: cam.forward, up: cam.up };
        let grip = Grip { point: [0.04, 0., 0.], tip: Some([0.3, 0.01, 0.02]), roll_deg: 90., ..Grip::default() };
        let p = place(&cam, Anchors { contact: Some(&contact), barrel: Some(&barrel) }, Some(&hand), false, &grip).unwrap();
        assert!(near(p.x.point(contact.point(grip.point)), hand.offset));
        assert!(near(p.x.vector(barrel.forward), hand.forward));
        assert!(near(p.x.vector(barrel.left), [0., 0., -1.]));
        assert!(near(p.muzzle.unwrap(), p.x.point(barrel.point(grip.tip.unwrap()))));
    }

    #[test]
    fn down_thirty_keeps_the_shotgun_at_arms_length() {
        let cam = camera([0.; 3], [1., 0., 0.]);
        let grip = measured_grip(r"objects\weapons\rifle\shotgun\shotgun").unwrap();
        let angle = -30f32.to_radians();
        let hand = GunHand { offset: [0.18, -0.02, -0.06], forward: [angle.cos(), 0., angle.sin()], up: [-angle.sin(), 0., angle.cos()] };
        let root = posed_root(&cam);
        let placement = place(&cam, Anchors::root(Some(&root)), Some(&hand), false, &grip).unwrap();
        let expected = frame(hand.forward, hand.up, hand.offset).unwrap();
        let delta = std::array::from_fn(|i| (grip.tip.unwrap()[i] - grip.point[i]) * root.scale);
        assert!(near(placement.muzzle.unwrap(), expected.point(delta)));
        assert!(near(placement.grip, hand.offset));
        assert!(placement.muzzle.unwrap()[0] > hand.offset[0]);
        // A 10 cm gauge across the fist stays the same angular width under downward aim.
        // The independent pinhole prediction uses controller depth and the drawn eye's lens.
        let half_width = 0.05 / 3.048;
        for side in [-1., 1.] {
            let eye = Camera { position: [0., side * 0.032 / 3.048, 0.],
                projection_xy: Some([1.2, 1.4, side * 0.08, -0.02]), ..cam };
            let vp = eye.view_projection();
            let screen_x = |sign: f32| {
                let mut local = grip.point;
                local[1] += sign * half_width / root.scale;
                let [x, y, z] = placement.x.point(root.point(local));
                let clip = |r: usize| vp[0][r]*x + vp[1][r]*y + vp[2][r]*z + vp[3][r];
                clip(0) / clip(3)
            };
            let width = (screen_x(1.) - screen_x(-1.)).abs();
            let expected_width = 2. * half_width * eye.projection()[0][0].abs() / hand.offset[0];
            assert!((width - expected_width).abs() < 1e-5);
        }
    }

    #[test]
    fn untracked_left_arm_policy_uses_model_nodes_even_in_a_shared_section() {
        let cam = camera([0.; 3], [1., 0., 0.]);
        let hand = GunHand { offset: [0.1, -0.1, 0.1], forward: cam.forward, up: cam.up };
        let source = NodeMatrix::IDENTITY;
        let sides = ["base", "l_hand", "r_finger_low", "l_forearm"].map(Side::from_node_name);
        let section = [2, 3, 1];
        for (policy, tracked, hide) in [(ArmPolicy::Rigid, false, false), (ArmPolicy::HideUntracked, false, true),
            (ArmPolicy::HideUntracked, true, false), (ArmPolicy::Hide, true, true)] {
            let grip = Grip { left_arm: policy, ..Grip::default() };
            let p = place(&cam, Anchors::root(Some(&source)), Some(&hand), tracked, &grip).unwrap();
            assert!(!Kind::Body.drawn(Some(&p)));
            let mut nodes = [source; 4];
            p.move_nodes(Kind::Arms, &mut nodes, &sides);
            let one = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
            let mut rows = one.repeat(3);
            p.move_rows(Kind::Arms, &mut rows, &sides, &section);
            assert_eq!(nodes[2], p.x.compose(&source));
            assert_ne!(rows[0][0], 0.);
            for (slot, &node) in section.iter().enumerate().skip(1) {
                if hide {
                    assert_eq!(nodes[node as usize].scale, 0.);
                    for axis in 0..3 {
                        assert_eq!(rows[3 * slot + axis], [0., 0., 0., p.grip[axis]]);
                    }
                } else {
                    assert_eq!(nodes[node as usize], p.x.compose(&source));
                    assert_eq!(rows[3 * slot], rows[0]);
                }
            }
            assert!(Kind::Body.drawn(place(&cam, Anchors::root(Some(&source)), None, tracked, &grip).as_ref()));
        }
    }

    #[test]
    fn the_shoulders_and_base_are_hidden_for_any_arm_pose_and_the_forearms_and_hands_stay() {
        let cam = camera([0.; 3], [1., 0., 0.]);
        let names = ["base", "l_upperarm", "l_forearm", "l_hand", "r_upperarm", "r_forearm", "r_hand", "r_finger_low", "camera_control"];
        let sides = names.map(Side::from_node_name);
        let body = [true, true, false, false, true, false, false, false, false];
        assert_eq!(sides[8], None);
        let section: Vec<u8> = (0..names.len() as u8).collect();
        let one = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];
        // Whatever the controller does (aimed up, behind, rolled over) and
        // whichever arm policy the grip has, the body never draws.
        for forward in [[1., 0., 0.], [0., 0., 1.], [-1., 0., 0.], [0., -1., 0.2]] {
            for up in [[0., 0., 1.], [0., 1., 0.], [0., 0., -1.]] {
                for policy in [ArmPolicy::Rigid, ArmPolicy::Hide, ArmPolicy::HideUntracked] {
                    let hand = GunHand { offset: [0.1, -0.2, 0.3], forward, up };
                    let grip = Grip { left_arm: policy, right_arm: policy, ..Grip::default() };
                    let p = place(&cam, Anchors::root(Some(&NodeMatrix::IDENTITY)), Some(&hand), true, &grip);
                    let Some(p) = p else { continue };
                    let mut nodes = [NodeMatrix::IDENTITY; 9];
                    p.move_nodes(Kind::Arms, &mut nodes, &sides);
                    let mut rows = one.repeat(9);
                    p.move_rows(Kind::Arms, &mut rows, &sides, &section);
                    // Both hands are tracked here, so only `Hide` hides an arm.
                    for i in 0..9 {
                        let hidden = body[i] || (sides[i].is_some() && policy == ArmPolicy::Hide);
                        assert_eq!(nodes[i].scale == 0., hidden, "{} {policy:?}", names[i]);
                        assert_eq!(rows[3 * i] == [0., 0., 0., p.grip[0]], hidden, "{} {policy:?}", names[i]);
                    }
                    // The weapon and other bodies are not arms nodes.
                    let mut gun = [NodeMatrix::IDENTITY];
                    p.move_nodes(Kind::RightWeapon, &mut gun, &[Some(Side::LeftUpper)]);
                    assert_ne!(gun[0].scale, 0.);
                }
            }
        }
    }

    #[test]
    fn upperarm_and_base_names_are_body_and_the_rest_keep_their_side() {
        assert_eq!(Side::from_node_name("l_upperarm"), Some(Side::LeftUpper));
        assert_eq!(Side::from_node_name("r_upperarm"), Some(Side::RightUpper));
        assert_eq!(Side::from_node_name("base"), Some(Side::Base));
        assert_eq!(Side::from_node_name("l_forearm"), Some(Side::LeftFore));
        assert_eq!(Side::from_node_name("r_hand"), Some(Side::RightHand));
        assert_eq!(Side::from_node_name("r_finger_low"), Some(Side::Right));
        assert_eq!(Side::from_node_name("l_thumb_mid"), Some(Side::Left));
        assert_eq!(Side::from_node_name("camera_control"), None);
        assert!(Side::LeftUpper.is_left() && Side::LeftFore.is_left() && Side::LeftHand.is_left() && !Side::RightUpper.is_left());
        assert!(Side::Base.is_body() && !Side::Left.is_body() && !Side::LeftFore.is_body());
    }

    #[test]
    fn an_arm_the_ik_poses_draws_its_upper_arm_and_the_base_stays_hidden() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        set_provider(None);
        set_gun_hand(Some(GunHand { offset: [0.15, -0.06, -0.08], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }));
        let mut p = current_grip(&cam, None, &Grip::default()).unwrap();
        let names = ["base", "r_upperarm", "r_forearm", "r_hand", "l_upperarm"];
        let sides = names.map(Side::from_node_name);
        assert!(p.hides_arm_node(sides[1]), "before the IK the shoulder is hidden");
        // A right arm whose hand sits at the gun, in retail space.
        let back = inverse(&p.x);
        let at = |w: [f32; 3]| back.compose(&NodeMatrix { position: w, ..NodeMatrix::IDENTITY });
        let mut nodes = [at([0.0, 0.0, 0.9]), at([0.0, -0.06, 0.85]), at([0.04, -0.1, 0.78]), at([0.15, -0.06, 0.92]), at([0.0, 0.06, 0.85])];
        let hand = p.x.compose(&nodes[3]).position;
        let bones = names.map(FingerBone::from_node_name);
        let posed = pose_arms(&cam, &mut p, &mut nodes, &sides, &bones, false, [None; 2]);
        assert!(posed.right && !posed.left, "{posed:?}: the left arm has no chain");
        assert!(!p.hides_arm_node(sides[1]) && p.hides_arm_node(sides[0]) && p.hides_arm_node(sides[4]));
        let w = |i: usize| p.x.compose(&nodes[i]).position;
        assert!(near(w(3), hand), "the hand stays at the gun");
        // With no headset the retail camera is the head: the shoulder hangs behind and below it.
        // The body heading leans toward the hand (`arms::Torso`).
        let head = camera_frame(&cam).unwrap();
        let anchor = body_anchor().unwrap();
        assert_eq!(anchor.head, head);
        let body = frame(anchor.heading, [0.0, 0.0, 1.0], head.position).unwrap();
        assert!(anchor.heading[1] < 0.0, "toward the right hand: {:?}", anchor.heading);
        let shoulder = arms::shoulder(&head, &body, false, &vr_tuning::get().arm_ik).unwrap();
        assert!(near(w(1), shoulder) && shoulder[0] < 0.0 && shoulder[2] < 1.0);
        set_gun_hand(None);
    }

    #[test]
    fn the_weapon_root_lands_on_the_grip_and_its_barrel_on_the_aim() {
        let cam = camera([10.0, 4.0, 1.5], [0.6, 0.8, 0.0]);
        let root = posed_root(&cam);
        // The controller held low and right, aimed up-left and rolled.
        let hand = GunHand { offset: [0.05, 0.1, -0.12], forward: [-0.3, 0.9, 0.3], up: [0.2, -0.1, 1.0] };
        let x = gun_transform(&cam, &hand, Some(&root)).unwrap();
        let at = [0, 1, 2].map(|i| cam.position[i] + hand.offset[i]);
        assert!(near(x.point(root.position), at), "the root is the grip: {:?} vs {at:?}", x.point(root.position));
        let w = frame(hand.forward, hand.up, at).unwrap();
        assert!(near(norm(x.vector(root.forward)).unwrap(), w.forward), "the barrel is the aim");
        assert!(near(norm(x.vector(root.up)).unwrap(), w.up), "the gun's top is the controller's");
        assert!((x.scale - 1.0).abs() < 1e-6, "rigid: the node's scale is not taken");
    }

    #[test]
    fn the_retail_weapon_motion_does_not_move_the_gun_off_the_hand() {
        // Recoil, sway and reload move the retail weapon in the camera; the
        // root still lands on the hand each draw.
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let hand = GunHand { offset: [0.12, -0.06, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] };
        let at = [0.12, -0.06, 0.9];
        for kick in [0.0, 0.02, -0.05] {
            let mut root = posed_root(&cam);
            root.position[0] -= kick;
            root.position[2] += kick;
            let x = gun_transform(&cam, &hand, Some(&root)).unwrap();
            assert!(near(x.point(root.position), at), "{kick}");
        }
    }

    #[test]
    fn with_no_weapon_root_the_camera_grip_stands_in() {
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let r = retail_grip(&cam, None).unwrap();
        assert!(near(r.position, grip(&cam)) && near(r.forward, [1.0, 0.0, 0.0]));
        let bad = NodeMatrix { position: [f32::NAN; 3], ..NodeMatrix::IDENTITY };
        assert!(near(retail_grip(&cam, Some(&bad)).unwrap().position, grip(&cam)), "a root that is not a number");
    }

    #[test]
    fn the_last_gun_reports_the_weapon_grip_it_moved() {
        let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        let root = posed_root(&cam);
        set_gun_hand(Some(GunHand { offset: [0.1, -0.05, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }));
        current(&cam, Some(&root)).unwrap();
        let g = last_gun().unwrap();
        assert!(g.from_weapon);
        assert!(near(g.grip_in_camera, [0.21, -0.07, -0.09]), "{:?}", g.grip_in_camera);
        assert!(near(g.placed_grip_world, [0.1, -0.05, 0.9]));
        set_gun_hand(None);
    }
}

#[cfg(test)]
mod blend_tests {
    use super::*;

    #[test]
    fn a_blend_runs_from_the_hand_to_the_retail_viewmodel() {
        let x = NodeMatrix { scale: 1.0, forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], position: [2.0, 4.0, 6.0] };
        assert_eq!(blend_to_retail(x, 0.0), x);
        let id = blend_to_retail(x, 1.0);
        assert_eq!(id.position, [0.0; 3]);
        assert!((0..3).all(|i| (id.forward[i] - NodeMatrix::IDENTITY.forward[i]).abs() < 1e-5));
        let half = blend_to_retail(x, 0.5);
        assert_eq!(half.position, [1.0, 2.0, 3.0]);
        let dot: f32 = (0..3).map(|i| half.forward[i] * half.up[i]).sum();
        assert!(dot.abs() < 1e-5, "stays orthogonal");
    }
}
