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
//! | 3 | the weapon id `0xcbd50` gives for the unit's slot byte; `-1`: the end. The weapon's tag data `D`, its entry `E2 = [D+0x2ac] + 16 * weapon_model_index(sel)` ([`weapon_model_index`], `16898b`); the end when the index is outside `[D+0x2a8]` or `E2+4` or `E2+0xc` is `-1` | |
//! | 4 | the manager `S+8` initialised to the entry's graph `E2+0xc`; for slot 0 the node named `0xe0000e0` into `F+0x2094` | `1cb0d0`, `1cbde0` |
//! | 5 | the selection entry's transform `E1+4` (`E1 = [session+0x13c] + 0xbc * sel`): found, `S+0` bit 2 and, for another slot than 0, the stale entries of the list at `S+0x1fc` dropped | `1cbdb0`, `1cc2d0` |
//! | 6 | the weapon's transform `E2+4`: found, `S+0` bit 1 and, for another slot than 0 with a count, the node and its flagged clip (`1dd490`) into `S+0x2fc` and `S+0x2fe` | `1cbdb0`, `1cc2d0`, [`find_flagged`] |
//! | 7 | both bits set: the state to the weapon id, the channel event, the two channels reset ([`Channel::reset`]), three tracks looked up for `S+0xdc`, `S+0xe0` and `S+0xd8`, and bit 0 on again when it was on | [`seat_id`], `166992`, `1cb520`, `1cb9d0`, [`set_state`], [`clear`] |
//! | 8 | every path: the slot's last step ([`slot_end`], `16840e`) | `16e5e0` |
//!
//! `168311(user, slot, on)` is [`clear`]; `16834a` (slot in `eax`, user on the
//! stack, the new state in `edi`) is [`set_state`]; `1dd490` is
//! [`find_flagged`]; `166561` is [`seat_id`]; `16840e` is [`slot_end`]. The
//! manager calls (`1cb0d0`, `1cbde0`, `1cc2d0`, `1cb520`, `1cb9d0`, `1c63f0`)
//! are Rust in [`crate::animation_manager`] ([`Manager`], [`Channel`]); what
//! they still call in the guest is in [`crate::animation_manager::GUEST_CALLS`].

use sim_players::seats::first_person::block::{flag, slot_flag};
use sim_players::seats::first_person::weapon_model_index;
use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use guest_layout::points::GLOBALS_TAG;
use guest_layout::tags::tag_data_raw;
use sim_tags::generated::layout::{Jmad, JmadNodes, Matg, MatgPlayerRepresentations, Weap, WeapFirstPerson};

use crate::animation_manager::{Channel, ClipQuery, Manager};

use super::{Host, events, object_of, slot_id, BLOCK, ENGINE, SLOT_BYTE, SLOT_STRIDE, USER_SIZE};

/// `1.0`.
pub const ONE: u32 = 0x0045_dbc0;
const NONE: u32 = u32::MAX;

pub const REFRESH: u32 = 0x0016_7e86;
/// The slot channel event (`eax = 0x400000c`; user, slot, 1).
pub const CHANNEL_EVENT: u32 = 0x0016_6992;
/// The weapon tag's event at the slot's end (`edi = 0`; the tag's `+0x2b8`).
pub const TAG_EVENT: u32 = 0x0016_e5e0;
/// The slot state's two events (user, id, on/off).
pub const STATE_EVENT: u32 = 0x0017_76e0;
/// Every function the refresh calls as a guest call, less the manager's
/// ([`crate::animation_manager::GUEST_CALLS`]): what the three events call
/// ([`events`]), which are Rust.
pub const GUEST_CALLS: &[u32] = super::events::GUEST_CALLS;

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
pub async fn set_state(cx: &impl Host, below: u32, user: u32, slot: u32, new: u32) -> Result<(), EntryError> {
    let at = cx.read(|m| slot_at(m, user, slot))?;
    let old = cx.read(|m| m.u32(at.wrapping_add(4)))?;
    if old == new {
        return Ok(());
    }
    if old != NONE {
        events::state_event(cx, below, user, old, 0).await?;
    }
    cx.write(|m| m.set_u32(at.wrapping_add(4), new))?;
    if new != NONE {
        events::state_event(cx, below, user, new, 1).await?;
    }
    Ok(())
}

/// The weapon tag's slot is also used by the graph trace. Calls which already
/// hold the tag table (the pose walk) keep that table for the whole lookup.
pub(super) fn weapon_definition(m: &dyn GuestMemory, handle: u32) -> Result<(u16, Weap), MemFault> {
    let datum = m.u32(object_of(m, handle)?)?;
    Ok((datum as u16, Weap::at(tag_data_raw(m, datum)?)))
}

/// The refresh checks both counts. The pose walk already has a selected
/// weapon and goes straight to the same entries without loading the counts.
pub(super) fn weapon_entry(cx: &impl Host, weapon: Weap, index: u32) -> Result<WeapFirstPerson, MemFault> {
    let table = cx.read(|m| m.u32(weapon.addr_of(Weap::FIRST_PERSON)))?;
    Ok(WeapFirstPerson::at(table.wrapping_add(index.wrapping_mul(WeapFirstPerson::SIZE))))
}

pub(super) fn representation(cx: &impl Host, globals: Matg, selection: u32) -> Result<MatgPlayerRepresentations, MemFault> {
    let table = cx.read(|m| m.u32(globals.addr_of(Matg::PLAYER_REPRESENTATIONS)))?;
    Ok(MatgPlayerRepresentations::at(table.wrapping_add(selection.wrapping_mul(MatgPlayerRepresentations::SIZE))))
}

fn graph_node(table: u32, index: u32) -> JmadNodes {
    JmadNodes::at(table.wrapping_add(index.wrapping_mul(JmadNodes::SIZE)))
}

/// `0x1dd490`: the index of the first entry of the graph's table (count at
/// `+0xc`, entries of `0x20` bytes at `+0x10`) whose flag byte `+0xa` has
/// every bit of `mask`, or `-1`.
pub fn find_flagged(m: &dyn GuestMemory, graph: u32, mask: u32) -> Result<u32, MemFault> {
    let count = m.i32(Jmad::NODES_COUNT.at(graph))?;
    if count <= 0 {
        return Ok(NONE);
    }
    let table = m.u32(Jmad::NODES.at(graph))?;
    for i in 0..count as u32 {
        let flags = m.u8(graph_node(table, i).addr_of(JmadNodes::MODEL_FLAGS))? as u32;
        if flags & mask == mask {
            return Ok(i);
        }
    }
    Ok(NONE)
}

/// `0x166561(user)`: the seat's id word, `0x0400054b` when the block's unit
/// passes the unit test, else `0x030000d9`.
pub fn seat_id(cx: &impl Host, user: u32) -> Result<u32, EntryError> {
    let unit = cx.read(|m| m.u32(m.u32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE)).wrapping_add(4)))?;
    if unit == NONE {
        return Ok(0x0300_00d9);
    }
    let passed = cx.read(|m| super::leaves::unit_test(m, unit))?;
    Ok(if passed { 0x0400_054b } else { 0x0300_00d9 })
}

/// `0x16840e(user, slot)`: the slot's last step. A slot with a weapon runs
/// the weapon tag's event (`+0x2b8`); the slot's counter at `S+0xf0` is
/// `0x1e`.
pub async fn slot_end(cx: &impl Host, below: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    let at = cx.read(|m| slot_at(m, user, slot))?;
    let state = cx.read(|m| m.u32(at.wrapping_add(4)))?;
    if state != NONE {
        let (_, weapon) = cx.read(|m| weapon_definition(m, state))?;
        events::tag_event(cx, below, weapon.addr_of(Weap::WEAP_PREDICTED_RESOURCES_COUNT), 0).await?;
    }
    cx.write(|m| m.set_u16(at.wrapping_add(0xf0), 0x1e))?;
    Ok(())
}

/// `0x167e86(user, slot)`. `below` is the stack the caller keeps below its
/// entry.
pub async fn refresh(cx: &impl Host, below: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    let below = below.wrapping_add(FRAME);
    build(cx, below, user, slot).await?;
    slot_end(cx, below, user, slot).await
}

/// Steps 1 to 7: every early return of the guest is a return from here.
async fn build(cx: &impl Host, below: u32, user: u32, slot: u32) -> Result<(), EntryError> {
    let r32 = |a: u32| cx.read(|m| m.u32(a));
    let globals = Matg::at(r32(GLOBALS_TAG.base)?);
    let ub = r32(BLOCK)?.wrapping_add(user.wrapping_mul(USER_SIZE));
    let s = ub.wrapping_add(0xc).wrapping_add(slot.wrapping_mul(SLOT_STRIDE));
    let on = cx.read(|m| m.u8(s))? & 1;
    // Step 1.
    if on != 0 {
        cx.write(|m| clear(m, user, slot, 0))?;
    }
    set_state(cx, below, user, slot, NONE).await?;
    // The block's blend and node bits off, the matrix to identity, the
    // slot's `+0x304` zero and its transform and node bits off.
    let one = r32(ONE)?;
    let mut block = cx.block(user)?;
    block.set(flag::BLEND, false);
    block.set_identity(one);
    block.set(flag::NODE, false);
    {
        let mut slot = block.slot_mut(slot as usize);
        slot.set_nodes_after(0);
        slot.clear_flags(slot_flag::TRANSFORM | slot_flag::NODE);
    }
    cx.put_block(user, &block)?;
    // Step 2.
    let unit = r32(ub.wrapping_add(4))?;
    if unit == NONE {
        return Ok(());
    }
    let sel = r32(ub.wrapping_add(8))?;
    if (sel as i32) < 0 || (sel as i32) >= r32(globals.addr_of(Matg::PLAYER_REPRESENTATIONS_COUNT))? as i32 {
        return Ok(());
    }
    let player = representation(cx, globals, sel)?;
    // Step 3.
    let byte = cx.read(|m| m.u8(object_of(m, unit)?.wrapping_add(SLOT_BYTE + slot)))?;
    let wid = cx.read(|m| slot_id(m, unit, byte))?;
    if wid == NONE {
        return Ok(());
    }
    let (_tag, weapon) = cx.read(|m| weapon_definition(m, wid))?;
    let mode = cx.read(|m| m.u32(m.u32(ENGINE)?.wrapping_add(8)))?;
    let index = weapon_model_index(mode, sel) as i32;
    if index < 0 || index >= r32(weapon.addr_of(Weap::FIRST_PERSON_COUNT))? as i32 {
        return Ok(());
    }
    let entry = weapon_entry(cx, weapon, index as u32)?;
    if r32(entry.addr_of(WeapFirstPerson::MODEL))? == NONE || r32(entry.addr_of(WeapFirstPerson::ANIMATIONS))? == NONE {
        return Ok(());
    }
    // Step 4.
    let u2 = ub.wrapping_add(0x202c);
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u8(u2.wrapping_add(1), 0)?;
        m.set_u8(u2, 0)?;
        m.set_u8(u2.wrapping_add(3), 0)
    })?;
    let graph_id = r32(entry.addr_of(WeapFirstPerson::ANIMATIONS))?;
    let mgr = s.wrapping_add(8);
    Manager(mgr).initialize_weapon(cx, below, graph_id).await?;
    // The graph trace is sim_anim's, which builds with runtime-glue only.
    #[cfg(feature = "runtime-glue")]
    if crate::sim_anim::manager::graph_trace::enabled() {
        cx.read(|m| {
            use crate::sim_anim::manager::graph_trace as trace;
            let from = format!(
                "the first-person slot of user {user} slot {slot}, weapon {wid:#010x} tag {_tag:#x}"
            );
            trace::bind(&trace::guest_reader(m), mgr, graph_id, &from);
        });
    }
    if slot == 0 {
        let node = cx.read(|m| Manager(mgr).node_index(m, NODE))?.unwrap_or(NONE);
        cx.write(|m| m.set_u32(ub.wrapping_add(0x2094), node))?;
    }
    // Step 5.
    let transform = r32(player.addr_of(MatgPlayerRepresentations::FIRST_PERSON_HANDS))?;
    if transform != NONE {
        let args = [transform, s.wrapping_add(0xf8), s.wrapping_add(0x1fc)];
        if cx.write(|m| super::leaves::transform(m, mgr, args[0], args[1], args[2]))? {
            cx.write(|m| m.set_u32(s, m.u32(s)? | 4))?;
            if slot != 0 {
                let graph = cx.read(|m| Manager(mgr).graph(|addr| m.u32(addr)))?.graph;
                if (r32(s.wrapping_add(0xf8))? as i32) > 0 {
                    let mut i = 0u32;
                    loop {
                        let at = s.wrapping_add(0x1fc).wrapping_add(i.wrapping_mul(4));
                        let entry = r32(at)?;
                        if entry != NONE {
                            let flags = cx.read(|m| {
                                let table = m.u32(Jmad::NODES.at(graph))?;
                                m.u8(graph_node(table, entry).addr_of(JmadNodes::MODEL_FLAGS))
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
    let transform = r32(entry.addr_of(WeapFirstPerson::MODEL))?;
    let args = [transform, s.wrapping_add(0xf4), s.wrapping_add(0xfc)];
    if cx.write(|m| super::leaves::transform(m, mgr, args[0], args[1], args[2]))? {
        cx.write(|m| -> Result<(), MemFault> {
            m.set_u32(s, m.u32(s)? | 2)?;
            m.set_u16(s.wrapping_add(0x2fc), 0xffff)?;
            m.set_u16(s.wrapping_add(0x2fe), 0xffff)
        })?;
        if slot != 0 && r32(s.wrapping_add(0xf4))? != 0 {
            let graph = cx.read(|m| Manager(mgr).graph(|addr| m.u32(addr)))?.graph;
            let node = r32(s.wrapping_add(0xfc))?;
            if node != NONE {
                let table = r32(Jmad::NODES.at(graph))?;
                let parent = cx.read(|m| m.u16(graph_node(table, node).addr_of(JmadNodes::PARENT)))?;
                if parent != 0xffff {
                    let parent = graph_node(table, parent as i16 as u32);
                    let flags = cx.read(|m| m.u8(parent.addr_of(JmadNodes::MODEL_FLAGS)))?;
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
    let seat = seat_id(cx, user)?;
    set_state(cx, below, user, slot, wid).await?;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u16(s.wrapping_add(0xec), 0)?;
        m.set_u32(s.wrapping_add(0xe4), 0)?;
        m.set_u32(s.wrapping_add(0xe8), 0)
    })?;
    events::channel_event(cx, below, 0x0400_000c, user, slot, 1).await?;
    let channel = s.wrapping_add(0xb8);
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u32(s.wrapping_add(0x1008), NONE)?;
        m.set_u16(s.wrapping_add(0x100c), 0xffff)?;
        Channel(channel).reset(m)?;
        Channel(s.wrapping_add(0x98)).reset(m)?;
        for o in [0xdc, 0xde, 0xe0, 0xe2, 0xd8, 0xda] {
            m.set_u16(s.wrapping_add(o), 0xffff)?;
        }
        Ok(())
    })?;
    let manager = Manager(mgr);
    let query = |name| ClipQuery { name, seat, weapon: KEY };
    manager.bind(cx, below, query(BIND_NAME), Channel(channel), BIND_FLAGS).await?;
    for (name, store) in TRACKS {
        let clip = manager.track(cx, below, query(name)).await?;
        cx.write(|m| m.set_u32(s.wrapping_add(store), clip.0))?;
    }
    if on != 0 {
        cx.write(|m| clear(m, user, slot, 1))?;
    }
    Ok(())
}

/// The sound start `0x189060(id, -1, 1.0f)`, `ret 0xc`: `eax` and `ecx` the
/// two vectors' addresses `[4687a8]` and `[468788]`, `ebx` the event's
/// word `+4`. It answers the sound's handle in `eax`.
pub const SOUND_START: u32 = 0x0018_9060;
const SOUND_POSITION: u32 = 0x0046_87a8;
const SOUND_ORIENTATION: u32 = 0x0046_8788;

/// `0x166cd1(eax slot, user, event)`, `ret 8`: the manager's event callback
/// of the first-person slots (`0x166d50` for slot 0, `0x166d62` for slot 1,
/// which are `ret 0xc` wrappers that drop the frame argument). `event` is
/// the event record the dispatcher builds ([`crate::animation_manager`]):
/// `+0` its kind (word), `+4` the sound id, `+0xc` its flags.
///
/// | Step | Guest |
/// |---|---|
/// | 1 | the block's address `[4e9bc8] + 0x20cc * user` is 0: return (the guest's `je` after the `add`) |
/// | 2 | the event's kind is not 1, or its sound id is `-1`: return |
/// | 3 | the user's camera mode `155760` ([`super::leaves::user_test`]) is not 0 and the event's flags have bit 3: return |
/// | 4 | the sound start `189060(state, -1, 1.0)` of the slot's weapon state, with the two vectors and the sound id in registers; its answer to `S+0x1008` and the slot's clip name (`S+0x84`, low half) to `S+0x100c` |
pub async fn event_callback(
    cx: &impl Host,
    below: u32,
    slot: u32,
    user: u32,
    event: u32,
) -> Result<(), EntryError> {
    let block = cx.read(|m| m.u32(BLOCK))?.wrapping_add(user.wrapping_mul(USER_SIZE));
    if block == 0 {
        return Ok(());
    }
    let (kind, sound) = cx.read(|m| -> Result<_, MemFault> {
        Ok((m.u16(event)?, m.u32(event.wrapping_add(4))?))
    })?;
    if kind != 1 || sound == NONE {
        return Ok(());
    }
    if cx.read(|m| super::leaves::user_test(m, user))? != 0
        && cx.read(|m| m.u8(event.wrapping_add(0xc)))? & 8 != 0
    {
        return Ok(());
    }
    let s = block.wrapping_add(0xc).wrapping_add(slot.wrapping_mul(SLOT_STRIDE));
    let (position, orientation, state) = cx.read(|m| -> Result<_, MemFault> {
        Ok((m.u32(SOUND_POSITION)?, m.u32(SOUND_ORIENTATION)?, m.u32(s.wrapping_add(4))?))
    })?;
    let one = 1.0f32.to_bits();
    let handle = cx
        .call(
            GuestCall::new(SOUND_START)
                .reserve(below)
                .eax(position)
                .ecx(orientation)
                .ebx(sound)
                .args([state, NONE, one]),
        )
        .await?
        .eax;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u32(s.wrapping_add(0x1008), handle)?;
        let clip = m.u16(s.wrapping_add(0x84))?;
        m.set_u16(s.wrapping_add(0x100c), clip)
    })?;
    Ok(())
}
