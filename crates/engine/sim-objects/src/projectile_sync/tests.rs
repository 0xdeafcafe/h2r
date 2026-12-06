//! The kernels by hand. The differential against the lifted bodies is
//! `sim_bridge::sim_projectile_tree`'s.

use super::*;
use crate::damage::guest::fake::Mem;
use crate::lights::block_on;

const OWNER: u32 = 0x8000;
const POOL_DATA: u32 = 0x9000;
const PARTS: u32 = 0xa000;
const PART_OBJECTS: u32 = 0xb000;

struct Log {
    m: Mem,
    log: Vec<String>,
    skipped: bool,
    wants: bool,
    kinds: Vec<u32>,
}

crate::damage::guest::fake::delegate_guest_mem!(Log, m);

impl ReplicaHost for Log {
    async fn release(&mut self, element: u32) {
        self.log.push(format!("release {element:x}"));
    }
    async fn mark_changed(&mut self, object: Datum) {
        self.log.push(format!("changed {:x}", object.raw()));
    }
    async fn set_update_flag(&mut self, replica: u32, flag: u32) {
        self.log.push(format!("flag {replica:x} {flag:x}"));
    }
}

impl SyncHost for Log {
    async fn wants_sync(&mut self, element: u32) -> bool {
        self.log.push(format!("wants {element:x}"));
        self.wants
    }
    async fn part_skipped(&mut self, index: u32, element: u32) -> bool {
        self.log.push(format!("skipped {index} {element:x}"));
        self.skipped
    }
    async fn part_kind(&mut self, part: u32) -> u32 {
        self.log.push(format!("kind {part:x}"));
        self.kinds.remove(0)
    }
    async fn sync_vector(&mut self, vector: u32, index: u32, element: u32) {
        self.log.push(format!("vector {vector:x} {index} {element:x}"));
    }
    async fn sync_position(&mut self, index: u32, vector: u32, element: u32) {
        self.log.push(format!("position {index} {vector:x} {element:x}"));
    }
    async fn release_element(&mut self, element: u32) {
        self.log.push(format!("release {element:x}"));
    }
}

/// An object (slot 1) of `kind`, whose body has element handle `element`,
/// flags byte `flags` and replica `replica`.
fn world(kind: u8, element: u32, flags: u8, replica: u32) -> (Log, Datum) {
    let mut m = Mem::new();
    let o = m.object(1, kind, 5);
    let b = Mem::slot_body(1);
    m.write_u32(b + body::ELEMENT, element);
    m.write_u8(b + body::FLAGS, flags);
    m.write_u32(b + body::REPLICA, replica);
    m.write_u32(POOL, OWNER);
    m.write_u32(OWNER + 0x44, POOL_DATA);
    (Log { m, log: vec![], skipped: false, wants: true, kinds: vec![] }, o)
}

fn element_at(handle: u32) -> u32 {
    POOL_DATA + handle * ELEMENT_SIZE
}

#[test]
fn a_body_with_an_element_releases_it_and_marks_the_object() {
    let (mut h, o) = world(0, 2, 0x40, u32::MAX);
    h.m.write_u8(Mem::slot_body(1) + body::CHANGED, 0xff);
    block_on(replica_physics(&mut h, o, 0));
    assert_eq!(h.log, [format!("release {:x}", element_at(2)), format!("changed {:x}", o.raw())]);
    assert_eq!(h.m.read_u8(Mem::slot_body(1) + body::CHANGED), 0xfe);
}

#[test]
fn keeping_a_body_with_an_element_does_nothing() {
    let (mut h, o) = world(0, 2, 0x40, u32::MAX);
    block_on(replica_physics(&mut h, o, 1));
    assert!(h.log.is_empty());
    assert_eq!(h.m.read_u8(Mem::slot_body(1) + body::CHANGED), 0);
}

#[test]
fn a_body_without_one_clears_or_sets_the_changed_bit() {
    // No flag bit, no handle, and a type outside the mask all take this path.
    for (kind, element, flags) in [(0u8, 2u32, 0u8), (0, u32::MAX, 0x40), (6, 2, 0x40)] {
        let (mut h, o) = world(kind, element, flags, u32::MAX);
        h.m.write_u8(Mem::slot_body(1) + body::CHANGED, 3);
        block_on(replica_physics(&mut h, o, 0));
        assert_eq!(h.log, [format!("changed {:x}", o.raw())], "type {kind}");
        assert_eq!(h.m.read_u8(Mem::slot_body(1) + body::CHANGED), 2);
        let (mut h, o) = world(kind, element, flags, u32::MAX);
        block_on(replica_physics(&mut h, o, 7));
        assert!(h.log.is_empty());
        assert_eq!(h.m.read_u8(Mem::slot_body(1) + body::CHANGED), 1);
    }
}

#[test]
fn types_two_to_five_flag_their_replica_word() {
    for kind in 0u8..40 {
        let (mut h, o) = world(kind, u32::MAX, 0, 0x55);
        block_on(replica_physics(&mut h, o, 1));
        let flagged = (2..=5).contains(&(kind & 31));
        assert_eq!(h.log, if flagged { vec!["flag 55 400".to_string()] } else { vec![] }, "type {kind}");
    }
    let (mut h, o) = world(3, u32::MAX, 0, u32::MAX);
    block_on(replica_physics(&mut h, o, 1));
    assert!(h.log.is_empty());
}

/// A type-`kind` object whose element 2 has the given parts: each `(own byte,
/// virtual answer)`, the named part `named`.
fn parts(kind: u8, named: i8, parts: &[(u8, u32)]) -> (Log, Datum) {
    let (mut h, o) = world(kind, 2, 0, 0);
    let e = element_at(2);
    h.m.write_u8(e + 0x18, named as u8);
    h.m.write_u32(e + 4, 0x20);
    h.m.write_u32(e + 0x70, PARTS);
    h.m.write_u32(e + 0x74, parts.len() as u32);
    for (i, &(byte, answer)) in parts.iter().enumerate() {
        let p = PART_OBJECTS + i as u32 * 0x100;
        h.m.write_u32(PARTS + i as u32 * PART_SIZE + 0x40, p);
        h.m.write_u8(p + 0x40, byte);
        h.m.write_u32(p + 0x3c, p + 0x80);
        if byte == 0 {
            h.kinds.push(answer);
        }
    }
    (h, o)
}

#[test]
fn nothing_without_an_element_or_when_nothing_wants_syncing() {
    let (mut h, o) = world(0, u32::MAX, 0, 0);
    block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
    assert!(h.log.is_empty());
    let (mut h, o) = parts(0, 0, &[(0, 1)]);
    h.wants = false;
    block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
    assert_eq!(h.log, [format!("wants {:x}", element_at(2))]);
}

#[test]
fn every_part_but_the_skipped_kind_is_synced() {
    let (mut h, o) = parts(0, 0, &[(0, 1), (1, 1), (0, SKIPPED_KIND), (0, 9)]);
    let e = element_at(2);
    block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
    assert_eq!(
        h.log,
        [
            format!("wants {e:x}"),
            format!("kind {:x}", PART_OBJECTS + 0x80),
            format!("vector 10 0 {e:x}"),
            format!("position 0 20 {e:x}"),
            format!("kind {:x}", PART_OBJECTS + 2 * 0x100 + 0x80),
            format!("kind {:x}", PART_OBJECTS + 3 * 0x100 + 0x80),
            format!("vector 10 3 {e:x}"),
            format!("position 3 20 {e:x}"),
        ]
    );
    // Unset vectors skip their syncs.
    let (mut h, o) = parts(0, 0, &[(0, 1)]);
    block_on(component_sync(&mut h, o, 0, 0, 0));
    assert_eq!(h.log.len(), 2);
}

#[test]
fn a_type_one_object_syncs_the_named_part() {
    let e = element_at(2);
    let (mut h, o) = parts(1, 1, &[(0, 1), (0, 1)]);
    block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
    assert_eq!(h.log, [format!("wants {e:x}"), format!("skipped 1 {e:x}"), format!("vector 10 1 {e:x}"), format!("position 1 20 {e:x}")]);
    // Out of range, negative, a set byte and a skipped part sync nothing.
    for named in [2i8, -1, 5] {
        let (mut h, o) = parts(1, named, &[(0, 1), (0, 1)]);
        block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
        assert_eq!(h.log, [format!("wants {e:x}")]);
    }
    let (mut h, o) = parts(1, 0, &[(1, 1)]);
    block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
    assert_eq!(h.log, [format!("wants {e:x}")]);
    let (mut h, o) = parts(1, 0, &[(0, 1)]);
    h.skipped = true;
    block_on(component_sync(&mut h, o, 0x10, 0x20, 0));
    assert_eq!(h.log, [format!("wants {e:x}"), format!("skipped 0 {e:x}")]);
}

#[test]
fn release_skips_the_want_and_frees_a_live_element() {
    let e = element_at(2);
    let (mut h, o) = parts(0, 0, &[]);
    block_on(component_sync(&mut h, o, 0, 0, 1));
    assert_eq!(h.log, [format!("release {e:x}")]);
    // Bit 5 clear: not released.
    let (mut h, o) = parts(0, 0, &[]);
    h.m.write_u32(e + 4, 0);
    block_on(component_sync(&mut h, o, 0, 0, 1));
    assert!(h.log.is_empty());
}
