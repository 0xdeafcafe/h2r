//! Phase 28, `hud` `0x001917b2`: the HUD's per-tick update, as Rust over
//! guest memory with its guest callees as counted calls
//! (docs/engine/sim-world-design.md, slice H0).
//!
//! The guest body, whole (`0x1917b2..0x1917ea`, no arguments, `esi` saved):
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | the HUD's shared update | [`SHARED`] |
//! | 2 | the message queues' update | [`MESSAGES`] |
//! | 3 | the byte `+0x1385` of the user states `[0x5023f4]` cleared | |
//! | 4 | for each user `0..4`: its HUD state `24d8d3(user)` (`ret 4`); when the byte `[[0x510c98] + 2]` is not 0, its overlay `24cdd8(eax user)` | [`USER_STATE`], [`USER_OVERLAY`] |
//!
//! None of the four reads a register the body sets (`esi` is the loop
//! counter, which the callees save), so each call states only its operand.
//! `hud_matches_lifted` (`engine/tests/sim_tick_differential.rs`) holds the
//! body to the lifted one, callee by callee.

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::MemFault;

use super::USERS;

/// The phase's guest entry (the table's name for the row).
pub const ENTRY: u32 = 0x0019_17b2;
/// The HUD's shared update, called first (no operands).
pub const SHARED: u32 = 0x001a_22b4;
/// The message queues' update (no operands).
pub const MESSAGES: u32 = 0x0013_91ed;
/// A user's HUD state (`ret 4`, the user on the stack).
pub const USER_STATE: u32 = 0x0024_d8d3;
/// A user's overlay (`eax` the user).
pub const USER_OVERLAY: u32 = 0x0024_cdd8;
/// Every function the phase calls as a guest call.
pub const GUEST_CALLS: &[u32] = &[SHARED, MESSAGES, USER_STATE, USER_OVERLAY];

/// The user states' pointer; `+0x1385` is a byte the phase clears.
pub const STATES: u32 = 0x0050_23f4;
pub const CLEARED: u32 = 0x1385;
/// The pointer to the record whose byte `+2` enables the overlays.
pub const OVERLAY_GATE: u32 = 0x0051_0c98;
pub const OVERLAY_GATE_BYTE: u32 = 2;

/// The frame the guest keeps under its return address: the saved `esi`.
const FRAME: u32 = 4;

/// The phase. `reserve` is the stack the driver keeps below its entry.
pub async fn hud(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let below = reserve.wrapping_add(FRAME);
    let call = |target: u32| GuestCall::new(target).reserve(below);
    cx.call(call(SHARED)).await?;
    cx.call(call(MESSAGES)).await?;
    cx.write(|m| -> Result<(), MemFault> {
        let states = m.u32(STATES)?;
        m.set_u8(states.wrapping_add(CLEARED), 0)
    })?;
    for user in 0..USERS {
        cx.call(call(USER_STATE).args([user])).await?;
        // The gate is read after each user's state, which may write it.
        let gate = cx.read(|m| -> Result<u8, MemFault> { m.u8(m.u32(OVERLAY_GATE)?.wrapping_add(OVERLAY_GATE_BYTE)) })?;
        if gate != 0 {
            cx.call(call(USER_OVERLAY).eax(user)).await?;
        }
    }
    Ok(())
}
