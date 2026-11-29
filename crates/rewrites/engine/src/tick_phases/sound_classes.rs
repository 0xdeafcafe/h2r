//! The sound-class gain targets the game's end sets, in Rust: `0x188cd0`
//! (the fade at the end), `0x221980` (one target over every class whose
//! name holds a word), the CRT `strstr` `0x3217c0` it searches with, and
//! `0x2197f0` (gain to dB, [`sim_sound::levels::to_decibels`]).
//!
//! A named seam: the class rows (`[0x502118]`) are the sound subsystem's
//! memory, and the game-over fade ([`crate::game_seam::fade`], row 21 over
//! `sim_game::over::State`) writes them only through here.
//!
//! `0x221980(word, decibels, seconds)`, `ret 0xc`:
//!
//! | Step | Guest |
//! |---|---|
//! | 1 | for each of the `0x36` name pointers at `0x470090`: skip an empty name, or one `strstr(name, word)` misses |
//! | 2 | the target: `0xc2800000` under `[0x44a0b4]`, 0 over 0, else `decibels` (a NaN passes) |
//! | 3 | row `[0x502118] + 0x10 * i`: `+0` the target, `+8` `seconds` (0 when under 0), `+4` the target too when `seconds == 0` |
//!
//! `0x188cd0`: nothing without a game engine (`[0x55e4d0 + 4 * [G+0xc14]]`
//! 0); else four targets, each over 1 s: `0x43e5e1` at dB(0), and
//! `0x453bd8`, `0x453bc4`, `0x453bb0` at dB(`[0x45dc5c]`).

use crate::game_seam::engine::{ENGINES, GAME};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_sound::levels::{Constants, to_decibels};
use x87::abi::{self as fp, X87Abi};

/// `0x188cd0`.
pub const END_FADE: u32 = 0x0018_8cd0;
/// `0x221980`.
pub const SET_TARGET: u32 = 0x0022_1980;
/// The class names, `0x36` pointers.
pub const NAMES: u32 = 0x0047_0090;
pub const NAMES_END: u32 = 0x0047_0168;
/// The class rows' pointer; a row is `0x10` bytes.
pub const ROWS: u32 = 0x0050_2118;
const ROW: u32 = 0x10;
/// The dB floor `0x221980` compares with.
pub const FLOOR: u32 = 0x0044_a0b4;
/// The pattern it stores under the floor.
const FLOOR_BITS: u32 = 0xc280_0000;
/// `0x188cd0`'s gain for its last three words.
pub const END_GAIN: u32 = 0x0045_dc5c;
/// Its words: the first at dB(0), the rest at dB(`[END_GAIN]`).
pub const END_WORDS: [u32; 4] = [0x0043_e5e1, 0x0045_3bd8, 0x0045_3bc4, 0x0045_3bb0];
/// A name or word is read up to this many bytes.
const NAME_MAX: usize = 0x100;
/// The x87 control word of the game thread (`sim_sound::instances::FPU_CONTROL`).
const FPU_CONTROL: u16 = 0x027f;

/// `0x2197f0`: a linear gain to dB, as the bits of an `f32`.
pub fn decibels(gain: u32) -> u32 {
    let mut fpu = X87Abi::default();
    fp::ldcw(&mut fpu, FPU_CONTROL);
    let mut mxcsr = 0x1f80;
    to_decibels(&mut fpu, &mut mxcsr, &Constants::RETAIL, gain)
}

/// The CRT `strstr` `0x3217c0`, as a test: whether `needle` is in
/// `haystack` (an empty needle always is).
pub fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    needle.is_empty() || haystack.windows(needle.len()).any(|w| w == needle)
}

/// `0x221980(word, decibels, seconds)`.
pub fn set_target(
    m: &mut dyn GuestMemory,
    word: u32,
    decibels: u32,
    seconds: u32,
) -> Result<(), MemFault> {
    let mut i = 0;
    let mut at = NAMES;
    while at < NAMES_END {
        let name = m.u32(at)?;
        if m.u8(name)? != 0 {
            let word = m.cstr(word, NAME_MAX)?;
            if contains(&m.cstr(name, NAME_MAX)?, &word) {
                let floor = m.f32(FLOOR)?;
                let rows = m.u32(ROWS)?;
                let gain = f32::from_bits(decibels);
                let target = if floor > gain {
                    FLOOR_BITS
                } else if gain > 0.0 {
                    0
                } else {
                    decibels
                };
                let row = rows.wrapping_add(i);
                m.set_u32(row, target)?;
                let fade = f32::from_bits(seconds);
                m.set_u32(row.wrapping_add(8), if 0.0 > fade { 0 } else { seconds })?;
                if fade == 0.0 {
                    m.set_u32(row.wrapping_add(4), target)?;
                }
            }
        }
        at += 4;
        i = i.wrapping_add(ROW);
    }
    Ok(())
}

/// `0x188cd0`.
pub fn end_fade(m: &mut dyn GuestMemory) -> Result<(), MemFault> {
    let g = m.u32(GAME)?;
    let index = m.u32(g.wrapping_add(0xc14))?;
    if m.u32(ENGINES.wrapping_add(index.wrapping_mul(4)))? == 0 {
        return Ok(());
    }
    const ONE: u32 = 0x3f80_0000;
    set_target(m, END_WORDS[0], decibels(0), ONE)?;
    for word in &END_WORDS[1..] {
        let gain = m.u32(END_GAIN)?;
        set_target(m, *word, decibels(gain), ONE)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const STRINGS: u32 = 0x0060_0000;
    const TABLE: u32 = 0x0061_0000;

    /// Classes `"music"`, `""`, `"ambient music"`, `"weapon"`, the rest
    /// one empty name; the words at `STRINGS + 0x100`.
    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(NAMES & !0xfff, 0x1000)
            .map(STRINGS, 0x1000)
            .map(TABLE, 0x1000);
        g.map(ROWS & !0xfff, 0x1000).map(FLOOR & !0xfff, 0x1000);
        g.put_u32(ROWS, TABLE).put_f32(FLOOR, -64.0);
        let names: [&[u8]; 4] = [b"music\0", b"\0", b"ambient music\0", b"weapon\0"];
        for (i, n) in names.iter().enumerate() {
            let at = STRINGS + 0x20 * i as u32;
            for (k, b) in n.iter().enumerate() {
                g.put_u8(at + k as u32, *b);
            }
            g.put_u32(NAMES + 4 * i as u32, at);
        }
        for i in 4..0x36 {
            g.put_u32(NAMES + 4 * i, STRINGS + 0x20);
        }
        for (k, b) in b"music\0".iter().enumerate() {
            g.put_u8(STRINGS + 0x100 + k as u32, *b);
        }
        for o in (0..0x36 * ROW).step_by(4) {
            g.put_u32(TABLE + o, 0x1111_0000 + o);
        }
        g
    }

    fn row(g: &FakeGuest, i: u32) -> [u32; 3] {
        [
            g.u32(TABLE + ROW * i).unwrap(),
            g.u32(TABLE + ROW * i + 4).unwrap(),
            g.u32(TABLE + ROW * i + 8).unwrap(),
        ]
    }

    #[test]
    fn strstr_is_a_substring_test() {
        assert!(contains(b"ambient music", b"music"));
        assert!(contains(b"music", b""));
        assert!(!contains(b"mus", b"music"));
        assert!(!contains(b"weapon", b"music"));
    }

    #[test]
    fn decibels_of_full_and_none() {
        assert_eq!(decibels(0x3f80_0000), 0, "unity gain is 0 dB");
        assert_eq!(decibels(0), FLOOR_BITS, "silence is the floor");
        // x87 at 53-bit precision: log10 and the times-20 stay in a double,
        // and only the final store rounds to f32 (not log10 then f32 multiply).
        assert_eq!(
            decibels(0.5f32.to_bits()),
            ((20.0f64 * 0.5f64.log10()) as f32).to_bits()
        );
    }

    #[test]
    fn a_target_lands_on_every_class_holding_the_word() {
        let mut g = guest();
        let d = (-6.0f32).to_bits();
        set_target(&mut g, STRINGS + 0x100, d, 1.0f32.to_bits()).unwrap();
        assert_eq!(row(&g, 0), [d, 0x1111_0004, 1.0f32.to_bits()]);
        assert_eq!(
            row(&g, 1),
            [0x1111_0010, 0x1111_0014, 0x1111_0018],
            "an empty name is skipped"
        );
        assert_eq!(row(&g, 2), [d, 0x1111_0024, 1.0f32.to_bits()]);
        assert_eq!(
            row(&g, 3),
            [0x1111_0030, 0x1111_0034, 0x1111_0038],
            "no match"
        );
    }

    #[test]
    fn the_target_is_bounded_and_a_zero_fade_sets_it_now() {
        let mut g = guest();
        set_target(&mut g, STRINGS + 0x100, (-90.0f32).to_bits(), 0).unwrap();
        assert_eq!(row(&g, 0), [FLOOR_BITS, FLOOR_BITS, 0]);
        set_target(
            &mut g,
            STRINGS + 0x100,
            3.0f32.to_bits(),
            (-2.0f32).to_bits(),
        )
        .unwrap();
        assert_eq!(
            row(&g, 0),
            [0, FLOOR_BITS, 0],
            "over 0 is 0; a negative fade is 0 but not now"
        );
        let nan = 0x7fc0_0001;
        set_target(&mut g, STRINGS + 0x100, nan, nan).unwrap();
        assert_eq!(
            row(&g, 0),
            [nan, FLOOR_BITS, nan],
            "NaN passes both bounds and is not zero"
        );
    }

    #[test]
    fn the_end_fade_needs_an_engine() {
        let mut g = guest();
        g.map(GAME & !0xfff, 0x1000)
            .map(ENGINES & !0xfff, 0x1000)
            .map(0x0062_0000, 0x1000);
        g.put_u32(GAME, 0x0062_0000).put_u32(0x0062_0000 + 0xc14, 1);
        let before = row(&g, 0);
        end_fade(&mut g).unwrap();
        assert_eq!(row(&g, 0), before);
    }
}
