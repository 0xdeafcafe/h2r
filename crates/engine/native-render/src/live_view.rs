//! The editor's live camera (docs/engine/frame-scene/frame-scene.md,
//! section 7, "The live camera"): the pose of the private view
//! (`render.view`) that Studio's editor camera moves every display frame,
//! which the guest's scenes carry only at its own rate.
//!
//! Pure state, no gpu, like [`crate::head_seal`]: the game's agent method
//! (`render.view.live`) publishes the pose, and at every draw
//! [`crate::head_present::placed`] puts the scene's game view on it, so a
//! display frame (a blend between ticks, or the newest scene drawn again
//! while the simulation is unmounted) shows the newest camera. The
//! scene's own camera follows at the guest's frame rate, which keeps the
//! gather (visibility) close to where the display frames look.

use std::sync::Mutex;

/// A camera's place: where it is and which way it looks. The lens, the
/// viewport and the clip planes stay the scene's own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Eye {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
}

/// The game view the private view replaces: `render.view` draws one view
/// in place of every game view, and the scene numbers it 0.
pub const VIEW: u8 = 0;

static LIVE: Mutex<Option<Eye>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<Eye>> {
    LIVE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Publishes the live pose; `None` (a reset, a map change, another
/// camera) gives the view back to the scene's own.
pub fn set(eye: Option<Eye>) {
    *lock() = eye;
}

/// The pose the display frames draw the private view at now.
pub fn current() -> Option<Eye> {
    *lock()
}

/// Whether a live pose is published: the display loop keeps drawing at
/// its rate while one is, even when no scene is blending.
pub fn active() -> bool {
    lock().is_some()
}
