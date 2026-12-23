//! The weapon group's leaf queries as typed entries (docs/engine/
//! lifted-to-rust-map.md, slice K), over `sim_objects::weapon::leaves`.
//! Each reads the guest memory the lifted body read, through the entry's
//! `Cx`, and answers the `eax` retail leaves (the kernels say which bytes
//! of it are the leftovers of the body's last instruction).
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `101240`, `101300` | `eax` weapon | flags `+12c` bit 3, bit 28 |
//! | `101280` | `eax` weapon | `ax` the word at `+290` |
//! | `1012c0` | `ecx` weapon | `al` the byte `+12f`, bit 0 |
//! | `101340` | `ecx` weapon | flags bit 18 |
//! | `101380`, `1013e0` | `ecx` weapon | flags bit 20, 21; game mode 2 asks `159d40` |
//! | `101440` | `ecx` weapon | flags bit 6, or body state 5 to 10 |
//! | `101640` | `eax` weapon | flags bit 22 or 23 |
//! | `100fd0` | `eax` weapon | the word at `+1fe` above 0 |
//! | `101e80` | `eax` weapon | nothing held |
//! | `1029d0` | `eax` weapon, stack: index | the trigger's state is 2 |
//! | `100f00` | `eax` weapon | not hot, no unfinished trigger |
//! | `101ec0` | `eax` weapon | the holder, or the weapon |
//! | `101f50` | `esi` weapon | the holder's slot, or none |
//! | `101b10` | `ecx` index, `edx` weapon | the barrel's effect |
//!
//! The objects and the tag table are read from the arena
//! (`[[0x4e0300] + 0x44] + slot * 12 + 8`, `[0x4e3b44] + tag * 16 + 8`),
//! which the walk's callouts keep current, as `sim_biped_leaves` does.
//! `159d40`, the game-state test the mode leaves ask, is one more entry here
//! (`leaves::game_state_test` over the game engine globals), and the mode
//! leaves run it as a function, with no guest call.

use guest_layout::datum::layout::DATA;
use guest_layout::entry::{Cx, EntryFuture, EntryResult, Ret};
use guest_layout::memory::GuestMemory;
use guest_layout::points;
use guest_layout::Fault;
use hooks::Builder;
use sim_objects::weapon::leaves::{self, Mode};

/// The label of the entries.
pub const LABEL: &str = "weapon leaves: typed";

/// The game engine globals' mode and flag words `159d40` reads.
const STATE_MODE: u32 = 0x180;
const STATE_WORD: u32 = 0x22c;
/// The constant `100f00` compares the heat with.
const ONE: u32 = 0x0045_dbc0;
/// The game globals' mode word.
const GAME_MODE: u32 = 8;

/// The points whose lifted bodies these replace.
pub const REPLACED: [&points::Point; 17] = [
    &points::WEAPON_DEF_FLAG_3,
    &points::WEAPON_DEF_WORD_290,
    &points::WEAPON_DEF_BYTE_FLAG,
    &points::WEAPON_DEF_FLAG_28,
    &points::WEAPON_DEF_FLAG_18,
    &points::WEAPON_DEF_FLAG_20,
    &points::WEAPON_DEF_FLAG_21,
    &points::WEAPON_FLAG_OR_STATE,
    &points::WEAPON_DEF_FLAG_22_23,
    &points::WEAPON_DEF_COUNT_POSITIVE,
    &points::WEAPON_IDLE_HOLD,
    &points::WEAPON_TRIGGER_IS_TWO,
    &points::WEAPON_HEAT_READY,
    &points::WEAPON_HOLDER,
    &points::WEAPON_HOLDER_SLOT,
    &points::WEAPON_BARREL_EFFECT,
    &points::GAME_STATE_TEST,
];

fn read<T>(cx: &Cx, what: &str, f: impl FnOnce(&dyn GuestMemory) -> Result<T, Fault>) -> T {
    cx.read(f).unwrap_or_else(|e| panic!("weapon leaves: {what}: {e:?}"))
}

/// The body of `object`: `[[objects] + 0x44] + (object & ffff) * 12 + 8`.
fn body(m: &dyn GuestMemory, object: u32) -> Result<u32, Fault> {
    let array = m.u32(points::OBJECTS.base)?;
    let data = m.u32(array.wrapping_add(DATA))?;
    m.u32(data.wrapping_add((object & 0xffff) * 12).wrapping_add(8))
}

/// The header's flag byte of `object`: `[data + slot * 12 + 2]`.
fn header_flags(m: &dyn GuestMemory, object: u32) -> Result<u8, Fault> {
    let array = m.u32(points::OBJECTS.base)?;
    let data = m.u32(array.wrapping_add(DATA))?;
    m.u8(data.wrapping_add((object & 0xffff) * 12).wrapping_add(2))
}

/// The tag's definition: `[[tags] + (tag & ffff) * 16 + 8]`.
fn definition_of(m: &dyn GuestMemory, tag: u32) -> Result<u32, Fault> {
    let entries = m.u32(points::TAG_ENTRIES.base)?;
    m.u32(entries.wrapping_add((tag & 0xffff) << 4).wrapping_add(8))
}

/// The definition of `object`'s body.
fn definition(m: &dyn GuestMemory, object: u32) -> Result<u32, Fault> {
    definition_of(m, m.u32(body(m, object)?)?)
}

/// The definition's flags `+12c`.
fn flags(m: &dyn GuestMemory, object: u32) -> Result<u32, Fault> {
    m.u32(definition(m, object)?.wrapping_add(0x12c))
}

/// `101240 (weapon: eax)`: flags bit 3.
pub async fn def_flag_3(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let f = read(&cx, "101240", |m| flags(m, object));
    Ok(Ret::new(leaves::flag(f, 3), 0))
}

/// `101300 (weapon: eax)`: flags bit 28.
pub async fn def_flag_28(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let f = read(&cx, "101300", |m| flags(m, object));
    Ok(Ret::new(leaves::flag(f, 28), 0))
}

/// `101280 (weapon: eax)`: the word at `+290`, the definition's address
/// above it.
pub async fn def_word_290(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (d, w) = read(&cx, "101280", |m| {
        let d = definition(m, object)?;
        Ok((d, m.u16(d.wrapping_add(0x290))?))
    });
    Ok(Ret::new(leaves::definition_word(d, w), 0))
}

/// `1012c0 (weapon: ecx)`: the byte `+12f`, bit 0.
pub async fn def_byte_flag(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let eax = leaves::byte_flag(e.ecx, e.eax, || {
        read(&cx, "1012c0", |m| {
            let d = definition(m, e.ecx)?;
            Ok((d, m.u8(d.wrapping_add(0x12f))?))
        })
    });
    Ok(Ret::new(eax, 0))
}

/// `101340 (weapon: ecx)`: flags bit 18.
pub async fn def_flag_18(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let eax = leaves::flag_unless_none(e.ecx, e.eax, 18, || read(&cx, "101340", |m| flags(m, e.ecx)));
    Ok(Ret::new(eax, 0))
}

/// `159d40` over the game engine globals, with `eax_in` the caller's `eax`.
fn state_test_of(cx: &Cx, what: &str, eax_in: u32) -> u32 {
    let globals = read(cx, what, |m| m.u32(points::GAME_GLOBALS.base));
    let mode = read(cx, what, |m| m.u32(globals.wrapping_add(STATE_MODE)));
    leaves::game_state_test(eax_in, mode, || read(cx, what, |m| m.u32(globals.wrapping_add(STATE_WORD))))
}

/// `159d40 () -> al`; `eax` is the caller's above its low byte.
pub async fn game_state_test(cx: Cx) -> EntryResult {
    let eax = cx.entry().eax;
    Ok(Ret::new(state_test_of(&cx, "159d40", eax), 0))
}

/// `101380` and `1013e0 (weapon: ecx)`: flags bit `shift`, and in game
/// mode 2 `159d40`'s say.
async fn flag_in_mode(cx: Cx, what: &'static str, shift: u32) -> EntryResult {
    let e = cx.entry();
    let step = leaves::flag_in_mode(
        e.ecx,
        e.eax,
        || read(&cx, what, |m| flags(m, e.ecx)),
        shift,
        || read(&cx, what, |m| m.u32(m.u32(points::GAME_GLOBALS.base)?.wrapping_add(GAME_MODE))),
    );
    let eax = match step {
        Mode::Done(eax) => eax,
        Mode::Ask { bit } => {
            leaves::mode_answer(state_test_of(&cx, "game state test 159d40", 2), bit)
        }
    };
    Ok(Ret::new(eax, 0))
}

pub async fn def_flag_20(cx: Cx) -> EntryResult {
    flag_in_mode(cx, "101380", 20).await
}

pub async fn def_flag_21(cx: Cx) -> EntryResult {
    flag_in_mode(cx, "1013e0", 21).await
}

/// `101440 (weapon: ecx)`: flags bit 6, or the body's state `+178`.
pub async fn flag_or_state(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let eax = leaves::flag_or_state(e.ecx, e.eax, || {
        read(&cx, "101440", |m| {
            let b = body(m, e.ecx)?;
            let state = m.u32(b.wrapping_add(0x178))? as i32;
            let f = m.u32(definition_of(m, m.u32(b)?)?.wrapping_add(0x12c))?;
            Ok((f, state))
        })
    });
    Ok(Ret::new(eax, 0))
}

/// `101640 (weapon: eax)`: flags bit 22 or 23.
pub async fn def_flag_22_23(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let f = read(&cx, "101640", |m| flags(m, object));
    Ok(Ret::new(leaves::either_flag(f), 0))
}

/// `100fd0 (weapon: eax)`: the word at `+1fe` above zero.
pub async fn def_count_positive(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (d, w) = read(&cx, "100fd0", |m| {
        let d = definition(m, object)?;
        Ok((d, m.u16(d.wrapping_add(0x1fe))? as i16))
    });
    Ok(Ret::new(leaves::word_positive(d, w), 0))
}

/// `101e80 (weapon: eax)`: nothing held.
pub async fn idle_hold(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (a, b, c) = read(&cx, "101e80", |m| {
        let at = body(m, object)?;
        Ok((m.u8(at.wrapping_add(0x20c))?, m.u8(at.wrapping_add(0x218))?, m.u32(at.wrapping_add(0x178))?))
    });
    Ok(Ret::new(leaves::idle(a, b, c), 0))
}

/// `1029d0 (weapon: eax, index: stack 0)`; `ret 4`.
pub async fn trigger_is_two(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let index = cx.arg(0)?;
    let state = read(&cx, "1029d0", |m| {
        let at = leaves::magazine_slot_at(body(m, object)?, index);
        m.u16(at)
    });
    Ok(Ret::new(leaves::trigger_is_two(state), 4))
}

/// `100f00 (weapon: eax)`: not hot, no unfinished trigger.
pub async fn heat_ready(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (b, tag, heat, one) = read(&cx, "100f00", |m| {
        let b = body(m, object)?;
        Ok((b, m.u32(b)?, m.f32(b.wrapping_add(0x184))?, m.f32(ONE)?))
    });
    let d = read(&cx, "100f00", |m| definition_of(m, tag));
    let word = |at: u32| read(&cx, "100f00", |m| m.u16(at)) as i16;
    let eax = leaves::ready(
        tag,
        heat,
        one,
        || read(&cx, "100f00", |m| m.u32(d.wrapping_add(0x2c0))) as i32,
        || word(read(&cx, "100f00", |m| m.u32(d.wrapping_add(0x2c4))).wrapping_add(0xa)),
        || word(b.wrapping_add(0x22c)),
        || word(b.wrapping_add(0x22a)),
    );
    Ok(Ret::new(eax, 0))
}

/// `101ec0 (weapon: eax)`: the holder, or the weapon.
pub async fn holder(cx: Cx) -> EntryResult {
    let object = cx.entry().eax;
    let (header, flags, d38, parent) = read(&cx, "101ec0", |m| {
        let b = body(m, object)?;
        let d = definition_of(m, m.u32(b)?)?;
        Ok((header_flags(m, object)?, m.u32(b.wrapping_add(4))?, m.u32(d.wrapping_add(0x38))?, m.u32(b.wrapping_add(0x14))?))
    });
    Ok(Ret::new(leaves::holder(object, header, flags, d38, parent), 0))
}

/// `101f50 (weapon: esi)`: the holder's slot, or none.
pub async fn holder_slot(cx: Cx) -> EntryResult {
    let weapon = cx.entry().esi;
    let (flags, holder) = read(&cx, "101f50", |m| {
        let b = body(m, weapon)?;
        Ok((m.u8(b.wrapping_add(0x12c))?, m.u32(b.wrapping_add(0x154))?))
    });
    let eax = leaves::slot_of(weapon, flags, holder, |i| {
        read(&cx, "101f50", |m| m.u32(body(m, holder)?.wrapping_add(0x218 + 4 * i)))
    });
    Ok(Ret::new(eax, 0))
}

/// `101b10 (index: ecx, weapon: edx)`: the barrel's effect.
pub async fn barrel_effect(cx: Cx) -> EntryResult {
    let e = cx.entry();
    let (index, weapon) = (e.ecx as i32, e.edx);
    // Retail loads the definition only past the range test.
    let eax = if !(0..2).contains(&index) {
        leaves::barrel_effect(index, 0, || unreachable!("an index out of range reads nothing"))
    } else {
        let d = read(&cx, "101b10", |m| definition(m, weapon));
        let barrels = read(&cx, "101b10", |m| m.u32(d.wrapping_add(0x2d0))) as i32;
        leaves::barrel_effect(index, barrels, || {
            read(&cx, "101b10", |m| {
                let list = m.u32(d.wrapping_add(0x2d4))?;
                m.u32(list.wrapping_add((index as u32).wrapping_mul(0xec)).wrapping_add(0x30))
            })
        })
    };
    Ok(Ret::new(eax, 0))
}

macro_rules! boxed {
    ($f:path) => {
        |cx: Cx| -> EntryFuture { Box::pin($f(cx)) }
    };
}

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: crate::typed_entries::TypedEntries = crate::typed_entries::TypedEntries {
    entries: &[(LABEL, &REPLACED)],
    calls: &[],
    install,
};

pub(crate) fn install(b: &mut Builder) {
    b.raw().implement_async(&points::WEAPON_DEF_FLAG_3, LABEL, boxed!(def_flag_3)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_WORD_290, LABEL, boxed!(def_word_290)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_BYTE_FLAG, LABEL, boxed!(def_byte_flag)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_FLAG_28, LABEL, boxed!(def_flag_28)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_FLAG_18, LABEL, boxed!(def_flag_18)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_FLAG_20, LABEL, boxed!(def_flag_20)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_FLAG_21, LABEL, boxed!(def_flag_21)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_FLAG_OR_STATE, LABEL, boxed!(flag_or_state)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_FLAG_22_23, LABEL, boxed!(def_flag_22_23)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_DEF_COUNT_POSITIVE, LABEL, boxed!(def_count_positive)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_IDLE_HOLD, LABEL, boxed!(idle_hold)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_TRIGGER_IS_TWO, LABEL, boxed!(trigger_is_two)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_HEAT_READY, LABEL, boxed!(heat_ready)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_HOLDER, LABEL, boxed!(holder)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_HOLDER_SLOT, LABEL, boxed!(holder_slot)).replaces_guest();
    b.raw().implement_async(&points::GAME_STATE_TEST, LABEL, boxed!(game_state_test)).replaces_guest();
    b.raw().implement_async(&points::WEAPON_BARREL_EFFECT, LABEL, boxed!(barrel_effect)).replaces_guest();
}

#[cfg(test)]
mod tests;
