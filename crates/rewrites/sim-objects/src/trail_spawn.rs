//! The contrail point spawn `17c0e0` as a typed kernel
//! (docs/rewrites/sim-bridge/lifted-to-rust-map.md, "Projectile tree"), read at its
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

use guest_layout::Datum;

use crate::damage::guest::{GuestMem, ONE};

/// Bytes of the frame, below the entry's `ESP`.
pub const FRAME_BYTES: u32 = 0x214;
/// The trail elements' owner pointer; its `+44` is the data.
pub const TRAILS: u32 = 0x004e_a944;
pub const TRAIL_SIZE: u32 = 0x48;
/// The points' owner pointer.
pub const POINTS: u32 = 0x004e_a940;
pub const POINT_SIZE: u32 = 0x38;
/// The random generator's pointer: the seed is its `+4`.
pub const RANDOM: u32 = 0x004e_7408;
/// The word that is all ones when there is no collision world.
pub const WORLD_WORD: u32 = 0x0046_86c4;
/// The collision world's pointer; its `+30` holds eight-byte cluster rows.
pub const WORLD: u32 = 0x004e_0348;

/// The frame's slots, from its base `f`.
pub mod slot {
    pub const L1C: u32 = 0x1c;
    pub const L24: u32 = 0x24;
    /// The blended position.
    pub const BLEND: u32 = 0x28;
    pub const RANDOM: u32 = 0x38;
    /// The object's vector.
    pub const OBJECT: u32 = 0x3c;
    /// The cone direction.
    pub const CONE: u32 = 0x48;
    /// The markers: four of `MARKER_SIZE` bytes.
    pub const MARKERS: u32 = 0x54;
}
/// Bytes of a marker's record; its `+3c` is the axis, `+60` the position.
pub const MARKER_SIZE: u32 = 0x70;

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
    let data = h.read_u32(h.read_u32(TRAILS).wrapping_add(0x44));
    let trail = data.wrapping_add((effect & 0xffff).wrapping_mul(TRAIL_SIZE));
    let definition = h.definition(h.read_u32(trail.wrapping_add(4)));
    h.write_u32(f, trail);
    if count as u16 == 0 {
        return;
    }
    let object = h.read_u32(trail.wrapping_add(8));
    let body = h.body(Datum(object));
    let object_definition = h.definition(h.read_u32(body));
    let index = i32::from(h.read_u16(trail.wrapping_add(0x0c)) as i16) as u32;
    let rows = h.read_u32(object_definition.wrapping_add(0x98));
    let marker = h.read_u32(rows.wrapping_add(index.wrapping_mul(3).wrapping_mul(8)).wrapping_add(8));
    let found = h.markers(object, marker, f.wrapping_add(slot::MARKERS)).await;
    if found <= 0 {
        return;
    }
    let flags = u32::from(h.read_u16(definition.wrapping_add(2)));
    let bound = h.read_u32(definition.wrapping_add(0x0c));
    let (base, scale) = (h.f32_at(definition.wrapping_add(8)), h.f32_at(trail.wrapping_add(0x14)));
    let random = h.random(flags, base, scale, bound).await;
    h.put_f32(f.wrapping_add(slot::RANDOM), random);
    let mut l1c = h.f32_at(definition.wrapping_add(0x10));
    h.put_f32(f.wrapping_add(slot::L1C), l1c);
    if flags & 8 != 0 {
        l1c = scale * l1c;
        h.put_f32(f.wrapping_add(slot::L1C), l1c);
    }
    let mut l24 = h.f32_at(definition.wrapping_add(0x14));
    h.put_f32(f.wrapping_add(slot::L24), l24);
    if flags & 0x10 != 0 {
        l24 = scale * l24;
        h.put_f32(f.wrapping_add(slot::L24), l24);
    }

    let mut cursor = f.wrapping_add(slot::MARKERS);
    let mut head_slot = trail.wrapping_add(0x38);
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
            let points = h.read_u32(h.read_u32(POINTS).wrapping_add(0x44));
            previous = (head & 0xffff).wrapping_mul(POINT_SIZE).wrapping_add(points);
            // `repe cmpsd`: the marker's position against the last point's.
            let same = (0..3).all(|i| h.read_u32(cursor.wrapping_add(0x60 + 4 * i)) == h.read_u32(previous.wrapping_add(0x1c + 4 * i)));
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
                    let point = (handle & 0xffff).wrapping_mul(POINT_SIZE).wrapping_add(h.read_u32(array.wrapping_add(0x44)));
                    h.write_u8(point.wrapping_add(2), 3);
                    h.write_u8(point.wrapping_add(3), 0xff);
                    h.put_f32(point.wrapping_add(4), 0.0);
                    h.put_f32(point.wrapping_add(8), 0.0);
                    let tag = h.read_u32(trail.wrapping_add(0x14));
                    h.write_u32(point.wrapping_add(0x0c), tag);
                    let seed = h.read_u32(RANDOM).wrapping_add(4);
                    let hi = h.read_u32(f.wrapping_add(slot::L1C));
                    h.cone(f.wrapping_add(slot::CONE), cursor.wrapping_add(0x3c), seed, hi).await;
                    for j in 0..3 {
                        let v = h.read_u32(cursor.wrapping_add(0x60 + 4 * j));
                        h.write_u32(point.wrapping_add(0x1c + 4 * j), v);
                    }
                    let place = point.wrapping_add(0x14);
                    let world = h.read_u16(WORLD_WORD);
                    let cluster: u16;
                    if world == 0xffff {
                        h.write_u32(place, u32::MAX);
                        cluster = 0xffff;
                    } else {
                        let leaf = h.locate(point.wrapping_add(0x1c)).await;
                        h.write_u32(place, leaf);
                        cluster = if leaf == u32::MAX {
                            0xffff
                        } else {
                            let rows = h.read_u32(h.read_u32(WORLD).wrapping_add(0x30));
                            h.read_u16(rows.wrapping_add(leaf.wrapping_mul(8)))
                        };
                    }
                    h.write_u16(place.wrapping_add(4), cluster);
                    h.write_u16(place.wrapping_add(6), world);
                    let who = h.read_u32(trail.wrapping_add(8));
                    h.object_vector(who, f.wrapping_add(slot::OBJECT)).await;
                    let w = [h.f32_at(f.wrapping_add(slot::OBJECT)), h.f32_at(f.wrapping_add(slot::OBJECT + 4)), h.f32_at(f.wrapping_add(slot::OBJECT + 8))];
                    let v = [h.f32_at(f.wrapping_add(slot::CONE)), h.f32_at(f.wrapping_add(slot::CONE + 4)), h.f32_at(f.wrapping_add(slot::CONE + 8))];
                    let r = h.f32_at(f.wrapping_add(slot::RANDOM));
                    h.put_f32(point.wrapping_add(0x28), l24 * w[0] + v[0] * r);
                    h.put_f32(point.wrapping_add(0x2c), l24 * w[1] + v[1] * r);
                    h.put_f32(point.wrapping_add(0x30), l24 * w[2] + v[2] * r);
                    if (i as u16 as i16) < (n as u16 as i16) {
                        let frac = (i as i32) as f32 / f32::from(n as u16 as i16);
                        let g = h.f32_at(ONE) - frac;
                        let c = h.f32_at(previous.wrapping_add(0x0c)) * g + frac * h.f32_at(point.wrapping_add(0x0c));
                        h.put_f32(point.wrapping_add(0x0c), c);
                        let b = [blend3(h, previous, point, 0x1c, frac, g), blend3(h, previous, point, 0x20, frac, g), blend3(h, previous, point, 0x24, frac, g)];
                        for (j, c) in b.into_iter().enumerate() {
                            h.put_f32(f.wrapping_add(slot::BLEND + 4 * j as u32), c);
                        }
                        h.relocate(place, f.wrapping_add(slot::BLEND)).await;
                        for j in 0..3 {
                            let c = h.read_u32(f.wrapping_add(slot::BLEND + 4 * j));
                            h.write_u32(point.wrapping_add(0x1c + 4 * j), c);
                        }
                        let vx = blend3(h, previous, point, 0x28, frac, g);
                        h.put_f32(point.wrapping_add(0x28), vx);
                        let vy = blend3(h, previous, point, 0x2c, frac, g);
                        h.put_f32(point.wrapping_add(0x2c), vy);
                        let vz = h.f32_at(previous.wrapping_add(0x30)) * g + frac * h.f32_at(point.wrapping_add(0x30));
                        h.put_f32(point.wrapping_add(0x30), vz);
                    }
                    let old = h.read_u32(head_slot);
                    h.write_u32(point.wrapping_add(0x34), old);
                    let counter = trail.wrapping_add(0x30).wrapping_add(k.wrapping_mul(2));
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
        cursor = cursor.wrapping_add(MARKER_SIZE);
        remaining = remaining.wrapping_sub(1);
        if remaining == 0 {
            break;
        }
    }
}

#[cfg(test)]
mod tests;
