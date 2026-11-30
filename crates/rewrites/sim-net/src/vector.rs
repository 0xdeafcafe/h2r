//! The vector codecs the object fields are built from, around the
//! direction quantizer of [`crate::quantize`]:
//!
//! ```text
//!  0x194d30 write   orientation: up (1 bit "is the default (0, 0, 1)", else its 17-bit code),
//!                   then the forward vector as its roll about up, in 8 bits
//!  0x195240 read    the same back; forward is rebuilt by rotating a perpendicular (0x194a10)
//!  0x194c10 write   a vector and its length: 1 bit "shorter than the minimum" (stop), else 0,
//!                   the 17-bit direction code, then the length on a log scale in `bits`
//!  0x195070 read    the same back (a leading 1 bit is the zero vector)
//!  0x194b60 / 0x194ff0   the log scale: round((ln len - ln min) / ((ln max - ln min) / (2^bits - 1)))
//! ```
//!
//! Retail mixes SSE and x87 in these. The x87 parts (control word: 53-bit
//! precision) are done in `f64` with the stores to memory where retail
//! has them (`fst dword` rounds to `f32`); the transcendental functions are
//! the host's, which agree with the FPU's to the last bit of the `f32` they
//! are stored in, but not to every bit of the double (the differential
//! `net_diff` is the judge).

// The comparisons are retail's: a NaN falls on the side `!(a >= b)` says.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::quantize::{self, BadFace, EPSILON, FACES, fistp, float};
use crate::quantize_tables::FACE_PLANES;
use crate::stream::Stream;

/// `0x440b48`, behind `[0x4687b0]`: the up vector sent as one bit.
pub const DEFAULT_UP: [f32; 3] = [0.0, 0.0, 1.0];
/// `0x440b30`, behind `[0x4687a8]`.
const AXIS_A: [f32; 3] = [1.0, 0.0, 0.0];
/// `0x440b3c`, behind `[0x4687ac]`.
const AXIS_B: [f32; 3] = [0.0, 1.0, 0.0];
/// `0x45e06c`: 1/63.
const INV_63: f32 = f32::from_bits(0x3c82_0821);
/// `0x45dddc`.
const PI: f32 = f32::from_bits(0x4049_0fdb);
/// `0x45df50`.
const NEG_PI: f32 = f32::from_bits(0xc049_0fdb);
/// `0x45e308`: 254 / 2 pi.
const ROLL_SCALE: f32 = f32::from_bits(0x4221_b390);
/// `0x45e304`: 1/254.
const INV_254: f32 = f32::from_bits(0x3b81_0204);

/// The vector has no nearest face (NaN): retail indexes before its table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoFace;

/// `fldln2; fxch; fyl2x`: `ln2 * log2(x)`.
fn ln(x: f64) -> f64 {
    x.log2() * std::f64::consts::LN_2
}

/// The squared length by `(a*a + b*b) + c*c`, in double precision.
fn sum_squares(a: f32, b: f32, c: f32) -> f64 {
    let [a, b, c] = [a, b, c].map(f64::from);
    (a * a + b * b) + c * c
}

/// `0x194b60`: writes `len` in `bits` bits on the log scale between `min`
/// and `max`. `ln min` goes through a 32-bit store between the two uses.
pub fn log_scale_write(w: &mut Stream, len: f32, min: f32, max: f32, bits: u32) {
    let levels = f64::from((1u32 << bits) - 1);
    let ln_min = f64::from(ln(f64::from(min)) as f32);
    let a = ln(f64::from(len)) - ln_min;
    let b = ln(f64::from(max)) - ln_min;
    let q = (a / (b / levels)) as f32;
    w.write_bits(fistp(q) as u32, bits);
}

/// `0x194ff0`: the length of `bits` bits on the log scale; 0 is `min`, the
/// top value `max`.
pub fn log_scale_read(r: &mut Stream, min: f32, max: f32, bits: u32) -> f32 {
    let v = r.read_bits(bits) as i32;
    if v == 0 {
        return min;
    }
    let levels = (1i32 << bits) - 1;
    if v >= levels {
        return max;
    }
    let sum = ln(f64::from(min)) * f64::from(levels - v) + f64::from(v) * ln(f64::from(max));
    let y = sum / f64::from(levels);
    (y * std::f64::consts::LOG2_E).exp2() as f32
}

/// `0x194c10`: `v` as a direction and a length. The length is clamped to
/// `max`; under `min` (or NaN) only a set bit is sent.
pub fn write_magnitude_vector(w: &mut Stream, v: [f32; 3], min: f32, max: f32, bits: u32) -> Result<(), NoFace> {
    let len = sum_squares(v[2], v[0], v[1]).sqrt();
    let (dir, length) = if f64::from(EPSILON) > len.abs() {
        (v, 0.0f32)
    } else {
        let len = len as f32;
        let s = 1.0 / len;
        ([s * v[0], s * v[1], s * v[2]], len)
    };
    let clamped = if length > max { max } else { length };
    if !(clamped >= min) {
        w.write_bit(true);
        return Ok(());
    }
    w.write_bit(false);
    quantize::write(w, dir).ok_or(NoFace)?;
    log_scale_write(w, clamped, min, max, bits);
    Ok(())
}

/// The point on a face's plane a code names, as the inline decodes of
/// `0x194d30` and `0x195070` have it: the three sums are held in double
/// precision and stored once.
fn plane_point_wide(code: u32) -> Result<[f32; 3], BadFace> {
    let face = (code >> 12) as usize;
    if face >= FACES {
        return Err(BadFace(code >> 12));
    }
    let m = FACE_PLANES[face].map(float);
    let mut u = (code & 63) as f32 * INV_63 * 2.0;
    let mut v = (code >> 6 & 63) as f32 * INV_63 * 2.0;
    let mut n = 0.0f32;
    if m[0] != 1.0 {
        u = m[0] * u;
        v = m[0] * v;
        n = m[0] * n;
    }
    let [u, v, n] = [u, v, n].map(f64::from);
    let m = m.map(f64::from);
    Ok([
        (((n * m[7] + v * m[4]) + u * m[1]) + m[10]) as f32,
        (((n * m[8] + v * m[5]) + u * m[2]) + m[11]) as f32,
        (((n * m[9] + v * m[6]) + u * m[3]) + m[12]) as f32,
    ])
}

/// `0x195070`: reads what [`write_magnitude_vector`] wrote.
pub fn read_magnitude_vector(r: &mut Stream, min: f32, max: f32, bits: u32) -> Result<[f32; 3], BadFace> {
    if r.read_bit() {
        // `[0x4687a4]`, 0x440af4: (0, 0, 0).
        return Ok([0.0; 3]);
    }
    let p = plane_point_wide(r.read_bits(quantize::BITS));
    // The magnitude is read either way, so the stream stays in step.
    let p = match p {
        Ok(p) => p,
        Err(e) => {
            r.bad_face = true;
            log_scale_read(r, min, max, bits);
            return Err(e);
        }
    };
    let len = sum_squares(p[0], p[2], p[1]).sqrt();
    let d = if f64::from(EPSILON) > len.abs() {
        p
    } else {
        let s = 1.0 / len as f32;
        [s * p[0], s * p[1], s * p[2]]
    };
    let m = log_scale_read(r, min, max, bits);
    Ok([d[0] * m, d[1] * m, d[2] * m])
}

/// `0x194870`: from `u` the unit vectors `r` (`u` crossed with whichever
/// axis it is least along; `AXIS_B` crossed with `u` for the other) and
/// `s = u x r`.
pub fn basis(u: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let [u0, u1, u2] = u;
    let [a0, a1, a2] = AXIS_A;
    let [b0, b1, b2] = AXIS_B;
    let (ua, ub) = (u.map(f64::from), u.map(f64::from));
    let d1 = (f64::from(a1) * ua[1] + ua[2] * f64::from(a2) + ua[0] * f64::from(a0)).abs();
    let d2 = (f64::from(b1) * ub[1] + ub[0] * f64::from(b0) + f64::from(b2) * ub[2]).abs();
    let r = if d2 > d1 {
        [u1 * a2 - a1 * u2, u2 * a0 - u0 * a2, a1 * u0 - u1 * a0]
    } else {
        [b1 * u2 - b2 * u1, b2 * u0 - u2 * b0, u1 * b0 - b1 * u0]
    };
    let r = quantize::normalize(r);
    let s = [u1 * r[2] - u2 * r[1], u2 * r[0] - u0 * r[2], r[1] * u0 - u1 * r[0]];
    (r, quantize::normalize(s))
}

/// `0x1949b0`: the roll of `forward` about `up`, from -pi to pi, as the
/// FPU's `fpatan` leaves it (not yet stored to 32 bits).
pub fn roll_angle(up: [f32; 3], forward: [f32; 3]) -> f64 {
    let (r, s) = basis(up);
    let [f0, f1, f2] = forward.map(f64::from);
    let [s0, s1, s2] = s.map(f64::from);
    let [r0, r1, r2] = r.map(f64::from);
    let dot_s = (s0 * f0 + s1 * f1) + s2 * f2;
    let dot_r = (r0 * f0 + r2 * f2) + r1 * f1;
    dot_s.atan2(dot_r)
}

/// `0x194a10`: the forward vector `angle` about `up` from the first basis
/// vector.
pub fn rotate_forward(up: [f32; 3], angle: f32) -> [f32; 3] {
    let (v, _) = basis(up);
    let [u0, u1, u2] = up;
    let [v0, v1, v2] = v;
    let sin = f64::from(angle).sin() as f32;
    let cos = f64::from(angle).cos() as f32;
    let dot = (v2 * u2 + u0 * v0) + v1 * u1;
    let k = dot * (1.0 - cos);
    let a = v2 * u0 - u2 * v0;
    let c = u1 * v0 - v1 * u0;
    let x = (u0 * k + v0 * cos) - (u2 * v1 - v2 * u1) * sin;
    let y = (v1 * cos + u1 * k) - a * sin;
    let z = (v2 * cos + u2 * k) - c * sin;
    quantize::normalize([x, y, z])
}

/// `0x194d30`: `up` and then `forward`'s roll about it.
pub fn write_orientation(w: &mut Stream, up: [f32; 3], forward: [f32; 3]) -> Result<(), NoFace> {
    let is_default = up.iter().zip(DEFAULT_UP).all(|(a, d)| f64::from(EPSILON) > (f64::from(*a) - f64::from(d)).abs());
    let local = if is_default {
        w.write_bit(true);
        DEFAULT_UP
    } else {
        w.write_bit(false);
        let code = quantize::encode(up).ok_or(NoFace)?;
        w.write_bits(code, quantize::BITS);
        // The sender rolls about the up the receiver will see.
        let p = plane_point_wide(code).expect("encode names a face of the table");
        let len = sum_squares(p[1], p[2], p[0]).sqrt();
        if f64::from(EPSILON) > len.abs() {
            p
        } else {
            let s = 1.0 / len as f32;
            [s * p[0], p[1] * s, p[2] * s]
        }
    };
    let angle = roll_angle(local, forward);
    let q = ((angle - f64::from(NEG_PI)) * f64::from(ROLL_SCALE)) as f32;
    w.write_bits(fistp(q) as u32, 8);
    Ok(())
}

/// `0x195240`: up, then forward. A code whose face is not in the table
/// is a [`BadFace`] after the roll's bits are read.
pub fn read_orientation(r: &mut Stream) -> Result<([f32; 3], [f32; 3]), BadFace> {
    let up = if r.read_bit() { Ok(DEFAULT_UP) } else { quantize::read(r) };
    let v = r.read_bits(8) as i32;
    let angle = if v == 0 {
        NEG_PI
    } else if v >= 254 {
        PI
    } else {
        ((v as f32 * PI) - ((254 - v) as f32 * PI)) * INV_254
    };
    up.map(|up| (up, rotate_forward(up, angle)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    #[test]
    fn the_log_scale_runs_from_min_to_max() {
        let (min, max) = (0.03, 350.0);
        for (len, want) in [(min, 0), (max, 1023)] {
            let mut w = Stream::writer(4);
            log_scale_write(&mut w, len, min, max, 10);
            assert_eq!(Stream::reader(w.bytes()).read_bits(10), want, "{len}");
        }
        let mut w = Stream::writer(4);
        log_scale_write(&mut w, 3.0, min, max, 10);
        let mut r = Stream::reader(w.bytes());
        let back = log_scale_read(&mut r, min, max, 10);
        assert!((back / 3.0 - 1.0).abs() < 0.01, "{back}");
        // The ends read as themselves.
        let mut r = Stream::reader(&[0; 4]);
        assert_eq!(log_scale_read(&mut r, min, max, 10), min);
        let mut r = Stream::reader(&[0xff; 4]);
        assert_eq!(log_scale_read(&mut r, min, max, 10), max);
    }

    #[test]
    fn a_short_vector_is_one_bit_and_a_long_one_is_a_code_and_a_length() {
        let mut w = Stream::writer(8);
        write_magnitude_vector(&mut w, [0.001, 0.0, 0.0], 0.03, 350.0, 10).unwrap();
        assert_eq!(w.pos, 1);
        let mut w = Stream::writer(8);
        write_magnitude_vector(&mut w, [0.0, 3.0, 4.0], 0.03, 350.0, 10).unwrap();
        assert_eq!(w.pos, 1 + 17 + 10);
        let got = read_magnitude_vector(&mut Stream::reader(w.bytes()), 0.03, 350.0, 10).unwrap();
        assert!(dot(got, [0.0, 0.6, 0.8]) / dot(got, got).sqrt() > 0.998, "{got:?}");
        assert!((dot(got, got).sqrt() / 5.0 - 1.0).abs() < 0.01);
        // A length over the maximum is clamped to it.
        let mut w = Stream::writer(8);
        write_magnitude_vector(&mut w, [1000.0, 0.0, 0.0], 0.03, 350.0, 10).unwrap();
        let got = read_magnitude_vector(&mut Stream::reader(w.bytes()), 0.03, 350.0, 10).unwrap();
        assert!((dot(got, got).sqrt() / 350.0 - 1.0).abs() < 1e-4);
        // A leading 1 bit read is the zero vector.
        assert_eq!(read_magnitude_vector(&mut Stream::reader(&[1]), 0.03, 350.0, 10).unwrap(), [0.0; 3]);
    }

    #[test]
    fn the_default_up_is_a_bit_and_a_roll() {
        let mut w = Stream::writer(8);
        write_orientation(&mut w, DEFAULT_UP, [1.0, 0.0, 0.0]).unwrap();
        assert_eq!(w.pos, 1 + 8);
        let (up, fwd) = read_orientation(&mut Stream::reader(w.bytes())).unwrap();
        assert_eq!(up, DEFAULT_UP);
        assert!(dot(fwd, [1.0, 0.0, 0.0]) > 0.99, "{fwd:?}");
    }

    #[test]
    fn an_orientation_comes_back_close() {
        let up = quantize::normalize([0.3, -0.5, 0.8]);
        let (r, _) = basis(up);
        let fwd = r;
        let mut w = Stream::writer(8);
        write_orientation(&mut w, up, fwd).unwrap();
        assert_eq!(w.pos, 1 + 17 + 8);
        let (up2, fwd2) = read_orientation(&mut Stream::reader(w.bytes())).unwrap();
        assert!(dot(up, up2) > 0.998, "{up2:?}");
        assert!(dot(fwd, fwd2) > 0.97, "{fwd2:?}");
    }

    #[test]
    fn the_basis_is_orthonormal() {
        for u in [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], quantize::normalize([0.2, 0.9, -0.3])] {
            let (r, s) = basis(u);
            assert!(dot(r, u).abs() < 1e-5 && dot(s, u).abs() < 1e-5 && dot(r, s).abs() < 1e-5);
            assert!((dot(r, r) - 1.0).abs() < 1e-5 && (dot(s, s) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn a_roll_of_zero_is_the_first_basis_vector() {
        let up = quantize::normalize([0.1, 0.2, 0.9]);
        let (r, _) = basis(up);
        assert!(dot(rotate_forward(up, 0.0), r) > 0.9999);
        assert!(roll_angle(up, r).abs() < 1e-3);
    }
}
