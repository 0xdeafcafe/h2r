//! x87 sequences under the game thread's control word (53-bit precision,
//! round to nearest, all exceptions masked), through `sim_core::det::X87`
//! (docs/engine/ai-port-plan.md, "Rules for every lane" 5). A function that
//! runs x87 code builds one [`x87`] and performs the instructions in order.

use std::cmp::Ordering;

pub use sim_core::det::{St, X87};

/// The control word `sim_core::fpu` documents: 53 bits, nearest, all masked.
pub const CONTROL: u16 = 0x027f;

/// `[[0x4687a8]]`: the forward vector, (1, 0, 0).
pub const FORWARD: [f32; 3] = [1.0, 0.0, 0.0];
/// `[[0x4687b0]]`: the up vector, (0, 0, 1).
pub const UP: [f32; 3] = [0.0, 0.0, 1.0];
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
