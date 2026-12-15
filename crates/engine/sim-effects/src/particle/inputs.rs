//! The property evaluator `0x173ba0` and the input function `0x248df0` it
//! calls (docs/engine/sim-effects/sim-effects.md, "Birth: the shape stage"): the values
//! a particle's properties read, computed on demand from three records.
//!
//! `0x173ba0(mask, place, colour, particle, out)`, `ret 0x14`: for each set
//! bit of `mask`, lowest first, `out[bit] = input(bit)`. Birth passes
//! `~have & 0xf80f` (inputs 0 to 3 and 11 to 15) and sets the bits it
//! computed; the system's tick passes `~have & 0x1ffff`.
//!
//! `0x248df0(eax = input, ecx = place, edx = colour, esi = particle)`. The
//! place is the particle's system record and the colour record its
//! location:
//!
//! | Input | Reads | Value |
//! |---|---|---|
//! | 0 | particle `+8` | the age |
//! | 1 | particle `+0x10` | the system's age at birth, as a float |
//! | 2, 3, 14, 15 | particle `+0x14`, `+0x16`, `+0x18`, `+0x1a` | the 16-bit draw `/ 65535` |
//! | 4 | place `+4` | the system's age |
//! | 5, 6 | place `+0x28`, `+0x2c` | the system's two phases |
//! | 7 | colour `+0x1c` | the location's emission |
//! | 8 | the game clock `[0x510c54]` | `i32[+8] * f32[+4]`: ticks times seconds each |
//! | 9, 10 | the effect datum named by place `+0x18`, `+0x6c`, `+0x70` | 0 when the handle is none |
//! | 11 | particle `+0x38` | its fractional part, in `[0, 1)` |
//! | 12, 13 | particle `+0x1c..` less the view's position, particle `+0x38` | the fraction of its unit direction against the view's forward (12) or against forward cross up (13), times the angle |
//! | 16 | colour `+3` | the byte `/ 255` |
//! | other | | 0 |
//!
//! An input whose record is null is 0; 12 and 13 need the particle and the
//! colour record both. They read the renderer's view (the frustum at
//! `0x485618`: position, forward, up), which [`Source::view_word`] answers:
//! [`At`] from the image, the stepper from the frame scene's camera
//! ([`super::emitter::Subject`]).

use super::birth::UNIT_SCALE;
use super::shape::Retail;
use super::update::{addss, mulss, subss, truncate};

/// The clock block's pointer (`[0x510c54]`): `+4` seconds a tick, `+8` ticks.
pub const CLOCK: u32 = 0x0051_0c54;
/// The effects pool pointer (`[0x4ea93c]`), whose `+0x44` is the datum array.
pub const EFFECTS: u32 = 0x004e_a93c;
/// An effect datum's size.
pub const EFFECT_SIZE: u32 = 0x190;
/// `[0x45dbb4]`: `1 / 255`.
const BYTE_SCALE: u32 = 0x0045_dbb4;
/// `1 / 255` as the image holds it.
pub const BYTE_SCALE_BITS: u32 = 0x3b80_8081;
/// The view's globals: the frustum's position, forward and up
/// (`0x485618`, `+0xc`, `+0x18`).
pub const VIEW: u32 = 0x0048_5618;

/// The three records the inputs read, as addresses (0 for none).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Records {
    /// `ecx`: the place the effect started at (the system).
    pub place: u32,
    /// `edx`: the colour record (the location).
    pub colour: u32,
    /// `esi`: the particle.
    pub particle: u32,
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// What the inputs read, as values: the three records, the clock, the
/// effect datum and the view. [`At`] reads them from a [`Retail`] image
/// (the lifted function's oracle); [`super::emitter::Subject`] holds them
/// typed (the stepper's).
pub trait Source {
    /// The particle's word at `off`; `None` with no particle.
    fn particle_word(&self, off: u32) -> Option<u32>;
    fn particle_half(&self, off: u32) -> Option<u16>;
    /// The place's (the system's) word at `off`; `None` with no place.
    fn place_word(&self, off: u32) -> Option<u32>;
    /// The colour record's (the location's) word and byte; `None` with none.
    fn colour_word(&self, off: u32) -> Option<u32>;
    fn colour_byte(&self, off: u32) -> Option<u8>;
    /// The game clock: ticks (`+8`) and seconds a tick (`+4`, binary32 bits).
    fn clock(&self) -> (i32, u32);
    /// The word at `off` of the effect datum the place's `+0x18` names;
    /// `None` when the handle is none.
    fn effect_word(&self, off: u32) -> Option<u32>;
    /// The renderer's view, `i` in `0..9`: position, forward, up.
    fn view_word(&self, i: usize) -> u32;
    /// `[0x45dbb4]`, `1 / 255`, as bits.
    fn byte_scale(&self) -> u32;
}

/// [`Source`] over an address space and three record addresses.
pub struct At<'a> {
    pub r: &'a dyn Retail,
    pub rec: &'a Records,
}

impl Source for At<'_> {
    fn particle_word(&self, off: u32) -> Option<u32> {
        (self.rec.particle != 0).then(|| self.r.word(self.rec.particle.wrapping_add(off)))
    }
    fn particle_half(&self, off: u32) -> Option<u16> {
        (self.rec.particle != 0).then(|| self.r.half(self.rec.particle.wrapping_add(off)))
    }
    fn place_word(&self, off: u32) -> Option<u32> {
        (self.rec.place != 0).then(|| self.r.word(self.rec.place.wrapping_add(off)))
    }
    fn colour_word(&self, off: u32) -> Option<u32> {
        (self.rec.colour != 0).then(|| self.r.word(self.rec.colour.wrapping_add(off)))
    }
    fn colour_byte(&self, off: u32) -> Option<u8> {
        (self.rec.colour != 0).then(|| self.r.byte(self.rec.colour.wrapping_add(off)))
    }
    fn clock(&self) -> (i32, u32) {
        let clock = self.r.word(CLOCK);
        (self.r.word(clock.wrapping_add(8)) as i32, self.r.word(clock.wrapping_add(4)))
    }
    fn effect_word(&self, off: u32) -> Option<u32> {
        let handle = self.r.word(self.rec.place.wrapping_add(0x18));
        if handle == u32::MAX {
            return None;
        }
        let array = self.r.word(self.r.word(EFFECTS).wrapping_add(0x44));
        Some(self.r.word(array.wrapping_add((handle & 0xffff).wrapping_mul(EFFECT_SIZE)).wrapping_add(off)))
    }
    fn view_word(&self, i: usize) -> u32 {
        self.r.word(VIEW + 4 * i as u32)
    }
    fn byte_scale(&self) -> u32 {
        self.r.word(BYTE_SCALE)
    }
}

/// `0x4efb0`: `v` scaled to unit length, unless its squared length (summed
/// in binary32 as x, y, z) is exactly zero. The scale is the x87's, at the
/// game's 53-bit precision: `1 / sqrt(squared)` in binary64, each product
/// stored once to binary32.
pub fn unit(v: &mut [f32; 3]) {
    let squared = addss(addss(mulss(v[0], v[0]), mulss(v[1], v[1])), mulss(v[2], v[2]));
    // `ucomiss squared, 0; test ah, 0x44; jnp`: only an exact zero skips.
    if squared == 0.0 {
        return;
    }
    let scale = 1.0 / f64::from(squared).sqrt();
    for c in v.iter_mut() {
        *c = (scale * f64::from(*c)) as f32;
    }
}

/// The fractional part `0x248df0` returns for inputs 11 to 13: `x -
/// trunc(x)`, and one more when that is negative.
fn fraction(x: f32) -> f32 {
    let whole = subss(x, truncate(x) as f32);
    // `comiss 0, frac; jbe`: only a negative fraction takes one.
    if 0.0 > whole { whole + 1.0 } else { whole }
}

/// The particle's position less the view's, as inputs 12 and 13 start.
fn from_eye(s: &dyn Source) -> Option<[f32; 3]> {
    s.particle_word(0x1c)?;
    s.colour_word(0)?;
    let eye = |i: usize| f(s.view_word(i));
    let p = |off: u32| f(s.particle_word(off).unwrap_or(0));
    Some([subss(p(0x1c), eye(0)), subss(p(0x20), eye(1)), subss(p(0x24), eye(2))])
}

/// `0x248df0`: input `bit`.
pub fn value(s: &dyn Source, bit: u32) -> f32 {
    let draw = |off: u32| s.particle_half(off).map(|h| mulss(f32::from(h), UNIT_SCALE));
    let angle = || f(s.particle_word(0x38).unwrap_or(0));
    let result = match bit {
        0 => s.particle_word(8).map(f),
        1 => s.particle_word(0x10).map(f),
        2 | 3 => draw(0x10 + 2 * bit),
        14 | 15 => draw(2 * bit - 4),
        4 => s.place_word(4).map(f),
        5 | 6 => s.place_word(0x14 + 4 * bit).map(f),
        7 => s.colour_word(0x1c).map(f),
        8 => {
            let (ticks, seconds) = s.clock();
            Some(mulss(ticks as f32, f(seconds)))
        }
        // No null test on the place: retail reads its `+0x18` regardless.
        9 | 10 => s.effect_word(0x6c + 4 * (bit - 9)).map(f),
        11 => s.particle_word(0x38).map(|w| fraction(f(w))),
        12 => from_eye(s).map(|mut v| {
            unit(&mut v);
            let a = |i: usize| f(s.view_word(i));
            let dot = addss(addss(mulss(v[2], a(5)), mulss(v[1], a(4))), mulss(a(3), v[0]));
            fraction(mulss(dot, angle()))
        }),
        13 => from_eye(s).map(|mut v| {
            let a = |i: usize| f(s.view_word(i));
            let (fwd, up) = ([a(3), a(4), a(5)], [a(6), a(7), a(8)]);
            let w = [
                subss(mulss(up[1], fwd[2]), mulss(up[2], fwd[1])),
                subss(mulss(up[2], fwd[0]), mulss(fwd[2], up[0])),
                subss(mulss(fwd[1], up[0]), mulss(up[1], fwd[0])),
            ];
            unit(&mut v);
            let dot = addss(addss(mulss(w[2], v[2]), mulss(w[1], v[1])), mulss(w[0], v[0]));
            fraction(mulss(dot, angle()))
        }),
        16 => s.colour_byte(3).map(|b| mulss(f32::from(b), f(s.byte_scale()))),
        _ => None,
    };
    result.unwrap_or(0.0)
}

/// `0x248df0`: input `bit` from the records at `rec`.
pub fn input(r: &dyn Retail, bit: u32, rec: &Records) -> f32 {
    value(&At { r, rec }, bit)
}

/// `0x173ba0`: compute each input of `mask` into `out[bit]` (f32 bits),
/// lowest first.
pub fn evaluate(r: &dyn Retail, mask: u32, rec: &Records, out: &mut [u32]) {
    evaluate_from(&At { r, rec }, mask, out)
}

/// [`evaluate`] over any [`Source`].
pub fn evaluate_from(s: &dyn Source, mask: u32, out: &mut [u32]) {
    let mut rest = mask;
    while rest != 0 {
        let bit = rest.trailing_zeros();
        rest &= !(1 << bit);
        let len = out.len();
        let Some(slot) = out.get_mut(bit as usize) else {
            // Retail writes past the frame's values; nothing reads them.
            logging::gap!((), "particles: input {bit} is past the {len} values the particle holds; it is not computed");
            continue;
        };
        *slot = value(s, bit).to_bits();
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
        for bit in [0, 1, 2, 3, 4, 5, 6, 7, 11, 12, 13, 14, 15, 16, 17, 31] {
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

    /// A view at the origin looking along +x with z up, and a particle one
    /// unit ahead: the direction is the forward, so input 12 is the angle's
    /// fraction.
    #[test]
    fn the_view_inputs_read_the_view_the_source_gives() {
        struct Eye;
        impl Source for Eye {
            fn particle_word(&self, off: u32) -> Option<u32> {
                Some(match off {
                    0x1c => 1.0f32.to_bits(),
                    0x38 => 0.25f32.to_bits(),
                    _ => 0,
                })
            }
            fn particle_half(&self, _: u32) -> Option<u16> {
                Some(0)
            }
            fn place_word(&self, _: u32) -> Option<u32> {
                None
            }
            fn colour_word(&self, _: u32) -> Option<u32> {
                Some(0)
            }
            fn colour_byte(&self, _: u32) -> Option<u8> {
                Some(0)
            }
            fn clock(&self) -> (i32, u32) {
                (0, 0)
            }
            fn effect_word(&self, _: u32) -> Option<u32> {
                None
            }
            fn view_word(&self, i: usize) -> u32 {
                [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0][i].to_bits()
            }
            fn byte_scale(&self) -> u32 {
                BYTE_SCALE_BITS
            }
        }
        assert_eq!(value(&Eye, 12), 0.25);
        // forward x up = (0*1 - 0*0, 0*0 - 0*1, 0*0 - 1*0)... the dot with
        // a unit direction along the forward is 0.
        assert_eq!(value(&Eye, 13), 0.0);
    }

    #[test]
    fn unit_scales_to_length_one_and_leaves_zero() {
        let mut v = [3.0, 0.0, 4.0];
        unit(&mut v);
        assert!((v[0] - 0.6).abs() < 1e-6 && (v[2] - 0.8).abs() < 1e-6);
        let mut z = [0.0; 3];
        unit(&mut z);
        assert_eq!(z, [0.0; 3]);
    }
}
