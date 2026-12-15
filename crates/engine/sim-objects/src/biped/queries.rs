//! Two queries of a biped's animation as typed kernels
//! (docs/engine/sim-world/sim-world-design.md, slice K3), transcribed from
//! the disassembly. `113e40` calls `10ee20` as Rust (`block_done`); `e1670`
//! keeps its one guest callee as a [`Callout`].
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | [`post_state`] (`113e40`) | `eax` object | `eax` 1 or 0 |
//! | [`root_scale`] (`e1670`) | `eax` object | `xmm0` |
//!
//! `113e40` answers 1 when the animation block (body `+12a`, a signed
//! offset; none at address 0) has a name at `+68`, a graph (`+0` and `+6`
//! not all ones), `+6c` bit 0 clear, and `10ee20` (`ecx` the block, the
//! typed `unit_update::anim_leaves::block_done`) answers
//! 0. The biped and vehicle updates read it.
//!
//! `e1670` is the root scale the pose builder applies: 0 unless the body's
//! `+34b` is 1 and its state `+3dc` is 3, then the fade `1ec640` of the
//! record at `+3ec` times `[45ded8]`.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use crate::callout::Callout;
use crate::sse::Sse;
use crate::unit_update::anim_leaves::block_done;

const NONE: u32 = u32::MAX;

/// The guest functions and constants.
pub mod addr {
    /// `1ec640 (record: eax) -> xmm0`.
    pub const FADE: u32 = 0x001e_c640;
    /// The root scale's factor.
    pub const K_SCALE: u32 = 0x0045_ded8;
}
use addr::*;

/// `113e40 (object: eax) -> eax`.
pub async fn post_state<H: Callout>(h: &mut H, object: u32) -> bool {
    let body = h.body(Datum(object));
    let block = body.wrapping_add(h.read_u16(body.wrapping_add(0x12a)) as i16 as u32);
    if block == 0 {
        return false;
    }
    let name = h.read_u32(block.wrapping_add(0x68));
    if name == NONE
        || h.read_u32(block) == NONE
        || h.read_u16(block.wrapping_add(6)) == 0xffff
        || h.read_u8(block.wrapping_add(0x6c)) & 1 != 0
    {
        return false;
    }
    // `10ee20`, in Rust (`ecx` the block; retail's `eax` -1 and `edx` the
    // name are not read): 0 is the answer.
    !block_done(&*h, block)
}

/// `e1670 (object: eax) -> xmm0`.
pub async fn root_scale<H: Callout>(h: &mut H, object: u32) -> f32 {
    let body = h.body(Datum(object));
    if h.read_u8(body.wrapping_add(0x34b)) != 1 || h.read_u8(body.wrapping_add(0x3dc)) != 3 {
        return 0.0;
    }
    let fade = h.call("biped root scale fade 1ec640", GuestCall::new(FADE).eax(body.wrapping_add(0x3ec))).await.xmm0 as u32;
    Sse::new().mul(f32::from_bits(fade), h.f32_at(K_SCALE))
}
