//! The unit-vector quantizer the object codecs send aim and facing
//! directions through: `0x24f590` (vector to code), `0x24f6b0` (code to
//! vector), `0x2bb130` (nearest face) and the 17-bit write `0x194bc0`.
//!
//! The sphere is cut into 20 faces, one per vertex of a dodecahedron (the
//! face centres, `FACE_CENTRES` at `0x475340`). A direction goes
//!
//! ```text
//!  1. octant  bit0 = !(x > 0), bit1 = !(y > 0), bit2 = !(z > 0)       (0x2bb130)
//!  2. face    the best dot product with the four centres OCTANT_FACES (0x475a70) lists for it
//!  3. project v * (plane constant / dot), less the face origin (FACE_PLANES +0x28 at 0x475480),
//!             then (u, w) = the plane's two axes dotted with it
//!  4. code    face << 12 | w6 << 6 | u6,   n6 = int(n * 0.5 * 63) & 63   (17 bits)
//! ```
//!
//! The decode takes the six-bit fields as unsigned (0 to 63, times 2/63),
//! rebuilds the point on the plane and normalises it (`0x30bf0`, a tail
//! call: the sum is held in double precision and a length under 1e-4
//! leaves the vector as it was). The planes keep both coordinates
//! non-negative for any direction the face is picked for, so the mask loses
//! nothing. A code whose face number is past 19 is read in retail from the
//! words that follow the table in the image; here it is a [`BadFace`].
//!
//! Not here: the position grid `0x86d20` snaps a position into a BSP leaf
//! (`0x14a280`, a probe of 14 neighbouring cells) and needs the world; the
//! effect code `0xab5e0` is two 4-bit strengths and two ids, no vector.

// The comparisons are retail's: a NaN falls on the side `!(a > b)` says.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::quantize_tables::{FACE_CENTRES, FACE_PLANES, OCTANT_FACES};
use crate::stream::Stream;

/// Bits of the code on the wire (`0x194bf4` writes 17).
pub const BITS: u32 = 17;
/// Faces.
pub const FACES: usize = 20;

/// `0x45dbbc`.
const HALF: f32 = 0.5;
/// `0x45ddc0`.
const SIX_BITS: f32 = 63.0;
/// `0x45e188`: 2/63.
const STEP: f32 = f32::from_bits(0x3d02_0821);
/// `0x45dbdc`: the normalise's epsilon.
pub(crate) const EPSILON: f32 = f32::from_bits(0x38d1_b717);

/// A code whose face number is not one of the 20.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadFace(pub u32);

/// `cvttss2si`: truncates; out of range and NaN give `i32::MIN`.
fn cvtt(f: f32) -> i32 {
    if f.is_nan() || f >= 2_147_483_648.0 || f < -2_147_483_648.0 { i32::MIN } else { f as i32 }
}

pub(crate) fn float(word: u32) -> f32 {
    f32::from_bits(word)
}

/// `fld dword; fistp dword` under retail's control word: round to nearest
/// even; out of range or NaN is the integer indefinite, `i32::MIN`.
pub fn fistp(v: f32) -> i32 {
    let r = v.round_ties_even();
    if (-2_147_483_648.0..2_147_483_648.0).contains(&r) { r as i32 } else { i32::MIN }
}

/// `0x2bb130`: the face whose centre has the greatest dot product with `v`
/// (the best of four, ties to the earlier), and that dot product. `None`
/// when no dot product beats -1, which only a NaN does (retail then
/// returns -1 and the encode indexes before its table).
pub fn nearest_face(v: [f32; 3]) -> Option<(usize, f32)> {
    let octant = usize::from(!(v[0] > 0.0)) | usize::from(!(v[1] > 0.0)) << 1 | usize::from(!(v[2] > 0.0)) << 2;
    let mut best = -1.0f32;
    let mut face = None;
    for &f in &OCTANT_FACES[octant] {
        let c = &FACE_CENTRES[f as usize];
        let dot = float(c[2]) * v[2] + float(c[1]) * v[1] + v[0] * float(c[0]);
        if dot > best {
            best = dot;
            face = Some(f as usize);
        }
    }
    face.map(|f| (f, best))
}

/// `0x24f590`: the 17-bit code of the direction `v`; `None` for a vector
/// with no nearest face (NaN).
pub fn encode(v: [f32; 3]) -> Option<u32> {
    let (face, dot) = nearest_face(v)?;
    let scale = float(FACE_CENTRES[face][3]) / dot;
    let (mut x, mut y, mut z) = (v[0] * scale, v[1] * scale, v[2] * scale);
    let m = FACE_PLANES[face].map(float);
    let (u, w) = if m[0] == 0.0 {
        (0.0, 0.0)
    } else {
        x -= m[10];
        y -= m[11];
        z -= m[12];
        if m[0] != 1.0 {
            let k = 1.0 / m[0];
            x *= k;
            y *= k;
            z *= k;
        }
        (m[3] * z + m[2] * y + m[1] * x, m[6] * z + m[5] * y + m[4] * x)
    };
    let u6 = cvtt(u * HALF * SIX_BITS) as u32 & 63;
    let w6 = cvtt(w * HALF * SIX_BITS) as u32 & 63;
    Some((face as u32) << 12 | w6 << 6 | u6)
}

/// `0x30bf0`: scales `v` to length 1 unless its length is under 1e-4. The
/// sum is `(x*x + y*y) + z*z` in double precision.
pub fn normalize(v: [f32; 3]) -> [f32; 3] {
    let [x, y, z] = v.map(f64::from);
    let length = ((x * x + y * y) + z * z).sqrt();
    if f64::from(EPSILON) > length.abs() {
        return v;
    }
    let s = 1.0 / length as f32;
    [v[0] * s, s * v[1], s * v[2]]
}

/// `0x24f6b0`: the direction a code stands for.
pub fn decode(code: u32) -> Result<[f32; 3], BadFace> {
    let face = (code >> 12) as usize;
    if face >= FACES {
        return Err(BadFace(code >> 12));
    }
    let m = FACE_PLANES[face].map(float);
    let (mut u, mut w, mut n) = ((code & 63) as f32 * STEP, (code >> 6 & 63) as f32 * STEP, 0.0f32);
    if m[0] != 1.0 {
        u *= m[0];
        w *= m[0];
        n *= m[0];
    }
    Ok(normalize([
        m[7] * n + m[4] * w + m[1] * u + m[10],
        m[8] * n + m[5] * w + m[2] * u + m[11],
        m[9] * n + m[6] * w + m[3] * u + m[12],
    ]))
}

/// `0x194bc0`: writes `v`'s code in 17 bits and returns it; `None` as
/// [`encode`] (retail writes the garbage its out-of-table read made).
pub fn write(w: &mut Stream, v: [f32; 3]) -> Option<u32> {
    let code = encode(v)?;
    w.write_bits(code, BITS);
    Some(code)
}

/// The read the unit decode inlines (`0x9e688`): 17 bits, then [`decode`].
pub fn read(r: &mut Stream) -> Result<[f32; 3], BadFace> {
    let d = decode(r.read_bits(BITS));
    r.bad_face |= d.is_err();
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
        a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
    }

    #[test]
    fn the_tables_are_what_the_disassembly_says() {
        for c in &FACE_CENTRES {
            let v = [float(c[0]), float(c[1]), float(c[2])];
            assert!((dot(v, v) - 1.0).abs() < 1e-6);
            assert_eq!(c[3], FACE_CENTRES[0][3]);
        }
        assert!((float(FACE_CENTRES[0][3]) - 1.511_523).abs() < 1e-6);
        assert!(FACE_PLANES.iter().all(|p| float(p[0]) == 1.0));
        // Each octant lists four faces whose centres lie on its side.
        for (octant, faces) in OCTANT_FACES.iter().enumerate() {
            for &f in faces {
                for axis in 0..3 {
                    let c = float(FACE_CENTRES[f as usize][axis]);
                    let negative = octant >> axis & 1 != 0;
                    assert!(if negative { c <= 0.0 } else { c >= 0.0 }, "octant {octant} face {f} axis {axis}");
                }
            }
        }
    }

    #[test]
    fn the_nearest_face_is_the_best_of_the_octants_four() {
        // x = 0 is not positive: octant 1, whose faces are 1, 2, 4 and 18.
        let (face, d) = nearest_face([0.0, 1.0, 0.0]).unwrap();
        assert_eq!(face, 1);
        assert!((d - 0.934_172).abs() < 1e-6);
        assert_eq!(nearest_face([0.0, 1.0, 0.0]), nearest_face([-0.0, 1.0, 0.0]));
        let s = 0.577_350_3;
        let (face, d) = nearest_face([s, s, s]).unwrap();
        assert_eq!(face, 3);
        assert!((d - 1.0).abs() < 1e-6);
        assert_eq!(nearest_face([f32::NAN; 3]), None);
    }

    #[test]
    fn a_code_is_face_then_w_then_u() {
        // Worked from the disassembly: face 1, u = 1.0 (31), w = -4e-7 (0).
        assert_eq!(encode([0.0, 1.0, 0.0]), Some(1 << 12 | 31));
        assert_eq!(encode([f32::NAN; 3]), None);
        let code = encode([0.3, 0.8, 0.5]).unwrap();
        assert!(code >> 12 < FACES as u32);
    }

    #[test]
    fn a_direction_comes_back_within_the_grid() {
        let mut worst = 1.0f32;
        for i in 0..40 {
            for j in 0..40 {
                let (a, b) = (i as f32 / 40.0 * std::f32::consts::TAU, (j as f32 / 40.0 - 0.5) * std::f32::consts::PI);
                let v = [b.cos() * a.cos(), b.cos() * a.sin(), b.sin()];
                let back = decode(encode(v).unwrap()).unwrap();
                worst = worst.min(dot(v, back));
            }
        }
        assert!(worst > 0.998, "worst dot {worst}");
    }

    #[test]
    fn a_face_past_the_table_is_refused() {
        assert_eq!(decode(20 << 12), Err(BadFace(20)));
        assert_eq!(decode(31 << 12 | 0xfff), Err(BadFace(31)));
        assert!(decode(19 << 12).is_ok());
    }

    #[test]
    fn the_write_is_17_bits_and_the_read_returns_the_decode() {
        let mut w = Stream::writer(8);
        let code = write(&mut w, [-0.4, 0.2, -0.9]).unwrap();
        assert_eq!(w.pos, 17);
        let mut r = Stream::reader(w.bytes());
        assert_eq!(read(&mut r), decode(code));
        assert_eq!(r.pos, 17);
    }

    #[test]
    fn a_vector_shorter_than_epsilon_is_left_alone() {
        let tiny = [3e-5, 0.0, 0.0];
        assert_eq!(normalize(tiny), tiny);
        assert_eq!(normalize([0.0, 2.0, 0.0]), [0.0, 1.0, 0.0]);
    }
}
