//! The kernel by hand. The differential against the lifted body is
//! `sim_bridge::sim_trail_spawn`'s.

use super::*;
use crate::damage::guest::fake::Mem;
use crate::lights::block_on;

const F: u32 = 0x6000;
const TRAIL_DATA: u32 = 0x7000;
const POINT_DATA: u32 = 0x8000;
const TRAIL_OWNER: u32 = 0x9000;
const POINT_OWNER: u32 = 0x9100;
const SEED_OWNER: u32 = 0x9200;
const ROWS: u32 = 0x9300;
const WORLD_AT: u32 = 0x9400;
const MARKER_ROWS: u32 = 0x9500;
/// The trail is element 2: its handle and address.
const EFFECT: u32 = 0xe100_0002;
const TRAIL: u32 = TRAIL_DATA + 2 * TRAIL_SIZE;

struct Trails {
    m: Mem,
    next: u32,
    full: bool,
    leaf: u32,
    log: Vec<String>,
    /// The markers `markers` writes: each `(axis, position)`.
    found: Vec<([f32; 3], [f32; 3])>,
}

crate::damage::guest::fake::delegate_guest_mem!(Trails, m);

impl TrailHost for Trails {
    async fn markers(&mut self, object: u32, marker: u32, buffer: u32) -> i16 {
        self.log.push(format!("markers {object:x} {marker:x} {buffer:x}"));
        for (i, (axis, position)) in self.found.clone().into_iter().enumerate() {
            let at = buffer + i as u32 * MARKER_SIZE;
            for j in 0..3 {
                self.m.put_f32(at + 0x3c + 4 * j, axis[j as usize]);
                self.m.put_f32(at + 0x60 + 4 * j, position[j as usize]);
            }
        }
        self.found.len() as i16
    }
    async fn random(&mut self, flags: u32, base: f32, scale: f32, bound: u32) -> f32 {
        self.log.push(format!("random {flags:x} {base} {scale} {bound:x}"));
        0.5
    }
    async fn allocate(&mut self, array: u32) -> u32 {
        self.log.push(format!("allocate {array:x}"));
        if self.full {
            return u32::MAX;
        }
        self.next += 1;
        self.next
    }
    async fn cone(&mut self, out: u32, axis: u32, seed: u32, hi: u32) {
        self.log.push(format!("cone {out:x} {axis:x} {seed:x} {hi:x}"));
        for (j, c) in [1.0f32, 2.0, 3.0].into_iter().enumerate() {
            self.m.put_f32(out + 4 * j as u32, c);
        }
    }
    async fn locate(&mut self, position: u32) -> u32 {
        self.log.push(format!("locate {position:x}"));
        self.leaf
    }
    async fn relocate(&mut self, location: u32, position: u32) {
        self.log.push(format!("relocate {location:x} {position:x}"));
    }
    async fn object_vector(&mut self, object: u32, out: u32) {
        self.log.push(format!("vector {object:x} {out:x}"));
        for (j, c) in [10.0f32, 20.0, 30.0].into_iter().enumerate() {
            self.m.put_f32(out + 4 * j as u32, c);
        }
    }
}

fn point(handle: u32) -> u32 {
    POINT_DATA + (handle & 0xffff) * POINT_SIZE
}

/// A trail (element 2) whose tag's definition has `flags`, following object
/// slot 1; one marker found, with `head` in its first chain.
fn world(flags: u16, head: u32) -> Trails {
    let mut m = Mem::new();
    m.object(1, 3, 7);
    m.write_u32(TRAILS, TRAIL_OWNER);
    m.write_u32(TRAIL_OWNER + 0x44, TRAIL_DATA);
    m.write_u32(POINTS, POINT_OWNER);
    m.write_u32(POINT_OWNER + 0x44, POINT_DATA);
    m.write_u32(RANDOM, SEED_OWNER);
    m.write_u32(WORLD, WORLD_AT);
    m.write_u32(WORLD_AT + 0x30, ROWS);
    m.write_u16(ROWS + 5 * 8, 0x44);
    m.write_u16(WORLD_WORD, 0x77);
    // The trail: its tag, the object (slot 1), marker 0, a scale of 2.
    m.write_u32(TRAIL + 4, 5);
    m.write_u32(TRAIL + 8, Datum(0xe000_0000 | 1).raw());
    m.write_u16(TRAIL + 0x0c, 0);
    m.put_f32(TRAIL + 0x14, 2.0);
    m.write_u32(TRAIL + 0x38, head);
    let def = Mem::def_of(5);
    m.write_u16(def + 2, flags);
    m.write_u32(def + 0x0c, 0x1111);
    m.put_f32(def + 8, 3.0);
    m.put_f32(def + 0x10, 0.25);
    m.put_f32(def + 0x14, 0.5);
    // The object's definition (tag 7): its marker rows.
    m.write_u32(Mem::def_of(7) + 0x98, MARKER_ROWS);
    m.write_u32(MARKER_ROWS + 8, 0xbeef);
    Trails { m, next: 0, full: false, leaf: 5, log: vec![], found: vec![([0.0, 1.0, 0.0], [4.0, 5.0, 6.0])] }
}

fn run(h: &mut Trails, count: u32, force: u8) {
    block_on(spawn_points(h, F, EFFECT, count, force));
}

#[test]
fn nothing_is_asked_without_a_count_or_a_marker() {
    let mut h = world(0, u32::MAX);
    run(&mut h, 0, 0);
    assert!(h.log.is_empty());
    let mut h = world(0, u32::MAX);
    h.found.clear();
    run(&mut h, 3, 0);
    assert_eq!(h.log, [format!("markers {:x} beef {:x}", Datum(0xe000_0001).raw(), F + slot::MARKERS)]);
}

#[test]
fn an_empty_chain_gains_one_point_whatever_the_count() {
    let mut h = world(0, u32::MAX);
    run(&mut h, 3, 0);
    let p = point(1);
    assert_eq!(h.m.read_u32(TRAIL + 0x38), 1);
    assert_eq!(h.m.read_u16(TRAIL + 0x30), 1);
    assert_eq!((h.m.read_u8(p + 2), h.m.read_u8(p + 3)), (3, 0xff));
    assert_eq!(h.m.read_u32(p + 0x34), u32::MAX);
    // Velocity: the object's vector times the second scale plus the cone times the random.
    assert_eq!([h.m.f32_at(p + 0x28), h.m.f32_at(p + 0x2c), h.m.f32_at(p + 0x30)], [0.5 * 10.0 + 0.5, 0.5 * 20.0 + 1.0, 0.5 * 30.0 + 1.5]);
    assert_eq!([h.m.f32_at(p + 0x1c), h.m.f32_at(p + 0x20), h.m.f32_at(p + 0x24)], [4.0, 5.0, 6.0]);
    // Located: the leaf, its cluster and the world word.
    assert_eq!((h.m.read_u32(p + 0x14), h.m.read_u16(p + 0x18), h.m.read_u16(p + 0x1a)), (5, 0x44, 0x77));
    assert_eq!(h.log.iter().filter(|l| l.starts_with("allocate")).count(), 1);
}

#[test]
fn the_definition_flags_scale_the_cone_angle_and_the_velocity_by_the_trail() {
    let mut h = world(8, u32::MAX);
    run(&mut h, 1, 0);
    // flags 8: the angle is 2.0 * 0.25 = 0.5.
    assert!(h.log.contains(&format!("cone {:x} {:x} {:x} {:x}", F + slot::CONE, F + slot::MARKERS + 0x3c, SEED_OWNER + 4, 0.5f32.to_bits())));
    let mut h = world(0x10, u32::MAX);
    run(&mut h, 1, 0);
    // flags 0x10: the velocity scale is 2.0 * 0.5 = 1.0.
    assert_eq!(h.m.f32_at(point(1) + 0x28), 1.0 * 10.0 + 0.5);
}

#[test]
fn a_chain_with_a_head_gets_count_points_blended_toward_the_last() {
    let mut h = world(0, 0xe200_0009);
    let last = point(9);
    h.m.write_u32(last + 0x34, u32::MAX);
    h.m.put_f32(last + 0x0c, 10.0);
    for (j, c) in [0.0f32, 0.0, 0.0].into_iter().enumerate() {
        h.m.put_f32(last + 0x1c + 4 * j as u32, c);
    }
    run(&mut h, 2, 0);
    // Two points: the first (1 of 2) is halfway between the last and the marker; the second is at the marker.
    assert_eq!(h.m.read_u32(TRAIL + 0x38), 2);
    assert_eq!(h.m.read_u32(point(2) + 0x34), 1);
    assert_eq!(h.m.read_u32(point(1) + 0x34), 0xe200_0009);
    assert_eq!(h.m.read_u16(TRAIL + 0x30), 2);
    let first = point(1);
    assert_eq!(h.m.f32_at(first + 0x0c), 10.0 * 0.5 + f32::from_bits(h.m.read_u32(TRAIL + 0x14)) * 0.5);
    assert_eq!([h.m.f32_at(first + 0x1c), h.m.f32_at(first + 0x20), h.m.f32_at(first + 0x24)], [0.0 * 0.5 + 4.0 * 0.5, 0.0 * 0.5 + 5.0 * 0.5, 0.0 * 0.5 + 6.0 * 0.5]);
    assert!(h.log.contains(&format!("relocate {:x} {:x}", first + 0x14, F + slot::BLEND)));
    assert_eq!([h.m.f32_at(point(2) + 0x1c), h.m.f32_at(point(2) + 0x20), h.m.f32_at(point(2) + 0x24)], [4.0, 5.0, 6.0]);
}

#[test]
fn a_marker_that_has_not_moved_spawns_nothing_unless_forced() {
    for (force, spawned) in [(0u8, false), (1, true)] {
        let mut h = world(0, 0xe200_0009);
        let last = point(9);
        h.m.write_u32(last + 0x34, u32::MAX);
        for (j, c) in [4.0f32, 5.0, 6.0].into_iter().enumerate() {
            h.m.put_f32(last + 0x1c + 4 * j as u32, c);
        }
        run(&mut h, 1, force);
        assert_eq!(h.log.iter().any(|l| l.starts_with("allocate")), spawned, "force {force}");
    }
}

#[test]
fn a_full_pool_links_nothing_and_no_world_places_nothing() {
    let mut h = world(0, u32::MAX);
    h.full = true;
    run(&mut h, 1, 0);
    assert_eq!(h.m.read_u32(TRAIL + 0x38), u32::MAX);
    assert_eq!(h.m.read_u16(TRAIL + 0x30), 0);
    let mut h = world(0, u32::MAX);
    h.m.write_u16(WORLD_WORD, 0xffff);
    run(&mut h, 1, 0);
    let p = point(1);
    assert_eq!((h.m.read_u32(p + 0x14), h.m.read_u16(p + 0x18), h.m.read_u16(p + 0x1a)), (u32::MAX, 0xffff, 0xffff));
    assert!(!h.log.iter().any(|l| l.starts_with("locate")));
    // No leaf: the cluster is all ones.
    let mut h = world(0, u32::MAX);
    h.leaf = u32::MAX;
    run(&mut h, 1, 0);
    assert_eq!((h.m.read_u32(p + 0x14), h.m.read_u16(p + 0x18), h.m.read_u16(p + 0x1a)), (u32::MAX, 0xffff, 0x77));
}
