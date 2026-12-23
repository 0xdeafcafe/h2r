//! The `bipd` level's function import `de3b0 (object: stack 0, name: stack
//! 1, value: stack 2, active: stack 3) -> al; ret 10`, as a typed kernel
//! over guest memory, transcribed from `h2 disasm`
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Function imports").
//!
//! Three names: the body's state byte `+3dc` compared with 2, its byte
//! `+39d` (zero answers nothing), and the length of its `+88` vector (x87,
//! `fsqrt`) over the definition's `+2dc` (a scale not above zero answers
//! nothing). The value is clamped to `[0, 1]` and stored; active is "the
//! unclamped value above zero". No calls.
//!
//! `E` is the entry `ESP`; retail pushes `esi` and stores the length's
//! binary32 ratio in the object argument's slot `E+4`, which the kernel
//! writes too. `eax` is the definition's tag index shifted by 4 with `al`
//! the answer (1, or 0 for nothing stored).

use guest_layout::Datum;

use sim_tags::generated::layout::Bipd;

use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::BipedPart;
use crate::object_core::ObjectCore;
use crate::sse::Sse;
use crate::unit_update::fx::Fx;

/// The names it compares against (its `cmp esi` immediates).
pub mod names {
    pub const STATE: u32 = 0x0600_0542;
    pub const FLAG: u32 = 0x0700_00c9;
    pub const SPEED: u32 = 0x0c00_05a4;
}

/// `[45dbc0]`, one.
pub const ONE: u32 = 0x0045_dbc0;

/// `de3b0`. `e` is the entry `ESP`; `value` and `active` the out pointers.
/// Returns `eax`.
pub fn biped_import<H: GuestMem>(h: &mut H, e: u32, object: u32, name: u32, value: u32, active: u32) -> u32 {
    let mut x = Sse::new();
    let zero = 0.0f32;
    let one = h.f32_at(ONE);
    let body = h.body(Datum(object));
    let tag = h.read_u32(body);
    let def = h.definition(tag);
    // `and eax, ffff; shl eax, 4; ...; xor al, al`.
    let eax = ((tag & 0xffff) << 4) & !0xff;

    let v = match name {
        names::STATE => {
            if h.field(kind_part(body), BipedPart::STATE) == 2 {
                one
            } else {
                zero
            }
        }
        names::FLAG => {
            if h.field(kind_part(body), BipedPart::TIMER_COUNTER) == 0 {
                return eax;
            }
            // `de48e`: `xmm1` is `xmm0`, one.
            store(h, &mut x, value, active, one, one);
            return eax | 1;
        }
        names::SPEED => {
            let scale = h.field(def, Bipd::MAXIMUM_VELOCITY);
            if !x.above(scale, zero) {
                return eax;
            }
            let v = speed(
                [0, 1, 2].map(|i| h.element(body, ObjectCore::VELOCITY, i)),
                scale,
            );
            h.put_f32(e.wrapping_add(4), v);
            v
        }
        _ => return eax,
    };
    // `de47d`: `xmm1` is the value clamped to `[0, 1]`.
    let clamped = if x.above(zero, v) {
        zero
    } else if x.above(v, one) {
        one
    } else {
        v
    };
    store(h, &mut x, value, active, clamped, v);
    eax | 1
}

/// `de491`: the clamped value, then the active byte ("the value above
/// zero").
fn store<H: GuestMem>(h: &mut H, x: &mut Sse, value: u32, active: u32, clamped: f32, v: f32) {
    let positive = x.above(v, 0.0);
    h.put_f32(value, clamped);
    h.write_u8(active, u8::from(positive));
}

/// `de41f`: `sqrt((x*x + y*y) + z*z) / scale` on the x87 (the game
/// thread's 53-bit precision), stored as binary32.
pub fn speed(v: [f32; 3], scale: f32) -> f32 {
    let mut fx = Fx::new();
    fx.fld(v[2]);
    fx.fld(v[1]);
    fx.fld(v[0]);
    fx.fld_st(0);
    fx.mul_st(1);
    fx.fld_st(2);
    fx.mul_st(3);
    fx.faddp();
    fx.fld_st(3);
    fx.mul_st(4);
    fx.faddp();
    fx.fsqrt();
    fx.fstp_st(3);
    fx.fstp_st(0);
    fx.fstp_st(0);
    fx.fdiv(scale);
    fx.fstp_f32()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_three_four_five_vector_over_ten_is_a_half() {
        assert_eq!(speed([3.0, 0.0, 4.0], 10.0), 0.5);
        assert_eq!(speed([0.0, 0.0, 0.0], 2.0), 0.0);
    }
}
