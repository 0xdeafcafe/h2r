//! The leaves of `players_before` that call nothing, in Rust, each as its
//! retail body does it (read from `h2 disasm`). None of them writes the
//! stack; the answer is what the phase tests (`al`), so the registers the
//! guest leaves behind are not kept.

use super::{TICK_CONTROL, fistp_rc};
use crate::players_phases::{GLOBALS, OBJECTS, PLAYER_SIZE, PLAYERS, object_of};
use guest_layout::memory::{GuestMemory, MemFault};

const ENGINE: u32 = 0x004e_6948;
const CONFIG: u32 = 0x0051_0c54;
/// `[0x45dbc0]` and `[0x45dbcc]`: the entry's float range (`.rdata`).
const RANGE_MAX: u32 = 0x0045_dbc0;
const RANGE_MIN: u32 = 0x0045_dbcc;
/// `[0x45dbd4]`: the co-op respawn delay in seconds (`.rdata`).
const COOP_DELAY: u32 = 0x0045_dbd4;
/// `[0x45df20]`: the fall time in seconds before a biped counts as falling (`.rdata`).
const SETTLE: u32 = 0x0045_df20;
/// The local users' records `[0x51e9c0]`, `0x1b0` bytes each.
const USERS: u32 = 0x0051_e9c0;
const USER_SIZE: u32 = 0x1b0;
/// `[0x510a10]` against `[0x4cf758]`: the marks made against the cap.
const MARKS: u32 = 0x0051_0a10;
const MARK_CAP: u32 = 0x004c_f758;
const MARK_TIME: u32 = 0x0050_2128;
const MARK_FLAG: u32 = 0x0051_0819;
/// The kernel's `KeTickCount` import thunk: `3314b0` is `mov eax, [[0x411690]]`.
const TICK_COUNT: u32 = 0x0041_1690;
/// The network globals `[0x4cf77c]`: the state at `+8`, the entity rows.
const NETWORK: u32 = 0x004c_f77c;

/// The player datum of `handle` (its index only, no salt check), as
/// `and 0xffff; imul 0x21c; add [H+0x44]`.
pub fn player_at(m: &dyn GuestMemory, handle: u32) -> Result<u32, MemFault> {
    let data = m.u32(m.u32(PLAYERS)?.wrapping_add(0x44))?;
    Ok(data.wrapping_add((handle & 0xffff).wrapping_mul(PLAYER_SIZE)))
}

/// `138820`: a campaign game (`[E+8]` 1) with `[E+0x134]` set.
pub fn coop_game(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let e = m.u32(ENGINE)?;
    Ok(m.u32(e.wrapping_add(8))? == 1 && m.u8(e.wrapping_add(0x134))? != 0)
}

/// `1388a0`: true outside a campaign game; in one, false with
/// `[0x4f55e7]` set or the difficulty word `(i16) [E+0x132]` at 3.
pub fn coop_respawns(m: &dyn GuestMemory) -> Result<bool, MemFault> {
    let e = m.u32(ENGINE)?;
    if m.u32(e.wrapping_add(8))? != 1 {
        return Ok(true);
    }
    if m.u8(0x004f_55e7)? != 0 {
        return Ok(false);
    }
    Ok(m.u16(e.wrapping_add(0x132))? as i16 != 3)
}

/// `14cd80`: the co-op respawn starts once. With `[G+0x9e]` clear it sets
/// it, clears `[G+0x9f]` and puts
/// `fistp((i16) [[0x510c54]+2] * [0x45dbd4])` at `[G+0xa0]` (`cvtsi2ss`,
/// `mulss`, then `fld`/`fistp` under the tick's control word).
pub fn coop_start(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let g = m.u32(GLOBALS)?;
    if m.u8(g.wrapping_add(0x9e))? != 0 {
        return Ok(());
    }
    let rate = m.u16(m.u32(CONFIG)?.wrapping_add(2))? as i16;
    m.set_u8(g.wrapping_add(0x9e), 1)?;
    m.set_u8(g.wrapping_add(0x9f), 0)?;
    let ticks = fistp_rc(f32::from(rate) * m.f32(COOP_DELAY)?, TICK_CONTROL);
    m.set_u32(g.wrapping_add(0xa0), ticks as u32)
}

/// The exponent of an `f32` is all ones: `and 0x7f800000; cmp 0x7f800000`.
fn not_finite(m: &dyn GuestMemory, at: u32) -> Result<bool, MemFault> {
    Ok(m.u32(at)? & 0x7f80_0000 == 0x7f80_0000)
}

/// `14d0a0` (`ecx` the entry): the record's entry is one the phase may
/// apply. Retail's order: the floats `+8`, `+4`, `+0x14`, `+0x18`
/// finite, `+0x14` in `[0, max]`, `+0xc`, `+0x10` finite and in
/// `[min, max]`; the bytes `+0x20`, `+0x21` -1 or `0..4` and not equal
/// unless -1; the words `+0x22` -1 or `0..2`, `+0x24` -1 or `0..4`;
/// `+0x1d` no bit but bit 0; then `+0x50`, `+0x54` in `[0, max]` (`ok`).
/// With both zero and `+0x4c` bit 0 clear the answer is `ok`; otherwise
/// `ok` and `+0x34` not -1. Last the word at `+0x28` in `0..9` and, when
/// not 0, `+0x2c` not -1.
pub fn entry_ok(m: &dyn GuestMemory, e: u32) -> Result<bool, MemFault> {
    if e == 0 {
        return Ok(false);
    }
    let at = |o: u32| e.wrapping_add(o);
    for o in [8, 4, 0x14, 0x18] {
        if not_finite(m, at(o))? {
            return Ok(false);
        }
    }
    let max = m.f32(RANGE_MAX)?;
    // `comiss x, 0; jb` and `comiss max, x; jb`: a NaN takes the jump.
    let in_range = |v: f32, lo: f32| v >= lo && max >= v;
    if !in_range(m.f32(at(0x14))?, 0.0) {
        return Ok(false);
    }
    for o in [0xc, 0x10] {
        if not_finite(m, at(o))? {
            return Ok(false);
        }
    }
    let min = m.f32(RANGE_MIN)?;
    if !in_range(m.f32(at(0xc))?, min) || !in_range(m.f32(at(0x10))?, min) {
        return Ok(false);
    }
    let byte_ok = |v: i8| v == -1 || (0..4).contains(&v);
    let (a, b) = (m.u8(at(0x20))? as i8, m.u8(at(0x21))? as i8);
    if !byte_ok(a) || !byte_ok(b) || (a != -1 && a == b) {
        return Ok(false);
    }
    let (w22, w24) = (m.u16(at(0x22))? as i16, m.u16(at(0x24))? as i16);
    if !(w22 == -1 || (0..2).contains(&w22)) || !(w24 == -1 || (0..4).contains(&w24)) {
        return Ok(false);
    }
    if m.u8(at(0x1d))? & 0xfe != 0 {
        return Ok(false);
    }
    let (x, y) = (m.f32(at(0x50))?, m.f32(at(0x54))?);
    let ok = in_range(x, 0.0) && in_range(y, 0.0);
    // `ucomiss v, 0; lahf; test ah, 0x44; jp`: the jump is taken unless
    // `v` is equal to zero (a NaN takes it).
    let idle = x == 0.0 && y == 0.0 && m.u8(at(0x4c))? & 1 == 0;
    if !ok || (!idle && m.u32(at(0x34))? == u32::MAX) {
        return Ok(false);
    }
    if e.wrapping_add(0x28) == 0 {
        return Ok(false);
    }
    let kind = m.u16(at(0x28))? as i16;
    if !(0..9).contains(&kind) {
        return Ok(false);
    }
    Ok(kind == 0 || m.u32(at(0x2c))? != u32::MAX)
}

/// `14d040` (`edx` the entry copy): the neutral entry. Zeroes the `0x5c`
/// bytes (`rep stosd`), then -1 in the words `+0x1e`, `+0x22`, `+0x24`,
/// the bytes `+0x20`, `+0x21` and the dwords `+0x34`, `+0x38`, `+0x3c`,
/// `+0x2c`, `+0x30`. It saves and restores `esi` and `edi`, which the
/// phase reloads from and stores back to `+4` and `+8`: those two words
/// keep the values they had.
pub fn neutral_entry(m: &mut dyn GuestMemory, e: u32) -> Result<(), MemFault> {
    let (keep4, keep8) = (m.u32(e.wrapping_add(4))?, m.u32(e.wrapping_add(8))?);
    m.fill(e, 0x5c, 0)?;
    for o in [0x1e, 0x22, 0x24] {
        m.set_u16(e.wrapping_add(o), 0xffff)?;
    }
    m.set_u8(e.wrapping_add(0x20), 0xff)?;
    m.set_u8(e.wrapping_add(0x21), 0xff)?;
    for o in [0x34, 0x38, 0x3c, 0x2c, 0x30] {
        m.set_u32(e.wrapping_add(o), u32::MAX)?;
    }
    m.set_u32(e.wrapping_add(4), keep4)?;
    m.set_u32(e.wrapping_add(8), keep8)
}

/// `1e6b00` (`eax` the player, the entry on the stack, `ret 4`): a player
/// with a local user (`(i16) +0x28` not -1) keeps its last two entries in
/// the user's record `U = [0x51e9c0] + 0x1b0 * user`: `U+0x88` moves to
/// `U+0xe4` and the entry to `U+0x88`. A unit with no seat
/// (`(u16) +0x1fc` -1) whose seat byte `+0x216` differs from the entry's
/// `+0x20` (not -1) bumps `U+0x197` and sets `U+0x196` to twice the tick
/// rate's low byte. Then `1e8ce0` on `U+0x140`.
pub fn user_entry(m: &mut dyn GuestMemory, handle: u32, entry: u32) -> Result<(), MemFault> {
    let p = player_at(m, handle)?;
    let user = m.u16(p.wrapping_add(0x28))? as i16 as i32;
    if user == -1 {
        return Ok(());
    }
    let u = m
        .u32(USERS)?
        .wrapping_add((user as u32).wrapping_mul(USER_SIZE));
    for w in 0..0x17u32 {
        let v = m.u32(u.wrapping_add(0x88 + 4 * w))?;
        m.set_u32(u.wrapping_add(0xe4 + 4 * w), v)?;
    }
    for w in 0..0x17u32 {
        let v = m.u32(entry.wrapping_add(4 * w))?;
        m.set_u32(u.wrapping_add(0x88 + 4 * w), v)?;
    }
    let unit = m.u32(p.wrapping_add(0x2c))?;
    if unit != u32::MAX {
        let o = object_of(m, unit)?;
        let seat = m.u8(entry.wrapping_add(0x20))?;
        if m.u16(o.wrapping_add(0x1fc))? == 0xffff
            && seat != 0xff
            && seat != m.u8(o.wrapping_add(0x216))?
        {
            let n = m.u8(u.wrapping_add(0x197))?;
            m.set_u8(u.wrapping_add(0x197), n.wrapping_add(1))?;
            let rate = m.u8(m.u32(CONFIG)?.wrapping_add(2))?;
            m.set_u8(u.wrapping_add(0x196), rate << 1)?;
        }
    }
    entry_action(m, u.wrapping_add(0x140), entry)
}

/// `1e8ce0` (`eax` the action state `s`, `ecx` the entry): a new action
/// (the entry's word `+0x28`, sign-extended, against `s`'s word
/// zero-extended, or `+0x2c` against `s+4`) restarts `s`: the word, the
/// dword, the byte `+0x2a` as the word `s+0xc`, zero in `s+8` and `s+0xa`.
/// Kinds 1, 3, 4, 5 and 6 count `s+8` up while the entry's `+0x1c` has
/// bit 3.
pub fn entry_action(m: &mut dyn GuestMemory, s: u32, entry: u32) -> Result<(), MemFault> {
    let kind = m.u16(entry.wrapping_add(0x28))?;
    let arg = m.u32(entry.wrapping_add(0x2c))?;
    if kind as i16 as i32 != i32::from(m.u16(s)?) || arg != m.u32(s.wrapping_add(4))? {
        m.set_u16(s, kind)?;
        m.set_u32(s.wrapping_add(4), arg)?;
        let b = m.u8(entry.wrapping_add(0x2a))?;
        m.set_u16(s.wrapping_add(0xc), u16::from(b))?;
        m.set_u16(s.wrapping_add(8), 0)?;
        m.set_u16(s.wrapping_add(0xa), 0)?;
    }
    if matches!(m.u16(s)?, 1 | 3 | 4 | 5 | 6) && m.u8(entry.wrapping_add(0x1c))? & 8 != 0 {
        let n = m.u16(s.wrapping_add(8))?;
        m.set_u16(s.wrapping_add(8), n.wrapping_add(1))?;
    }
    Ok(())
}

/// `16bae0` (`eax` the handle, `esi` the array): the datum when the index
/// is under the count and the salt matches (a zero salt is free), else 0.
pub fn datum_get(m: &dyn GuestMemory, array: u32, handle: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(0);
    }
    let index = handle & 0xffff;
    if index as i32 >= m.u32(array.wrapping_add(0x38))? as i32 {
        return Ok(0);
    }
    let size = m.u32(array.wrapping_add(0x24))?;
    let at = size
        .wrapping_mul(index)
        .wrapping_add(m.u32(array.wrapping_add(0x44))?);
    let salt = m.u16(at)?;
    if salt == 0 || salt as i16 as i32 != (handle as i32) >> 16 {
        return Ok(0);
    }
    Ok(at)
}

/// `162c50` (`eax` the player, the out slot on the stack, `ret 4`): a
/// player with no unit whose spectated player `+0x1b0` is live, flagged
/// `+0xc4`, with no local user and `+2` bit 1 clear. The first such tick
/// sets `+2` bit 12 and stamps `+0x190` with the tick `[[0x510c54]+8]`;
/// while fewer than `10 * rate` ticks have passed it writes the spectated
/// handle to the slot and answers true. Any other shape clears bit 12
/// (`+3` bit 4) and the stamp; the wait run out answers false and keeps
/// both.
pub fn spectate(m: &mut dyn GuestMemory, handle: u32, slot: u32) -> Result<bool, MemFault> {
    let p = player_at(m, handle)?;
    let target = m.u32(p.wrapping_add(0x1b0))?;
    let found = if m.u32(p.wrapping_add(0x2c))? == u32::MAX && target != u32::MAX {
        let t = datum_get(m, m.u32(PLAYERS)?, target)?;
        t != 0
            && m.u8(t.wrapping_add(0xc4))? != 0
            && m.u16(t.wrapping_add(0x28))? == 0xffff
            && m.u8(t.wrapping_add(2))? & 2 == 0
    } else {
        false
    };
    if !found {
        let b = m.u8(p.wrapping_add(3))?;
        m.set_u8(p.wrapping_add(3), b & 0xef)?;
        m.set_u32(p.wrapping_add(0x190), 0)?;
        return Ok(false);
    }
    let cfg = m.u32(CONFIG)?;
    let wait = (m.u16(cfg.wrapping_add(2))? as i16 as i32).wrapping_mul(10);
    let word = m.u16(p.wrapping_add(2))?;
    if word & 0x1000 == 0 {
        m.set_u16(p.wrapping_add(2), word | 0x1000)?;
        let now = m.u32(cfg.wrapping_add(8))?;
        m.set_u32(p.wrapping_add(0x190), now)?;
    }
    let since = m
        .u32(cfg.wrapping_add(8))?
        .wrapping_sub(m.u32(p.wrapping_add(0x190))?) as i32;
    if since >= wait {
        return Ok(false);
    }
    m.set_u32(slot, target)?;
    Ok(true)
}

/// `2259f0` (`eax` the player): a player with a camera (`+0x24` not -1)
/// may take another mark while `[0x510a10]` is at most `[0x4cf758]`
/// (signed). No salt check.
pub fn may_mark(m: &dyn GuestMemory, handle: u32) -> Result<bool, MemFault> {
    if handle == u32::MAX || m.u32(player_at(m, handle)?.wrapping_add(0x24))? == u32::MAX {
        return Ok(false);
    }
    Ok(m.u32(MARKS)? as i32 <= m.u32(MARK_CAP)? as i32)
}

/// `2259a0` (`eax` the player): with a camera, one more mark: `[0x510a10]`
/// counts up, `[0x502128]` takes the kernel tick (`3314b0`) and
/// `[0x510819]` is set.
pub fn mark(m: &mut dyn GuestMemory, handle: u32) -> Result<(), MemFault> {
    if handle == u32::MAX || m.u32(player_at(m, handle)?.wrapping_add(0x24))? == u32::MAX {
        return Ok(());
    }
    let n = m.u32(MARKS)?;
    let now = m.u32(m.u32(TICK_COUNT)?)?;
    m.set_u32(MARKS, n.wrapping_add(1))?;
    m.set_u32(MARK_TIME, now)?;
    m.set_u8(MARK_FLAG, 1)
}

/// `b58c0 (entity, flags)`, `ret 8`: in network state 4 the replicated
/// entity's queued update word takes `flags` (bit 2 of its row's `+0x44`
/// says replicated).
pub fn entity_queue(m: &mut dyn GuestMemory, entity: u32, flags: u32) -> Result<(), MemFault> {
    let n = m.u32(NETWORK)?;
    // `cmp 4; je`, `cmp 5; jne out`, then `cmp 3; je out`, `cmp 5; je out`.
    if m.u32(n.wrapping_add(8))? != 4 {
        return Ok(());
    }
    let base = m.u32(n.wrapping_add(4))?;
    let rows = m.u32(base.wrapping_add(0x20a4))?;
    let i = entity & 0x3ff;
    if m.u8(rows.wrapping_add(i * 8).wrapping_add(0x44))? & 4 == 0 {
        return Ok(());
    }
    let at = (i << 5)
        .wrapping_add(base.wrapping_add(0x2098))
        .wrapping_add(0x20);
    let v = m.u32(at)?;
    m.set_u32(at, v | flags)
}

/// `badc0` (`eax` the object, the type mask on the stack, `ret 4`): the
/// object when it is live (index under the count, salt matching, not 0)
/// and its type `+3` is in the mask, else 0.
pub fn object_typed(m: &dyn GuestMemory, handle: u32, mask: u32) -> Result<u32, MemFault> {
    if handle == u32::MAX {
        return Ok(0);
    }
    let h = m.u32(OBJECTS)?;
    let index = handle & 0xffff;
    if index as i32 >= m.u32(h.wrapping_add(0x38))? as i32 {
        return Ok(0);
    }
    let at = m
        .u32(h.wrapping_add(0x24))?
        .wrapping_mul(index)
        .wrapping_add(m.u32(h.wrapping_add(0x44))?);
    let salt = m.u16(at)?;
    if salt == 0 || salt as i16 as i32 != (handle as i32) >> 16 || at == 0 {
        return Ok(0);
    }
    let kind = m.u8(at.wrapping_add(3))?;
    if mask & (1u32 << (kind & 31)) == 0 {
        return Ok(0);
    }
    m.u32(at.wrapping_add(8))
}

/// `e4050` (`eax` the biped): the biped is falling: `+0xc1` bit 0 clear,
/// `+0x348` bit 0 set, the airborne count `(i8) +0x399` at least
/// `fistp(rate * [0x45df20])`, the state `+0x3dc` 1 or 3 and no parent.
pub fn falling(m: &dyn GuestMemory, unit: u32) -> Result<bool, MemFault> {
    let o = object_of(m, unit)?;
    if m.u8(o.wrapping_add(0xc1))? & 1 != 0 || m.u8(o.wrapping_add(0x348))? & 1 == 0 {
        return Ok(false);
    }
    let rate = m.u16(m.u32(CONFIG)?.wrapping_add(2))? as i16;
    let need = fistp_rc(f32::from(rate) * m.f32(SETTLE)?, TICK_CONTROL);
    if i32::from(m.u8(o.wrapping_add(0x399))? as i8) < need {
        return Ok(false);
    }
    let state = m.u8(o.wrapping_add(0x3dc))?;
    Ok((state == 1 || state == 3) && m.u32(o.wrapping_add(0x14))? == u32::MAX)
}

/// `16bc00` (`ecx` the array, `edx` the start): the first valid index at or
/// after `from`, or -1.
pub fn next_index(m: &dyn GuestMemory, array: u32, from: i32) -> Result<i32, MemFault> {
    Ok(super::next_valid(m, array, from)?.map_or(-1, |i| i as i32))
}

/// `6b380` (`esi` the iterator `{datum, array, handle, index}`): the next
/// valid datum after `index`. Found: `datum`, `handle` (salt high) and
/// `index` set; none: `index` takes the array's `+0x20`, `handle` -1 and
/// `datum` 0. The answer is `datum != 0`.
pub fn iterate(m: &mut dyn GuestMemory, it: u32) -> Result<bool, MemFault> {
    let array = m.u32(it.wrapping_add(4))?;
    let from = m.u32(it.wrapping_add(0xc))?.wrapping_add(1) as i32;
    let i = next_index(m, array, from)?;
    if i == -1 {
        let end = m.u32(array.wrapping_add(0x20))?;
        m.set_u32(it.wrapping_add(0xc), end)?;
        m.set_u32(it.wrapping_add(8), u32::MAX)?;
        m.set_u32(it, 0)?;
        return Ok(false);
    }
    let at = m
        .u32(array.wrapping_add(0x24))?
        .wrapping_mul(i as u32)
        .wrapping_add(m.u32(array.wrapping_add(0x44))?);
    m.set_u32(it.wrapping_add(0xc), i as u32)?;
    let salt = m.u16(at)? as i16 as i32 as u32;
    m.set_u32(it.wrapping_add(8), (salt << 16) | i as u32)?;
    m.set_u32(it, at)?;
    Ok(at != 0)
}

/// `14f6f0` (`eax` the player, `ecx` the entry, which it returns in
/// `ecx`): the entry's buttons and the player's held state. The buttons
/// `[e]` lose the ones held last tick (`~P+0x38`) and `P+0x38` keeps the
/// held ones in `0x16100074`. Then the entry's flag word `+0x1c` against
/// the player's latches `P+0x3c` (bits 0 and 4) and `P+2` (bits 4 and 5),
/// flag by flag as retail branches: `b0` the entry's bit 0, `b4` its bit
/// 4, `l0` and `l4` the latches read at the entry.
pub fn entry_flags(m: &mut dyn GuestMemory, handle: u32, e: u32) -> Result<(), MemFault> {
    let p = player_at(m, handle)?;
    let held = m.u32(e)?;
    let last = m.u32(p.wrapping_add(0x38))?;
    m.set_u32(e, !last & held)?;
    let l0 = m.u8(p.wrapping_add(0x3c))? & 1 != 0;
    m.set_u32(p.wrapping_add(0x38), held & 0x1610_0074)?;
    let b0 = m.u8(e.wrapping_add(0x1c))? & 1 != 0;
    let word = m.u16(e.wrapping_add(0x1c))?;
    let l4 = (m.u8(p.wrapping_add(0x3c))? >> 4) & 1 != 0;
    let b4 = (word as u8 >> 4) & 1 != 0;
    fn or8(m: &mut dyn GuestMemory, at: u32, v: u8) -> Result<(), MemFault> {
        let b = m.u8(at)?;
        m.set_u8(at, b | v)
    }
    fn and8(m: &mut dyn GuestMemory, at: u32, v: u8) -> Result<(), MemFault> {
        let b = m.u8(at)?;
        m.set_u8(at, b & v)
    }
    let flags = e.wrapping_add(0x1c);
    let (latch, state) = (p.wrapping_add(0x3c), p.wrapping_add(2));
    m.set_u16(flags, if b0 && !l0 { word | 4 } else { word & 0xfffb })?;
    // Bit 3: pressed this tick; latch bit 0 follows the entry's bit 0.
    if !b0 && l0 {
        or8(m, flags, 8)?;
        and8(m, latch, 0xfe)?;
    } else {
        and8(m, flags, 0xf7)?;
        if b0 {
            or8(m, latch, 1)?;
        } else {
            and8(m, latch, 0xfe)?;
        }
    }
    // Bit 6: bit 4 newly set; bit 7: bit 4 released; latch bit 4 follows.
    if b4 && !l4 {
        or8(m, flags, 0x40)?;
    } else {
        and8(m, flags, 0xbf)?;
    }
    if !b4 && l4 {
        or8(m, flags, 0x80)?;
        let v = m.u16(latch)?;
        m.set_u16(latch, v & 0xffef)?;
    } else {
        and8(m, flags, 0x7f)?;
        if b4 {
            or8(m, latch, 0x10)?;
        } else {
            let v = m.u16(latch)?;
            m.set_u16(latch, v & 0xffef)?;
        }
    }
    if m.u8(state)? & 0x10 != 0 {
        and8(m, flags, 0xf0)?;
        if b0 {
            or8(m, state, 0x10)?;
        } else {
            let v = m.u16(state)?;
            m.set_u16(state, v & 0xffef)?;
        }
    }
    if m.u8(state)? & 0x20 != 0 {
        and8(m, flags, 0x0f)?;
        if b4 {
            let v = m.u16(state)?;
            m.set_u16(state, v | 0x20)?;
        } else {
            and8(m, state, 0xdf)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
