//! Colour functions for lights and particles. Float values stay as guest
//! words to preserve the SSE and x87 rounding modes.

use crate::colour_pass::constant::PACK_SCALE;
use crate::function_eval::constant::{BYTE, ONE};
use crate::light_constants::{Error, Sse, X87};
use guest_layout::memory::GuestMemory;
use x87::abi::{self, arith_op, src_kind};

const COLOUR_WEIGHT_SCALE: u32 = 0x0047_ff50;
const THREE: u32 = 0x0045_dee0;
const DEFAULT_COLOUR: u32 = 0x0046_86cc;

fn double(m: &dyn GuestMemory, at: u32) -> Result<u64, Error> {
    Ok(u64::from(m.u32(at)?) | u64::from(m.u32(at + 4)?) << 32)
}

/// 0x13bc00 interpolates the four packed bytes in parallel, with signed
/// high-word multiplication and saturation of the final 16-bit lanes.
fn interpolate(a: u32, b: u32, weight: i16) -> u32 {
    let mut result = 0;
    for lane in 0..4 {
        let lo = ((a >> (lane*8)) & 255) as i32;
        let hi = ((b >> (lane*8)) & 255) as i32;
        let high_word = ((hi-lo)*8 * i32::from(weight)) >> 16;
        result |= ((lo + ((high_word+1) >> 1)).clamp(0,255) as u32) << (lane*8);
    }
    result
}

pub fn colour(m: &dyn GuestMemory, reference: u32, value: u32, fcw: u16, mxcsr: u32) -> Result<u32, Error> {
    let p = m.u32(reference+4)?;
    if p == 0 || m.i32(reference)? <= 0 { return Ok(u32::MAX); }
    let flags = m.u8(p+1)?;
    let kind = flags >> 4;
    if m.u8(p)? == 1 && (flags & 1 == 0 || kind <= 1) { return Ok(m.u32(p+4)?); }
    let mut s = Sse { mxcsr };
    let one = m.u32(ONE)?;
    let v = s.clamp(value, 0, one)?;
    let (a, b, t) = match kind {
        0 => {
            let v = s.mul(v, m.u32(PACK_SCALE)?)?;
            let v = super::states::integer_value(f32::from_bits(v), fcw) & 255;
            return Ok(0xff00_0000 | (v * 0x010101));
        }
        1 => return Ok(m.u32(p+4)?),
        2 => (4, 16, v),
        3 | 4 => {
            let mut x = X87::new(fcw);
            x.fld(v)?;
            if kind == 3 { x.arith_st(arith_op::ADD, 0)?; }
            else { X87::ok(abi::arith(&mut x.0, arith_op::MUL, 0, src_kind::F64, double(m, THREE)?))?; }
            let v = x.fstp_m32()?;
            // 0x16ae0 truncates a nonnegative input. NaNs give the
            // integer-indefinite result and do not satisfy its negative test.
            let segment = simd::cvttss2si(&mut s.mxcsr, v).map_err(|_| Error::Simd)? as i32;
            x.fild(segment)?;
            x.arith_m(arith_op::SUBR, v)?;
            let fraction = x.fstp_m32()?;
            if kind == 3 {
                if segment == 0 { (4, 8, fraction) }
                else { (8, 16, if segment >= 2 { one } else { fraction }) }
            } else {
                let (i,t) = if segment >= 3 { (2,one) } else { (segment as u32, fraction) };
                let offset = i.wrapping_mul(4).wrapping_add(4);
                (offset, offset.wrapping_add(4), t)
            }
        }
        _ => return Ok(u32::MAX),
    };
    let weight = s.mul(t, m.u32(COLOUR_WEIGHT_SCALE)?)?;
    let weight = simd::cvtss2si(&mut s.mxcsr, weight).map_err(|_| Error::Simd)? as i16;
    Ok(interpolate(m.u32(p.wrapping_add(a))?, m.u32(p.wrapping_add(b))?, weight))
}

/// Writes of 0x131bb0, or the default RGB triplet for a missing function.
pub fn rgb(m: &dyn GuestMemory, reference: u32, value: u32, fcw: u16, mxcsr: u32) -> Result<[u32;3],Error> {
    if m.u32(reference+4)? == 0 || m.i32(reference)? <= 0 {
        let p = m.u32(DEFAULT_COLOUR)?;
        return Ok([m.u32(p+4)?,m.u32(p+8)?,m.u32(p+12)?]);
    }
    let packed = colour(m, reference, value, fcw, mxcsr)?;
    let scale = m.u32(BYTE)?;
    let mut x = X87::new(fcw);
    let mut out = [0;3];
    for (lane,shift) in out.iter_mut().zip([16,8,0]) {
        x.fild(((packed >> shift) & 255) as i32)?;
        x.fmul_m(scale)?;
        *lane = x.fstp_m32()?;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    #[test]
    fn packed_colour_interpolates_each_byte_with_signed_deltas() {
        let mut m = FakeGuest::new();
        let (reference, blob) = (0x1000, 0x2000);
        m.put_u32(reference, 32).put_u32(reference+4, blob)
            .put_u8(blob, 2).put_u8(blob+1, 2 << 4)
            .put_u32(blob+4, 0xff10_e040)
            .put_u32(blob+16, 0x7f30_2080)
            .put_f32(ONE, 1.0)
            .put_f32(COLOUR_WEIGHT_SCALE, 16384.0);
        assert_eq!(colour(&m, reference, 0.5f32.to_bits(), 0x37f, 0x1f80), Ok(0xbf20_8060));
    }
}
