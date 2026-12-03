//! The first-person gun at the right hand (docs/extensions/game/vr-head-look.md,
//! "The gun at the hand"). Render only: the guest's first-person pose, the
//! sim and the shot are untouched.
//!
//! Hand aim publishes the hand each tick ([`set_gun_hand`]). The first
//! person's extract moves every arm and weapon node and palette row of the
//! scene rigidly by [`gun_transform`], `X = W * T(-G) * C^-1`:
//!
//! - `C` is the retail camera frame the guest composed the rows with;
//! - `G` ([`GRIP_IN_CAMERA`]) is where the retail viewmodel's grip sits in
//!   that frame, so the retail pose of the gun, with its recoil, reload and
//!   melee animation, stays relative to the grip;
//! - `W` is the hand's frame: the hand's position (`camera + offset`, the
//!   same placement hand aim casts its ray from) with the aim pose's
//!   orientation, roll included.
//!
//! So the grip point lands on the hand and the barrel points where the hand
//! aims, at the arm's length the hand is held at, not at the flat-screen
//! offset. The muzzle flash's births follow with [`gun_inverse`]
//! (`particle_set::first_person_camera`).

use std::sync::Mutex;

use frame_scene::{Camera, NodeMatrix, Row};

/// Where the retail viewmodel's grip sits in the camera frame: forward,
/// left and up, world units (10 ft). An estimate of the retail offset
/// (a hand about 0.4 m ahead, 0.15 m right and 0.18 m below the eye); the
/// hand lands where the grip is, so a wrong value shows as the gun sitting
/// a few centimetres off the controller, and is read off one capture
/// (`render.capture` with `vr.hands.set`).
pub const GRIP_IN_CAMERA: [f32; 3] = [0.13, -0.05, -0.06];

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
pub type Provider = fn() -> Option<GunHand>;

struct State {
    hand: Option<GunHand>,
    /// The hand the newest extract placed the gun at (the provider's, else `hand`).
    applied: Option<GunHand>,
    provider: Option<Provider>,
    /// The transform the newest first-person extract applied.
    last: Option<NodeMatrix>,
    /// The retail camera that transform was made for (`vr.rig`).
    camera: Option<Camera>,
}

static STATE: Mutex<State> = Mutex::new(State { hand: None, applied: None, provider: None, last: None, camera: None });

/// What the newest first-person extract applied: the retail camera the rows
/// were composed in, the transform `X`, and where `X` carries the retail
/// viewmodel's grip (it should be the hand's grip, `camera + offset`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LastGun {
    pub camera: Camera,
    pub hand: GunHand,
    pub x: NodeMatrix,
    pub retail_grip_world: [f32; 3],
    pub placed_grip_world: [f32; 3],
}

/// The transform the newest extract applied, with its inputs; `None` with
/// no hand or before an extract.
pub fn last_gun() -> Option<LastGun> {
    let s = lock();
    let (camera, hand, x) = (s.camera?, s.applied.or(s.hand)?, s.last?);
    let retail_grip_world = camera_frame(&camera)?.point(GRIP_IN_CAMERA);
    Some(LastGun { camera, hand, x, retail_grip_world, placed_grip_world: x.point(retail_grip_world) })
}

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Sets the hand the gun is drawn at (`None`: the retail viewmodel).
pub fn set_gun_hand(hand: Option<GunHand>) {
    let mut s = lock();
    s.hand = hand.filter(|h| h.offset.iter().chain(&h.forward).chain(&h.up).all(|v| v.is_finite()));
    if s.hand.is_none() {
        s.applied = None;
        s.last = None;
        s.camera = None;
    }
}

/// Registers the draw-time source of the hand's frame: the game side builds
/// it from the newest hand sample extrapolated to now and the rig heading
/// (`input::hands::at`), as native-render does not see `input`. While hand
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

/// `X = W * T(-G) * C^-1` for the retail camera `camera` and `hand`:
/// the transform that takes a point of the retail viewmodel to its place
/// at the hand. `None` for a camera or hand that is not a frame.
pub fn gun_transform(camera: &Camera, hand: &GunHand) -> Option<NodeMatrix> {
    let c = camera_frame(camera)?;
    let at = [0, 1, 2].map(|i| camera.position[i] + hand.offset[i]);
    let w = frame(hand.forward, hand.up, at)?;
    let g = GRIP_IN_CAMERA;
    let t = NodeMatrix { position: [-g[0], -g[1], -g[2]], ..NodeMatrix::IDENTITY };
    Some(w.compose(&t.compose(&inverse(&c))))
}

/// [`gun_transform`] for the published hand, remembered as the transform
/// the newest extract used ([`gun_inverse`]). `None` with no hand.
pub fn current(camera: &Camera) -> Option<NodeMatrix> {
    let (published, provider) = {
        let s = lock();
        (s.hand, s.provider)
    };
    // The provider runs outside the lock: it reads other state.
    let hand = published.map(|h| {
        provider
            .and_then(|p| p())
            .filter(|h| h.offset.iter().chain(&h.forward).chain(&h.up).all(|v| v.is_finite()))
            .unwrap_or(h)
    });
    let mut s = lock();
    s.applied = hand;
    let x = hand.and_then(|h| gun_transform(camera, &h));
    s.last = x;
    s.camera = x.map(|_| *camera);
    x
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
        camera_frame(camera).unwrap().point(GRIP_IN_CAMERA)
    }

    /// The tests share the published hand.
    static SERIAL: Mutex<()> = Mutex::new(());

    #[test]
    fn the_retail_grip_lands_on_the_hand() {
        let cam = camera([10.0, 4.0, 1.5], [0.6, 0.8, 0.0]);
        let hand = GunHand { offset: [0.05, 0.1, -0.12], forward: [0.0, 1.0, 0.2], up: [0.0, 0.0, 1.0] };
        let x = gun_transform(&cam, &hand).unwrap();
        let at = [0, 1, 2].map(|i| cam.position[i] + hand.offset[i]);
        assert!(near(x.point(grip(&cam)), at), "{:?} vs {at:?}", x.point(grip(&cam)));
    }

    #[test]
    fn the_barrel_points_where_the_hand_aims_and_the_roll_follows_the_hand() {
        let cam = camera([0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
        // A hand aimed left and tilted: forward +y, up toward -x.
        let hand = GunHand { offset: [0.0; 3], forward: [0.0, 1.0, 0.0], up: [-0.3, 0.0, 0.954] };
        let x = gun_transform(&cam, &hand).unwrap();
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
        let x = gun_transform(&cam, &hand).unwrap();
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
        let x = gun_transform(&cam, &hand).unwrap();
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
        assert!(current(&cam).is_none() && gun_inverse().is_none());
        set_gun_hand(Some(GunHand { offset: [0.0, 0.1, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }));
        let x = current(&cam).unwrap();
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
        let at_tick = current(&cam).unwrap();
        set_provider(Some(|| Some(GunHand { offset: [0.0, 0.3, -0.1], forward: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] })));
        let at_draw = current(&cam).unwrap();
        assert!(near(at_draw.point(grip(&cam)), [0.0, 0.3, 0.9]), "{:?}", at_draw.point(grip(&cam)));
        assert!(!near(at_draw.point([0.0; 3]), at_tick.point([0.0; 3])), "the draw's hand, not the tick's");
        assert_eq!(last_gun().unwrap().hand.offset, [0.0, 0.3, -0.1]);
        set_provider(Some(|| None));
        assert!(near(current(&cam).unwrap().point([0.0; 3]), at_tick.point([0.0; 3])), "no answer keeps the tick's hand");
        set_gun_hand(None);
        assert!(current(&cam).is_none(), "the provider never makes a hand hand aim does not hold");
        set_provider(None);
    }
}
