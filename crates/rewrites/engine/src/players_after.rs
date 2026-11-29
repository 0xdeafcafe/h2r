//! Tick phase 18, `players_after` `0x0014d8b0`, in Rust (docs/engine/sim-rewrite-tick.md).
//! The scan over the players datum array and every field it keeps are here,
//! and so are its callees, each in Rust down to the systems other lanes own:
//!
//! | Callee | Where it runs |
//! |---|---|
//! | `176780` the effect on the unit | [`effect`]; the effect creation `175fa0` is a guest call |
//! | `cc460` the hold test | [`held`]; the shape type `1d0c00` and the collision query `168f40` are guest calls |
//! | `b7360` the object wake | Rust (`sim_objects::wake`), through the guest call |
//! | `a7c50`, `19eb30` the event | Rust (`sim_seats::event`), through the guest call |
//! | `d6660`, `d66d0` the damage data and owner | [`leaves`] |
//! | `d7b80` the damage system | guest |
//! | `153cd0`, `153bd0` (`154d70`, `155240`) the fades | [`leaves`] |
//! | `b58c0` the entity flags | [`leaves`] |
//! | `1521d0` (`d0e00`) the player timers | [`leaves`] |
//! | `11c470` (`11c380`, `1420f0`, `142a60`, `16da90`) the volume test | [`volumes`] |
//! | `12b850` (`24cdaf`) the BSP switch | [`volumes`]; a campaign's message string `1a0180` and HUD message `24cbee` are guest calls |
//! | `1508e0` the pickup scan | Rust (`sim_seats::player_objects`), through the guest call |
//! | `1e6bd0` the training prompts | guest |
//!
//! [`GUEST_CALLS`] lists every call the phase still makes.
//!
//! The guest body (`0x14d8b0..0x14ddb6`, read from `h2 disasm`, checked
//! against the lifted C `h2fn_0014d8b0`). It takes no argument and ends in a
//! plain `ret`. `H` is the players datum array `[0x4e8c24]`, `P` a valid
//! player's datum (`+2` and `+3` flag bytes, `+0x28` slot, `+0x2c` unit),
//! `h` its handle (the datum's salt in the high word, the index below):
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | `P+3` bit 5: a unit that is not 0 and the session's `+0x134`->`+0xb4` not -1 call `176780`; the bit clears | `176780` |
//! | 2 | no unit or a client's machine (`[E+0xc]` = 4): `P+0x3e` = 0. Else the byte counts up (to `0xfe`) while `cc460(unit)` holds, checked when `([[0x510c54]+8] + index) & 0xf` is 0 or the byte is not 0, and a count above `fistp(i16 [[0x510c54]+2] * 0.5)` sets object flag `+0x10a` bit 5 | `cc460`, `b7360` |
//! | 3 | `P+2` bit 2 and a unit: `P+0x16c` counts up; `x = [[0x510c54]+4] * count`. Under 3.0 (or NaN): `153bd0(i16 P+0x28, x / 3)`. Else, unless the unit's `+0x10a` bit 5 is set: off a client's machine, an event record (`a7c50`, `19eb30`) and the unit's reply build (`d6660`, `d66d0`, `d7b80`); then `153cd0(h)`. A client's machine clears `P+2` bit 2 afterwards | `153bd0`, `a7c50`, `19eb30`, `d6660`, `d66d0`, `d7b80`, `153cd0` |
//! | 3b | no bit 2 or no unit: `P+0x16c` counts down; at 0, `b58c0(player's slot, 8)` when the engine table `[0x55e4d0 + 4 * [S+0xc14]]` is set, and the player's `0x88`-byte record at `[0x502120] + 0x88 * i16 P+0x28` has `+0x80` and `+0x84` cleared | `b58c0` |
//! | 4 | `P+0x3f` and `P+0x40` (signed bytes) count down to 0 | |
//! | 5 | off a client's machine: `P+0x180` (signed word) counts down; at 0, `P+3` bit 3 clears and `b58c0(slot, 0x100)` | `b58c0` |
//! | 6 | a unit: `1521d0(h)`; unless its topmost parent's `+4` bit 18 is set, each record of `[0x4e0350]` (`+0x130` count, `+0x134` array, `0xe` bytes each) whose word `+2` is `[0x4686c4]`: `11c470(i16 +0, unit+0x30)` true sets `[G+0xa4]` = record index, `[G+0xa6]` = 0, `[G+0xa8]` = h, and `12b850(+4)` | `1521d0`, `11c470`, `12b850` |
//! | 7 | every valid player: `1508e0(h)`; a slot not -1: `1e6bd0(h)` | `1508e0`, `1e6bd0` |
//! | 8 | after the scan, `G = [0x4e8c20]`: `[G+0xa8]` not -1 counts `[G+0xa6]` up; past 12 it clears to -1 and 0 | |
//!
//! The struct under steps 3's reply is the guest's frame: `d6660` clears and
//! fills its `0x88` bytes (the argument is `[[session+0x144]+0x28]`), the
//! caller sets `+4` bit 2 and `+0x84` = `0x29`, `d66d0` writes `+8..+0x12`
//! and `d7b80` takes it by pointer with the unit and three -1s. `d6660` and
//! `d66d0` are `ret 4` and `ret 8`, so the reads of `+4` and the writes
//! after them are the struct's own bytes, not stack arguments.
//! The event record `a7c50` and `19eb30` take (`edx`, `edi`) is `0x24`
//! bytes: type `0x2e` at `+4`, -1 at `+8`, `+0xc`, `+0x10` and `+0x18`, `h` at
//! `+0x14`, 0 at `+0` and `+0x1c`, -1 as a word at `+0x20`.
//!
//! The guest frame is `0xc8` bytes, four saved registers and the return
//! word; the two structs, and the frames of the Rust callees (the fade's,
//! the volume matrix, the hold query's vector, the effect record and the
//! switch message's string), live in guest memory under it.

use crate::players_before::{datum, fistp, next_valid, top_parent};
use crate::players_phases::{GLOBALS, PLAYER_SIZE, PLAYERS, object_of};
use guest_layout::entry::{Cx, EntryError, GuestCall};
use guest_layout::memory::MemFault;

/// The phase's guest entry.
pub const ENTRY: u32 = 0x0014_d8b0;
const ENGINE: u32 = 0x004e_6948;
const SESSION: u32 = 0x004e_034c;
const CONFIG: u32 = 0x0051_0c54;
const GAME: u32 = 0x004e_9ae8;
const ENGINE_TABLE: u32 = 0x0055_e4d0;
const SLOT_RECORDS: u32 = 0x0050_2120;
const RECORDS: u32 = 0x004e_0350;
const RECORD_KIND: u32 = 0x0046_86c4;

pub mod effect;
pub mod held;
pub mod leaves;
pub mod volumes;

/// The object wake: Rust (`sim_objects::wake`).
pub const FLAG_UNIT: u32 = 0x000b_7360;
/// The event's send and show: Rust (`sim_seats::event`).
pub const EVENT_SEND: u32 = 0x000a_7c50;
pub const EVENT_QUEUE: u32 = 0x0019_eb30;
/// The damage system's entry, `d7b80`: still guest.
pub const REPLY_SEND: u32 = 0x000d_7b80;
/// The pickup scan: Rust (`sim_seats::player_objects`).
pub const STEP: u32 = 0x0015_08e0;
/// The training prompts, `1e6bd0`: still guest.
pub const SLOT_STEP: u32 = 0x001e_6bd0;
/// Every function the phase and its Rust callees call as a guest call.
/// `FLAG_UNIT`, `EVENT_SEND`, `EVENT_QUEUE` and `STEP` land on Rust bodies.
pub const GUEST_CALLS: &[u32] = &[
    effect::CREATE,
    held::SHAPE_TYPE,
    held::QUERY,
    FLAG_UNIT,
    EVENT_SEND,
    EVENT_QUEUE,
    REPLY_SEND,
    volumes::STRING,
    volumes::MESSAGE,
    STEP,
    SLOT_STEP,
];

/// The guest's frame under the return address: `sub esp, 0xc8`, four
/// pushes and the return word.
const FRAME: u32 = 0xc8 + 16 + 4;
/// The structs' room under the frame: the guest frames of the phase and
/// its Rust callees.
const LOCALS: u32 = 0x400;
const REPLY_AT: u32 = 0x40;
const FADE_AT: u32 = 0xd0;
const MATRIX_AT: u32 = 0x110;
const HELD_AT: u32 = 0x148;
const EFFECT_AT: u32 = 0x158;
const TEXT_AT: u32 = 0x200;
/// `[E+0xc]` of a client's machine.
const CLIENT: u8 = 4;
/// `0.5`, `3.0` and `1/3` at `0x45dbbc`, `0x45dbd4` and `0x45dc64`.
const HALF: f32 = 0.5;
const THREE: f32 = 3.0;
const THIRD: f32 = 1.0 / 3.0;
const NONE: u32 = u32::MAX;

/// The count `P+0x3e` takes: up by one to `0xfe` while the hold test passes
/// (tested when the tick and index have no low bits set, or it is running).
pub fn held_count(tick: i32, index: u16, count: u8, holds: impl FnOnce() -> bool) -> u8 {
    let due = tick.wrapping_add(index as i16 as i32) & 0xf == 0;
    if (due || count != 0) && holds() {
        (count as u32 + 1).min(0xfe) as u8
    } else {
        0
    }
}

/// The count above which the unit's flag is set: `fistp(rate * 0.5)`.
pub fn held_limit(rate: i16) -> i32 {
    fistp(rate as f32 * HALF)
}

/// `x = rate * count` (`mulss` of the float by the integer as a float).
pub fn progress(rate: f32, count: i32) -> f32 {
    rate * count as f32
}

/// A signed byte's count down towards 0.
pub fn count_down(b: u8) -> u8 {
    if (b as i8) > 0 { b - 1 } else { b }
}

/// The phase. `reserve` is the stack the driver keeps below its entry.
pub async fn run(cx: &Cx, reserve: u32) -> Result<(), EntryError> {
    let scratch = cx
        .entry()
        .esp
        .wrapping_sub(reserve)
        .wrapping_sub(FRAME)
        .wrapping_sub(LOCALS);
    let below = reserve.wrapping_add(FRAME).wrapping_add(LOCALS);
    let locals = Locals {
        event: scratch,
        reply: scratch.wrapping_add(REPLY_AT),
        fade: scratch.wrapping_add(FADE_AT),
        matrix: scratch.wrapping_add(MATRIX_AT),
        held: scratch.wrapping_add(HELD_AT),
        effect: scratch.wrapping_add(EFFECT_AT),
        text: scratch.wrapping_add(TEXT_AT),
        below,
    };
    let players = cx.read(|m| m.u32(PLAYERS))?;
    let mut from = 0i32;
    while let Some(i) = cx.read(|m| next_valid(m, players, from))? {
        from = i as i32 + 1;
        let (at, handle) = cx.read(|m| datum(m, players, i))?;
        player(cx, &locals, at, handle, i).await?;
    }
    // Step 8: the pending record's age.
    cx.write(|m| -> Result<(), MemFault> {
        let g = m.u32(GLOBALS)?;
        if m.u32(g.wrapping_add(0xa8))? != NONE {
            let age = m.u16(g.wrapping_add(0xa6))?.wrapping_add(1);
            m.set_u16(g.wrapping_add(0xa6), age)?;
            if (age as i16) > 0xc {
                m.set_u32(g.wrapping_add(0xa8), NONE)?;
                m.set_u16(g.wrapping_add(0xa6), 0)?;
            }
        }
        Ok(())
    })?;
    Ok(())
}

struct Locals {
    /// The event record, `0x24` bytes.
    event: u32,
    /// The reply struct, `0x88` bytes.
    reply: u32,
    /// `153bd0`'s frame, `0x3c` bytes.
    fade: u32,
    /// `11c470`'s matrix, `0x34` bytes.
    matrix: u32,
    /// `cc460`'s query vector, 12 bytes.
    held: u32,
    /// `176780`'s record, `0xa4` bytes.
    effect: u32,
    /// `12b850`'s string, `0x200` bytes.
    text: u32,
    /// The stack the calls keep below the body's.
    below: u32,
}

impl Locals {
    fn call(&self, target: u32) -> GuestCall {
        GuestCall::new(target).reserve(self.below)
    }
}

async fn player(cx: &Cx, l: &Locals, at: u32, handle: u32, index: u32) -> Result<(), EntryError> {
    let r8 = |a: u32| cx.read(|m| m.u8(at.wrapping_add(a)));
    let r32 = |a: u32| cx.read(|m| m.u32(at.wrapping_add(a)));
    let machine =
        || cx.read(|m| -> Result<u8, MemFault> { m.u8(m.u32(ENGINE)?.wrapping_add(0xc)) });
    // Step 1.
    if r8(3)? & 0x20 != 0 {
        let (unit, control) = cx.read(|m| -> Result<_, MemFault> {
            let s = m.u32(SESSION)?;
            let c = m.u32(m.u32(s.wrapping_add(0x134))?.wrapping_add(0xb4))?;
            Ok((m.u32(at.wrapping_add(0x2c))?, c))
        })?;
        if unit != 0 && control != NONE {
            let e = effect::Effect {
                object: unit,
                at: 0,
                scale: 0,
                args: [control, 0, 0, 0],
            };
            effect::run(cx, e, l.effect, |t| l.call(t)).await?;
        }
        cx.write(|m| m.set_u8(at.wrapping_add(3), m.u8(at.wrapping_add(3))? & 0xdf))?;
    }
    // Step 2.
    let unit = r32(0x2c)?;
    if unit == NONE || machine()? == CLIENT {
        cx.write(|m| m.set_u8(at.wrapping_add(0x3e), 0))?;
    } else {
        let tick = cx.read(|m| m.u32(m.u32(CONFIG)?.wrapping_add(8)))? as i32;
        let count = r8(0x3e)?;
        let due = tick.wrapping_add(index as i16 as i32) & 0xf == 0;
        let held = if due || count != 0 {
            held::run(cx, unit, l.held, |t| l.call(t)).await?
        } else {
            false
        };
        let next = held_count(tick, index as u16, count, || held);
        let rate = cx.read(|m| m.u16(m.u32(CONFIG)?.wrapping_add(2)))? as i16;
        cx.write(|m| m.set_u8(at.wrapping_add(0x3e), next))?;
        if next as i32 > held_limit(rate) {
            let unit = r32(0x2c)?;
            if unit != NONE {
                let object = cx.read(|m| object_of(m, unit))?;
                let flags = object.wrapping_add(0x10a);
                cx.write(|m| m.set_u8(flags, m.u8(flags)? | 0x20))?;
                cx.call(l.call(FLAG_UNIT).eax(unit).ecx(flags)).await?;
            }
        }
    }
    // Steps 3 and 3b.
    let unit = r32(0x2c)?;
    if r8(2)? & 4 != 0 && unit != NONE {
        let count = (r32(0x16c)? as i32).wrapping_add(1);
        cx.write(|m| m.set_u32(at.wrapping_add(0x16c), count as u32))?;
        let rate = f32::from_bits(cx.read(|m| m.u32(m.u32(CONFIG)?.wrapping_add(4)))?);
        let x = progress(rate, count);
        if x >= THREE {
            let object = cx.read(|m| object_of(m, unit))?;
            if cx.read(|m| m.u8(object.wrapping_add(0x10a)))? >> 5 & 1 == 0 {
                if machine()? != CLIENT {
                    reply(cx, l, at, handle).await?;
                }
                cx.write(|m| leaves::fade_clear(m, handle))?;
            }
        } else {
            let slot = cx.read(|m| m.u16(at.wrapping_add(0x28)))? as i16 as i32 as u32;
            cx.write(|m| leaves::fade(m, slot, x * THIRD, l.fade))?;
        }
        if machine()? != CLIENT {
            cx.write(|m| m.set_u8(at.wrapping_add(2), m.u8(at.wrapping_add(2))? & 0xfb))?;
        }
    } else {
        let left = r32(0x16c)? as i32;
        if left > 0 {
            cx.write(|m| m.set_u32(at.wrapping_add(0x16c), (left - 1) as u32))?;
            if left == 1 {
                sound(cx, index, 8)?;
                cx.write(|m| -> Result<(), MemFault> {
                    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
                    let own = data.wrapping_add((handle & 0xffff).wrapping_mul(PLAYER_SIZE));
                    let slot = m.u16(own.wrapping_add(0x28))? as i16 as i32;
                    if slot != -1 {
                        let record = m
                            .u32(SLOT_RECORDS)?
                            .wrapping_add((slot as u32).wrapping_mul(0x88));
                        m.set_u32(record.wrapping_add(0x80), 0)?;
                        m.set_u32(record.wrapping_add(0x84), 0)?;
                    }
                    Ok(())
                })?;
            }
        }
    }
    // Steps 4 and 5.
    for off in [0x3f, 0x40] {
        let b = r8(off)?;
        cx.write(|m| m.set_u8(at.wrapping_add(off), count_down(b)))?;
    }
    if machine()? != CLIENT {
        let v = cx.read(|m| m.u16(at.wrapping_add(0x180)))? as i16;
        if v > 0 {
            cx.write(|m| m.set_u16(at.wrapping_add(0x180), (v - 1) as u16))?;
            if v == 1 {
                cx.write(|m| m.set_u8(at.wrapping_add(3), m.u8(at.wrapping_add(3))? & 0xf7))?;
                sound(cx, index, 0x100)?;
            }
        }
    }
    // Step 6.
    let unit = r32(0x2c)?;
    if unit != NONE {
        cx.write(|m| leaves::timers(m, handle))?;
    }
    let unit = r32(0x2c)?;
    if unit != NONE {
        let top = cx.read(|m| top_parent(m, unit))?;
        let flagged = cx.read(|m| m.u32(object_of(m, top)?.wrapping_add(4)))? >> 0x12 & 1 != 0;
        if !flagged {
            records(cx, l, at, handle).await?;
        }
    }
    // Step 7.
    cx.call(l.call(STEP).args([handle])).await?;
    if cx.read(|m| m.u16(at.wrapping_add(0x28)))? != 0xffff {
        cx.call(l.call(SLOT_STEP).eax(handle)).await?;
    }
    Ok(())
}

/// `a7840` inlined: `b58c0(entity, flags)` ([`leaves::entity_flags`]) for
/// the player's entity when the engine table's entry is set.
fn sound(cx: &Cx, index: u32, flags: u32) -> Result<(), MemFault> {
    let found = cx.read(|m| -> Result<Option<u32>, MemFault> {
        let game = m.u32(GAME)?;
        let engine = m.u32(game.wrapping_add(0xc14))?;
        if m.u32(ENGINE_TABLE.wrapping_add(engine.wrapping_mul(4)))? == 0 {
            return Ok(None);
        }
        let s = m.u32(
            game.wrapping_add((index as i16 as i32 as u32).wrapping_mul(4))
                .wrapping_add(0x2c),
        )?;
        Ok((s != NONE).then_some(s))
    })?;
    if let Some(s) = found {
        cx.write(|m| leaves::entity_flags(m, s, flags))?;
    }
    Ok(())
}

/// The event record and the unit's reply (the step 3 reply block).
async fn reply(cx: &Cx, l: &Locals, at: u32, handle: u32) -> Result<(), EntryError> {
    let (event, reply) = (l.event, l.reply);
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u32(event, 0)?;
        m.set_u32(event.wrapping_add(4), 0x2e)?;
        for off in [8, 0xc, 0x10, 0x18] {
            m.set_u32(event.wrapping_add(off), NONE)?;
        }
        m.set_u32(event.wrapping_add(0x14), handle)?;
        m.set_u32(event.wrapping_add(0x1c), 0)?;
        m.set_u16(event.wrapping_add(0x20), 0xffff)
    })?;
    cx.call(l.call(EVENT_SEND).edx(event)).await?;
    cx.call(l.call(EVENT_QUEUE).edi(event)).await?;
    let arg = cx.read(|m| -> Result<u32, MemFault> {
        let s = m.u32(SESSION)?;
        m.u32(m.u32(s.wrapping_add(0x144))?.wrapping_add(0x28))
    })?;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u16(reply.wrapping_add(0x7c), 0xffff)?;
        leaves::damage_init(m, reply, arg)
    })?;
    let unit = cx.read(|m| m.u32(at.wrapping_add(0x2c)))?;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u8(reply.wrapping_add(0x84), 0x29)?;
        let word = m.u32(reply.wrapping_add(4))?;
        m.set_u32(reply.wrapping_add(4), word | 4)
    })?;
    cx.write(|m| leaves::damage_owner(m, unit, reply.wrapping_add(8)))?;
    let unit = cx.read(|m| m.u32(at.wrapping_add(0x2c)))?;
    cx.call(l.call(REPLY_SEND).args([reply, unit, NONE, NONE, NONE, 0]))
        .await?;
    Ok(())
}

/// The records `[0x4e0350]` holds, each tested against the unit.
async fn records(cx: &Cx, l: &Locals, at: u32, handle: u32) -> Result<(), EntryError> {
    let count = || {
        cx.read(|m| -> Result<i32, MemFault> {
            Ok(m.u32(m.u32(RECORDS)?.wrapping_add(0x130))? as i32)
        })
    };
    let mut k = 0u32;
    while (k as i16 as i32) < count()? {
        let record = cx.read(|m| -> Result<u32, MemFault> {
            Ok(m.u32(m.u32(RECORDS)?.wrapping_add(0x134))?
                .wrapping_add((k as i16 as i32 as u32).wrapping_mul(0xe)))
        })?;
        let (kind, own) = cx.read(|m| -> Result<_, MemFault> {
            Ok((
                m.u16(record.wrapping_add(2))?,
                m.u32(at.wrapping_add(0x2c))?,
            ))
        })?;
        if kind == cx.read(|m| m.u16(RECORD_KIND))? && own != NONE {
            let id = cx.read(|m| m.u16(record))? as i16 as i32 as u32;
            let body = cx.read(|m| object_of(m, own))?.wrapping_add(0x30);
            if cx.write(|m| volumes::inside(m, id, body, l.matrix))? {
                let (g, word) = cx.read(|m| -> Result<_, MemFault> {
                    Ok((m.u32(GLOBALS)?, m.u16(record.wrapping_add(4))?))
                })?;
                cx.write(|m| -> Result<(), MemFault> {
                    m.set_u16(g.wrapping_add(0xa4), k as u16)?;
                    m.set_u16(g.wrapping_add(0xa6), 0)?;
                    m.set_u32(g.wrapping_add(0xa8), handle)
                })?;
                volumes::switch(cx, word, l.text, |t| l.call(t)).await?;
            }
        }
        k = k.wrapping_add(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
