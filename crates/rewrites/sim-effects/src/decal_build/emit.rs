//! `pack_vertex_word` `0x180c60` and the absorbed colour pack `0x131ed0`
//! (docs/rewrites/sim-effects/decal-builder-port.md, "The 18 functions" and "Interfaces"); lane D adds `emit`
//! and the quad fan here.

use super::{Fpu, Tuning};

/// `cvttss2si`: the truncation, or the integer indefinite `0x8000_0000` (IE) for a NaN or a
/// value outside `i32`. An inexact truncation raises PE.
fn truncate(fpu: &mut Fpu, bits: u32) -> i32 {
    let f = f32::from_bits(bits);
    if f.is_nan() || f >= 2_147_483_648.0 || f < -2_147_483_648.0 {
        fpu.fp.raise(simd::IE);
        return i32::MIN;
    }
    let i = f as i32;
    if i as f32 != f {
        fpu.fp.raise(simd::PE);
    }
    i
}

/// One component of the packed word: `value` clamped to `[-1, 1]` (a NaN passes), times `scale`,
/// floored. The floor is retail's integer steps and not `f32::floor`: `cvttss2si`, then one
/// less when the truncation is not the value and the value is negative (`cmpneqss`, `cmpltss`,
/// `andps`, `movmskps`, `sub`).
fn component(fpu: &mut Fpu, t: &Tuning, value: u32, scale: u32) -> i32 {
    let clamped = if fpu.comiss(t.neg_unit, value).ja() {
        t.neg_unit
    } else if fpu.comiss(value, t.unit).ja() {
        t.unit
    } else {
        value
    };
    let scaled = fpu.mul(clamped, scale);
    let truncated = truncate(fpu, scaled);
    let f = f32::from_bits(scaled);
    let differs = (truncated as f32) != f;
    let below_zero = f < 0.0;
    truncated.wrapping_sub((differs && below_zero) as i32)
}

/// `0x180c60 (edx: (u, v, shade)) -> eax`: the three floats clamped to `[-1, 1]`, scaled to
/// signed 11, 11 and 10 bits and packed with `u` lowest: `shade << 22 | v << 11 | u`, `u` and
/// `v` masked to 11 bits and the shade's bits above its 10 shifted out.
pub fn pack_vertex_word(fpu: &mut Fpu, t: &Tuning, uvs: &[u32; 3]) -> u32 {
    let u = component(fpu, t, uvs[0], t.pack_uv) as u32 & 0x7ff;
    let v = component(fpu, t, uvs[1], t.pack_uv) as u32 & 0x7ff;
    let shade = component(fpu, t, uvs[2], t.pack_shade) as u32;
    ((shade << 11 | v) << 11) | u
}

/// `0x131ed0 (stack: a vec3) -> eax`: three channels times 255 (x87, 53 bits), each `fistp`'d
/// under the control word's rounding and masked to a byte, packed `x << 16 | y << 8 | z`. No
/// clamp: a channel outside 0..1 wraps in its byte.
pub fn pack_colour(fpu: &mut Fpu, t: &Tuning, c: &[u32; 3]) -> u32 {
    let x = &fpu.x87;
    let k = x.load32(t.byte_scale);
    let scaled = c.map(|v| x.mul(x.load32(v), k));
    let byte = |i: usize| x.fist32(scaled[i]) as u32 & 0xff;
    // The channels leave the stack z first.
    let z = byte(2);
    let y = byte(1);
    let r = byte(0);
    z | y << 8 | r << 16
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b(v: f32) -> u32 {
        v.to_bits()
    }

    fn pack(v: [f32; 3]) -> u32 {
        pack_vertex_word(&mut Fpu::retail(), &Tuning::RETAIL, &v.map(b))
    }

    /// The word for signed components `(u, v, shade)` already floored.
    fn word(u: i32, v: i32, shade: i32) -> u32 {
        (((shade as u32) << 11 | (v as u32 & 0x7ff)) << 11) | (u as u32 & 0x7ff)
    }

    #[test]
    fn the_packed_word_floors_each_component_to_11_11_and_10_bits() {
        assert_eq!(pack([0.0, 0.0, 0.0]), 0);
        // 1.0 * 1023.5 and 511.5 truncate down: the top of each range.
        assert_eq!(pack([1.0, 1.0, 1.0]), word(1023, 1023, 511));
        // -1.0 * 1023.5 = -1023.5 floors to -1024: the bottom.
        assert_eq!(pack([-1.0, -1.0, -1.0]), word(-1024, -1024, -512));
        // 0.5 * 1023.5 = 511.75 floors to 511; -0.5 * 1023.5 = -511.75 floors to -512.
        assert_eq!(pack([0.5, -0.5, 0.0]), word(511, -512, 0));
        // An exact negative integer is not floored again: -1 / 1023.5 * 1023.5 is not exact,
        // but 2^-10 is: -0.0009765625 * 1023.5 = -0.99951171875, which floors to -1.
        assert_eq!(pack([-0.000_976_562_5, 0.0, 0.0]), word(-1, 0, 0));
    }

    #[test]
    fn a_component_beyond_one_clamps_and_a_nan_is_the_integer_indefinite() {
        assert_eq!(pack([7.0, -9.0, 2.0]), pack([1.0, -1.0, 1.0]));
        // NaN passes the clamp, truncates to 0x80000000 (floor fix does not apply), and its
        // 11 bits are zero; the shade keeps the indefinite's low 10 bits (none).
        assert_eq!(pack([f32::NAN, f32::NAN, 0.0]), 0);
        let nan_shade = pack([0.0, 0.0, f32::NAN]);
        assert_eq!(nan_shade, 0, "the indefinite's bit 31 is shifted out");
    }

    #[test]
    fn the_floor_fix_is_retails_integer_steps() {
        // A negative value just below an integer: truncation rounds toward zero, the fix
        // takes one back. Check against f32::floor across the range.
        let t = Tuning::RETAIL;
        let mut fpu = Fpu::retail();
        for i in -20_000..=20_000 {
            let v = i as f32 * 0.000_049_9;
            let want = (v.clamp(-1.0, 1.0) * f32::from_bits(t.pack_uv)).floor() as i32;
            assert_eq!(component(&mut fpu, &t, b(v), t.pack_uv), want, "{v}");
        }
    }

    #[test]
    fn the_colour_pack_rounds_to_nearest_even_and_wraps_each_byte() {
        let pack = |c: [f32; 3]| pack_colour(&mut Fpu::retail(), &Tuning::RETAIL, &c.map(b));
        assert_eq!(pack([1.0, 0.5, 0.0]), 0x00ff_8000, "127.5 rounds to 128");
        assert_eq!(pack([0.0, 0.0, 1.0]), 0xff);
        // 1.5 * 255 = 382.5 rounds to the even 382 = 0x17e, whose byte is 0x7e.
        assert_eq!(pack([1.5, 0.0, 0.0]), 0x007e_0000);
        // No clamp: 2.0 * 255 = 510 = 0x1fe, masked to 0xfe; -1.0 * 255 = -255 -> 0x01.
        assert_eq!(pack([2.0, -1.0, 0.0]), 0x00fe_0100);
    }
}
