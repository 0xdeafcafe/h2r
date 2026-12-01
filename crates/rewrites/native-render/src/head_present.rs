//! The present-rate head-look refresh
//! (docs/extensions/game/vr-head-look.md, "The present-rate refresh"): a
//! head moves faster than the game ticks, so the drawn camera turns again
//! at every present, by the head's motion since the scene was sealed.
//!
//! [`crate::frame_graph::Renderer::draw`] turns each game view of the
//! head's player by `live − sealed`, clamped to [`MARGIN`], after the
//! blend built the table: the genuine frame and the made frames between
//! ticks both draw the freshest pose, and the cameras it returns carry
//! the turn to the marks (`display_rate::marks_present`). The gather
//! covers it because [`crate::camera::margin_camera`] widens the sealed
//! scene's gather lens by the same margin
//! (`render_bridge::scene_step::game_record`), before the portal flood
//! runs.
//!
//! The glue's render row publishes the live offset here
//! ([`set_live`]); `scene_step` records what each view sealed with
//! ([`seal`], reset each scene). All of it is inert until a producer
//! speaks: with no live offset the turn is zero and the drawn cameras are
//! the scene's own.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::frame_graph::Cameras;

/// How far the drawn camera may turn from the sealed pose at a present:
/// the gather lens is widened by the same angle, so nothing the drawn
/// camera can show lies outside what the scene gathered.
pub const MARGIN: f32 = 10f32.to_radians();

/// One view's sealed offset: what `scene_step` turned it with, `(yaw,
/// pitch)` and the player, `None` for a view that sealed unturned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sealed {
    player: u8,
    yaw: f32,
    pitch: f32,
}

#[derive(Default)]
struct State {
    /// The offset a producer holds now, with its player.
    live: Option<(u8, f32, f32)>,
    /// What each of the four guest views sealed with.
    sealed: [Option<Sealed>; 4],
}

static STATE: Mutex<State> = Mutex::new(State {
    live: None,
    sealed: [None; 4],
});

static LAST_TURNED: AtomicU32 = AtomicU32::new(0);

fn lock() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Publishes the live offset (the glue's render row, every view). `None`
/// stops the present-rate turn.
pub fn set_live(live: Option<(u8, f32, f32)>) {
    lock().live = live;
}

/// Records what `view` of the head's player sealed with
/// (`render_bridge::scene_step::game_record`), so the turn since the seal
/// is known at every present until the view seals again.
pub fn seal(view: u8, player: u8, yaw: f32, pitch: f32) {
    if usize::from(view) < 4
        && let Some(slot) = lock().sealed.get_mut(usize::from(view))
    {
        *slot = Some(Sealed { player, yaw, pitch });
    }
}

/// Forgets every seal (the next scene's `begin`): a view that does not
/// seal again is not turned at a present.
pub fn seal_reset() {
    lock().sealed = [None; 4];
}

/// The views of `cameras` the live offset's player owns, turned by the
/// head's motion since their seal, clamped to [`MARGIN`]. The cameras the
/// frame draws with, and the marks then follow. Returns how many turned;
/// [`last_turned`] says the same of the last call.
pub fn turned(cameras: &mut Cameras) -> u32 {
    let (live, sealed) = {
        let state = lock();
        (state.live, state.sealed)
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
        let mut cameras = table(0, camera().turned(0.2, -0.1));
        assert_eq!(turned(&mut cameras), 1);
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
        assert_eq!(turned(&mut cameras), 1);
        let drawn = cameras.drawn();
        let heading = drawn[0].forward[1].atan2(drawn[0].forward[0]);
        assert!(
            (heading - MARGIN).abs() < 1e-5,
            "clamped to MARGIN: {drawn:?}"
        );
        // A view sealed by another player never turns.
        let mut other = table(1, camera());
        assert_eq!(turned(&mut other), 0, "view 1 is player 2's");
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
        assert_eq!(turned(&mut cameras), 0);
        assert_eq!(cameras.drawn()[0], camera(), "the scene's own camera");
        seal_reset();
    }
}
