//! The device script leaves (`0x107190`, `0x107370`, `0x107430`, `0x107590`,
//! `0x1075e0`, `0x107630`, `0x108600`, `0x108670` and the group walk of
//! `0x1071e0` with its triggers), on hand-worked values read off the retail
//! disassembly; `sim_bridge`'s `hs_differential` runs each against the lifted
//! evaluator too (docs/engine/sim-objects/devices.md, "Tests").
use super::*;
use crate::hs_runtime::device_steps;
use guest_layout::entry::{self, Cx, EntryFuture, Regs, Ret};
use guest_layout::tags::TAG_ENTRIES_GLOBAL;
use guest_layout::testing::FakeGuest;

const GROUPS: u32 = 0x004e_0328;
const ARRAY: u32 = 0x0060_0000;
const DATA: u32 = 0x0060_0100;
const BODIES: u32 = 0x0061_0000;
const GROUP_ARRAY: u32 = 0x0062_0000;
const GROUP_DATA: u32 = 0x0062_0100;
const TAGS: u32 = 0x0063_0000;
const DEFINITION: u32 = 0x0063_1000;
const STACK: u32 = 0x0030_0000;
const NONE: u32 = u32::MAX;
/// The handle of slot `i` (salt 1).
const fn handle(i: u32) -> u32 {
    0x0001_0000 | i
}
const MACHINE: u32 = handle(0);
const CONTROL: u32 = handle(1);
const SCENERY: u32 = handle(2);

fn body(i: u32) -> u32 {
    BODIES + 0x400 * i
}

fn bits(x: f32) -> u32 {
    x.to_bits()
}

fn real(m: &FakeGuest, at: u32) -> f32 {
    f32::from_bits(m.u32(at).unwrap())
}

/// Three objects: a machine (type 7), a control (8) and a scenery (6), the
/// machine's first child the control and the control's next sibling the
/// scenery; no parents. Device groups 0 and 1 with value 0 and no flags. The
/// definition tag of every body (`+0`, tag 0) has no trigger tags.
fn world() -> FakeGuest {
    let mut g = FakeGuest::new();
    g.map(OBJECTS, 4)
        .map(GROUPS, 4)
        .map(TAG_ENTRIES_GLOBAL, 4)
        .map(ARRAY, 0x100)
        .map(DATA, 0x100)
        .map(BODIES, 0x1000)
        .map(GROUP_ARRAY, 0x100)
        .map(GROUP_DATA, 0x100)
        .map(TAGS, 0x100)
        .map(DEFINITION, 0x400)
        .map(STACK - 0x8000, 0x10000);
    g.put_u32(OBJECTS, ARRAY).put_u32(ARRAY + 0x38, 3).put_u32(ARRAY + 0x24, 12).put_u32(ARRAY + 0x44, DATA);
    g.put_u32(GROUPS, GROUP_ARRAY).put_u32(GROUP_ARRAY + 0x44, GROUP_DATA);
    g.put_u32(TAG_ENTRIES_GLOBAL, TAGS).put_u32(TAGS + 8, DEFINITION);
    for (i, ty) in [7u8, 8, 6].into_iter().enumerate() {
        let i = i as u32;
        let slot = DATA + 12 * i;
        g.put_u16(slot, 1).put_u8(slot + 2, 0).put_u8(slot + 3, ty).put_u32(slot + 8, body(i));
        g.put_u8(body(i) + 0xaa, ty);
        for at in [0x0c, 0x10, 0x14, 0xd4, 0x130, 0x13c] {
            g.put_u32(body(i) + at, NONE);
        }
    }
    g.put_u32(body(0) + 0x10, CONTROL).put_u32(body(1) + 0x0c, SCENERY);
    for field in [0x100, 0x108] {
        g.put_u32(DEFINITION + field, NONE);
    }
    g
}

/// The slot flag byte of slot `i`: bit 1 set means marked.
fn marked(g: &FakeGuest, i: u32) -> bool {
    g.u8(DATA + 12 * i + 2).unwrap() & 2 != 0
}

fn group(g: &FakeGuest, n: u32) -> (u16, f32) {
    (g.u16(GROUP_DATA + 12 * n + 2).unwrap(), real(g, GROUP_DATA + 12 * n + 4))
}

#[test]
fn set_power_tells_the_device_and_its_children_stores_the_value_and_sets_the_group() {
    let mut g = world();
    g.put_u32(body(0) + 0x130, 1);
    leaf_device_set_power(&mut g, bits(0.5), MACHINE).unwrap();
    assert_eq!(real(&g, body(0) + 0x134), 0.5);
    // The notify: the machine and its child control take flag 4; the scenery
    // (the control's sibling, not a device) takes none.
    assert_eq!(g.u32(body(0) + 0x12c).unwrap(), 4);
    assert_eq!(g.u32(body(1) + 0x12c).unwrap(), 4);
    assert_eq!(g.u32(body(2) + 0x12c).unwrap(), 0);
    assert!(marked(&g, 0) && marked(&g, 1) && !marked(&g, 2));
    assert_eq!(group(&g, 1), (2, 0.5), "the group takes flag 2 and the value");
    assert_eq!(group(&g, 0), (0, 0.0));
}

#[test]
fn set_power_with_no_device_or_no_group_does_what_remains() {
    let mut g = world();
    leaf_device_set_power(&mut g, bits(0.5), NONE).unwrap();
    assert_eq!(g.u32(body(0) + 0x134).unwrap(), 0);
    // The group is none: the value is still stored and the device marked.
    leaf_device_set_power(&mut g, bits(0.75), MACHINE).unwrap();
    assert_eq!(real(&g, body(0) + 0x134), 0.75);
    assert!(marked(&g, 0));
    assert_eq!(group(&g, 1), (0, 0.0));
}

#[test]
fn a_group_set_clamps_answers_whether_it_moved_and_skips_a_busy_group() {
    let mut g = world();
    g.put_u32(body(0) + 0x13c, 1);
    assert_eq!(leaf_device_group_set_desired_value(&mut g, 1, bits(2.0)).unwrap(), 1, "1.0 after the clamp");
    assert_eq!(group(&g, 1), (2, 1.0));
    assert_eq!(leaf_device_group_set_desired_value(&mut g, 1, bits(1.5)).unwrap(), 0, "already at 1.0");
    assert_eq!(leaf_device_group_set_desired_value(&mut g, 1, bits(-1.0)).unwrap(), 1, "0.0 after the clamp");
    assert_eq!(group(&g, 1), (2, 0.0));
    // Both animating (1) and set (2): left alone.
    g.put_u16(GROUP_DATA + 12 + 2, 3);
    assert_eq!(leaf_device_group_set_desired_value(&mut g, 1, bits(0.5)).unwrap(), 0);
    assert_eq!(group(&g, 1), (3, 0.0));
    assert_eq!(leaf_device_group_set_desired_value(&mut g, NONE, bits(0.5)).unwrap(), 0);
    // The device on the position group (`+0x13c`) was marked by the first set.
    assert!(marked(&g, 0));
}

#[test]
fn set_position_marks_the_device_and_answers_the_group_sets_answer() {
    let mut g = world();
    g.put_u32(body(0) + 0x13c, 0);
    assert_eq!(leaf_device_set_desired_position(&mut g, bits(0.5), MACHINE).unwrap(), 1);
    assert_eq!(group(&g, 0), (2, 0.5));
    assert_eq!(leaf_device_set_desired_position(&mut g, bits(0.5), MACHINE).unwrap(), 0);
    assert_eq!(leaf_device_set_desired_position(&mut g, bits(0.5), NONE).unwrap(), 0);
    // A device with no position group is only marked.
    let mut g = world();
    assert_eq!(leaf_device_set_desired_position(&mut g, bits(0.5), CONTROL).unwrap(), 0);
    assert!(marked(&g, 1) && !marked(&g, 0));
}

#[test]
fn the_trigger_group_uses_a_signed_slot_and_skips_none() {
    use sim_objects::device::TriggerKind;
    let mut m = FakeGuest::new();
    assert_eq!(device_trigger_kind(&m, NONE), Ok(None));
    m.put_u32(TAG_ENTRIES_GLOBAL, TAGS).put_u32(TAGS - 32, 0x6566_6665);
    assert_eq!(device_trigger_kind(&m, 0xe000_fffe), Ok(Some(TriggerKind::Effect)));
}

#[test]
fn a_walk_that_reaches_an_effect_trigger_hands_the_rest_to_the_driver() {
    const EFFECT_TAG: u32 = 3;
    let mut g = world();
    // The machine's power group is 1; the definition's decreasing trigger
    // (`+0x100`) names tag 3, an effect; the increasing (`+0x108`) a sound.
    g.put_u32(body(0) + 0x130, 1).put_u32(DEFINITION + 0x100, EFFECT_TAG).put_u32(DEFINITION + 0x108, 4);
    g.put_u32(TAGS + (EFFECT_TAG << 4), 0x6566_6665).put_u32(TAGS + (4 << 4), 0x736e_6421);
    // The group rests at 1.0, so 0.0 moves it down and takes the decreasing
    // trigger.
    g.put_f32(GROUP_DATA + 12 + 4, 1.0);
    let fault = leaf_device_group_set_desired_value(&mut g, 1, bits(0.0));
    assert!(matches!(fault, Err(MemFault { addr: 0, len: 1, write: false })), "a trigger to start: the body stops");
    assert_eq!(group(&g, 1).0, 2, "the group was set before the walk");
    assert!(!marked(&g, 0), "the walk's marks come after its trigger");
    let pending = device_steps::take().expect("the rest of the walk");
    assert_eq!(pending.answer, 1);
    assert_eq!(
        pending.steps,
        [DeviceStep::Trigger { device: MACHINE, field: EFFECT_TAG }, DeviceStep::Mark(MACHINE)]
    );
    assert_eq!(device_trigger_kind(&g, EFFECT_TAG).unwrap(), Some(sim_objects::device::TriggerKind::Effect));
    assert_eq!(device_trigger_kind(&g, 4).unwrap(), Some(sim_objects::device::TriggerKind::Sound));
    assert_eq!(device_trigger_kind(&g, 5).unwrap(), Some(sim_objects::device::TriggerKind::Nothing));
    assert_eq!(device_trigger_kind(&g, NONE).unwrap(), None);
}

/// The driver's run of a walk: the effect start with its marker words in a
/// frame, the sound start with the tag in `ebx`, then the mark.
#[test]
fn the_driver_starts_the_effect_and_the_sound_then_marks() {
    let mut g = world();
    g.put_u32(TAGS + (3 << 4), 0x6566_6665).put_u32(TAGS + (4 << 4), 0x736e_6421);
    g.map(0x0046_8780, 0x40).put_u32(0x0046_87a8, 0x71_0001).put_u32(0x0046_8788, 0x71_0002);
    g.put_u16(body(0) + 0xc2, 0x1234).put_u32(body(0) + 0xc4, 0x3f00_0001).put_u32(body(0) + 0xc8, 0x3f00_0002);
    g.put_u32(body(0) + 0x134, 0x0102_0304).put_u32(body(0) + 0x140, 0x3e80_0000);
    let pending = device_steps::Pending {
        steps: vec![
            DeviceStep::Trigger { device: MACHINE, field: 3 },
            DeviceStep::Trigger { device: MACHINE, field: 4 },
            DeviceStep::Trigger { device: MACHINE, field: 5 },
            DeviceStep::Mark(MACHINE),
        ],
        answer: 7,
    };
    let f = move |cx: Cx| -> EntryFuture {
        let pending = pending.clone();
        Box::pin(async move {
            let answer = device_steps::run(&cx, 0x40, pending).await;
            Ok(Ret::new(answer, 0))
        })
    };
    let run = entry::testing::run(&f, g, Regs { esp: STACK, ..Default::default() }, |_, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(7, 0)));
    let [effect, sound] = run.calls.as_slice() else { panic!("two callouts, got {:?}", run.calls) };
    assert_eq!(effect.target, device_steps::EFFECT_AT);
    assert_eq!((effect.edx, effect.xmm0), (Some(MACHINE), Some(0x3e80_0000)));
    assert_eq!(effect.args, vec![3, 0x0102_0304, 0, 0]);
    let frame = effect.ebx.expect("the marker frame");
    assert_eq!(
        [run.guest.u32(frame).unwrap(), run.guest.u32(frame + 4).unwrap(), run.guest.u32(frame + 8).unwrap()],
        [0x3f00_0001, 0x3f00_0002, 0x1234]
    );
    assert_eq!(sound.target, device_steps::SOUND_ON_OBJECT);
    assert_eq!((sound.eax, sound.ecx, sound.ebx, sound.edx), (Some(0x71_0001), Some(0x71_0002), Some(4), Some(MACHINE)));
    assert_eq!(sound.args, vec![MACHINE, NONE, 1.0f32.to_bits()]);
    assert!(marked(&run.guest, 0), "the step after the callouts ran");
}

#[test]
fn the_immediate_group_set_stores_the_clamped_value_at_once_with_no_rate() {
    let mut g = world();
    g.put_u32(body(0) + 0x130, 1).put_u32(body(1) + 0x13c, 1);
    g.put_u32(body(0) + 0x138, 0x1111_1111).put_u32(body(1) + 0x144, 0x2222_2222);
    leaf_device_group_set_actual_value(&mut g, 1, bits(2.0)).unwrap();
    assert_eq!(group(&g, 1).1, 1.0);
    assert_eq!((real(&g, body(0) + 0x134), g.u32(body(0) + 0x138).unwrap()), (1.0, 0));
    assert_eq!((real(&g, body(1) + 0x140), g.u32(body(1) + 0x144).unwrap()), (1.0, 0));
    assert_eq!((g.u32(body(0) + 0x12c).unwrap(), g.u32(body(1) + 0x12c).unwrap()), (4, 4), "told");
    assert!(marked(&g, 0) && marked(&g, 1) && !marked(&g, 2));
    // No flags change: the immediate set does not take flag 2.
    assert_eq!(group(&g, 1).0, 0);
    leaf_device_group_set_actual_value(&mut g, 1, bits(-3.0)).unwrap();
    assert_eq!(group(&g, 1).1, 0.0);
    // A NaN is stored as it is.
    leaf_device_group_set_actual_value(&mut g, 1, 0x7fc0_0000).unwrap();
    assert_eq!(g.u32(GROUP_DATA + 12 + 4).unwrap(), 0x7fc0_0000);
    leaf_device_group_set_actual_value(&mut g, NONE, bits(0.5)).unwrap();
}

#[test]
fn the_immediate_position_sets_the_group_then_flag_0x80_and_marks() {
    let mut g = world();
    g.put_u32(body(0) + 0x13c, 0);
    leaf_device_set_actual_position(&mut g, MACHINE, bits(0.25)).unwrap();
    assert_eq!(group(&g, 0).1, 0.25);
    assert_eq!(real(&g, body(0) + 0x140), 0.25);
    assert_eq!(g.u32(body(0) + 0x12c).unwrap(), 4 | 0x80);
    assert!(marked(&g, 0));
    // No group: flag 0x80 and the mark alone.
    leaf_device_set_actual_position(&mut g, CONTROL, bits(0.25)).unwrap();
    assert_eq!(g.u32(body(1) + 0x12c).unwrap(), 4 | 0x80, "told as the machine's child by the first call");
    assert!(marked(&g, 1));
    leaf_device_set_actual_position(&mut g, NONE, bits(0.25)).unwrap();
}

#[test]
fn the_automatic_flags_are_bits_0_and_1_of_the_machine_word_and_a_true_flag_clears_them() {
    let mut g = world();
    leaf_device_operates_automatically_set(&mut g, 0, MACHINE).unwrap();
    assert_eq!(g.u32(body(0) + 0x1cc).unwrap(), 1, "false: bit 0 set");
    leaf_device_closes_automatically_set(&mut g, 0, MACHINE).unwrap();
    assert_eq!(g.u32(body(0) + 0x1cc).unwrap(), 3);
    leaf_device_operates_automatically_set(&mut g, 0x02, MACHINE).unwrap(); // the low byte of 0x102: a nonzero flag is true
    assert_eq!(g.u32(body(0) + 0x1cc).unwrap(), 2, "true: bit 0 cleared");
    leaf_device_closes_automatically_set(&mut g, 1, MACHINE).unwrap();
    assert_eq!(g.u32(body(0) + 0x1cc).unwrap(), 0);
    assert!(marked(&g, 0));
    // A control is no machine; none is none.
    leaf_device_operates_automatically_set(&mut g, 0, CONTROL).unwrap();
    assert_eq!((g.u32(body(1) + 0x1cc).unwrap_or(0), marked(&g, 1)), (0, false));
    leaf_device_operates_automatically_set(&mut g, 0, NONE).unwrap();
}

#[test]
fn the_change_only_once_more_flag_takes_bit_0_and_loses_bit_1() {
    let mut g = world();
    g.put_u32(body(0) + 0x130, 1).put_u32(body(1) + 0x13c, 1);
    g.put_u8(GROUP_DATA + 12 + 2, 0b110);
    leaf_device_group_change_only_once_more_set(&mut g, 1, 1).unwrap();
    assert_eq!(g.u8(GROUP_DATA + 12 + 2).unwrap(), 0b101);
    assert!(marked(&g, 0) && marked(&g, 1) && !marked(&g, 2));
    leaf_device_group_change_only_once_more_set(&mut g, 0, 1).unwrap();
    assert_eq!(g.u8(GROUP_DATA + 12 + 2).unwrap(), 0b100);
    leaf_device_group_change_only_once_more_set(&mut g, 1, NONE).unwrap();
}

/// The move `0 -> 1` in 2 s, easing in and out for 0.5 s each, from rest:
/// the cruise rate `1 / (1.5 + ...)`: `(2 - 0.5 - 0.5) + 0.25 + 0.25 = 1.5`,
/// rate `1 / 1.5`; each ease's word is half the rate over its time, and
/// the distance the ease-out leaves is `1 - rate / 4`.
#[test]
fn an_animate_position_with_eases_sets_the_block_from_the_hand_worked_move() {
    let mut g = world();
    g.put_u32(body(0) + 0x12c, 0x8 | 0x20);
    leaf_device_animate_position(&mut g, bits(1.0), bits(2.0), bits(0.5), bits(0.5), 0, MACHINE).unwrap();
    assert_eq!(g.u32(body(0) + 0x12c).unwrap(), 0x8, "flag 0x20 clears");
    let block = body(0) + 0x14c;
    let rate = 1.0f32 / 1.5;
    assert_eq!(real(&g, block + 0x18), rate);
    assert_eq!((real(&g, block), real(&g, block + 8), real(&g, block + 0xc)), (0.0, 0.0, 1.0));
    assert_eq!((real(&g, block + 4), real(&g, block + 0x1c)), (0.0, 2.0));
    assert!((real(&g, block + 0x10) - rate / 4.0).abs() < 1e-6, "{}", real(&g, block + 0x10));
    assert!((real(&g, block + 0x14) - (1.0 - rate / 4.0)).abs() < 1e-6, "{}", real(&g, block + 0x14));
    assert!(marked(&g, 0));
}

#[test]
fn an_animate_position_with_no_time_or_no_distance_leaves_the_block_at_rest() {
    let mut g = world();
    g.put_u32(body(0) + 0x12c, 0x8);
    let block = body(0) + 0x14c;
    // No time: the block is at the target, the words zero but `+0x1c`.
    g.put_u32(block, bits(0.25)).put_u32(block + 0x18, 0x5555_5555);
    leaf_device_animate_position(&mut g, bits(0.75), bits(0.0), bits(1.0), bits(1.0), 1, MACHINE).unwrap();
    assert_eq!(
        [0, 4, 8, 0xc, 0x10, 0x14, 0x18, 0x1c].map(|i| g.u32(block + i).unwrap()),
        [bits(0.75), 0, bits(0.75), bits(0.75), 0, 0, 0, 0]
    );
    // No distance: the same.
    g.put_u32(block, bits(0.5));
    leaf_device_animate_position(&mut g, bits(0.5), bits(3.0), bits(1.0), bits(1.0), 0, MACHINE).unwrap();
    assert_eq!(
        [0, 4, 8, 0xc, 0x10, 0x14, 0x18, 0x1c].map(|i| g.u32(block + i).unwrap()),
        [bits(0.5), 0, bits(0.5), bits(0.5), 0, 0, 0, bits(3.0)]
    );
}

#[test]
fn an_animate_position_starts_from_the_blocks_rate_when_asked_and_needs_flag_bit_3() {
    let mut g = world();
    let block = body(0) + 0x14c;
    // Without bit 3 nothing happens, and the device is not marked.
    leaf_device_animate_position(&mut g, bits(1.0), bits(2.0), bits(0.0), bits(0.0), 1, MACHINE).unwrap();
    assert_eq!(g.u32(block + 0xc).unwrap(), 0);
    assert!(!marked(&g, 0));
    // No ease: rate = distance / time; rate now is the block's `+4` word.
    g.put_u32(body(0) + 0x12c, 0x8).put_u32(block + 4, bits(0.5));
    leaf_device_animate_position(&mut g, bits(1.0), bits(2.0), bits(0.0), bits(0.0), 1, MACHINE).unwrap();
    assert_eq!(real(&g, block + 4), 0.5, "the rate now rides in the block");
    assert_eq!(real(&g, block + 0x18), 0.5);
    assert!(marked(&g, 0));
    // A scenery is no device.
    leaf_device_animate_position(&mut g, bits(1.0), bits(2.0), bits(0.0), bits(0.0), 1, SCENERY).unwrap();
    assert_eq!(g.u32(body(2) + 0x14c + 0xc).unwrap_or(0), 0);
}

#[test]
fn an_animate_overlay_uses_flag_bit_4_clears_bit_6_and_starts_from_rest() {
    let mut g = world();
    g.put_u32(body(0) + 0x12c, 0x10 | 0x40 | 0x8);
    leaf_device_animate_overlay(&mut g, bits(1.0), bits(2.0), bits(0.0), bits(0.0), MACHINE).unwrap();
    assert_eq!(g.u32(body(0) + 0x12c).unwrap(), 0x10 | 0x8);
    let block = body(0) + 0x16c;
    assert_eq!((real(&g, block + 0xc), real(&g, block + 0x18), real(&g, block + 0x1c)), (1.0, 0.5, 2.0));
    assert_eq!(g.u32(body(0) + 0x14c + 0xc).unwrap(), 0, "the position block is not touched");
    assert!(marked(&g, 0));
    // Flag bit 4 clear: nothing.
    g.put_u32(body(0) + 0x12c, 0x8);
    g.put_u32(block + 0xc, 0);
    leaf_device_animate_overlay(&mut g, bits(1.0), bits(2.0), bits(0.0), bits(0.0), MACHINE).unwrap();
    assert_eq!(g.u32(block + 0xc).unwrap(), 0);
}
