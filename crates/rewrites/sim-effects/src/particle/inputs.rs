//! The property evaluator `0x173ba0` and the input function `0x248df0` it
//! calls (docs/engine/sim-effects.md, "Birth: the shape stage"): the values
//! a particle's properties read, computed on demand from three records.
//!
//! `0x173ba0(mask, place, colour, particle, out)`, `ret 0x14`: for each set
//! bit of `mask`, lowest first, `out[bit] = input(bit)`. Birth passes
//! `~have & 0xf80f` (inputs 0 to 3 and 11 to 15) and sets the bits it
//! computed.
//!
//! `0x248df0(eax = input, ecx = place, edx = colour, esi = particle)`:
//!
//! | Input | Reads | Value |
//! |---|---|---|
//! | 0 | particle `+8` | the age |
//! | 1 | particle `+0x10` | the word, as a float |
//! | 2, 3, 14, 15 | particle `+0x14`, `+0x16`, `+0x18`, `+0x1a` | the 16-bit draw `/ 65535` |
//! | 4 | place `+4` | |
//! | 5, 6 | place `+0x28`, `+0x2c` | |
//! | 7 | colour `+0x1c` | |
//! | 8 | the game clock `[0x510c54]` | `i32[+8] * f32[+4]`: ticks times seconds each |
//! | 9, 10 | the effect datum named by place `+0x18`, `+0x6c`, `+0x70` | 0 when the handle is none |
//! | 11 | particle `+0x38` | its fractional part, in `[0, 1)` |
//! | 16 | colour `+3` | the byte `/ 255` |
//! | 12, 13 | particle position against the view | not ported: a named panic |
//! | other | | 0 |
//!
//! An input whose record is null is 0. Inputs 12 and 13 read the renderer's
//! view globals, so a particle that reads them depends on the camera; they
//! are a named gap until the view is an input of the stage.

use super::birth::UNIT_SCALE;
use super::shape::Retail;
use super::update::{mulss, subss, truncate};

/// The clock block's pointer (`[0x510c54]`): `+4` seconds a tick, `+8` ticks.
pub const CLOCK: u32 = 0x0051_0c54;
/// The effects pool pointer (`[0x4ea93c]`), whose `+0x44` is the datum array.
pub const EFFECTS: u32 = 0x004e_a93c;
/// An effect datum's size.
pub const EFFECT_SIZE: u32 = 0x190;
/// `[0x45dbb4]`: `1 / 255`.
const BYTE_SCALE: u32 = 0x0045_dbb4;

/// The three records the inputs read, as addresses (0 for none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Records {
    /// `ecx`: the place the effect started at.
    pub place: u32,
    /// `edx`: the colour record.
    pub colour: u32,
    /// `esi`: the particle.
    pub particle: u32,
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// An effect datum's word at `off`, for the handle `h`; `None` for none.
fn effect_word(r: &dyn Retail, handle: u32, off: u32) -> Option<u32> {
    if handle == u32::MAX {
        return None;
    }
    let array = r.word(r.word(EFFECTS).wrapping_add(0x44));
    Some(r.word(array.wrapping_add((handle & 0xffff).wrapping_mul(EFFECT_SIZE)).wrapping_add(off)))
}

/// `0x248df0`: input `bit`.
pub fn input(r: &dyn Retail, bit: u32, rec: &Records) -> f32 {
    let present = |at: u32, off: u32| (at != 0).then(|| f(r.word(at.wrapping_add(off))));
    let draw = |off: u32| (rec.particle != 0).then(|| mulss(f32::from(r.half(rec.particle.wrapping_add(off))), UNIT_SCALE));
    let value = match bit {
        0 => present(rec.particle, 8),
        1 => present(rec.particle, 0x10),
        2 | 3 => draw(0x10 + 2 * bit),
        14 | 15 => draw(2 * bit - 4),
        4 => present(rec.place, 4),
        5 | 6 => present(rec.place, 0x14 + 4 * bit),
        7 => present(rec.colour, 0x1c),
        8 => {
            let clock = r.word(CLOCK);
            let ticks = r.word(clock.wrapping_add(8)) as i32;
            Some(mulss(ticks as f32, f(r.word(clock.wrapping_add(4)))))
        }
        9 | 10 => effect_word(r, r.word(rec.place.wrapping_add(0x18)), 0x6c + 4 * (bit - 9)).map(f),
        11 => (rec.particle != 0).then(|| {
            let x = f(r.word(rec.particle.wrapping_add(0x38)));
            let whole = subss(x, truncate(x) as f32);
            // `comiss 0, frac; jbe`: only a negative fraction takes one.
            if 0.0 > whole { whole + 1.0 } else { whole }
        }),
        12 | 13 => panic!("particles: input {bit} reads the renderer's view, which the typed evaluator does not take (a named gap)"),
        16 => (rec.colour != 0).then(|| mulss(f32::from(r.byte(rec.colour.wrapping_add(3))), f(r.word(BYTE_SCALE)))),
        _ => None,
    };
    value.unwrap_or(0.0)
}

/// `0x173ba0`: compute each input of `mask` into `out[bit]` (f32 bits),
/// lowest first.
pub fn evaluate(r: &dyn Retail, mask: u32, rec: &Records, out: &mut [u32]) {
    let mut rest = mask;
    while rest != 0 {
        let bit = rest.trailing_zeros();
        rest &= !(1 << bit);
        let len = out.len();
        let slot = out.get_mut(bit as usize).unwrap_or_else(|| panic!("particles: input {bit} past the {len} values the particle holds"));
        *slot = input(r, bit, rec).to_bits();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Space(Vec<u8>);

    impl Retail for Space {
        fn byte(&self, at: u32) -> u8 {
            self.0.get(at as usize).copied().unwrap_or_else(|| panic!("unmapped {at:#x}"))
        }
    }

    fn put(s: &mut Space, at: u32, v: u32) {
        s.0[at as usize..at as usize + 4].copy_from_slice(&v.to_le_bytes());
    }

    #[test]
    fn a_draw_input_is_the_16_bit_word_over_65535() {
        let mut s = Space(vec![0; 0x100]);
        s.0[0x44] = 0xff;
        s.0[0x45] = 0xff;
        let rec = Records { place: 0, colour: 0, particle: 0x30 };
        // Input 2 reads the particle's +0x14.
        assert_eq!(input(&s, 2, &rec), 65535.0 * UNIT_SCALE);
        assert_eq!(input(&s, 3, &rec), 0.0);
    }

    #[test]
    fn a_null_record_gives_zero_and_a_high_input_too() {
        let s = Space(vec![0; 0x10]);
        let rec = Records { place: 0, colour: 0, particle: 0 };
        for bit in [0, 1, 2, 3, 4, 5, 6, 7, 11, 14, 15, 16, 17, 31] {
            assert_eq!(input(&s, bit, &rec), 0.0, "{bit}");
        }
    }

    #[test]
    fn the_fraction_wraps_a_negative_value_into_range() {
        let mut s = Space(vec![0; 0x100]);
        put(&mut s, 0x30 + 0x38, (-1.25f32).to_bits());
        let rec = Records { place: 0, colour: 0, particle: 0x30 };
        assert_eq!(input(&s, 11, &rec), 0.75);
    }

    #[test]
    fn the_evaluator_fills_each_set_bit_lowest_first() {
        let mut s = Space(vec![0; 0x100]);
        put(&mut s, 0x30 + 8, 2.0f32.to_bits());
        let rec = Records { place: 0, colour: 0, particle: 0x30 };
        let mut out = [7u32; 16];
        evaluate(&s, 0b1001, &rec, &mut out);
        assert_eq!((f(out[0]), out[3], out[1]), (2.0, 0, 7));
    }

    #[test]
    #[should_panic(expected = "reads the renderer's view")]
    fn the_view_inputs_are_a_named_gap() {
        let s = Space(vec![0; 0x10]);
        input(&s, 12, &Records { place: 0, colour: 0, particle: 0 });
    }
}
