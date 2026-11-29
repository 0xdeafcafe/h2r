//! Tick phase 18, `players_after` `0x0014d8b0`, as a system over the stores
//! (docs/engine/sim-world.md, "Systems"). The body is read from `h2
//! disasm`; it takes no argument. `P` is a valid player's datum (`+2` and
//! `+3` flag bytes, `+0x28` slot, `+0x2c` unit), `h` its handle, `G` the
//! players' globals block:
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | `P+3` bit 5: a unit that is not 0 and the session's control not -1 call `176780`; the bit clears | `176780` |
//! | 2 | no unit or a client's machine: `P+0x3e` = 0. Else the byte counts up (to `0xfe`) while `cc460(unit)` holds, checked when `(tick + index) & 0xf` is 0 or the byte is not 0, and a count above `fistp(rate * 0.5)` sets object flag `+0x10a` bit 5 | `cc460`, `b7360` |
//! | 3 | `P+2` bit 2 and a unit: `P+0x16c` counts up; `x = seconds_per_tick * count`. Under 3.0 (or NaN): `153bd0(slot, x / 3)`. Else, unless the unit's `+0x10a` bit 5 is set: off a client's machine, the event and the unit's reply (`a7c50`, `19eb30`, `d6660`, `d66d0`, `d7b80`); then `153cd0(h)`. Off a client's machine bit 2 clears afterwards | `153bd0`, the reply, `153cd0` |
//! | 3b | no bit 2 or no unit: `P+0x16c` counts down; at 0, `b58c0(entity, 8)` and the slot's `0x88`-byte record at `[0x502120]` has `+0x80` and `+0x84` cleared | `b58c0`, the record |
//! | 4 | `P+0x3f` and `P+0x40` (signed bytes) count down to 0 | |
//! | 5 | off a client's machine: `P+0x180` (signed word) counts down; at 0, `P+3` bit 3 clears and `b58c0(entity, 0x100)` | `b58c0` |
//! | 6 | a unit: `1521d0(h)`; unless its topmost parent's `+4` bit 18 is set, each switch record whose kind is the scenario's: `11c470(id, unit+0x30)` true sets `[G+0xa4]` = record index, `[G+0xa6]` = 0, `[G+0xa8]` = h, and `12b850(word)` | `1521d0`, `11c470`, `12b850` |
//! | 7 | every valid player: `1508e0(h)`; a slot not -1: `1e6bd0(h)` | `1508e0`, `1e6bd0` |
//! | 8 | after the scan: `[G+0xa8]` not -1 counts `[G+0xa6]` up; past 12 it clears to -1 and 0 | |
//!
//! The counters, the flags and the pending record's age are Rust over the
//! stores; every callee above is a seam ([`AfterSeams`]).

use std::future::Future;

use sim_world::Handle;

use super::leaves::fistp;
use super::{Env, MACHINE_CLIENT, NONE, Stores, body_u8, put, u16_at, u32_at};

/// `3.0` and `1/3` at `0x45dbd4` and `0x45dc64`, `0.5` at `0x45dbbc`.
const THREE: f32 = 3.0;
const THIRD: f32 = 1.0 / 3.0;
const HALF: f32 = 0.5;

/// What `players_after` still asks the guest for. Each method is one guest
/// function or the short chain named; the adapter writes the stores to the
/// guest before the call and reads them back after it.
pub trait AfterSeams {
    type Error;

    /// `176780`: the effect on the unit, `control` the session's control.
    fn controls(
        &mut self,
        st: &mut Stores<'_>,
        unit: u32,
        control: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `cc460`: the unit is held.
    fn holds(
        &mut self,
        st: &mut Stores<'_>,
        unit: u32,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// `b7360`: the unit's object flag changed (the system set it in the
    /// stores, and the adapter has written it to the guest).
    fn flag_unit(
        &mut self,
        st: &mut Stores<'_>,
        unit: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// The death event and the unit's reply: `a7c50`, `19eb30`, `d6660`,
    /// `d66d0`, `d7b80`.
    fn death_reply(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `153bd0`: the fade of the player's slot (`slot` sign-extended).
    fn fade(
        &mut self,
        st: &mut Stores<'_>,
        slot: u32,
        amount: f32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `153cd0`: the player's fade ends.
    fn fade_clear(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `a7840` and `b58c0`: the update `flags` for the entity of the
    /// player in datum slot `index`, when the engine table has one.
    fn entity_flags(
        &mut self,
        st: &mut Stores<'_>,
        index: u32,
        flags: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// The slot's `0x88`-byte record at `[0x502120]` (not a store): `+0x80`
    /// and `+0x84` cleared.
    fn clear_slot_record(
        &mut self,
        st: &mut Stores<'_>,
        slot: u32,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `1521d0`: the player's timers.
    fn timers(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `11c470`: the unit's position (body `+0x30`) is inside volume `id`.
    fn inside(
        &mut self,
        st: &mut Stores<'_>,
        id: u32,
        unit: u32,
    ) -> impl Future<Output = Result<bool, Self::Error>> + Send;
    /// `12b850`: the BSP switch the record's `word` names.
    fn switch(
        &mut self,
        st: &mut Stores<'_>,
        word: u16,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `1508e0`: the pickup scan.
    fn step(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
    /// `1e6bd0`: the training prompts.
    fn slot_step(
        &mut self,
        st: &mut Stores<'_>,
        player: Handle,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

/// The count `P+0x3e` takes: up by one to `0xfe` while the hold test passes
/// (tested when the tick and index have no low bits set, or it is running).
pub fn held_count(tick: i32, index: u16, count: u8, holds: bool) -> u8 {
    let due = tick.wrapping_add(index as i16 as i32) & 0xf == 0;
    if (due || count != 0) && holds {
        (u32::from(count) + 1).min(0xfe) as u8
    } else {
        0
    }
}

/// The count above which the unit's flag is set: `fistp(rate * 0.5)`.
pub fn held_limit(rate: i16) -> i32 {
    fistp(f32::from(rate) * HALF)
}

/// `x = seconds * count` (`mulss` of the float by the integer as a float).
pub fn progress(seconds: f32, count: i32) -> f32 {
    seconds * count as f32
}

/// A signed byte's count down towards 0.
pub fn count_down(b: u8) -> u8 {
    if (b as i8) > 0 { b - 1 } else { b }
}

fn unit_of(st: &Stores, h: Handle) -> u32 {
    st.player(h).map_or(NONE, |p| p.u32_at(0x2c))
}

/// The phase.
pub async fn run<S: AfterSeams>(
    st: &mut Stores<'_>,
    env: &Env,
    seams: &mut S,
) -> Result<(), S::Error> {
    let mut from = 0i32;
    while let Some(h) = st.next_player(from) {
        from = i32::from(h.index()) + 1;
        player(st, env, seams, h).await?;
    }
    // Step 8: the pending record's age.
    let g = st.globals_mut();
    if u32_at(g, 0xa8).is_some_and(|v| v != NONE) {
        let age = u16_at(g, 0xa6).unwrap_or(0).wrapping_add(1);
        put(g, 0xa6, &age.to_le_bytes());
        if (age as i16) > 0xc {
            put(g, 0xa8, &NONE.to_le_bytes());
            put(g, 0xa6, &0u16.to_le_bytes());
        }
    }
    Ok(())
}

async fn player<S: AfterSeams>(
    st: &mut Stores<'_>,
    env: &Env,
    seams: &mut S,
    h: Handle,
) -> Result<(), S::Error> {
    let index = u32::from(h.index());
    let client = env.machine == MACHINE_CLIENT;
    // Step 1.
    if st.player(h).is_some_and(|p| p.u8_at(3) & 0x20 != 0) {
        let unit = unit_of(st, h);
        if unit != 0 && env.session_control != NONE {
            seams.controls(st, unit, env.session_control).await?;
        }
        if let Some(p) = st.player_mut(h) {
            p.set_u8(3, p.u8_at(3) & 0xdf);
        }
    }
    // Step 2.
    let unit = unit_of(st, h);
    if unit == NONE || client {
        if let Some(p) = st.player_mut(h) {
            p.set_u8(0x3e, 0);
        }
    } else {
        let tick = env.tick as i32;
        let count = st.player(h).map_or(0, |p| p.u8_at(0x3e));
        let due = tick.wrapping_add(h.index() as i16 as i32) & 0xf == 0;
        let held = if due || count != 0 {
            seams.holds(st, unit).await?
        } else {
            false
        };
        let next = held_count(tick, h.index(), count, held);
        if let Some(p) = st.player_mut(h) {
            p.set_u8(0x3e, next);
        }
        if i32::from(next) > held_limit(env.rate) {
            let unit = unit_of(st, h);
            if unit != NONE {
                if let Some(o) = st.object_mut(unit) {
                    if let Some(b) = o.body.get_mut(0x10a) {
                        *b |= 0x20;
                    }
                }
                seams.flag_unit(st, unit).await?;
            }
        }
    }
    // Steps 3 and 3b.
    let unit = unit_of(st, h);
    if st.player(h).is_some_and(|p| p.u8_at(2) & 4 != 0) && unit != NONE {
        let count = st
            .player(h)
            .map_or(0, |p| p.u32_at(0x16c) as i32)
            .wrapping_add(1);
        if let Some(p) = st.player_mut(h) {
            p.set_u32(0x16c, count as u32);
        }
        let x = progress(env.tick_seconds, count);
        if x >= THREE {
            let flagged = st
                .object(unit)
                .and_then(|o| body_u8(o, 0x10a))
                .is_some_and(|b| b >> 5 & 1 != 0);
            if !flagged {
                if !client {
                    seams.death_reply(st, h).await?;
                }
                seams.fade_clear(st, h).await?;
            }
        } else {
            let slot = st.player(h).map_or(0xffff, |p| p.u16_at(0x28)) as i16 as i32 as u32;
            seams.fade(st, slot, x * THIRD).await?;
        }
        if !client {
            if let Some(p) = st.player_mut(h) {
                p.set_u8(2, p.u8_at(2) & 0xfb);
            }
        }
    } else {
        let left = st.player(h).map_or(0, |p| p.u32_at(0x16c) as i32);
        if left > 0 {
            if let Some(p) = st.player_mut(h) {
                p.set_u32(0x16c, (left - 1) as u32);
            }
            if left == 1 {
                seams.entity_flags(st, index, 8).await?;
                let slot = st.player(h).map_or(0xffff, |p| p.u16_at(0x28)) as i16 as i32;
                if slot != -1 {
                    seams.clear_slot_record(st, slot as u32).await?;
                }
            }
        }
    }
    // Steps 4 and 5.
    if let Some(p) = st.player_mut(h) {
        for off in [0x3f, 0x40] {
            p.set_u8(off, count_down(p.u8_at(off)));
        }
    }
    if !client {
        let v = st.player(h).map_or(0, |p| p.u16_at(0x180)) as i16;
        if v > 0 {
            if let Some(p) = st.player_mut(h) {
                p.set_u16(0x180, (v - 1) as u16);
            }
            if v == 1 {
                if let Some(p) = st.player_mut(h) {
                    p.set_u8(3, p.u8_at(3) & 0xf7);
                }
                seams.entity_flags(st, index, 0x100).await?;
            }
        }
    }
    // Step 6.
    if unit_of(st, h) != NONE {
        seams.timers(st, h).await?;
    }
    let unit = unit_of(st, h);
    if unit != NONE {
        let top = st.top_parent(unit);
        let flagged = st
            .object(top)
            .and_then(|o| u32_at(&o.body, 4))
            .is_some_and(|w| w >> 0x12 & 1 != 0);
        if !flagged {
            records(st, env, seams, h).await?;
        }
    }
    // Step 7.
    seams.step(st, h).await?;
    if st.player(h).is_some_and(|p| p.u16_at(0x28) != 0xffff) {
        seams.slot_step(st, h).await?;
    }
    Ok(())
}

/// The scenario's switch volumes, each tested against the unit.
async fn records<S: AfterSeams>(
    st: &mut Stores<'_>,
    env: &Env,
    seams: &mut S,
    h: Handle,
) -> Result<(), S::Error> {
    let count = env.switch_records.len() as i32;
    let mut k = 0u32;
    while (k as i16 as i32) < count {
        let Some(record) = env.switch_records.get(k as i16 as usize).copied() else {
            break;
        };
        let own = unit_of(st, h);
        if record.kind == env.record_kind && own != NONE {
            let id = record.id as i16 as i32 as u32;
            if seams.inside(st, id, own).await? {
                let g = st.globals_mut();
                put(g, 0xa4, &(k as u16).to_le_bytes());
                put(g, 0xa6, &0u16.to_le_bytes());
                put(g, 0xa8, &h.raw().to_le_bytes());
                seams.switch(st, record.word).await?;
            }
        }
        k = k.wrapping_add(1);
    }
    Ok(())
}
