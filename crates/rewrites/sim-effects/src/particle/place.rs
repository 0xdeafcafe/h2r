//! The placement leaves the emitter step and the birth tail call: `0x143070`,
//! `0x142eb0`, `0x142da0`, `0x1201a0` and `0x2ba3e0`
//! (docs/rewrites/sim-effects/sim-effects.md, "Emitter step and birth tail").
//!
//! A matrix is nine `f32`, row-major in memory: row `i` (`m[3i..3i+3]`) is
//! the image of the `i`th axis, so `v * m = v.x * row0 + v.y * row1 +
//! v.z * row2` ([`mat3_vec`]). Every float is one SSE scalar op on the
//! `simd` model, destination operand first as the code issues it
//! ([`super::update`]'s `mulss`, `addss` and `subss`); the sines, cosines
//! and the products stored from the x87 run on the recompiler's model under
//! the game's control word ([`super::shape::Fpu`]); the x87 sums and the
//! square root are binary64, which is the 53-bit control word's precision.

use super::birth::BIRTH_EPSILON;
use super::shape::Fpu;
use super::update::{addss, mulss, subss};

/// `0x143070(eax = out, ecx = v, edx = m)`: the vector through the matrix.
pub fn mat3_vec(m: &[f32; 9], v: [f32; 3]) -> [f32; 3] {
    [
        addss(addss(mulss(m[6], v[2]), mulss(m[3], v[1])), mulss(m[0], v[0])),
        addss(addss(mulss(m[7], v[2]), mulss(m[1], v[0])), mulss(m[4], v[1])),
        addss(addss(mulss(m[8], v[2]), mulss(m[2], v[0])), mulss(m[5], v[1])),
    ]
}

/// `0x142eb0(eax = out, edx = a, ecx = b)`: the product of two matrices. The
/// code copies an input that is also the output first, so this takes both
/// by value.
pub fn mat3_mul(a: &[f32; 9], b: &[f32; 9]) -> [f32; 9] {
    let sum = |t0: f32, t1: f32, t2: f32| addss(addss(t0, t1), t2);
    [
        sum(mulss(a[0], b[0]), mulss(a[3], b[1]), mulss(b[2], a[6])),
        sum(mulss(a[4], b[1]), mulss(a[1], b[0]), mulss(a[7], b[2])),
        sum(mulss(a[5], b[1]), mulss(a[2], b[0]), mulss(a[8], b[2])),
        sum(mulss(a[3], b[4]), mulss(b[3], a[0]), mulss(b[5], a[6])),
        sum(mulss(a[7], b[5]), mulss(a[4], b[4]), mulss(a[1], b[3])),
        sum(mulss(a[8], b[5]), mulss(a[5], b[4]), mulss(a[2], b[3])),
        sum(mulss(a[0], b[6]), mulss(a[3], b[7]), mulss(a[6], b[8])),
        sum(mulss(a[7], b[8]), mulss(a[4], b[7]), mulss(a[1], b[6])),
        sum(mulss(a[8], b[8]), mulss(a[5], b[7]), mulss(a[2], b[6])),
    ]
}

/// `0x142da0(eax = out; stack: a1, a2, a3)`, `ret 0xc`: the matrix of three
/// angles (radians). The first and second row's first two words are x87
/// products of the stored sines and cosines, rounded once to `f32` as
/// `fstp dword` does.
pub fn euler(a1: f32, a2: f32, a3: f32) -> [f32; 9] {
    let mut x = Fpu::new();
    let mut trig = |angle: f32, sin: bool| -> f32 {
        x.fld(angle.to_bits());
        if sin { x.fsin() } else { x.fcos() }
        f32::from_bits(x.store(true))
    };
    let c3 = trig(a3, false);
    let s3 = trig(a3, true);
    let c2 = trig(a2, false);
    let s2 = trig(a2, true);
    let c1 = trig(a1, false);
    let s1 = trig(a1, true);
    let mut product = |p: f32, q: f32| -> f32 {
        x.fld(p.to_bits());
        x.fmul(q.to_bits());
        f32::from_bits(x.store(true))
    };
    let (m0, m1) = (product(c1, c2), product(s1, c2));

    let c1c3 = mulss(c1, c3);
    let c1s3 = mulss(c1, s3);
    let s1c3 = mulss(s1, c3);
    let s1s3 = mulss(s1, s3);
    let m3 = subss(subss(0.0, mulss(c1s3, s2)), s1c3);
    let m4 = subss(c1c3, mulss(s1s3, s2));
    let m8 = mulss(c2, c3);
    let m7 = subss(subss(0.0, mulss(s1c3, s2)), c1s3);
    let m5 = mulss(c2, s3);
    let m6 = subss(s1s3, mulss(c1c3, s2));
    [m0, m1, s2, m3, m4, m5, m6, m7, m8]
}

/// `0x1201a0(eax = v, ecx = fallback)`: `v` to unit length, in place, or
/// `fallback` when the length (an x87 sum of squares, root, at binary64)
/// is under the epsilon `[0x45dbdc]`. The scale is `1 / length` with the
/// length stored to `f32` first.
pub fn normalise(v: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let sq = |c: f32| f64::from(c) * f64::from(c);
    let length = (sq(v[0]) + sq(v[1]) + sq(v[2])).sqrt();
    // `fcomip eps, |length|; ja`: the epsilon above the length.
    if f64::from(BIRTH_EPSILON) > length.abs() {
        return fallback;
    }
    let inverse = 1.0f32 / (length as f32);
    [mulss(v[0], inverse), mulss(inverse, v[1]), mulss(inverse, v[2])]
}

/// What `0x2ba3e0` builds: a position, a forward and an up, and a word.
/// `0x28` bytes in the guest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub position: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    /// `+0x24`, the 16-bit word passed on the stack.
    pub marker: u16,
}

/// `0x2ba3e0(eax = direction, ebx = position, edi = up, ecx = out; stack:
/// marker)`, `ret 4`: the direction made unit ([`normalise`], with
/// `fallback` = the vector `[0x4687bc]` points at), placed at `position`.
pub fn placement(direction: [f32; 3], position: [f32; 3], up: [f32; 3], fallback: [f32; 3], marker: u16) -> Placement {
    Placement { position, forward: normalise(direction, fallback), up, marker }
}

/// `0x142a60(ecx = parent, edx = child; stack: out)`: `child` applied
/// after `parent`, both as 13 words (scale, three axes, the point). The
/// packed lanes of the original are one `mulss`/`addss` per word in the
/// order its `mulps`/`addps` chain forms them.
pub fn compose(parent: &[f32; 13], child: &[f32; 13]) -> [f32; 13] {
    let (a, b) = (parent, child);
    let mut out = [0.0; 13];
    out[0] = mulss(b[0], a[0]);
    for axis in 0..3 {
        for i in 0..3 {
            let v = |k: usize| b[1 + 3 * axis + k];
            out[1 + 3 * axis + i] = addss(mulss(v(0), a[1 + i]), addss(mulss(v(1), a[4 + i]), mulss(v(2), a[7 + i])));
        }
    }
    for i in 0..3 {
        let moved = addss(addss(mulss(b[10], a[1 + i]), mulss(b[11], a[4 + i])), mulss(b[12], a[7 + i]));
        out[10 + i] = addss(mulss(moved, a[0]), a[10 + i]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

    #[test]
    fn the_identity_leaves_a_vector_and_a_matrix() {
        assert_eq!(mat3_vec(&IDENTITY, [1.0, 2.0, 3.0]), [1.0, 2.0, 3.0]);
        let m = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
        assert_eq!(mat3_mul(&m, &IDENTITY), m);
        assert_eq!(mat3_mul(&IDENTITY, &m), m);
    }

    #[test]
    fn a_vector_is_the_sum_of_the_rows_it_names() {
        let m = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0];
        assert_eq!(mat3_vec(&m, [1.0, 0.0, 0.0]), [1.0, 2.0, 3.0]);
        assert_eq!(mat3_vec(&m, [0.0, 0.0, 1.0]), [7.0, 8.0, 9.0]);
    }

    #[test]
    fn no_angles_make_the_identity() {
        assert_eq!(euler(0.0, 0.0, 0.0), IDENTITY);
    }

    #[test]
    fn a_turn_about_the_first_angle_swaps_the_first_two_axes() {
        let m = euler(std::f32::consts::FRAC_PI_2, 0.0, 0.0);
        assert!((m[0]).abs() < 1e-6 && (m[1] - 1.0).abs() < 1e-6, "{m:?}");
        assert!((m[4]).abs() < 1e-6, "{m:?}");
    }

    #[test]
    fn a_short_vector_falls_back_and_a_long_one_is_unit() {
        let fallback = [0.0, 0.0, 1.0];
        assert_eq!(normalise([0.0; 3], fallback), fallback);
        let u = normalise([0.0, 3.0, 4.0], fallback);
        assert!((u[1] - 0.6).abs() < 1e-6 && (u[2] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn a_placement_carries_the_marker_and_the_up() {
        let p = placement([2.0, 0.0, 0.0], [1.0, 2.0, 3.0], [0.0, 0.0, 1.0], [0.0, 0.0, 1.0], 7);
        assert_eq!((p.forward, p.position, p.up, p.marker), ([1.0, 0.0, 0.0], [1.0, 2.0, 3.0], [0.0, 0.0, 1.0], 7));
    }
}
