//! The lights' guest leaves that are Rust: the tag function evaluator
//! `13b390`, the source function `13bb90`, the packed colour `13bc00` and
//! the fade curve `17ca10`. Each is a function of the guest's constants and
//! tag data only, so none touches a store. They run under the MXCSR (every
//! exception masked) and x87 control word (53-bit precision) the game thread
//! runs the tick under. [`super::host::RowHost`] calls them; the
//! differential's lifted side answers the same callees through them.
//!
//! | Callee | Registers in | Out | Rust |
//! |---|---|---|---|
//! | `13b390` | `edi` reference (count, data), stack: `x`, range input | `xmm0` | [`evaluate`] |
//! | `13bb90` | `eax` reference, stack: `x`, range input | `xmm0` | [`source`] |
//! | `13bc00` | `ecx` reference, stack: value | `eax` | [`colour`] |
//! | `17ca10` | `ax` sub-type (sign-extended), `xmm0` `t` | `xmm0` | [`fade`] |

use guest_layout::memory::GuestMemory;
use sim_objects::lights::record::Evaluated;

use crate::function_eval;
use crate::light_constants::{Error, Sse};
use crate::render_loop::opaque_animation;
use crate::screen_effects;

/// The MXCSR (all exceptions masked) and x87 control word (53-bit
/// precision) the game thread runs the tick under.
pub const MXCSR: u32 = 0x1f80;
pub const X87_CONTROL: u16 = 0x027f;

/// `13b390(reference, x, range)`: the evaluator's value, with the data's
/// flags byte `+1` and output range `+4`, `+8` that the callers read after.
pub fn evaluate(m: &dyn GuestMemory, reference: u32, x: u32, range: u32) -> Result<Evaluated, Error> {
    let value = function_eval::evaluate(m, &mut Sse { mxcsr: MXCSR }, X87_CONTROL, reference, x, range)?;
    let data = m.u32(reference.wrapping_add(4))?;
    Ok(Evaluated {
        value,
        flags: m.u8(data.wrapping_add(1))?,
        low: m.u32(data.wrapping_add(4))?,
        high: m.u32(data.wrapping_add(8))?,
    })
}

/// `13bb90(reference, x, range)`: the evaluator, then the function's output
/// range ([`screen_effects::ranged`]); an empty reference is 0.
pub fn source(m: &dyn GuestMemory, reference: u32, x: u32, range: u32) -> Result<u32, Error> {
    let data = m.u32(reference.wrapping_add(4))?;
    if data == 0 || m.u32(reference)? as i32 <= 0 {
        return Ok(0);
    }
    let mut sse = Sse { mxcsr: MXCSR };
    let value = function_eval::evaluate(m, &mut sse, X87_CONTROL, reference, x, range)?;
    screen_effects::ranged(m, &mut sse, data, value)
}

/// `13bc00(reference, value)`: the packed colour of a function value.
pub fn colour(m: &dyn GuestMemory, reference: u32, value: u32) -> Result<u32, Error> {
    opaque_animation::colour(m, reference, value, X87_CONTROL, MXCSR)
}

/// `17ca10(sub, t)`: `t` clamped to 0..1 through shape table `sub`
/// (`movsx ax`); `xmm1`, the denominator, is not read.
pub fn fade(m: &dyn GuestMemory, sub: u16, t: u32) -> Result<u32, Error> {
    function_eval::shape(m, &mut Sse { mxcsr: MXCSR }, X87_CONTROL, sub as i16, t)
}
