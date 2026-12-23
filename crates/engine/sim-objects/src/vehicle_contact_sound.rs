//! The vehicle's contact sound and slip update (retail `f6670`), as a typed
//! kernel (docs/engine/sim-objects/object-update-bodies-units.md, "Vehicle
//! contact effects"), transcribed from `h2 disasm`. Every guest callee stays
//! one [`Callout`] with the registers and stack arguments retail sets; the
//! frame is retail's ([`Frame`]), so a callee handed a pointer into it (the
//! contact iterator, the marker block, the sample point) sees what retail
//! wrote there.
//!
//! `contact_sound(object, sample_every_fourth)`; `ret 8`; the byte it
//! answers is whether the suspension sound played. The flag (retail's
//! second argument) turns on the every-fourth-tick sampling, the smoothing
//! and the sound, and is kept in [`VehiclePart::MOVER`] bit 0. A vehicle whose physics
//! flags have bit 0 set skips the walk. Otherwise the contact iterator
//! walks the body's contact points over its animation graph and regions;
//! for each one with a marker it samples a level (the ground under the
//! point, through the body's physics shape or a probe), keeps the largest
//! slip (`level - smoothed level`) and stores the new smoothed level per
//! point in [`VehiclePart::ANALOG`]. With `sample_every_fourth`, a point
//! samples only on every fourth tick and keeps its last sample otherwise.
//! After the walk the largest slip, scaled, plays the definition's
//! suspension sound on the object.

use guest_layout::Datum;
use guest_layout::entry::GuestCall;
use sim_tags::generated::layout::{Vehi, VehiFrictionPoints};

use crate::callout::Callout;
use crate::damage::guest::ONE;
use crate::fields::{Fields, kind_part};
use crate::object_core::ObjectCore;
use crate::scenery::AnimationBlock;
use crate::sse::Sse;
use crate::vehicle::VehiclePart;

const NONE: u32 = u32::MAX;

/// Bytes of the frame below the entry's `ESP`: `0xec` of locals and three
/// saved registers.
pub const FRAME_BYTES: u32 = 0xf8;

/// The guest functions the update calls.
pub mod callee {
    /// Steps the contact iterator; `al` is whether it has another point.
    pub const NEXT_CONTACT: u32 = 0x001d_ceb0;
    /// Finds the contact point's model marker.
    pub const FIND_MARKER: u32 = 0x000b_8d30;
    /// Tests a point against a physics shape.
    pub const SHAPE_TEST: u32 = 0x0018_2800;
    /// Probes the world under a point.
    pub const GROUND_PROBE: u32 = 0x0016_8f40;
    /// Quantises a value in `0..=1` to a byte.
    pub const QUANTISE: u32 = 0x0011_f470;
    /// Plays a sound on an object.
    pub const PLAY_SOUND: u32 = 0x0018_9060;
    /// Wakes the object.
    pub const WAKE: u32 = 0x000b_ba20;
}

/// The guest globals and image constants the update reads.
pub mod global {
    /// The game clock's pointer; its `+8` is the tick.
    pub const CLOCK: u32 = 0x0051_0c54;
    /// The physics shapes' pointer: rows of `0xa0` bytes at `[+44]`.
    pub const SHAPES: u32 = 0x0051_e9b8;
    /// The values [`super::callee::PLAY_SOUND`] is handed in `eax` and `ecx`.
    pub const SOUND_EAX: u32 = 0x0046_87a8;
    pub const SOUND_ECX: u32 = 0x0046_8788;
    /// `1/255`: a level byte to a fraction.
    pub const BYTE_TO_LEVEL: u32 = 0x0045_dbb4;
    /// `0.5`: the mean of the old and new levels.
    pub const HALF: u32 = 0x0045_dbbc;
    /// The slip below which no sound plays.
    pub const SLIP_FLOOR: u32 = 0x0044_ae90;
    /// The slip above the floor to the sound's scale.
    pub const SLIP_SCALE: u32 = 0x0045_e588;
}

use callee::*;
use global::*;

/// The probe's collision flags.
const PROBE_FLAGS: u32 = 0x8c2d;

guest_layout::layout! {
    /// The update's frame (`ESP` after the three saved registers): the
    /// locals retail keeps there and the contact iterator at `+5c`.
    pub struct Frame: 0xf8 {
        /// Whether the suspension sound played: the answer.
        PLAYED played @ 0x0e: u8,
        /// Whether any point's smoothed level changed: the object is woken.
        CHANGED changed @ 0x0f: u8,
        /// The point's sampled level.
        LEVEL level @ 0x10: f32,
        /// The largest slip so far.
        SLIP slip @ 0x14: f32,
        /// The far end of the point's span.
        SPAN_FAR span_far @ 0x18: f32,
        /// The point's previous smoothed level.
        SMOOTHED smoothed @ 0x1c: f32,
        /// The point's new smoothed level.
        NEW_SMOOTHED new_smoothed @ 0x20: f32,
        /// The vehicle's definition.
        DEFINITION definition @ 0x24: u32,
        /// The near end of the point's span.
        SPAN_NEAR span_near @ 0x28: f32,
        /// The sample point: the contact position moved along the body's up
        /// axis by the span's start.
        POINT point @ 0x2c: [f32; 3],
        /// The span's direction: down the body's up axis, the span's length.
        DIRECTION direction @ 0x38: [f32; 3],
        /// The shape test's answer: where along the direction it hit.
        HIT hit @ 0x44: f32,
        /// The body's region records the iterator reads.
        REGIONS regions @ 0x54: u32,
        /// The body's animation block.
        ANIMATION animation @ 0x58: u32,
    }
}

/// Where [`ContactIterator`] sits in [`Frame`].
const ITERATOR: u32 = 0x5c;

guest_layout::layout! {
    /// The contact iterator [`callee::NEXT_CONTACT`] steps, in the frame.
    pub struct ContactIterator: 0x9c {
        /// The point's marker name, none before the first step.
        MARKER marker @ 0x00: u32,
        /// The point's region name.
        REGION region @ 0x04: u32,
        /// The point's span: start, end and the end the near side takes.
        SPAN span @ 0x08: [f32; 3],
        /// The span a damaged region's point takes instead.
        DAMAGED_SPAN damaged_span @ 0x14: [f32; 3],
        /// The point's index, none before the first step.
        INDEX index @ 0x20: u32,
        /// Iterator state the guest keeps.
        STATE state @ 0x24: [u16; 4],
        /// The marker block [`callee::FIND_MARKER`] fills: nonzero when the
        /// marker was found on the model.
        MARKER_FOUND marker_found @ 0x2c: u16,
        /// The point's position.
        POSITION position @ 0x8c: [f32; 3],
    }
}

/// The update's effect on its frame and the body; the byte it answers.
pub async fn contact_sound<H: Callout>(h: &mut H, entry: u32, object: u32, sample_every_fourth: u32) -> u8 {
    let frame = entry.wrapping_sub(FRAME_BYTES);
    h.enter(frame);
    let sample_every_fourth = sample_every_fourth as u8 != 0;

    let body = h.body(Datum(object));
    let definition = h.definition(h.read_u32(body));
    let animation = body.wrapping_add(i32::from(h.field(body, ObjectCore::ANIMATION_MANAGER)) as u32);
    h.set_field(frame, Frame::PLAYED, 0);
    h.set_field(frame, Frame::DEFINITION, definition);
    h.set_field(frame, Frame::ANIMATION, animation);

    if h.field(definition, Vehi::VEHICLE_PHYSICS_FLAGS) as u8 & 1 == 0 {
        walk_contacts(h, frame, object, body, animation, sample_every_fourth).await;
    }

    let vehicle = kind_part(body);
    let mover = h.field(vehicle, VehiclePart::MOVER);
    h.set_field(vehicle, VehiclePart::MOVER, if sample_every_fourth { mover | 1 } else { mover & 0xfe });
    h.field(frame, Frame::PLAYED)
}

/// The walk over the contact points and the sound after it.
async fn walk_contacts<H: Callout>(h: &mut H, frame: u32, object: u32, body: u32, animation: u32, every_fourth: bool) {
    let iterator = frame.wrapping_add(ITERATOR);
    let definition = h.field(frame, Frame::DEFINITION);
    let regions_size = i32::from(h.field(body, ObjectCore::REGIONS_SIZE) as i16);
    let regions_offset = i32::from(h.field(body, ObjectCore::REGIONS_OFFSET));
    // `imul 66666667h; sar 2; add sign`: the signed division by ten.
    let regions = body
        .wrapping_add(regions_offset as u32)
        .wrapping_add(((regions_size / 10) as u32).wrapping_mul(2));
    let graph = h.definition(h.field(animation, AnimationBlock::STATE));

    h.set_field(iterator, ContactIterator::MARKER, NONE);
    h.set_field(iterator, ContactIterator::SPAN, [0.0; 3]);
    h.set_field(iterator, ContactIterator::INDEX, NONE);
    h.set_field(iterator, ContactIterator::STATE, [0xffff; 4]);
    h.set_field(frame, Frame::SLIP, 0.0);
    h.set_field(frame, Frame::REGIONS, regions);
    h.set_field(frame, Frame::CHANGED, 0);
    let mut more = next_contact(h, iterator, graph).await;

    while more {
        sample_contact(h, frame, object, body, definition, every_fourth).await;
        let animation = h.field(frame, Frame::ANIMATION);
        let graph = h.definition(h.field(animation, AnimationBlock::STATE));
        more = next_contact(h, iterator, graph).await;
    }

    let sound = h.field(h.field(frame, Frame::DEFINITION), Vehi::SUSPENSION_SOUND);
    if !sound.is_none() {
        let mut s = Sse::new();
        let (floor, slip) = (h.f32_at(SLIP_FLOOR), h.field(frame, Frame::SLIP));
        if s.above(slip, floor) && every_fourth {
            let over = s.sub(slip, floor);
            let scaled = s.mul(over, h.f32_at(SLIP_SCALE));
            let zero = 0.0f32;
            if s.above(zero, scaled) {
                h.set_field(frame, Frame::SLIP, zero);
            } else {
                let one = h.f32_at(ONE);
                h.set_field(frame, Frame::SLIP, one);
                if !s.above(scaled, one) {
                    h.set_field(frame, Frame::SLIP, scaled);
                }
            }
            let volume = h.read_u32(Frame::SLIP.at(frame));
            let (eax, ecx) = (h.read_u32(SOUND_EAX), h.read_u32(SOUND_ECX));
            // `f6af7`: `ebx` holds the sound, which the player reads (it hands
            // it to `189010` and `189340`).
            let call = GuestCall::new(PLAY_SOUND).eax(eax).ecx(ecx).ebx(sound.0).args([object, NONE, volume]);
            h.call("vehicle sound play 189060", call).await;
            h.set_field(frame, Frame::PLAYED, 1);
        }
    }
    if h.field(frame, Frame::CHANGED) != 0 {
        h.call("vehicle sound wake bba20", GuestCall::new(WAKE).eax(object)).await;
    }
}

/// Steps the iterator; whether it has another point.
async fn next_contact<H: Callout>(h: &mut H, iterator: u32, graph: u32) -> bool {
    let call = GuestCall::new(NEXT_CONTACT).eax(iterator).edx(graph);
    h.call("vehicle sound iterator 1dceb0", call).await.eax & 0xff != 0
}

/// One point of the walk: its previous smoothed level, and the rest once
/// its marker is found on the model.
async fn sample_contact<H: Callout>(h: &mut H, frame: u32, object: u32, body: u32, definition: u32, every_fourth: bool) {
    let iterator = frame.wrapping_add(ITERATOR);
    let vehicle = kind_part(body);
    let index = h.field(iterator, ContactIterator::INDEX);
    let (one, byte_to_level) = (h.f32_at(ONE), h.f32_at(BYTE_TO_LEVEL));
    let mut s = Sse::new();

    let byte = h.element(vehicle, VehiclePart::ANALOG, index);
    let smoothed = if byte == 0xff { one } else { s.mul(f32::from(byte), byte_to_level) };
    let marker = h.field(iterator, ContactIterator::MARKER);
    h.set_field(frame, Frame::SMOOTHED, smoothed);
    let marker_block = ContactIterator::MARKER_FOUND.at(iterator);
    let call = GuestCall::new(FIND_MARKER)
        .ecx(object & !0xff)
        .ebx(marker_block)
        .args([object, marker, 1]);
    let found = h.call("vehicle sound marker b8d30", call).await.eax;
    if found as u16 == 1 && marker != 0 {
        update_level(h, frame, object, body, definition, every_fourth, index).await;
    }
}

/// A point whose marker was found: the sample point and direction, the
/// level (sampled now or kept), the slip, and the new smoothed level.
async fn update_level<H: Callout>(
    h: &mut H,
    frame: u32,
    object: u32,
    body: u32,
    definition: u32,
    every_fourth: bool,
    index: u32,
) {
    let iterator = frame.wrapping_add(ITERATOR);
    let vehicle = kind_part(body);
    let (one, byte_to_level) = (h.f32_at(ONE), h.f32_at(BYTE_TO_LEVEL));

    // A point whose friction point's region is damaged past its destroyed
    // model state takes the damaged span.
    let damaged = region_damaged(h, frame, definition);
    let span = if damaged { ContactIterator::DAMAGED_SPAN } else { ContactIterator::SPAN };
    let [start, end, near] = std::array::from_fn(|k| h.f32_at(span.at(iterator).wrapping_add(4 * k as u32)));
    h.set_field(frame, Frame::SPAN_NEAR, near);
    let marker_found = h.field(iterator, ContactIterator::MARKER_FOUND) != 0;

    // The point `position + up * start` and the direction `-(end) * up`.
    let mut s = Sse::new();
    let [px, py, pz] = h.field::<[u32; 3]>(iterator, retyped(ContactIterator::POSITION));
    h.write_u32(Frame::POINT.at(frame), px);
    h.write_u32(Frame::POINT.at(frame).wrapping_add(4), py);
    let [ux, uy, uz] = h.field::<[u32; 3]>(body, retyped(ObjectCore::UP));
    h.set_field(frame, Frame::SPAN_FAR, end);
    let direction = Frame::DIRECTION.at(frame);
    h.write_u32(direction, ux);
    let mut dx = h.f32_at(direction);
    h.write_u32(Frame::POINT.at(frame).wrapping_add(8), pz);
    let mut dy;
    {
        let point = Frame::POINT.at(frame);
        let m = s.mul(dx, start);
        let x = s.add(m, h.f32_at(point));
        h.write_u32(direction.wrapping_add(4), uy);
        h.put_f32(point, x);
        dy = h.f32_at(direction.wrapping_add(4));
        let m = s.mul(dy, start);
        let y = s.add(m, h.f32_at(point.wrapping_add(4)));
        h.write_u32(direction.wrapping_add(8), uz);
        h.put_f32(point.wrapping_add(4), y);
        let dz = h.f32_at(direction.wrapping_add(8));
        let m = s.mul(dz, start);
        let z = s.add(m, h.f32_at(point.wrapping_add(8)));
        h.put_f32(point.wrapping_add(8), z);
        let neg = s.sub(0.0, h.field(frame, Frame::SPAN_FAR));
        dx = s.mul(dx, neg);
        dy = s.mul(dy, neg);
        let dz = s.mul(dz, neg);
        h.set_field(frame, Frame::DIRECTION, [dx, dy, dz]);
    }

    let level: f32;
    if marker_found {
        h.set_field(frame, Frame::LEVEL, 0.0);
        level = h.field(frame, Frame::LEVEL);
    } else {
        let mut keep_sample = false;
        if every_fourth {
            let clock = h.read_u32(CLOCK);
            let tick = h.read_u32(clock.wrapping_add(8)).wrapping_add(index) as i32;
            // `and 80000003h; jns; dec; or -4; inc`: the signed remainder.
            keep_sample = tick % 4 != 0;
        }
        if keep_sample {
            let byte = h.element(vehicle, VehiclePart::SAMPLED_LEVELS, index);
            if byte == 0xff {
                level = one;
            } else {
                let v = s.mul(f32::from(byte), byte_to_level);
                h.set_field(frame, Frame::LEVEL, v);
                level = h.field(frame, Frame::LEVEL);
            }
        } else {
            let sampled = sample_ground(h, frame, object, body).await;
            h.set_field(frame, Frame::LEVEL, sampled);
            let q = quantise(h, h.read_u32(Frame::LEVEL.at(frame))).await;
            h.set_element(vehicle, VehiclePart::SAMPLED_LEVELS, index, q);
            level = h.field(frame, Frame::LEVEL);
        }
    }

    // The slip, `level - smoothed`; the largest is kept.
    let mut s = Sse::new();
    let smoothed = h.field(frame, Frame::SMOOTHED);
    let slip = s.sub(level, smoothed);
    if s.above(slip, h.field(frame, Frame::SLIP)) {
        h.set_field(frame, Frame::SLIP, slip);
    }
    let mut next = level;
    if every_fourth {
        let sum = s.add(level, smoothed);
        next = s.mul(sum, h.f32_at(HALF));
    }
    h.set_field(frame, Frame::NEW_SMOOTHED, next);
    let q = quantise(h, h.read_u32(Frame::NEW_SMOOTHED.at(frame))).await;
    if h.element(vehicle, VehiclePart::ANALOG, index) != q {
        h.set_field(frame, Frame::CHANGED, 1);
        h.set_element(vehicle, VehiclePart::ANALOG, index, q);
    }
}

/// Whether the definition's friction point for the iterator's region names
/// a region whose damage state (in the body's region records) has reached
/// the point's destroyed model state.
fn region_damaged<H: Callout>(h: &H, frame: u32, definition: u32) -> bool {
    let iterator = frame.wrapping_add(ITERATOR);
    let count = h.field(definition, Vehi::FRICTION_POINTS_COUNT);
    if count <= 0 {
        return false;
    }
    let points = h.field(definition, Vehi::FRICTION_POINTS);
    let region = h.field(iterator, ContactIterator::REGION);
    for k in 0..count as u32 {
        let point = points.wrapping_add(VehiFrictionPoints::SIZE * k);
        let index = h.field(point, VehiFrictionPoints::REGION_INDEX) as u32;
        if h.field(point, VehiFrictionPoints::REGION_NAME) == region && index != NONE {
            let regions = h.field(frame, Frame::REGIONS);
            let state = h.read_u8(regions.wrapping_add(index.wrapping_mul(8)).wrapping_add(1)) as i8;
            return i16::from(state) >= h.field(point, VehiFrictionPoints::DESTROYED_MODEL_STATE) as i16;
        }
    }
    false
}

/// The `0..=1` value whose bits are `bits`, quantised to a byte.
async fn quantise<H: Callout>(h: &mut H, bits: u32) -> u8 {
    let call = GuestCall::new(QUANTISE).args([0, 1.0f32.to_bits(), bits]);
    h.call("vehicle sound quantise 11f470", call).await.eax as u8
}

/// A fresh level for the sample point: through the body's physics shape
/// when it has a live one that the point hits (the fraction along the span,
/// clamped to `0..=1`), else one when the ground probe hits and zero when
/// it does not.
async fn sample_ground<H: Callout>(h: &mut H, frame: u32, object: u32, body: u32) -> f32 {
    let point = Frame::POINT.at(frame);
    let physics = h.field(body, ObjectCore::PHYSICS);
    if physics != NONE {
        let table = h.read_u32(h.read_u32(SHAPES).wrapping_add(0x44));
        let row = table.wrapping_add((physics & 0xffff).wrapping_mul(0xa0));
        let live = h.read_u32(row.wrapping_add(4)) >> 5 & 1 != 0;
        let shape = h.read_u32(row.wrapping_add(0x9c));
        if live && shape != 0 {
            let call = GuestCall::new(SHAPE_TEST).eax(point).edx(NONE).esi(shape);
            let hit = h.call("vehicle sound shape 182800", call).await.eax & 0xff != 0;
            if hit {
                let mut s = Sse::new();
                let far = h.field(frame, Frame::SPAN_FAR);
                let near = h.field(frame, Frame::SPAN_NEAR);
                let at = h.field(frame, Frame::HIT);
                let mut along = s.mul(at, far);
                let length = s.sub(far, near);
                along = s.sub(along, near);
                let one = h.f32_at(ONE);
                along = s.div(along, length);
                let level = s.sub(one, along);
                let zero = 0.0f32;
                // `comiss 0, x; jbe`: below zero is zero; `comiss x, one;
                // jbe`: over one is one.
                return if s.above(zero, level) {
                    zero
                } else if s.above(level, one) {
                    one
                } else {
                    level
                };
            }
        }
    }
    let call = GuestCall::new(GROUND_PROBE).args([PROBE_FLAGS, point, object, NONE]);
    let hit = h.call("vehicle sound probe 168f40", call).await.eax & 0xff != 0;
    if hit { h.f32_at(ONE) } else { 0.0 }
}

/// A vector field read as its raw words, so it is copied bit for bit.
const fn retyped(f: guest_layout::Off<[f32; 3]>) -> guest_layout::Off<[u32; 3]> {
    guest_layout::Off::new(f.offset)
}
