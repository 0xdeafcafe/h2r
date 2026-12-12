//! The engine's countdowns and per-player timers: the time limit and its
//! announcements, the announcer's queue, the replicated marks and the
//! per-player float and halfword counters.

use guest_layout::memory::{GuestMemory, MemFault};

use super::players::{Iter, Skip};
use super::{ENGINE, GAME, Mem, R, Rt, TIME, cvtt, fistp, write_event};
use crate::game_seam::leaves::entity_queue;

/// `0x189710 (xmm0: 1.0, stack: sound)`: starts the announcer's sound.
pub const ANNOUNCER_SOUND: u32 = 0x0018_9710;
/// `0x53750 (esi: player index)`, `al`: the network says the player is talking.
pub const VOICE_TALKING: u32 = 0x0005_3750;
/// `0x15b330 (stack: 0)`: the leader's standing, `eax`.
pub const LEADER: u32 = 0x0015_b330;
/// `0x15b3a0 (ebx: leader, stack: 0)`: the round resolution.
pub const ROUND_RESOLVE: u32 = 0x0015_b3a0;

/// The announcer's queue: `[0x5023ec]` entries of 12 bytes from `0x502350`,
/// the head's countdown `[0x50235a]` (`i16`), the sound handle `[0x502354]`
/// and its started flag `[0x502358]`.
const QUEUE: u32 = 0x0050_2350;
const QUEUE_COUNT: u32 = 0x0050_23ec;
const QUEUE_WAIT: u32 = 0x0050_235a;
const QUEUE_SOUND: u32 = 0x0050_2354;
const QUEUE_STARTED: u32 = 0x0050_2358;

/// The time-limit announcement's one-shot flag.
const LIMIT_SENT: u32 = 0x0055_e754;

/// `0xa7810 (flags)`, `ret 4`: with an engine and a game entity (`G+0x24`),
/// queues `flags` for the game's replicated entity.
pub fn entity_mark(m: &mut dyn GuestMemory, flags: u32) -> Result<(), MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(super::INDEX))?;
    if m.u32(super::ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(());
    }
    let entity = m.u32(g.wrapping_add(super::GAME_ENTITY))?;
    if entity == u32::MAX {
        return Ok(());
    }
    entity_queue(m, entity, flags)
}

/// `0xa7840 (slot: stack i16, flags)`, `ret 8`: the same for player `slot`'s
/// entity (`G+0x2c+4*slot`).
pub fn player_entity_mark(m: &mut dyn GuestMemory, slot: u32, flags: u32) -> Result<(), MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(super::INDEX))?;
    if m.u32(super::ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(());
    }
    let entity = m.u32(g.wrapping_add(super::ENTITIES).wrapping_add(((slot as u16 as i16 as i32) as u32).wrapping_mul(4)))?;
    if entity == u32::MAX {
        return Ok(());
    }
    entity_queue(m, entity, flags)
}

/// `0x162470 (ebx)`, `eax`: the ticks left of the time limit, by the engine's
/// virtual `+0x64`. With `bl` set, a change from the raw count posts the
/// time-limit event (kind `0x25`) once: sent to the network and shown, on a
/// machine that is not a client.
pub async fn time_remaining(rt: Rt<'_>, ebx: u32) -> R<u32> {
    let cx = rt.cx;
    let m = Mem(cx);
    let e = m.engine_globals()?;
    let g = m.game()?;
    let began = m.u32(g.wrapping_add(super::BEGAN))?;
    let limit = m.u32(e.wrapping_add(0x190))? as i32;
    let t = m.time()?;
    let rate = m.i16(t.wrapping_add(2))?;
    // `eax = tick - began` clamped at 0, then `rate * limit - eax` clamped at 0.
    let elapsed = (m.u32(t.wrapping_add(8))? as i32).wrapping_sub(began as i32).max(0);
    let left = rate.wrapping_mul(limit).wrapping_sub(elapsed).max(0);
    let got = rt.vcall(0x64, &[left as u32, ebx, 1]).await?.eax;
    if ebx & 0xff == 0 {
        return Ok(got);
    }
    if got == left as u32 {
        m.set_u8(LIMIT_SENT, 0)?;
        return Ok(got);
    }
    if m.u8(LIMIT_SENT)? != 0 {
        return Ok(got);
    }
    let at = rt.scratch(1);
    let mut words = super::event_words(0x25);
    words[7] = 0;
    cx.write(|mm| write_event(mm, at, &words))?;
    if m.mode()? != 4 {
        cx.call(rt.call(super::EVENT_SEND).edx(at)).await?;
        cx.call(rt.call(super::EVENT_SHOW).edi(at)).await?;
    }
    m.set_u8(LIMIT_SENT, 1)?;
    Ok(got)
}

/// `0x15be20`: the time limit's tick (`G+0xe0`, the seconds-left halfword the
/// replicated game entity carries) and its announcements. With a limit
/// (`E+0x190`), the remaining ticks ([`time_remaining`]) become
/// `ticks * T+4`, truncated; a change queues the game entity (`0x10`) and,
/// at 10, 5, 1 minutes and 30, 10 seconds of the count, posts the event of
/// that threshold. With none, the halfword counts the seconds since the
/// round began, up to `0x7fff`.
pub async fn time_limit(rt: Rt<'_>) -> R<()> {
    let cx = rt.cx;
    let m = Mem(cx);
    if m.engine_object()? == 0 {
        return Ok(());
    }
    let g = m.game()?;
    if m.u16(g.wrapping_add(super::ROUND_STATE))? != 1 {
        return Ok(());
    }
    let e = m.engine_globals()?;
    let mode = i32::from(m.u8(e.wrapping_add(0xc))? as i8);
    if mode == 4 || m.u32(g.wrapping_add(super::STATE))? != 1 {
        return Ok(());
    }
    if m.u32(e.wrapping_add(0x190))? == 0 {
        let t = m.time()?;
        let since = (m.u32(t.wrapping_add(8))? as i32).wrapping_sub(m.u32(g.wrapping_add(super::BEGAN))? as i32).max(0);
        let mut seconds = cvtt(since as f32 * m.f32(t.wrapping_add(4))?);
        if seconds > 0x7fff {
            seconds = 0x7fff;
        }
        if seconds == m.i16(g.wrapping_add(0xe0))? {
            return Ok(());
        }
        m.set_u16(g.wrapping_add(0xe0), seconds as u16)?;
        cx.write(|mm| entity_mark(mm, 0x10))?;
        return Ok(());
    }
    let ticks = time_remaining(rt, 1).await? as i32;
    let t = m.time()?;
    let seconds = cvtt(ticks as f32 * m.f32(t.wrapping_add(4))?);
    let g = m.game()?;
    if seconds != m.i16(g.wrapping_add(0xe0))? {
        m.set_u16(g.wrapping_add(0xe0), seconds as u16)?;
        cx.write(|mm| entity_mark(mm, 0x10))?;
        let kind = match seconds {
            0x708 => Some(0xe),
            0x384 => Some(0xf),
            0x12c => Some(0x10),
            0x3c => Some(0x11),
            0x1e => Some(0x20),
            0xa => Some(0x21),
            _ => None,
        };
        if let Some(kind) = kind {
            rt.post_event(kind).await?;
        }
    }
    if ticks > 0 {
        return Ok(());
    }
    rt.post_event(0x12).await?;
    let leader = cx.call(rt.call(LEADER).args([0])).await?.eax;
    cx.call(rt.call(ROUND_RESOLVE).ebx(leader).args([0])).await?;
    Ok(())
}

static ANNOUNCER_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Holds the announcer's queue update [`announcer`] while `held`: a line a
/// game extension plays itself (the medal announcer's) keeps the game's
/// queue from starting one over it, its delays held. Set by the extension
/// each tick; the update reads it and nothing else.
pub fn hold_announcer(held: bool) {
    ANNOUNCER_HELD.store(held, std::sync::atomic::Ordering::Relaxed);
}

/// `0x23f000`: the announcer's queue of 12-byte entries. The head's wait
/// (`[0x50235a]`, an `i16`) counts down; reaching -1 starts the head's
/// sound (`0x189710(1.0, [0x502350])` unless it is -1) and records the
/// handle, and the head being started is flagged; a head with a wait below
/// zero that is not started yet is dropped, the queue moving up one. Does
/// nothing while [`hold_announcer`] holds it.
pub async fn announcer(rt: Rt<'_>) -> R<()> {
    if ANNOUNCER_HELD.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    let cx = rt.cx;
    let m = Mem(cx);
    let count = m.i32(QUEUE_COUNT)?;
    if count == 0 {
        return Ok(());
    }
    let wait = m.u16(QUEUE_WAIT)? as i16;
    if wait >= 0 {
        let wait = wait.wrapping_sub(1);
        m.set_u16(QUEUE_WAIT, wait as u16)?;
        if wait != -1 {
            return Ok(());
        }
        let sound = m.u32(QUEUE)?;
        let mut handle = u32::MAX;
        if sound != u32::MAX {
            let one = u128::from(m.u32(super::ONE)?);
            handle = cx.call(rt.call(ANNOUNCER_SOUND).xmm0(one).args([sound])).await?.eax;
        }
        m.set_u32(QUEUE_SOUND, handle)?;
        if handle != u32::MAX {
            m.set_u8(QUEUE_STARTED, 1)?;
        }
        return Ok(());
    }
    if m.u8(QUEUE_STARTED)? != 0 {
        return Ok(());
    }
    let mut count = count;
    if count > 1 {
        let mut i = 1;
        while i < m.i32(QUEUE_COUNT)? {
            let from = QUEUE + 12 * i as u32;
            let (a, b, c) = (m.u32(from)?, m.u32(from + 4)?, m.u32(from + 8)?);
            m.set_u32(from - 12, a)?;
            m.set_u32(from - 8, b)?;
            m.set_u32(from - 4, c)?;
            i += 1;
        }
        count = m.i32(QUEUE_COUNT)?;
    }
    m.set_u32(QUEUE_COUNT, (count - 1) as u32)?;
    Ok(())
}

/// `0x15ece0`: once the game's tick passes `G+0x6d8 + 3 * rate`, every
/// player's entity is queued (`0x10`) and `G+0x6d8` becomes the tick.
pub fn player_entities(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    if m.u8(e.wrapping_add(0xc))? == 4 {
        return Ok(());
    }
    let t = m.u32(TIME)?;
    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
    let g = m.u32(GAME)?;
    let last = m.u32(g.wrapping_add(0x6d8))? as i32;
    let due = rate.wrapping_mul(3).wrapping_add(last);
    if (m.u32(t.wrapping_add(8))? as i32) < due {
        return Ok(());
    }
    for slot in 0..16u32 {
        let index = m.u32(g.wrapping_add(super::INDEX))?;
        if m.u32(super::ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
            continue;
        }
        let entity = m.u32(g.wrapping_add(super::ENTITIES).wrapping_add(((slot as u16 as i16 as i32) as u32).wrapping_mul(4)))?;
        if entity != u32::MAX {
            entity_queue(m, entity, 0x10)?;
        }
    }
    let tick = m.u32(t.wrapping_add(8))?;
    m.set_u32(g.wrapping_add(0x6d8), tick)
}

/// `0x162a30 (eax: player)`: a player's two small counters in the game's
/// block `G + 0x558 + 0x18 * slot`. A byte pair (`+0x14` the value, `+0x15`
/// its ticks, `+0x16` the next value): the ticks count down, and at zero
/// the value becomes the next (with `rate * [0x45dbbc]` ticks) or clears;
/// a changed value queues the player's entity (`4`). A halfword pair
/// (`+0x10`, `+0x12`): while `+0x10` is set, `+0x12` counts down and the
/// block's first byte and both halfwords clear when it reaches 0.
pub fn counters(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    let g = m.u32(GAME)?;
    let slot = handle & 0xffff;
    let s = g.wrapping_add(slot.wrapping_mul(3).wrapping_add(0xab).wrapping_mul(8));
    let e = m.u32(ENGINE)?;
    if m.u8(e.wrapping_add(0xc))? != 4 {
        let ticks = m.u8(s.wrapping_add(0x15))?;
        let before = i32::from(m.u8(s.wrapping_add(0x14))? as i8);
        if ticks != 0 {
            let ticks = ticks.wrapping_sub(1);
            m.set_u8(s.wrapping_add(0x15), ticks)?;
            if ticks == 0 {
                let next = m.u8(s.wrapping_add(0x16))?;
                if next != 0 {
                    m.set_u8(s.wrapping_add(0x14), next)?;
                    let t = m.u32(TIME)?;
                    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
                    let k = f32::from_bits(m.u32(0x0045_dbbc)?);
                    m.set_u8(s.wrapping_add(0x15), fistp(rate as f32 * k) as u8)?;
                    m.set_u8(s.wrapping_add(0x16), 0)?;
                } else {
                    m.set_u8(s.wrapping_add(0x14), 0)?;
                    m.set_u8(s.wrapping_add(0x15), 0)?;
                }
            }
        }
        if before != i32::from(m.u8(s.wrapping_add(0x14))? as i8) {
            player_entity_mark(m, slot, 4)?;
        }
    }
    if m.u16(s.wrapping_add(0x10))? != 0 {
        let left = (i32::from(m.u16(s.wrapping_add(0x12))? as i16) - 1).max(0);
        m.set_u16(s.wrapping_add(0x12), left as u16)?;
        if left as u16 == 0 {
            m.set_u8(s, 0)?;
            m.set_u16(s.wrapping_add(0x10), 0)?;
            m.set_u16(s.wrapping_add(0x12), 0)?;
        }
    }
    Ok(())
}

/// `0x187450 (eax: user)`: the player the user's record names: the record
/// `[0x4ed284] + 0x94 * user + 0x14`'s `+0x4c` handle when it is live in
/// the players array and has a unit, else -1.
pub fn user_player_handle(m: &dyn GuestMemory, user: u32) -> Result<u32, MemFault> {
    let base = m.u32(0x004e_d284)?.wrapping_add(user.wrapping_mul(0x94)).wrapping_add(0x14);
    let handle = m.u32(base.wrapping_add(0x4c))?;
    if handle == u32::MAX {
        return Ok(u32::MAX);
    }
    let array = m.u32(super::PLAYERS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.i32(array.wrapping_add(0x38))? {
        return Ok(u32::MAX);
    }
    let elem = m.u32(array.wrapping_add(0x24))?.wrapping_mul(index).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let salt = m.u16(elem)?;
    if salt == 0 || i32::from(salt as i16) != (handle as i32) >> 16 {
        return Ok(u32::MAX);
    }
    if m.u32(elem.wrapping_add(0x2c))? == u32::MAX {
        return Ok(u32::MAX);
    }
    Ok(handle)
}

/// `0x161f30 (eax: player)`: the player's view counter. With `A = round(K / (rate * [0x45dc20]))`
/// and `B = round(K / rate)` (`K = [0x45dd5c]`), `want` is the player's
/// user's player (`0x187450` of `P+0x28`, or -1). When it differs from
/// `P+0x1a0`, the halfword `P+0x1aa` runs down by `B` (no user) or `A` and
/// the held value becomes `want` once it is 0; when it is the same the
/// halfword runs up by `A`, to `0x100`.
pub fn view_counter(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    let array = m.u32(super::PLAYERS)?;
    let k = f32::from_bits(m.u32(0x0045_dd5c)?);
    let p = (handle & 0xffff).wrapping_mul(super::PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let t = m.u32(TIME)?;
    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
    let scale = f32::from_bits(m.u32(0x0045_dc20)?);
    let a = fistp(k / (rate as f32 * scale));
    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
    let b = fistp(k / rate as f32);
    let user = m.u16(p.wrapping_add(0x28))?;
    let want = if user != 0xffff { user_player_handle(m, i32::from(user as i16) as u32)? } else { u32::MAX };
    let held = m.u32(p.wrapping_add(0x1a0))?;
    if held == want {
        let v = i32::from(m.u16(p.wrapping_add(0x1aa))? as i16) + a;
        m.set_u16(p.wrapping_add(0x1aa), v.min(0x100) as u16)?;
        return Ok(());
    }
    let cx = m.u16(p.wrapping_add(0x1aa))? as i16;
    if cx > 0 {
        let by = if want == u32::MAX { b } else { a };
        let v = (i32::from(cx) - by).max(0);
        m.set_u16(p.wrapping_add(0x1aa), v as u16)?;
    }
    if m.u16(p.wrapping_add(0x1aa))? == 0 {
        m.set_u32(p.wrapping_add(0x1a0), want)?;
    }
    Ok(())
}

/// `0x15c000`: each player with a unit (`0x19f300`): the float at `P+0x19c`
/// follows the engine's target (virtual `+0x4c`, in `st(0)`), by
/// `[0x4407b8] / rate` a tick, held between 0 and the target. A value
/// equal to its target is left. A change on a host in network state 4
/// queues the player's entity (`2`).
pub async fn speeds(rt: Rt<'_>) -> R<()> {
    let cx = rt.cx;
    let m = Mem(cx);
    let mut it = cx.read(|mm| Iter::new(mm))?;
    while cx.read(|mm| it.next(mm, Skip::NoUnit))? {
        let p = it.cur;
        let h = it.handle;
        let mut target = m.f32(super::ONE)?;
        let cur = m.f32(p.wrapping_add(0x19c))?;
        if m.engine_object()? != 0 {
            let regs = rt.vcall(0x4c, &[h]).await?;
            // The virtual returns its float in st(0).
            target = match regs.st0 {
                Some(st) => f32_from_f80(st),
                None => f32::from_bits(0xffc0_0000),
            };
        }
        if cur == target {
            continue;
        }
        let new = if cur > target {
            target
        } else {
            let t = m.time()?;
            let rate = m.i16(t.wrapping_add(2))?;
            let mut v = f32::from_bits(m.u32(0x0044_07b8)?) / rate as f32 + cur;
            if 0.0 > v {
                v = 0.0;
            } else if v > target {
                v = target;
            }
            v
        };
        m.set_f32(p.wrapping_add(0x19c), new)?;
        if m.engine_object()? != 0 {
            let entity = m.entity_of(h & 0xffff)?;
            if entity != u32::MAX {
                cx.write(|mm| entity_queue(mm, entity, 2))?;
            }
        }
    }
    Ok(())
}

/// An 80-bit extended value as the `f32` a `fstp dword` stores.
pub fn f32_from_f80(v: [u8; 10]) -> f32 {
    let mant = u64::from_le_bytes(v[..8].try_into().expect("8 bytes"));
    let se = u16::from_le_bytes([v[8], v[9]]);
    let sign = se & 0x8000 != 0;
    let exp = i32::from(se & 0x7fff);
    if exp == 0 && mant == 0 {
        return if sign { -0.0 } else { 0.0 };
    }
    if exp == 0x7fff {
        return if mant << 1 == 0 {
            if sign { f32::NEG_INFINITY } else { f32::INFINITY }
        } else {
            f32::NAN
        };
    }
    let mag = (mant as f64) * 2f64.powi(exp - 16383 - 63);
    let f = mag as f32;
    if sign { -f } else { f }
}
