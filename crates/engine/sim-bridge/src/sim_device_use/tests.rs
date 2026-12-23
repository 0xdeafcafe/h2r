//! The typed group set against the lifted `1071e0` on one memory and one
//! set of stub callees (`crate::lifted_diff`). The trigger `107980` runs
//! on both sides (lifted, and `DeviceCalls::trigger_eax`); its effect and
//! sound callees are stubs.

use super::*;
use crate::lifted_diff::{Answer, Case, STACK, Stub, check_masked};
use guest_layout::entry::Regs;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const TAGS: u32 = 0x0060_2000;
const GROUP_ARRAY: u32 = 0x0060_4000;
const GROUP_DATA: u32 = 0x0060_4100;
/// Device `i` (1..=3): its handle, body and definition.
const BODIES: [u32; 3] = [0x0060_1000, 0x0060_1400, 0x0060_1800];
const DEFINITIONS: [u32; 3] = [0x0060_2800, 0x0060_2a00, 0x0060_2c00];
const NONE: u32 = u32::MAX;
const EFFECT_AT: u32 = 0x0017_6780;
const SOUND_ON_OBJECT: u32 = 0x0018_9060;
/// The trigger tags: an effect, a sound and one of another group.
const EFFECT_TAG: u32 = 0x11;
const SOUND_TAG: u32 = 0x22;
const OTHER_TAG: u32 = 0x33;
/// The group the cases set, and its record.
const GROUP: u32 = 0x0002_0001;
const RECORD: u32 = GROUP_DATA + 12;

fn handle(i: usize) -> u32 {
    0xe200_0001 + ((i as u32) << 16) + i as u32
}

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// One device the walk meets.
#[derive(Clone, Copy)]
struct Dev {
    power_group: u32,
    position_group: u32,
    effect: u32,
    increasing: u32,
    decreasing: u32,
}

const PLAIN: Dev = Dev { power_group: NONE, position_group: NONE, effect: NONE, increasing: EFFECT_TAG, decreasing: SOUND_TAG };

struct Scene {
    group: u32,
    value: f32,
    record_value: f32,
    flags: u16,
    devices: Vec<Dev>,
}

impl Scene {
    fn new() -> Self {
        Scene { group: GROUP, value: 0.5, record_value: 0.25, flags: 0, devices: vec![] }
    }
}

fn writes(s: &Scene) -> Vec<(u32, Vec<u8>)> {
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (DEVICE_GROUPS, le(GROUP_ARRAY)),
        (GROUP_ARRAY + DATA, le(GROUP_DATA)),
        (RECORD, vec![0x01, 0x00]),
        (RECORD + 2, s.flags.to_le_bytes().to_vec()),
        (RECORD + 4, le(s.record_value.to_bits())),
        (RECORD + 8, le(0x3f40_0000)),
        (TAGS + (EFFECT_TAG << 4), le(sim_objects::device::GROUP_EFFECT)),
        (TAGS - 16, le(sim_objects::device::GROUP_EFFECT)),
        (TAGS + (SOUND_TAG << 4), le(sim_objects::device::GROUP_SOUND)),
        (TAGS + (OTHER_TAG << 4), le(0x1234_5678)),
        (0x0046_87a8, le(0x0071_0001)),
        (0x0046_8788, le(0x0071_0002)),
        // The iterator and the saved registers' words start the same on
        // both sides.
        (STACK - 0x40, vec![0xcc; 0x40]),
    ];
    for (i, d) in s.devices.iter().enumerate() {
        let (body, definition) = (BODIES[i], DEFINITIONS[i]);
        let slot = handle(i) & 0xffff;
        w.push((DATA_PTR + slot * 12 + 8, le(body)));
        w.push((body, le(0x1234_0001 + i as u32)));
        w.push((TAGS + ((1 + i as u32) << 4) + 8, le(definition)));
        w.push((definition + 0x100, le(d.decreasing)));
        w.push((definition + 0x108, le(d.increasing)));
        w.push((body + 0xc0, vec![0x5a; 0x10]));
        w.push((body + 0xd4, le(d.effect)));
        w.push((body + 0x130, le(d.power_group)));
        w.push((body + 0x134, le(0x3e80_0000)));
        w.push((body + 0x13c, le(d.position_group)));
        w.push((body + 0x140, le(0x3f00_0000)));
    }
    w
}

/// `baeb0` answers each device's body in turn, its handle written to the
/// iterator's `+8`; then 0.
fn walk(s: &Scene) -> &'static [Answer] {
    let mut v: Vec<Answer> =
        (0..s.devices.len()).map(|i| Answer { eax: BODIES[i], effect: Some((STACK - 8, handle(i))) }).collect();
    v.push(Answer { eax: 0, effect: None });
    Box::leak(v.into_boxed_slice())
}

fn stubs(s: &Scene) -> Vec<Stub> {
    vec![
        // 1072d0 compares the clamped value still in xmm0 after baeb0.
        // The integer iterator leaves it intact on every return path.
        Stub { script: walk(s), preserve_xmm0: true, ..Stub::new(OBJECT_NEXT, 1, 4, 0) },
        Stub::new(EFFECT_FLAGS, 2, 8, 0x4444_4444),
        Stub::new(MARK_CHAIN, 0, 0, 0x5555_5555),
        Stub::new(EFFECT_AT, 4, 16, 0x7777_7777),
        Stub::new(SOUND_ON_OBJECT, 3, 12, 0x7878_7878),
    ]
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(group_set_entry(cx))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    let power = Dev { power_group: GROUP, ..PLAIN };
    let position = Dev { position_group: GROUP, effect: 0xabcd_0007, ..PLAIN };
    vec![
        ("no group", Scene { group: NONE, ..base() }),
        ("no group, a value clamped", Scene { group: NONE, value: 2.0, ..base() }),
        ("already at the value", Scene { record_value: 0.5, ..base() }),
        ("zero and minus zero are equal", Scene { value: -0.0, record_value: 0.0, ..base() }),
        ("a nan value moves", Scene { value: f32::NAN, record_value: f32::NAN, ..base() }),
        ("once and set", Scene { flags: 3, ..base() }),
        ("once, not set", Scene { flags: 1, ..base() }),
        ("set, not once", Scene { flags: 2 | 0x10, ..base() }),
        ("below zero clamps", Scene { value: -0.75, ..base() }),
        ("above one clamps", Scene { value: 1.5, ..base() }),
        ("below zero, already at zero", Scene { value: -3.0, record_value: 0.0, ..base() }),
        ("one device of the power group, rising", Scene { devices: vec![power], ..base() }),
        ("trigger slot minus one", Scene { devices: vec![Dev { increasing: 0x4321_ffff, ..power }], ..base() }),
        ("one device of the power group, to zero", Scene { value: 0.0, devices: vec![power], ..base() }),
        ("a nan value takes the decreasing tag", Scene { value: f32::NAN, devices: vec![power], ..base() }),
        ("a power device with no tag", Scene { devices: vec![Dev { increasing: NONE, ..power }], ..base() }),
        ("a power device with another group's tag", Scene { devices: vec![Dev { increasing: OTHER_TAG, ..power }], ..base() }),
        ("a device of the position group", Scene { devices: vec![position], ..base() }),
        ("a position device with no effect", Scene { devices: vec![Dev { effect: NONE, ..position }], ..base() }),
        (
            "both groups on one device",
            Scene { devices: vec![Dev { power_group: GROUP, position_group: GROUP, effect: 0x55, ..PLAIN }], ..base() },
        ),
        (
            "devices of other groups",
            Scene { devices: vec![Dev { power_group: 0x0003_0002, position_group: 0x0001_0000, ..PLAIN }], ..base() },
        ),
        ("three devices", Scene { value: 0.0, devices: vec![power, PLAIN, position], ..base() }),
    ]
}

#[test]
fn the_typed_group_set_matches_the_lifted_one() {
    for (name, s) in scenes() {
        let w = writes(&s);
        let st = stubs(&s);
        // The iterator, and the value argument the clamp writes over.
        let mut watch = vec![(RECORD, 12), (STACK - 0x10, 0x10), (STACK + 8, 4)];
        for i in 0..s.devices.len() {
            watch.push((BODIES[i] + 0x130, 0x10));
        }
        let case = Case {
            point: points::DEVICE_GROUP_SET.base,
            writes: &w,
            regs: Regs { eax: 0x1357_9bdf, ecx: 0x1111, edx: 0x2222, ebx: 0x3333, esi: 0x4444, edi: 0x5555, ..Default::default() },
            stack: &[s.group, s.value.to_bits()],
            stubs: &st,
            watch: &watch,
        };
        // Above `al` the lifted `eax` is a leftover: the entry's, the
        // record's offset, the flag word or the walk's last 0.
        if !check_masked(name, &case, &entry, 0xff) {
            return;
        }
    }
}
