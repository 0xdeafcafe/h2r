use super::fake::*;
use super::*;
use crate::lights::block_on;

const BODY: u32 = 0x7000_0100;
const DEF: u32 = 0x7100_0000;
const TAG: u32 = 0x0009_0005;
/// A group datum and the record it names.
const GROUP: u32 = 0x0044_0002;
const POWER_GROUP: u32 = 0x0033_0001;

#[test]
fn the_power_trigger_reads_the_datum_half_of_the_selected_reference() {
    assert_eq!(power_trigger_field(DEF, 1.0), DEF + 0x108);
    for value in [0.0, -0.0, -1.0, f32::NAN] {
        assert_eq!(power_trigger_field(DEF, value), DEF + 0x100);
    }
}

/// A control in object slot 3 (salt 0x0102): its body, its `ctrl` tag at
/// slot 5, the type and trigger words, call value 0.7 and the three
/// trigger tags' datums.
fn control(f: &mut Fake, kind: i16) -> u32 {
    let object = f.object(3, 0x0102, 8, BODY);
    f.set_u32(BODY + at::DEFINITION, TAG);
    f.tag(5, DEF);
    f.set_u16(DEF + def::TYPE, kind as u16);
    f.set_u16(DEF + def::TRIGGER, 0);
    f.set_f32(DEF + def::CALL_VALUE, 0.7);
    f.set_u32(DEF + def::ON, 0xa1);
    f.set_u32(DEF + def::OFF, 0xb2);
    f.set_u32(DEF + def::DENY, 0xc3);
    f.set_u32(BODY + at::POSITION_GROUP, GROUP);
    f.group(2, 0x44, 0, 0.25, 0.0);
    f.set_answer = 1;
    f.trigger_answer = 0x77;
    object
}

#[test]
fn the_round_reset_sets_each_group_in_use_to_its_second_float() {
    let mut f = Fake::new();
    f.set_u32(GROUPS + 0x38, 40);
    // In use: 0, 1, 3, 33 (the second word's bit 1) and 72, which lies past
    // the count of 40; 2 is free.
    f.set_u32(GROUP_BITS, 0b1011);
    f.set_u32(GROUP_BITS + 4, 0b10);
    f.set_u32(GROUP_BITS + 8, 1 << 8);
    f.group(0, 0x0010, 0b111, 0.5, 0.25);
    f.group(1, 0x0011, 0b010, 0.5, 1.0);
    f.group(2, 0x0022, 0b011, 0.5, 0.5);
    // A negative salt gives a datum with the high bit set.
    f.group(3, 0x8001, 0b100, 0.5, 0.0);
    f.group(33, 0x0200, 0b110, 0.5, 0.75);
    f.group(72, 0x0300, 0b010, 0.5, 0.125);
    assert_eq!(block_on(round_reset(&mut f)), 40, "the scan ends on the count");
    assert_eq!(
        f.log,
        ["immediate 0x100000 0.25", "immediate 0x110001 1.0", "immediate 0x80010003 0.0", "immediate 0x2000021 0.75"]
    );
    // Flag bit 1 is cleared in each, no other bit; the free group and the one past the
    // count are untouched.
    assert_eq!(f.u8(GROUP_DATA + 2), 0b101);
    assert_eq!(f.u8(GROUP_DATA + 12 + 2), 0);
    assert_eq!(f.u8(GROUP_DATA + 2 * 12 + 2), 0b011);
    assert_eq!(f.u8(GROUP_DATA + 3 * 12 + 2), 0b100);
    assert_eq!(f.u8(GROUP_DATA + 33 * 12 + 2), 0b100);
    assert_eq!(f.u8(GROUP_DATA + 72 * 12 + 2), 0b010);
}

#[test]
fn the_round_reset_of_no_groups_does_nothing() {
    let mut f = Fake::new();
    f.set_u32(GROUP_BITS, 0xffff_ffff);
    assert_eq!(block_on(round_reset(&mut f)), 0);
    assert!(f.log.is_empty());
}

#[test]
fn a_press_touches_only_a_control() {
    let mut f = Fake::new();
    let object = f.object(3, 0x0102, 7, BODY);
    f.set_u32(BODY + at::DEFINITION, TAG);
    assert_eq!(block_on(control_press(&mut f, object)), object, "a machine leaves its datum");
    assert!(f.log.is_empty());

    let object = control(&mut f, control::TOGGLE);
    f.set_u16(DEF + def::TRIGGER, 1);
    assert_eq!(block_on(control_press(&mut f, object)), DEF, "a trigger that is not 0 leaves the definition");
    assert!(f.log.is_empty());

    f.set_u16(DEF + def::TRIGGER, 0);
    f.trigger_answer = 0x1234;
    assert_eq!(block_on(control_press(&mut f, object)), 0x1234);
    assert_eq!(f.log, ["group_set 0x440002 1.0", "trigger 0x1020003 0xa1"]);
}

#[test]
fn a_toggle_sends_the_group_to_the_other_end() {
    for (value, sent, field) in [(0.25f32, "1.0", 0xa1u32), (0.75, "0.0", 0xb2), (0.5, "1.0", 0xa1), (0.0, "1.0", 0xa1), (1.0, "0.0", 0xb2)] {
        let mut f = Fake::new();
        let object = control(&mut f, control::TOGGLE);
        f.group(2, 0x44, 0, value, 0.0);
        let eax = block_on(control_use(&mut f, object));
        assert_eq!(f.log, [format!("group_set 0x440002 {sent}"), format!("trigger {object:#x} {field:#x}")], "{value}");
        assert_eq!(eax, 0x77);
    }
}

#[test]
fn a_toggle_of_a_nan_group_sends_one() {
    let mut f = Fake::new();
    let object = control(&mut f, control::TOGGLE);
    f.set_u32(GROUP_DATA + 2 * 12 + 4, 0x7fc0_0000);
    block_on(control_use(&mut f, object));
    assert_eq!(f.log[0], "group_set 0x440002 1.0");
}

#[test]
fn on_off_and_call_controls_send_their_value() {
    let cases = [
        (control::ON, "1.0", 0xa1u32),
        (control::OFF, "0.0", 0xb2),
        // The call value 0.7 is above one half: on. Exactly one half is not.
        (control::CALL, "0.7", 0xa1),
    ];
    for (kind, sent, field) in cases {
        let mut f = Fake::new();
        let object = control(&mut f, kind);
        block_on(control_use(&mut f, object));
        assert_eq!(f.log, [format!("group_set 0x440002 {sent}"), format!("trigger {object:#x} {field:#x}")], "{kind}");
    }
    for (value, field) in [(0.5f32, 0xb2u32), (0.5001, 0xa1), (-3.0, 0xb2), (f32::NAN, 0xb2)] {
        let mut f = Fake::new();
        let object = control(&mut f, control::CALL);
        f.set_f32(DEF + def::CALL_VALUE, value);
        block_on(control_use(&mut f, object));
        // The trigger follows the value sent, not a clamped one.
        assert_eq!(f.log[1], format!("trigger {object:#x} {field:#x}"), "{value}");
    }
}

#[test]
fn a_group_that_did_not_move_fires_the_deny_tag() {
    for kind in [control::TOGGLE, control::ON, control::OFF, control::CALL] {
        let mut f = Fake::new();
        let object = control(&mut f, kind);
        // `al` is what counts: the rest of `eax` is whatever 1071e0 left.
        f.set_answer = 0x1200;
        block_on(control_use(&mut f, object));
        assert_eq!(f.log[1], format!("trigger {object:#x} 0xc3"), "{kind}");

        let mut f = Fake::new();
        let object = control(&mut f, kind);
        f.set_answer = 0x1201;
        block_on(control_use(&mut f, object));
        assert_ne!(f.log[1], format!("trigger {object:#x} 0xc3"), "{kind}");
    }
}

#[test]
fn a_control_without_a_group_or_with_a_wild_type_does_nothing() {
    let mut f = Fake::new();
    let object = control(&mut f, control::TOGGLE);
    f.set_u32(BODY + at::POSITION_GROUP, NONE);
    assert_eq!(block_on(control_use(&mut f, object)), BODY, "the body's address stays in eax");
    assert!(f.log.is_empty());

    let object = control(&mut f, 4);
    assert_eq!(block_on(control_use(&mut f, object)), BODY);
    let object = control(&mut f, -1);
    assert_eq!(block_on(control_use(&mut f, object)), BODY);
    assert!(f.log.is_empty());
}

/// A device in slot 0x100 (so its slot times three is `0x300`) with a
/// power group 1 at `power` and a position group 2 with `flags`.
fn device(f: &mut Fake, power: f32, flags: u16) -> u32 {
    let object = f.object(0x100, 0x0005, 7, BODY);
    f.set_u32(BODY + at::POWER_GROUP, POWER_GROUP);
    f.set_u32(BODY + at::POSITION_GROUP, GROUP);
    f.group(1, 0x33, 0, power, 0.0);
    f.group(2, 0x44, flags, 0.0, 0.0);
    object
}

#[test]
fn a_powered_device_with_a_free_position_group_is_usable() {
    let mut f = Fake::new();
    let object = device(&mut f, 1.0, 0);
    // The group array's high word, the compare's equal flags, `al` 1.
    assert_eq!(device_usable(&f, object), 0x6100_4201);
    // "Can change only once" alone, or "has been set" alone, still usable.
    for flags in [1, 2, 4] {
        let object = device(&mut f, 1.0, flags);
        assert_eq!(device_usable(&f, object), 0x6100_4201, "{flags}");
    }
}

#[test]
fn a_device_is_not_usable_unless_its_power_group_is_exactly_one() {
    for (power, ah) in [(0.5f32, 0x03u32), (0.999_999_9, 0x03), (1.000_000_1, 0x02), (2.0, 0x02), (0.0, 0x03), (f32::NAN, 0x47)] {
        let mut f = Fake::new();
        let object = device(&mut f, power, 0);
        assert_eq!(device_usable(&f, object), 0x6100_0000 | ah << 8, "{power}");
    }
}

#[test]
fn a_change_once_group_already_set_and_the_refusal_flag_stop_use() {
    let mut f = Fake::new();
    let object = device(&mut f, 1.0, 3);
    assert_eq!(device_usable(&f, object), 0x6100_4200);
    let object = device(&mut f, 1.0, 0);
    f.set_u8(BODY + at::FLAGS, 2);
    assert_eq!(device_usable(&f, object), 0x6100_4200);
    // The other bits of the flag byte do not.
    f.set_u8(BODY + at::FLAGS, 0xfd);
    assert_eq!(device_usable(&f, object), 0x6100_4201);
}

#[test]
fn a_device_without_a_position_group_is_not_usable() {
    let mut f = Fake::new();
    let object = device(&mut f, 1.0, 0);
    f.set_u32(BODY + at::POSITION_GROUP, NONE);
    // Its slot times three, low byte cleared.
    assert_eq!(device_usable(&f, object), 0x300);
}

#[test]
fn a_device_without_a_power_group_reads_past_the_array_and_is_not_usable() {
    let mut f = Fake::new();
    let object = device(&mut f, 1.0, 0);
    f.set_u32(BODY + at::POWER_GROUP, NONE);
    // The record at index 0xffff holds nothing: 0.0, below one.
    assert_eq!(device_usable(&f, object), 0x6100_0300);
}

#[test]
fn only_a_control_is_usable_from_a_side() {
    let mut f = Fake::new();
    f.marker = Some(Marker { eax: 1, forward: [1.0, 0.0, 0.0] });
    // A machine, a stale datum (wrong salt), a free slot, none.
    let machine = f.object(3, 0x0102, 7, BODY);
    assert_eq!(block_on(usable_from_side(&mut f, machine, 0x7200_0000)), 1);
    let control = f.object(4, 0x0103, 8, BODY + 0x1000);
    assert_eq!(block_on(usable_from_side(&mut f, (control & 0xffff) | 0x0999_0000, 0x7200_0000)), 1);
    assert_eq!(block_on(usable_from_side(&mut f, 9, 0x7200_0000)), 1);
    assert_eq!(block_on(usable_from_side(&mut f, NONE, 0x7200_0000)), 1);
    assert!(f.log.is_empty());
}

#[test]
fn a_control_marked_any_side_is_usable_from_everywhere() {
    let mut f = Fake::new();
    let control = f.object(4, 0x0103, 8, BODY + 0x1000);
    f.set_u8(BODY + 0x1000 + at::CONTROL_FLAGS, 0xf1);
    // The body's address with the low byte 1; no marker call.
    assert_eq!(block_on(usable_from_side(&mut f, control, 0x7200_0000)), 0x7000_1101);
    assert!(f.log.is_empty());
}

const FACING: u32 = 0x7200_0000;

fn facing(f: &mut Fake, v: [f32; 3]) {
    for (i, c) in v.into_iter().enumerate() {
        f.set_f32(FACING + 4 * i as u32, c);
    }
}

#[test]
fn a_control_is_usable_from_in_front_of_its_marker_only() {
    let marker = |eax: u32| Marker { eax, forward: [1.0, 0.0, 0.0] };
    let cases = [
        // Looking the way the marker faces: behind it. Not usable, the
        // marker's eax with the low byte cleared.
        ([1.0f32, 0.0, 0.0], marker(0x00ab_0001), 0x00ab_0000u32),
        ([0.5, 3.0, -2.0], marker(0x00ab_0001), 0x00ab_0000),
        // Looking against it, across it, or at nothing: usable.
        ([-1.0, 0.0, 0.0], marker(0x00ab_0001), 0x00ab_0001),
        ([0.0, 1.0, 0.0], marker(0x00ab_0001), 0x00ab_0001),
        ([0.0, 0.0, 0.0], marker(0x00ab_0001), 0x00ab_0001),
        ([f32::NAN, 0.0, 0.0], marker(0x00ab_0001), 0x00ab_0001),
        // Only a marker found once counts; its high bytes stay.
        ([1.0, 0.0, 0.0], marker(0x00ab_0000), 0x00ab_0001),
        ([1.0, 0.0, 0.0], marker(0x00ab_0002), 0x00ab_0001),
        ([1.0, 0.0, 0.0], marker(0x00ab_ffff), 0x00ab_ff01),
        // The count is the low word of eax.
        ([1.0, 0.0, 0.0], marker(0xffff_0001), 0xffff_0000),
    ];
    for (look, marker, want) in cases {
        let mut f = Fake::new();
        let control = f.object(4, 0x0103, 8, BODY + 0x1000);
        facing(&mut f, look);
        f.marker = Some(marker);
        assert_eq!(block_on(usable_from_side(&mut f, control, FACING)), want, "{look:?} {marker:?}");
        assert_eq!(f.log, [format!("marker {control:#x}")]);
    }
}

#[test]
fn the_side_test_sums_y_and_z_before_x() {
    // x*fx = 1e8, y*fy = -1e8, z*fz = 1: retail adds (y + z) = -1e8 first
    // (the 1 is lost), then x, to 0, which is not above zero. In x, y, z
    // order the sum would be 1.
    let mut f = Fake::new();
    let control = f.object(4, 0x0103, 8, BODY + 0x1000);
    facing(&mut f, [1.0e8, -1.0e8, 1.0]);
    f.marker = Some(Marker { eax: 1, forward: [1.0, 1.0, 1.0] });
    assert_eq!(block_on(usable_from_side(&mut f, control, FACING)), 1);
}

/// The interaction test's scene: player 3's unit in slot 6 with a facing,
/// a powered control (slot 4) at a position and a radius.
fn scene(f: &mut Fake) -> (u32, u32) {
    f.set_u32(PLAYER_DATA + 3 * 0x21c + 0x2c, 0x0006_0006);
    f.object(6, 0x0006, 0, 0x7300_0000);
    f.set_f32(0x7300_0000 + at::FACING, 1.0);
    let candidate = f.object(4, 0x0103, 8, BODY);
    f.set_f32(BODY + at::CENTRE, 5.0);
    f.set_f32(BODY + at::RADIUS, 0.75);
    // Usable from any side, powered, with a free position group.
    f.set_u8(BODY + at::CONTROL_FLAGS, 1);
    f.set_u32(BODY + at::POWER_GROUP, POWER_GROUP);
    f.set_u32(BODY + at::POSITION_GROUP, GROUP);
    f.group(1, 0x33, 0, 1.0, 0.0);
    f.group(2, 0x44, 0, 0.0, 0.0);
    f.aim_answer = 1;
    f.consider_answer = 0xabc1;
    (candidate, 0x7400_0000)
}

#[test]
fn a_usable_device_in_the_players_aim_is_offered_to_the_best_record() {
    let mut f = Fake::new();
    let (candidate, best) = scene(&mut f);
    let eax = block_on(interaction_test(&mut f, candidate, 0x0001_0003, best));
    assert_eq!(eax, 0xabc1);
    assert_eq!(
        f.log,
        [
            "view 0x60006".to_string(),
            format!("aim {:#x} {VIEW:#x} {:#x} 0x{:x}", BODY + 0x30, 0x7300_0000u32 + 0x168, 0.75f32.to_bits()),
            format!("consider {best:#x} {candidate:#x} 0x10003"),
        ]
    );
}

#[test]
fn each_failed_test_ends_the_interaction_test_with_its_eax() {
    // The aim misses.
    let mut f = Fake::new();
    let (candidate, best) = scene(&mut f);
    f.aim_answer = 0x1100;
    assert_eq!(block_on(interaction_test(&mut f, candidate, 3, best)), 0x1100);
    assert_eq!(f.log.len(), 2);

    // Behind the control's front marker.
    let mut f = Fake::new();
    let (candidate, best) = scene(&mut f);
    f.set_u8(BODY + at::CONTROL_FLAGS, 0);
    f.set_f32(0x7300_0000 + at::FACING, 1.0);
    f.marker = Some(Marker { eax: 0x0050_0001, forward: [1.0, 0.0, 0.0] });
    assert_eq!(block_on(interaction_test(&mut f, candidate, 3, best)), 0x0050_0000);
    assert_eq!(f.log.len(), 3);
    assert!(f.log[2].starts_with("marker"));

    // Not powered.
    let mut f = Fake::new();
    let (candidate, best) = scene(&mut f);
    f.group(1, 0x33, 0, 0.5, 0.0);
    assert_eq!(block_on(interaction_test(&mut f, candidate, 3, best)), 0x6100_0300);
    assert_eq!(f.log.len(), 2);
}

#[test]
fn notify_flags_and_marks_each_device_of_the_tree_depth_first() {
    let mut f = Fake::new();
    f.mark_answer = 0x5a;
    // root (machine) -> a (scenery) -> a1 (control); root -> b (light
    // fixture); b -> b1 (crate, not a device).
    let root = f.object(1, 1, 7, 0x7500_0000);
    let a = f.object(2, 1, 6, 0x7500_1000);
    let a1 = f.object(3, 1, 8, 0x7500_2000);
    let b = f.object(4, 1, 9, 0x7500_3000);
    let b1 = f.object(5, 1, 11, 0x7500_4000);
    for body in [0x7500_0000, 0x7500_1000, 0x7500_2000, 0x7500_3000, 0x7500_4000] {
        f.set_u32(body + at::CHILD, NONE);
        f.set_u32(body + at::SIBLING, NONE);
    }
    f.set_u32(0x7500_0000 + at::CHILD, a);
    f.set_u32(0x7500_1000 + at::SIBLING, b);
    f.set_u32(0x7500_1000 + at::CHILD, a1);
    f.set_u32(0x7500_3000 + at::CHILD, b1);
    for body in [0x7500_0000u32, 0x7500_2000, 0x7500_3000] {
        f.set_u32(body + at::FLAGS, 0x81);
    }
    let eax = block_on(notify(&mut f, root));
    assert_eq!(f.log, [format!("mark {root:#x}"), format!("mark {a1:#x}"), format!("mark {b:#x}")]);
    for body in [0x7500_0000u32, 0x7500_2000, 0x7500_3000] {
        assert_eq!(f.u32(body + at::FLAGS), 0x85, "{body:#x}");
    }
    assert_eq!(f.u32(0x7500_1000 + at::FLAGS), 0, "scenery is not a device");
    assert_eq!(f.u32(0x7500_4000 + at::FLAGS), 0);
    // The root's last child's body.
    assert_eq!(eax, 0x7500_3000);
}

#[test]
fn notify_answers_the_mark_for_a_lone_device_and_the_datum_for_a_lone_other() {
    let mut f = Fake::new();
    f.mark_answer = 0x5a;
    let device = f.object(1, 1, 9, 0x7500_0000);
    f.set_u32(0x7500_0000 + at::CHILD, NONE);
    assert_eq!(block_on(notify(&mut f, device)), 0x5a);
    let scenery = f.object(2, 1, 6, 0x7500_1000);
    f.set_u32(0x7500_1000 + at::CHILD, NONE);
    assert_eq!(block_on(notify(&mut f, scenery)), scenery);
    assert_eq!(f.log.len(), 1);
}

#[test]
fn the_prompt_is_the_definitions_action_string() {
    let mut f = Fake::new();
    let object = control(&mut f, 0);
    f.set_u32(DEF + def::ACTION, 0x0500_1234);
    assert_eq!(control_prompt(&f, object), 0x0500_1234);
    assert!(f.log.is_empty(), "a read only");
}

/// A machine (type 7) with the position group `GROUP` and no children.
fn machine(f: &mut Fake) -> u32 {
    let object = f.object(3, 0x0102, 7, BODY);
    f.set_u32(BODY + at::CHILD, NONE);
    f.set_u32(BODY + at::POSITION_GROUP, GROUP);
    f.set_u32(BODY + at::FLAGS, 0);
    f.group(2, 0x44, 0, 0.25, 0.0);
    f.mark_answer = 1;
    object
}

fn net(immediate: bool, position: Option<f32>, target: Option<f32>) -> Network {
    Network { immediate, position, target }
}

#[test]
fn a_network_position_sets_the_body_and_the_group_value_and_notifies() {
    let mut f = Fake::new();
    let object = machine(&mut f);
    f.set_f32(BODY + at::POSITION_NEXT, 9.0);
    block_on(network_apply(&mut f, object, net(false, Some(0.75), None)));
    assert_eq!(f.f32(BODY + at::POSITION), 0.75);
    assert_eq!(f.f32(BODY + at::POSITION_NEXT), 0.0, "the word after is cleared");
    assert_eq!(f.f32(GROUP_DATA + 2 * 12 + 4), 0.75, "the group's value");
    assert_eq!(f.u32(BODY + at::FLAGS), 4, "notify flags a change");
    assert_eq!(f.log, [format!("mark {object:#x}")]);
}

#[test]
fn a_network_position_out_of_range_is_ignored_and_a_nan_passes() {
    for bad in [-0.1f32, 1.5] {
        let mut f = Fake::new();
        let object = machine(&mut f);
        block_on(network_apply(&mut f, object, net(false, Some(bad), Some(bad))));
        assert!(f.log.is_empty(), "{bad}: {:?}", f.log);
        assert_eq!(f.u32(BODY + at::FLAGS), 0);
    }
    let mut f = Fake::new();
    let object = machine(&mut f);
    block_on(network_apply(&mut f, object, net(false, Some(f32::NAN), None)));
    assert!(f.f32(BODY + at::POSITION).is_nan(), "comiss against a NaN takes neither branch");
}

#[test]
fn a_network_target_moves_the_group_or_sets_it_at_once() {
    let mut f = Fake::new();
    let object = machine(&mut f);
    block_on(network_apply(&mut f, object, net(false, None, Some(1.0))));
    assert_eq!(f.log, [format!("group_set {GROUP:#x} 1.0")]);
    assert_eq!(f.u32(BODY + at::FLAGS), 0);

    let mut f = Fake::new();
    let object = machine(&mut f);
    block_on(network_apply(&mut f, object, net(true, None, Some(0.0))));
    assert_eq!(f.log, [format!("immediate {GROUP:#x} 0.0"), format!("mark {object:#x}")]);
    assert_eq!(f.u32(BODY + at::FLAGS), 0x80, "bit 7, as 107370 sets");
}

#[test]
fn a_network_target_for_a_device_without_a_group_does_nothing() {
    let mut f = Fake::new();
    let object = machine(&mut f);
    f.set_u32(BODY + at::POSITION_GROUP, NONE);
    block_on(network_apply(&mut f, object, net(true, Some(0.5), Some(0.5))));
    assert_eq!(f.f32(BODY + at::POSITION), 0.5, "the body still takes the position");
    assert_eq!(f.log, [format!("mark {object:#x}")], "notify's mark only");
}

/// Two devices in slots 3 and 4, both of definition `DEF`: the first's
/// power group and the second's position group are `GROUP`; the second has
/// an effect. The iterator answers both.
fn group_world(f: &mut Fake) -> (u32, u32) {
    let first = f.object(3, 0x0102, 7, BODY);
    let second = f.object(4, 0x0103, 8, BODY + 0x400);
    for body in [BODY, BODY + 0x400] {
        f.set_u32(body + at::DEFINITION, TAG);
        f.set_u32(body + at::POWER_GROUP, NONE);
        f.set_u32(body + at::POSITION_GROUP, NONE);
    }
    f.set_u32(BODY + at::POWER_GROUP, GROUP);
    f.set_u32(BODY + 0x400 + at::POSITION_GROUP, GROUP);
    f.set_u32(BODY + 0x400 + 0xd4, 0x55);
    f.tag(5, DEF);
    f.set_u32(DEF + 0x100, 0xd0);
    f.set_u32(DEF + 0x108, 0x10c);
    f.group(2, 0x44, 0, 0.25, 0.0);
    f.next = vec![(BODY, first), (BODY + 0x400, second)];
    (first, second)
}

#[test]
fn a_group_set_moves_the_group_and_tells_its_devices() {
    let mut f = Fake::new();
    let (first, second) = group_world(&mut f);
    assert_eq!(block_on(group_set(&mut f, GROUP, 2.0)), 1);
    assert_eq!(f.f32(GROUP_DATA + 2 * 12 + 4), 1.0, "clamped to 1");
    assert_eq!(f.u16(GROUP_DATA + 2 * 12 + 2), 2, "the set flag");
    assert_eq!(f.u32(ITERATOR), DEVICES);
    assert_eq!(f.u32(ITERATOR + 12), 0x8686_8686);
    assert_eq!(
        f.log,
        [
            format!("next {ITERATOR:#x}"),
            format!("group trigger {first:#x} 0x10c"),
            format!("mark {first:#x}"),
            format!("next {ITERATOR:#x}"),
            "effect 0x55 0x800".to_owned(),
            format!("mark {second:#x}"),
            format!("next {ITERATOR:#x}"),
        ]
    );
}

#[test]
fn a_group_set_to_zero_triggers_the_decreasing_tag() {
    let mut f = Fake::new();
    let (first, _) = group_world(&mut f);
    assert_eq!(block_on(group_set(&mut f, GROUP, -3.0)), 1);
    assert_eq!(f.f32(GROUP_DATA + 2 * 12 + 4), 0.0);
    assert_eq!(f.log[1], format!("group trigger {first:#x} 0xd0"));
}

#[test]
fn a_group_set_that_cannot_move_answers_zero() {
    // No group, the same value, and a group set once already.
    let mut f = Fake::new();
    group_world(&mut f);
    assert_eq!(block_on(group_set(&mut f, NONE, 0.5)), 0);
    assert_eq!(block_on(group_set(&mut f, GROUP, 0.25)), 0);
    f.group(2, 0x44, 3, 0.25, 0.0);
    assert_eq!(block_on(group_set(&mut f, GROUP, 0.5)), 0);
    assert!(f.log.is_empty());
    // Once without set moves; a NaN is never equal.
    f.group(2, 0x44, 1, 0.25, 0.0);
    assert_eq!(block_on(group_set(&mut f, GROUP, f32::NAN)), 1);
    assert!(f.f32(GROUP_DATA + 2 * 12 + 4).is_nan());
    assert_eq!(f.u16(GROUP_DATA + 2 * 12 + 2), 3);
}
