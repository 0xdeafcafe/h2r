//! The loading screen's share through the load, read from guest memory
//! (`0x00028b1b`). No renderer is needed to read it, so it is outside
//! `native-render`; `native_hud::loading` draws with it.
use guest_layout::memory::{GuestMemory, MemFault};

/// A pointer to the load's progress float, or 0 (`0x00028980`'s ECX).
pub const PROGRESS: u32 = 0x0046_70d0;
/// The clock when the screen opened.
pub const START: u32 = 0x0046_70d8;
/// The fade's length in seconds when there is no progress float.
pub const DURATION: u32 = 0x0046_70e0;
/// The game clock (`0x00146630`): a flag byte, its tick scale at `+4`, the
/// tick count at `+8`.
pub const CLOCK: u32 = 0x0051_0c54;

/// What the timers need from the guest each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    /// The game clock, seconds (`0x00146630`).
    pub now: f32,
    /// The clock when the screen opened.
    pub start: f32,
    /// The load's progress float, when the loader named one.
    pub progress: Option<f32>,
    /// The fade's length when it did not.
    pub duration: f32,
}

/// The share through the screen, 0 to 1 (`0x00028b1b`): the progress
/// float's value clamped, else the time since the screen opened over the
/// fade's length, else 0.
pub fn progress(i: &Inputs) -> f32 {
    if let Some(p) = i.progress {
        return if p < 0.0 { 0.0 } else if p > 1.0 { 1.0 } else { p };
    }
    if i.duration > 0.0 {
        let elapsed = (i.now - i.start).max(0.0);
        let share = elapsed / i.duration;
        return if share < 0.0 { 0.0 } else if share > 1.0 { 1.0 } else { share };
    }
    0.0
}

/// `0x00146630`: the game clock in seconds, 0 with no clock running.
pub fn clock(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    let at = mem.u32(CLOCK)?;
    if at == 0 || mem.u8(at)? == 0 {
        return Ok(0.0);
    }
    Ok(mem.i32(at + 8)? as f32 * mem.f32(at + 4)?)
}

/// The loading screen's share through the load, 0 to 1, as the screen
/// reads it ([`progress`] over the state at [`START`], [`PROGRESS`] and
/// [`DURATION`]). A completed load reports 1.
pub fn share(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    Ok(progress(&inputs(mem)?))
}

pub fn inputs(mem: &dyn GuestMemory) -> Result<Inputs, MemFault> {
    let pointer = mem.u32(PROGRESS)?;
    let progress_in = if pointer == 0 { None } else { Some(mem.f32(pointer)?) };
    Ok(Inputs {
        now: clock(mem)?,
        start: mem.f32(START)?,
        progress: progress_in,
        duration: mem.f32(DURATION)?,
    })
}


static QUIET: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A game a tool holds (`h2 play --editor`, set by `level_boot::set_editor`)
/// draws no loading UI: the loading screen's scene draw and the cache-copy
/// percentage are skipped, so the picture a tool reads during a load is the
/// bare frame (docs/apps/studio/game-view.md, "No loading screens"). A
/// player's game keeps both.
pub fn set_quiet(on: bool) {
    QUIET.store(on, std::sync::atomic::Ordering::Relaxed);
}

/// Whether loading UI is skipped ([`set_quiet`]).
pub fn quiet() -> bool {
    QUIET.load(std::sync::atomic::Ordering::Relaxed)
}
