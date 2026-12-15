//! x87 sequences under the game thread's control word (53-bit precision,
//! round to nearest, all exceptions masked), through `sim_core::det::X87`
//! (docs/engine/sim-ai/ai-port-plan.md, "Rules for every lane" 5). A function that
//! runs x87 code builds one [`x87`] and performs the instructions in order.

use std::cmp::Ordering;

pub use sim_core::det::{St, X87};

/// The control word `sim_core::fpu` documents: 53 bits, nearest, all masked.
pub const CONTROL: u16 = 0x027f;

/// `[[0x4687a8]]`: the forward vector, (1, 0, 0).
pub const FORWARD: [f32; 3] = [1.0, 0.0, 0.0];
/// `[[0x4687b0]]`: the up vector, (0, 0, 1).
pub const UP: [f32; 3] = [0.0, 0.0, 1.0];
/// `[0x4687bc]`: down.
pub const DOWN: [f32; 3] = [0.0, 0.0, -1.0];
/// `[[0x4687a4]]`: the zero vector.
pub const ZERO: [f32; 3] = [0.0; 3];

/// A fresh x87 under [`CONTROL`].
pub fn x87() -> X87 {
    X87::new(CONTROL)
}

/// `fld dword` of an `f32`.
pub fn ld(x: &X87, v: f32) -> St {
    x.load32(v.to_bits())
}

/// `fcomip st, st(1)` after `fld a`: whether `a` is above the value, as
/// `ja` tests it (an unordered compare is not above).
pub fn above(x: &X87, a: St, value: St) -> bool {
    x.compare(a, value, false) == Some(Ordering::Greater)
}

/// `sqrt(dx*dx + dy*dy + dz*dz)` in the instruction order of the squared
/// length used by the AI's distance tests (`1c81c0`): `fld`/`fsub` the three
/// differences, `dx*dx`, `+ dy*dy`, `+ dz*dz`, `fsqrt`.
pub fn length3(x: &X87, dx: St, dy: St, dz: St) -> St {
    let xx = x.mul(dx, dx);
    let yy = x.mul(dy, dy);
    let s = x.add(xx, yy);
    let zz = x.mul(dz, dz);
    let s = x.add(s, zz);
    x.sqrt(s)
}

/// `259a0` (`random_real`): steps the shared stream once and scales its high 16 bits by
/// `1/65535` (`[0x45dc50]`), in the x87 as the function does.
pub fn rand_real(x: &X87, rng: &mut sim_world::Rng) -> St {
    let r = rng.next_u32() >> 16;
    x.mul(x.int(i64::from(r)), x.load32(0x3780_0080))
}

/// `259d0` (`random_range`): `lo + random_real * (hi - lo)`, one draw.
pub fn rand_range(x: &X87, rng: &mut sim_world::Rng, lo: f32, hi: f32) -> St {
    let r = rand_real(x, rng);
    let span = x.sub(ld(x, hi), ld(x, lo));
    x.add(x.mul(r, span), ld(x, lo))
}

/// `30bf0` (a vector of three floats, normalised in place; the length returned): the squared length
/// is summed on the x87 in `x*x + y*y + z*z` order, its root is the length, and a magnitude under
/// `[0x45dbdc]` (`1e-4`) leaves the vector as it is and returns 0. Otherwise each component is
/// multiplied by `[0x45dbc0] / length` (`1.0`), the length stored as an `f32`, in the SSE unit.
pub fn normalise3(v: &mut [f32; 3]) -> f32 {
    let x = x87();
    let (a, b, c) = (ld(&x, v[0]), ld(&x, v[1]), ld(&x, v[2]));
    let sum = x.add(x.add(x.mul(a, a), x.mul(b, b)), x.mul(c, c));
    let root = x.sqrt(sum);
    let length = f32::from_bits(x.store32(root));
    let epsilon = ld(&x, f32::from_bits(0x38d1_b717));
    if above(&x, epsilon, x.abs(root)) {
        return 0.0;
    }
    let inverse = 1.0f32 / length;
    v[0] *= inverse;
    v[1] *= inverse;
    v[2] *= inverse;
    length
}

/// `322bd8` (`_CIacos`, `st0` in and out): for `|x| < 1` the CRT runs `fpatan(sqrt((1 + x) * (1 - x)), x)`
/// at 53 bits; at exactly plus or minus one it is `atan2(0, x)`, 0 or pi. Outside `[-1, 1]` (a NaN too) the
/// CRT answers its domain error, which is not modelled: a gap that answers the default NaN.
pub fn acos(x: &X87, v: f32) -> St {
    if v.abs() > 1.0 || v.is_nan() {
        // The CRT's domain error answers the default NaN.
        return logging::gap!(x.load32(0xffc0_0000), "sim-ai: acos({v}) is a domain error, which is not modelled; the default NaN");
    }
    let a = ld(x, v);
    if v.abs() < 1.0 {
        let one = x.int(1);
        let root = x.sqrt(x.mul(x.add(one, a), x.sub(one, a)));
        x.patan(root, a)
    } else {
        x.patan(x.int(0), a)
    }
}
