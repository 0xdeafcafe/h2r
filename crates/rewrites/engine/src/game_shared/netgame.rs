//! The netgame equipment state, sized by [`Limits`]
//! (docs/rewrites/engine/netgame-equipment.md).
//!
//! Retail keeps 8 bytes of state per netgame equipment entry
//! (`scnr+0x120`) in a 100-entry array inside the game engine globals,
//! `G+0x7dc` (`G` is `[0x4e9ae8]`), and each spawned object keeps its
//! entry's index in its byte `+0xaf`. Nothing bounds a walk of the array
//! by 100, so a map with more entries writes past it, and the byte is read
//! signed, so an entry past 127 reads as none. Here the array is
//! [`STATE`]: the globals' allocation grows by `8 * limits.netgame_equipment`
//! bytes and the array lies after retail's `0xc9c`. The byte is read
//! unsigned (`0xff` none, `guest_layout::object::netgame_entry`).
//!
//! | Retail | Here | Array |
//! |---|---|---|
//! | `0x157450`, the globals' allocation | [`initialize`] | allocated with the globals |
//! | `0x15ace0 (esi)`, the set-up | [`clear`] | `esi` is `G+0x7dc` from every caller; [`STATE`] instead |
//! | `0x15ad30 (edi)`, the round reset | [`reset`] | `edi` likewise |
//! | `0x15adb0 (eax)`, the rebind from objects | [`rebind`] | `eax` likewise; the byte unsigned |
//! | `0x15b220 (eax, index)`, the release | [`release`] | `G+0x7dc` written in place; the index's low byte |
//! | `0x15ae70 (state)`, the per-tick update | lifted, called by [`super::update`] with [`STATE`] | its argument |
//! | `0x15aad0`, `0x15b1e0`, the spawner and its drop | lifted, from the update | their argument |
//!
//! Every walk runs to the scenario's count as retail's does; a map with
//! more entries than [`LIMITS`] holds is named and its update skipped
//! ([`overfull`]), never written past.

use guest_layout::entry::{Cx, EntryResult, GuestCall, Ret};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::object::{NETGAME_EQUIPMENT_NONE, netgame_entry};
use guest_layout::points;
pub use map::limits::Limits;

use super::{ENGINE, GAME, OBJECTS};

/// The limits the game runs with: the state is allocated for this many
/// entries, and the editors refuse past it
/// (`map::scenario_layout::BlockDef::max_count`).
pub const LIMITS: Limits = Limits::ENGINE;

/// Bytes of the game engine globals retail allocates (`0x157460`,
/// `0x157479`) and clears (`mov ecx,327h; rep stosd`, `0x15748a`; again
/// in the new map `0x1574cc`).
pub const GLOBALS_SIZE: u32 = 0xc9c;
/// `G+0x7dc`: retail's array, which every caller of the set-up, reset and
/// rebind passes (`0x1575a2`, `0x157b3e`, `0x16206c`) and the release
/// writes (`0x15b24f`). Unused here.
pub const RETAIL_STATE: u32 = 0x7dc;
/// `G+0xc9c`: the state array, past retail's globals in their allocation.
pub const STATE: u32 = GLOBALS_SIZE;
/// Bytes of one entry's state: the object's handle (`+0`), the countdown
/// (`+4`, `i16`) and the abandon count (`+6`, `i16`).
pub const STRIDE: u32 = 8;
/// The entry's countdown.
pub const COUNTDOWN: u32 = 4;
/// The entry's abandon count.
pub const ABANDONS: u32 = 6;

/// The game-state arena: its base, the bytes taken, and the CRC register
/// each allocation's size is fed to (`0x123b5d`, `0x157451`, `0x15746b`).
pub const ARENA_BASE: u32 = 0x004e_6080;
pub const ARENA_USED: u32 = 0x004e_6084;
pub const ARENA_CRC: u32 = 0x004e_608c;
/// The arena's bytes (`mov ecx,0FF800h; rep stosd`, `0x123b63`).
pub const ARENA_SIZE: u32 = 0x003f_e000;
/// The block `0x157450` clears beside the globals (`0x157491`).
pub const SIDE_BLOCK: u32 = 0x0050_2258;
pub const SIDE_BLOCK_DWORDS: u32 = 0x27;
/// `G+0xc14`: the engine index, -1 until a game picks one.
const ENGINE_INDEX: u32 = 0xc14;

/// The scenario (`[0x4e0350]`) and its netgame equipment count.
const SCENARIO: u32 = 0x004e_0350;
const ENTRIES: u32 = 0x120;
/// `E+0xc`: the machine's mode; 4 is a client, where none of this runs.
const MODE: u32 = 0xc;
const CLIENT: u8 = 4;
/// `E+0x184` bit 3 and `G+0x6e`: the reset's two gates (`0x15ad3b`,
/// `0x15ad55`).
const RESET_FLAGS: u32 = 0x184;
const ROUND_WORD: u32 = 0x6e;
/// The object's netgame equipment byte.
const ENTRY_BYTE: u32 = guest_layout::Object::NETGAME_EQUIPMENT.offset;
/// The object types the rebind walks: vehicle, weapon, equipment and
/// garbage (`mov dword ptr [esp+10h],1Eh`, `0x15adcc`).
const REBIND_TYPES: u32 = 0x1e;

/// Bytes below the entry `ESP` [`initialize`] keeps for the size its CRC
/// call reads.
const LOCALS: u32 = 0x10;

/// Every guest function the bodies call.
pub const GUEST_CALLS: &[u32] = &[points::GAME_STATE_SIZE_CRC.base, points::OBJECT_DELETE.base];

/// The state array, or `None` before the game engine globals exist.
pub fn state_array(m: &dyn GuestMemory) -> Result<Option<u32>, MemFault> {
    let g = m.u32(GAME)?;
    Ok((g != 0).then(|| g.wrapping_add(STATE)))
}

/// Bytes of the state array for `limits`.
pub const fn state_bytes(limits: Limits) -> u32 {
    limits.netgame_equipment as u32 * STRIDE
}

/// The scenario's netgame equipment count, 0 with no scenario or a
/// negative count (retail's `jle` on the signed count, `0x15ad07`).
pub fn entries(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let s = m.u32(SCENARIO)?;
    if s == 0 {
        return Ok(0);
    }
    Ok(m.i32(s.wrapping_add(ENTRIES))?.max(0) as u32)
}

/// The scenario's count when it is over what `limits` holds: such a map's
/// entries past the limit have no state, so its update is skipped and
/// named rather than written past the array.
pub fn overfull(m: &dyn GuestMemory, limits: Limits) -> Result<Option<u32>, MemFault> {
    let n = entries(m)?;
    Ok((n as usize > limits.netgame_equipment).then_some(n))
}

fn client(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let e = m.u32(ENGINE)?;
    Ok(m.u8(e.wrapping_add(MODE))? == CLIENT)
}

/// The body of the object in `handle`'s slot, salt unchecked as retail
/// reads it (`and eax,0FFFFh; lea; mov eax,[eax+ecx*4+8]`).
fn body_of(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let pool = m.u32(OBJECTS)?;
    let rows = m.u32(pool.wrapping_add(0x44))?;
    m.u32(rows.wrapping_add((handle & 0xffff).wrapping_mul(12)).wrapping_add(8))
}

/// The entries the walks visit: retail's count, held to what `limits`
/// has state for.
fn walked(m: &dyn GuestMemory, limits: Limits) -> Result<u32, MemFault> {
    Ok(entries(m)?.min(limits.netgame_equipment as u32))
}

/// `0x157450`: the game engine globals with the state array after them,
/// one allocation of `0xc9c + 8 * limits.netgame_equipment` bytes from the
/// game-state arena, its size fed to the arena's CRC (`0x163ba0`), all of
/// it zeroed, the side block zeroed, `[0x4e9ae8]` set and the engine index
/// -1. The arena is game state, so checkpoints and snapshots carry the
/// array as they carry the globals.
pub async fn initialize(cx: Cx, limits: Limits) -> EntryResult {
    let size = GLOBALS_SIZE + state_bytes(limits);
    let slot = cx.entry().esp.wrapping_sub(4);
    let g = cx.write(|m| -> Result<u32, MemFault> {
        let used = m.u32(ARENA_USED)?;
        assert!(
            used.checked_add(size).is_some_and(|end| end <= ARENA_SIZE),
            "netgame equipment: the game-state arena has {used:#x} of {ARENA_SIZE:#x} bytes taken, no room for the game engine globals and {} entries ({size:#x} bytes)",
            limits.netgame_equipment
        );
        let g = m.u32(ARENA_BASE)?.wrapping_add(used);
        m.set_u32(ARENA_USED, used + size)?;
        m.set_u32(slot, size)?;
        Ok(g)
    })?;
    cx.call(GuestCall::new(points::GAME_STATE_SIZE_CRC.base).eax(slot).edi(4).args([ARENA_CRC]).reserve(LOCALS))
        .await?;
    cx.write(|m| -> Result<(), MemFault> {
        m.fill(g, size, 0)?;
        m.fill(SIDE_BLOCK, SIDE_BLOCK_DWORDS * 4, 0)?;
        m.set_u32(GAME, g)?;
        m.set_u32(g.wrapping_add(ENGINE_INDEX), u32::MAX)
    })?;
    Ok(Ret::new(0, 0))
}

/// `0x15ace0`: outside a client, every entry's state zeroed with its
/// handle -1. Retail sets -1 only for the scenario's count and leaves the
/// rest 0; here every slot is -1, so an entry added to a running game
/// starts with no object rather than slot 0's.
pub fn clear(m: &mut dyn GuestMemory, limits: Limits) -> Result<(), MemFault> {
    if client(m)? {
        return Ok(());
    }
    let Some(state) = state_array(m)? else { return Ok(()) };
    m.fill(state, state_bytes(limits), 0)?;
    for i in 0..limits.netgame_equipment as u32 {
        m.set_u32(state + i * STRIDE, u32::MAX)?;
    }
    Ok(())
}

/// `0x15ad30`: outside a client, when `E+0x184` bit 3 is set or `G+0x6e`
/// is 0, each entry's object is deleted (`0xb8540`) and its handle left -1,
/// its countdown 1 and its abandon count 0, so every entry spawns on its
/// first update.
pub async fn reset(cx: Cx, limits: Limits) -> EntryResult {
    let go = cx.read(|m| -> Result<bool, MemFault> {
        if client(m)? {
            return Ok(false);
        }
        let e = m.u32(ENGINE)?;
        if (m.u32(e.wrapping_add(RESET_FLAGS))? >> 3) & 1 != 0 {
            return Ok(true);
        }
        let g = m.u32(GAME)?;
        Ok(m.u16(g.wrapping_add(ROUND_WORD))? == 0)
    })?;
    if !go {
        return Ok(Ret::new(0, 0));
    }
    let mut i = 0;
    while i < cx.read(|m| walked(m, limits))? {
        let Some(state) = cx.read(|m| state_array(m))? else { break };
        let at = state + i * STRIDE;
        let handle = cx.read(|m| m.u32(at))?;
        if handle != u32::MAX {
            cx.call(GuestCall::new(points::OBJECT_DELETE.base).args([handle])).await?;
            cx.write(|m| m.set_u32(at, u32::MAX))?;
        }
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u16(at + COUNTDOWN, 1)?;
            m.set_u16(at + ABANDONS, 0)
        })?;
        i += 1;
    }
    Ok(Ret::new(0, 0))
}

/// `0x15adb0`: the state rebuilt from the objects. [`clear`], then each
/// live vehicle, weapon, equipment and garbage object in slot order whose
/// byte names an entry the scenario and `limits` have takes it: an object
/// already there is handed back (`0xff`, and outside a client its handle
/// -1), the countdown is 0 and the handle the object's. Any other object's
/// byte becomes `0xff`. Retail reads the byte signed (`movsx`, `jl`,
/// `0x15ae00`); here it is unsigned.
pub fn rebind(m: &mut dyn GuestMemory, limits: Limits) -> Result<(), MemFault> {
    clear(m, limits)?;
    let Some(state) = state_array(m)? else { return Ok(()) };
    let Some(objects) = guest_layout::view::objects::array(m)? else { return Ok(()) };
    let mut walk = Vec::new();
    for o in objects.live_iter(m, i32::MAX)? {
        let (handle, header) = o?;
        if REBIND_TYPES & (1u32 << (header.kind(m)? & 31)) != 0 {
            walk.push((handle.raw(), header.body(m)?));
        }
    }
    let client = client(m)?;
    let count = walked(m, limits)?;
    for (handle, body) in walk {
        let index = netgame_entry(m.u8(body + ENTRY_BYTE)?).map(u32::from).filter(|&i| i < count);
        let Some(index) = index else {
            m.set_u8(body + ENTRY_BYTE, NETGAME_EQUIPMENT_NONE)?;
            continue;
        };
        let at = state + index * STRIDE;
        let held = m.u32(at)?;
        if held != u32::MAX {
            let old = body_of(m, held)?;
            if !client {
                m.set_u32(at, u32::MAX)?;
            }
            m.set_u8(old + ENTRY_BYTE, NETGAME_EQUIPMENT_NONE)?;
        }
        m.set_u16(at + COUNTDOWN, 0)?;
        m.set_u32(at, handle)?;
    }
    Ok(())
}

/// `0x15b220 (object: eax, index: stack 0)`: the object hands its entry
/// back. Outside a client the entry's handle is -1; the object's byte is
/// `0xff`. The caller passes the byte sign-extended (`movsx`, `0x000b85cd`;
/// `sim_objects::object_delete`), so the entry is its low byte.
pub fn release(m: &mut dyn GuestMemory, object: u32, index: u32, limits: Limits) -> Result<(), MemFault> {
    let body = body_of(m, object)?;
    if !client(m)? {
        let index = index & 0xff;
        if limits.has_netgame_equipment(index as usize)
            && let Some(state) = state_array(m)?
        {
            m.set_u32(state + index * STRIDE, u32::MAX)?;
        }
    }
    m.set_u8(body + ENTRY_BYTE, NETGAME_EQUIPMENT_NONE)
}

// The entries' callers read no result: `0x1575ad` and `0x157b49` load
// `eax` anew, `0x162076` calls on, and the object delete goes on to its
// next call (`0x000b85d8`).

/// [`clear`] as an entry: `ret`.
pub async fn clear_entry(cx: Cx, limits: Limits) -> EntryResult {
    cx.write(|m| clear(m, limits))?;
    Ok(Ret::new(0, 0))
}

/// [`rebind`] as an entry: `ret`.
pub async fn rebind_entry(cx: Cx, limits: Limits) -> EntryResult {
    cx.write(|m| rebind(m, limits))?;
    Ok(Ret::new(0, 0))
}

/// [`release`] as an entry: `ret 4`.
pub async fn release_entry(cx: Cx, limits: Limits) -> EntryResult {
    let object = cx.entry().eax;
    let index = cx.arg(0)?;
    cx.write(|m| release(m, object, index, limits))?;
    Ok(Ret::new(0, 4))
}

#[cfg(test)]
#[path = "netgame_tests.rs"]
mod tests;
