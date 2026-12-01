//! The player notice `0x0012b850` sends in the campaign after it records a
//! BSP switch request: `0x0024cdaf` clears the HUD messages, the text for
//! string id `0xf0006a3` (a cancel) or `0x110006a2` (a request) is looked up
//! in the HUD globals' `unic` (`0x001a0180`, `0x001a0350`, `0x00140440`),
//! and `0x0024cbee` puts it in the first signed-in local user's message list
//! (`0x0024ccdb` picks the slot). The text is not sent when the lookup
//! finds nothing (docs/formats/hs/hs_vm.md, "Builtins in Rust").

use guest_layout::memory::{GuestMemory, MemFault};

/// The users' HUD states (`[0x005023f4]`), `0x4e0` a user.
const HUDS: u32 = 0x0050_23f4;
const HUD_LEN: u32 = 0x4e0;
/// Message slots: four of `0x88` from the user's `+0`; a slot's tick at
/// `+0`, text at `+4` (63 units), used byte `+0x82`, order `+0x83`, `+0x84`
/// and `+0x85`.
const SLOTS: u32 = 4;
const SLOT_LEN: u32 = 0x88;
const USED: u32 = 0x82;
/// The order byte, from the first user's state, that notices share with the
/// timed line.
const ORDER: u32 = 0x1385;
/// A user's `+0x44e` byte, cleared by an insert.
const FADE: u32 = 0x44e;
/// The units an insert keeps, then the zero (`0x0013fac0` with 63).
const UNITS: usize = 62;
/// The local users' controls (`[0x004e8c20] + 0xc`), a dword each.
const CONTROLS: u32 = 0x004e_8c20;
/// The HUD's scenario globals (`[0x00510c94]`): its `unic` tag handle at
/// `+0x3fc`.
const SCENARIO_HUD: u32 = 0x0051_0c94;
const STRINGS: u32 = 0x3fc;
/// The game's language index, `-1` before the first lookup.
const LANGUAGE: u32 = 0x0047_ff38;
/// The tag table, the locale tables (`+0xe` entries of `0x1c` bytes, one a
/// language) and the game time.
const TAGS: u32 = 0x004e_3b44;
const LOCALES: u32 = 0x004e_034c;
const GAME_TIME: u32 = 0x0051_0c54;

/// The string id of a notice: the cancel (`0x0012b87d`) or a request.
pub(super) fn notice_id(pending: u8) -> u32 {
    if pending == 0 { 0x0f00_06a3 } else { 0x1100_06a2 }
}

/// `0x0012b850`'s notice for a request with pending byte `pending`.
pub(super) fn send(m: &mut dyn GuestMemory, pending: u8) -> Result<(), MemFault> {
    clear_messages(m)?;
    let user = first_user(m)?;
    let text = lookup(m, notice_id(pending))?;
    insert(m, user, &text)
}

/// `0x0024cdaf`: every message slot of every user is free.
fn clear_messages(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let huds = m.u32(HUDS)?;
    for user in 0..SLOTS {
        for slot in 0..SLOTS {
            m.set_u8(slot_at(huds, user, slot) + USED, 0)?;
        }
    }
    Ok(())
}

fn slot_at(huds: u32, user: u32, slot: u32) -> u32 {
    huds.wrapping_add(user * HUD_LEN).wrapping_add(slot * SLOT_LEN)
}

/// `0x0012b8b4`..`0x0012b8d0`: the first user whose control dword is not
/// -1, or -1.
fn first_user(m: &dyn GuestMemory) -> Result<u32, MemFault> {
    let controls = m.u32(CONTROLS)?.wrapping_add(0xc);
    for user in 0..SLOTS {
        if m.u32(controls.wrapping_add(user * 4))? != u32::MAX {
            return Ok(user);
        }
    }
    Ok(u32::MAX)
}

/// `0x001a0180`, `0x001a0350`: string `id` of the HUD's `unic` in the
/// game's language, as at most 62 UTF-16 units. Empty (the buffer left
/// zero) with no `unic`, no loaded table or no language chosen yet.
fn lookup(m: &dyn GuestMemory, id: u32) -> Result<Vec<u16>, MemFault> {
    let hud = m.u32(SCENARIO_HUD)?;
    if hud == 0 {
        return Ok(Vec::new());
    }
    let handle = m.u32(hud.wrapping_add(STRINGS))?;
    if handle == u32::MAX {
        return Ok(Vec::new());
    }
    let language = m.u32(LANGUAGE)?;
    if language == u32::MAX {
        // `0x001a0188` asks the kernel (`XGetLanguage`) and caches it.
        logging::gap!((), "bsp switch notice: the game's language is not chosen: XGetLanguage is not asked from the tick; no notice is sent");
        return Ok(Vec::new());
    }
    let entry = m.u32(TAGS)?.wrapping_add((handle & 0xffff) << 4);
    let data = m.u32(entry.wrapping_add(8))?;
    let range = data.wrapping_add(0x10).wrapping_add(language.wrapping_mul(4));
    let start = i32::from(m.u16(range)? as i16);
    let count = i32::from(m.u16(range.wrapping_add(2))? as i16);
    let table = m.u32(LOCALES)?.wrapping_add(language.wrapping_add(0xe).wrapping_mul(0x1c));
    if m.u8(table.wrapping_add(0x18))? == 0 {
        return Ok(Vec::new());
    }
    let at = find(m, table, start, count, id)?;
    decode(m, at)
}

/// The empty string `0x001a02d0` answers when the id is not in range.
const EMPTY: u32 = 0x0043_e5e1;

/// `0x001a02d0`: the address of the string with `id` among the table's
/// rows `start..start + count` (rows `[+0] id, [+4] offset`, `8` bytes,
/// `[+8]` rows, the blob at `[+4]`), skipping rows outside the table.
fn find(m: &dyn GuestMemory, table: u32, start: i32, count: i32, id: u32) -> Result<u32, MemFault> {
    let rows = m.u32(table)?;
    let blob = m.u32(table.wrapping_add(4))?;
    let total = m.i32(table.wrapping_add(8))?;
    let end = start.wrapping_add(count);
    let mut row = start;
    while row < end {
        if row >= 0 && row <= total.wrapping_sub(1) {
            let at = rows.wrapping_add((row as u32).wrapping_mul(8));
            if m.u32(at)? == id {
                return Ok(m.u32(at.wrapping_add(4))?.wrapping_add(blob));
            }
        }
        row += 1;
    }
    Ok(EMPTY)
}

/// `0x00140440` (up to `0x100` units), then the copy `0x003207ed` stops at
/// the first zero unit; the insert keeps [`UNITS`]. A byte that does not
/// start a sequence, or a sequence with a bad continuation byte, is skipped
/// with no unit; a sequence stores the low 16 bits of its value.
fn decode(m: &dyn GuestMemory, mut at: u32) -> Result<Vec<u16>, MemFault> {
    let mut out = Vec::new();
    while m.u8(at)? != 0 && out.len() < 0x100 {
        let first = u32::from(m.u8(at)?);
        let (width, mut value) = match first {
            0..=0x7f => (1, first),
            _ if first & 0xe0 == 0xc0 => (2, first & 0x1f),
            _ if first & 0xf0 == 0xe0 => (3, first & 0x0f),
            _ if first & 0xf8 == 0xf0 => (4, first & 0x07),
            _ => {
                at = at.wrapping_add(1);
                continue;
            }
        };
        let mut good = true;
        for i in 1..width {
            let byte = u32::from(m.u8(at.wrapping_add(i))?);
            value = value << 6 | byte & 0x3f;
            good &= byte & 0xc0 == 0x80;
        }
        at = at.wrapping_add(if good { width } else { 1 });
        if good {
            out.push(value as u16);
        }
    }
    if let Some(zero) = out.iter().position(|&u| u == 0) {
        out.truncate(zero);
    }
    out.truncate(UNITS);
    Ok(out)
}

/// `0x0024ccdb(hud, 0, 0)`: a free slot, else the one with the least tick
/// (the first, on a tie), marked free.
fn pick_slot(m: &mut dyn GuestMemory, hud: u32) -> Result<u32, MemFault> {
    let (mut least, mut chosen) = (0x7fff_ffff, 0);
    for slot in 0..SLOTS {
        let at = hud.wrapping_add(slot * SLOT_LEN);
        if m.u8(at.wrapping_add(USED))? == 0 {
            return Ok(at);
        }
        let tick = m.i32(at)?;
        if least > tick {
            least = tick;
            chosen = slot;
        }
    }
    let at = hud.wrapping_add(chosen * SLOT_LEN);
    m.set_u8(at.wrapping_add(USED), 0)?;
    Ok(at)
}

/// `0x0024cbee`: user `user` (-1 for none) gets `text`, if it is not
/// empty, in a slot stamped with the game tick and the next order byte.
fn insert(m: &mut dyn GuestMemory, user: u32, text: &[u16]) -> Result<(), MemFault> {
    if user == u32::MAX || text.is_empty() {
        return Ok(());
    }
    let huds = m.u32(HUDS)?;
    let state = huds.wrapping_add(user.wrapping_mul(HUD_LEN));
    let slot = pick_slot(m, state)?;
    for (i, &unit) in text.iter().chain(&[0]).enumerate() {
        m.set_u16(slot.wrapping_add(4 + 2 * i as u32), unit)?;
    }
    for i in text.len() + 1..=UNITS {
        m.set_u16(slot.wrapping_add(4 + 2 * i as u32), 0)?;
    }
    let tick = m.u32(m.u32(GAME_TIME)?.wrapping_add(8))?;
    m.set_u32(slot, tick)?;
    m.set_u8(slot.wrapping_add(USED), 1)?;
    m.set_u8(slot.wrapping_add(0x84), 0)?;
    m.set_u8(slot.wrapping_add(0x85), 0)?;
    let order = huds.wrapping_add(ORDER);
    let value = m.u8(order)?;
    m.set_u8(slot.wrapping_add(0x83), value)?;
    m.set_u8(order, value.wrapping_add(1))?;
    m.set_u8(state.wrapping_add(FADE), 0)
}

#[cfg(test)]
mod tests;
