//! The first-person slot's three events, read from `h2 disasm`: the slot
//! channel event `0x166992` ([`channel_event`]), the tag event-list
//! interpreter `0x16e5e0` ([`tag_event`]) and the slot state event
//! `0x1776e0` ([`state_event`]). What they still call is declared in
//! [`GUEST_CALLS`] (and [`super::row::CALLEES`]).
//!
//! ## `0x166992(eax event; user, slot, on)`, `ret 0xc`
//!
//! `S` is the slot ([`slot::slot_at`]), `kind` is `S+0x84` and `D` the data
//! of the tag of the slot's weapon (`S+4`).
//!
//! | Step | Guest | Calls |
//! |---|---|---|
//! | 1 | the block's unit (`F+4`) or the slot's state (`S+4`) `-1`: the end | |
//! | 2 | the event against `kind` ([`stands_down`]): `0x5000024` with the same kind, `0x6000006` with the same kind and `D+0x12c` bit 17, `0x8000063` and `0x9000062` with any kind but `0x400000c` and `0x600005f`, `0x1000006e` with the same kind, and `-1`: the end | [`seat_id`](super::slot::seat_id) |
//! | 3 | the blend seconds for the event ([`seconds`]): the default `[0x4454e4]`, the bound `[0x45dcd0]` or `0` | |
//! | 4 | the events that reset the blend timer ([`resets_blend`]): its bytes `S+0x6c`, `+0x6d`, `+0x6f` to 0 (`166cb0`) | |
//! | 5 | seconds above 0: the track blend (`166c39`, [`finish::blend_track`]) | |
//! | 6 | the manager's transition install for the event (`1cd070`, Rust in [`crate::animation_manager`]: the manager `S+8`; the words `0x7000101`, the seat id, `0x7000001` and the event, the flags `0x82` and the setup flags `0x3f`, or for a seat id of `0x400054b` `0x103f` in slot 0 and `0x203f` in the others) | none |
//! | 7 | installed and `on`: a sound held at `S+0x1008` (its kind word `S+0x100c`) is stopped and cleared | `126360` |
//!
//! `166561` is [`super::slot::seat_id`]. The kind word is read as `movsx`,
//! so the guest's test against `0xb00006d` never matches (kept as is).
//!
//! ## `0x16e5e0(list; edi mode)`, `ret 4`
//!
//! The list is `{count, records}`, eight bytes a record `{i16 type, i16
//! index, u32 tag}`. The jump table `0x16e748` has nine cases; a type above
//! 8 (unsigned) calls nothing. The answer is every call's `al` anded
//! together; a case that does not call counts as true.
//!
//! | Type | `mode` skips | Call (what it is given) |
//! |---|---|---|
//! | 0 | 1 | bitmap request `12cc10` (`eax = [D+0x48] + 0x74 * index`; mode 2 is the preload `3bcb0`, not declared on the first-person row: it is the observer's) |
//! | 1 | | `16ea60(tag)`, `ret 4` |
//! | 2 | | `16e950(eax tag; mode)`, `ret 4` |
//! | 3 | | `12dcb0(esi = [D+0xa0] + 0xb0 * index + 0x28)` |
//! | 4 | 3 | `16e770(eax tag, ecx index)` |
//! | 5 | | `16e890(edx index)` |
//! | 6 | | `16e8f0(edx index)` |
//! | 7 | 1 | `16e7b0(index)`, `ret 4` (`edx` too) |
//! | 8 | 1 | `16e820(index)`, `ret 4` (`eax` too) |
//!
//! ## `0x1776e0(user, id, on)`, `ret 0xc`
//!
//! Walks the used entries of the datum array `[0x4ea93c]` (`0x190` bytes
//! each; the first by `16bc00`, the next by the bitmap at `+0x48`):
//!
//! | `on` | Entry `E` | Does |
//! |---|---|---|
//! | set | `E+0x48 == id` and bit 7 of byte `E+2` | `E+0x58 = user`, `178360(eax handle, ecx -1; id, user, 0, 0)` |
//! | clear | `E+0x58 == user` and `E+0x48 == id` | for each of the tag's `[D+0xc]` chains (`E+0x7c + 4 j`) of the second array `[0x4ea938]` (`0x3c` bytes an entry, flags word `+2`, next `+4`): an entry with flag `0x8000` is deleted (`16ba40(eax handle, edx array)`) and the link takes its next; the others are walked past. Then `E+0x58 = -1` |

use guest_layout::entry::{EntryError, GuestCall};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_players::seats::first_person::PoseBlend;

use super::slot::slot_at;
use crate::animation_manager::{Manager, Transition};
use super::{Host, blend, finish, leaves, object_of};

const NONE: u32 = u32::MAX;

/// The sound stop `0x126360` (`ebx` the sound handle).
pub const SOUND_STOP: u32 = 0x0012_6360;
/// The state entry's start `0x178360(eax handle, ecx -1; id, user, 0, 0)`, `ret 0x10`.
pub const STATE_START: u32 = 0x0017_8360;
/// The datum delete `0x16ba40(eax handle, edx array)`.
pub const DATUM_DELETE: u32 = 0x0016_ba40;
/// The bitmap request `0x12cc10(eax)`.
pub const PREDICT_BITMAP: u32 = 0x0012_cc10;
/// `0x16ea60(tag)`, `ret 4`.
pub const PREDICT_MODEL: u32 = 0x0016_ea60;
/// `0x12dcb0(esi)`.
pub const PREDICT_BLOCK: u32 = 0x0012_dcb0;
/// `0x16e770(eax tag, ecx index)`.
pub const PREDICT_INSTANCE: u32 = 0x0016_e770;
/// `0x16e7b0(index)`, `ret 4`.
pub const PREDICT_LIGHTMAP_A: u32 = 0x0016_e7b0;
/// `0x16e820(index)`, `ret 4`.
pub const PREDICT_LIGHTMAP_B: u32 = 0x0016_e820;
/// `0x16e890(edx index)`.
pub const PREDICT_GEOMETRY_A: u32 = 0x0016_e890;
/// `0x16e8f0(edx index)`.
pub const PREDICT_GEOMETRY_B: u32 = 0x0016_e8f0;
/// `0x16e950(eax tag; mode)`, `ret 4`.
pub const PREDICT_TAG: u32 = 0x0016_e950;

/// What the three events call in the guest, less the manager's own
/// ([`crate::animation_manager::GUEST_CALLS`]).
pub const GUEST_CALLS: &[u32] = &[
    SOUND_STOP, STATE_START, DATUM_DELETE, PREDICT_BITMAP, PREDICT_MODEL, PREDICT_BLOCK,
    PREDICT_INSTANCE, PREDICT_LIGHTMAP_A, PREDICT_LIGHTMAP_B, PREDICT_GEOMETRY_A, PREDICT_GEOMETRY_B,
    PREDICT_TAG,
];

/// The guest frames, for the stack the callees keep below.
const CHANNEL_FRAME: u32 = 0x20;
const TAG_FRAME: u32 = 0x14;
const STATE_FRAME: u32 = 0x24;

const SECONDS_DEFAULT: u32 = 0x0044_54e4;
const SECONDS_BOUND: u32 = 0x0045_dcd0;

/// The blend seconds an event blends its track over.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Seconds {
    Default,
    Bound,
    Zero,
}

/// Step 2: the event is dropped (`166a68`, `166a6b`, `166a6e`, `166bb8`).
pub fn stands_down(event: u32, kind: u32, flags: u32) -> bool {
    match event {
        0x0500_0024 => kind == 0x0500_0024,
        0x0600_0006 => kind == 0x0600_0006 && flags >> 17 & 1 != 0,
        0x0800_0063 | 0x0900_0062 => kind != 0x0400_000c && kind != 0x0600_005f,
        0x1000_006e => kind == 0x1000_006e,
        _ => event == NONE,
    }
}

/// Step 3, the compare tree `166a74..166b2e` and `166bbf..166c27`
/// (signed, as the guest's `jg`, `jle`, `jge`).
pub fn seconds(event: u32) -> Seconds {
    let e = event as i32;
    if e > 0x0b00_05b1 {
        match event {
            0x0c00_0064 | 0x0c00_0073 | 0x0c00_05ae => Seconds::Bound,
            _ if e <= 0x0e00_0606 => Seconds::Default,
            _ if e <= 0x0e00_060a => Seconds::Bound,
            0x1000_006e => Seconds::Zero,
            _ => Seconds::Default,
        }
    } else if e == 0x0b00_05b1 {
        Seconds::Zero
    } else if e > 0x0900_006b {
        match event {
            0x0a00_0066 => Seconds::Zero,
            0x0b00_0065 => Seconds::Bound,
            _ => Seconds::Default,
        }
    } else if e >= 0x0900_006a {
        Seconds::Zero
    } else if event == 0x0500_000a {
        Seconds::Bound
    } else if event == 0x0500_0024 {
        Seconds::Zero
    } else if e <= 0x0600_0005 {
        Seconds::Default
    } else if e <= 0x0600_0007 {
        Seconds::Zero
    } else {
        Seconds::Default
    }
}

/// Step 4, the tree `166afd..166c27`: the events that clear the blend timer.
pub fn resets_blend(event: u32) -> bool {
    let e = event as i32;
    if e > 0x0c00_0075 {
        event == 0x0c00_0077 || (e > 0x0e00_0606 && (e <= 0x0e00_060a || event == 0x1000_006e))
    } else {
        matches!(event, 0x0c00_0075 | 0x0500_000a | 0x0500_0024 | 0x0c00_0073)
    }
}

/// `0x166992(eax event; user, slot, on)`.
pub async fn channel_event(cx: &impl Host, below: u32, event: u32, user: u32, slot: u32, on: u8) -> Result<(), EntryError> {
    let below = below.wrapping_add(CHANNEL_FRAME);
    let s = cx.read(|m| slot_at(m, user, slot))?;
    let unit = cx.read(|m| m.u32(m.u32(super::BLOCK)?.wrapping_add(user.wrapping_mul(super::USER_SIZE)).wrapping_add(4)))?;
    if unit == NONE {
        return Ok(());
    }
    let state = cx.read(|m| m.u32(s.wrapping_add(4)))?;
    if state == NONE {
        return Ok(());
    }
    let kind = cx.read(|m| m.u32(s.wrapping_add(0x84)))?;
    let tag = cx.read(|m| m.u32(object_of(m, state)?))?;
    let def = cx.read(|m| leaves::tag_data(m, tag))?;
    let seat = super::slot::seat_id(cx, user)?;
    let flags = if event == 0x0600_0006 { cx.read(|m| m.u32(def.wrapping_add(0x12c)))? } else { 0 };
    if stands_down(event, kind, flags) {
        return Ok(());
    }
    let seconds = match seconds(event) {
        Seconds::Default => cx.read(|m| m.u32(SECONDS_DEFAULT))?,
        Seconds::Bound => cx.read(|m| m.u32(SECONDS_BOUND))?,
        Seconds::Zero => 0,
    };
    if resets_blend(event) {
        cx.write(|m| blend::write(m, s.wrapping_add(0x6c), PoseBlend::default()))?;
    }
    if f32::from_bits(seconds) > 0.0 {
        cx.write(|m| finish::blend_track(m, user, slot, seconds))?;
    }
    let install = if seat == 0x0400_054b { if slot != 0 { 0x203f } else { 0x103f } } else { 0x3f };
    let installed = Manager(s.wrapping_add(8))
        .install_transition(
            cx,
            below,
            Transition { words: [0x0700_0101, seat, 0x0700_0001, event], flags: 0x82, setup: install },
        )
        .await?;
    if !installed || on == 0 {
        return Ok(());
    }
    let (held, kind) = (s.wrapping_add(0x1008), s.wrapping_add(0x100c));
    let handle = cx.read(|m| m.u32(held))?;
    if handle == NONE || cx.read(|m| m.u16(kind))? as i16 as i32 == 0x0b00_006d {
        return Ok(());
    }
    cx.call(GuestCall::new(SOUND_STOP).reserve(below).ebx(handle).esi(held).edi(kind)).await?;
    cx.write(|m| -> Result<(), MemFault> {
        m.set_u32(held, NONE)?;
        m.set_u16(kind, 0xffff)
    })?;
    Ok(())
}

/// `0x16e5e0(list; edi mode)`: the answer is `al`.
pub async fn tag_event(cx: &impl Host, below: u32, list: u32, mode: u32) -> Result<bool, EntryError> {
    let below = below.wrapping_add(TAG_FRAME);
    let word = mode & 0xffff;
    let r32 = |a: u32| cx.read(|m| m.u32(a));
    let mut ok = true;
    let mut i = 0u32;
    if (r32(list)? as i32) <= 0 {
        return Ok(true);
    }
    loop {
        let rec = r32(list.wrapping_add(4))?.wrapping_add(i.wrapping_mul(8));
        let kind = cx.read(|m| m.u16(rec))? as i16 as i32 as u32;
        let index = cx.read(|m| m.u16(rec.wrapping_add(2)))? as i16 as i32 as u32;
        let tag = r32(rec.wrapping_add(4))?;
        let call = |target: u32| GuestCall::new(target).reserve(below).edi(mode);
        let table = r32(super::slot::TAGS)?;
        // `Some(al)` for a case that calls, `None` for one that does not.
        let al = if kind > 8 {
            None
        } else {
            match kind {
                0 => {
                    if word == 1 {
                        None
                    } else if word == 2 {
                        panic!("the tag event's mode 2 (the bitmap preload 0x3bcb0) is the observer's, not the first-person row's")
                    } else {
                        let def = cx.read(|m| leaves::tag_data(m, tag))?;
                        let at = index.wrapping_mul(0x74).wrapping_add(r32(def.wrapping_add(0x48))?);
                        Some(cx.call(call(PREDICT_BITMAP).eax(at).ecx(table).edx(def)).await?.eax)
                    }
                }
                1 => Some(cx.call(call(PREDICT_MODEL).eax(tag).args([tag])).await?.eax),
                2 => Some(cx.call(call(PREDICT_TAG).eax(tag).args([mode])).await?.eax),
                3 => {
                    let def = cx.read(|m| leaves::tag_data(m, tag))?;
                    let at = index.wrapping_mul(0xb0).wrapping_add(r32(def.wrapping_add(0xa0))?).wrapping_add(0x28);
                    Some(cx.call(call(PREDICT_BLOCK).esi(at).ecx(def).edx(table)).await?.eax)
                }
                4 => {
                    if word == 3 {
                        None
                    } else {
                        Some(cx.call(call(PREDICT_INSTANCE).eax(tag).ecx(index)).await?.eax)
                    }
                }
                5 => Some(cx.call(call(PREDICT_GEOMETRY_A).edx(index)).await?.eax),
                6 => Some(cx.call(call(PREDICT_GEOMETRY_B).edx(index)).await?.eax),
                7 => {
                    if word == 1 {
                        None
                    } else {
                        Some(cx.call(call(PREDICT_LIGHTMAP_A).edx(index).args([index])).await?.eax)
                    }
                }
                _ => {
                    if word == 1 {
                        None
                    } else {
                        Some(cx.call(call(PREDICT_LIGHTMAP_B).eax(index).args([index])).await?.eax)
                    }
                }
            }
        };
        // `bl` is 1 unless the case called; `al` is its answer.
        let bl = al.is_none_or(|a| a & 0xff != 0);
        ok = ok && bl;
        i = i.wrapping_add(1);
        if (i as i32) >= r32(list)? as i32 {
            break;
        }
    }
    Ok(ok)
}

/// A datum array's header: the size `+0x24`, the count `+0x38`, the data `+0x44` and the bitmap `+0x48`.
struct Datum(u32);

impl Datum {
    /// `0x16bc00(array; edx from)`, and the loop at `1778ad`: the handle of the
    /// first used slot at or after `from`, or `-1`.
    fn next(&self, m: &dyn GuestMemory, from: u32) -> Result<u32, MemFault> {
        let a = self.0;
        let count = m.u32(a.wrapping_add(0x38))? as i32;
        let from = from as i32;
        if from < 0 || from >= count {
            return Ok(NONE);
        }
        let bits = m.u32(a.wrapping_add(0x48))?;
        for i in from..count {
            if m.u32(bits.wrapping_add(((i >> 5) as u32).wrapping_mul(4)))? & (1u32 << (i & 0x1f)) != 0 {
                let salt = m.u16(m.u32(a.wrapping_add(0x44))?.wrapping_add(m.u32(a.wrapping_add(0x24))?.wrapping_mul(i as u32)))? as i16;
                return Ok(((salt as i32 as u32) << 16) | i as u32);
            }
        }
        Ok(NONE)
    }
}

const ARRAY: u32 = 0x004e_a93c;
const LINKS: u32 = 0x004e_a938;

/// `0x1776e0(user, id, on)`.
pub async fn state_event(cx: &impl Host, below: u32, user: u32, id: u32, on: u8) -> Result<(), EntryError> {
    let below = below.wrapping_add(STATE_FRAME);
    let r32 = |a: u32| cx.read(|m| m.u32(a));
    let mut handle = cx.read(|m| Datum(m.u32(ARRAY)?).next(m, 0))?;
    while handle != NONE {
        let array = r32(ARRAY)?;
        let index = handle & 0xffff;
        let e = r32(array.wrapping_add(0x44))?.wrapping_add(index.wrapping_mul(0x190));
        if on != 0 {
            if r32(e.wrapping_add(0x48))? == id && cx.read(|m| m.u8(e.wrapping_add(2)))? >> 7 & 1 != 0 {
                cx.write(|m| m.set_u32(e.wrapping_add(0x58), user))?;
                cx.call(GuestCall::new(STATE_START).reserve(below).eax(handle).ecx(NONE).args([id, user, 0, 0])).await?;
            }
        } else if r32(e.wrapping_add(0x58))? == user && r32(e.wrapping_add(0x48))? == id {
            let entry_tag = r32(e.wrapping_add(4))?;
            let def = cx.read(|m| leaves::tag_data(m, entry_tag))?;
            let chains = r32(def.wrapping_add(0xc))? as i32;
            let mut j = 0u32;
            while (j as i32) < chains {
                let mut at = e.wrapping_add(0x7c).wrapping_add(j.wrapping_mul(4));
                if r32(at)? != NONE {
                    loop {
                        let link = r32(at)?;
                        let links = r32(LINKS)?;
                        let rec = r32(links.wrapping_add(0x44))?.wrapping_add((link & 0xffff).wrapping_mul(0x3c));
                        let flags = cx.read(|m| m.u16(rec.wrapping_add(2)))?;
                        if flags != 0xffff && flags & 0x8000 != 0 {
                            let next = r32(rec.wrapping_add(4))?;
                            crate::effect_seen::record_change(crate::effect_seen::Change::Freed {
                                handle: link,
                                caller: crate::effect_seen::STATE_CLEAR,
                            });
                            cx.call(GuestCall::new(DATUM_DELETE).reserve(below).eax(link).edx(links).edi(next)).await?;
                            cx.write(|m| m.set_u32(at, next))?;
                        } else {
                            at = rec.wrapping_add(4);
                        }
                        if r32(at)? == NONE {
                            break;
                        }
                    }
                }
                j += 1;
                // The guest re-reads the tag's chain count each time.
                if (j as i32) >= r32(def.wrapping_add(0xc))? as i32 {
                    break;
                }
            }
            cx.write(|m| m.set_u32(e.wrapping_add(0x58), NONE))?;
        }
        handle = cx.read(|m| Datum(m.u32(ARRAY)?).next(m, index.wrapping_add(1)))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_event_stands_down_against_its_own_kind() {
        assert!(stands_down(0x0500_0024, 0x0500_0024, 0));
        assert!(!stands_down(0x0500_0024, 0x0400_000c, 0));
        assert!(stands_down(0x0600_0006, 0x0600_0006, 1 << 17));
        assert!(!stands_down(0x0600_0006, 0x0600_0006, 0));
        assert!(!stands_down(0x0800_0063, 0x0400_000c, 0));
        assert!(stands_down(0x0900_0062, 0x0300_0001, 0));
        assert!(stands_down(0x1000_006e, 0x1000_006e, 0));
        assert!(stands_down(NONE, 0, 0));
        assert!(!stands_down(0x0400_0001, 0, 0));
    }

    #[test]
    fn the_blend_seconds_follow_the_guest_tree() {
        assert_eq!(seconds(0x0b00_05b1), Seconds::Zero);
        assert_eq!(seconds(0x0900_006a), Seconds::Zero);
        assert_eq!(seconds(0x0500_000a), Seconds::Bound);
        assert_eq!(seconds(0x0500_0024), Seconds::Zero);
        assert_eq!(seconds(0x0600_0007), Seconds::Zero);
        assert_eq!(seconds(0x0600_0008), Seconds::Default);
        assert_eq!(seconds(0x0b00_0065), Seconds::Bound);
        assert_eq!(seconds(0x0c00_0073), Seconds::Bound);
        assert_eq!(seconds(0x0e00_0606), Seconds::Default);
        assert_eq!(seconds(0x0e00_060a), Seconds::Bound);
        assert_eq!(seconds(0x1000_006e), Seconds::Zero);
    }

    #[test]
    fn the_blend_timer_resets_on_its_events() {
        for e in [0x0c00_0075, 0x0c00_0077, 0x0500_000a, 0x0500_0024, 0x0c00_0073, 0x0e00_0607, 0x1000_006e] {
            assert!(resets_blend(e), "{e:#x}");
        }
        for e in [0x0c00_0076, 0x0e00_0606, 0x0400_0001, 0x1000_006f] {
            assert!(!resets_blend(e), "{e:#x}");
        }
    }
}
