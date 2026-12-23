//! `df5f0 (eax object, ecx out; stack: height, radius)`, `ret 8`: the
//! biped's clearance, as a kernel over a [`Callout`] host, transcribed from
//! `h2 disasm` (docs/engine/sim-bridge/lifted-to-rust-map.md, "Biped
//! leaves"). Its one callee, the world position `b9dd0`, is a guest call
//! at retail's `ESP` (`E-10`) and registers.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;

use sim_tags::generated::layout::Bipd;

use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::sse::Sse;

/// `df5f0`'s frame (four pushes).
pub const FRAME: u32 = 0x10;

/// The image's words and the guest callee, by address.
/// The guest functions.
pub mod callee {
    /// `b9dd0 (eax object, esi out)`: the object's world position.
    pub const POSITION: u32 = 0x000b_9dd0;
}

/// The guest globals and image constants.
pub mod global {
    /// The half (the radius's share of the height).
    pub const HALF: u32 = 0x0045_dc0c;
}

/// `df5f0`. `out` (`ecx`) takes the world position, raised by the radius
/// (`D+270`) unless bit 0 of `D+264`; `height` the standing height
/// (`D+268` to `D+26c` by the crouch `+2c4`, less half the radius), or 0
/// with bit 1 of `D+264`; `radius` the radius. `e` is the entry `ESP` (the typed
/// entry; `e18d0`, which writes retail's call and pushes with
/// [`crate::callout::inline_frame`]): `b9dd0` goes at `E-10`. `None`
/// calls at the host's `ESP`.
/// Answers `eax`, which no caller reads: `height`, or `D+264` shifted
/// right once.
pub async fn clearance<H: Callout>(h: &mut H, e: Option<u32>, object: u32, out: u32, height: u32, radius: u32) -> u32 {
    let mut s = Sse::new();
    let body = h.body(Datum(object));
    let tag = h.field(body, ObjectCore::DEFINITION).0;
    let tags = h.read_u32(guest_layout::points::TAG_ENTRIES.base);
    let def = h.definition(tag);
    if let Some(e) = e {
        h.place(e.wrapping_sub(FRAME));
    }
    let g = GuestCall::new(callee::POSITION)
        .eax(object)
        .ecx((tag & 0xffff) << 4)
        .edx(tags)
        .ebx(body)
        .esi(out)
        .edi(def);
    h.call("biped clearance position b9dd0", g).await;
    let flags = h.field(def, Bipd::PHYSICS_FLAGS);
    let r = h.field(def, Bipd::RADIUS);
    if flags & 1 == 0 {
        let z = s.add(r, h.f32_at(out.wrapping_add(8)));
        h.write_u32(out.wrapping_add(8), z.to_bits());
    }
    if (flags >> 1) & 1 != 0 {
        h.write_u32(height, 0);
        h.write_u32(radius, r.to_bits());
        return flags >> 1;
    }
    let low = h.field(def, Bipd::HEIGHT_STANDING);
    let span = s.sub(h.field(def, Bipd::HEIGHT_CROUCHING), low);
    let span = s.mul(span, h.field(kind_part(body), UnitPart::CROUCH));
    let stand = s.add(span, low);
    let half = s.mul(r, h.f32_at(global::HALF));
    let x = s.sub(stand, half);
    h.write_u32(height, x.to_bits());
    h.write_u32(radius, r.to_bits());
    height
}
