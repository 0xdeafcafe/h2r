//! `d74e0`, area damage on one object and, when asked, its siblings and
//! children, as a typed kernel (docs/engine/sim-bridge/lifted-to-rust-map.md,
//! "Section states"), transcribed from `h2 disasm`. Stack: the record (a
//! copy the area pass `d6c80` made), the object and a walk byte; `ret 0c`.
//! Every callee is one [`Callout`] except the area tests `d72e0`, `d73c0`
//! and `d6f90` ([`area_test`]) and the recursion into the children, which
//! run as Rust at the entry `ESP` the call would have given them.
//!
//! The frame is `0x64` bytes below the entry `ESP` (`e`); a callee handed
//! a pointer into it reads what retail wrote:
//!
//! | `e+` | Holds |
//! |---|---|
//! | `+04` | the record's slot, whose low byte `d72e0` answers and `d73c0` reads and writes; then the falloff's clamp flag |
//! | `+08`, `+0c` | the object and the walk byte, rewritten for each sibling |
//! | `-3c` | the object's point nearest the record's (`baff0`), handed to `d6f90` |
//! | `-30` | the vector `baff0` leaves beside it |
//! | `-18`, `-0c` | the direction and the source block `153d10` gets |
//!
//! In order, for the object and then (with the walk byte) each sibling:
//! `d72e0` and `d73c0` decide whether it is hit; the record's `+3c` is the
//! unit vector to the nearest point (`+60` its distance) and `+48` the
//! direction to the object's centre (a body element's when the body names
//! one with no record flagged, `d74b0`); a record with a cone (`+2c` of the
//! definition) and a unit direction (`+6c`, `|1 - |d|^2| <= 1e-4` on the
//! x87 at 53 bits) weights by the angle (`322bd8`, the arc cosine); the
//! falloff `+0` to `+4` weights by the distance (`+64`, `+58`, `+54`), a
//! player's object by `+64`'s own range (`+58`). A hit object outside
//! mode 4 takes the damage instance `d7b80` (its children too when the
//! information's flags say so); in mode 4 a player's unit is told
//! (`153d10`).

use std::future::Future;
use std::pin::Pin;

use guest_layout::entry::{GuestCall, f80_from_f32};
use guest_layout::{Datum, Off};
use sim_tags::generated::layout::{HlmtNewDamageInfo as Information, Jpt};

use super::area_test;
use super::guest::{IMAGE_EPSILON, IMAGE_ONE, MODE_SILENT};
use super::record::DamageRecord;
use super::section::PLAYERS;
use crate::callout::Callout;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::unit_part::UnitPart;
use crate::x80::f32_from_f80;

/// The guest functions the kernel calls or runs as Rust.
pub mod callee {
    /// `d72e0`: whether the record hits the object (run as Rust, [`area_test::test`](super::area_test::test)).
    pub const AREA_TEST: u32 = 0x000d_72e0;
    /// `d73c0`: marks the record's slot byte (run as Rust).
    pub const AREA_MARK: u32 = 0x000d_73c0;
    /// `baff0`: the object's point nearest the record's.
    pub const NEAREST: u32 = 0x000b_aff0;
    /// `30bf0`: normalises a vector, answers its length.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `322bd8`: the arc cosine, on the x87.
    pub const ARC_COSINE: u32 = 0x0032_2bd8;
    /// `badc0`: the typed object lookup.
    pub const LOOKUP: u32 = 0x000b_adc0;
    /// `d6f90`: whether the line to the object is blocked (run as Rust).
    pub const BLOCKED: u32 = 0x000d_6f90;
    /// `14de90`: the player of a unit.
    pub const PLAYER_OF: u32 = 0x0014_de90;
    /// `153d10`: tells a player they were damaged.
    pub const PLAYER_DAMAGE: u32 = 0x0015_3d10;
    /// `d7b80`: the damage instance.
    pub const INSTANCE: u32 = 0x000d_7b80;
}

/// The guest globals the kernel reads.
pub mod global {
    /// The body elements' table pointer (`[[0x51e9b8] + 0x44]`, `0xa0` apiece).
    pub const ELEMENTS: u32 = 0x0051_e9b8;
    /// `[0x45e178]`: under this squared distance the centre direction steps
    /// back along `baff0`'s vector.
    pub const CLOSE: u32 = 0x0045_e178;
    /// `[0x45dbcc]`: `-1.0`.
    pub const MINUS_ONE: u32 = 0x0045_dbcc;
}

use callee::*;
use global::*;

/// The guest functions the kernel calls, for the lift's keep list.
pub const CALLS: &[u32] = &[NEAREST, NORMALIZE, ARC_COSINE, LOOKUP, PLAYER_OF, PLAYER_DAMAGE, INSTANCE];

/// The frame below the entry `ESP` (`sub esp, 54` and four pushes), and
/// where a child's call enters: three arguments and the return address
/// below it.
pub const FRAME: u32 = 0x64;
pub const CHILD_DELTA: u32 = 0x74;

/// The record's flag the clamped falloff sets.
const FALLOFF_CLAMPED: u32 = 0x2000;
/// The record's flag set when the mark `d73c0` answered.
const MARKED: u32 = 0x40;
/// [`Jpt::FLAGS`] bit 0: the hit keeps its share whatever the falloff.
const KEEPS_SHARE: u32 = 1;
/// The damage information's flags bit 3: the damage passes to the children.
const PASSES_TO_CHILDREN: u32 = 1 << 3;
/// The type mask of a biped or a vehicle.
const UNITS: u32 = 3;
/// How far a floating point `1.0` is, as a word.
const ONE_BITS: u32 = 0x3f80_0000;

/// The frame's slots the callees read, from the entry `ESP` `e`.
mod slot {
    use guest_layout::Off;

    /// The record's slot: a word at first, then the byte `d72e0` answers
    /// and `d73c0` reads and writes, then the falloff's clamp flag.
    pub const RECORD: Off<u32> = Off::new(4);
    pub const FLAG: Off<u8> = Off::new(4);
    /// The object being hit.
    pub const OBJECT: Off<u32> = Off::new(8);
    /// The walk byte's word.
    pub const WALK: Off<u32> = Off::new(0xc);
    pub const WALK_BYTE: Off<u8> = Off::new(0xc);
}

/// How far below `e` the frame's buffers sit.
mod below_e {
    /// The nearest point `baff0` writes.
    pub const NEAREST: u32 = 0x3c;
    /// The vector `baff0` leaves beside it.
    pub const VECTOR: u32 = 0x30;
    /// The copy of the body's centre.
    pub const CENTRE_COPY: u32 = 0x24;
    /// The direction `153d10` gets.
    pub const DIRECTION: u32 = 0x18;
    /// The source block `153d10` gets.
    pub const SOURCE: u32 = 0x0c;
}

guest_layout::layout! {
    /// A body element, the entry of the table [`ELEMENTS`] names.
    pub(super) struct Element: 0xa0 {
        /// The element's parts, [`PART_SIZE`] apiece.
        PARTS parts @ 0x70: u32,
        /// How many parts it has.
        PART_COUNT part_count @ 0x74: i32,
    }
}
/// One part of an element.
const PART_SIZE: u32 = 0x60;
guest_layout::layout! {
    /// An element's part.
    struct Part: 0x60 {
        /// The shape the part is.
        SHAPE shape @ 0x40: u32,
    }
}
guest_layout::layout! {
    /// A part's shape.
    struct Shape: 0x44 {
        /// The node whose position is the part's centre.
        NODE node @ 0x3c: u32,
        /// Nonzero for a flagged part: the element has no usable centre.
        FLAGGED flagged @ 0x40: u8,
    }
}
guest_layout::layout! {
    /// A shape's node.
    struct Node: 0x7c {
        /// The centre direction starts from here.
        CENTRE centre @ 0x70: [f32; 3],
    }
}
/// The body elements table's data pointer.
pub(super) const ELEMENT_DATA: Off<u32> = Off::new(0x44);

guest_layout::layout! {
    /// A row of the players table.
    struct PlayerRow: 0x21c {
        /// The word `153d10` is told first, all ones for none.
        DAMAGE_WORD damage_word @ 0x28: i16,
    }
}
/// The players table's data pointer.
const PLAYER_DATA: Off<u32> = Off::new(0x44);

/// Where a call with `args` stack arguments made at `low` enters.
fn below(low: u32, args: u32) -> u32 {
    low.wrapping_sub(4 * args + 4)
}

/// `30bf0 (eax: vector)`: normalised in place, the length in `xmm0`.
async fn normalize<H: Callout + Send>(h: &mut H, v: u32) -> (f32, u32) {
    let r = h.call("damage area normalise 30bf0", GuestCall::new(NORMALIZE).eax(v)).await;
    (f32::from_bits(r.xmm0 as u32), r.ecx)
}

fn f3<H: Callout>(h: &H, at: u32) -> [f32; 3] {
    [h.f32_at(at), h.f32_at(at.wrapping_add(4)), h.f32_at(at.wrapping_add(8))]
}

/// `d74e0 (record, object, walk: stack 0 to 2)`, entered at `e`.
pub fn area_object<'a, H: Callout + Send>(
    h: &'a mut H,
    e: u32,
    record: u32,
    object: u32,
    walk: u32,
) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>> {
    Box::pin(async move {
        h.enter(e.wrapping_sub(FRAME));
        h.set_field(e, slot::RECORD, record);
        h.set_field(e, slot::OBJECT, object);
        h.set_field(e, slot::WALK, walk);
        let (mut object, mut walk) = (object, walk);
        loop {
            let body = h.body(Datum(object));
            // `d72e0` and `d73c0` run as Rust, each entered below the frame
            // and its arguments.
            let low = e.wrapping_sub(FRAME);
            let take = area_test::test(h, below(low, 1), object, record).await;
            h.set_field(e, slot::FLAG, u8::from(take));
            let marked = area_test::mark(h, below(low, 2), slot::RECORD.at(e), object, record).await;
            if h.field(e, slot::FLAG) != 0 && !hit(h, e, record, object, walk, body, marked).await {
                return;
            }
            // `d7ab3`: the next sibling, with the walk byte.
            if walk as u8 == 0 {
                return;
            }
            let next = h.field(body, ObjectCore::NEXT_SIBLING).0;
            if next == u32::MAX {
                return;
            }
            walk = (walk & !0xff) | 1;
            h.set_field(e, slot::WALK_BYTE, 1);
            object = next;
            h.set_field(e, slot::OBJECT, next);
        }
    })
}

/// `d753d` to `d7aae`: one object hit. False when `d6f90` ends the call.
async fn hit<H: Callout + Send>(h: &mut H, e: u32, record: u32, object: u32, walk: u32, body: u32, marked: bool) -> bool {
    let info = h.info(Datum(object));
    let def = h.definition(h.field(record, DamageRecord::DEFINITION));
    h.set_field(e, slot::FLAG, 0);
    let (nearest, vector) = (e.wrapping_sub(below_e::NEAREST), e.wrapping_sub(below_e::VECTOR));
    let point = DamageRecord::POINT.at(record);
    // d7566: ESI holds the same point that the caller pushes.
    let c = GuestCall::new(NEAREST).eax(object).ebx(nearest).esi(point).edi(vector).args([point]);
    h.call("damage area nearest baff0", c).await;
    let to_near = DamageRecord::TO_NEAR.at(record);
    for k in 0..3u32 {
        let d = h.f32_at(nearest.wrapping_add(4 * k)) - h.f32_at(point.wrapping_add(4 * k));
        h.put_f32(to_near.wrapping_add(4 * k), d);
    }
    let (length, _) = normalize(h, to_near).await;
    h.set_field(record, DamageRecord::DISTANCE, length);

    // `d75bd`: the direction to the centre.
    let to_centre = DamageRecord::TO_CENTRE.at(record);
    let element = h.field(body, ObjectCore::PHYSICS);
    // The walk path skips d6f90. ECX comes from the copy at d75d1
    // or the last guest call along the cone and falloff path.
    let mut ecx;
    if element == u32::MAX {
        ecx = h.read_u32(to_near.wrapping_add(4));
        for k in 0..3u32 {
            let v = h.read_u32(to_near.wrapping_add(4 * k));
            h.write_u32(to_centre.wrapping_add(4 * k), v);
        }
    } else {
        let el = h.field(h.read_u32(ELEMENTS), ELEMENT_DATA).wrapping_add((element & 0xffff).wrapping_mul(Element::SIZE));
        // `d74b0`, inline: one of the element's records flagged.
        let flagged = |h: &H| {
            let (count, array) = (h.field(el, Element::PART_COUNT), h.field(el, Element::PARTS));
            (0..count).any(|i| {
                let part = array.wrapping_add((i as u32).wrapping_mul(PART_SIZE));
                let r = h.field(part, Part::SHAPE);
                h.field(r, Shape::FLAGGED) != 0
            })
        };
        let centre = if el != 0 && h.field(el, Element::PART_COUNT) != 0 && !flagged(h) {
            let shape = h.field(h.field(el, Element::PARTS), Part::SHAPE);
            h.field(h.field(shape, Shape::NODE), Node::CENTRE)
        } else {
            let c = h.field(body, ObjectCore::BOUND_CENTER);
            for (k, v) in c.into_iter().enumerate() {
                h.put_f32(e.wrapping_sub(below_e::CENTRE_COPY).wrapping_add(4 * k as u32), v);
            }
            c
        };
        for (k, v) in centre.into_iter().enumerate() {
            let d = v - h.f32_at(point.wrapping_add(4 * k as u32));
            h.put_f32(to_centre.wrapping_add(4 * k as u32), d);
        }
        ecx = normalize(h, to_centre).await.1;
        let (p, n) = (f3(h, point), f3(h, nearest));
        let (dz, dy, dx) = (p[2] - n[2], p[1] - n[1], p[0] - n[0]);
        let squared = dz * dz + dy * dy + dx * dx;
        if h.f32_at(CLOSE) > squared {
            for k in 0..3u32 {
                let back = 0.0f32 - h.f32_at(vector.wrapping_add(4 * k));
                let v = h.f32_at(to_centre.wrapping_add(4 * k)) + back;
                h.put_f32(vector.wrapping_add(4 * k), back);
                h.put_f32(to_centre.wrapping_add(4 * k), v);
            }
        } else {
            for k in 0..3u32 {
                let v = h.f32_at(to_centre.wrapping_add(4 * k)) + h.f32_at(to_near.wrapping_add(4 * k));
                h.put_f32(to_centre.wrapping_add(4 * k), v);
            }
            ecx = normalize(h, to_centre).await.1;
        }
    }

    // `d7754`: the cone, then the falloff.
    let one = h.f32_at(IMAGE_ONE);
    let mut outside = false;
    if !(h.field(def, Jpt::DAMAGE_OUTER_CONE_ANGLE) == 0.0) {
        let a = h.field(record, DamageRecord::CONE_DIRECTION);
        let (x, y, z) = (f64::from(a[0]), f64::from(a[1]), f64::from(a[2]));
        let off = (f64::from(one) - (x * x + y * y + z * z)).abs();
        if !(off > f64::from(h.f32_at(IMAGE_EPSILON))) {
            let n = f3(h, to_near);
            let dot = a[2] * n[2] + a[1] * n[1] + a[0] * n[0];
            let low = h.f32_at(MINUS_ONE);
            let clamped = if low > dot { low } else if dot > one { one } else { dot };
            let r = h.call("damage area arc cosine 322bd8", GuestCall::new(ARC_COSINE).st(f80_from_f32(clamped))).await;
            ecx = r.ecx;
            let angle = f32_from_f80(r.st0.unwrap_or_else(|| panic!("damage area: arc cosine 322bd8 left nothing in st(0)")));
            let inner = f64::from(h.field(def, Jpt::DAMAGE_INNER_CONE_ANGLE)) + f64::from(h.f32_at(IMAGE_EPSILON));
            if !(inner > f64::from(angle)) {
                let cone = h.field(def, Jpt::DAMAGE_OUTER_CONE_ANGLE);
                if cone > angle {
                    let inner = h.field(def, Jpt::DAMAGE_INNER_CONE_ANGLE);
                    let w = one - (angle - inner) / (cone - inner);
                    let w = if 0.0 > w { 0.0 } else if w > one { one } else { w };
                    h.set_field(record, DamageRecord::MULTIPLIER, w);
                } else {
                    outside = true;
                }
            }
        }
    }
    let (weight, clamped) = if outside {
        (0.0f32, true)
    } else {
        let [from, to] = h.field(def, Jpt::RADIUS);
        let range = to - from;
        let mut w = one;
        if range > 0.0 {
            w = one - (h.field(record, DamageRecord::DISTANCE) - from) / range;
            if 0.0 > w {
                h.set_field(e, slot::FLAG, 1);
                w = 0.0;
            } else if w > one {
                w = one;
            }
        }
        (w, h.field(e, slot::FLAG) != 0)
    };
    h.set_field(record, DamageRecord::FALLOFF, weight);
    h.set_field(record, DamageRecord::WEIGHT, weight);
    if clamped {
        let flags = h.field(record, DamageRecord::FLAGS) | FALLOFF_CLAMPED;
        h.set_field(record, DamageRecord::MULTIPLIER, 0.0);
        h.set_field(record, DamageRecord::FLAGS, flags);
    }
    if h.field(def, Jpt::FLAGS) & KEEPS_SHARE == 0 {
        h.set_field(record, DamageRecord::SHARE, weight);
    }
    if h.field(def, Jpt::SHAKE_RADIUS) > 0.0 {
        let lookup = h.call("damage area lookup badc0", GuestCall::new(LOOKUP).eax(object).args([UNITS])).await;
        ecx = lookup.ecx;
        let found = lookup.eax;
        let v = if found != 0 && h.field(kind_part(found), UnitPart::PLAYER).0 != u32::MAX {
            let q = h.field(record, DamageRecord::DISTANCE) / h.field(def, Jpt::SHAKE_RADIUS);
            one - if 0.0 > q { 0.0 } else if q > one { one } else { q }
        } else {
            0.0
        };
        h.set_field(record, DamageRecord::WEIGHT, v);
    }
    let close = h.field(def, Jpt::EMP_RADIUS) > h.field(record, DamageRecord::DISTANCE);
    h.set_field(record, DamageRecord::EMP, close as u8);
    if !(weight > 0.0) && !close && !(h.field(record, DamageRecord::WEIGHT) > 0.0) {
        return true;
    }

    // `d7961`: the hit.
    let mut esi = def;
    if walk as u8 == 0 {
        // `d6f90` runs as Rust, entered below the frame and the record.
        esi = nearest;
        let (blocked, cast_ecx) = area_test::blocked_regs(h, below(e.wrapping_sub(FRAME), 1), object, nearest, record).await;
        if blocked & 0xff != 0 {
            return false;
        }
        ecx = cast_ecx;
    }
    if h.mode() != MODE_SILENT {
        let c = GuestCall::new(INSTANCE).eax(object).ecx(ecx).esi(esi)
            .args([record, object, u32::MAX, u32::MAX, u32::MAX, 0]);
        h.call("damage area instance d7b80", c).await;
        if marked {
            let flags = h.field(record, DamageRecord::FLAGS) | MARKED;
            h.set_field(record, DamageRecord::FLAGS, flags);
        }
        if info != 0 && h.field(info, Information::FLAGS) & PASSES_TO_CHILDREN != 0 {
            let child = h.field(body, ObjectCore::FIRST_CHILD).0;
            if child != u32::MAX {
                area_object(h, e.wrapping_sub(CHILD_DELTA), record, child, 1).await;
            }
        }
    } else {
        player_damage(h, e, record, object, body).await;
    }
    true
}

/// `d7992`: in mode 4, a unit with a player is told (`153d10`) the
/// record's tag, the block at `e-0c` (all ones, a word of all ones, a zero
/// word) and the body's aim reversed at `e-18`, at full scale.
async fn player_damage<H: Callout + Send>(h: &mut H, e: u32, record: u32, object: u32, body: u32) {
    if (1u32 << (h.field(body, ObjectCore::BODY_KIND) & 31)) & UNITS == 0 {
        return;
    }
    let tag = h.field(record, DamageRecord::DEFINITION);
    if tag == u32::MAX {
        return;
    }
    let b = h.body(Datum(object));
    if h.call("damage area player 14de90", GuestCall::new(PLAYER_OF).eax(object)).await.eax == u32::MAX {
        return;
    }
    let player = h.call("damage area player 14de90", GuestCall::new(PLAYER_OF).eax(object)).await.eax;
    let row = h.field(h.read_u32(PLAYERS), PLAYER_DATA).wrapping_add((player & 0xffff).wrapping_mul(PlayerRow::SIZE));
    let word = h.field(row, PlayerRow::DAMAGE_WORD) as i32 as u32;
    if word == u32::MAX {
        return;
    }
    let (direction, source) = (e.wrapping_sub(below_e::DIRECTION), e.wrapping_sub(below_e::SOURCE));
    h.write_u32(direction.wrapping_add(4), 0);
    h.write_u32(direction.wrapping_add(8), 0);
    let v = h.field(kind_part(b), UnitPart::AIM).map(|c| 0.0f32 - c);
    h.put_f32(direction, v[0]);
    h.write_u32(source, u32::MAX);
    h.write_u32(source.wrapping_add(4), u32::MAX);
    h.write_u16(source.wrapping_add(8), 0xffff);
    h.write_u16(source.wrapping_add(0xa), 0);
    h.put_f32(direction.wrapping_add(4), v[1]);
    h.put_f32(direction.wrapping_add(8), v[2]);
    let c = GuestCall::new(PLAYER_DAMAGE).args([word, tag, source, direction, ONE_BITS, ONE_BITS, 0]);
    h.call("damage area player damage 153d10", c).await;
}
