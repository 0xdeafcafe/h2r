//! The first-person weapon slot's refresh `0x167e86` and what sits under it.
//!
//! The slot is `S = F + 0xc + 0x1010 * slot` (`F` the user's block): `S+0`
//! its flags (bit 0 on, 1 the transform seen, 2 the node seen), `S+4` its
//! state (the weapon id), `S+8` its animation manager. `167e86(user, slot)`
//! (`ret 8`) rebuilds it for the unit the block holds:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | bit 0 on: clear it; the state to `-1`; `F` bit 1 and 2 off; the 13-word matrix at `F+0x2098` to identity; `S+0x304` 0, `S+0` bits 1 and 2 off | [`clear`], [`set_state`] |
//! | 2 | the block's unit or selection `-1`, or the selection outside the session's table `[[0x4e034c]+0x138]`: the end | |
//! | 3 | the weapon id `0xcbd50` gives for the unit's slot byte; `-1`: the end. The weapon's tag data `D`, its entry `E2 = [D+0x2ac] + 16 * unselect(sel)` ([`unselect`], `16898b`); the end when the index is outside `[D+0x2a8]` or `E2+4` or `E2+0xc` is `-1` | |
//! | 4 | the manager `S+8` initialised to the entry's graph `E2+0xc`; for slot 0 the node named `0xe0000e0` into `F+0x2094` | `1cb0d0`, `1cbde0` |
//! | 5 | the selection entry's transform `E1+4` (`E1 = [session+0x13c] + 0xbc * sel`): found, `S+0` bit 2 and, for another slot than 0, the stale entries of the list at `S+0x1fc` dropped | `1cbdb0`, `1cc2d0` |
//! | 6 | the weapon's transform `E2+4`: found, `S+0` bit 1 and, for another slot than 0 with a count, the node and its flagged clip (`1dd490`) into `S+0x2fc` and `S+0x2fe` | `1cbdb0`, `1cc2d0`, [`find_flagged`] |
//! | 7 | both bits set: the state to the weapon id, the channel event, the two channels reset ([`reset_channel`]), three tracks looked up for `S+0xdc`, `S+0xe0` and `S+0xd8`, and bit 0 on again when it was on | [`seat_id`], `166992`, `1cb520`, `1cb9d0`, [`set_state`], [`clear`] |
//! | 8 | every path: the slot's last step ([`slot_end`], `16840e`) | `16e5e0` |
//!
//! `168311(user, slot, on)` is [`clear`]; `16834a` (slot in `eax`, user on the
//! stack, the new state in `edi`) is [`set_state`]; `1c63f0` is
//! [`reset_channel`]; `1dd490` is [`find_flagged`]; `166561` is [`seat_id`];
//! `16840e` is [`slot_end`].

use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

use super::{object_of, slot_id, BLOCK, ENGINE, SLOT_BYTE, SLOT_STRIDE, USER_SIZE};

/// The session pointer; `+0x138` counts the selection table, `+0x13c` is it.
pub const SESSION: u32 = 0x004e_034c;
/// The tag table; `+8 + 16 * id` is a tag's data.
pub const TAGS: u32 = 0x004e_3b44;
/// `1.0`.
pub const ONE: u32 = 0x0045_dbc0;
const NONE: u32 = u32::MAX;

pub const REFRESH: u32 = 0x0016_7e86;
/// The unit test `166561` asks (`eax` the unit, `al` the answer).
pub const UNIT_TEST: u32 = 0x000c_d660;
/// The slot channel event (`eax = 0x400000c`; user, slot, 1).
pub const CHANNEL_EVENT: u32 = 0x0016_6992;
/// The weapon tag's event at the slot's end (`edi = 0`; the tag's `+0x2b8`).
pub const TAG_EVENT: u32 = 0x0016_e5e0;
/// The slot state's two events (user, id, on/off).
pub const STATE_EVENT: u32 = 0x0017_76e0;
/// The animation manager's initialiser, node lookup, transform query, graph, state bind and track lookup.
pub const MANAGER_INIT: u32 = 0x001c_b0d0;
pub const NODE_NAME: u32 = 0x001c_bde0;
pub const TRANSFORM: u32 = 0x001c_bdb0;
pub const GRAPH: u32 = 0x001c_c2d0;
pub const BIND: u32 = 0x001c_b520;
pub const TRACK: u32 = 0x001c_b9d0;
/// Every function the refresh calls as a guest call.
pub const GUEST_CALLS: &[u32] = &[
    UNIT_TEST, CHANNEL_EVENT, TAG_EVENT, STATE_EVENT, MANAGER_INIT, NODE_NAME, TRANSFORM, GRAPH, BIND, TRACK,
];

/// The frame the guest keeps under its return address: `ebp`, eight locals
/// and three saved registers, and the return word.
const FRAME: u32 = 0x30;
/// The manager's name for the unit's own node.
const NODE: u32 = 0x0e00_00e0;
/// The first lookup's key and the three tracks'.
const KEY: u32 = 0x0700_0101;
const BIND_NAME: u32 = 0x1200_0068;
const BIND_FLAGS: u32 = 0x803f;
const TRACKS: [(u32, u32); 3] = [(0x0800_0061, 0xdc), (0x0a00_0069, 0xe0), (0x0e00_00de, 0xd8)];

/// The slot `S` of `user` and `slot`.
pub fn slot_at(m: &dyn GuestMemory, user: u32, slot: u32) -> Result<u32, MemFault> {
    Ok(m.u32(BLOCK)?
        .wrapping_add(user.wrapping_mul(USER_SIZE))
        .wrapping_add(0xc)
        .wrapping_add(slot.wrapping_mul(SLOT_STRIDE)))
}

/// `0x168311(user, slot, on)`: bit 0 of the slot's flags to `on`.
pub fn clear(m: &mut dyn GuestMemory, user: u32, slot: u32, on: u8) -> Result<(), MemFault> {
    let at = slot_at(m, user, slot)?;
    let flags = m.u32(at)?;
    if on == (flags & 1) as u8 {
        return Ok(());
    }
    m.set_u32(at, if on == 0 { flags & !1 } else { flags | 1 })
}

/// `0x16834a`: the slot's state to `new`, leaving the old one and entering
/// the new, each through its own state event.
pub async fn set_state(cx: &Cx, below: u32, user: u32, slot: u32, new: u32) -> Result<(), EntryError> {
    let at = cx.read(|m| slot_at(m, user, slot))?;
    let old = cx.read(|m| m.u32(at.wrapping_add(4)))?;
    if old == new {
        return Ok(());
    }
    let event = |id: u32, on: u32| GuestCall::new(STATE_EVENT).reserve(below).args([user, id, on]);
    if old != 0 {
        cx.call(event(old, 0)).await?;
    }
    cx.write(|m| m.set_u32(at.wrapping_add(4), new))?;
    if new != 0 {
        cx.call(event(new, 1)).await?;
    }
    Ok(())
}

/// `0x1c63f0`: a channel record at `p` set to nothing.
pub fn reset_channel(m: &mut dyn GuestMemory, p: u32) -> Result<(), MemFault> {
    let one = m.u32(ONE)?;
    let at = |o: u32| p.wrapping_add(o);
    m.set_u32(p, NONE)?;
    m.set_u16(at(4), 0xffff)?;
    m.set_u16(at(6), 0xffff)?;
    m.set_u32(at(0x1c), 0)?;
    m.set_u8(at(0x10), 0)?;
    m.set_u8(at(0x11), 0)?;
    m.set_u16(at(0x12), 0)?;
    m.set_u32(at(0x18), one)?;
    m.set_u16(at(0x14), 0)?;
    m.set_u16(at(0x16), 0)?;
    m.set_u32(at(8), NONE)?;
    m.set_u8(at(0xc), 0xff)?;
    m.set_u8(at(0xd), 0xff)?;
    m.set_u16(at(0xe), 0xffff)
}

/// `0x1dd490`: the index of the first entry of the graph's table (count at
/// `+0xc`, entries of `0x20` bytes at `+0x10`) whose flag byte `+0xa` has
/// every bit of `mask`, or `-1`.
pub fn find_flagged(m: &dyn GuestMemory, graph: u32, mask: u32) -> Result<u32, MemFault> {
    let count = m.u32(graph.wrapping_add(0xc))? as i32;
    if count <= 0 {
        return Ok(NONE);
    }
    let table = m.u32(graph.wrapping_add(0x10))?;
    for i in 0..count as u32 {
        let flags = m.u8(table.wrapping_add(i.wrapping_mul(0x20)).wrapping_add(0xa))? as u32;
        if flags & mask == mask {
            return Ok(i);
        }
    }
    Ok(NONE)
}

/// `0x16898b`: the weapon-entry index of a selection, the inverse of
/// [`super::selection`]: in mode 2 (`[[0x4e6948]+8]`) 2 is 0 and 3 is 1.
pub fn unselect(mode: u32, selected: u32) -> u32 {
    if mode != 2 {
        return selected;
    }
    match selected {
        2 => 0,
        3 => 1,
        s => s,
    }
}

/// `0x166561(user)`: the seat's id word, `0x0400054b` when the block's unit
/// passes the unit test, else `0x030000d9`.
pub async fn seat_id(cx: &Cx, below: u32, user: u32) -> Result<u32, EntryError> {
    let unit = cx.read(|m| m.u32(m.u32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE)).wrapping_add(4)))?;
    if unit == NONE {
        return Ok(0x0300_00d9);
    }
    let passed = cx.call(GuestCall::new(UNIT_TEST).reserve(below).eax(unit)).await?.eax & 0xff != 0;
    Ok(if passed { 0x0400_054b } else { 0x0300_00d9 })
}

/// `0x16840e(user, slot)`: the slot's last step. A slot with a weapon runs
/// the weapon tag's event (`+0x2b8`); the slot's counter at `S+0xf0` is
/// `0x1e`.
pub async fn slot_end(cx: &Cx, below: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    let at = cx.read(|m| slot_at(m, user, slot))?;
    let state = cx.read(|m| m.u32(at.wrapping_add(4)))?;
    if state != NONE {
        let tag = cx.read(|m| m.u32(object_of(m, state)?))? & 0xffff;
        let def = cx.read(|m| m.u32(m.u32(TAGS)?.wrapping_add(8).wrapping_add(tag << 4)))?;
        cx.call(GuestCall::new(TAG_EVENT).reserve(below).edi(0).args([def.wrapping_add(0x2b8)])).await?;
    }
    cx.write(|m| m.set_u16(at.wrapping_add(0xf0), 0x1e))?;
    Ok(())
}

/// `0x167e86(user, slot)`. `below` is the stack the caller keeps below its
/// entry.
pub async fn refresh(cx: &Cx, below: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    // The three words the track lookups write their answers to.
    let cells = cx.entry().esp.wrapping_sub(below).wrapping_sub(0x10);
    let below = below.wrapping_add(FRAME);
    build(cx, below, cells, user, slot).await?;
    slot_end(cx, below, user, slot).await

}

/// Steps 1 to 7: every early return of the guest is a return from here.
async fn build(cx: &Cx, below: u32, cells: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    let call = |target: u32| GuestCall::new(target).reserve(below);
    let r32 = |a: u32| cx.read(|m| m.u32(a));
    let session = r32(SESSION)?;
    let ub = r32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
    let s = ub.wrapping_add(0xc).wrapping_add(slot.wrapping_mul(SLOT_STRIDE));
    let on = cx.read(|m| m.u8(s))? & 1;
    // Step 1.
    if on != 0 {
        cx.write(|m| clear(m, user, slot, 0))?;
    }
    set_state(cx, below, user, slot, NONE).await?;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u32(ub, m.u32(ub)? & !2)?;
        let one = m.u32(ONE)?;
        for i in 0..13u32 {
            let v = if [0, 1, 5, 9].contains(&i) { one } else { 0 };
            m.set_u32(ub.wrapping_add(0x2098 + 4 * i), v)?;
        }
        m.set_u32(ub, m.u32(ub)? & !4)?;
        m.set_u32(s.wrapping_add(0x304), 0)?;
        m.set_u32(s, m.u32(s)? & !6)
    })?;
    // Step 2.
    let unit = r32(ub.wrapping_add(4))?;
    if unit == NONE {
        return Ok(());
    }
    let sel = r32(ub.wrapping_add(8))?;
    if (sel as i32) < 0 || (sel as i32) >= r32(session.wrapping_add(0x138))? as i32 {
        return Ok(());
    }
    let e1 = r32(session.wrapping_add(0x13c))?.wrapping_add(sel.wrapping_mul(0xbc));
    // Step 3.
    let byte = cx.read(|m| m.u8(object_of(m, unit)?.wrapping_add(SLOT_BYTE + slot)))?;
    let wid = cx.read(|m| slot_id(m, unit, byte))?;
    if wid == NONE {
        return Ok(());
    }
    let tag = cx.read(|m| m.u32(object_of(m, wid)?))? & 0xffff;
    let d = cx.read(|m| m.u32(m.u32(TAGS)?.wrapping_add(8).wrapping_add(tag << 4)))?;
    let mode = cx.read(|m| m.u32(m.u32(ENGINE)?.wrapping_add(8)))?;
    let index = unselect(mode, sel) as i32;
    if index < 0 || index >= r32(d.wrapping_add(0x2a8))? as i32 {
        return Ok(());
    }
    let e2 = r32(d.wrapping_add(0x2ac))?.wrapping_add((index as u32) << 4);
    if r32(e2.wrapping_add(4))? == NONE || r32(e2.wrapping_add(0xc))? == NONE {
        return Ok(());
    }
    // Step 4.
    let u2 = ub.wrapping_add(0x202c);
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u8(u2.wrapping_add(1), 0)?;
        m.set_u8(u2, 0)?;
        m.set_u8(u2.wrapping_add(3), 0)
    })?;
    let graph_id = r32(e2.wrapping_add(0xc))?;
    let mgr = s.wrapping_add(8);
    cx.call(call(MANAGER_INIT).edx(NONE).edi(graph_id).esi(mgr).args([0])).await?;
    if slot == 0 {
        let node = cx.call(call(NODE_NAME).eax(mgr).esi(NODE)).await?.eax;
        cx.write(|m| m.set_u32(ub.wrapping_add(0x2094), node))?;
    }
    // Step 5.
    let transform = r32(e1.wrapping_add(4))?;
    if transform != NONE {
        let args = [transform, s.wrapping_add(0xf8), s.wrapping_add(0x1fc)];
        if cx.call(call(TRANSFORM).eax(mgr).args(args)).await?.eax & 0xff != 0 {
            cx.write(|m| m.set_u32(s, m.u32(s)? | 4))?;
            if slot != 0 {
                let graph = cx.call(call(GRAPH).eax(mgr)).await?.eax;
                if (r32(s.wrapping_add(0xf8))? as i32) > 0 {
                    let mut i = 0u32;
                    loop {
                        let at = s.wrapping_add(0x1fc).wrapping_add(i.wrapping_mul(4));
                        let entry = r32(at)?;
                        if entry != NONE {
                            let flags = cx.read(|m| {
                                m.u8(m.u32(graph.wrapping_add(0x10))?.wrapping_add(entry.wrapping_shl(5)).wrapping_add(0xa))
                            })?;
                            if flags & 0x20 == 0 {
                                cx.write(|m| m.set_u32(at, NONE))?;
                            }
                        }
                        i = i.wrapping_add(1);
                        if (i as i32) >= r32(s.wrapping_add(0xf8))? as i32 {
                            break;
                        }
                    }
                }
            }
        }
    }
    // Step 6.
    let transform = r32(e2.wrapping_add(4))?;
    let args = [transform, s.wrapping_add(0xf4), s.wrapping_add(0xfc)];
    if cx.call(call(TRANSFORM).eax(mgr).args(args)).await?.eax & 0xff != 0 {
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(s, m.u32(s)? | 2)?;
            m.set_u16(s.wrapping_add(0x2fc), 0xffff)?;
            m.set_u16(s.wrapping_add(0x2fe), 0xffff)
        })?;
        if slot != 0 && r32(s.wrapping_add(0xf4))? != 0 {
            let graph = cx.call(call(GRAPH).eax(mgr)).await?.eax;
            let node = r32(s.wrapping_add(0xfc))?;
            if node != NONE {
                let table = r32(graph.wrapping_add(0x10))?;
                let clip = cx.read(|m| m.u16(table.wrapping_add(node.wrapping_shl(5)).wrapping_add(8)))?;
                if clip != 0xffff {
                    let flags = cx.read(|m| {
                        m.u8(table.wrapping_add((clip as i16 as i32 as u32).wrapping_shl(5)).wrapping_add(0xa))
                    })?;
                    let mask = if flags & 8 == 0 { 8 } else { 0x10 };
                    let found = cx.read(|m| find_flagged(m, graph, mask))?;
                    cx.write(|m| m.set_u16(s.wrapping_add(0x2fe), found as u16))?;
                    if found as u16 != 0xffff {
                        cx.write(|m| m.set_u16(s.wrapping_add(0x2fc), node as u16))?;
                    }
                }
            }
        }
    }
    // Step 7.
    let flags = r32(s)?;
    if flags & 2 == 0 || flags & 4 == 0 {
        return Ok(());
    }
    let seat = seat_id(cx, below, user).await?;
    set_state(cx, below, user, slot, wid).await?;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u16(s.wrapping_add(0xec), 0)?;
        m.set_u32(s.wrapping_add(0xe4), 0)?;
        m.set_u32(s.wrapping_add(0xe8), 0)
    })?;
    cx.call(call(CHANNEL_EVENT).eax(0x0400_000c).args([user, slot, 1])).await?;
    let channel = s.wrapping_add(0xb8);
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u32(s.wrapping_add(0x1008), NONE)?;
        m.set_u16(s.wrapping_add(0x100c), 0xffff)?;
        reset_channel(m, channel)?;
        reset_channel(m, s.wrapping_add(0x98))?;
        for o in [0xdc, 0xde, 0xe0, 0xe2, 0xd8, 0xda] {
            m.set_u16(s.wrapping_add(o), 0xffff)?;
        }
        Ok(())
    })?;
    cx.call(call(BIND).ecx(seat).edx(KEY).esi(mgr).edi(BIND_NAME).args([channel, BIND_FLAGS])).await?;
    for (k, (name, store)) in TRACKS.into_iter().enumerate() {
        let out = cells.wrapping_add(4 * k as u32);
        let at = cx.call(call(TRACK).eax(mgr).edx(KEY).edi(name).ebx(out).args([seat])).await?.eax;
        let value = r32(at)?;
        cx.write(|m| m.set_u32(s.wrapping_add(store), value))?;
    }
    if on != 0 {
        cx.write(|m| clear(m, user, slot, 1))?;
    }
    Ok(())
}
