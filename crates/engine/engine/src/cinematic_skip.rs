//! A player's cutscene skip, asked without the pad: the `cinematic.skip`
//! agent method and the `game.skip_cutscenes` setting
//! (docs/formats/hs/hs_vm.md, "A watched cutscene ends in a revert";
//! docs/extensions/agent/agent-api-input.md, "`cinematic`: play a cutscene").
//!
//! The retail path, read with `h2 disasm`:
//!
//! | Step | Guest | What |
//! |---|---|---|
//! | 1 | `0x2a9780` | `cinematic_skip_start_internal` sets the skip byte `[0x510c50]+6`; the map's `cinematic_skip_start` then asks for the level-4 save (`0x2ac3a0`) and sleeps until it is written |
//! | 2 | `0x14d722`..`0x14d759`, in `players_before` (`0x14d3a0`, Rust: `sim_players::system::before`) | a player whose unit has body bit `+0x134` 0 and whose action entry has `+0x1d` bit 0 (the accept action, slot 14 of the controls record `0x51ea18`, A in every layout `0x218420` builds; the action builder sets it on the press's first tick, `0x186996`), with the skip byte set and either the outro byte `+0x22` clear or `0x163b60` false: `[0x547f73]` = 0, `[0x547f70]` = 0, `[0x547f72]` = 1 |
//! | 3 | `0x12b48c`, the main loop | `[0x547f72]` set: `0x12bad0` checks the skip byte and the outro gate again, clears `[0x547f72]`, and when they hold sets `[0x547f6f]` (revert now) and `[0x547f74]` (its first kind) and clears `[0x547f75]` |
//! | 4 | `0x12b499` | `[0x547f6f]` set: `0x12ba30` reverts to the level-4 save |
//! | 5 | the restored script | `game_reverted` is true on that tick, so `cinematic_skip_start` answers false, the cutscene's body is passed over and `cinematic_skip_stop` clears the skip byte without a revert of its own |
//!
//! [`ask`] is step 2 without the pad and the unit; steps 3 to 5 are the
//! game's own. [`after_scripts`] asks each tick for the setting.

use guest_layout::memory::{GuestMemory, MemFault};
use std::sync::atomic::{AtomicBool, Ordering};

/// The cinematic block pointer: `+6` the skip byte, `+0x22` the outro byte.
pub const CINEMATIC: u32 = 0x0051_0c50;
pub const SKIP: u32 = 6;
pub const OUTRO: u32 = 0x22;
/// The bytes step 2 writes: the BSP switch pending byte and the save
/// in-flight byte (cleared), the skip request (set).
pub const BSP_PENDING: u32 = 0x0054_7f73;
pub const SAVING: u32 = 0x0054_7f70;
pub const REQUEST: u32 = 0x0054_7f72;
/// Revert now, which step 3 sets.
pub const REVERT_NOW: u32 = 0x0054_7f6f;
/// The save request's level word: 4 while the cutscene's save is asked.
pub const SAVE_LEVEL: u32 = 0x0047_01ec;
/// The time globals (`+8` the tick) and the tick of the last revert.
pub const TIME: u32 = 0x0051_0c54;
pub const REVERTED_TICK: u32 = 0x004e_6090;

/// What an ask did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    /// The skip was asked of the main loop, as a press asks it.
    pub skipped: bool,
    /// Why not, or what decides it.
    pub why: String,
}

impl Answer {
    fn no(why: &str) -> Self {
        Self { skipped: false, why: why.to_owned() }
    }
}

pub const NO_GAME: &str = "no game is loaded: the cinematic block is not set";
pub const NOT_SKIPPABLE: &str =
    "no skippable cutscene is playing: the skip byte ([0x510c50]+6, set by cinematic_skip_start_internal) is clear";
pub const SAVING_NOW: &str = "the cutscene's checkpoint (save level 4) is still being written; \
     a press now would cancel it and revert to the one before, so ask again in a tick";
pub const PENDING: &str = "a skip or a revert is already asked and not yet run";
pub const ASKED: &str =
    "asked: the main loop reverts to the cutscene's checkpoint and its script passes the cutscene over";
pub const ASKED_OUTRO: &str = "asked: the outro is playing (cinematic_outro_start), so the main loop's check \
     (0x12bad0) asks 0x163b60 whether this level lets it be skipped; refused, the phase stays cinematic";

/// Ask for the skip as a player's accept press does (step 2), with
/// retail's own gate. The press clears the save in-flight byte; asked
/// while the cutscene's save is still being written it would revert to
/// the checkpoint before, so that is refused here instead. With the
/// outro playing only the request byte is set and the main loop's check
/// asks `0x163b60` (the press asks it first).
pub fn ask(m: &mut dyn GuestMemory) -> Result<Answer, MemFault> {
    let block = m.u32(CINEMATIC)?;
    if block == 0 {
        return Ok(Answer::no(NO_GAME));
    }
    if m.u8(block.wrapping_add(SKIP))? == 0 {
        return Ok(Answer::no(NOT_SKIPPABLE));
    }
    if m.u8(SAVING)? != 0 || m.i32(SAVE_LEVEL)? != 0 {
        return Ok(Answer::no(SAVING_NOW));
    }
    if m.u8(REQUEST)? != 0 || m.u8(REVERT_NOW)? != 0 {
        return Ok(Answer::no(PENDING));
    }
    if m.u8(block.wrapping_add(OUTRO))? != 0 {
        m.set_u8(REQUEST, 1)?;
        return Ok(Answer { skipped: true, why: ASKED_OUTRO.to_owned() });
    }
    m.set_u8(BSP_PENDING, 0)?;
    m.set_u8(SAVING, 0)?;
    m.set_u8(REQUEST, 1)?;
    Ok(Answer { skipped: true, why: ASKED.to_owned() })
}

static AUTO: AtomicBool = AtomicBool::new(false);

/// Skip every skippable cutscene as it starts (`game.skip_cutscenes`).
pub fn set_auto(on: bool) {
    AUTO.store(on, Ordering::Relaxed);
}

pub fn auto() -> bool {
    AUTO.load(Ordering::Relaxed)
}

/// After the tick's script update, with `on`: a skippable cutscene whose
/// checkpoint is written is skipped ([`ask`]). Not on the tick of a
/// revert, when the restored script has already passed its cutscene and
/// the skip byte is about to clear. Answers whether it asked.
pub fn after_scripts(m: &mut dyn GuestMemory, on: bool) -> Result<bool, MemFault> {
    if !on {
        return Ok(false);
    }
    let block = m.u32(CINEMATIC)?;
    if block == 0 || m.u8(block.wrapping_add(SKIP))? == 0 {
        return Ok(false);
    }
    let time = m.u32(TIME)?;
    if time != 0 && m.i32(time.wrapping_add(8))? == m.i32(REVERTED_TICK)? {
        return Ok(false);
    }
    let asked = ask(m)?.skipped;
    if asked {
        logging::info!(target: "cinematic", "game.skip_cutscenes: asked the cutscene skip");
    }
    Ok(asked)
}

#[cfg(test)]
mod tests;
