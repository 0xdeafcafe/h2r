use super::*;
use crate::synth::Pool;
use guest_layout::{Mem, Object, ObjectType, RecordImage};

/// The record and `guest_layout::Object` declare the same fields at the
/// same offsets, so the two views of one body cannot drift.
#[test]
fn the_core_names_the_fields_the_guest_layout_names() {
    let mut core = ObjectCore::FIELDS.to_vec();
    let mut guest = Object::FIELDS.to_vec();
    core.sort_by_key(|f| f.offset);
    guest.sort_by_key(|f| f.offset);
    assert_eq!(core, guest);
    assert_eq!(ObjectCore::SIZE as u32, Object::SIZE);
    assert_eq!(<ObjectCore as RecordImage>::SALT_BYTES, 0);
}

/// A body written through the guest's view reads back through the core's
/// accessors, field for field.
#[test]
fn the_core_reads_a_body_as_the_guest_view_does() {
    let mut p = Pool::new();
    p.add(3, 0x8003, ObjectType::Biped, 0);
    let b = p.body(3);
    let r = &mut p.ram;
    b.set(r, Object::POSITION, [1.0, 2.0, 3.0]).unwrap();
    b.set(r, Object::VELOCITY, [-4.0, 0.5, 8.0]).unwrap();
    b.set(r, Object::PARENT, Datum(0x8001_0002)).unwrap();
    b.set(r, Object::PLACEMENT_INDEX, 7).unwrap();
    b.set(r, Object::HEALTH, 0.75).unwrap();
    b.set(r, Object::DAMAGE_FLAGS, 0x14).unwrap();
    b.set(r, Object::NODES_OFFSET, 0x130).unwrap();
    b.set(r, Object::ANIMATION_MANAGER, -1).unwrap();
    b.set(r, Object::NETGAME_EQUIPMENT, 0xff).unwrap();
    let mut bytes = vec![0; Object::SIZE as usize];
    p.ram.read_bytes(b.addr, &mut bytes).unwrap();
    let rec = ObjectRecord { body: bytes, body_size: 0x12c, kind: ObjectType::Biped as u8, ..Default::default() };
    let core = rec.core();
    assert_eq!(core.position(), [1.0, 2.0, 3.0]);
    assert_eq!(core.velocity(), [-4.0, 0.5, 8.0]);
    assert_eq!(core.parent(), Datum(0x8001_0002));
    assert_eq!(core.first_child(), Datum::NONE);
    assert_eq!(core.placement_index(), 7);
    assert_eq!(core.health(), 0.75);
    assert_eq!(core.damage_flags(), 0x14);
    assert_eq!(core.nodes_offset(), 0x130);
    assert_eq!(core.animation_manager(), -1);
    assert_eq!(core.netgame_equipment(), 0xff);
    assert_eq!(core.scale(), 1.0);
    assert_eq!(rec.field(ObjectCore::POSITION), core.position());
}

#[test]
fn a_field_write_changes_only_its_bytes_and_the_kind_part_is_kept() {
    let mut rec = ObjectRecord::with_core(0, 0, 0x140);
    rec.body[0x12c..].fill(0xab);
    let before = rec.body.clone();
    rec.set_field(ObjectCore::POSITION, [1.0, 2.0, 3.0]);
    let changed: Vec<usize> = (0..before.len()).filter(|&i| before[i] != rec.body[i]).collect();
    assert!(changed.iter().all(|&i| (0x64..0x70).contains(&i)), "{changed:?}");
    let mut core = rec.core();
    core.set_health(0.5);
    rec.set_core(&core);
    assert_eq!(rec.field(ObjectCore::HEALTH), 0.5);
    assert_eq!(rec.body[0x12c..], before[0x12c..], "the kind part is untouched");
    assert_eq!(rec.field(ObjectCore::PARENT), Datum::NONE, "a new record's links are none");
}

#[test]
#[should_panic(expected = "ObjectRecord::core: a body of 2 bytes is shorter than the core's 0x12c")]
fn a_body_shorter_than_the_core_is_a_named_panic() {
    let rec = ObjectRecord { body: vec![9, 8], ..Default::default() };
    let _ = rec.core();
}
