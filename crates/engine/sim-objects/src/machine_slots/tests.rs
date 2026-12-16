use super::*;
use crate::device_slots::fake::*;
use crate::lights::block_on;

const PLACEMENT: u32 = 0x6400_0000;
const ENTRIES: u32 = 0x6500_0000;
const PATH_DATA: u32 = 0x6600_0000;
const PATH_TABLE: u32 = 0x6700_0000;

fn machine() -> Fake {
    let mut f = Fake::new();
    f.set_u32(BODY + at::DEFINITION, DEFINITION_DATUM);
    f.mark_answer = 0x4242;
    f
}

fn body(f: &Fake, at: u32) -> u32 {
    f.u32(BODY + at)
}

fn place(f: &mut Fake) -> u32 {
    block_on(machine_placement(f, OBJECT, PLACEMENT))
}

#[test]
fn placement_flags_set_the_word_bits_retail_maps_them_to() {
    // Each placement bit and the word bit it sets.
    for (bit, set) in [(0x01u8, 0x01u32), (0x20, 0x02), (0x02, 0x04), (0x10, 0x08), (0x04, 0x10), (0x08, 0x20)] {
        let mut f = machine();
        f.set_u32(BODY + at::WORD, 0x100);
        f.set_u16(DEFINITION + 0x130, 3);
        f.set_u8(PLACEMENT + 0x3c, bit);
        place(&mut f);
        assert_eq!(body(&f, at::WORD), 0x100 | set, "placement bit {bit:#x}");
    }
    let mut f = machine();
    f.set_u16(DEFINITION + 0x130, 3);
    f.set_u8(PLACEMENT + 0x3c, 0x3f);
    place(&mut f);
    assert_eq!(body(&f, at::WORD), 0x3f);
    // Bits 6 and 7 map to nothing.
    let mut f = machine();
    f.set_u16(DEFINITION + 0x130, 3);
    f.set_u8(PLACEMENT + 0x3c, 0xc0);
    place(&mut f);
    assert_eq!(body(&f, at::WORD), 0);
}

#[test]
fn a_policy_without_a_reference_finishes_the_placement() {
    // Cut out (2) and none (3): placed, nothing linked, the object marked.
    for policy in [2u16, 3, 9] {
        let mut f = machine();
        f.set_u16(DEFINITION + 0x130, policy);
        f.set_u32(BODY + at::OBJECT_FLAGS, 0x00c0_0010);
        let eax = place(&mut f);
        assert_eq!(eax, 0x4242, "policy {policy}");
        assert_eq!(f.log, [format!("mark {OBJECT:#x}")], "policy {policy}");
        // The reference bit is cleared, the placed bit set.
        assert_eq!(body(&f, at::OBJECT_FLAGS), 0x0080_0010, "policy {policy}");
        assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 0xffff);
    }
}

#[test]
fn the_discs_policy_marks_the_object_but_does_not_finish() {
    let mut f = machine();
    f.set_u16(DEFINITION + 0x130, 0);
    f.set_u32(BODY + at::OBJECT_FLAGS, 0x00c0_0010);
    let eax = place(&mut f);
    assert_eq!(eax, 0x4242);
    assert_eq!(f.log, [format!("mark {OBJECT:#x}")]);
    // Both bits were cleared and the placed bit is not set.
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x10);
}

/// A machine with policy 1 whose structure BSP 1 has reference 3, in a
/// pathfinding table of five whose entry 3 has its flag set.
fn linkable() -> Fake {
    let mut f = machine();
    f.set_u16(DEFINITION + 0x130, 1);
    f.bsp = 1;
    f.set_u32(PLACEMENT + 0x40, 2);
    f.set_u32(PLACEMENT + 0x44, ENTRIES);
    f.set_u16(ENTRIES + 4, 1);
    f.set_u16(ENTRIES + 6, 3);
    f.path_data = PATH_DATA;
    f.set_u32(PATH_DATA + 0x30, 5);
    f.set_u32(PATH_DATA + 0x34, PATH_TABLE);
    f.set_u8(PATH_TABLE + 3 * 0x1c, 1);
    f
}

#[test]
fn policy_one_links_the_structures_reference() {
    let mut f = linkable();
    let eax = place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 3);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x0040_0000 | 0x0080_0000);
    assert_eq!(f.log, [format!("path_link {OBJECT:#x} {PATH_DATA:#x}"), format!("mark {OBJECT:#x}")]);
    assert_eq!(eax, 0x4242);
}

#[test]
fn policy_one_stops_where_the_structure_has_nothing_to_link() {
    // No structure BSP loaded.
    let mut f = linkable();
    f.bsp = -1;
    place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 0xffff);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x0080_0000);
    assert_eq!(f.log, [format!("mark {OBJECT:#x}")]);

    // The BSP is past the placement's references.
    let mut f = linkable();
    f.bsp = 2;
    place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 0xffff);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x0080_0000);

    // The entry names no reference: the word is stored, the bit is not.
    let mut f = linkable();
    f.set_u16(ENTRIES + 6, 0xffff);
    place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 0xffff);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x0080_0000);

    // No pathfinding data in the structure: the reference is kept, nothing linked.
    let mut f = linkable();
    f.path_data = 0;
    place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 3);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x0040_0000 | 0x0080_0000);
    assert_eq!(f.log, [format!("mark {OBJECT:#x}")]);

    // The reference is past the data's count.
    let mut f = linkable();
    f.set_u32(PATH_DATA + 0x30, 3);
    place(&mut f);
    assert_eq!(f.log, [format!("mark {OBJECT:#x}")]);

    // The referenced record's flag is clear.
    let mut f = linkable();
    f.set_u8(PATH_TABLE + 3 * 0x1c, 0xfe);
    place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 3);
    assert_eq!(f.log, [format!("mark {OBJECT:#x}")]);
}

#[test]
fn policy_one_reads_the_entry_of_the_current_bsp() {
    let mut f = linkable();
    // Entry 0 names reference 4, whose flag is clear; BSP 0 reads it.
    f.set_u16(ENTRIES, 0);
    f.set_u16(ENTRIES + 2, 4);
    f.bsp = 0;
    place(&mut f);
    assert_eq!(f.u16(BODY + at::PATH_REFERENCE), 4);
    assert_eq!(f.log, [format!("mark {OBJECT:#x}")]);
}

#[test]
fn new_sets_the_elevator_pair_from_the_definitions_bit() {
    let mut f = machine();
    f.set_u8(DEFINITION + 0x11e, 0x04);
    f.set_u32(BODY + at::OBJECT_FLAGS, 0x10);
    let eax = machine_new(&mut f, OBJECT);
    assert_eq!(eax, 0x7000_0101);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x10 | 0x800 | 0x1000 | 0x2000);
    assert_eq!(f.u16(BODY + at::DOOR_START), 0xffff);
    assert_eq!(f.u16(BODY + at::DOOR_COUNT), 0);

    // Another bit of the word does not make an elevator; both flags clear.
    let mut f = machine();
    f.set_u8(DEFINITION + 0x11e, 0x03);
    f.set_u32(BODY + at::OBJECT_FLAGS, 0x3010);
    f.set_u16(BODY + at::DOOR_COUNT, 7);
    machine_new(&mut f, OBJECT);
    assert_eq!(body(&f, at::OBJECT_FLAGS), 0x10 | 0x800);
    assert_eq!(f.u16(BODY + at::DOOR_COUNT), 0);
}

#[test]
fn new_keeps_the_definitions_format_code_in_the_word() {
    for (format, bits) in [(0u8, 0x000u32), (1, 0x100), (2, 0x200)] {
        let mut f = machine();
        f.format = format;
        machine_new(&mut f, OBJECT);
        assert_eq!(body(&f, at::WORD), bits, "format {format}");
        assert_eq!(format_code(body(&f, at::WORD)), format);
    }
}

#[test]
fn a_halo_2_machine_keeps_its_word_as_retail_leaves_it() {
    let mut f = machine();
    f.set_u32(BODY + at::WORD, 0x4b);
    machine_new(&mut f, OBJECT);
    assert_eq!(body(&f, at::WORD), 0x4b);
    // A later placement ORs its bits and leaves the code alone.
    let mut g = machine();
    g.format = 2;
    machine_new(&mut g, OBJECT);
    g.set_u16(DEFINITION + 0x130, 3);
    g.set_u8(PLACEMENT + 0x3c, 0x3f);
    place(&mut g);
    assert_eq!(body(&g, at::WORD), 0x23f);
    assert_eq!(format_code(0x23f), 2);
}

const INDICES: u32 = 0x6800_0000;
const BITS: u32 = 0x6900_0000;
const WORDS: u32 = 0x6a00_0000;

fn doors() -> Fake {
    let mut f = machine();
    f.doors = Some(DoorTables { indices: INDICES, bits: BITS, words: WORDS });
    f
}

#[test]
fn delete_sets_each_entrys_bit_and_zeroes_its_word() {
    let mut f = doors();
    f.set_u16(BODY + at::DOOR_START, 2);
    f.set_u16(BODY + at::DOOR_COUNT, 3);
    // Entries 2, 3 and 4 map to bits 33 (word 1, bit 1), 5 and 34.
    f.set_u16(INDICES + 4, 33);
    f.set_u16(INDICES + 6, 5);
    f.set_u16(INDICES + 8, 34);
    f.set_u32(BITS, 0x1);
    f.set_u32(BITS + 4, 0x10);
    for i in 1..6u32 {
        f.set_u16(WORDS + 0x28 + 2 * i, 0xbeef);
    }
    let eax = machine_delete(&mut f, OBJECT);
    assert_eq!(eax, 5);
    assert_eq!(f.u32(BITS), 0x21);
    assert_eq!(f.u32(BITS + 4), 0x10 | 2 | 4);
    // Entries 2 to 4 only.
    let words: Vec<u16> = (1..6u32).map(|i| f.u16(WORDS + 0x28 + 2 * i)).collect();
    assert_eq!(words, [0xbeef, 0, 0, 0, 0xbeef]);
}

#[test]
fn delete_of_a_negative_bit_index_reaches_the_word_before_the_set() {
    let mut f = doors();
    f.set_u16(BODY + at::DOOR_START, 0);
    f.set_u16(BODY + at::DOOR_COUNT, 1);
    // -1: arithmetic shift gives word -1, the bit is 31.
    f.set_u16(INDICES, 0xffff);
    machine_delete(&mut f, OBJECT);
    assert_eq!(f.u32(BITS - 4), 0x8000_0000);
}

#[test]
fn delete_of_an_empty_range_touches_nothing() {
    let mut f = doors();
    f.set_u16(BODY + at::DOOR_START, 0xffff);
    f.set_u16(BODY + at::DOOR_COUNT, 0);
    // The header offset of the object: index 3, times 3.
    assert_eq!(machine_delete(&mut f, OBJECT), 9);
    assert!(f.mem.keys().all(|&a| !(BITS - 8..BITS + 8).contains(&a) && !(WORDS..WORDS + 0x40).contains(&a)));
}

const COMPONENTS: u32 = 0x6b00_0000;
const BODIES: u32 = 0x6c00_0000;
const RIGID_0: u32 = 0x6d00_0000;
const RIGID_1: u32 = 0x6d00_1000;
const NODE_LIST: u32 = 0x6e00_0000;
const BLOCK: u32 = 0x6f00_0000;
const MATRICES: u32 = 0x7200_0000;
const MODEL: u32 = 0x7100_0000;
const NODES: u32 = 0x7300_0000;
/// Component 2 of the array.
const COMPONENT: u32 = COMPONENTS + 2 * 0xa0;

/// A machine with component 2, holding two rigid bodies of type 6: the
/// first with one node (node 2), the second with none.
fn rigid() -> Fake {
    let mut f = machine();
    f.components = COMPONENTS;
    f.set_u32(BODY + at::COMPONENT, 0x00ab_0002);
    f.set_u32(COMPONENT + 0x70, BODIES);
    f.set_u32(COMPONENT + 0x74, 2);
    f.set_u32(BODIES + 0x40, RIGID_0);
    f.set_u32(BODIES + 0x48, NODE_LIST);
    f.set_u32(BODIES + 0x4c, 1);
    f.set_u32(BODIES + 0x60 + 0x40, RIGID_1);
    f.set_u32(BODIES + 0x60 + 0x4c, 0);
    f.set_u8(NODE_LIST, 2);
    f.types.insert(RIGID_0, 6);
    f.types.insert(RIGID_1, 6);
    f.pose = (0x1234_5601, BLOCK);
    f.set_u32(BLOCK + 0x48, MODEL);
    f.set_u32(BLOCK + 0x50, MATRICES);
    f.set_u32(MODEL + 0x3c, NODES);
    // Node 2 has no parent.
    f.set_u16(NODES + 2 * 0x90, 0xffff);
    f.set_u32(BODY + at::WORD, 0x141);
    f
}

fn wake(f: &mut Fake, flag: u32) -> u32 {
    block_on(machine_wake(f, OBJECT, flag))
}

#[test]
fn wake_with_the_flag_syncs_then_places_at_the_nodes_matrix() {
    let mut f = rigid();
    let eax = wake(&mut f, 1);
    assert_eq!(
        f.log,
        [
            format!("pose_block {OBJECT:#x}"),
            format!("rigid_type {RIGID_0:#x}"),
            format!("sync_a 0 {COMPONENT:#x}"),
            format!("sync_b 0 {COMPONENT:#x}"),
            // No parent: the block's own matrix, `+8`.
            format!("place {:#x} 0 {COMPONENT:#x}", BLOCK + 8),
            format!("rigid_type {RIGID_1:#x}"),
        ]
    );
    // The awake bit clears; the word is the answer.
    assert_eq!(body(&f, at::WORD), 0x101);
    assert_eq!(eax, 0x101);
}

#[test]
fn wake_without_the_flag_only_places_and_sets_the_awake_bit() {
    let mut f = rigid();
    f.set_u32(BODY + at::WORD, 0x100);
    // Node 2's parent is node 3: matrix 3 of the array, 0x34 bytes each.
    f.set_u16(NODES + 2 * 0x90, 3);
    // Only the low byte of the argument is the flag.
    let eax = wake(&mut f, 0x100);
    // 1d0ee0 reads the index (edi) and the component (esi) too.
    assert_eq!(f.log[2], format!("place_one {:#x} 0 {COMPONENT:#x}", MATRICES + 3 * 0x34));
    assert_eq!(f.log.len(), 4);
    assert_eq!(body(&f, at::WORD), 0x140);
    assert_eq!(eax, 0x140);
}

#[test]
fn wake_without_the_flag_hands_1d0ee0_the_bodys_own_index() {
    // Only body 1 has nodes. 1d0ee0 reads `[[esi+0x70] + edi*0x60 + 0x40]`:
    // edi must be the index (1), not 0 and not the byte offset (0x60), or
    // it reads past the array and calls through a null shape (Damnation's
    // machines, retail 115b10 at 115c23).
    let mut f = rigid();
    f.set_u32(BODY + at::WORD, 0x100);
    f.set_u32(BODIES + 0x4c, 0);
    f.set_u32(BODIES + 0x60 + 0x48, NODE_LIST);
    f.set_u32(BODIES + 0x60 + 0x4c, 1);
    wake(&mut f, 0);
    assert_eq!(
        f.log,
        [
            format!("pose_block {OBJECT:#x}"),
            format!("rigid_type {RIGID_0:#x}"),
            format!("rigid_type {RIGID_1:#x}"),
            format!("place_one {:#x} 1 {COMPONENT:#x}", BLOCK + 8),
        ]
    );
    assert_eq!(body(&f, at::WORD), 0x140);
}

#[test]
fn wake_skips_bodies_that_are_not_type_6() {
    let mut f = rigid();
    f.types.insert(RIGID_0, 2);
    wake(&mut f, 1);
    assert_eq!(f.log, [format!("pose_block {OBJECT:#x}"), format!("rigid_type {RIGID_0:#x}"), format!("rigid_type {RIGID_1:#x}")]);
    assert_eq!(body(&f, at::WORD), 0x101);
}

#[test]
fn wake_of_a_machine_with_no_component_answers_its_object() {
    let mut f = rigid();
    f.set_u32(BODY + at::COMPONENT, NONE);
    assert_eq!(wake(&mut f, 1), OBJECT);
    assert!(f.log.is_empty());
    assert_eq!(body(&f, at::WORD), 0x141);
}

#[test]
fn wake_stops_when_the_pose_fetch_fails() {
    let mut f = rigid();
    f.pose = (0x5500, BLOCK);
    assert_eq!(wake(&mut f, 1), 0x5500);
    assert_eq!(f.log, [format!("pose_block {OBJECT:#x}")]);
    assert_eq!(body(&f, at::WORD), 0x141);
}

#[test]
fn wake_of_a_component_with_no_bodies_still_sets_the_bit() {
    let mut f = rigid();
    f.set_u32(COMPONENT + 0x74, 0);
    f.set_u32(BODY + at::WORD, 0x100);
    assert_eq!(wake(&mut f, 0), 0x140);
    assert_eq!(f.log, [format!("pose_block {OBJECT:#x}")]);
}

fn sleep(f: &mut Fake) -> u32 {
    block_on(machine_sleep(f, OBJECT))
}

#[test]
fn sleep_syncs_each_rigid_body_of_type_6_and_clears_the_awake_bit() {
    let mut f = rigid();
    f.types.insert(RIGID_1, 3);
    let eax = sleep(&mut f);
    assert_eq!(
        f.log,
        [
            format!("rigid_type {RIGID_0:#x}"),
            format!("sync_a 0 {COMPONENT:#x}"),
            format!("sync_b 0 {COMPONENT:#x}"),
            format!("rigid_type {RIGID_1:#x}"),
        ]
    );
    assert_eq!(body(&f, at::WORD), 0x101);
    assert_eq!(eax, 0x101);
}

#[test]
fn sleep_of_a_machine_that_is_not_awake_does_nothing() {
    let mut f = rigid();
    f.set_u32(BODY + at::WORD, 0x101);
    // The answer is the header offset: object index 3, times 3.
    assert_eq!(sleep(&mut f), 9);
    assert!(f.log.is_empty());
    assert_eq!(body(&f, at::WORD), 0x101);
}

#[test]
fn sleep_of_an_awake_machine_with_no_component_answers_all_ones() {
    let mut f = rigid();
    f.set_u32(BODY + at::COMPONENT, NONE);
    assert_eq!(sleep(&mut f), NONE);
    assert!(f.log.is_empty());
    assert_eq!(body(&f, at::WORD), 0x141);
}
