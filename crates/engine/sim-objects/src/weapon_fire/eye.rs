//! The unit's eye point `cafc0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Weapon fire"), read at its address
//! with `h2 disasm`. `cafc0 (eax: out vector, ecx: object)`; no stack
//! arguments, `ret 0`.
//!
//! The frame is retail's: `sub esp, 0xa4` and four pushes, so the locals
//! `[esp + n]` lie at `frame + n`, `frame = entry esp - 0xb4`. A guest
//! callee that reads or writes a local is handed that address.
//!
//! | Object | Eye |
//! |---|---|
//! | no parent, a biped (type 0, flags `+10a` bit 2 clear) | the world position raised by the blend of the standing and crouching eye heights (definition `+218`, `+21c`) by the crouch `+2c4` (0 when the crouch is forced), scaled by `+a0`; then pulled along the way to the seat's point by two collision queries |
//! | no parent, any other | the marker the owner's marker word `+1fc` selects in this object's definition (`+1cc`, records of `0xb0` bytes, name at `+8`), or the marker `0x4000095` |
//! | a parent | the parent's position (`b9ef0`), then, when this object's marker word `+1fc` is set, the marker the parent's definition names at `+60` of the record |
//!
//! The callees stay guest calls: the world position `b9dd0` and the crouch
//! test `e0dc0` are typed entries reached through their hooks; `11d090`,
//! `df380`, `30bf0` and `b9ef0` are lifted; the collision query `1697c0` and
//! the marker lookup `b8d30` are the Rust ports, reached through their hooks.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Bipd, Vehi, VehiSeats};

use super::barrel::words;
use super::NONE;
use crate::callout::Callout;
use crate::damage::guest::{IMAGE_ONE, IMAGE_ZERO};
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;

/// `sub esp, 0xa4` plus four pushes ([`Frame::SIZE`]).
pub const FRAME: u32 = Frame::SIZE;
/// The query's flags, the immediate at `cb167`.
pub const QUERY_FLAGS: u32 = 0x0480_8c2d;
/// The marker named when no owner marker applies.
pub const DEFAULT_MARKER: u32 = 0x0400_0095;
/// [`ObjectCore::DAMAGE_FLAGS`] bit 2: the unit is not a free biped.
const NOT_FREE: u16 = 1 << 2;
/// The unit type byte of a vehicle.
const VEHICLE: u8 = 1;
/// A seat record's size in the definition ([`VehiSeats::SIZE`]).
const SEAT_SIZE: u32 = VehiSeats::SIZE;

/// The guest functions the eye calls.
pub mod callee {
    /// `(object: eax) -> al`, the biped's forced crouch (`BIPED_CROUCH_FORCED`).
    pub const CROUCH_FORCED: u32 = 0x000e_0dc0;
    /// `(ecx: vector, edx: out)`, a cross product; keeps `ecx` and `edx`.
    pub const CROSS: u32 = 0x0011_d090;
    /// `(eax: object; stack: position, vector, vector)`, the eye's shift.
    pub const EYE_SHIFT: u32 = 0x000d_f380;
    /// `(eax: vector) -> xmm0`, the normalise.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `(eax: parent, ecx: out)`, a child's world position.
    pub const CHILD_POSITION: u32 = 0x000b_9ef0;
    /// `(flags, start, delta, ignore, ignore, out) -> al`, the collision query.
    pub const QUERY: u32 = 0x0016_97c0;
    /// `(stack: object, name, count; ebx: out) -> ax`, the marker lookup `b8d30`.
    pub const MARKER: u32 = 0x000b_8d30;
}

/// The guest globals the eye reads.
pub mod global {
    /// `[445634]`, the pull length scale.
    pub const PULL: u32 = 0x0044_5634;
    /// `[45dc84]`, the hit fraction's scale.
    pub const HIT_SCALE: u32 = 0x0045_dc84;
    /// `[45dc1c]`, the hit point's back-off.
    pub const BACK_OFF: u32 = 0x0045_dc1c;
    /// `[4e3b44]`, the tag table's pointer.
    pub const TAG_TABLE: u32 = 0x004e_3b44;
}

use callee::*;
use global::*;

guest_layout::layout! {
    /// The eye's frame (`esp` once its four registers are pushed).
    pub struct Frame: 0xb4 {
        /// The eye before the pull.
        EYE eye @ 0x10: [f32; 3],
        /// The unit's up vector (`+168` of its body), then the pull.
        PULL pull @ 0x1c: [f32; 3],
        /// The cross product's answer, then the hit point the pull stops at.
        HIT hit @ 0x28: [f32; 3],
        /// The unit vector from the eye to the shifted point.
        DIRECTION direction @ 0x34: [f32; 3],
        /// The unit's definition.
        DEFINITION definition @ 0x40: u32,
        /// The query's answer: its hit fraction.
        FRACTION fraction @ 0x48: f32,
        /// The point the query leaves where it stops, which the call
        /// returns to when the query hit nothing.
        STOP stop @ 0x4c: [f32; 3],
        /// The query answer's index slot, set to none before the query.
        QUERY_INDEX query_index @ 0x68: u16,
        /// The marker the lookup `b8d30` writes at `+44`: its point.
        MARKER_POINT marker_point @ 0xa4: [f32; 3],
    }
}

/// Where the query's answer and the marker record start in [`Frame`].
const RESULT: u32 = 0x44;

/// `cafc0`. `entry_esp` is the entry's `esp` (the return address's slot).
pub async fn eye<H: Callout>(h: &mut H, entry_esp: u32, out: u32, object: u32) {
    let s = entry_esp.wrapping_sub(FRAME);
    h.enter(s);
    let ob = h.body(Datum(object));
    let def = h.definition(h.read_u32(ob));
    h.set_field(s, Frame::DEFINITION, def);
    let parent = h.field(ob, ObjectCore::PARENT).0;
    if parent != NONE {
        return child(h, s, out, ob, parent).await;
    }
    let not_free = h.field(ob, ObjectCore::DAMAGE_FLAGS) & NOT_FREE != 0;
    if not_free || h.field(ob, ObjectCore::BODY_KIND) != 0 {
        return seated(h, s, out, object, ob, def).await;
    }
    biped(h, s, out, object, ob, def).await;
}

/// The marker lookup into the frame's record at [`RESULT`], whose point is
/// copied to `out`. `eax` and `ecx` are what retail leaves there (`cl` is
/// zero).
async fn marker<H: Callout>(h: &mut H, s: u32, out: u32, object: u32, name: u32, eax: u32, ecx: u32) {
    let c = GuestCall::new(MARKER).eax(eax).ecx(ecx & !0xff).ebx(s.wrapping_add(RESULT)).args([object, name, 1]);
    h.call("eye marker b8d30", c).await;
    for i in 0..3 {
        let v = h.element(s, words(Frame::MARKER_POINT), i);
        h.write_u32(out.wrapping_add(4 * i), v);
    }
}

/// An object with a parent.
async fn child<H: Callout>(h: &mut H, s: u32, out: u32, ob: u32, parent: u32) {
    h.call("eye child position b9ef0", GuestCall::new(CHILD_POSITION).eax(parent).ecx(out)).await;
    let word = h.field(kind_part(ob), UnitPart::SEAT);
    if word == -1 {
        return;
    }
    let pb = h.body(Datum(parent));
    let pdef = h.definition(h.read_u32(pb));
    let table = h.field(pdef, Vehi::SEATS);
    let record = table.wrapping_add((i32::from(word) as u32).wrapping_mul(SEAT_SIZE));
    let name = h.field(record, VehiSeats::CAMERA_MARKER_NAME);
    if h.field(pb, ObjectCore::BODY_KIND) == VEHICLE && name == 0 {
        return;
    }
    marker(h, s, out, parent, name, record, name).await;
}

/// A parentless object that is not a free biped: through its gunner's seat
/// marker.
async fn seated<H: Callout>(h: &mut H, s: u32, out: u32, object: u32, ob: u32, def: u32) {
    let owner = h.field(kind_part(ob), UnitPart::GUNNER).0;
    if owner == NONE {
        // `ecx` is the tag table's pointer.
        let table = h.read_u32(TAG_TABLE);
        return marker(h, s, out, object, DEFAULT_MARKER, NONE, table).await;
    }
    let word = h.field(kind_part(h.body(Datum(owner))), UnitPart::SEAT);
    if word == -1 {
        // `ecx` is the owner's slot times three, `eax` the all-ones word.
        let slot3 = (owner & 0xffff).wrapping_mul(3);
        return marker(h, s, out, object, DEFAULT_MARKER, NONE, slot3).await;
    }
    let seats = h.field(def, Vehi::SEATS);
    let record = seats.wrapping_add((i32::from(word) as u32).wrapping_mul(SEAT_SIZE));
    let name = h.field(record, VehiSeats::SEAT_MARKER_NAME);
    marker(h, s, out, object, name, def, seats).await;
}

/// A free biped.
async fn biped<H: Callout>(h: &mut H, s: u32, out: u32, object: u32, ob: u32, def: u32) {
    h.call("eye world position b9dd0", GuestCall::new(super::callee::WORLD_POSITION).eax(object).esi(out)).await;
    let forced = h.call("eye crouch forced e0dc0", GuestCall::new(CROUCH_FORCED).eax(object)).await.eax as u8;
    let crouch = if forced != 0 { 0.0 } else { h.field(kind_part(ob), UnitPart::CROUCH) };
    let one = h.f32_at(IMAGE_ONE);
    let blend = (one - crouch) * h.field(def, Bipd::STANDING_CAMERA_HEIGHT) + h.field(def, Bipd::CROUCHING_CAMERA_HEIGHT) * crouch;
    let z = blend * h.field(ob, ObjectCore::SCALE) + h.f32_at(out.wrapping_add(8));
    h.put_f32(out.wrapping_add(8), z);
    for i in 0..3 {
        let p = h.read_u32(out.wrapping_add(4 * i));
        h.set_element(s, words(Frame::EYE), i, p);
        let v = h.element(kind_part(ob), words(UnitPart::AIM), i);
        h.set_element(s, words(Frame::PULL), i, v);
    }
    h.set_field(s, Frame::QUERY_INDEX, 0xffff);
    h.call("eye cross 11d090", GuestCall::new(CROSS).ecx(Frame::PULL.at(s)).edx(Frame::HIT.at(s))).await;
    let shift = GuestCall::new(EYE_SHIFT).eax(object).args([Frame::EYE.at(s), Frame::PULL.at(s), Frame::HIT.at(s)]);
    h.call("eye shift df380", shift).await;
    for i in 0..3 {
        let d = h.element(s, Frame::EYE, i) - h.f32_at(out.wrapping_add(4 * i));
        h.set_element(s, Frame::DIRECTION, i, d);
    }
    let length = f32::from_bits(h.call("eye normalise 30bf0", GuestCall::new(NORMALIZE).eax(Frame::DIRECTION.at(s))).await.xmm0 as u32);
    // `comiss`, `jbe`: an unordered or small length ends the call.
    if !(length > h.f32_at(IMAGE_ZERO)) {
        return;
    }
    // The pull: the unit vector scaled, a query from the position along it.
    let pull = h.f32_at(PULL);
    for i in 0..3 {
        let v = h.element(s, Frame::DIRECTION, i) * pull;
        h.set_element(s, Frame::PULL, i, v);
    }
    let query = |start: u32, delta: u32| GuestCall::new(QUERY).args([QUERY_FLAGS, start, delta, NONE, NONE, s.wrapping_add(RESULT)]);
    let hit = h.call("eye query 1697c0", query(out, Frame::PULL.at(s))).await.eax as u8 != 0;
    if hit {
        let t = h.field(s, Frame::FRACTION) * h.f32_at(HIT_SCALE);
        for i in 0..3 {
            let v = h.element(s, Frame::PULL, i) * t + h.f32_at(out.wrapping_add(4 * i));
            h.set_element(s, Frame::HIT, i, v);
        }
    } else {
        for i in 0..3 {
            let v = h.element(s, words(Frame::STOP), i);
            h.set_element(s, words(Frame::HIT), i, v);
        }
    }
    let back = h.call("eye query 1697c0", query(Frame::HIT.at(s), Frame::DIRECTION.at(s))).await.eax as u8 != 0;
    // The unchanged position: the saved copy.
    let keep = |h: &mut H| {
        for i in 0..3 {
            let v = h.element(s, words(Frame::EYE), i);
            h.write_u32(out.wrapping_add(4 * i), v);
        }
    };
    if !back {
        return keep(h);
    }
    let [n1, n2, n3] = h.field(s, Frame::DIRECTION);
    let (hit, eye, stop) = (h.field(s, Frame::HIT), h.field(s, Frame::EYE), h.field(s, Frame::STOP));
    let a = stop[0] - hit[0];
    let b = eye[0] - hit[0];
    let c = eye[2] - hit[2];
    let d = stop[2] - hit[2];
    let e = stop[1] - hit[1];
    let g = eye[1] - hit[1];
    let beyond = d * n3 + e * n2 + a * n1;
    let eps = h.f32_at(BACK_OFF);
    let before = c * n3 + g * n2 + b * n1 + eps;
    if !(before > beyond) {
        return keep(h);
    }
    let x = stop[0] - n1 * eps;
    let y = stop[1] - n2 * eps;
    let z = stop[2] - n3 * eps;
    h.put_f32(out, x);
    h.put_f32(out.wrapping_add(4), y);
    h.put_f32(out.wrapping_add(8), z);
}
