//! The state 3 step's sub-state 1 (body `+34b`) as typed kernels
//! (docs/engine/sim-world/sim-world-design.md, slice K3), transcribed from
//! the disassembly: the entry `e16b0` that `e0ef0` makes from sub-state 0,
//! and the periodic `e1a80` and tick `e0e00` it runs each tick after. Every
//! guest callee stays one [`Callout`] with the registers and stack
//! arguments retail sets, but `e1b60`, which both `e16b0` and `e1a80` call
//! as Rust ([`super::place`]) at the `ESP` retail's call gives it; the
//! frames are retail's, so a callee handed a pointer into one reads what
//! retail wrote there.
//!
//! | Kernel | In | Out |
//! |---|---|---|
//! | [`animation_start`] (`e16b0`) | stack: object; `ret 4` | `al` |
//! | [`periodic`] (`e1a80`) | `eax` object | none |
//! | [`tick`] (`e0e00`) | `eax` object | none |
//!
//! `e16b0` takes the biped's position (`b9dd0`) plus the offset of its
//! entry in the definition's `+288` table (128 bytes an entry, indexed by
//! the byte `+3ff`), lifts the body's `+6c` and every record of its
//! `+116` list by `[45dcc8]` when the flags `+348` have bit 9, requests the
//! object (`1c3770`) and, when the unit's flags (`+4` bit 11) allow it,
//! asks `e1b60` with the position and the entry's `+2c`: its `al` is the
//! answer. With `+c0` bit 6 it calls `b8840` first and `1d1540` on the unit
//! after, setting `+c0` bit 6 again; a yes in state 3 stamps the tick in
//! `+448` and runs the tick. A live object with a `+112` word sets the
//! header bit `+4` `20000000`.
//!
//! `e1a80` (sub-state 1, a unit whose `+4` has bit 11 and whose `+18` names
//! one of its `+74` records) hands `e1b60` the record's node position
//! (`[[+70] + i * 96 + 40] + 3c] + 70`) and the weight `1d1230` answers.
//!
//! `e0e00` (state 3, the same unit bit) weighs the fade `1ec5f0` of the
//! record at `+3ec` by one of four constants (the handle's low two bits)
//! and hands the weight to `1d35d0` for each of the unit's `+80` channels.

use guest_layout::{Datum, ObjectHeader};
use guest_layout::entry::GuestCall;

use sim_tags::generated::layout::{Bipd, BipdDeadSphereShapes};

use crate::callout::Callout;
use crate::damage::guest::GuestMem;
use crate::fields::{Fields, kind_part};
use crate::kinds::biped::{BipedPart, tail};
use crate::object_core::{ObjectCore, header_offset};
use crate::sse::Sse;

const NONE: u32 = u32::MAX;

/// Bytes of `e16b0`'s frame below the entry's `ESP`: `0x18` of locals and
/// three saved registers.
pub const START_FRAME_BYTES: u32 = 0x24;
/// Bytes of `e1a80`'s and `e0e00`'s frames: `0x10` or `0x14` of locals and
/// `edi`.
pub const PERIODIC_FRAME_BYTES: u32 = 0x14;
pub const TICK_FRAME_BYTES: u32 = 0x18;

/// The guest functions.
pub mod callee {
    pub const POSITION: u32 = 0x000b_9dd0;
    /// `b8840 (object: eax)`: releases the unit the object's `+b4` names (`1d1260`) and clears its `+c0` bit 6.
    pub const UNIT_RELEASE: u32 = 0x000b_8840;
    pub const REQUEST: u32 = 0x001c_3770;
    /// `e1b60 (object: edi, stack: &position, weight) -> eax`; `ret 8`: in
    /// Rust, `biped::place::place`.
    pub const PLACE: u32 = 0x000e_1b60;
    /// `1d1540 (unit: ecx)`.
    pub const UNIT_RESET: u32 = 0x001d_1540;
    /// `1d1230 (index: eax, unit: ecx) -> xmm0`.
    pub const RECORD_WEIGHT: u32 = 0x001d_1230;
    /// `1ec5f0 (record: eax) -> xmm0`.
    pub const FADE: u32 = 0x001e_c5f0;
    /// `1d35d0 (channel: eax, unit: ecx, stack: weight)`; `ret 4`.
    pub const CHANNEL_WEIGHT: u32 = 0x001d_35d0;
}

/// The guest globals and image constants.
pub mod global {
    /// The unit table's pointer (`+44` its rows, 160 bytes each).
    pub const UNITS: u32 = 0x0051_e9b8;
    /// The tick record's pointer; `+8` is the tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The lift of `+6c` and the records.
    pub const K_LIFT: u32 = 0x0045_dcc8;
    /// `1.0` and the four channel weights `e0e00` picks from.
    pub const K_ONE: u32 = 0x0045_dbc0;
    pub const K_W0: u32 = 0x0045_dc0c;
    pub const K_W2: u32 = 0x0045_e0ac;
    pub const K_W3: u32 = 0x0045_e0a8;
}
use callee::*;
use global::*;

guest_layout::layout! {
    /// A row of the unit table ([`global::UNITS`]).
    pub struct UnitRow: 160 {
        /// Flags; bit 11 lets the biped place itself through the row.
        FLAGS flags @ 0x04: u32,
        /// Added to the biped's landing speed when `1cfdf0` answers true.
        LANDING_SPEED_ADJUSTMENT landing_speed_adjustment @ 0x14: f32,
        /// The index of the record the row plays, signed; none when negative
        /// or past [`Self::RECORD_COUNT`].
        RECORD_INDEX record_index @ 0x18: u8,
        /// The first record ([`UnitRecord`], 96 bytes each).
        RECORDS records @ 0x70: u32,
        /// How many records there are.
        RECORD_COUNT record_count @ 0x74: u32,
        /// How many channels the row has.
        CHANNEL_COUNT channel_count @ 0x80: u32,
        /// The component's contact array, read by the post-physics update.
        CONTACTS contacts @ 0x88: u32,
        CONTACT_COUNT contact_count @ 0x8c: i32,
    }
}

guest_layout::layout! {
    /// A record of a [`UnitRow`].
    pub struct UnitRecord: 96 {
        /// The record's skeleton ([`Skeleton`]).
        SKELETON skeleton @ 0x40: u32,
    }
}

guest_layout::layout! {
    /// A [`UnitRecord`]'s skeleton.
    pub struct Skeleton: 0x40 {
        /// The node the record follows ([`Node`]).
        NODE node @ 0x3c: u32,
    }
}

guest_layout::layout! {
    /// A skeleton's node.
    pub struct Node: 0x7c {
        /// Where the node sits.
        POSITION position @ 0x70: [u32; 3],
    }
}

guest_layout::layout! {
    /// `e16b0`'s frame at `A`.
    pub struct StartFrame: 0x24 {
        /// The answer `e1b60` gave.
        ANSWER answer @ 0x0e: u8,
        /// The object's `+c0` bit 6 (the unit's own animation).
        OWN_UNIT own_unit @ 0x0f: u8,
        /// The object's offset into the object header table.
        HEADER_OFFSET header_offset @ 0x10: u32,
        /// The dead-sphere entry's radius, handed on as the weight.
        WEIGHT weight @ 0x14: u32,
        /// The entry's position added to the object's.
        POSITION position @ 0x18: [f32; 3],
    }
}

guest_layout::layout! {
    /// `e1a80`'s frame at `B`.
    pub struct PeriodicFrame: 0x14 {
        /// The weight `1d1230` answers.
        WEIGHT weight @ 0x04: u32,
        /// The record's node position.
        POSITION position @ 0x08: [u32; 3],
    }
}

guest_layout::layout! {
    /// `e0e00`'s frame at `B`.
    pub struct TickFrame: 0x18 {
        /// The weight each channel gets.
        WEIGHT weight @ 0x04: f32,
        /// The four weights the handle's low two bits pick from.
        WEIGHTS weights @ 0x08: [f32; 4],
    }
}

/// The unit row an index word names: `[[51e9b8] + 44] + (i & ffff) * 160`.
pub(super) fn unit_row<H: GuestMem>(h: &H, index: u32) -> u32 {
    let rows = h.read_u32(h.read_u32(UNITS).wrapping_add(0x44));
    (index & 0xffff).wrapping_mul(160).wrapping_add(rows)
}

/// The body through the header offset retail keeps in a frame slot.
fn body_at<H: GuestMem>(h: &H, header_off: u32) -> u32 {
    h.read_u32(ObjectHeader::BODY.at(h.header(Datum(0)).wrapping_add(header_off)))
}

/// `e16b0 (object: stack 0) -> al`; `ret 4`. `entry` is the callee's `ESP`
/// at its first instruction. `A` is `ESP` after the three saved registers
/// ([`StartFrame`]).
pub async fn animation_start<H: Callout>(h: &mut H, entry: u32, object: u32) -> u8 {
    let a = entry.wrapping_sub(START_FRAME_BYTES);
    // `esi` is pushed below `A` from the position call on.
    h.enter(a.wrapping_sub(4));
    let header_off = header_offset(object);
    h.set_field(a, StartFrame::HEADER_OFFSET, header_off);
    let body = body_at(h, header_off);
    let def = h.definition(h.read_u32(body));
    let table = h.field(def, Bipd::DEAD_SPHERE_SHAPES);
    let index = u32::from(h.field(body, tail::ANIMATION_ENTRY)) << 7;
    let weight = h.field(index.wrapping_add(table), BipdDeadSphereShapes::RADIUS);
    let anim = index.wrapping_add(table);
    let mut edi = unit_row(h, h.field(body, ObjectCore::PHYSICS));
    let own_unit = (h.field(body, ObjectCore::PHYSICS_FLAGS) >> 6) & 1;
    h.set_field(a, StartFrame::WEIGHT, weight.to_bits());
    h.set_field(a, StartFrame::OWN_UNIT, own_unit);
    h.set_field(a, StartFrame::ANSWER, 0);
    if own_unit != 0 {
        h.call("biped animation start unit release b8840", GuestCall::new(UNIT_RELEASE).eax(object).ebx(body).edi(edi)).await;
    }
    let pos = StartFrame::POSITION.at(a);
    h.call("biped animation start position b9dd0", GuestCall::new(POSITION).eax(object).esi(pos)).await;
    let mut s = Sse::new();
    for i in 0..3 {
        let at = pos.wrapping_add(4 * i);
        let v = s.add(h.element(anim, BipdDeadSphereShapes::TRANSLATION, i), h.f32_at(at));
        h.put_f32(at, v);
    }
    if (u32::from(h.field(body, tail::FLAGS_WORD)) >> 9) & 1 != 0 {
        let b = body_at(h, h.field(a, StartFrame::HEADER_OFFSET));
        let bytes = h.field(b, ObjectCore::NODES_SIZE) as i16 as i32 as u32;
        let lift = h.f32_at(K_LIFT);
        let list = (h.field(b, ObjectCore::NODES_OFFSET) as i32 as u32).wrapping_add(b);
        // `mul` by `4ec4ec4f`, then `shr edx, 4`: the byte count over 52.
        let n = ((u64::from(bytes) * 0x4ec4_ec4f) >> 36) as u32;
        let v = s.add(h.element(body, ObjectCore::POSITION, 2), lift);
        h.put_f32(ObjectCore::POSITION.at(body).wrapping_add(8), v);
        if n as i32 > 0 {
            let mut p = list.wrapping_add(0x30);
            for _ in 0..n {
                let v = s.add(h.f32_at(p), lift);
                h.put_f32(p, v);
                p = p.wrapping_add(0x34);
            }
        }
    }
    h.call("biped animation start request 1c3770", GuestCall::new(REQUEST).args([object, 0])).await;
    let mut al = if (h.field(edi, UnitRow::FLAGS) >> 11) & 1 != 0 {
        let weight = h.field(a, StartFrame::WEIGHT);
        edi = object;
        // `e1b60`, in Rust: `push weight; push &position; call` below `A - 4`.
        // Then back at `A - 4` for `1d1540`, on a host whose lowest frame
        // can rise (one whose lowest only falls keeps it below `e1b60`'s
        // frame; `1d1540` takes no stack arguments).
        let eax = super::place::place(h, a.wrapping_sub(0x10), object, body, pos, pos, weight).await;
        h.enter(a.wrapping_sub(4));
        h.set_field(a, StartFrame::ANSWER, eax as u8);
        eax as u8
    } else {
        h.field(a, StartFrame::ANSWER)
    };
    if h.field(a, StartFrame::OWN_UNIT) != 0 {
        let esi = body_at(h, h.field(a, StartFrame::HEADER_OFFSET));
        let index = h.field(esi, ObjectCore::PHYSICS);
        if index != NONE {
            let rows = h.read_u32(h.read_u32(UNITS).wrapping_add(0x44));
            let unit = unit_row(h, index);
            h.call("biped animation start unit 1d1540", GuestCall::new(UNIT_RESET).eax(rows).ecx(unit).ebx(body).esi(esi).edi(edi)).await;
            al = h.field(a, StartFrame::ANSWER);
        }
        h.set_field(esi, ObjectCore::PHYSICS_FLAGS, h.field(esi, ObjectCore::PHYSICS_FLAGS) | 0x40);
    }
    if al == 0 {
        return al;
    }
    if h.field(kind_part(body), BipedPart::STATE) == 3 {
        let now = h.read_u32(h.read_u32(CLOCK).wrapping_add(8));
        h.set_field(body, tail::STATE3_STAMP, now);
        // `esi` is popped: the call's `ESP` is `A`.
        tick(h, a.wrapping_sub(4), object).await;
        al = h.field(a, StartFrame::ANSWER);
    }
    if object != NONE {
        let b = body_at(h, h.field(a, StartFrame::HEADER_OFFSET));
        if h.field(b, tail::NODE_WORD) != 0xffff {
            h.set_field(b, ObjectCore::BODY_FLAGS, h.field(b, ObjectCore::BODY_FLAGS) | 0x2000_0000);
        }
    }
    al
}

/// `e1a80 (object: eax)`. `B` is `ESP` after `edi` ([`PeriodicFrame`]).
pub async fn periodic<H: Callout>(h: &mut H, entry: u32, object: u32) {
    let b = entry.wrapping_sub(PERIODIC_FRAME_BYTES);
    h.enter(b.wrapping_sub(8));
    let body = h.body(Datum(object));
    if h.field(kind_part(body), BipedPart::STATE3_FLAG) != 1 {
        return;
    }
    let index = h.field(body, ObjectCore::PHYSICS);
    if index == NONE {
        return;
    }
    let unit = unit_row(h, index);
    // The unit's record byte: none when negative or past the record count.
    let byte = h.field(unit, UnitRow::RECORD_INDEX) as i8;
    let record = if byte < 0 || i32::from(byte) >= h.field(unit, UnitRow::RECORD_COUNT) as i32 { NONE } else { i32::from(byte) as u32 };
    if (h.field(unit, UnitRow::FLAGS) >> 11) & 1 == 0 || record == NONE {
        return;
    }
    let r = h.call("biped periodic weight 1d1230", GuestCall::new(RECORD_WEIGHT).eax(record).ecx(unit)).await;
    let records = h.field(unit, UnitRow::RECORDS);
    let skeleton = h.field(record.wrapping_mul(UnitRecord::SIZE).wrapping_add(records), UnitRecord::SKELETON);
    let node = h.field(skeleton, Skeleton::NODE);
    let (y, x) = (h.element(node, Node::POSITION, 1), h.element(node, Node::POSITION, 0));
    h.set_field(b, PeriodicFrame::WEIGHT, r.xmm0 as u32);
    let z = h.element(node, Node::POSITION, 2);
    let weight = h.field(b, PeriodicFrame::WEIGHT);
    h.set_element(b, PeriodicFrame::POSITION, 0, x);
    h.set_element(b, PeriodicFrame::POSITION, 1, y);
    h.set_element(b, PeriodicFrame::POSITION, 2, z);
    // `e1b60`, in Rust: two pushes below `B - 8`, and the call.
    super::place::place(h, b.wrapping_sub(0x14), object, record, unit, PeriodicFrame::POSITION.at(b), weight).await;
}

/// `e0e00 (object: eax)`. `B` is `ESP` after `edi` ([`TickFrame`]).
pub async fn tick<H: Callout>(h: &mut H, entry: u32, object: u32) {
    let b = entry.wrapping_sub(TICK_FRAME_BYTES);
    h.enter(b.wrapping_sub(8));
    let body = h.body(Datum(object));
    if h.field(kind_part(body), BipedPart::STATE) != 3 {
        return;
    }
    let index = h.field(body, ObjectCore::PHYSICS);
    if index == NONE {
        return;
    }
    let unit = unit_row(h, index);
    if (h.field(unit, UnitRow::FLAGS) >> 11) & 1 == 0 {
        return;
    }
    let one = h.f32_at(K_ONE);
    let w0 = h.f32_at(K_W0);
    h.set_element(b, TickFrame::WEIGHTS, 0, w0);
    let w2 = h.f32_at(K_W2);
    h.set_element(b, TickFrame::WEIGHTS, 2, w2);
    let w3 = h.f32_at(K_W3);
    h.set_element(b, TickFrame::WEIGHTS, 1, one);
    h.set_element(b, TickFrame::WEIGHTS, 3, w3);
    let r = h.call("biped tick fade 1ec5f0", GuestCall::new(FADE).eax(body.wrapping_add(tail::TIMER_BLOCK))).await;
    let count = h.field(unit, UnitRow::CHANNEL_COUNT);
    let mut s = Sse::new();
    let w = s.sub(one, f32::from_bits(r.xmm0 as u32));
    let w = s.mul(w, h.element(b, TickFrame::WEIGHTS, object & 3));
    let w = s.add(w, one);
    h.set_field(b, TickFrame::WEIGHT, w);
    if count as i32 <= 0 {
        return;
    }
    let weight = h.field(b, TickFrame::WEIGHT).to_bits();
    let mut i = 0u32;
    loop {
        let c = GuestCall::new(CHANNEL_WEIGHT).eax(i).ecx(unit).ebx(weight).esi(unit).edi(i).args([weight]);
        h.call("biped tick channel 1d35d0", c).await;
        let count = h.field(unit, UnitRow::CHANNEL_COUNT);
        i = i.wrapping_add(1);
        if (i as i32) >= (count as i32) {
            break;
        }
    }
}
