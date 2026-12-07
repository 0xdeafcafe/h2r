//! The vector helpers the biped routines call, at the executable's 53-bit
//! precision (docs/games/h1/physics.md, "Saves and networking",
//! "Determinism"): `f64` locals between a load and a store, rounded to
//! `f32` where the routine stores a dword.

use crate::physics::{ld, st};

/// `0x1f0af8`, the double the `f32` `1e-4` widens to: the smallest length
/// `0x11120` and `0x110d0` scale by.
pub const TINY: f64 = 9.999_999_747_378_752e-5;

/// `0x11120` (**E**): `v` scaled to unit length in place, and its length,
/// `sqrt((x x + y y) + z z)`, as the register holds it. A length under
/// `1e-4` leaves `v` as it was and answers 0: the `jnp` at `0x1114f` drops
/// the length and loads `0x1f0a68` (0.0), so a caller that tests the
/// answer against 0 takes its zero branch.
pub fn normalize(v: &mut [f32; 3]) -> f64 {
    let [x, y, z] = v.map(ld);
    let len = ((x * x + y * y) + z * z).sqrt();
    if len.abs() < TINY {
        return 0.0;
    }
    let inv = 1.0 / len;
    *v = [st(inv * x), st(inv * y), st(inv * z)];
    len
}

/// `0x110d0` (**E**): [`normalize`] of `x` and `y` alone; `z` is not read
/// or written. A length under `1e-4` answers 0 (`0x110f4`).
pub fn normalize2(v: &mut [f32; 3]) -> f64 {
    let [x, y] = [ld(v[0]), ld(v[1])];
    let len = (x * x + y * y).sqrt();
    if len.abs() < TINY {
        return 0.0;
    }
    let inv = 1.0 / len;
    v[0] = st(inv * x);
    v[1] = st(inv * y);
    len
}

/// `0x11270` (**E**, `eax` the result, `ecx` `a`, `edx` `b`): `b x a`,
/// each component one difference of two products, stored.
pub fn cross(b: [f32; 3], a: [f32; 3]) -> [f32; 3] {
    let (a, b) = (a.map(ld), b.map(ld));
    [st(b[1] * a[2] - b[2] * a[1]), st(b[2] * a[0] - b[0] * a[2]), st(b[0] * a[1] - b[1] * a[0])]
}

/// The sum of squares `(x x + y y) + z z` the routines inline.
pub fn square(v: [f32; 3]) -> f64 {
    let [x, y, z] = v.map(ld);
    (x * x + y * y) + z * z
}
