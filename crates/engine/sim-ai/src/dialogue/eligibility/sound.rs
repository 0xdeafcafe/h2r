//! `1144a0` (`unit_can_vocalize`): whether a unit's `udlg` has a sound for a vocalization that the
//! deterministic sound bitmap does not hold back, and the sound.
//!
//! | Address | Here | What it answers |
//! |---|---|---|
//! | `1144a0` | [`unit_can_vocalize`] | the unit's sound for the vocalization, and whether it may be said |
//! | `20b5c0` | [`game_sound_deterministic_sound_delayed`] | whether the bitmap holds the sound back |
//! | `219430` | [`first_deterministic_flag_index`] | the sound's first bit, when its class keeps its sounds in the bitmap |
//! | `13e3c0` | [`ceiling_log2`] | the bits that index a count |
//!
//! All of them read the guest's tags and the bitmap; none changes state.

use crate::cx::AiCx;
use crate::dialogue::{NONE, definition, unit_dialogue};

/// The `udlg` definition's vocalizations block: the count (`+0xc`) and the address (`+0x10`), 16
/// bytes an element, the sound at `+0xc`.
const UDLG_COUNT: u32 = 0xc;
const UDLG_BLOCK: u32 = 0x10;
const UDLG_ELEMENT_BYTES: u32 = 16;
const UDLG_SOUND: u32 = 0xc;

/// The sound definition's class byte, a signed index into the sound classes.
const SOUND_CLASS: u32 = 0x2;
/// The sound definition's pitch range index, a signed word.
const SOUND_PITCH_RANGE: u32 = 0x8;
/// The sound definition's byte that is 1 for a sound the bitmap may hold.
const SOUND_DETERMINISTIC: u32 = 0xa;

/// `[0x51ebd4]`: the sound gestalt; its pitch ranges at `+0x24`, 12 bytes a range.
const GESTALT: u32 = 0x0051_ebd4;
const GESTALT_PITCH_RANGES: u32 = 0x24;
const PITCH_RANGE_BYTES: u32 = 12;
/// The range's first deterministic flag index (a word, `0xffff` none) and its permutation count
/// (a signed word).
const RANGE_FIRST_FLAG: u32 = 0x6;
const RANGE_COUNT: u32 = 0xa;

/// `[0x4e034c]`: the globals tag; its sound globals block at `+0xc0` (the count) and `+0xc4` (the
/// address), whose `+4` is the sound classes tag.
const GLOBALS: u32 = 0x004e_034c;
const GLOBALS_SOUND_COUNT: u32 = 0xc0;
const GLOBALS_SOUND_ADDRESS: u32 = 0xc4;
const SOUND_GLOBALS_CLASSES: u32 = 0x4;
/// The classes definition's block address (`+4`), `0x5c` bytes a class, its flags byte at `+0xa`;
/// [`CLASS_DETERMINISTIC`] keeps the class's sounds in the bitmap.
const CLASSES_BLOCK: u32 = 0x4;
const CLASS_BYTES: u32 = 0x5c;
const CLASS_FLAGS: u32 = 0xa;
const CLASS_DETERMINISTIC: u8 = 1 << 5;

/// `[0x51e9ec]`: the deterministic sound bitmap, 32 bits a word.
const BITMAP: u32 = 0x0051_e9ec;
/// The bits from the sound's first that `20b5c0` tests.
const SPAN: i32 = 5;

fn guest_u8(cx: &mut AiCx, at: u32) -> u8 {
    let mut b = [0u8; 1];
    cx.mem_read(at, &mut b);
    b[0]
}

/// `1144a0` (`unit_can_vocalize`, `eax` a unit, `dx` the vocalization, `edi` the found word): the
/// unit says the vocalization when its `udlg` has a sound for it that is not delayed. The sound
/// (none when there is none) is the found word either way.
pub(super) fn unit_can_vocalize(cx: &mut AiCx, unit: u32, index: i16) -> (bool, u32) {
    let sound = unit_vocalization_sound(cx, unit, index);
    if sound == NONE {
        return (false, NONE);
    }
    (!game_sound_deterministic_sound_delayed(cx, sound), sound)
}

/// The sound of vocalization `index` in the unit's `udlg`; none when the unit has no `udlg` or the
/// index lies outside the block (a signed compare with the count).
fn unit_vocalization_sound(cx: &mut AiCx, unit: u32, index: i16) -> u32 {
    let dialogue = unit_dialogue(cx, unit);
    if dialogue == NONE {
        return NONE;
    }
    let def = definition(cx, dialogue);
    if index < 0 || i32::from(index) >= cx.mem_u32(def.wrapping_add(UDLG_COUNT)) as i32 {
        return NONE;
    }
    let block = cx.mem_u32(def.wrapping_add(UDLG_BLOCK));
    let element = block.wrapping_add((i32::from(index) as u32).wrapping_mul(UDLG_ELEMENT_BYTES));
    cx.mem_u32(element.wrapping_add(UDLG_SOUND))
}

/// `20b5c0` (`game_sound_deterministic_sound_delayed`, `eax` a sound tag): whether any of the
/// [`SPAN`] bits of the bitmap from the sound's first is set. The sound's bits start past its
/// range's first flag index, its permutation count and the count's [`ceiling_log2`]. A sound of
/// none, one not marked deterministic or one of a class the bitmap does not keep is not delayed.
fn game_sound_deterministic_sound_delayed(cx: &mut AiCx, sound: u32) -> bool {
    if sound == NONE {
        return false;
    }
    let def = definition(cx, sound);
    if guest_u8(cx, def.wrapping_add(SOUND_DETERMINISTIC)) != 1 {
        return false;
    }
    let range_index = i32::from(cx.mem_i16(def.wrapping_add(SOUND_PITCH_RANGE)));
    let gestalt = cx.mem_u32(GESTALT);
    let ranges = cx.mem_u32(gestalt.wrapping_add(GESTALT_PITCH_RANGES));
    let range = ranges.wrapping_add((range_index as u32).wrapping_mul(PITCH_RANGE_BYTES));
    let first = first_deterministic_flag_index(cx, range, def);
    if first == NONE {
        return false;
    }
    let count = i32::from(cx.mem_i16(range.wrapping_add(RANGE_COUNT)));
    // `13e3c0`'s word sign extended, plus the count and the first index, as 32-bit sums.
    let bits = i32::from(ceiling_log2(count as u32) as u16 as i16);
    let start = bits.wrapping_add(count).wrapping_add(first as i32);
    let bitmap = cx.mem_u32(BITMAP);
    (0..SPAN).any(|i| {
        let bit = start.wrapping_add(i);
        let word = cx.mem_u32(bitmap.wrapping_add(((bit >> 5) as u32).wrapping_mul(4)));
        word >> (bit & 31) & 1 != 0
    })
}

/// `219430` (`get_first_deterministic_flag_index`, stack 0 the pitch range, stack 1 the sound's
/// definition): the range's first flag index when the sound's class keeps its sounds in the bitmap,
/// none otherwise. With no sound globals retail reads the classes tag from address 4, and so here.
fn first_deterministic_flag_index(cx: &mut AiCx, range: u32, def: u32) -> u32 {
    let globals = cx.mem_u32(GLOBALS);
    let block = match cx.mem_u32(globals.wrapping_add(GLOBALS_SOUND_COUNT)) {
        0 => 0,
        _ => cx.mem_u32(globals.wrapping_add(GLOBALS_SOUND_ADDRESS)),
    };
    let classes_tag = cx.mem_u32(block.wrapping_add(SOUND_GLOBALS_CLASSES));
    let classes = definition(cx, classes_tag);
    let class = i32::from(guest_u8(cx, def.wrapping_add(SOUND_CLASS)) as i8) as u32;
    let classes_block = cx.mem_u32(classes.wrapping_add(CLASSES_BLOCK));
    let flags = guest_u8(cx, classes_block.wrapping_add(class.wrapping_mul(CLASS_BYTES)).wrapping_add(CLASS_FLAGS));
    if flags & CLASS_DETERMINISTIC == 0 {
        return NONE;
    }
    match cx.mem_i16(range.wrapping_add(RANGE_FIRST_FLAG)) as u16 {
        0xffff => NONE,
        word => u32::from(word),
    }
}

/// `13e3c0` (`ceiling_log2`, `eax` a count): the bits that index `count` things, at least 1. The
/// count is unsigned, so a negative word sign extended into it takes 32 bits, as in retail.
fn ceiling_log2(count: u32) -> u32 {
    if count <= 1 {
        return 1;
    }
    let mut rest = count - 1;
    let mut bits = 0;
    while rest != 1 {
        rest >>= 1;
        bits += 1;
    }
    bits + 1
}

#[cfg(test)]
mod tests;
