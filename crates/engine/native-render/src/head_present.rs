//! The present-rate head-look refresh
//! (docs/extensions/game/vr-head-look.md, "The present-rate refresh"): a
//! head moves faster than the game ticks, so the drawn camera turns again
//! at every present, by the head's motion since the scene was sealed.
//!
//! [`crate::frame_graph::Renderer::draw`] turns each game view of the
//! head's player by `live - sealed`, clamped to [`MARGIN`], after the
//! blend built the table: the genuine frame and the made frames between
//! ticks both draw the freshest pose, and the cameras it returns carry
//! the turn to the marks (`display_rate::marks_present`). The gather
//! covers it because [`crate::camera::margin_camera`] widens the sealed
//! scene's gather lens by the same margin, before the portal flood runs.
//! All of it is inert until a producer speaks: with no live offset the
//! turn is zero and the drawn cameras are the scene's own. The seals and
//! the live offset live one module down in [`crate::head_seal`], where
//! the frame step reaches them without the gpu.

use std::sync::atomic::{AtomicU32, Ordering};

use crate::frame_graph::Cameras;
use crate::head_seal;
#[cfg(test)]
use crate::head_seal::{seal, seal_reset, set_live};

/// How far the drawn camera may turn from the sealed pose at a present
/// (`camera::HEAD_MARGIN`, widened into the gather by
/// `camera::margin_camera`).
pub use crate::camera::HEAD_MARGIN as MARGIN;

static LAST_TURNED: AtomicU32 = AtomicU32::new(0);
static LAST_PLACED: AtomicU32 = AtomicU32::new(0);

/// The views of `cameras` the live offset's player owns, turned by the
/// head's motion since their seal, clamped to [`MARGIN`]. The cameras the
/// frame draws with, and the marks then follow. Returns how many turned;
/// [`last_turned`] says the same of the last call.
pub fn turned(cameras: &mut Cameras, headset_pose: bool) -> u32 {
    let (live, sealed) = {
        let state = head_seal::lock();
        // The headset's eyes carry the head (`crate::immersive`): no turn.
        (state.live.filter(|_| !headset_pose), state.sealed)
    };
    let Some((player, live_yaw, live_pitch)) = live else {
        LAST_TURNED.store(0, Ordering::Relaxed);
        return 0;
    };
    let mut turned = 0;
    for (i, sealed) in sealed.iter().enumerate() {
        let Some(sealed) = sealed.filter(|s| s.player == player) else {
            continue;
        };
        let yaw = (live_yaw - sealed.yaw).clamp(-MARGIN, MARGIN);
        let pitch = (live_pitch - sealed.pitch).clamp(-MARGIN, MARGIN);
        if yaw == 0.0 && pitch == 0.0 {
            continue;
        }
        if cameras.turn(u8::try_from(i).unwrap_or(u8::MAX), yaw, pitch) {
            turned += 1;
        }
    }
    LAST_TURNED.store(turned, Ordering::Relaxed);
    turned
}

/// How many views [`turned`] turned at its last call.
pub fn last_turned() -> u32 {
    LAST_TURNED.load(Ordering::Relaxed)
}

/// Puts the private view's game view on the editor's live camera
/// ([`crate::live_view`]): its position and direction, with the scene's own
/// lens, viewport and clip planes. Every draw does it, so a display frame
/// shows the newest camera whether it blends or draws the newest scene
/// again. The headset's eyes carry their own pose: no placement. Returns
/// 1 when the camera moved, else 0; [`last_placed`] says the same of the
/// last call.
pub fn placed(cameras: &mut Cameras, headset_pose: bool) -> u32 {
    let moved = match crate::live_view::current().filter(|_| !headset_pose) {
        Some(eye) => u32::from(cameras.place(crate::live_view::VIEW, eye.position, eye.forward, eye.up)),
        None => 0,
    };
    LAST_PLACED.store(moved, Ordering::Relaxed);
    moved
}

/// What [`placed`] returned at its last call.
pub fn last_placed() -> u32 {
    LAST_PLACED.load(Ordering::Relaxed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use frame_scene::{RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

    fn game(view: u8) -> ViewKey {
        ViewKey {
            kind: ViewKind::Game,
            player: view,
            view,
        }
    }

    /// The tests share the module's state; one at a time.
    fn lock_state() -> std::sync::MutexGuard<'static, ()> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        LOCK.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn table(view: u8, camera: RenderCamera) -> Cameras {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(game(view), camera).unwrap();
        let scene = (*b.seal(Stamp::default()).unwrap()).clone();
        Cameras::of(&scene, None)
    }

    #[test]
    fn a_live_offset_turns_a_sealed_view_by_its_motion() {
        let _g = lock_state();
        seal_reset();
        set_live(None);
        // The scene sealed with the 0.2 turn already on its camera, as
        // `scene_step` leaves it; the present adds the head's motion.
        seal(0, 0, 0.2, -0.1);
        set_live(Some((0, 0.35, 0.0)));
        let mut headset = table(0, camera());
        assert_eq!(turned(&mut headset, true), 0);
        assert_eq!(headset.drawn()[0], camera());
        let mut cameras = table(0, camera().turned(0.2, -0.1));
        assert_eq!(turned(&mut cameras, false), 1);
        let drawn = cameras.drawn();
        assert_eq!(drawn.len(), 1);
        let heading = drawn[0].forward[1].atan2(drawn[0].forward[0]);
        // The sealed 0.2 plus the motion 0.15.
        assert!((heading - 0.35).abs() < 1e-5, "{drawn:?}");
        set_live(None);
        seal_reset();
    }

    #[test]
    fn the_motion_clamps_to_the_margin_and_ignores_other_views() {
        let _g = lock_state();
        seal_reset();
        set_live(None);
        seal(0, 0, 0.0, 0.0);
        seal(1, 2, 0.0, 0.0);
        set_live(Some((0, MARGIN * 3.0, 0.0)));
        let mut cameras = table(0, camera());
        assert_eq!(turned(&mut cameras, false), 1);
        let drawn = cameras.drawn();
        let heading = drawn[0].forward[1].atan2(drawn[0].forward[0]);
        assert!(
            (heading - MARGIN).abs() < 1e-5,
            "clamped to MARGIN: {drawn:?}"
        );
        // A view sealed by another player never turns.
        let mut other = table(1, camera());
        assert_eq!(turned(&mut other, false), 0, "view 1 is player 2's");
        set_live(None);
        seal_reset();
    }

    #[test]
    fn nothing_live_turns_nothing() {
        let _g = lock_state();
        seal_reset();
        set_live(None);
        seal(0, 0, 0.2, 0.0);
        let mut cameras = table(0, camera());
        assert_eq!(turned(&mut cameras, false), 0);
        assert_eq!(cameras.drawn()[0], camera(), "the scene's own camera");
        seal_reset();
    }

    #[test]
    fn the_live_camera_places_the_view_and_keeps_the_scenes_lens() {
        use crate::live_view::{self, Eye};
        let _g = lock_state();
        live_view::set(None);
        let mut cameras = table(0, camera());
        assert_eq!(placed(&mut cameras, false), 0, "nothing live");
        assert_eq!(cameras.drawn()[0], camera());
        let eye = Eye { position: [4.0, 5.0, 6.0], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0] };
        live_view::set(Some(eye));
        // The headset's eyes carry their own pose.
        let mut headset = table(0, camera());
        assert_eq!(placed(&mut headset, true), 0);
        assert_eq!(headset.drawn()[0], camera());
        assert_eq!(placed(&mut cameras, false), 1);
        assert_eq!(last_placed(), 1);
        let drawn = cameras.drawn()[0];
        assert_eq!((drawn.position, drawn.forward, drawn.up), (eye.position, eye.forward, eye.up));
        assert_eq!((drawn.fov, drawn.viewport, drawn.near, drawn.far), (1.0, [0, 0, 480, 640], 0.1, 100.0));
        // The same pose again moves nothing; a view the scene lacks is skipped.
        assert_eq!(placed(&mut cameras, false), 0);
        let mut other = table(1, camera());
        assert_eq!(placed(&mut other, false), 0, "no view 0");
        live_view::set(None);
    }
}
