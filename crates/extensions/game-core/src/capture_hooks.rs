//! Where core's presents, tick marks and the memory recorder reach the
//! agent's render capture state without core naming it (docs/dev/crate-structure.md,
//! "The `game` split"). That state is game-render's (`render_agent`:
//! `render.frame`'s recorder, `render.capture` and `render.capture_clip`),
//! over `agent-proto-render`'s types, which core does not depend on; it
//! puts its functions in here (`render_agent::install_hooks`) before the
//! first present. With none in, a present and a tick mark do nothing more
//! and the recorder sees no hosted tick.

use std::sync::OnceLock;

/// What core calls into the render capture state.
pub struct CaptureHooks {
    /// Present `n` begins ([`crate::presents::present`]).
    pub present: fn(u64),
    /// Game tick `tick` ended (`crate::agent_frames`' tick marks).
    pub tick_ended: fn(u64),
    /// The last tick the agent hosted, for the memory recorder's game
    /// context (`crate::loaded_map`).
    pub last_tick: fn() -> Option<u64>,
}

static HOOKS: OnceLock<CaptureHooks> = OnceLock::new();

/// Puts the hooks in; the first ones stay.
pub fn set(hooks: CaptureHooks) {
    let _ = HOOKS.set(hooks);
}

/// Present `n` begins; nothing without hooks.
pub fn present(n: u64) {
    if let Some(h) = HOOKS.get() {
        (h.present)(n);
    }
}

/// Game tick `tick` ended; nothing without hooks.
pub fn tick_ended(tick: u64) {
    if let Some(h) = HOOKS.get() {
        (h.tick_ended)(tick);
    }
}

/// The last tick the agent hosted; none without hooks.
pub fn last_tick() -> Option<u64> {
    HOOKS.get().and_then(|h| (h.last_tick)())
}
