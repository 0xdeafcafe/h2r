//! `sim.bsp.switch`: the structure BSP switch HaloScript's `switch_bsp`
//! asks for (docs/extensions/agent/agent-api-sim.md, "The game's own
//! functions").
//!
//! The request is the script's own: [`engine::hs_runtime::request_bsp_switch`]
//! runs the `switch_bsp` body (`sim_script::natives::game`), which stores
//! the request and its pending byte and, in the campaign, sends the notice.
//! The game loads the BSP at its own next switch point (`BSP_SWITCH`,
//! `0x0011c1b0`), so the answer waits until the loaded and the active BSP
//! are the one asked for.

use agent_proto::{RpcError, code};
use guest_layout::{GuestMemory, MemFault};
use serde_json::{Value, json};

use super::calls::addr;

/// The scenario's structure BSP block count (`scnr +0x210`).
const SCENARIO_BSP_COUNT: u32 = 0x210;

/// The script's requested BSP (`0x547f78`) and its pending byte
/// (`0x547f73`), which the game clears when it services the switch.
const BSP_REQUEST: u32 = 0x0054_7f78;
const BSP_PENDING: u32 = 0x0054_7f73;

/// Where the structure BSP stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Structure {
    /// The loaded BSP's index (-1 for none).
    pub loaded: i16,
    /// The game globals' active BSP index (-1 for none).
    pub active: i16,
    /// The scenario's structure BSP count.
    pub count: i32,
    /// A switch the game has not serviced yet: the BSP it asked for.
    pub pending: Option<i16>,
}

fn unreadable(e: MemFault) -> RpcError {
    RpcError::new(code::UNAVAILABLE, format!("cannot read the structure BSP state at {:#x}", e.addr))
}

/// The loaded and active BSP, and how many the scenario has.
pub(super) fn read(m: &dyn GuestMemory) -> Result<Structure, RpcError> {
    let one = || -> Result<Structure, MemFault> {
        let loaded = m.u16(addr::LOADED_STRUCTURE_BSP)? as i16;
        let globals = m.u32(guest_layout::points::GAME_GLOBALS.base)?;
        let active = m.u16(globals.wrapping_add(addr::GAME_GLOBALS_ACTIVE_BSP))? as i16;
        let scenario = m.u32(guest_layout::points::SCENARIO.base)?;
        let count = m.i32(scenario.wrapping_add(SCENARIO_BSP_COUNT))?;
        let pending = (m.u8(BSP_PENDING)? != 0).then_some(m.u16(BSP_REQUEST)? as i16);
        Ok(Structure { loaded, active, count, pending })
    };
    one().map_err(unreadable)
}

/// Store the request through the script's path.
pub(super) fn request(m: &mut dyn GuestMemory, bsp: u16) -> Result<(), RpcError> {
    engine::hs_runtime::request_bsp_switch(m, bsp).map_err(unreadable)
}

/// The answer once the game has switched: `from` the BSP before, `to` the
/// one asked for, `bsp` the loaded and active index read back.
pub(super) fn switched(from: i16, to: u16, now: Structure) -> Option<Value> {
    (now.loaded == to as i16 && now.active == to as i16)
        .then(|| json!({ "from": from, "to": to, "bsp": now.loaded }))
}
