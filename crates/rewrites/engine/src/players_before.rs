//! Tick phase 1, `players_before` `0x0014d3a0`, in Rust (docs/engine/sim-rewrite-tick.md).
//! The control flow, the player scans, the spawn pick (the engine's linear
//! congruential generator), the respawn timer and the callees in
//! [`leaves`] and [`calls`] are Rust. The callees that stay guest calls
//! are [`GUEST_CALLS`]: the spawn gate `15dd40` and the seats `1505f0`,
//! `150790` (Rust bodies already), the spawn `14f2e0` (a hooked point),
//! and `14f0f0`, `15ed60`, `163b60`, `14f820` (lifted; the
//! players note lists what each still needs).
//!
//! The guest body (`0x14d3a0..0x14d8aa`, read from `h2 disasm`). `H` is the
//! players datum array `[0x4e8c24]` (count `+0x38`, valid bits `+0x48`,
//! size `+0x24`, data `+0x44`), `E` the engine globals `[0x4e6948]` (mode
//! `+8`, machine `+0xc`), `R` the record argument, `entry(i)` =
//! `R + 0xc + 0x5c * i`:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 0 | the prologue `14d2a0` ([`calls::prologue`]) | the engine virtual `+0x18` |
//! | 1 | each valid player with flags `+2` bit 0 set, bit 1 clear and no unit (`+0x2c` = -1): mode 2 (a client's machine `+0xc` = 4 or `15dd40` false): `14f0f0`; else the player joins the pick list. Mode 1 (not machine 4): flag `0x8` in `+2`: `14f2e0`; else `138820` and `1388a0` both true: `14cd80` | `15dd40`, `14f0f0`, `14f2e0`, `138820`, `1388a0`, `14cd80` |
//! | 2 | while the list has entries: pick `n > 1 ? (s >> 16) % n : 0` (`s = [[0x4e7408]] * 0x19660d + 0x3c6ef35f`, stored); `15dd40` true: `14f2e0`, `15ed60`; else flag `0x8`: `+0x164` = `fistp([E+0x1bc] * (i16) [[0x510c54]+2])`; the last entry takes the picked one's place | `15dd40`, `14f2e0`, `15ed60` |
//! | 3 | the co-op respawn walk `14cdd0` ([`calls::coop_walk`]) | `cc170`, `1ca670`, `14f2e0`, `14e970` |
//! | 4 | each player with a unit (`+0x2c`, else `+0x30`): the topmost parent's `(i16) +0x2c` goes to `player+0x2a` unless -1 | |
//! | 5 | each player whose bit is set in `R+8` and whose `entry` `14d0a0` accepts: a unit with object flag `+0x134` bit 0 (or `[0x4e8c20]+6` set, which only checks `+0x12c`) takes the unit path, otherwise the no-unit path | see below |
//!
//! Step 5, unit path: `[entry+0x1d]` bit 0 with `[[0x510c50]+6]` and the
//! (`+0x22` clear or `163b60` false) pair clears `[0x547f73]`, `[0x547f70]`
//! and sets `[0x547f72]`. With `[[0x4e8c20]+6]` clear the entry (`0x5c`
//! bytes) is copied to a local, `14d040` rebuilds it when `[[4e8c20]+7]`
//! is set and the player's `+0x28` is not -1, and `14f6f0`, `1e6b00`,
//! `14f820`, `1505f0` take it; with it set, `[object+0x12c]` -1: `150790`.
//! No-unit path (player `+0x28` not -1): `162c50`, `2259f0` and the entry's
//! `+0x1c` bit 1 decide whether `+2` bit 9 is set (`2259a0`, then `a9400`
//! on a client's machine or `162d00`) or bit 10 is.
//!
//! `138820`, `1388a0`, `14cd80`, `14d0a0`, `14d040`, `14f6f0`, `1e6b00`,
//! `162c50`, `2259f0` and `2259a0` are [`leaves`]; `a9400` and `162d00` are
//! [`calls::client_mark`] and [`calls::local_mark`].
//!
//! The guest frame is `0x7c` bytes, four saved registers and the two
//! return words; the locals (the pointer slot `[esp+0x14]`, the `0x5c`
//! byte entry copy, the callees' frames: the co-op walk's place and
//! iterator, the event, the message body) live in guest memory under it,
//! where the guest keeps its own.

mod calls;
pub mod leaves;

use crate::players_phases::{GLOBALS, PLAYER_SIZE, PLAYERS, object_of};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0014_d3a0;
const ENGINE: u32 = 0x004e_6948;
const RNG: u32 = 0x004e_7408;
const CONFIG: u32 = 0x0051_0c54;
const DISPLAY: u32 = 0x0051_0c50;
const FLAGS: u32 = 0x0054_7f70;

pub const SPAWN_OK: u32 = 0x0015_dd40;
pub const RESPAWN_A: u32 = 0x0014_f0f0;
pub const SPAWN_AT: u32 = 0x0014_f2e0;
pub const SPAWN_DONE: u32 = 0x0015_ed60;
pub const DISPLAY_TEST: u32 = 0x0016_3b60;
pub const REPLY_C: u32 = 0x0014_f820;
pub const REPLY_D: u32 = 0x0015_05f0;
pub const NO_BODY: u32 = 0x0015_0790;
pub use calls::{
    COOP_AI_NEAR, COOP_BLOCKER, COOP_PLACE, EVENT_QUEUE, EVENT_SEND, MESSAGE, PEER_DROP, PEER_FIND,
    PRESENCE_VIRTUAL,
};
/// Every function the phase and its Rust callees call as a guest call
/// (the engine's virtual `+0x18` aside: its target is read from the
/// engine).
pub const GUEST_CALLS: &[u32] = &[
    SPAWN_OK,
    RESPAWN_A,
    SPAWN_AT,
    SPAWN_DONE,
    DISPLAY_TEST,
    REPLY_C,
    REPLY_D,
    NO_BODY,
    COOP_BLOCKER,
    COOP_AI_NEAR,
    COOP_PLACE,
    MESSAGE,
    EVENT_SEND,
    EVENT_QUEUE,
    PEER_FIND,
    PEER_DROP,
];

/// The guest's frame under the argument: `sub esp, 0x7c`, four pushes, the
/// return address and the argument.
const FRAME: u32 = 0x7c + 16 + 8;
/// The locals' room under the frame: the pointer slot `+0`, the entry copy
/// `+0x10`, the co-op walk's frame `+0x70` (`0x24` bytes), the event
/// `+0xa0` (`0x24`), the message body `+0xd0` (8).
const LOCALS: u32 = 0x100;
const ENTRY_SIZE: u32 = 0x5c;
const ENTRY_BASE: u32 = 0xc;
/// The LCG's multiplier and increment.
const LCG_MUL: u32 = 0x0019_660d;
const LCG_ADD: u32 = 0x3c6e_f35f;
/// `[E+0xc]` of a client's machine.
pub const MACHINE_CLIENT: u8 = 4;

/// The player datum array's next valid index at or after `from`, as the
/// guest's bit scan finds it. `None` past the count.
pub fn next_valid(m: &dyn GuestMemory, array: u32, from: i32) -> Result<Option<u32>, MemFault> {
    if from < 0 {
        return Ok(None);
    }
    let count = m.u32(array.wrapping_add(0x38))? as i32;
    let bits = m.u32(array.wrapping_add(0x48))?;
    let mut i = from;
    while i < count {
        if m.u32(bits.wrapping_add(4 * (i >> 5) as u32))? & (1u32 << (i & 31)) != 0 {
            return Ok(Some(i as u32));
        }
        i += 1;
    }
    Ok(None)
}

/// The player datum at `index` and its handle (the datum's salt in the high
/// word).
pub fn datum(m: &dyn GuestMemory, array: u32, index: u32) -> Result<(u32, u32), MemFault> {
    let data = m.u32(array.wrapping_add(0x44))?;
    let size = m.u32(array.wrapping_add(0x24))?;
    let at = data.wrapping_add(size.wrapping_mul(index));
    let salt = m.u16(at)? as i16 as i32 as u32;
    Ok((at, (salt << 16) | index))
}

/// The x87 control word the tick runs under: `sim_tick` calls
/// `_controlfp(0x9001f, 0xfffff)` (`3212d6`) before the phases, which
/// masks every exception and rounds to nearest (rounding control 0).
pub const TICK_CONTROL: u16 = 0x027f;

/// `fld dword; fistp dword` under the x87 control word `control`: the
/// `f32` widens exactly, the rounding control (bits 10 and 11) rounds it,
/// and a NaN or a result out of `i32` range stores the integer indefinite
/// `0x80000000` (the invalid exception is masked).
pub fn fistp_rc(v: f32, control: u16) -> i32 {
    let r = match (control >> 10) & 3 {
        0 => v.round_ties_even(),
        1 => v.floor(),
        2 => v.ceil(),
        _ => v.trunc(),
    };
    if r >= -2147483648.0 && r < 2147483648.0 {
        r as i32
    } else {
        i32::MIN
    }
}

/// `fistp dword` under the tick's control word ([`TICK_CONTROL`]).
pub fn fistp(v: f32) -> i32 {
    fistp_rc(v, TICK_CONTROL)
}

/// The respawn timer: `[E+0x1bc]` and the tick rate `(i16) [[0x510c54]+2]`
/// as the guest's `cvtsi2ss`/`mulss`/`fistp`.
pub fn respawn_timer(delay: i32, rate: i16) -> i32 {
    fistp(delay as f32 * rate as f32)
}

/// The generator's next state and the pick it gives for `n` candidates
/// (`(s >> 16) % n` for more than one).
pub fn pick(state: u32, n: u32) -> (u32, u32) {
    let next = state.wrapping_mul(LCG_MUL).wrapping_add(LCG_ADD);
    (next, if n > 1 { (next >> 16) % n } else { 0 })
}

/// The topmost parent of an object handle (follows `+0x14` while it is not
/// -1).
pub fn top_parent(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let (mut at, mut up) = (handle, m.u32(object_of(m, handle)?.wrapping_add(0x14))?);
    while up != u32::MAX {
        at = up;
        up = m.u32(object_of(m, at)?.wrapping_add(0x14))?;
    }
    Ok(at)
}

/// Where the phase keeps its callees' frames, and the stack its guest
/// calls keep below the phase's.
struct Locals {
    /// The co-op walk's `0x24`-byte frame: the failed byte `+3`, the unit
    /// slot `+4`, the place `+8`, the iterator `+0x14`.
    coop: u32,
    /// `162d00`'s event, `0x24` bytes.
    event: u32,
    /// `a9400`'s message body, 8 bytes.
    body: u32,
    below: u32,
}

impl Locals {
    fn call(&self, target: u32) -> GuestCall {
        GuestCall::new(target).reserve(self.below)
    }
}

/// The phase. `reserve` is the stack the driver keeps below its entry and
/// `record` the tick record.
pub async fn run(cx: &Cx, reserve: u32, record: u32) -> Result<(), EntryError> {
    let scratch = cx
        .entry()
        .esp
        .wrapping_sub(reserve)
        .wrapping_sub(FRAME)
        .wrapping_sub(LOCALS);
    let l = Locals {
        coop: scratch.wrapping_add(0x70),
        event: scratch.wrapping_add(0xa0),
        body: scratch.wrapping_add(0xd0),
        below: reserve.wrapping_add(FRAME).wrapping_add(LOCALS),
    };
    let (slot, local) = (scratch, scratch.wrapping_add(0x10));
    let call = |target: u32| l.call(target);
    let flag =
        |c: &Cx, a: u32, bit: u8| -> Result<bool, MemFault> { c.read(|m| Ok(m.u8(a)? & bit != 0)) };
    calls::prologue(cx, &l).await?;
    let players = cx.read(|m| m.u32(PLAYERS))?;
    // Step 1: scan the players.
    let mut list: Vec<u32> = Vec::new();
    let mut from = 0i32;
    while let Some(i) = cx.read(|m| next_valid(m, players, from))? {
        from = i as i32 + 1;
        let (at, handle) = cx.read(|m| datum(m, players, i))?;
        let word = cx.read(|m| m.u16(at.wrapping_add(2)))?;
        if word & 2 != 0 || word & 1 == 0 || cx.read(|m| m.u32(at.wrapping_add(0x2c)))? != u32::MAX
        {
            continue;
        }
        let (mode, machine) = cx.read(|m| -> Result<_, MemFault> {
            let e = m.u32(ENGINE)?;
            Ok((m.u32(e.wrapping_add(8))?, m.u8(e.wrapping_add(0xc))?))
        })?;
        if mode == 2 {
            let ok = machine != MACHINE_CLIENT
                && cx.call(call(SPAWN_OK).eax(handle)).await?.eax & 0xff != 0;
            if ok {
                list.push(handle);
            } else {
                cx.call(call(RESPAWN_A).eax(handle)).await?;
            }
        } else if mode == 1 && machine != MACHINE_CLIENT {
            if word & 8 != 0 {
                cx.call(call(SPAWN_AT).args([handle])).await?;
            } else if cx.read(leaves::coop_game)? && cx.read(leaves::coop_respawns)? {
                cx.write(leaves::coop_start)?;
            }
        }
    }
    // Step 2: the random pick.
    while !list.is_empty() {
        let n = list.len() as u32;
        let chosen = if n > 1 {
            cx.write(|m| -> Result<u32, MemFault> {
                let at = m.u32(RNG)?;
                let (next, p) = pick(m.u32(at)?, n);
                m.set_u32(at, next)?;
                Ok(p)
            })?
        } else {
            0
        } as usize;
        let handle = list[chosen];
        if cx.call(call(SPAWN_OK).eax(handle)).await?.eax & 0xff != 0 {
            cx.call(call(SPAWN_AT).args([handle])).await?;
            cx.call(call(SPAWN_DONE)).await?;
        } else {
            cx.write(|m| -> Result<(), MemFault> {
                let players = m.u32(PLAYERS)?;
                let at = m
                    .u32(players.wrapping_add(0x44))?
                    .wrapping_add((handle & 0xffff).wrapping_mul(PLAYER_SIZE));
                if m.u8(at.wrapping_add(2))? & 8 != 0 {
                    let rate = m.u16(m.u32(CONFIG)?.wrapping_add(2))? as i16;
                    let delay = m.u32(m.u32(ENGINE)?.wrapping_add(0x1bc))? as i32;
                    m.set_u32(at.wrapping_add(0x164), respawn_timer(delay, rate) as u32)?;
                }
                Ok(())
            })?;
        }
        let last = list.len() - 1;
        list[chosen] = list[last];
        list.pop();
    }
    // Step 3.
    calls::coop_walk(cx, &l).await?;
    let players = cx.read(|m| m.u32(PLAYERS))?;
    // Step 4: a player takes its unit's topmost parent's team.
    let mut from = 0i32;
    while let Some(i) = cx.read(|m| next_valid(m, players, from))? {
        from = i as i32 + 1;
        cx.write(|m| -> Result<(), MemFault> {
            let (at, _) = datum(m, players, i)?;
            if at == 0 {
                return Ok(());
            }
            let mut unit = m.u32(at.wrapping_add(0x2c))?;
            if unit == u32::MAX {
                unit = m.u32(at.wrapping_add(0x30))?;
                if unit == u32::MAX {
                    return Ok(());
                }
            }
            let top = top_parent(m, unit)?;
            let v = m.u16(object_of(m, top)?.wrapping_add(0x2c))?;
            if v != 0xffff {
                m.set_u16(at.wrapping_add(0x2a), v)?;
            }
            Ok(())
        })?;
    }
    // Step 5: the record's per-player entries.
    let mut from = 0i32;
    while let Some(i) = cx.read(|m| next_valid(m, players, from))? {
        from = i as i32 + 1;
        let (at, handle) = cx.read(|m| datum(m, players, i))?;
        let mask = cx.read(|m| m.u32(record.wrapping_add(8)))?;
        if mask & (1u32 << (i & 31)) == 0 {
            continue;
        }
        let entry = record
            .wrapping_add(ENTRY_BASE)
            .wrapping_add(ENTRY_SIZE.wrapping_mul(i));
        if !cx.read(|m| leaves::entry_ok(m, entry))? {
            continue;
        }
        let unit = cx.read(|m| m.u32(at.wrapping_add(0x2c)))?;
        let object = if unit == u32::MAX {
            None
        } else {
            Some(cx.read(|m| object_of(m, unit))?)
        };
        let has_body = match object {
            Some(o) => flag(cx, o.wrapping_add(0x134), 1)?,
            None => false,
        };
        if let (true, Some(object)) = (has_body, object) {
            if flag(cx, entry.wrapping_add(0x1d), 1)? {
                let (shown, held) = cx.read(|m| -> Result<_, MemFault> {
                    let d = m.u32(DISPLAY)?;
                    Ok((m.u8(d.wrapping_add(6))?, m.u8(d.wrapping_add(0x22))?))
                })?;
                if shown != 0 {
                    let on = if held != 0 {
                        cx.call(call(DISPLAY_TEST)).await?.eax & 0xff == 0
                    } else {
                        true
                    };
                    if on {
                        cx.write(|m| -> Result<(), MemFault> {
                            m.set_u8(FLAGS + 3, 0)?;
                            m.set_u8(FLAGS, 0)?;
                            m.set_u8(FLAGS + 2, 1)
                        })?;
                    }
                }
            }
            let g = cx.read(|m| m.u32(GLOBALS))?;
            if cx.read(|m| m.u8(g.wrapping_add(6)))? != 0 {
                if cx.read(|m| m.u32(object.wrapping_add(0x12c)))? == u32::MAX {
                    cx.call(call(NO_BODY).edi(unit)).await?;
                }
                continue;
            }
            cx.write(|m| -> Result<(), MemFault> {
                for w in 0..0x17 {
                    let v = m.u32(entry.wrapping_add(4 * w))?;
                    m.set_u32(local.wrapping_add(4 * w), v)?;
                }
                Ok(())
            })?;
            if cx.read(|m| m.u8(g.wrapping_add(7)))? != 0
                && cx.read(|m| -> Result<_, MemFault> {
                    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
                    m.u16(
                        data.wrapping_add(i.wrapping_mul(PLAYER_SIZE))
                            .wrapping_add(0x28),
                    )
                })? != 0xffff
            {
                cx.write(|m| leaves::neutral_entry(m, local))?;
            }
            // `14f6f0`, then `mov edx, ecx; push edx`: it returns the entry in `ecx`.
            cx.write(|m| leaves::entry_flags(m, handle, local))?;
            cx.write(|m| leaves::user_entry(m, handle, local))?;
            cx.call(call(REPLY_C).args([handle, unit, local])).await?;
            cx.call(call(REPLY_D).eax(handle).args([unit, local]))
                .await?;
        } else {
            if cx.read(|m| m.u16(at.wrapping_add(0x28)))? == 0xffff {
                continue;
            }
            if !cx.write(|m| leaves::spectate(m, handle, slot))? {
                continue;
            }
            if !cx.read(|m| leaves::may_mark(m, handle))? {
                continue;
            }
            let word = cx.read(|m| m.u16(at.wrapping_add(2)))?;
            if flag(cx, entry.wrapping_add(0x1c), 2)? {
                if word & 0x200 == 0 && word & 0x400 != 0 {
                    cx.write(|m| m.set_u16(at.wrapping_add(2), word | 0x200))?;
                    cx.write(|m| leaves::mark(m, handle))?;
                    let found = cx.read(|m| m.u32(slot))?;
                    let machine = cx.read(|m| m.u8(m.u32(ENGINE)?.wrapping_add(0xc)))?;
                    if machine == MACHINE_CLIENT {
                        calls::client_mark(cx, &l, handle, found).await?;
                    } else {
                        calls::local_mark(cx, &l, found).await?;
                    }
                }
                cx.write(|m| -> Result<(), MemFault> {
                    let b = m.u8(at.wrapping_add(3))?;
                    m.set_u8(at.wrapping_add(3), b & 0xfb)
                })?;
            } else {
                cx.write(|m| m.set_u16(at.wrapping_add(2), (word & 0xfdff) | 0x400))?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
