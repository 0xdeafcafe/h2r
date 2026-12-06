//! The per-player update `0x15bb20` and what it calls, and the team
//! announcement `0x15ba90`.

use guest_layout::memory::{GuestMemory, MemFault};

use super::players::{Iter, Skip, datum_get, out_of_lives, user_ready};
use super::timers::player_entity_mark;
use super::{ENGINE, PLAYER, PLAYERS, TIME, fistp};

/// The announce flag bytes `0x510ca0` (the results are shown) and `0x510ca1`
/// (held quiet), as `0x1967d0` reads them.
const SHOWN: u32 = 0x0051_0ca0;
const QUIET: u32 = 0x0051_0ca1;

/// `0x1967d0 (eax: a, ecx: b, edx: c, stack: delta)`, `ret 4`: nudges the
/// time-announcer counters. With the results shown and not held quiet, the
/// 15-bit counters at `0x511bf4 + 2 * (a * 0x1b5 + b)` (when `a` is not -1)
/// and `0x515694 + 2 * (c * 0x2d + b)` (when `c` is not -1) each add `delta`
/// and are held between the row's two limits (`0x46ddc8 + 16 * b` and
/// `+2`, halfwords); the top bit of each halfword is kept.
pub fn announce_time(m: &mut dyn GuestMemory, a: u32, b: u32, c: u32, delta: i32) -> Result<(), MemFault> {
    if m.u8(SHOWN)? == 0 || m.u8(QUIET)? != 0 {
        return Ok(());
    }
    let row = b << 4;
    let lo = i32::from(m.u16(0x0046_ddc8u32.wrapping_add(row))?);
    let hi = i32::from(m.u16(0x0046_ddcau32.wrapping_add(row))?);
    let hold = |v: u16| -> u16 {
        let mut n = i32::from(v & 0x7fff).wrapping_add(delta);
        if n < lo {
            n = lo;
        } else if n > hi {
            n = hi;
        }
        (v & 0x8000) | (n as u16 & 0x7fff)
    };
    if a != u32::MAX {
        let at = 0x0051_1bf4u32.wrapping_add(a.wrapping_mul(0x1b5).wrapping_add(b).wrapping_mul(2));
        let v = m.u16(at)?;
        m.set_u16(at, hold(v))?;
    }
    if c != u32::MAX {
        let at = 0x0051_5694u32.wrapping_add(c.wrapping_mul(0x2d).wrapping_add(b).wrapping_mul(2));
        let v = m.u16(at)?;
        m.set_u16(at, hold(v))?;
    }
    Ok(())
}

/// `0x162c50 (eax: player, stack: out)`, `al`: a player with no unit whose
/// follow target (`+0x1b0`) is a live player with a unit-less user slot
/// (`+0xc4` set, `+0x28` -1, not leaving) is held (`+2` bit 12, the tick
/// `+0x190`) for ten seconds; the target's handle is the answer (`Some`).
/// Anything else clears the hold.
pub fn follow_target(m: &mut dyn GuestMemory, handle: u32) -> Result<Option<u32>, MemFault> {
    let array = m.u32(PLAYERS)?;
    let p = (handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    if m.u32(p.wrapping_add(0x2c))? == u32::MAX {
        let target = m.u32(p.wrapping_add(0x1b0))?;
        if target != u32::MAX {
            let q = datum_get(m, array, target)?;
            if q != 0 && m.u8(q.wrapping_add(0xc4))? != 0 && m.u16(q.wrapping_add(0x28))? == 0xffff && m.u8(q.wrapping_add(2))? & 2 == 0 {
                let t = m.u32(TIME)?;
                let ten = i32::from(m.u16(t.wrapping_add(2))? as i16).wrapping_mul(5).wrapping_mul(2);
                let flags = m.u16(p.wrapping_add(2))?;
                if flags & 0x1000 == 0 {
                    m.set_u16(p.wrapping_add(2), flags | 0x1000)?;
                    let tick = m.u32(t.wrapping_add(8))?;
                    m.set_u32(p.wrapping_add(0x190), tick)?;
                }
                let held = (m.u32(t.wrapping_add(8))? as i32).wrapping_sub(m.u32(p.wrapping_add(0x190))? as i32);
                if held < ten {
                    return Ok(Some(target));
                }
                return Ok(None);
            }
        }
    }
    let b = m.u8(p.wrapping_add(3))?;
    m.set_u8(p.wrapping_add(3), b & 0xef)?;
    m.set_u32(p.wrapping_add(0x190), 0)?;
    Ok(None)
}

/// `0x15bb20 (stack: player)`, `ret 4`: one player's per-tick step.
///
/// - the respawn delay `+0x194` runs down while positive;
/// - on a host with a unit, once a second (`tick % rate == 0`) while the
///   engine is ready: the time announcer is nudged by one
///   ([`announce_time`]`(index, 0xd, -1, 1)`);
/// - the unit's two small counters `+0x1a6` (a countdown from `2 * rate`,
///   held at 0xff while the unit has a parent or no `+0x1fc`) and `+0x1a7`,
///   `+0x1a8` (a count up to 0x7f after the unit appears, which queues the
///   player's entity `0x40` on a host when it starts); a player with no
///   unit counts `+0x1a7` down from `rate`;
/// - a player with a user slot (`+0x28`): the user's counter
///   `[0x4e9af4]` and the idle byte `[0x4e9af0 + slot]`, which rises a tick
///   while the player may spawn and is held to `round(rate * [0x45dc20])`,
///   adding to the slot's float `[0x4e9af8 + 4 * slot]` the record's
///   `+0x46` amount; otherwise it falls a tick.
pub fn player_update(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    let array = m.u32(PLAYERS)?;
    let p = (handle & 0xffff).wrapping_mul(PLAYER).wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let delay = m.u32(p.wrapping_add(0x194))? as i32;
    if delay > 0 {
        m.set_u32(p.wrapping_add(0x194), (delay - 1) as u32)?;
    }
    let e = m.u32(ENGINE)?;
    let mode = m.u8(e.wrapping_add(0xc))?;
    if mode != 4 && m.u32(p.wrapping_add(0x2c))? != u32::MAX && user_ready(m)? {
        let t = m.u32(TIME)?;
        let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
        let tick = m.u32(t.wrapping_add(8))? as i32;
        if tick.checked_rem(rate).expect("a zero ticks a second is the guest's divide fault") == 0 {
            announce_time(m, handle & 0xffff, 0xd, u32::MAX, 1)?;
        }
    }
    let unit = m.u32(p.wrapping_add(0x2c))?;
    let t = m.u32(TIME)?;
    if unit != u32::MAX {
        let o = {
            let pool = m.u32(super::OBJECTS)?;
            let rows = m.u32(pool.wrapping_add(0x44))?;
            m.u32(rows.wrapping_add((unit & 0xffff).wrapping_mul(12)).wrapping_add(8))?
        };
        if m.u32(o.wrapping_add(0x14))? == u32::MAX || m.u16(o.wrapping_add(0x1fc))? == 0xffff {
            m.set_u8(p.wrapping_add(0x1a6), 0xff)?;
        } else {
            let al = m.u8(p.wrapping_add(0x1a6))?;
            if al == 0xff {
                let rate = m.u8(t.wrapping_add(2))?;
                m.set_u8(p.wrapping_add(0x1a6), rate << 1)?;
            } else if (al as i8) > 0 {
                m.set_u8(p.wrapping_add(0x1a6), al - 1)?;
            }
        }
        if m.u8(p.wrapping_add(0x1a7))? != 0xff && mode == 4 {
            let n = m.u16(p.wrapping_add(0x218))?;
            m.set_u16(p.wrapping_add(0x218), n.wrapping_add(1))?;
        }
        let al = m.u8(p.wrapping_add(0x1a8))?;
        m.set_u8(p.wrapping_add(0x1a7), 0xff)?;
        if al == 0xff {
            m.set_u8(p.wrapping_add(0x1a8), 0)?;
            if mode != 4 {
                m.set_u32(p.wrapping_add(0x1b0), u32::MAX)?;
                player_entity_mark(m, handle, 0x40)?;
            }
        } else if (al as i8) < 0x7f {
            m.set_u8(p.wrapping_add(0x1a8), al + 1)?;
        }
    } else {
        let al = m.u8(p.wrapping_add(0x1a7))?;
        if al == 0xff {
            let rate = m.u8(t.wrapping_add(2))?;
            m.set_u8(p.wrapping_add(0x1a7), rate)?;
        } else if (al as i8) > 0 {
            m.set_u8(p.wrapping_add(0x1a7), al - 1)?;
        }
        m.set_u8(p.wrapping_add(0x1a8), 0xff)?;
    }
    if m.u16(p.wrapping_add(0x28))? == 0xffff {
        return Ok(());
    }
    let user = m.u32(p.wrapping_add(0x24))?;
    if user == u32::MAX {
        return Ok(());
    }
    let slot = i32::from(user as u16 as i16);
    let record = if m.u32(0x004e_61ccu32.wrapping_add((slot as u32).wrapping_mul(4)))? != 0 {
        if m.u8(0x004e_61b9)? != 0 { 0x004e_630c } else { (slot as u32).wrapping_mul(72).wrapping_add(0x004e_61dc) }
    } else {
        0
    };
    let t = m.u32(TIME)?;
    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
    let three = rate.wrapping_mul(3);
    let flag13 = record != 0 && m.u8(record.wrapping_add(0x1d))? != 0;
    let counter = if user_ready(m)? {
        0u8
    } else {
        let n = i32::from(m.u8(0x004e_9af4)?) + 1;
        if n <= rate { n as u8 } else { rate as u8 }
    };
    m.set_u8(0x004e_9af4, counter)?;
    let eligible = flag13
        || i32::from(counter) == rate
        || (m.u32(p.wrapping_add(0x2c))? == u32::MAX
            && (m.u32(p.wrapping_add(0x170))? as i32) <= 1
            && m.u16(p.wrapping_add(2))? & 0x4000 == 0
            && !out_of_lives(m, handle)?
            && (m.u32(m.u32(TIME)?.wrapping_add(8))? as i32) > three
            && m.u16(p.wrapping_add(2))? & 1 != 0);
    if eligible && follow_target(m, handle)?.is_none() {
        let t = m.u32(TIME)?;
        let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
        let cap = fistp(rate as f32 * f32::from_bits(m.u32(0x0045_dc20)?));
        let slot = i32::from(m.u16(p.wrapping_add(0x28))? as i16);
        let idle = i32::from(m.u8(0x004e_9af0u32.wrapping_add(slot as u32))?) + 1;
        m.set_u8(0x004e_9af0u32.wrapping_add(slot as u32), idle.min(cap) as u8)?;
        if record == 0 {
            return Ok(());
        }
        let amount = i32::from(m.u16(record.wrapping_add(0x46))? as i16);
        let rate2 = i32::from(m.u16(t.wrapping_add(2))? as i16);
        let scale = f32::from_bits(m.u32(0x0045_e2b4)?) / rate2 as f32;
        let at = 0x004e_9af8u32.wrapping_add((slot as u32).wrapping_mul(4));
        let v = (amount.wrapping_neg() as f32 * f32::from_bits(m.u32(0x0043_ba70)?)) * scale + f32::from_bits(m.u32(at)?);
        return m.set_u32(at, v.to_bits());
    }
    let slot = i32::from(m.u16(p.wrapping_add(0x28))? as i16);
    let at = 0x004e_9af0u32.wrapping_add(slot as u32);
    let idle = i32::from(m.u8(at)?) - 1;
    m.set_u8(at, if idle <= 0 { 0 } else { idle as u8 })
}

/// `0x15ba90 (edi: team)`: on a host once a second while the engine is
/// ready, the first player of `team` with a unit gets the team's time
/// announcement (`0x1967d0(-1, 0xd, team, 1)`).
pub fn team_announcement(m: &mut dyn GuestMemory, team: u32) -> Result<(), MemFault> {
    let e = m.u32(ENGINE)?;
    if m.u8(e.wrapping_add(0xc))? == 4 || !user_ready(m)? {
        return Ok(());
    }
    let t = m.u32(TIME)?;
    let rate = i32::from(m.u16(t.wrapping_add(2))? as i16);
    let tick = m.u32(t.wrapping_add(8))? as i32;
    if tick.checked_rem(rate).expect("a zero ticks a second is the guest's divide fault") != 0 {
        return Ok(());
    }
    let mut it = Iter::new(m)?;
    while it.next(m, Skip::Leaving)? {
        let side = i32::from(m.u8(it.cur.wrapping_add(0xc0))? as i8);
        if side as u32 == team && m.u32(it.cur.wrapping_add(0x2c))? != u32::MAX {
            return announce_time(m, u32::MAX, 0xd, team, 1);
        }
    }
    Ok(())
}
