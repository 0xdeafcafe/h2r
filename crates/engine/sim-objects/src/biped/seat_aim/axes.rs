//! `a74c0 (esi first, edi second) -> eax`: whether two vectors are a
//! unit pair at right angles, as `h2 disasm` reads it. The first vector's
//! unit test is inline, the second's is `a0190 (eax)`, and the dot product
//! goes to `a0200 (xmm0, stack 0.0)`, `ret 4`. All three are pure: they
//! read the vectors and two image constants and write only their own
//! stack. `eax` is 1 or 0.
//!
//! A unit test is `x*x + y*y + z*z - [45dbc0]` (`mulss` and `addss` in
//! that order), finite by its exponent bits, and its magnitude below
//! `[45dc70]` by `fld; fabs; fld; fcomip; jbe` (an exact compare). The
//! dot product is `(b.z*a.z + b.y*a.y) + a.x*b.x`, less 0.0, under the
//! same test. The second vector is read only when the first passes.

use crate::damage::guest::GuestMem;
use crate::sse::Sse;

/// `a74c0`.
pub const ENTRY: u32 = 0x000a_74c0;

/// The image constants it reads: 1.0 and the tolerance.
pub mod global {
    pub const ONE: u32 = 0x0045_dbc0;
    pub const TOLERANCE: u32 = 0x0045_dc70;
}

/// `and 7F800000h; cmp 7F800000h; je`: an infinity or a NaN fails.
fn finite(v: f32) -> bool {
    v.to_bits() & 0x7f80_0000 != 0x7f80_0000
}

/// A finite `v` whose magnitude is below the tolerance. The tolerance is
/// read only for a finite `v`, as retail loads it after the exponent test.
fn near_zero(m: &(impl GuestMem + ?Sized), v: f32) -> bool {
    finite(v) && m.f32_at(global::TOLERANCE) > v.abs()
}

/// The inline test at `a74c3` and `a0190`: the squared length less one.
fn unit(m: &(impl GuestMem + ?Sized), s: &mut Sse, at: u32) -> bool {
    let y = m.f32_at(at.wrapping_add(4));
    let z = m.f32_at(at.wrapping_add(8));
    let x = m.f32_at(at);
    let yy = s.mul(y, y);
    let xx = s.mul(x, x);
    let sum = s.add(xx, yy);
    let zz = s.mul(z, z);
    let sum = s.add(sum, zz);
    let d = s.sub(sum, m.f32_at(global::ONE));
    near_zero(m, d)
}

/// `a74c0`: 1 when `first` and `second` (three floats each) are unit
/// vectors within tolerance and their dot product is within tolerance of
/// zero, else 0.
pub fn orthonormal(m: &(impl GuestMem + ?Sized), first: u32, second: u32) -> u32 {
    let mut s = Sse::new();
    if !unit(m, &mut s, first) || !unit(m, &mut s, second) {
        return 0;
    }
    let (a, b) = (|i: u32| m.f32_at(first.wrapping_add(4 * i)), |i: u32| m.f32_at(second.wrapping_add(4 * i)));
    let zz = s.mul(b(2), a(2));
    let yy = s.mul(b(1), a(1));
    let dot = s.add(zz, yy);
    let xx = s.mul(a(0), b(0));
    let dot = s.add(dot, xx);
    // `a0200`'s argument, the pushed 0, as a float.
    let d = s.sub(dot, 0.0);
    u32::from(near_zero(m, d))
}
