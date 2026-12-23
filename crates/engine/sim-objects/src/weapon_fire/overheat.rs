//! The overheat effect `ba7f0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon update callees"), read at
//! its address with `h2 disasm`.
//!
//! `ba7f0 (stack: owner, a, b, c) -> eax`; `ret 10`. The owner's definition
//! names an effect at `+0x38`; none ends the function with that all-ones
//! word in `eax`. Otherwise the owner body's record list (`+0x11a` is its
//! offset from the body, `+0x118` its length, whose tenth, `n`, is the
//! number of bytes the frame keeps: `n >> 2` dwords, then `n & 3` bytes,
//! into the frame's buffer at `esp - 0x10`) feeds three guest calls: the
//! effect start `16d660` (ten stack words: owner, effect, the body's signed
//! byte `+0xb1`, `a`, all ones, zero, `b`, `c`, the list, the list plus twice
//! `n`), the effect's flag `17b1d0` (`eax` the owner) and the buffer's
//! sender `1c54b0` (`eax` the buffer, the owner on the stack), whose `eax`
//! is the function's.
//!
//! The buffer is four words: a longer list would run over the
//! frame's return address, which retail does too; it is a named panic here.

use guest_layout::entry::GuestCall;
use guest_layout::{Datum, Off};

use super::NONE;
use crate::callout::Callout;
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// The entry's pushes and locals down to the lowest `esp` the calls keep.
pub const FRAME: u32 = 0x24;

/// The guest functions the overheat calls.
pub mod callee {
    /// `(stack: ten words); ret 28`, the effect start.
    pub const EFFECT_START: u32 = 0x0016_d660;
    /// `(eax: owner)`, the effect's flag.
    pub const EFFECT_FLAG: u32 = 0x0017_b1d0;
    /// `(eax: buffer; stack: owner); ret 4`, the buffer's sender.
    pub const EFFECT_SEND: u32 = 0x001c_54b0;
}

use callee::*;

/// The byte of the body (`+b1`) that `16d660` takes after the effect, which
/// no [`ObjectCore`] field names; read as a signed byte.
const EFFECT_BYTE: Off<i8> = Off::new(0xb1);

/// Definition `+38`: the tag the effect start plays. The tag definitions
/// name this word `obje`'s `model`, which does not fit how the effect start
/// uses it, so it is not read through `Obje::MODEL` here.
const EFFECT_TAG: Off<Datum> = Off::new(0x38);

/// `ba7f0`.
pub async fn overheat<H: Callout>(h: &mut H, entry_esp: u32, owner: u32, a: u32, b: u32, c: u32) -> u32 {
    h.enter(entry_esp.wrapping_sub(FRAME));
    let body = h.body(Datum(owner));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let effect = h.field(def, EFFECT_TAG).0;
    if effect == NONE {
        return effect;
    }
    let tenth = i32::from(h.field(body, ObjectCore::REGIONS_SIZE) as i16) / 10;
    if !(0..=0x10).contains(&tenth) {
        return logging::gap!(NONE, "overheat ba7f0: a {tenth} byte copy runs over the frame's return address; no effect");
    }
    let list = body.wrapping_add(i32::from(h.field(body, ObjectCore::REGIONS_OFFSET)) as u32);
    let buffer = entry_esp.wrapping_sub(0x10);
    let words = (tenth as u32) >> 2;
    for i in 0..words {
        let v = h.read_u32(list.wrapping_add(4 * i));
        h.write_u32(buffer.wrapping_add(4 * i), v);
    }
    for i in 0..(tenth as u32 & 3) {
        let v = h.read_u8(list.wrapping_add(4 * words + i));
        h.write_u8(buffer.wrapping_add(4 * words + i), v);
    }
    let byte = i32::from(h.field(body, EFFECT_BYTE)) as u32;
    let end = list.wrapping_add((tenth as u32).wrapping_mul(2));
    let call = GuestCall::new(EFFECT_START).args([owner, effect, byte, a, NONE, 0, b, c, list, end]);
    h.call("overheat effect start 16d660", call).await;
    h.call("overheat effect flag 17b1d0", GuestCall::new(EFFECT_FLAG).eax(owner)).await;
    h.call("overheat effect send 1c54b0", GuestCall::new(EFFECT_SEND).eax(buffer).args([owner])).await.eax
}
