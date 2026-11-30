//! The players' tick phases in Rust (docs/rewrites/sim-bridge/sim-rewrite-tick.md).
//!
//! Phase 26, `first_person` `0x00165dc1`, is here: for each of the four
//! local users it finds the user's player, refreshes the first-person
//! block's unit and weapon-selection state when they differ, and for a user
//! whose block holds a unit, checks its two weapon slots. Five leaves are
//! Rust: the selection map `0x16896f` ([`LocalPlayer::model_selection`]), the block refresh
//! `0x1682bf` ([`refresh`]), the slot id `0xcbd50` ([`slot_id`]), the slot
//! clear `0x168311` ([`slot::clear`]) and the slot refresh `0x167e86`
//! ([`slot::refresh`]); the finish `0x166d75` is [`finish::run`], over the
//! small leaves of [`leaves`], and its step 6 calls the pose `0x16760c`,
//! [`pose::run`]: its palette fill and overlays, axis products, reload frame and
//! timer are Rust; the animation evaluators under it are declared callouts
//! ([`pose::GUEST_CALLS`]). The phase is a `World` row ([`row::ROW`]): its
//! Rust runs on a [`Host`], [`row::Gx`], whose guest calls are the row's
//! declared callouts; a leaf run alone is on [`Cx`]. Phase 1 (`players_before` `0x14d3a0`) and
//! phase 18 (`players_after` `0x14d8b0`) are systems in `sim-players`
//! (`sim_players::system`), the `World` rows of `engine::players_seam`.
//!
//! The guest body, whole (`0x165dc1..0x165e9e`, read from `h2 disasm`).
//! `F` is the block `[0x4e9bc8] + 0x20cc * user`, `P` the players
//! datum array `[[0x4e8c24] + 0x44]`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | `i = [[0x4e8c20] + 0xc + 4 * user]`, the local user's player; `-1`: next user | |
//! | 2 | `player = P + 0x21c * (i & 0xffff)`; `sel = (i8) player+0x88`; `found` = `16896f(sel)`: in mode 2 (`[[0x4e6948]+8]`) 0 is 2 and 1 is 3, else `sel` | |
//! | 3 | `F+4 != player+0x2c` or `F+8 != found`: `1682bf(unit = player+0x2c, user, found)`; when `F+4 != unit` it clears each slot (`168311(user, slot, 0)`), clears `F` bit 0, sets `F+4` = unit and `F+8` = found, and refreshes each slot | [`slot::clear`], [`slot::refresh`] |
//! | 4 | `F+4` still `-1`: next user | |
//! | 5 | slots 0 and 1: the id `cbd50` gives for the unit's `(i8) +0x212+slot` (-1 for -1, else the unit object's word `+0x218 + 4 * slot byte`); `!= F+0x10+0x1010*slot`: refresh the slot | [`slot::refresh`] |
//! | 6 | the user's last step, `166d75(user)` | [`finish::run`] |

use guest_layout::entry::{Cx, EntryError, GuestCall, Regs};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::seats::first_person::LocalPlayer;
use sim_players::seats::first_person::block::Block;
use sim_world::Handle;

/// What the first-person phase's Rust runs on: guest memory (the seats' own
/// state, until the seats' store holds it), the entry stack and guest calls.
/// [`Cx`] is the host of the differential tests that run a leaf alone; the
/// row runs on [`Gx`], whose calls are the row's declared callouts.
pub trait Host: Sync {
    fn local_player(&self, user: u32) -> Result<Option<LocalPlayer>, MemFault>;
    /// User `user`'s first-person block, typed (a copy: edit it, then
    /// [`Self::put_block`]). On the row this is the players store's block,
    /// the live one; on [`Cx`] the guest's bytes.
    fn block(&self, user: u32) -> Result<Block, MemFault>;
    /// Store `block` as user `user`'s.
    fn put_block(&self, user: u32, block: &Block) -> Result<(), MemFault>;
    fn read<T>(&self, f: impl FnOnce(&dyn GuestMemory) -> T) -> T;
    fn write<T>(&self, f: impl FnOnce(&mut dyn GuestMemory) -> T) -> T;
    /// The stack pointer at the entry, the return address's.
    fn esp(&self) -> u32;
    fn call(&self, call: GuestCall) -> impl std::future::Future<Output = Result<Regs, EntryError>> + Send;
}

impl Host for Cx {
    fn local_player(&self, user: u32) -> Result<Option<LocalPlayer>, MemFault> {
        self.read(|m| {
            let Some(player) = player_of(m, user)? else { return Ok(None) };
            Ok(Some(LocalPlayer {
                selection: m.u8(player.wrapping_add(SELECTED))? as i8,
                unit: Handle::from_raw(m.u32(player.wrapping_add(UNIT))?),
            }))
        })
    }

    fn block(&self, user: u32) -> Result<Block, MemFault> {
        self.read(|m| {
            let at = m.u32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
            let bytes = m.bytes(at, USER_SIZE as usize)?;
            Block::from_bytes(&bytes).ok_or(MemFault { addr: at, len: USER_SIZE, write: false })
        })
    }

    fn put_block(&self, user: u32, block: &Block) -> Result<(), MemFault> {
        self.write(|m| {
            let at = m.u32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
            m.write(at, block.as_bytes())
        })
    }

    fn read<T>(&self, f: impl FnOnce(&dyn GuestMemory) -> T) -> T {
        Cx::read(self, f)
    }
    fn write<T>(&self, f: impl FnOnce(&mut dyn GuestMemory) -> T) -> T {
        Cx::write(self, f)
    }
    fn esp(&self) -> u32 {
        self.entry().esp
    }
    fn call(&self, call: GuestCall) -> impl std::future::Future<Output = Result<Regs, EntryError>> + Send {
        Cx::call(self, call)
    }
}

pub(crate) mod blend;
pub mod events;
pub mod finish;
pub mod hud;
pub mod leaves;
pub mod pose;
pub mod row;
pub mod slot;
pub mod store;

/// Phase 26's guest entry (the table's name for the row).
pub const FIRST_PERSON: u32 = 0x0016_5dc1;
/// The first-person block pointer, `0x20cc` bytes per user.
pub const BLOCK: u32 = 0x004e_9bc8;
pub const USER_SIZE: u32 = 0x20cc;
pub const USERS: u32 = 4;
/// The players' globals pointer; `+0xc + 4 * user` is the user's player.
pub const GLOBALS: u32 = 0x004e_8c20;
/// The players data array header pointer; `+0x44` is its data.
pub const PLAYERS: u32 = 0x004e_8c24;
/// Bytes per player datum.
pub const PLAYER_SIZE: u32 = 0x21c;
/// The object table header pointer; `+0x44` is its data (12-byte slots, the
/// object at `+8`).
pub const OBJECTS: u32 = 0x004e_0300;
/// The unit's selection byte, through `0x16896f`.
pub const SELECTED: u32 = 0x88;
/// The player's unit.
pub const UNIT: u32 = 0x2c;
/// A weapon slot's byte in the unit object, `+ slot`.
pub const SLOT_BYTE: u32 = 0x212;
/// A slot's state in the block, `+ 0x1010 * slot`.
pub const SLOT_STATE: u32 = 0x10;
pub const SLOT_STRIDE: u32 = 0x1010;

/// The engine globals pointer; `+8` is the mode.
pub const ENGINE: u32 = 0x004e_6948;
/// The slot clear, in Rust as [`slot::clear`].
pub const SLOT_CLEAR: u32 = 0x0016_8311;
/// The slot refresh, in Rust as [`slot::refresh`].
pub const SLOT_REFRESH: u32 = slot::REFRESH;
/// The finish, in Rust as [`finish::run`].
pub const FINISH: u32 = 0x0016_6d75;
/// Every function the phase calls as a guest call, less the slot module's own ([`slot::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = finish::GUEST_CALLS;
/// The unit's per-slot word table, `+ 4 * slot byte`.
pub const SLOT_IDS: u32 = 0x218;

/// The frame the guest keeps under its return address: `ebp`, three locals
/// and three saved registers.
const FRAME: u32 = 0x20;

/// A user's player datum, `None` for an unmapped user (`0x14de70` returns
/// `-1`, and the player index is `-1` for a user with no seat).
pub fn player_of(m: &dyn GuestMemory, user: u32) -> Result<Option<u32>, MemFault> {
    let index = m.u32(m.u32(GLOBALS)?.wrapping_add(0xc + 4 * user))?;
    if index == u32::MAX {
        return Ok(None);
    }
    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
    Ok(Some(data.wrapping_add((index & 0xffff).wrapping_mul(PLAYER_SIZE))))
}

/// The object a unit handle names: the object table's slot, `+8`.
pub fn object_of(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(OBJECTS)?.wrapping_add(0x44))?;
    m.u32(data.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

/// `0xcbd50`: the id of the weapon in a unit's slot, from the slot byte
/// (`movsx cx, byte`): -1 for -1, else the unit object's word at
/// `+0x218 + 4 * byte`.
pub fn slot_id(m: &dyn GuestMemory, unit: u32, byte: u8) -> Result<u32, MemFault> {
    if byte == 0xff {
        return Ok(u32::MAX);
    }
    m.u32(object_of(m, unit)?.wrapping_add(SLOT_IDS).wrapping_add((byte as i8 as i32 as u32).wrapping_mul(4)))
}

/// `0x1682bf`: the block's refresh to `unit` and `found` for `user`.
pub async fn refresh(cx: &impl Host, below: u32, unit: u32, user: u32, found: u32) -> Result<(), EntryError> {
    let mut block = cx.block(user)?;
    // The slots' on bits and the block's off, the unit and selection stored;
    // a block that holds the unit is left as it is.
    if !block.bind(unit, found) {
        return Ok(());
    }
    cx.put_block(user, &block)?;
    for slot in 0..2 {
        slot::refresh(cx, below, user, slot).await?;
    }
    Ok(())
}

/// The phase. `reserve` is the stack the driver keeps below its entry.
pub async fn first_person(cx: &impl Host, reserve: u32) -> Result<(), EntryError> {
    let below = reserve.wrapping_add(FRAME);
    for user in 0..USERS {
        let Some(player) = cx.local_player(user)? else { continue };
        let mode = cx.read(|m| m.u32(m.u32(ENGINE)?.wrapping_add(8)))?;
        let found = player.model_selection(mode) as u32;
        let unit = player.unit.raw();
        if cx.block(user)?.needs_bind(unit, found) {
            refresh(cx, below, unit, user, found).await?;
        }
        let held = cx.block(user)?.unit();
        if held == u32::MAX {
            continue;
        }
        for slot in 0..2 {
            let byte = cx.read(|m| m.u8(object_of(m, held)?.wrapping_add(SLOT_BYTE + slot)))?;
            let id = cx.read(|m| slot_id(m, held, byte))?;
            let state = cx.block(user)?.slot(slot as usize).state();
            if state != id {
                slot::refresh(cx, below, user, slot).await?;
            }
        }
        finish::run(cx, below, user).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
