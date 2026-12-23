//! `cc010 (object: stack 0, vector: stack 1) -> al; ret 8`: whether a damage
//! record's direction meets a unit, as a typed kernel over a [`Callout`]
//! host, transcribed from `h2 disasm` (docs/engine/sim-bridge/
//! lifted-to-rust-map.md, "Unit callouts"). The damage instance asks it
//! (`sim_objects::damage::instance`).
//!
//! `E` is the entry `ESP`. Retail keeps a word at `E-4` (the overlay name
//! `10f630` answers) and writes the overlay's state into its own argument
//! slot `E+4`; with a frame the kernel writes both as retail does.
//!
//! 1. `badc0(eax object; 3)`: the unit's body, none answers 0, as does a
//!    body whose kind byte `+aa` is not 0.
//! 2. `10f630` (inline: it calls nothing): the animation block's state name
//!    `+70` and overlay name `+7c`, both none when the block's tick word
//!    `+68`, its first channel's name `+0` or its word `+6` is none.
//! 3. A definition with bit 0 of byte `+be` answers 0; the state
//!    `0x6000084` answers 1; otherwise the dot of the body's `+18c`,
//!    `+190` with the vector's first two floats (`(b190 * v1) + (v0 *
//!    b18c)`) above `[45dbd8]`.

use guest_layout::entry::GuestCall;
use guest_layout::Datum;
use sim_tags::generated::layout::Unit;

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::Fields;
use crate::object_core::ObjectCore;
use crate::scenery::{AnimationBlock, block_tail};
use crate::sse::Sse;
use crate::unit_part::UnitPart;

/// `badc0 (eax handle; mask) -> eax; ret 4`, the typed object lookup.
pub const LOOKUP: u32 = 0x000b_adc0;
/// The body kinds the lookup takes: the biped and the vehicle.
const UNITS: u32 = 3;
/// The state name that always meets.
const STATE_MEETS: u32 = 0x0600_0084;
/// `[45dbd8]`: the dot the direction must be above.
const ZERO: u32 = 0x0045_dbd8;
const NONE: u32 = u32::MAX;

/// What `cc010`'s frame below the entry needs: the four registers it saves
/// and the word it keeps.
pub const FRAME_BYTES: u32 = 0x14;

/// `10f630 (eax object, esi &state, edx &name) -> al`, inline: the
/// animation block's state and overlay names, or none for both.
pub fn overlay_names<H: GuestMem + ?Sized>(h: &H, object: Datum) -> (u32, u32) {
    let body = h.body(object);
    let block = body.wrapping_add(i32::from(h.field(body, ObjectCore::ANIMATION_MANAGER)) as u32);
    if h.field(block, AnimationBlock::STATE) == NONE || h.field(block, AnimationBlock::TAG) == NONE || h.field(block, AnimationBlock::INDEX) == 0xffff {
        return (NONE, NONE);
    }
    (h.field(block, block_tail::STATE_NAME), h.field(block, block_tail::OVERLAY_NAME))
}

/// `cc010`. `entry` is the entry `ESP` of a guest call, whose argument slot
/// and kept word retail writes; none for a Rust caller.
pub async fn contact_test<H: Callout>(h: &mut H, entry: Option<u32>, object: Datum, vector: u32) -> bool {
    if let Some(e) = entry {
        h.enter(e.wrapping_sub(FRAME_BYTES));
    }
    let body = h.call("unit contact lookup badc0", GuestCall::new(LOOKUP).eax(object.raw()).args([UNITS])).await.eax;
    if body == 0 || h.field(body, ObjectCore::BODY_KIND) != 0 {
        return false;
    }
    let (state, name) = overlay_names(h, object);
    if let Some(e) = entry {
        h.write_u32(e.wrapping_add(4), state);
        h.write_u32(e.wrapping_sub(4), name);
    }
    let def = h.definition(h.read_u32(body));
    if (h.field(def, Unit::UNIT_FLAGS) >> 16) & 1 != 0 {
        return false;
    }
    if state == STATE_MEETS {
        return true;
    }
    let mut s = Sse::new();
    let part = crate::fields::kind_part(body);
    let a = s.mul(h.element(part, UnitPart::LOOK, 1), h.f32_at(vector.wrapping_add(4)));
    let b = s.mul(h.f32_at(vector), h.element(part, UnitPart::LOOK, 0));
    let dot = s.add(a, b);
    s.above(dot, h.f32_at(ZERO))
}
