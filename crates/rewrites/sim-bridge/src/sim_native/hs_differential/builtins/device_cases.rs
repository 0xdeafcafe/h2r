//! The device builtins over a world with devices in it (docs/rewrites/sim-objects/devices.md,
//! "Slices", slice 2): the generated cases reach only the argument edges on
//! objects that are no device, so these make object 0 a machine and object 2
//! a control, put the device groups' words where the walks read them, and run
//! each builtin over the values that tell its branches apart.
//!
//! No definition names an effect or a sound, so no walk reaches a trigger
//! that makes a guest call (the harness cannot answer one;
//! `engine::hs_runtime::device_steps` has its own test of that call).
use super::{BODIES, BODY_SIZE, Case, DEFINITION, GROUP_DATA, World, word};

/// The device group the first machine's power and position groups name, and
/// the one its position group and the control's power group name.
const POWER_GROUP: u32 = 2;
const POSITION_GROUP: u32 = 3;
/// The tag word a trigger of "no tag" is.
const NONE: u32 = u32::MAX;

fn real(v: f32) -> u32 {
    v.to_bits()
}

/// The words that make object 0 a machine and object 2 a control, and set
/// the groups' words: group 2 at rest (value 0, no flags), group 3 changed
/// once (flag 1, value 1).
fn pokes(w: &World, definition_trigger: u32, effect: u32) -> Vec<(u32, Vec<u8>)> {
    let (machine, control) = (BODIES, BODIES + 2 * BODY_SIZE);
    let group = |g: u32| GROUP_DATA + g * 12;
    vec![
        (w.slots[0] + 3, vec![7]),
        (w.slots[2] + 3, vec![8]),
        (machine + 0xaa, vec![7]),
        (control + 0xaa, vec![8]),
        word(machine + 0x130, POWER_GROUP),
        word(machine + 0x13c, POSITION_GROUP),
        word(control + 0x130, POSITION_GROUP),
        word(control + 0x13c, NONE),
        word(machine + 0x12c, 0x18),
        word(control + 0x12c, 0x8),
        word(machine + 0x1cc, 0x5),
        word(machine + 0xd4, effect),
        word(machine + 0x14c, real(0.5)),
        word(machine + 0x150, real(0.25)),
        word(DEFINITION + 0x100, definition_trigger),
        word(DEFINITION + 0x108, definition_trigger),
        (group(POWER_GROUP) + 2, vec![0, 0]),
        word(group(POWER_GROUP) + 4, real(0.0)),
        (group(POSITION_GROUP) + 2, vec![1, 0]),
        word(group(POSITION_GROUP) + 4, real(1.0)),
    ]
}

pub(super) fn cases(w: &World, game: (u32, u16, u8, u16), cases: &mut Vec<Case>) {
    let mut add = |evaluate: u32, arguments: &[u32], pokes: Vec<(u32, Vec<u8>)>| {
        cases.push(Case { evaluate, arguments: arguments.to_vec(), game, pokes })
    };
    let [machine, other, control] = w.objects;
    // The first case of each run sets the world up; the later ones go on
    // from the state the earlier left (the same in both copies).
    let set_up = || pokes(w, NONE, NONE);
    let values = [0.0, 0.25, 0.5, 1.0, 1.5, -0.5];

    // `device_group_set`: (a name word, group, value).
    add(0x002a_4970, &[0, POWER_GROUP, real(0.5)], set_up());
    add(0x002a_4970, &[0, POWER_GROUP, real(0.5)], Vec::new());
    add(0x002a_4970, &[0, POWER_GROUP, real(1.5)], Vec::new());
    add(0x002a_4970, &[0, POSITION_GROUP, real(0.0)], set_up());
    add(0x002a_4970, &[0, POSITION_GROUP, real(0.5)], pokes(w, 0, 0x1234));
    add(0x002a_4970, &[0, NONE, real(0.5)], Vec::new());
    // `device_set_position`: the machine's group is 3; the other objects
    // have none or are no device.
    for v in values {
        add(0x002a_47f0, &[machine, real(v)], set_up());
    }
    add(0x002a_47f0, &[control, real(0.5)], set_up());
    add(0x002a_47f0, &[other, real(0.5)], set_up());
    add(0x002a_47f0, &[NONE, real(0.5)], Vec::new());
    // `device_set_power`: the notify, the value, the mark and the group.
    for v in values {
        add(0x002a_4730, &[machine, real(v)], set_up());
    }
    add(0x002a_4730, &[control, real(0.75)], set_up());
    add(0x002a_4730, &[other, real(0.75)], set_up());
    // `device_set_position_immediate`.
    for v in values {
        add(0x002a_48c0, &[machine, real(v)], set_up());
    }
    add(0x002a_48c0, &[control, real(0.5)], set_up());
    add(0x002a_48c0, &[other, real(0.5)], set_up());
    // `device_group_set_immediate`: both groups, a value outside 0..1, a
    // NaN, none.
    for g in [POWER_GROUP, POSITION_GROUP, 5, NONE] {
        for v in [0.5, 2.0, -1.0, f32::NAN] {
            add(0x002a_49d0, &[g, real(v)], set_up());
        }
    }
    // `device_operates_automatically_set` and `device_closes_automatically_set`.
    for evaluate in [0x002a_4aa0, 0x002a_4af0] {
        for object in [machine, control, other, NONE] {
            for flag in [0, 1, 2, 0x102] {
                add(evaluate, &[object, flag], set_up());
            }
        }
    }
    // `device_group_change_only_once_more_set`.
    for g in [POWER_GROUP, POSITION_GROUP, 5, NONE] {
        for flag in [0, 1, 2] {
            add(0x002a_4b40, &[g, flag], set_up());
        }
    }
    // `device_animate_position`: (device, position, seconds, ease in, ease
    // out, from rate). A move that fits, one whose eases are cut, one that
    // is none (no time, no distance), a start from the block's own rate and
    // out-of-range reals.
    for object in [machine, control, other, NONE] {
        let moves: [([f32; 4], u32); 12] = [
            ([0.75, 2.0, 0.5, 0.5], 0),
            ([0.75, 2.0, 0.5, 0.5], 1),
            ([0.0, 1.0, 2.0, 2.0], 0),
            ([1.0, 1.0, 0.0, 0.0], 1),
            ([0.5, 0.0, 0.5, 0.5], 1),
            ([0.5, 4.0, 1.0, 1.0], 1),
            ([0.5, 4.0, 3.0, 3.0], 0),
            ([0.5, 1e-5, 0.5, 0.5], 1),
            ([2.0, 3.0, -1.0, 0.25], 1),
            ([-1.0, 3.0, 1.0, -0.25], 0),
            ([0.25, f32::NAN, 0.5, 0.5], 1),
            ([f32::NAN, 2.0, 0.5, 0.5], 0),
        ];
        for ([position, seconds, ease_in, ease_out], from_rate) in moves {
            add(
                0x002a_4c50,
                &[object, real(position), real(seconds), real(ease_in), real(ease_out), from_rate],
                set_up(),
            );
        }
    }
    // `device_animate_overlay`.
    for object in [machine, control, other, NONE] {
        for [position, seconds, ease_in, ease_out] in [
            [0.75, 2.0, 0.5, 0.5],
            [0.0, 1.0, 2.0, 2.0],
            [0.5, 4.0, 3.0, 3.0],
            [0.5, 0.0, 0.5, 0.5],
            [2.0, 3.0, -1.0, 0.25],
        ] {
            add(0x002a_4cb0, &[object, real(position), real(seconds), real(ease_in), real(ease_out)], set_up());
        }
    }
}
