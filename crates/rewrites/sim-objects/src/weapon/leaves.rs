//! The weapon group's leaf queries as typed functions (docs/engine/
//! lifted-to-rust-map.md, slice K; `sim_bridge::sim_weapon_leaves` is the
//! entry that reads the guest's memory and answers `eax`). Each is read at
//! its address with `h2 disasm`; none writes.
//!
//! Retail's leaves answer `al` or `ax` and leave the rest of `eax` as the
//! last instruction that wrote it did (a shifted flag word, the definition's
//! address, the caller's own `eax`). The lifted callers read only the low
//! byte, but the differential compares the whole register, so every kernel
//! returns the full `eax` retail leaves, from the values the host read and
//! the register's value where retail left it alone.
//!
//! The definition of a weapon is the tag the body's first dword names
//! (`[[tags] + (tag & ffff) * 16 + 8]`); its flags dword is at `+12c`.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `101240` | `eax` weapon | definition flag, bit 3 |
//! | `101280` | `eax` weapon | `ax` the definition's word at `+290` |
//! | `1012c0` | `ecx` weapon or none | `al` the definition's byte `+12f`, bit 0 |
//! | `101300` | `eax` weapon | definition flag, bit 28 |
//! | `101340` | `ecx` weapon or none | definition flag, bit 18 |
//! | `101380` | `ecx` weapon or none | definition flag, bit 20, unless mode 2 and `159d40` is false |
//! | `159d40` | none; `eax` is the caller's | `al` the game-state test over the game engine globals |
//! | `1013e0` | `ecx` weapon or none | the same on bit 21 |
//! | `101440` | `ecx` weapon or none | definition flag, bit 6, or body state in 5 to 10 |
//! | `101640` | `eax` weapon | definition flag, bit 22 or 23 |
//! | `100fd0` | `eax` weapon | `al` the definition's word at `+1fe` is above 0 |
//! | `101e80` | `eax` weapon | 1 when no magazine, no trigger input and no round is held |
//! | `1029d0` | `eax` weapon; stack: index | 1 when the trigger's state is 2 |
//! | `100f00` | `eax` weapon | `al` 0 when hot or an unfinished trigger remains, else 1 |
//! | `101ec0` | `eax` weapon | the weapon's holder when it has one that counts |
//! | `101f50` | `esi` weapon | the weapon's slot in its holder, or none |
//! | `101b10` | `ecx` index (0 or 1), `edx` weapon | the barrel's effect, or a default |

use super::NONE;

/// `eax` after an instruction that wrote `al`.
pub const fn with_low(eax: u32, al: u8) -> u32 {
    (eax & !0xff) | al as u32
}

/// `shr eax, shift; and al, 1` on the definition's flags `+12c`: the
/// shifted word with its low byte reduced to the bit (`101240`, `101300`).
pub const fn flag(flags: u32, shift: u32) -> u32 {
    let v = flags >> shift;
    with_low(v, (v & 1) as u8)
}

/// [`flag`] for the entries that take the weapon in `ecx` and answer
/// `eax`'s own low byte cleared for none (`101340`): `eax_in` is what the
/// caller held.
pub fn flag_unless_none(handle: u32, eax_in: u32, shift: u32, flags: impl FnOnce() -> u32) -> u32 {
    if handle == NONE { with_low(eax_in, 0) } else { flag(flags(), shift) }
}

/// `1012c0`: the byte at definition `+12f`, bit 0, over the definition's
/// address (`definition` and `byte` come from one read).
pub fn byte_flag(handle: u32, eax_in: u32, read: impl FnOnce() -> (u32, u8)) -> u32 {
    if handle == NONE {
        return with_low(eax_in, 0);
    }
    let (definition, byte) = read();
    with_low(definition, byte & 1)
}

/// `101280`: `mov ax, [def + 290]`, so the definition's address above.
pub const fn definition_word(definition: u32, word: u16) -> u32 {
    (definition & 0xffff_0000) | word as u32
}

/// `100fd0`: the definition's signed word at `+1fe` is above zero, over the
/// definition's address.
pub const fn word_positive(definition: u32, word: i16) -> u32 {
    with_low(definition, (word > 0) as u8)
}

/// Where `101380` and `1013e0` stand after reading the flag bit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Retail's `eax` at its return.
    Done(u32),
    /// Game mode 2: `159d40` ([`game_state_test`], with `eax` 2) answers, and [`mode_answer`] finishes with
    /// what it answered. `bit` is retail's `bl`.
    Ask { bit: u8 },
}

/// `101380` and `1013e0`: the flag bit is the low byte `bl` answered; in
/// game mode 2 the answer is zero when `159d40` answers zero. `eax` at the
/// end is the mode word, or the callee's own `eax`.
pub fn flag_in_mode(handle: u32, eax_in: u32, flags: impl FnOnce() -> u32, shift: u32, mode: impl FnOnce() -> u32) -> Mode {
    if handle == NONE {
        return Mode::Done(with_low(eax_in, 0));
    }
    let bit = ((flags() >> shift) & 1) as u8;
    let mode = mode();
    if mode == 2 { Mode::Ask { bit } } else { Mode::Done(with_low(mode, bit)) }
}

/// `159d40 () -> al`: the game-state test the flag leaves ask in game mode
/// 2. `mode` is the game engine globals' word `+180`, `word` its word
/// `+22c` (read only when `mode` is 1, 9 or 3). Modes 1 and 9 answer the
/// word's bit 4 clear over the word shifted by 4; mode 3 the byte's bit 0
/// clear over the caller's `eax`; any other mode 0 over it.
pub fn game_state_test(eax_in: u32, mode: u32, word: impl FnOnce() -> u32) -> u32 {
    match mode {
        1 | 9 => {
            let v = word() >> 4;
            with_low(v, !(v as u8) & 1)
        }
        3 => with_low(eax_in, !(word() as u8) & 1),
        _ => with_low(eax_in, 0),
    }
}

/// The end of [`flag_in_mode`] in mode 2: `eax` is what `159d40` left.
pub const fn mode_answer(eax: u32, bit: u8) -> u32 {
    if eax as u8 == 0 { eax } else { with_low(eax, bit) }
}

/// `101440`: bit 6 of the flags, or 1 when the body's state (`+178`, signed)
/// is 5 to 10.
pub fn flag_or_state(handle: u32, eax_in: u32, flags: impl FnOnce() -> (u32, i32)) -> u32 {
    if handle == NONE {
        return with_low(eax_in, 0);
    }
    let (flags, state) = flags();
    let v = flags >> 6;
    if (5..=10).contains(&state) { with_low(v, 1) } else { with_low(v, (v & 1) as u8) }
}

/// `101640`: flag bit 22 or bit 23.
pub const fn either_flag(flags: u32) -> u32 {
    if (flags >> 0x16) & 1 != 0 {
        return with_low(flags, 1);
    }
    let t = flags >> 0x17;
    with_low(t, (t & 1) as u8)
}

/// `101e80`: the body's byte `+20c` and byte `+218` and dword `+178`, all
/// zero.
pub const fn idle(byte_20c: u8, byte_218: u8, dword_178: u32) -> u32 {
    (byte_20c == 0 && byte_218 == 0 && dword_178 == 0) as u32
}

/// `1029d0`: the trigger's state word is 2.
pub const fn trigger_is_two(state: u16) -> u32 {
    (state == 2) as u32
}

/// The address of the trigger state of `index` (`movsx` of the stack
/// word), `body + (index << 4) + 0x224`, in `1029d0`, `100880` and the
/// functions of its kind.
pub const fn trigger_state_at(body: u32, index: u32) -> u32 {
    let index = index as u16 as i16 as i32;
    body.wrapping_add((index << 4) as u32).wrapping_add(0x224)
}

/// `100f00 (weapon: eax) -> al`: 0 when the heat (`+184`) has reached the
/// constant `one`; else 1 unless a trigger is there (`triggers`, the
/// definition's count at `+2c0`) with a first word (`first`, `[+2c4] + a`)
/// above zero and both body words (`+22c`, `+22a`) zero. The reads are
/// lazy, as retail's. `tag` is the body's first dword, whose low half
/// shifted by 4 is what `eax` holds above its low byte.
pub fn ready(
    tag: u32,
    heat: f32,
    one: f32,
    triggers: impl FnOnce() -> i32,
    first: impl FnOnce() -> i16,
    word_22c: impl FnOnce() -> i16,
    word_22a: impl FnOnce() -> i16,
) -> u32 {
    let high = (tag & 0xffff) << 4;
    let al = if heat >= one {
        0
    } else if triggers() <= 0 || first() <= 0 || word_22c() != 0 || word_22a() != 0 {
        1
    } else {
        0
    };
    with_low(high, al)
}

/// `101ec0`: the weapon's parent when the header's flag byte has bit 4, the
/// body's flags have bit 0 or the definition's `+38` is none, and the
/// parent is a handle; else `object`.
pub const fn holder(object: u32, header_flags: u8, body_flags: u32, definition_38: u32, parent: u32) -> u32 {
    if (header_flags & 0x10 != 0 || body_flags & 1 != 0 || definition_38 == NONE) && parent != NONE {
        parent
    } else {
        object
    }
}

/// `101f50 (weapon: esi) -> eax`: when the weapon's flags (`+12c`) bit 0 is
/// set and its holder (`+154`) is a handle, the first of the holder's four
/// slots (`+218 + 4 * i`) that holds the weapon; none otherwise.
pub fn slot_of(weapon: u32, flags: u8, holder: u32, slot: impl Fn(u32) -> u32) -> u32 {
    if flags & 1 == 0 || holder == NONE {
        return NONE;
    }
    (0..4).find(|&i| slot(i) == weapon).unwrap_or(NONE)
}

/// `101b10 (index: ecx, weapon: edx) -> eax`: the effect of barrel `index`
/// (0 or 1, else 0), or `0xf0000db` for barrel 0 and `0x110000dc` for 1
/// when the barrel does not exist, or its word at `+30` is 0 or none.
/// `barrels` is the definition's count (`+2d0`).
pub fn barrel_effect(index: i32, barrels: i32, effect: impl FnOnce() -> u32) -> u32 {
    if !(0..2).contains(&index) {
        return 0;
    }
    let default = if index != 0 { 0x1100_00dc } else { 0x0f00_00db };
    if index >= barrels {
        return default;
    }
    match effect() {
        0 | NONE => default,
        e => e,
    }
}

#[cfg(test)]
mod tests;
