//! The callees of `players_before` that call further guest code, in Rust:
//! the prologue `14d2a0` (with `686e0`, `6ad40` and `69470`), the co-op
//! respawn walk `14cdd0`, the spectate marks `a9400` and `162d00`. Their
//! own callees that are other systems (the engine's virtual, the co-op
//! spawn checks, the spawn, the network message, the event post) stay
//! calls, made with the registers and stack words retail gives them.

use super::leaves::{entity_queue, falling, iterate, next_index, object_typed};
use super::{Locals, MACHINE_CLIENT, datum, next_valid, top_parent};
use crate::players_phases::{GLOBALS, PLAYERS, object_of};
use guest_layout::entry::{Cx, EntryError};
use guest_layout::memory::{GuestMemory, MemFault};

const ENGINE: u32 = 0x004e_6948;
const GAME: u32 = 0x004e_9ae8;
const ENGINE_TABLE: u32 = 0x0055_e4d0;
const DISPLAY: u32 = 0x0051_0c50;
/// `[0x4cf770]`: the session is a networked one.
const NETWORKED: u32 = 0x004c_f770;
/// The network globals `[0x4cf77c]`: `+8` the state, `+0xd` the local
/// machine's 6-byte id, `+0x40` the 15 machine slots.
const NETWORK: u32 = 0x004c_f77c;
/// `[0x4cf780]`: the session manager, its peers at `+0xc`.
const SESSION: u32 = 0x004c_f780;
/// `[0x4cef58]`: the message's channel word.
const CHANNEL: u32 = 0x004c_ef58;

/// The engine virtual `+0x18`, a player's machine came or went.
pub const PRESENCE_VIRTUAL: u32 = 0x18;
pub const COOP_BLOCKER: u32 = 0x000c_c170;
pub const COOP_AI_NEAR: u32 = 0x001c_a670;
pub const COOP_PLACE: u32 = 0x0014_e970;
pub const MESSAGE: u32 = 0x000b_5a70;
pub const EVENT_SEND: u32 = 0x000a_7c50;
pub const EVENT_QUEUE: u32 = 0x0019_eb30;
pub const PEER_FIND: u32 = 0x0005_f6f0;
pub const PEER_DROP: u32 = 0x0005_ade0;

fn six(m: &dyn GuestMemory, at: u32) -> Result<Vec<u8>, MemFault> {
    m.bytes(at, 6)
}

/// `6ad40` over `69470` (`edx` the network globals, `ebx` the id): the
/// first of the 15 machine slots `N+0x40` that is set, in state 2 or 4
/// (the mask `0x14` against `1 << +2`) and whose id `+0x14` is `id`'s.
pub fn find_machine(m: &dyn GuestMemory, n: u32, id: u32) -> Result<Option<u32>, MemFault> {
    let want = six(m, id)?;
    for i in 0..15u32 {
        let e = m.u32(n.wrapping_add(0x40 + 4 * i))?;
        if e == 0 || 0x14u32 & (1u32 << (m.u8(e.wrapping_add(2))? & 31)) == 0 {
            continue;
        }
        if six(m, e.wrapping_add(0x14))? == want {
            return Ok(Some(e));
        }
    }
    Ok(None)
}

/// `686e0` (`eax` the player's machine id `+0x14`): 1 off the network;
/// with the network down (`N+8` 0) 0; the local machine's id 1; another
/// machine's its byte `+0x78`, 0 when none has the id.
pub fn machine_present(m: &dyn GuestMemory, id: u32) -> Result<u8, MemFault> {
    if m.u8(NETWORKED)? == 0 {
        return Ok(1);
    }
    let n = m.u32(NETWORK)?;
    if m.u32(n.wrapping_add(8))? == 0 {
        return Ok(0);
    }
    // The local id's six bytes, copied to the stack, `repe cmpsw` by 3.
    if six(m, id)? == six(m, n.wrapping_add(0xd))? {
        return Ok(1);
    }
    match find_machine(m, n, id)? {
        Some(e) => m.u8(e.wrapping_add(0x78)),
        None => Ok(0),
    }
}

/// The engine `[0x55e4d0 + 4 * [[0x4e9ae8]+0xc14]]`, 0 for none.
fn engine_of(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let game = m.u32(GAME)?;
    m.u32(ENGINE_TABLE.wrapping_add(m.u32(game.wrapping_add(0xc14))?.wrapping_mul(4)))
}

/// `14d2a0`, the prologue: off a client's machine, each valid player not
/// leaving (`+2` bit 1) whose machine's presence (`686e0` on `+0x14`)
/// differs from `+2` bit 0 takes it there. Coming, the engine's virtual
/// `+0x18` hears of it (`ecx` the engine, the handle on the stack); either
/// way, with an engine the player's entity `[G+0x2c + 4 * (i16) index]`
/// queues the update `0x200` (`b58c0`).
pub(super) async fn prologue(cx: &Cx, l: &Locals) -> Result<(), EntryError> {
    if cx.read(|m| m.u8(m.u32(ENGINE)?.wrapping_add(0xc)))? == MACHINE_CLIENT {
        return Ok(());
    }
    let players = cx.read(|m| m.u32(PLAYERS))?;
    let mut from = 0i32;
    while let Some(i) = cx.read(|m| next_valid(m, players, from))? {
        from = i as i32 + 1;
        let (at, handle) = cx.read(|m| datum(m, players, i))?;
        if cx.read(|m| m.u8(at.wrapping_add(2)))? & 2 != 0 {
            continue;
        }
        let present = cx.read(|m| machine_present(m, at.wrapping_add(0x14)))?;
        let word = cx.read(|m| m.u16(at.wrapping_add(2)))?;
        if (word & 1) as u8 == present {
            continue;
        }
        if present != 0 {
            cx.write(|m| m.set_u16(at.wrapping_add(2), word | 1))?;
            let engine = cx.read(engine_of)?;
            if engine != 0 {
                let (vtable, game) =
                    cx.read(|m| -> Result<_, MemFault> { Ok((m.u32(engine)?, m.u32(GAME)?)) })?;
                let target = cx.read(|m| m.u32(vtable.wrapping_add(PRESENCE_VIRTUAL)))?;
                cx.call(
                    l.call(target)
                        .eax(game)
                        .ecx(engine)
                        .edx(vtable)
                        .args([handle]),
                )
                .await?;
            }
        } else {
            cx.write(|m| m.set_u16(at.wrapping_add(2), word & 0xfffe))?;
        }
        cx.write(|m| -> Result<(), MemFault> {
            if engine_of(m)? == 0 {
                return Ok(());
            }
            let game = m.u32(GAME)?;
            let entity = m.u32(
                game.wrapping_add((handle as u16 as i16 as i32 as u32).wrapping_mul(4))
                    .wrapping_add(0x2c),
            )?;
            if entity != u32::MAX {
                entity_queue(m, entity, 0x200)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// `14cdd0`, the co-op respawn walk, every tick. `G = [0x4e8c20]`, `D =
/// [0x510c50]`. The wait `G+0xa0` counts down unless `D+5` (paused); the
/// reason word `G+0x9c` starts at 0. With the respawn running (`G+0x9e`)
/// and `G+0x9f` clear the reason is 2 paused, 3 waiting, 8 with
/// `[E+0x1121]`, 4 when `cc170` finds a blocker, 5 when `1ca670` finds an
/// enemy near. With no reason every player's unit is looked at: a
/// biped that is falling (`e4050`) or a vehicle with `+0x34c` makes the
/// reason 6; any other keeps the unit and its position as the place. With a
/// place, each waiting player (`+2` bit 0 set, bit 1 clear, no unit)
/// spawns (`14f2e0`) and is put by the unit (`14e970`); one that fails
/// keeps the respawn running, else `G+0x9e` clears.
pub(super) async fn coop_walk(cx: &Cx, l: &Locals) -> Result<(), EntryError> {
    let c = l.coop;
    let (slot, place, it, failed) = (
        c.wrapping_add(4),
        c.wrapping_add(8),
        c.wrapping_add(0x14),
        c.wrapping_add(3),
    );
    let (g, running, open) = cx.write(|m| -> Result<_, MemFault> {
        let d = m.u32(DISPLAY)?;
        let g = m.u32(GLOBALS)?;
        let wait = m.u32(g.wrapping_add(0xa0))? as i32;
        m.set_u16(g.wrapping_add(0x9c), 0)?;
        let paused = d != 0 && m.u8(d.wrapping_add(5))? != 0;
        if wait > 0 && !paused {
            m.set_u32(g.wrapping_add(0xa0), (wait - 1) as u32)?;
        }
        Ok((
            g,
            m.u8(g.wrapping_add(0x9e))? != 0,
            if paused { Some(2u16) } else { None },
        ))
    })?;
    if !running {
        return Ok(());
    }
    let reason = if let Some(r) = open {
        r
    } else if cx.read(|m| m.u8(g.wrapping_add(0x9f)))? != 0 {
        0
    } else if cx.read(|m| m.u32(g.wrapping_add(0xa0)))? as i32 > 0 {
        3
    } else if cx.read(|m| m.u8(m.u32(ENGINE)?.wrapping_add(0x1121)))? != 0 {
        8
    } else if cx.call(l.call(COOP_BLOCKER).args([slot])).await?.eax & 0xff != 0 {
        4
    } else if cx.call(l.call(COOP_AI_NEAR)).await?.eax & 0xff != 0 {
        5
    } else {
        0
    };
    if reason != 0 {
        cx.write(|m| m.set_u16(g.wrapping_add(0x9c), reason))?;
    }
    if cx.read(|m| m.u16(g.wrapping_add(0x9c)))? != 0 {
        return Ok(());
    }
    let players = cx.read(|m| m.u32(PLAYERS))?;
    cx.write(|m| m.set_u32(slot, u32::MAX))?;
    let mut from = 0i32;
    loop {
        let found = cx.write(|m| -> Result<Option<bool>, MemFault> {
            let i = next_index(m, players, from)?;
            if i == -1 {
                return Ok(None);
            }
            from = i + 1;
            let (at, _) = datum(m, players, i as u32)?;
            if at == 0 {
                return Ok(None);
            }
            let unit = m.u32(at.wrapping_add(0x2c))?;
            if unit == u32::MAX {
                return Ok(Some(true));
            }
            let top = top_parent(m, unit)?;
            let blocked = if top == unit {
                object_typed(m, unit, 1)? != 0 && falling(m, unit)?
            } else {
                let v = object_typed(m, top, 2)?;
                v != 0 && m.u8(v.wrapping_add(0x34c))? != 0
            };
            if blocked {
                let g = m.u32(GLOBALS)?;
                m.set_u16(g.wrapping_add(0x9c), 6)?;
                return Ok(Some(true));
            }
            let unit = m.u32(at.wrapping_add(0x2c))?;
            m.set_u32(slot, unit)?;
            let o = object_of(m, unit)?;
            for k in 0..3 {
                let v = m.u32(o.wrapping_add(0x30 + 4 * k))?;
                m.set_u32(place.wrapping_add(4 * k), v)?;
            }
            Ok(Some(true))
        })?;
        if found.is_none() {
            break;
        }
    }
    if cx.read(|m| m.u32(slot))? == u32::MAX {
        return Ok(());
    }
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u8(failed, 0)?;
        m.set_u32(it.wrapping_add(4), players)?;
        m.set_u32(it.wrapping_add(0xc), u32::MAX)?;
        m.set_u32(it.wrapping_add(8), u32::MAX)
    })?;
    while cx.write(|m| iterate(m, it))? {
        let waiting = cx.read(|m| -> Result<bool, MemFault> {
            let p = m.u32(it)?;
            let w = m.u16(p.wrapping_add(2))?;
            Ok(w & 2 == 0 && w & 1 != 0 && m.u32(p.wrapping_add(0x2c))? == u32::MAX)
        })?;
        if !waiting {
            continue;
        }
        let handle = cx.read(|m| m.u32(it.wrapping_add(8)))?;
        let mut ok = cx
            .call(l.call(super::SPAWN_AT).ebx(handle).args([handle]))
            .await?
            .eax
            & 0xff
            != 0;
        if ok {
            let unit = cx.read(|m| m.u32(slot))?;
            ok = cx
                .call(l.call(COOP_PLACE).ebx(handle).esi(place).args([unit]))
                .await?
                .eax
                & 0xff
                != 0;
        }
        if !ok {
            cx.write(|m| m.set_u8(failed, 1))?;
        }
    }
    if cx.read(|m| m.u8(failed))? == 0 {
        cx.write(|m| -> Result<(), MemFault> {
            let g = m.u32(GLOBALS)?;
            m.set_u8(g.wrapping_add(0x9e), 0)
        })?;
    }
    Ok(())
}

/// `a9400` (`eax` the player, `ecx` the spectated player): a client's
/// machine sends message `0x19` with the 8-byte body `{spectated & 0xffff,
/// player & 0xffff}` (`b5a70`, `eax` -1, `ecx` the body).
pub(super) async fn client_mark(
    cx: &Cx,
    l: &Locals,
    handle: u32,
    found: u32,
) -> Result<(), EntryError> {
    let body = l.body;
    let channel = cx.write(|m| -> Result<u32, MemFault> {
        m.set_u32(body, found & 0xffff)?;
        m.set_u32(body.wrapping_add(4), handle & 0xffff)?;
        m.u32(CHANNEL)
    })?;
    cx.call(
        l.call(MESSAGE)
            .eax(u32::MAX)
            .ecx(body)
            .args([0x19, 0, 0, 8, body, channel]),
    )
    .await?;
    Ok(())
}

/// `162d00` (`eax` the spectated player): a live one (index under the
/// count, salt matching) gets the event `0x26` built on the stack: 0 at
/// `+0` and `+0x1c`, `0x26` at `+4`, -1 at `+8`, `+0xc` and `+0x10`, the
/// handle at `+0x14`, its team `(i8) +0xc0` at `+0x18`, -1 as a word at
/// `+0x20`. Off a client's machine `a7c50` (`edx`) and `19eb30` (`edi`)
/// post it. Then the session's peer with the player's machine id
/// (`5f6f0`, `ecx` the peers, the id on the stack) is dropped (`5ade0`,
/// `eax` the peers, `edx` the peer) unless none has it.
pub(super) async fn local_mark(cx: &Cx, l: &Locals, handle: u32) -> Result<(), EntryError> {
    if handle == u32::MAX {
        return Ok(());
    }
    let event = l.event;
    let live = cx.write(|m| -> Result<Option<u32>, MemFault> {
        let h = m.u32(PLAYERS)?;
        let index = handle & 0xffff;
        if index as i32 >= m.u32(h.wrapping_add(0x38))? as i32 {
            return Ok(None);
        }
        let data = m.u32(h.wrapping_add(0x44))?;
        let p = m
            .u32(h.wrapping_add(0x24))?
            .wrapping_mul(index)
            .wrapping_add(data);
        let salt = m.u16(p)?;
        if salt == 0 || salt as i16 as i32 != (handle as i32) >> 16 {
            return Ok(None);
        }
        let team = m.u8(index
            .wrapping_mul(0x21c)
            .wrapping_add(data)
            .wrapping_add(0xc0))? as i8 as i32 as u32;
        m.set_u32(event, 0)?;
        m.set_u32(event.wrapping_add(4), 0x26)?;
        for o in [8, 0xc, 0x10] {
            m.set_u32(event.wrapping_add(o), u32::MAX)?;
        }
        m.set_u32(event.wrapping_add(0x14), handle)?;
        m.set_u32(event.wrapping_add(0x18), team)?;
        m.set_u32(event.wrapping_add(0x1c), 0)?;
        m.set_u16(event.wrapping_add(0x20), 0xffff)?;
        Ok(Some(p))
    })?;
    let Some(p) = live else { return Ok(()) };
    if cx.read(|m| m.u8(m.u32(ENGINE)?.wrapping_add(0xc)))? != MACHINE_CLIENT {
        cx.call(l.call(EVENT_SEND).edx(event)).await?;
        cx.call(l.call(EVENT_QUEUE).edi(event)).await?;
    }
    let peers = cx.read(|m| m.u32(m.u32(SESSION)?.wrapping_add(0xc)))?;
    let peer = cx
        .call(
            l.call(PEER_FIND)
                .ecx(peers)
                .edi(peers)
                .args([p.wrapping_add(0x14)]),
        )
        .await?
        .eax;
    if peer != u32::MAX {
        cx.call(l.call(PEER_DROP).eax(peers).edx(peer).edi(peers))
            .await?;
    }
    Ok(())
}
