//! The shared helpers of the mark walks over a plain in-memory guest.

use super::*;
use crate::damage::guest::fake::Mem;
use crate::limits::ObjectLimits;
use crate::object_core::ObjectCore;

const NONE: u32 = u32::MAX;

/// A relocated array for 4,096 slots, away from retail's words.
const MOVED: u32 = 0x0080_0000;
/// The objects array's global's pointee, and the data its slots live in.
const ARRAY: u32 = 0x0062_0000;
const DATA: u32 = 0x0061_0000;

fn raised() -> Marks {
    let m = Marks::sized(MOVED, &ObjectLimits::scaled(0x1000, 0x20_0000));
    assert_eq!(marks::check(&m), Ok(()));
    m
}

/// The objects array with `slots` as `(slot, body)`: a 12-byte element whose `+8` is the body.
fn objects(slots: &[(u32, u32)]) -> Mem {
    let mut m = Mem::new();
    m.write_u32(points::OBJECTS.base, ARRAY);
    m.write_u32(ARRAY + DatumArray::DATA.offset, DATA);
    for &(slot, body) in slots {
        m.write_u32(DATA + slot * 12 + 8, body);
    }
    m
}

#[test]
fn begin_bumps_the_generation_and_holds_the_in_use_byte() {
    let marks = Marks::RETAIL;
    let mut m = Mem::new();
    m.write_u32(marks.generation, 41);
    assert_eq!(begin(&mut m, &marks), 42);
    assert_eq!(m.read_u32(marks.generation), 42);
    assert_eq!(m.read_u8(marks.active), 1);
}

#[test]
fn begin_wraps_the_generation_at_the_top_of_a_word() {
    let marks = Marks::RETAIL;
    let mut m = Mem::new();
    m.write_u32(marks.generation, u32::MAX);
    assert_eq!(begin(&mut m, &marks), 0);
    assert_eq!(m.read_u32(marks.generation), 0);
    assert_eq!(m.read_u8(marks.active), 1);
}

#[test]
fn end_clears_the_in_use_byte_and_keeps_the_generation() {
    let marks = Marks::RETAIL;
    let mut m = Mem::new();
    m.write_u32(marks.generation, 41);
    begin(&mut m, &marks);
    end(&mut m, &marks);
    assert_eq!(m.read_u8(marks.active), 0);
    assert_eq!(m.read_u32(marks.generation), 42);
}

#[test]
fn stamp_marks_an_unmarked_object_once() {
    for marks in [Marks::RETAIL, raised()] {
        let mut m = Mem::new();
        m.write_u32(marks.generation, 41);
        let generation = begin(&mut m, &marks);
        let handle = 0xe200_0123;
        let at = marks.at(handle).unwrap();
        assert_eq!(m.read_u32(at), 0);
        assert!(stamp(&mut m, &marks, handle, "test"), "the first time");
        assert_eq!(m.read_u32(at), generation);
        assert!(!stamp(&mut m, &marks, handle, "test"), "the second time");
        assert_eq!(m.read_u32(at), generation);
        // Another salt names the same slot.
        assert!(!stamp(&mut m, &marks, 0x1111_0123, "test"), "the slot, not the salt");
    }
}

#[test]
fn stamp_leaves_the_neighbouring_marks_alone() {
    let marks = raised();
    let mut m = Mem::new();
    begin(&mut m, &marks);
    assert!(stamp(&mut m, &marks, 0xe200_0010, "test"));
    for slot in [0xf, 0x11] {
        assert_eq!(m.read_u32(marks.at(slot).unwrap()), 0, "slot {slot:#x}");
    }
}

#[test]
fn stamp_marks_again_after_the_next_begin() {
    for marks in [Marks::RETAIL, raised()] {
        let mut m = Mem::new();
        m.write_u32(marks.generation, 41);
        let handle = 0xe200_0007;
        let at = marks.at(handle).unwrap();
        assert_eq!(begin(&mut m, &marks), 42);
        assert!(stamp(&mut m, &marks, handle, "test"));
        end(&mut m, &marks);
        assert_eq!(begin(&mut m, &marks), 43);
        assert_eq!(m.read_u32(at), 42, "the old mark stays until stamped");
        assert!(stamp(&mut m, &marks, handle, "test"), "a different generation is unmarked");
        assert_eq!(m.read_u32(at), 43);
        assert!(!stamp(&mut m, &marks, handle, "test"));
    }
}

#[test]
fn stamp_treats_a_slot_past_the_marks_as_marked_and_writes_nothing() {
    // Inside and past the raised array's 4,096 slots, and past retail's 2,048.
    let marks = raised();
    let mut m = Mem::new();
    m.write_u32(marks.generation, 4);
    begin(&mut m, &marks);
    assert!(stamp(&mut m, &marks, 0xe200_0fff, "test"), "the last slot");
    assert_eq!(m.read_u32(MOVED + 4 * 0xfff), 5);
    let past = logging::gap::carry_on(|| stamp(&mut m, &marks, 0xe200_1000, "test"));
    assert!(!past, "the first slot past");
    assert_eq!(m.read_u32(marks.end()), 0, "nothing past the array");
    assert_eq!(m.read_u32(marks.generation), 5);
    assert_eq!(m.read_u8(marks.active), 1);

    let retail = Marks::RETAIL;
    let mut m = Mem::new();
    begin(&mut m, &retail);
    assert!(stamp(&mut m, &retail, 0x7ff, "test"), "retail's last slot");
    let past = logging::gap::carry_on(|| stamp(&mut m, &retail, 0x800, "test"));
    assert!(!past, "retail's first slot past");
    assert_eq!(m.read_u32(retail.end()), 0, "nothing at the objects array's global");
    assert_eq!(m.read_u32(retail.generation), 1);
}

#[test]
fn i16_of_is_the_low_half_as_a_signed_value() {
    assert_eq!(i16_of(0x8000), i16::MIN);
    assert_eq!(i16_of(0xffff), -1);
    assert_eq!(i16_of(0x7fff), i16::MAX);
    assert_eq!(i16_of(0), 0);
    assert_eq!(i16_of(0x1234_8001), -0x7fff, "the high half is dropped");
    assert_eq!(i16_of(0xffff_7fff), 0x7fff);
}

#[test]
fn sx16_is_the_low_half_sign_extended_to_a_word() {
    assert_eq!(sx16(0x8000), 0xffff_8000);
    assert_eq!(sx16(0xffff), 0xffff_ffff);
    assert_eq!(sx16(0x7fff), 0x7fff);
    assert_eq!(sx16(0), 0);
    assert_eq!(sx16(0x1234_8001), 0xffff_8001, "the high half is dropped");
    assert_eq!(sx16(0xffff_7fff), 0x7fff);
}

#[test]
fn objects_data_is_the_data_word_of_the_array_the_global_names() {
    let m = objects(&[]);
    assert_eq!(objects_data(&m), DATA);
}

#[test]
fn body_of_reads_the_body_word_of_the_handles_slot() {
    let m = objects(&[(1, 0x0100_0100), (2, 0x0100_0200), (0x900, 0x0100_9000)]);
    assert_eq!(body_of(&m, 0xe200_0001), 0x0100_0100);
    assert_eq!(body_of(&m, 0xe200_0002), 0x0100_0200);
    assert_eq!(body_of(&m, 0xe200_0900), 0x0100_9000);
    assert_eq!(body_of(&m, 0xe200_0003), 0, "a slot nothing wrote");
}

#[test]
fn body_of_ignores_the_salt() {
    let m = objects(&[(0x34, 0x0100_3400)]);
    for salt in [0x0000, 0x0001, 0xe200, 0xffff] {
        assert_eq!(body_of(&m, salt << 16 | 0x34), 0x0100_3400, "salt {salt:#x}");
    }
}

#[test]
fn object_body_reads_from_the_data_it_is_given() {
    let m = objects(&[(5, 0x0100_0500)]);
    assert_eq!(object_body(&m, DATA, 0xe200_0005), 0x0100_0500);
    // Another data address, another array: slot 5 is 60 bytes in.
    let mut other = Mem::new();
    other.write_u32(0x0070_0000 + 5 * 12 + 8, 0x0200_0500);
    assert_eq!(object_body(&other, 0x0070_0000, 0x0000_0005), 0x0200_0500);
}

/// The parent word of each `(slot, body, parent)`.
fn parented(slots: &[(u32, u32, u32)]) -> Mem {
    let bodies: Vec<(u32, u32)> = slots.iter().map(|&(slot, body, _)| (slot, body)).collect();
    let mut m = objects(&bodies);
    for &(_, body, parent) in slots {
        m.write_u32(ObjectCore::PARENT.at(body), parent);
    }
    m
}

#[test]
fn root_parent_of_an_object_without_a_parent_is_itself() {
    let m = parented(&[(1, 0x0100_0100, NONE)]);
    assert_eq!(root_parent(&m, DATA, 0xe200_0001), 0xe200_0001);
}

#[test]
fn root_parent_follows_the_chain_to_the_object_with_no_parent() {
    let m = parented(&[(1, 0x0100_0100, 0xe200_0002), (2, 0x0100_0200, 0xe200_0903), (0x903, 0x0100_9300, NONE)]);
    assert_eq!(root_parent(&m, DATA, 0xe200_0001), 0xe200_0903, "the root's own handle, as its child holds it");
    assert_eq!(root_parent(&m, DATA, 0xe200_0002), 0xe200_0903);
    assert_eq!(root_parent(&m, DATA, 0xe200_0903), 0xe200_0903);
}
