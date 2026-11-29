//! `x::math`: maths and the CRT, typed where the callee is small enough to read whole.

use crate::cx::AiCx;
use crate::fp;

/// `30bf0` (`eax` a pointer to three floats, normalised in place; the length in `xmm0`): the
/// squared length is summed on the x87 in `x*x + y*y + z*z` order, its root is the length, and a
/// length whose magnitude is under `[0x45dbdc]` (`1e-4`) leaves the vector as it is and
/// returns 0. Otherwise each component is multiplied by `[0x45dbc0] / length` (`1.0`), the
/// length stored as an `f32`, in the SSE unit.
pub fn f30bf0(_cx: &mut AiCx, v: &mut [f32; 3]) -> f32 {
    let x = fp::x87();
    let (a, b, c) = (fp::ld(&x, v[0]), fp::ld(&x, v[1]), fp::ld(&x, v[2]));
    let sum = x.add(x.add(x.mul(a, a), x.mul(b, b)), x.mul(c, c));
    let root = x.sqrt(sum);
    let length = f32::from_bits(x.store32(root));
    let epsilon = fp::ld(&x, f32::from_bits(0x38d1_b717));
    if fp::above(&x, epsilon, x.abs(root)) {
        return 0.0;
    }
    let inverse = 1.0f32 / length;
    v[0] *= inverse;
    v[1] *= inverse;
    v[2] *= inverse;
    length
}
