//! The shape stage `0x249170` of `PARTICLE_BIRTH` and the property sampler
//! `0x246cd0` it reads every number through (docs/engine/sim-effects/sim-effects.md,
//! "Birth: the shape stage"), over a [`Retail`] address space.
//!
//! `0x249170(eax = values, edi = particle, params, place)`, `ret 8`:
//!
//! ```text
//! rate  = 1 / max(sample(params + 0x18), 0.01)          (particle +0xc)
//! spin  = sample(params + 0x38) / 360                   (particle +0x34)
//! shape = [params + 0x78]       jump table of ten
//! shapes 0..9 write position (+0x1c) and direction (+0x28) from draws of the
//! birth stream and the properties at params + 0x7c and + 0x8c
//! direction = direction * rsqrt(|direction|^2)          (skipped when |d|^2 == 0)
//! direction = direction * sample(params + 0x28)
//! ```
//!
//! | Shape | Position | Direction (before the unit scale) |
//! |---|---|---|
//! | 0 | (0, 0, 0) | cone about +x: `(cos t, sin A sin t, cos A sin t)`, `t = u * r1` |
//! | 1 | ring of radius `r2` in the y-z plane | `(0, sin A, cos A)` |
//! | 2 | a table unit vector times `r2` | that vector |
//! | 3 | a table unit vector times `r2` | its negation |
//! | 4 | ring of radius `r2` in the y-z plane | cone about +x, `t = r1` |
//! | 5 | a table unit vector times `r2` | cone about +x, `t = u * r1` |
//! | 6 | the edge of a `b0` by `b1` rectangle in the y-z plane | `(cos r1, ±sin r1, 0)` or `(cos r1, 0, ±sin r1)` |
//! | 7 | a point in that rectangle (`range(-b0, b0)`, `range(-b1, b1)`) | cone about +x, `t = r1` |
//! | 8 | a disc of radius `u * r2` in the y-z plane | `(0, 0, 1)` |
//! | 9 | a point of the y axis, `range(-r2, r2)` | cone about +x, `t = u * r1` |
//!
//! `A` is the first draw as an angle, `u` the next draw scaled to 0..1; `r1`
//! is the property at `+0x8c` in radians and `r2` the one at `+0x7c`.
//!
//! `place`'s `+0x18` effect handle names two floats, `basis`, that shapes 6 and
//! 7 read: the effect datum's `+0x74` and `+0x78`, or the pair `[0x468760]`
//! points at when the handle is none. The caller resolves them.
//!
//! Every x87 step runs on the recompiler's model (`x87::abi`) under the game's
//! control word (53-bit precision, round to nearest), the sine and cosine
//! included, so each product is rounded where the x87 rounds it and each
//! store to binary32 is its own rounding. SSE steps run in retail's operand
//! order under MXCSR `0x1f80`. The reciprocal square root is `rsqrtss`'s
//! model in `simd`. Tag functions go through
//! `sim_objects::functions::curve::evaluate`; the exponent and spline-2
//! kinds (9, 10) it does not carry are a named panic, not a guest call.
//!
//! The unit-vector table (`0x4417f0`, `0x402` entries of three `f32`), the
//! curve tables and every constant outside this file's own are read from the
//! [`Retail`] image, so the stage runs on what the game holds.

use sim_objects::functions::curve::{self, Answer, Decline, Image as CurveImage};
use x87::abi::{self, X87Abi, arith_op, src_kind, unary_op};

use super::birth;
use super::records::Particle;
use super::update::{addss, mulss, subss};
use crate::event;
use crate::random;

/// The read-only words the stage reads: the retail image's data and the tag
/// data the property records point into. An address nothing maps is the
/// implementation's panic.
pub trait Retail {
    fn byte(&self, at: u32) -> u8;

    fn half(&self, at: u32) -> u16 {
        u16::from(self.byte(at)) | u16::from(self.byte(at.wrapping_add(1))) << 8
    }

    fn word(&self, at: u32) -> u32 {
        u32::from(self.half(at)) | u32::from(self.half(at.wrapping_add(2))) << 16
    }
}

/// The unit-vector table's address and size.
pub const VECTORS: u32 = 0x0044_17f0;
pub const VECTOR_COUNT: u32 = 0x402;
/// `[0x45dc54]`: degrees to radians (`0x3c8efa35`).
pub const RADIANS: f32 = f32::from_bits(0x3c8e_fa35);
/// `[0x43f17c]`: a turn in radians (`0x40c90fdb`).
pub const TURN: u32 = 0x40c9_0fdb;
/// `[0x45dc50]`: a draw's scale (`1 / 65535`, as `birth::UNIT_SCALE`).
const UNIT: u32 = 0x3780_0080;
/// `[0x45dbc0]` and `[0x45dbcc]`: one and minus one.
const ONE: f32 = 1.0;
const MINUS_ONE: f32 = -1.0;
/// The values (`ebx`) a property reads: the particle's cached inputs.
pub const VALUES: usize = 16;

/// Offsets in the emitter's shape block (`params`).
pub mod at {
    pub const LIFESPAN: u32 = 0x18;
    pub const SPEED: u32 = 0x28;
    pub const SPIN: u32 = 0x38;
    pub const KIND: u32 = 0x78;
    pub const SIZE: u32 = 0x7c;
    pub const ANGLE: u32 = 0x8c;
}

/// What the stage reads that is not tag data.
pub struct Inputs<'a> {
    /// The input values, `f32` bits (`ebx`); a property indexes them by a
    /// signed 16-bit word.
    pub values: &'a [u32],
    /// The two floats shapes 6 and 7 read (`None` for the other shapes; a
    /// shape that needs them without them is a named panic).
    pub basis: Option<[u32; 2]>,
}

fn f(bits: u32) -> f32 {
    f32::from_bits(bits)
}

/// `fld dword; fstp dword`: a signalling NaN comes out quiet.
fn through_x87(bits: u32) -> u32 {
    if bits & 0x7f80_0000 == 0x7f80_0000 && bits & 0x007f_ffff != 0 { bits | 0x0040_0000 } else { bits }
}

/// `0x246cd0`: the property at `prop` (`esi`), read through `values`.
///
/// ```text
/// y = curve(reference = prop + 8, input = values[[prop]], range = values[[prop + 2]])
/// y = min + (max - min) * clamp01(y)        blob flags & 0xf0 == 0; min, max = blob + 4, + 8
/// [prop + 6] = k >= 0:  [prop + 4] == 1: values[k] + y;  == 2: values[k] * y
/// ```
pub fn sample(r: &dyn Retail, values: &[u32], prop: u32) -> f32 {
    let value = |index: u16| -> u32 {
        let i = index as i16;
        usize::try_from(i)
            .ok()
            .and_then(|i| values.get(i).copied())
            .unwrap_or_else(|| logging::gap!(0, "particles: shape: a property reads an input outside the {} the particle holds (retail reads the frame past them); it reads 0", values.len()))
    };
    let input = through_x87(value(r.half(prop)));
    let range = through_x87(value(r.half(prop.wrapping_add(2))));
    let image = CurveImage {
        one: r.word(0x0045_dbc0),
        shape_scale: r.word(0x0045_df04),
        shape_bias: r.word(0x0045_dc68),
        wave_scale: r.word(0x0045_e058),
        byte: r.word(0x0045_dbb4),
        wrap_high: r.word(0x0045_dc2c),
        wrap_low: r.word(0x0045_dc20),
        shapes: 0x0046_bd48,
        waves: 0x0046_8d48,
    };
    let word = |at: u32| -> Result<u32, std::convert::Infallible> { Ok(r.word(at)) };
    let byte = |at: u32| -> Result<u8, std::convert::Infallible> { Ok(r.byte(at)) };
    let answer = curve::evaluate(&image, super::update::MXCSR, event::CONTROL, prop.wrapping_add(8), input, range, word, byte).unwrap_or_else(|e| match e {});
    let bits = match answer {
        Answer::Value(v) => v,
        Answer::Declined(Decline::Kind) => logging::gap!(0, "particles: shape: property {prop:#x} has an exponent or spline-2 function (kinds 9 and 10), which the typed curve does not carry (0x246cd0)"),
        Answer::Declined(Decline::Float) => logging::gap!(0, "particles: shape: the typed curve declined property {prop:#x} on the float environment (0x246cd0)"),
    };
    let blob = r.word(prop.wrapping_add(0xc));
    let mut y = f(bits);
    if blob == 0 {
        // Retail reads page zero: the flags byte is 0 and so are `min` and `max`.
        logging::gap!((), "particles: shape: a property has no function blob (retail reads page zero); its range is 0..0");
        y = 0.0;
    } else if r.byte(blob.wrapping_add(1)) & 0xf0 == 0 {
        let (min, max) = (f(r.word(blob.wrapping_add(4))), f(r.word(blob.wrapping_add(8))));
        // `comiss 0, y; ja` then `comiss y, 1; jbe`: a NaN passes.
        y = y.clamp(0.0, ONE);
        y = addss(mulss(subss(max, min), y), min);
    }
    let k = r.half(prop.wrapping_add(6)) as i16;
    if k < 0 {
        return y;
    }
    let held = f(value(k as u16));
    match r.half(prop.wrapping_add(4)) {
        1 => addss(held, y),
        2 => mulss(held, y),
        _ => y,
    }
}

/// `0x1462e0`: one draw picks a unit vector of the table.
pub fn unit_vector(r: &dyn Retail, stream: &mut u32) -> [u32; 3] {
    let d = birth::draw(stream);
    let index = (d.wrapping_mul(VECTOR_COUNT) >> 16) as u16 as i16 as i32 as u32;
    let at = VECTORS.wrapping_add(index.wrapping_mul(12));
    [r.word(at), r.word(at.wrapping_add(4)), r.word(at.wrapping_add(8))]
}

/// The x87 the stage computes on.
pub(super) struct Fpu(X87Abi);

impl Fpu {
    pub(super) fn new() -> Self {
        Self(event::state())
    }

    pub(super) fn step(&mut self, what: &str, run: impl FnOnce(&mut X87Abi) -> u32) {
        let code = run(&mut self.0);
        if code & abi::status::MASK != abi::status::OK || self.0.status & abi::SW_ES != 0 {
            logging::gap!((), "particles: shape: the x87 model refuses the {what} ({code:#x}); the step goes on");
        }
    }

    pub(super) fn fild(&mut self, v: u32) {
        self.step("fild", |s| abi::ld_int(s, i64::from(v)));
    }

    pub(super) fn fld(&mut self, bits: u32) {
        self.step("fld", |s| abi::ld_f32(s, bits));
    }

    pub(super) fn dup(&mut self) {
        self.step("fld st0", |s| abi::ld_st(s, 0));
    }

    pub(super) fn fxch(&mut self) {
        self.step("fxch", |s| abi::xch(s, 1));
    }

    pub(super) fn fmul(&mut self, bits: u32) {
        self.step("fmul", |s| abi::arith(s, arith_op::MUL, 0, src_kind::F32, u64::from(bits)));
    }

    /// `fmul st, st(i)`.
    pub(super) fn fmul_st(&mut self, i: u32) {
        self.step("fmul st", |s| abi::arith(s, arith_op::MUL, 0, src_kind::ST, u64::from(i)));
    }

    pub(super) fn unary(&mut self, op: u32) {
        self.step("unary", |s| abi::unary(s, op));
    }

    pub(super) fn fsin(&mut self) {
        self.unary(unary_op::SIN);
    }

    pub(super) fn fcos(&mut self) {
        self.unary(unary_op::COS);
    }

    /// `fstp st(0)`.
    pub(super) fn pop(&mut self) {
        self.step("fstp st0", |s| abi::st_st(s, 0, true));
    }

    /// `fst dword` (`pop` false) or `fstp dword`: the f32 bits.
    pub(super) fn store(&mut self, pop: bool) -> u32 {
        let (code, st) = abi::st_f32(&self.0, 0);
        if code & abi::status::MASK != abi::status::OK {
            logging::gap!((), "particles: shape: the x87 model refuses the store ({code:#x}); the step goes on");
        }
        abi::store_commit(&mut self.0, st.status, pop);
        st.value
    }

    /// `fild draw; fmul [45dc50]; fmul [43f17c]`: a draw as an angle, left
    /// on the stack unrounded.
    pub(super) fn angle(&mut self, draw: u32) {
        self.fild(draw);
        self.fmul(UNIT);
        self.fmul(TURN);
    }

    /// `0x259d0(lo, hi)`: one draw of `stream` scaled into `[lo, hi)`, left in
    /// `st0`.
    pub(super) fn range(&mut self, stream: &mut u32, lo: f32, hi: f32) {
        let from = *stream;
        *stream = random::range(&mut self.0, from, UNIT, lo.to_bits(), hi.to_bits()).unwrap_or_else(|_| logging::gap!(from, "particles: shape: the x87 model refuses the range draw; the stream stays"));
    }
}

/// Which shape `params` names.
pub fn kind(r: &dyn Retail, params: u32) -> Option<u32> {
    let k = r.word(params.wrapping_add(at::KIND));
    if k >= 10 {
        // Retail jumps through a table of ten with this index.
        return logging::gap!(None, "particles: shape: an emitter block names shape {k}, past retail's jump table of ten; the particle keeps its origin and no direction");
    }
    Some(k)
}

/// `0x249170`: the newborn's rate, spin, position and direction.
pub fn shape(r: &dyn Retail, p: &mut Particle, params: u32, inputs: &Inputs<'_>, stream: &mut u32) {
    let values = inputs.values;
    let sample_at = |off: u32| sample(r, values, params.wrapping_add(off));
    birth::finish(p, sample_at(at::LIFESPAN), sample_at(at::SPIN));
    let basis = || inputs.basis.map(|b| [f(b[0]), f(b[1])]).unwrap_or_else(|| logging::gap!([0.0, 0.0], "particles: shape: shape 6 or 7 without the effect's two basis floats (0x249170)"));
    let mut x = Fpu::new();
    let Some(k) = kind(r, params) else { return };
    match k {
        0 => {
            let a = {
                let d = birth::draw(stream);
                x.angle(d);
                x.store(true)
            };
            let polar = mulss(sample_at(at::ANGLE), RADIANS);
            let d2 = birth::draw(stream);
            p.position[0] = 0.0;
            p.position[1] = 0.0;
            x.fild(d2);
            x.fmul(UNIT);
            x.fmul(polar.to_bits());
            x.dup();
            x.fsin();
            x.fxch();
            x.fcos();
            p.velocity[0] = f(x.store(true));
            x.fld(a);
            x.fsin();
            x.fmul_st(1);
            p.velocity[1] = f(x.store(true));
            x.fld(a);
            x.fcos();
            x.fmul_st(1);
            p.velocity[2] = f(x.store(true));
            x.pop();
            p.position[2] = 0.0;
        }
        1 => {
            let d = birth::draw(stream);
            x.angle(d);
            let a = x.store(true);
            let radius = sample_at(at::SIZE);
            x.fld(a);
            x.fsin();
            p.velocity[0] = 0.0;
            p.position[0] = 0.0;
            x.store(false);
            let sin_a = x.store(true);
            x.fld(a);
            p.position[1] = mulss(f(sin_a), radius);
            x.fcos();
            let cos_a = x.store(false);
            p.velocity[1] = f(sin_a);
            p.velocity[2] = f(x.store(true));
            p.position[2] = mulss(f(cos_a), radius);
        }
        2 => {
            let radius = sample_at(at::SIZE);
            let u = unit_vector(r, stream);
            for i in 0..3 {
                p.velocity[i] = f(u[i]);
            }
            for i in 0..3 {
                p.position[i] = mulss(p.velocity[i], radius);
            }
        }
        3 => {
            let u = unit_vector(r, stream);
            let radius = sample_at(at::SIZE);
            for i in 0..3 {
                p.position[i] = mulss(f(u[i]), radius);
            }
            for i in 0..3 {
                p.velocity[i] = subss(0.0, f(u[i]));
            }
        }
        4 => {
            let d = birth::draw(stream);
            x.angle(d);
            let a = x.store(true);
            let polar = mulss(sample_at(at::ANGLE), RADIANS);
            let radius = sample_at(at::SIZE);
            x.fld(a);
            x.fsin();
            p.position[0] = 0.0;
            let sin_a = x.store(true);
            x.fld(a);
            x.fcos();
            p.position[1] = mulss(f(sin_a), radius);
            let cos_a = x.store(true);
            x.fld(polar.to_bits());
            x.fsin();
            p.position[2] = mulss(f(cos_a), radius);
            x.fld(polar.to_bits());
            x.fcos();
            p.velocity[0] = f(x.store(true));
            x.fld(sin_a);
            x.fmul_st(1);
            p.velocity[1] = f(x.store(true));
            x.fmul(cos_a);
            p.velocity[2] = f(x.store(true));
        }
        5 => {
            let d = birth::draw(stream);
            x.angle(d);
            let a = x.store(true);
            let polar = mulss(sample_at(at::ANGLE), RADIANS);
            let d2 = birth::draw(stream);
            x.fild(d2);
            x.fmul(UNIT);
            x.fmul(polar.to_bits());
            let t = x.store(false);
            x.fsin();
            let sin_t = x.store(true);
            let radius = sample_at(at::SIZE);
            x.fld(t);
            x.fcos();
            p.velocity[0] = f(x.store(true));
            x.fld(a);
            x.fsin();
            x.fmul(sin_t);
            p.velocity[1] = f(x.store(true));
            x.fld(a);
            x.fcos();
            x.fmul(sin_t);
            p.velocity[2] = f(x.store(true));
            let u = unit_vector(r, stream);
            for i in 0..3 {
                p.position[i] = mulss(f(u[i]), radius);
            }
        }
        6 => {
            let [b0, b1] = basis();
            let polar = mulss(sample_at(at::ANGLE), RADIANS);
            let along_first = birth::draw(stream) & 1 == 0;
            x.fld(polar.to_bits());
            x.fcos();
            p.position[0] = 0.0;
            p.velocity[0] = f(x.store(true));
            let sign = if birth::draw(stream) & 1 != 0 { MINUS_ONE } else { ONE };
            if along_first {
                p.position[1] = mulss(b0, sign);
                x.range(stream, subss(0.0, b1), b1);
                p.position[2] = f(x.store(true));
                x.fld(polar.to_bits());
                x.fsin();
                p.velocity[2] = 0.0;
                x.fmul(sign.to_bits());
                p.velocity[1] = f(x.store(true));
            } else {
                x.range(stream, subss(0.0, b0), b0);
                p.position[1] = f(x.store(true));
                x.fld(polar.to_bits());
                x.fsin();
                p.position[2] = mulss(b1, sign);
                p.velocity[1] = 0.0;
                x.fmul(sign.to_bits());
                p.velocity[2] = f(x.store(true));
            }
        }
        7 => {
            let [b0, b1] = basis();
            let d = birth::draw(stream);
            x.angle(d);
            let a = x.store(true);
            let polar = mulss(sample_at(at::ANGLE), RADIANS);
            x.fld(polar.to_bits());
            x.fsin();
            p.position[0] = 0.0;
            let sin_p = x.store(true);
            x.range(stream, subss(0.0, b0), b0);
            p.position[1] = f(x.store(true));
            x.range(stream, subss(0.0, b1), b1);
            p.position[2] = f(x.store(true));
            x.fld(polar.to_bits());
            x.fcos();
            p.velocity[0] = f(x.store(true));
            x.fld(a);
            x.fsin();
            x.fmul(sin_p);
            p.velocity[1] = f(x.store(true));
            x.fld(a);
            x.fcos();
            x.fmul(sin_p);
            p.velocity[2] = f(x.store(true));
        }
        8 => {
            let d = birth::draw(stream);
            x.angle(d);
            let a = x.store(true);
            let radius = sample_at(at::SIZE);
            let d2 = birth::draw(stream);
            x.fild(d2);
            x.fmul(UNIT);
            p.position[0] = 0.0;
            x.fmul(radius.to_bits());
            x.fld(a);
            p.velocity[0] = 0.0;
            x.fsin();
            p.velocity[1] = 0.0;
            p.velocity[2] = ONE;
            x.fmul_st(1);
            p.position[1] = f(x.store(true));
            x.fld(a);
            x.fcos();
            x.fmul_st(1);
            p.position[2] = f(x.store(true));
            x.pop();
        }
        9 => {
            let d = birth::draw(stream);
            x.angle(d);
            let a = x.store(true);
            let polar = mulss(sample_at(at::ANGLE), RADIANS);
            let d2 = birth::draw(stream);
            x.fild(d2);
            x.fmul(UNIT);
            x.fmul(polar.to_bits());
            let t = x.store(false);
            x.fsin();
            let sin_t = x.store(true);
            let radius = sample_at(at::SIZE);
            p.position[0] = 0.0;
            x.range(stream, subss(0.0, radius), radius);
            p.position[1] = f(x.store(true));
            x.fld(t);
            x.fcos();
            p.velocity[0] = f(x.store(true));
            x.fld(a);
            x.fsin();
            x.fmul(sin_t);
            p.velocity[1] = f(x.store(true));
            x.fld(a);
            x.fcos();
            x.fmul(sin_t);
            p.velocity[2] = f(x.store(true));
            p.position[2] = 0.0;
        }
        k => unreachable!("shape {k} passed the table check"),
    }
    // The tail at `0x2499be`: unit length by `rsqrtss`, then the speed.
    let v = p.velocity;
    let length_squared = addss(addss(mulss(v[0], v[0]), mulss(v[1], v[1])), mulss(v[2], v[2]));
    // `ucomiss`, `jnp`: only an ordered zero skips the scale.
    if !(length_squared == 0.0) {
        let inverse = f(simd::rsqrtss(0, length_squared.to_bits()) as u32);
        p.velocity[0] = mulss(inverse, v[0]);
        p.velocity[1] = mulss(v[1], inverse);
        p.velocity[2] = mulss(v[2], inverse);
    }
    let speed = sample_at(at::SPEED);
    for c in &mut p.velocity {
        *c = mulss(*c, speed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat address space of one region.
    struct Space {
        base: u32,
        bytes: Vec<u8>,
    }

    impl Retail for Space {
        fn byte(&self, at: u32) -> u8 {
            at.checked_sub(self.base).and_then(|i| self.bytes.get(i as usize)).copied().unwrap_or_else(|| panic!("unmapped {at:#x}"))
        }
    }

    #[test]
    fn an_x87_round_trip_quiets_a_signalling_nan() {
        assert_eq!(through_x87(0x7f80_0001), 0x7fc0_0001);
        assert_eq!(through_x87(0x7fc0_0001), 0x7fc0_0001);
        assert_eq!(through_x87(0x3f80_0000), 0x3f80_0000);
        assert_eq!(through_x87(0xff80_0000), 0xff80_0000);
    }

    #[test]
    fn the_half_and_word_reads_are_little_endian() {
        let s = Space { base: 0x1000, bytes: vec![0x78, 0x56, 0x34, 0x12] };
        assert_eq!(s.half(0x1000), 0x5678);
        assert_eq!(s.word(0x1000), 0x1234_5678);
    }

    #[test]
    fn a_shape_past_the_table_is_a_gap_with_no_shape() {
        let mut bytes = vec![0u8; 0x80];
        bytes[0x78] = 10;
        let s = Space { base: 0, bytes };
        let got = logging::gap::probe(|| kind(&s, 0));
        if let Some(k) = got {
            assert_eq!(k, None);
        }
        let mut ok = vec![0u8; 0x80];
        ok[0x78] = 9;
        assert_eq!(kind(&Space { base: 0, bytes: ok }, 0), Some(9));
    }
}
