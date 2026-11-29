//! Retail's local-user input history encoding for the player row boundary.

use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::system::{Entry, user_input::{Action, History}};
use sim_world::Handle;

use super::env::{read_entry, write_entry};
use sim_players::system::Stores;

const USERS: u32 = 0x0051_e9c0;
const STRIDE: u32 = 0x1b0;
const CURRENT: u32 = 0x88;
const PREVIOUS: u32 = 0xe4;
const ACTION: u32 = 0x140;
const SWITCH_TIMER: u32 = 0x196;
const SWITCH_COUNT: u32 = 0x197;

/// Apply the typed update and publish the changed fields to the input readers.
pub fn apply(
    m: &mut dyn GuestMemory,
    st: &Stores<'_>,
    player: Handle,
    entry: Entry,
) -> Result<(), MemFault> {
    let user = st.player(player).expect("input history requires a live player").local_user();
    if user == -1 {
        return Ok(());
    }
    let base = m.u32(USERS)?.wrapping_add((user as i32 as u32).wrapping_mul(STRIDE));
    let action = base.wrapping_add(ACTION);
    let mut history = History {
        current: read_entry(m, base.wrapping_add(CURRENT))?,
        action: Action {
            kind: m.u16(action)?,
            target: m.u32(action.wrapping_add(4))?,
            active_ticks: m.u16(action.wrapping_add(8))?,
            secondary_ticks: m.u16(action.wrapping_add(0xa))?,
            parameter: m.u16(action.wrapping_add(0xc))?,
        },
        switch_timer: m.u8(base.wrapping_add(SWITCH_TIMER))?,
        switch_count: m.u8(base.wrapping_add(SWITCH_COUNT))?,
        ..History::default()
    };
    history.apply(st, player, entry);
    write_entry(m, base.wrapping_add(PREVIOUS), &history.previous)?;
    write_entry(m, base.wrapping_add(CURRENT), &history.current)?;
    m.set_u8(base.wrapping_add(SWITCH_COUNT), history.switch_count)?;
    m.set_u8(base.wrapping_add(SWITCH_TIMER), history.switch_timer)?;
    m.set_u16(action, history.action.kind)?;
    m.set_u32(action.wrapping_add(4), history.action.target)?;
    m.set_u16(action.wrapping_add(8), history.action.active_ticks)?;
    m.set_u16(action.wrapping_add(0xa), history.action.secondary_ticks)?;
    m.set_u16(action.wrapping_add(0xc), history.action.parameter)
}
