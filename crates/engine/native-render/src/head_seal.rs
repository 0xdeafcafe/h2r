//! The head-look seal and live state, shared by the frame step and the
//! renderer (docs/extensions/game/vr-head-look.md, the present-rate
//! refresh): what each view sealed with, and the live offset a producer
//! holds. Pure state, no gpu; `render_bridge::scene_step` records the
//! seals, the glue's render row publishes the live offset, and the
//! renderer's `head_present` turns by the difference at every present.

use std::sync::Mutex;

/// One view's sealed offset: what `scene_step` turned it with, `(yaw,
/// pitch)` and the player, `None` for a view that sealed unturned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sealed {
    pub player: u8,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Default)]
pub(crate) struct State {
    /// The offset a producer holds now, with its player.
    pub live: Option<(u8, f32, f32)>,
    /// What each of the four guest views sealed with.
    pub sealed: [Option<Sealed>; 4],
}

static STATE: Mutex<State> = Mutex::new(State {
    live: None,
    sealed: [None; 4],
});

pub(crate) fn lock() -> std::sync::MutexGuard<'static, State> {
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
