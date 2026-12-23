//! The vehicle's contact gather `205be0`, as a typed kernel
//! (docs/engine/sim-objects/object-update-bodies-units.md, "Vehicle contact gather"),
//! transcribed from `h2 disasm`. Every guest callee stays one [`Callout`]
//! with the registers and stack arguments retail sets; the frame is
//! retail's, so a callee handed a pointer into it (the velocity, the marker
//! block, the shape's vector block) sees what retail wrote there.
//!
//! `205be0 (stack: buffer, object) -> al`; `ret 8`. `al` is whether the
//! gather ran: none when the body has no physics row (`+b4` none), the
//! definition's `+2ac` has bit 0 set or the row's count (`+74`) is not
//! positive. The buffer it fills (`buffer` below):
//!
//! | At | Holds |
//! |---|---|
//! | `+0`, `+4` | the object and the definition's `+2ac` address |
//! | `+8` | the world matrix (`ba160`, `0x34` bytes) |
//! | `+60` | the rigid body's `+70`, `+74`, `+78` (as three words, `+60` first) |
//! | `+6c`, `+70` | the row's value `1d0bb0` answers; zero |
//! | `+74` | the driver's throttle (`+1b0`) |
//! | `+80` | the throttle in the matrix's frame, made unit (`30bf0`) |
//! | `+8c` | zero |
//! | `+90`.. | `count * 0xa8` zero bytes, then `count` entries of `0xa8` bytes from `+c4 - 0x34` (the matrix, the marker's position at `+0`, a vector at `+50`, a flag byte at `+4d`), `count` the definition's `+2e8` |
//! | `+b10`.. | `count2 * 0xd8` zero bytes, then `count2` entries from `+b44 - 0x34` (the matrix, the position at `+0`, bytes at `+4e` and `+7f`), `count2` the definition's `+2f0` |
//!
//! The row's own markers (`b8d30`) give each entry its position. The frame
//! is `0xa8` bytes of locals and four saved registers below them; `t` is
//! `ESP` after the `sub`, and a retail `[esp + x]` is `t + x - d` with `d`

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Vehi, VehiAntiGravityPoints, VehiFrictionPoints, VehiPhantomShapes};

use crate::callout::Callout;
use crate::damage::guest::{GuestMem, ONE};
use crate::fields::{Fields, kind_part};
use crate::object_core::{ObjectCore, PhysicsBodyEntry};
pub use crate::object_core::PhysicsComponent;
use crate::sse::Sse;
use crate::unit_part::UnitPart;
use crate::vehicle::VehiclePart;

const NONE: u32 = u32::MAX;

/// Bytes of locals; the saved registers lie below `t`.
pub const FRAME_BYTES: u32 = 0xa8;
/// Bytes of the saved registers `esi`, `edi`, `ebp` and `ebx`.
pub const SAVED_BYTES: u32 = 0x10;

/// The guest functions the gather calls.
pub mod callee {
    /// `ba1d0 (eax: object, ecx: &linear; stack: &angular)`: the root's
    /// velocities.
    pub const ROOT_VELOCITY: u32 = 0x000b_a1d0;
    /// `1d0b20 (ecx: row, esi: out)`: prepares the physics row.
    pub const ROW_PREPARE: u32 = 0x001d_0b20;
    /// `1d0bb0 (ecx: row) -> xmm0`: the row's value, the buffer's mass.
    pub const ROW_VALUE: u32 = 0x001d_0bb0;
    /// `ba160 (eax: object; stack: &matrix)`: the object's world matrix.
    pub const WORLD_MATRIX: u32 = 0x000b_a160;
    /// `30bf0 (eax: &vector)`: makes a vector a unit.
    pub const NORMALIZE: u32 = 0x0003_0bf0;
    /// `b8d30 (ecx: object, ebx: &block; stack: object, marker, 1)`: finds
    /// a marker on the object's model.
    pub const FIND_MARKER: u32 = 0x000b_8d30;
    /// `1cfac0 (eax: &matrix, ecx: row)`: finishes the row.
    pub const ROW_FINISH: u32 = 0x001c_fac0;
    /// `1cfb90 (eax: &block, ecx: &matrix, esi: row)`: places the row's
    /// shape.
    pub const ROW_PLACE: u32 = 0x001c_fb90;
}

/// The guest globals the gather reads.
pub mod global {
    /// The pointer to the table of physics components
    /// ([`super::PhysicsComponent`], `0xa0` bytes each, its data at
    /// [`super::COMPONENT_DATA`]).
    pub const COMPONENTS: u32 = guest_layout::points::PHYSICS_COMPONENTS.base;
}
use callee::*;
use global::*;

/// Where the components' data pointer sits in the table.
pub const COMPONENT_DATA: u32 = guest_layout::DatumArray::DATA.offset;

/// Bytes between the entries of a component's holder of bodies.
pub const BODY_ENTRY_SIZE: u32 = PhysicsBodyEntry::SIZE;
/// Where an entry of the holder points at its body (`+40`).
pub const BODY_ENTRY_BODY: u32 = PhysicsBodyEntry::BODY.offset;
/// Where a body points at its rigid body (`+3c`).
pub const BODY_RIGID: u32 = 0x3c;
/// A body's byte that is set for a fixed body (`+40`).
pub const BODY_FIXED: u32 = 0x40;

/// The record of the physics component `handle` names (its low 16 bits
/// index the table).
pub fn physics_component<H: GuestMem + ?Sized>(h: &H, handle: u32) -> u32 {
    let data = h.read_u32(h.read_u32(COMPONENTS).wrapping_add(COMPONENT_DATA));
    PhysicsComponent::address(data, handle)
}

/// The vehicle's definition, from the buffer's address of its physics
/// flags (`+2ac`).
pub fn buffer_definition<H: GuestMem + ?Sized>(h: &H, buffer: u32) -> u32 {
    h.field(buffer, ContactBuffer::PHYSICS_FLAGS).wrapping_sub(Vehi::VEHICLE_PHYSICS_FLAGS.offset)
}

/// Where the anti-gravity points start in the buffer.
pub const HOVER_POINTS: u32 = 0x90;
/// Where the friction contacts start in the buffer.
pub const FRICTION_CONTACTS: u32 = 0xb10;

guest_layout::layout! {
    /// The contact buffer the gather fills and the vehicle physics types and
    /// the contact solver read (the table above).
    pub struct ContactBuffer: 0x90 {
        /// The object.
        OBJECT object @ 0x00: u32,
        /// The address of the definition's physics flags (`+2ac`).
        PHYSICS_FLAGS physics_flags @ 0x04: u32,
        /// The world matrix (`ba160`).
        MATRIX matrix @ 0x08: [u32; 13],
        /// The rigid body's `+70`, `+74`, `+78`: the centre the contacts measure from.
        CENTRE centre @ 0x60: [u32; 3],
        /// The rigid body's mass: what `1d0bb0` answers (one over the
        /// body's inverse mass).
        MASS mass @ 0x6c: f32,
        /// Zero from the gather; a tread's friction slides it by the force's
        /// length along the tread's direction.
        SLIDE slide @ 0x70: f32,
        /// The driver's throttle (the unit part's: forward, left, up); the
        /// anti-gravity points read its first two as the lean.
        THROTTLE throttle @ 0x74: [f32; 3],
        /// The throttle in the matrix's frame, made unit.
        LOCAL_DIRECTION local_direction @ 0x80: [f32; 3],
        /// Zero; the anti-gravity tilt scales by it.
        CLEARED_8C cleared_8c @ 0x8c: u32,
    }
}

guest_layout::layout! {
    /// The block [`callee::FIND_MARKER`] fills.
    pub struct MarkerBlock: 0x6c {
        /// A word the callee sets; the gather's flag byte is one when it
        /// is zero.
        STATUS status @ 0x00: u16,
        /// The marker's vector (a point's second vector).
        VECTOR vector @ 0x2c: [u32; 3],
        /// The marker's position.
        POSITION position @ 0x60: [f32; 3],
    }
}

guest_layout::layout! {
    /// One anti-gravity point of the buffer (one per row of the
    /// definition's anti-gravity block), filled by the gather and the
    /// contact forces.
    pub struct HoverPoint: 0xa8 {
        /// The world matrix, copied.
        MATRIX matrix @ 0x00: [u32; 13],
        /// The matrix's up axis.
        UP up @ 0x1c: [f32; 3],
        /// The marker's position.
        POSITION position @ 0x34: [f32; 3],
        /// The position from the buffer's centre.
        OFFSET offset @ 0x40: [f32; 3],
        /// The point's velocity: the linear velocity plus `w x r`.
        VELOCITY velocity @ 0x4c: [f32; 3],
        /// The point's force, the lift added to it.
        FORCE force @ 0x58: [f32; 3],
        /// The torque of the force about the centre (`r x f`).
        TORQUE torque @ 0x64: [f32; 3],
        /// One when the probe hit ground under the hover band.
        HIT hit @ 0x80: u8,
        /// One when the marker was found: the point may probe.
        MARKER_FOUND marker_found @ 0x81: u8,
        /// The marker's second vector (its `y` is the tilt's lever).
        MARKER_VECTOR marker_vector @ 0x84: [u32; 3],
        /// The lift under the hover band.
        LIFT lift @ 0x90: [f32; 3],
        /// A factor the spring is scaled by.
        SPRING_SCALE spring_scale @ 0x9c: f32,
        /// How deep the ripple goes; above zero it ripples.
        RIPPLE ripple @ 0xa0: f32,
        /// The spring's share, set by a hit.
        SHARE share @ 0xa4: f32,
    }
}

guest_layout::layout! {
    /// One friction contact of the buffer (one per row of the definition's
    /// friction block), filled by the gather, the vehicle physics types and
    /// the contact forces.
    pub struct FrictionContact: 0xd8 {
        /// The world matrix, copied; a wheel's steering rewrites its basis.
        MATRIX matrix @ 0x00: [u32; 13],
        /// The matrix's scale.
        SCALE scale @ 0x00: f32,
        /// The matrix's basis (forward, left, up), nine words.
        BASIS basis @ 0x04: [u32; 9],
        /// The matrix's forward axis: the direction the contact rolls.
        FORWARD forward @ 0x04: [f32; 3],
        /// The matrix's position.
        MATRIX_POSITION matrix_position @ 0x28: [f32; 3],
        /// The marker's position.
        POSITION position @ 0x34: [f32; 3],
        /// The position from the buffer's centre.
        OFFSET offset @ 0x40: [f32; 3],
        /// The velocity at the contact.
        VELOCITY velocity @ 0x4c: [f32; 3],
        /// The friction's force, then the sum of the contact's forces.
        FORCE force @ 0x58: [f32; 3],
        /// The torque of the force about the centre (`r x f`).
        TORQUE torque @ 0x64: [f32; 3],
        /// One when the contact stands on moving ground.
        MOVING_GROUND moving_ground @ 0x70: u8,
        /// The ground's velocity.
        GROUND_VELOCITY ground_velocity @ 0x74: [f32; 3],
        /// One once the contact was deep enough to take friction.
        PRESSED pressed @ 0x80: u8,
        /// One when the friction slid.
        SLIDING sliding @ 0x81: u8,
        /// One when the row brakes and the vehicle's state bit 5 is set (a flag
        /// the gather sets): the friction takes the braking limits.
        BRAKING braking @ 0x82: u8,
        /// A mark the wheels make while coasting.
        COASTING coasting @ 0x83: u8,
        /// How deep the contact is under the ground.
        DEPTH depth @ 0x84: f32,
        /// The spring's push along the normal.
        SPRING spring @ 0x88: f32,
        /// The speed the contact rolls at: a tread's, a wheel's spin.
        SPIN spin @ 0x8c: f32,
        /// The slide speed.
        SLIDE_SPEED slide_speed @ 0x90: f32,
        /// The spring's force: its push along the normal.
        NORMAL_FORCE normal_force @ 0x94: [f32; 3],
        /// The ground's normal.
        NORMAL normal @ 0xa0: [f32; 3],
        /// All ones when the contact's record had a hit.
        RECORDED recorded @ 0xac: u32,
        /// The ground's material.
        MATERIAL material @ 0xb0: u16,
        /// One when the contact's holds are released (a flag the gather
        /// sets).
        RELEASED released @ 0xb3: u8,
    }
}

guest_layout::layout! {
    /// The gather's frame (`ESP` after the `sub`, `t` below). Several slots
    /// hold one value and then another; each name is one of them.
    pub struct Frame: 0xa8 {
        /// The second array's destination (the point's position).
        SECOND_POINT second_point @ 0x00: u32,
        /// The first array's row offset.
        FIRST_OFFSET first_offset @ 0x00: u32,
        /// The first array's destination (the point's position).
        FIRST_POINT first_point @ 0x04: u32,
        /// The second array's row offset.
        SECOND_OFFSET second_offset @ 0x04: u32,
        /// The address of the definition's physics flags.
        PHYSICS_FLAGS physics_flags @ 0x08: u32,
        /// The object's header displacement, then the loops' counter.
        HEADER_OFFSET header_offset @ 0x0c: u32,
        POINT_INDEX point_index @ 0x0c: u32,
        /// The object's body.
        BODY body @ 0x10: u32,
        /// The physics component's record.
        COMPONENT component @ 0x14: u32,
        /// The friction row the second array is on.
        ROW row @ 0x18: u32,
        /// The body's region records.
        RECORDS records @ 0x1c: u32,
        /// The root's velocity ([`callee::ROOT_VELOCITY`]'s linear out).
        VELOCITY velocity @ 0x20: [f32; 3],
        /// The shape's block the row is placed with.
        SHAPE_BLOCK shape_block @ 0x20: [u32; 6],
        /// The marker block [`callee::FIND_MARKER`] fills.
        MARKER marker @ 0x38: [u8; 0x6c],
    }
}

/// `n` zero bytes from `at` (`rep stosd` then `rep stosb`).
fn zero<H: GuestMem + ?Sized>(h: &mut H, at: u32, n: u32) {
    for i in 0..n >> 2 {
        h.write_u32(at.wrapping_add(4 * i), 0);
    }
    for i in 0..n & 3 {
        h.write_u8(at.wrapping_add(n & !3).wrapping_add(i), 0);
    }
}

/// `205be0`; the `al` it answers. `entry` is the callee's `ESP` at its
/// first instruction.
pub async fn gather<H: Callout>(h: &mut H, entry: u32, buffer: u32, object: u32) -> u8 {
    // `sub esp, 0a8h`; four registers are pushed below.
    let t = entry.wrapping_sub(FRAME_BYTES);
    h.enter(t.wrapping_sub(SAVED_BYTES));
    let marker_block = Frame::MARKER.at(t);

    h.set_field(t, Frame::HEADER_OFFSET, (object & 0xffff).wrapping_mul(12));
    let body = h.body(Datum(object));
    let def = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    h.set_field(t, Frame::BODY, body);
    let handle = h.field(body, ObjectCore::PHYSICS);
    let flags_at = Vehi::VEHICLE_PHYSICS_FLAGS.at(def);
    h.set_field(t, Frame::PHYSICS_FLAGS, flags_at);
    if handle == NONE {
        return 0;
    }
    let component = physics_component(h, handle);
    h.set_field(t, Frame::COMPONENT, component);
    if h.field(def, Vehi::VEHICLE_PHYSICS_FLAGS) as u8 & 1 != 0 || h.field(component, PhysicsComponent::COUNT) <= 0 {
        return 0;
    }

    // The root's throttle, the rigid body's centre and the world matrix.
    h.call(
        "gather velocity ba1d0",
        GuestCall::new(ROOT_VELOCITY).eax(object).ecx(Frame::VELOCITY.at(t)).args([0]),
    )
    .await;
    h.call(
        "gather row prepare 1d0b20",
        GuestCall::new(ROW_PREPARE).eax(0).ecx(component).esi(buffer.wrapping_add(0x3c)),
    )
    .await;
    let bodies = h.read_u32(h.field(component, PhysicsComponent::BODIES).wrapping_add(BODY_ENTRY_BODY));
    let rigid = h.read_u32(bodies.wrapping_add(BODY_RIGID));
    let centre = [0x70u32, 0x74, 0x78].map(|o| h.read_u32(rigid.wrapping_add(o)));
    for (k, v) in centre.into_iter().enumerate() {
        h.set_element(buffer, ContactBuffer::CENTRE, k as u32, v);
    }
    h.set_field(buffer, ContactBuffer::OBJECT, object);
    h.set_field(buffer, ContactBuffer::PHYSICS_FLAGS, flags_at);
    let mass = h.call("gather row value 1d0bb0", GuestCall::new(ROW_VALUE).eax(0).ecx(component)).await.xmm0 as u32;
    h.set_field(buffer, ContactBuffer::MASS, f32::from_bits(mass));
    h.set_field(buffer, ContactBuffer::SLIDE, 0.0);
    let matrix = ContactBuffer::MATRIX.at(buffer);
    h.call(
        "gather world matrix ba160",
        GuestCall::new(WORLD_MATRIX).eax(object).args([matrix]),
    )
    .await;

    // The throttle in the matrix's frame, scaled when the matrix's first
    // word is not one.
    let local = ContactBuffer::LOCAL_DIRECTION.at(buffer);
    {
        let mut s = Sse::new();
        let matrix_word = |h: &H, i: u32| f32::from_bits(h.element(buffer, ContactBuffer::MATRIX, i));
        let (m0, one) = (matrix_word(h, 0), h.f32_at(ONE));
        let [mut x0, mut x1, mut x2] = [0, 1, 2].map(|i| h.element(t, Frame::VELOCITY, i));
        if s.differs(m0, one) {
            let r = s.div(one, m0);
            x0 = s.mul(x0, r);
            x1 = s.mul(x1, r);
            x2 = s.mul(x2, r);
        }
        let (a, b) = (s.mul(matrix_word(h, 3), x2), s.mul(matrix_word(h, 2), x1));
        let sum = s.add(a, b);
        let c = s.mul(matrix_word(h, 1), x0);
        let r0 = s.add(sum, c);
        let (a, b) = (s.mul(matrix_word(h, 6), x2), s.mul(matrix_word(h, 5), x1));
        let sum = s.add(a, b);
        let c = s.mul(matrix_word(h, 4), x0);
        let r1 = s.add(sum, c);
        let a = s.mul(matrix_word(h, 9), x2);
        let b = s.mul(matrix_word(h, 8), x1);
        let c = s.mul(matrix_word(h, 7), x0);
        let sum = s.add(a, b);
        let r2 = s.add(sum, c);
        h.set_element(buffer, ContactBuffer::LOCAL_DIRECTION, 0, r0);
        h.set_element(buffer, ContactBuffer::LOCAL_DIRECTION, 1, r1);
        h.set_element(buffer, ContactBuffer::LOCAL_DIRECTION, 2, r2);
    }
    h.call("gather normalise 30bf0", GuestCall::new(NORMALIZE).eax(local)).await;

    h.set_field(buffer, ContactBuffer::CLEARED_8C, 0);
    let body_again = h.field(t, Frame::BODY);
    let part = kind_part(body_again);
    for i in 0..3 {
        let v = h.element(part, UnitPart::THROTTLE, i);
        h.set_element(buffer, ContactBuffer::THROTTLE, i, v);
    }
    // The cleared blocks.
    let hover_count = h.field(def, Vehi::ANTI_GRAVITY_POINTS_COUNT) as u32;
    zero(h, buffer.wrapping_add(HOVER_POINTS), hover_count.wrapping_mul(HoverPoint::SIZE));
    let friction_count = h.field(def, Vehi::FRICTION_POINTS_COUNT) as u32;
    zero(h, buffer.wrapping_add(FRICTION_CONTACTS), friction_count.wrapping_mul(FrictionContact::SIZE));

    // The body's records (`f6670`'s: `+11a` and a tenth of `+118`).
    let regions_size = i32::from(h.field(body, ObjectCore::REGIONS_SIZE) as i16);
    let regions_offset = i32::from(h.field(body, ObjectCore::REGIONS_OFFSET));
    let records = body
        .wrapping_add(regions_offset as u32)
        .wrapping_add(((regions_size / 10) as u32).wrapping_mul(2));
    h.set_field(t, Frame::RECORDS, records);
    h.set_field(t, Frame::POINT_INDEX, 0);

    // The first array: one marker per row of the definition's anti-gravity
    // block.
    let count = h.field(def, Vehi::ANTI_GRAVITY_POINTS_COUNT);
    if count > 0 {
        let (mut off, mut point, mut k) = (0u32, buffer.wrapping_add(HOVER_POINTS), 0i32);
        h.set_field(t, Frame::FIRST_OFFSET, off);
        h.set_field(t, Frame::FIRST_POINT, HoverPoint::POSITION.at(point));
        loop {
            let rows = h.field(def, Vehi::ANTI_GRAVITY_POINTS);
            let marker = h.field(rows.wrapping_add(off), VehiAntiGravityPoints::MARKER_NAME);
            h.call(
                "gather marker b8d30",
                GuestCall::new(FIND_MARKER).ecx(object & !0xff).ebx(marker_block).args([object, marker, 1]),
            )
            .await;
            let found = h.field(marker_block, MarkerBlock::STATUS) == 0;
            for i in 0..13 {
                let v = h.element(buffer, ContactBuffer::MATRIX, i);
                h.set_element(point, HoverPoint::MATRIX, i, v);
            }
            for i in 0..3 {
                let v = h.element(marker_block, MarkerBlock::POSITION, i);
                h.set_element(point, HoverPoint::POSITION, i, v);
                let v = h.element(marker_block, MarkerBlock::VECTOR, i);
                h.set_element(point, HoverPoint::MARKER_VECTOR, i, v);
            }
            h.set_field(point, HoverPoint::MARKER_FOUND, u8::from(found));
            point = point.wrapping_add(HoverPoint::SIZE);
            h.set_field(t, Frame::FIRST_POINT, HoverPoint::POSITION.at(point));
            k += 1;
            off = off.wrapping_add(VehiAntiGravityPoints::SIZE);
            h.set_field(t, Frame::POINT_INDEX, k as u32);
            h.set_field(t, Frame::FIRST_OFFSET, off);
            if k >= h.field(def, Vehi::ANTI_GRAVITY_POINTS_COUNT) {
                break;
            }
        }
    }

    // The second array: one marker per row of the friction block.
    h.set_field(t, Frame::POINT_INDEX, 0);
    let count = h.field(def, Vehi::FRICTION_POINTS_COUNT);
    if count > 0 {
        let (mut off, mut contact, mut k) = (0u32, buffer.wrapping_add(FRICTION_CONTACTS), 0i32);
        h.set_field(t, Frame::SECOND_OFFSET, off);
        h.set_field(t, Frame::SECOND_POINT, FrictionContact::POSITION.at(contact));
        loop {
            let rows = h.field(def, Vehi::FRICTION_POINTS);
            let row = rows.wrapping_add(off);
            let marker = h.field(row, VehiFrictionPoints::MARKER_NAME);
            h.set_field(t, Frame::ROW, row);
            h.call(
                "gather marker b8d30",
                GuestCall::new(FIND_MARKER).ecx(marker & !0xff).ebx(marker_block).args([object, marker, 1]),
            )
            .await;
            for i in 0..13 {
                let v = h.element(buffer, ContactBuffer::MATRIX, i);
                h.set_element(contact, FrictionContact::MATRIX, i, v);
            }
            for i in 0..3 {
                let v = h.element(marker_block, MarkerBlock::POSITION, i);
                h.set_element(contact, FrictionContact::POSITION, i, v);
            }
            let flags = h.field(row, VehiFrictionPoints::FLAGS);
            let on = flags >> 4 & 1 != 0
                && h.field(kind_part(h.field(t, Frame::BODY)), VehiclePart::STATE) >> 5 & 1 != 0;
            h.set_field(contact, FrictionContact::BRAKING, u8::from(on));
            let link = h.field(row, VehiFrictionPoints::REGION_INDEX) as u32;
            if flags >> 5 & 1 != 0 && link != NONE {
                let recs = h.field(t, Frame::RECORDS);
                let byte = h.read_u8(recs.wrapping_add(link.wrapping_mul(8)).wrapping_add(1)) as i8;
                if i16::from(byte) >= h.field(row, VehiFrictionPoints::DESTROYED_MODEL_STATE) as i16 {
                    h.set_field(contact, FrictionContact::RELEASED, 1);
                }
            }
            k += 1;
            off = off.wrapping_add(VehiFrictionPoints::SIZE);
            contact = contact.wrapping_add(FrictionContact::SIZE);
            h.set_field(t, Frame::SECOND_POINT, FrictionContact::POSITION.at(contact));
            h.set_field(t, Frame::POINT_INDEX, k as u32);
            h.set_field(t, Frame::SECOND_OFFSET, off);
            if k >= h.field(def, Vehi::FRICTION_POINTS_COUNT) {
                break;
            }
        }
    }

    // The row finished, then (with a shape that takes it) placed.
    h.call("gather row finish 1cfac0", GuestCall::new(ROW_FINISH).eax(matrix).ecx(component)).await;
    if h.field(def, Vehi::PHANTOM_SHAPES_COUNT) != 0 {
        let shape = h.field(def, Vehi::PHANTOM_SHAPES);
        if h.field(shape, VehiPhantomShapes::FLAGS) as u8 & 1 != 0 {
            let source = VehiPhantomShapes::X0.at(shape);
            for k in 0..6 {
                let v = h.read_u32(source.wrapping_add(4 * k));
                h.set_element(t, Frame::SHAPE_BLOCK, k, v);
            }
            h.call(
                "gather row place 1cfb90",
                GuestCall::new(ROW_PLACE).eax(Frame::SHAPE_BLOCK.at(t)).ecx(matrix).esi(component),
            )
            .await;
        }
    }
    1
}
