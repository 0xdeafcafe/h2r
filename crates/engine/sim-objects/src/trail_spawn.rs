//! The contrail point spawn `17c0e0` as a typed kernel
//! (docs/engine/sim-bridge/lifted-to-rust-map.md, "Projectile tree"), read at its
//! address with `h2 disasm`. A projectile's attachment effect (`17bbd0`)
//! runs it with the number of points to add.
//!
//! | Entry | In | Out |
//! |---|---|---|
//! | `17c0e0` | `eax` effect handle; stack: count, force byte | none; `ret 8` |
//!
//! The effect's trail element (`0x48` bytes at `[[0x4ea944] + 0x44]`) has
//! the tag handle `+4`, the object it follows `+8`, the marker index word
//! `+c`, a scale `+14`, four counters (words from `+30`) and the four chain
//! heads (`+38`). The object's markers are found into the frame's buffer
//! (up to four, `0x70` bytes each); each marker with a chain gains `count`
//! points (one when the chain is empty): a point is `0x38` bytes at
//! `[[0x4ea940] + 0x44]`, a velocity from the object's vector and a random
//! cone direction, a position from the marker, blended with the chain's last
//! point for all but the last, linked in at the head. The frame is retail's:
//! `0x214` bytes at `ESP - 0x214`.

use std::future::Future;

use guest_layout::{Datum, DatumArray};
use sim_tags::generated::layout::{Obje, ObjeAttachments};

use crate::damage::guest::{GuestMem, ONE};
use crate::fields::Fields;
use crate::object_core::ObjectCore;

/// Bytes of the frame, below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0x214;
/// The trail elements' owner pointer; its [`DatumArray::DATA`] is the data.
pub const TRAILS: u32 = 0x004e_a944;
pub const TRAIL_SIZE: u32 = Trail::SIZE;
/// The points' owner pointer.
pub const POINTS: u32 = 0x004e_a940;
pub const POINT_SIZE: u32 = Point::SIZE;
/// The random generator's pointer: the seed is its `+4`.
pub const RANDOM: u32 = 0x004e_7408;
/// The word that is all ones when there is no collision world.
pub const WORLD_WORD: u32 = 0x0046_86c4;
/// The collision world's pointer ([`World::CLUSTERS`]).
pub const WORLD: u32 = 0x004e_0348;

guest_layout::layout! {
    /// A trail element of the effect `17c0e0` adds points to.
    pub struct Trail: 0x48 {
        /// The trail's definition tag.
        DEFINITION definition @ 0x04: u32,
        /// Bit 0: the trail is running.
        FLAGS flags @ 0x02: u8,
        /// The object the trail follows.
        OBJECT object @ 0x08: u32,
        /// Which of the object definition's markers the trail follows.
        MARKER_INDEX marker_index @ 0x0c: i16,
        /// The trail's scale, handed to the random draw and copied into
        /// each new point.
        SCALE scale @ 0x14: f32,
        /// How long the trail has run, in seconds.
        TIME time @ 0x2c: f32,
        /// How many points each chain holds, one word per chain.
        COUNTS counts @ 0x30: [u16; 4],
        /// The newest point of each chain, none for an empty chain.
        HEADS heads @ 0x38: [u32; 4],
    }
}

guest_layout::layout! {
    /// A trail's definition tag.
    pub struct TrailDefinition: 0x18 {
        /// Bit 3 scales the cone limit by the trail's scale, bit 4 the
        /// carry.
        FLAGS flags @ 0x02: u16,
        /// The random draw's base.
        BASE base @ 0x08: f32,
        /// The random draw's bound.
        BOUND bound @ 0x0c: u32,
        /// The limit of the random cone a point's direction is drawn in.
        CONE_LIMIT cone_limit @ 0x10: f32,
        /// How much of the object's vector a point's velocity carries.
        CARRY carry @ 0x14: f32,
    }
}

guest_layout::layout! {
    /// A point of a trail's chain.
    pub struct Point: 0x38 {
        /// Set to 3 on a new point.
        STATE state @ 0x02: u8,
        /// Set to all ones on a new point.
        MARK mark @ 0x03: u8,
        /// Zeroed on a new point.
        AGE age @ 0x04: f32,
        /// Zeroed on a new point.
        PHASE phase @ 0x08: f32,
        /// The trail's scale at the time, blended with the chain's last
        /// point's.
        SCALE scale @ 0x0c: f32,
        /// The point's location: its leaf (none without a collision
        /// world), then its cluster and the world word, both `u16`.
        LOCATION location @ 0x14: u32,
        /// The cluster of the location.
        CLUSTER cluster @ 0x18: u16,
        /// The world word the location was taken in.
        WORLD world @ 0x1a: u16,
        /// The marker's position, blended with the chain's last point's.
        POSITION position @ 0x1c: [f32; 3],
        /// The object's vector carried, plus the random cone direction.
        VELOCITY velocity @ 0x28: [f32; 3],
        /// The next older point of the chain, none at its end.
        NEXT next @ 0x34: u32,
    }
}

guest_layout::layout! {
    /// A marker the object's markers are found into: only the words
    /// `17c0e0` reads.
    pub struct Marker: 0x70 {
        /// The marker's axis.
        AXIS axis @ 0x3c: [f32; 3],
        /// The marker's position.
        POSITION position @ 0x60: [f32; 3],
    }
}

guest_layout::layout! {
    /// The collision world.
    pub struct World: 0x34 {
        /// The cluster rows: eight bytes a leaf, the cluster in the first
        /// word.
        CLUSTERS clusters @ 0x30: u32,
    }
}

guest_layout::layout! {
    /// The spawn's frame (`f`), from its base.
    pub struct Frame: 0x214 {
        /// The trail element.
        TRAIL trail @ 0x00: u32,
        /// The trail definition's cone limit, scaled when its flags say so.
        CONE_LIMIT cone_limit @ 0x1c: f32,
        /// The trail definition's carry, scaled when its flags say so.
        CARRY carry @ 0x24: f32,
        /// The blended position.
        BLEND blend @ 0x28: [f32; 3],
        /// The random draw.
        RANDOM random @ 0x38: f32,
        /// The object's vector.
        OBJECT object @ 0x3c: [f32; 3],
        /// The cone direction.
        CONE cone @ 0x48: [f32; 3],
        /// The markers: four of [`Marker::SIZE`] bytes.
        MARKERS markers @ 0x54: u32,
    }
}

/// The frame's slots, from its base `f`.
pub mod slot {
    use super::Frame;

    /// The blended position.
    pub const BLEND: u32 = Frame::BLEND.offset;
    /// The object's vector.
    pub const OBJECT: u32 = Frame::OBJECT.offset;
    /// The cone direction.
    pub const CONE: u32 = Frame::CONE.offset;
    /// The markers: four of `MARKER_SIZE` bytes.
    pub const MARKERS: u32 = Frame::MARKERS.offset;
}
/// Bytes of a marker's record.
pub const MARKER_SIZE: u32 = Marker::SIZE;

/// What `17c0e0` calls.
pub trait TrailHost: GuestMem {
    /// `b8d30 (ecx: object with `cl` cleared, ebx: buffer; stack: object,
    /// marker, 4) -> ax`: how many markers it found.
    fn markers(&mut self, object: u32, marker: u32, buffer: u32) -> impl Future<Output = i16> + Send;
    /// `17bef0 (edx: flags, xmm1: base, xmm2: scale; stack: bound, 1) ->
    /// st0`, stored as a binary32.
    fn random(&mut self, flags: u32, base: f32, scale: f32, bound: u32) -> impl Future<Output = f32> + Send;
    /// `16b840 (edx: the points' array) -> eax`: a new zeroed point's
    /// handle, all ones when full.
    fn allocate(&mut self, array: u32) -> impl Future<Output = u32> + Send;
    /// `146320 (eax: out, ecx: axis, edi: seed; stack: 0, hi)`.
    fn cone(&mut self, out: u32, axis: u32, seed: u32, hi: u32) -> impl Future<Output = ()> + Send;
    /// `14a280 (eax: 0, ecx: [0x4e033c], edx: position) -> eax`.
    fn locate(&mut self, position: u32) -> impl Future<Output = u32> + Send;
    /// `11bed0 (esi: location, edx: position)`.
    fn relocate(&mut self, location: u32, position: u32) -> impl Future<Output = ()> + Send;
    /// `ba1d0 (eax: object, ecx: out; stack: 0)`: the object's vector.
    fn object_vector(&mut self, object: u32, out: u32) -> impl Future<Output = ()> + Send;
}

fn blend3<H: GuestMem + ?Sized>(h: &H, previous: u32, point: u32, at: u32, frac: f32, g: f32) -> f32 {
    // old * g + new * frac, in retail's operand order.
    h.f32_at(previous.wrapping_add(at)) * g + h.f32_at(point.wrapping_add(at)) * frac
}

/// `17c0e0 (eax: effect; stack: count, force)`; `ret 8`; `f` is the frame's
/// base, `ESP - FRAME_BYTES`.
pub async fn spawn_points<H: TrailHost>(h: &mut H, f: u32, effect: u32, count: u32, force: u8) {
    h.enter(f);
    let data = h.field(h.read_u32(TRAILS), DatumArray::DATA);
    let trail = data.wrapping_add((effect & 0xffff).wrapping_mul(Trail::SIZE));
    let definition = h.definition(h.field(trail, Trail::DEFINITION));
    h.set_field(f, Frame::TRAIL, trail);
    if count as u16 == 0 {
        return;
    }
    let object = h.field(trail, Trail::OBJECT);
    let body = h.body(Datum(object));
    let object_definition = h.definition(h.field(body, ObjectCore::DEFINITION).0);
    let index = i32::from(h.field(trail, Trail::MARKER_INDEX)) as u32;
    let rows = h.field(object_definition, Obje::ATTACHMENTS);
    let marker = h.field(rows.wrapping_add(index.wrapping_mul(ObjeAttachments::SIZE)), ObjeAttachments::MARKER);
    let found = h.markers(object, marker, Frame::MARKERS.at(f)).await;
    if found <= 0 {
        return;
    }
    let flags = u32::from(h.field(definition, TrailDefinition::FLAGS));
    let bound = h.field(definition, TrailDefinition::BOUND);
    let (base, scale) = (h.field(definition, TrailDefinition::BASE), h.field(trail, Trail::SCALE));
    let random = h.random(flags, base, scale, bound).await;
    h.set_field(f, Frame::RANDOM, random);
    let mut cone_limit = h.field(definition, TrailDefinition::CONE_LIMIT);
    h.set_field(f, Frame::CONE_LIMIT, cone_limit);
    if flags & 8 != 0 {
        cone_limit *= scale;
        h.set_field(f, Frame::CONE_LIMIT, cone_limit);
    }
    let mut carry = h.field(definition, TrailDefinition::CARRY);
    h.set_field(f, Frame::CARRY, carry);
    if flags & 0x10 != 0 {
        carry *= scale;
        h.set_field(f, Frame::CARRY, carry);
    }

    let mut cursor = Frame::MARKERS.at(f);
    let mut head_slot = Trail::HEADS.at(trail);
    let mut k = 0u32;
    let mut remaining = u32::from(found as u16);
    loop {
        let head = h.read_u32(head_slot);
        let mut previous = 0u32;
        let mut n = count;
        let mut skip = false;
        if head == u32::MAX {
            n = 1;
        } else {
            let points = h.field(h.read_u32(POINTS), DatumArray::DATA);
            previous = (head & 0xffff).wrapping_mul(Point::SIZE).wrapping_add(points);
            // `repe cmpsd`: the marker's position against the last point's.
            let same = (0..3).all(|i| h.read_u32(Marker::POSITION.at(cursor).wrapping_add(4 * i)) == h.read_u32(Point::POSITION.at(previous).wrapping_add(4 * i)));
            if same && force == 0 {
                skip = true;
            }
        }
        if !skip && (n as u16 as i16) >= 1 {
            let mut i = 1u32;
            loop {
                let array = h.read_u32(POINTS);
                let handle = h.allocate(array).await;
                if handle != u32::MAX {
                    let point = (handle & 0xffff).wrapping_mul(Point::SIZE).wrapping_add(h.field(array, DatumArray::DATA));
                    h.set_field(point, Point::STATE, 3);
                    h.set_field(point, Point::MARK, 0xff);
                    h.set_field(point, Point::AGE, 0.0);
                    h.set_field(point, Point::PHASE, 0.0);
                    let scale_bits = h.read_u32(Trail::SCALE.at(trail));
                    h.write_u32(Point::SCALE.at(point), scale_bits);
                    let seed = h.read_u32(RANDOM).wrapping_add(4);
                    let hi = h.read_u32(Frame::CONE_LIMIT.at(f));
                    h.cone(Frame::CONE.at(f), Marker::AXIS.at(cursor), seed, hi).await;
                    for j in 0..3 {
                        let v = h.read_u32(Marker::POSITION.at(cursor).wrapping_add(4 * j));
                        h.write_u32(Point::POSITION.at(point).wrapping_add(4 * j), v);
                    }
                    let place = Point::LOCATION.at(point);
                    let world = h.read_u16(WORLD_WORD);

                    let cluster: u16 = if world == 0xffff {
                        h.set_field(point, Point::LOCATION, u32::MAX);
                        0xffff
                    } else {
                        let leaf = h.locate(Point::POSITION.at(point)).await;
                        h.set_field(point, Point::LOCATION, leaf);
                        if leaf == u32::MAX {
                            0xffff
                        } else {
                            let rows = h.field(h.read_u32(WORLD), World::CLUSTERS);
                            h.read_u16(rows.wrapping_add(leaf.wrapping_mul(8)))
                        }
                    };
                    h.set_field(point, Point::CLUSTER, cluster);
                    h.set_field(point, Point::WORLD, world);
                    let who = h.field(trail, Trail::OBJECT);
                    h.object_vector(who, Frame::OBJECT.at(f)).await;
                    let w = h.field(f, Frame::OBJECT);
                    let v = h.field(f, Frame::CONE);
                    let r = h.field(f, Frame::RANDOM);
                    h.set_field(point, Point::VELOCITY, [carry * w[0] + v[0] * r, carry * w[1] + v[1] * r, carry * w[2] + v[2] * r]);
                    if (i as u16 as i16) < (n as u16 as i16) {
                        let frac = (i as i32) as f32 / f32::from(n as u16 as i16);
                        let g = h.f32_at(ONE) - frac;
                        let c = h.field(previous, Point::SCALE) * g + frac * h.field(point, Point::SCALE);
                        h.set_field(point, Point::SCALE, c);
                        let at = Point::POSITION.offset;
                        let b = [blend3(h, previous, point, at, frac, g), blend3(h, previous, point, at + 4, frac, g), blend3(h, previous, point, at + 8, frac, g)];
                        h.set_field(f, Frame::BLEND, b);
                        h.relocate(place, Frame::BLEND.at(f)).await;
                        for j in 0..3 {
                            let c = h.read_u32(Frame::BLEND.at(f).wrapping_add(4 * j));
                            h.write_u32(Point::POSITION.at(point).wrapping_add(4 * j), c);
                        }
                        let at = Point::VELOCITY.offset;
                        let vx = blend3(h, previous, point, at, frac, g);
                        h.put_f32(Point::VELOCITY.at(point), vx);
                        let vy = blend3(h, previous, point, at + 4, frac, g);
                        h.put_f32(Point::VELOCITY.at(point).wrapping_add(4), vy);
                        let vz = h.f32_at(previous.wrapping_add(at + 8)) * g + frac * h.f32_at(point.wrapping_add(at + 8));
                        h.put_f32(Point::VELOCITY.at(point).wrapping_add(8), vz);
                    }
                    let old = h.read_u32(head_slot);
                    h.set_field(point, Point::NEXT, old);
                    let counter = Trail::COUNTS.at(trail).wrapping_add(k.wrapping_mul(2));
                    let c = h.read_u16(counter).wrapping_add(1);
                    h.write_u16(counter, c);
                    h.write_u32(head_slot, handle);
                }
                i += 1;
                if (i as u16 as i16) > (n as u16 as i16) {
                    break;
                }
            }
        }
        k += 1;
        head_slot = head_slot.wrapping_add(4);
        cursor = cursor.wrapping_add(Marker::SIZE);
        remaining = remaining.wrapping_sub(1);
        if remaining == 0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
