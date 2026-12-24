//! `a74c0 (esi first, edi second) -> eax`, the axes test: whether two
//! vectors are a unit pair at right angles, as `h2 disasm` reads it. The
//! first vector's normal test is inline, the second's is `a0190 (eax)`
//! ([`valid_normal`]), and the dot product goes to `a0200 (xmm0, stack
//! 0.0)`, `ret 4` ([`valid_cmp`]). All three are pure: they read the
//! vectors and two image constants and write only their own stack.
//!
//! A normal test is `x*x + y*y + z*z - [45dbc0]` (`mulss` and `addss` in
//! that order) under `a0200`'s test. That test takes `a - b`, fails it on
//! an exponent of all ones (an infinity or a NaN), and passes it when
//! `[45dc70]` is above its magnitude (`fld; fabs; fld; fcomip; jbe`, an
//! exact compare). The dot product is `(b.z*a.z + b.y*a.y) + a.x*b.x`,
//! compared with 0.0. The second vector is read only when the first
//! passes.
//!
//! The arithmetic ([`length_squared`], [`dot`], [`within`]) takes values,
//! not memory, so a caller with its own reads and faults (the seat
//! command's validator in `sim_players`) shares it. It is plain IEEE
//! single, which is SSE's under the game's MXCSR: only a NaN's bits could
//! differ, and the answer is a yes or no in which any NaN fails.

use std::convert::Infallible;

use crate::damage::guest::{GuestMem, IMAGE_ONE};

/// `a74c0`.
pub const ENTRY: u32 = 0x000a_74c0;

/// The image constant it reads besides one ([`IMAGE_ONE`]).
pub mod global {
    /// The tolerance, 0.001.
    pub const TOLERANCE: u32 = 0x0045_dc70;
}

/// `a0190`'s sum: `(x*x + y*y) + z*z`.
pub fn length_squared([x, y, z]: [f32; 3]) -> f32 {
    x * x + y * y + z * z
}

/// `a74c0`'s dot product: `(b.z*a.z + b.y*a.y) + a.x*b.x`.
pub fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    b[2] * a[2] + b[1] * a[1] + a[0] * b[0]
}

/// `a0200`'s test: `a - b` finite and inside the tolerance (strictly).
/// `tolerance` is called only for a finite difference, as retail loads it
/// after the exponent test; its error is the caller's read fault.
pub fn within<E>(a: f32, b: f32, tolerance: impl FnOnce() -> Result<f32, E>) -> Result<bool, E> {
    let d = a - b;
    Ok(d.is_finite() && tolerance()? > d.abs())
}

/// `a0200` over guest memory: [`within`] with the tolerance at `[45dc70]`.
pub fn valid_cmp(m: &(impl GuestMem + ?Sized), a: f32, b: f32) -> bool {
    within(a, b, || Ok::<_, Infallible>(m.f32_at(global::TOLERANCE))).unwrap_or_else(|never| match never {})
}

/// `a0190`, and the inline test at `a74c3`: the vector at `at` (three
/// floats, read y, z, x) has a squared length within [`valid_cmp`] of one.
pub fn valid_normal(m: &(impl GuestMem + ?Sized), at: u32) -> bool {
    let y = m.f32_at(at.wrapping_add(4));
    let z = m.f32_at(at.wrapping_add(8));
    let x = m.f32_at(at);
    valid_cmp(m, length_squared([x, y, z]), m.f32_at(IMAGE_ONE))
}

/// `a74c0`: 1 when `first` and `second` (three floats each) both pass
/// [`valid_normal`] and their [`dot`] product passes [`valid_cmp`] against
/// 0.0, else 0. The dot product reads `b.z, a.z, b.y, a.y, a.x, b.x`.
pub fn valid_axes(m: &(impl GuestMem + ?Sized), first: u32, second: u32) -> u32 {
    if !valid_normal(m, first) || !valid_normal(m, second) {
        return 0;
    }
    let r = |v: u32, i: u32| m.f32_at(v.wrapping_add(4 * i));
    let (bz, az, by, ay, ax, bx) = (r(second, 2), r(first, 2), r(second, 1), r(first, 1), r(first, 0), r(second, 0));
    u32::from(valid_cmp(m, dot([ax, ay, az], [bx, by, bz]), 0.0))
}
