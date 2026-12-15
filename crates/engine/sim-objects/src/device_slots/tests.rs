use super::fake::*;
use super::*;
use crate::lights::block_on;

const PLACEMENT: u32 = 0x6300_0000;
const ONE_BITS: u32 = 0x3f80_0000;

fn body(f: &Fake, at: u32) -> u32 {
    f.u32(BODY + at)
}

#[test]
fn new_writes_the_empty_state_and_nothing_else() {
    let mut f = Fake::new();
    f.fill(BODY + 0x120, 0xb4, 0xaa);
    let eax = device_new(&mut f, OBJECT);
    // The body pointer with its low byte 1.
    assert_eq!(eax, 0x7000_0101);
    for at in [0x130, 0x13c, 0x18c, 0x194, 0x1ac, 0x1b4] {
        assert_eq!(body(&f, at), NONE, "{at:#x}");
    }
    for at in [0x190, 0x192, 0x19a, 0x1b0, 0x1b2, 0x1ba] {
        assert_eq!(f.u16(BODY + at), 0xffff, "{at:#x}");
    }
    for at in [0x198, 0x199, 0x1b8, 0x1b9] {
        assert_eq!(f.u8(BODY + at), 0xff, "{at:#x}");
    }
    for at in [0x19c, 0x19d, 0x1bc, 0x1bd] {
        assert_eq!(f.u8(BODY + at), 0, "{at:#x}");
    }
    for at in [0x19e, 0x1a0, 0x1a2, 0x1be, 0x1c0, 0x1c2] {
        assert_eq!(f.u16(BODY + at), 0, "{at:#x}");
    }
    assert_eq!(body(&f, 0x1a4), ONE_BITS);
    assert_eq!(body(&f, 0x1c4), ONE_BITS);
    assert_eq!(body(&f, 0x1a8), 0);
    assert_eq!(body(&f, 0x1c8), 0);
    for at in ZEROED {
        assert_eq!(body(&f, at), 0, "{at:#x}");
    }
    // The flag word, the values, the rate and what lies past are not new's.
    for at in [0x12c, 0x134, 0x138, 0x140, 0x144, 0x148, 0x168, 0x1cc] {
        assert_eq!(body(&f, at), 0xaaaa_aaaa, "{at:#x}");
    }
}

#[test]
fn delete_frees_only_the_groups_a_device_made() {
    let mut f = Fake::new();
    f.group(1, 0x0011, GROUP_PRIVATE, 0.5);
    f.group(2, 0x0022, 0, 0.75);
    f.freed_answer = 0x99;
    f.set_u32(BODY + at::POWER_GROUP, 0x0011_0001);
    f.set_u32(BODY + at::POSITION_GROUP, 0x0022_0002);
    f.set_u32(BODY + 0x14c, 0x1234_5678);
    let eax = block_on(device_delete(&mut f, OBJECT));
    assert_eq!(f.log, ["group_free 0x110001"]);
    // The position group's datum: it was not freed.
    assert_eq!(eax, 0x0022_0002);
    assert_eq!(body(&f, at::POWER_GROUP), NONE);
    assert_eq!(body(&f, at::POSITION_GROUP), NONE);
    assert_eq!(body(&f, 0x14c), 0);
}

#[test]
fn delete_answers_the_free_of_a_made_position_group() {
    let mut f = Fake::new();
    f.group(1, 0x0011, GROUP_PRIVATE, 0.5);
    f.group(2, 0x0022, GROUP_PRIVATE | 1, 0.75);
    f.freed_answer = 0x99;
    f.set_u32(BODY + at::POWER_GROUP, 0x0011_0001);
    f.set_u32(BODY + at::POSITION_GROUP, 0x0022_0002);
    let eax = block_on(device_delete(&mut f, OBJECT));
    assert_eq!(f.log, ["group_free 0x110001", "group_free 0x220002"]);
    assert_eq!(eax, 0x99);
}

#[test]
fn delete_of_a_device_with_no_groups_calls_nothing() {
    let mut f = Fake::new();
    f.set_u32(BODY + at::POWER_GROUP, NONE);
    f.set_u32(BODY + at::POSITION_GROUP, NONE);
    let eax = block_on(device_delete(&mut f, OBJECT));
    assert!(f.log.is_empty());
    assert_eq!(eax, NONE);
}

#[test]
fn lookup_answers_the_salted_datum_of_a_scenario_group() {
    let mut f = Fake::new();
    f.group(2, 0x1234, 0, 1.0);
    f.group(0, 0x8001, 0, 1.0);
    f.group(1, 0x0055, GROUP_PRIVATE, 1.0);
    assert_eq!(group_lookup(&f, 2), 0x1234_0002);
    // A negative salt keeps its bits.
    assert_eq!(group_lookup(&f, 0), 0x8001_0000);
    // A group a device made is not the scenario's.
    assert_eq!(group_lookup(&f, 1), NONE);
}

#[test]
fn lookup_refuses_an_index_outside_the_scenarios_blocks() {
    let f = Fake::new();
    assert_eq!(f.scenario_group_count(), 3);
    assert_eq!(group_lookup(&f, 3), NONE);
    assert_eq!(group_lookup(&f, -1), NONE);
    assert_eq!(group_lookup(&f, i16::MIN), NONE);
    assert_eq!(group_lookup(&f, 0x7fff), NONE);
    let mut empty = Fake::new();
    empty.groups_in_scenario = 0;
    assert_eq!(group_lookup(&empty, 0), NONE);
}

fn placed(f: &mut Fake, power: u16, position: u16, flags: u32) -> u32 {
    f.set_u16(PLACEMENT + 0x34, power);
    f.set_u16(PLACEMENT + 0x36, position);
    f.set_u32(PLACEMENT + 0x38, flags);
    block_on(device_placement(f, OBJECT, PLACEMENT))
}

#[test]
fn placement_takes_the_scenarios_groups_and_their_values() {
    let mut f = Fake::new();
    f.group(1, 0x0010, 0, 0.25);
    f.group(2, 0x0020, 0, 0.75);
    // Bits 3 and 4: the word's bits 0 and 1.
    let eax = placed(&mut f, 1, 2, 0x18);
    assert_eq!(body(&f, at::POWER_GROUP), 0x0010_0001);
    assert_eq!(body(&f, at::POSITION_GROUP), 0x0020_0002);
    assert_eq!(body(&f, at::POWER), 0.25f32.to_bits());
    assert_eq!(body(&f, at::POSITION), 0.75f32.to_bits());
    assert_eq!(body(&f, at::FLAGS), 0x83);
    assert_eq!(eax, 0x83);
    // No group was made; the overlays are selected in order.
    assert_eq!(f.log, ["overlay_a 0xe2000003", "overlay_b 0xe2000003"]);
}

#[test]
fn placement_makes_a_private_group_for_each_missing_one() {
    let mut f = Fake::new();
    f.new_groups = vec![0x0001_0004, 0x0002_0005];
    // Initially open (bit 0) and can change only once (bit 2).
    placed(&mut f, 0xffff, 0xffff, 5);
    assert_eq!(f.log[..2], ["group_new", "group_new"]);
    assert_eq!(body(&f, at::POWER_GROUP), 0x0001_0004);
    assert_eq!(body(&f, at::POSITION_GROUP), 0x0002_0005);
    // The power group is not off, so it starts at one; the position group is
    // open, so it does too.
    for (slot, flags) in [(4, GROUP_PRIVATE), (5, GROUP_PRIVATE | 1)] {
        let at = GROUP_DATA + slot * 12;
        assert_eq!(f.u32(at + 4), ONE_BITS, "{slot}");
        assert_eq!(f.u32(at + 8), ONE_BITS, "{slot}");
        assert_eq!(f.u16(at + 2), flags, "{slot}");
    }
    assert_eq!(body(&f, at::POWER), ONE_BITS);
    assert_eq!(body(&f, at::POSITION), ONE_BITS);
    // Neither bit 3 nor bit 4: only the wake bit.
    assert_eq!(body(&f, at::FLAGS), 0x80);
}

#[test]
fn placement_of_an_initially_off_closed_device_makes_zero_valued_groups() {
    let mut f = Fake::new();
    f.new_groups = vec![0x0001_0004, 0x0002_0005];
    // Initially off (bit 1) only.
    placed(&mut f, 0xffff, 0xffff, 2);
    for slot in [4, 5] {
        let at = GROUP_DATA + slot * 12;
        assert_eq!(f.u32(at + 4), 0, "{slot}");
        assert_eq!(f.u32(at + 8), 0, "{slot}");
        assert_eq!(f.u16(at + 2), GROUP_PRIVATE, "{slot}");
    }
    assert_eq!(body(&f, at::POWER), 0);
    assert_eq!(body(&f, at::POSITION), 0);
}

#[test]
fn placement_with_a_full_group_array_keeps_none_and_reads_zero() {
    let mut f = Fake::new();
    // No datum to answer: both groups come back -1; their values are read
    // from the table at index 0xffff, which holds nothing here.
    placed(&mut f, 0xffff, 0xffff, 0);
    assert_eq!(body(&f, at::POWER_GROUP), NONE);
    assert_eq!(body(&f, at::POSITION_GROUP), NONE);
    assert_eq!(body(&f, at::POWER), 0);
    assert_eq!(body(&f, at::POSITION), 0);
    // A group array that failed made no record.
    assert_eq!(f.u16(GROUP_DATA + 2), 0);
}

#[test]
fn placement_of_a_group_outside_the_scenario_stores_none() {
    let mut f = Fake::new();
    placed(&mut f, 9, 7, 0);
    assert_eq!(body(&f, at::POWER_GROUP), NONE);
    assert_eq!(body(&f, at::POSITION_GROUP), NONE);
}

#[test]
fn placement_keeps_the_flag_word_bits_it_does_not_own() {
    let mut f = Fake::new();
    f.set_u32(BODY + at::FLAGS, 0x100);
    f.group(0, 1, 0, 0.0);
    f.group(1, 2, 0, 0.0);
    placed(&mut f, 0, 1, 0x08);
    assert_eq!(body(&f, at::FLAGS), 0x100 | 1 | 0x80);
}

/// A body with an animation block at `+0x40` (the manager word `+12a`)
/// whose graph is `graph`.
fn animated(f: &mut Fake, graph: u32) -> u32 {
    let anim = BODY + 0x40;
    f.set_u16(BODY + 0x12a, 0x40);
    f.set_u32(anim + 0x68, graph);
    f.set_u32(anim + 0x70, 0x70);
    f.set_u32(anim + 0x74, 0x74);
    f.set_u32(anim + 0x78, 0x78);
    anim
}

#[test]
fn an_overlay_select_without_an_object_or_block_answers_the_name() {
    let mut f = Fake::new();
    assert_eq!(block_on(overlay_select(&mut f, POSITION_CHANNEL, OVERLAY_A, NONE)), OVERLAY_A & !0xff);
    f.set_u16(BODY + 0x12a, 0xffff);
    assert_eq!(block_on(overlay_select(&mut f, POSITION_CHANNEL, OVERLAY_A, OBJECT)), OVERLAY_A & !0xff);
    assert!(f.log.is_empty());
}

#[test]
fn an_overlay_select_the_channel_holds_only_marks() {
    let mut f = Fake::new();
    let anim = animated(&mut f, DEFINITION_DATUM);
    f.held = 1;
    f.mark_answer = 0x1234_5600;
    assert_eq!(block_on(overlay_select(&mut f, POWER_CHANNEL, OVERLAY_B, OBJECT)), 0x1234_5601);
    assert_eq!(f.log, [format!("held {anim:#x} {OVERLAY_B:#x} {:#x}", BODY + POWER_CHANNEL), format!("mark_chain {OBJECT:#x}")]);
}

#[test]
fn an_overlay_select_finds_and_starts_the_overlay() {
    let mut f = Fake::new();
    let anim = animated(&mut f, DEFINITION_DATUM);
    f.found = 0x0003_0002;
    f.started = 1;
    f.mark_answer = 0xabcd_ef00;
    assert_eq!(block_on(overlay_select(&mut f, POSITION_CHANNEL, OVERLAY_A, OBJECT)), 0xabcd_ef01);
    let record = BODY + POSITION_CHANNEL;
    assert_eq!(
        f.log[1],
        format!("find {OVERLAY_A:#x} {anim:#x} {:x?}", [DEFINITION, SLOT, 0x70, 0x74, 0x78, 0, 0, 0])
    );
    assert_eq!(f.log[2], format!("start {record:#x} {DEFINITION_DATUM:#x} {:x?}", [0x0003_0002, OVERLAY_A, NONE, NONE, 1]));
    assert_eq!(f.log.len(), 4);
}

#[test]
fn an_overlay_select_that_finds_nothing_or_has_no_graph_answers_zero() {
    let mut f = Fake::new();
    animated(&mut f, DEFINITION_DATUM);
    f.found = 0xffff_0000;
    f.started = 1;
    assert_eq!(block_on(overlay_select(&mut f, POSITION_CHANNEL, OVERLAY_A, OBJECT)) & 0xff, 0);
    assert_eq!(f.log.len(), 3);
    let mut f = Fake::new();
    animated(&mut f, NONE);
    assert_eq!(block_on(overlay_select(&mut f, POSITION_CHANNEL, OVERLAY_A, OBJECT)) & 0xff, 0);
    assert_eq!(f.log.len(), 2);
}
