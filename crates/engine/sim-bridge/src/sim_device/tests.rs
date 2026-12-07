//! The typed device update against the lifted `106790` on one memory and
//! one set of stub callees (`crate::lifted_diff`).

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;
use sim_objects::device::flags;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
const TIME: u32 = 0x0060_3000;
const GROUP_ARRAY: u32 = 0x0060_4000;
const GROUP_DATA: u32 = 0x0060_4100;
const OBJECT: u32 = 0xe200_0001;
const NONE: u32 = u32::MAX;
/// The trigger tags (in the tag table at `TAGS`) the definition names (`0x11`, `0x22`,
/// `0x33`, `0x44`, `0x55`): an effect, a sound and others.
const GROUPS: [(u32, u32); 5] = [
    (0x11, device::GROUP_EFFECT),
    (0x22, device::GROUP_SOUND),
    (0x33, 0x1234_5678),
    (0x44, device::GROUP_EFFECT),
    (0x55, device::GROUP_SOUND),
];
/// The blocks `107cc0` moves: still short of the target, and arrived.
const MOVING: [f32; 7] = [0.25, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0];
const ARRIVED: [f32; 7] = [1.0, 0.5, 0.0, 1.0, 0.5, 0.25, 2.0];

/// A word of the image, the case's constants on both sides.
pub(super) fn image_word(at: u32, default: u32) -> u32 {
    use ir::interp::Memory;
    let Some(image) = lifted::image::Image::get() else { return default };
    let mut ram = image.ram.clone();
    let mut b = [0u8; 4];
    ram.read(at, &mut b).map(|_| u32::from_le_bytes(b)).unwrap_or(default)
}

fn block(v: [f32; 7]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect()
}

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// What a case varies.
#[derive(Clone)]
struct Scene {
    flags: u32,
    power_group: u32,
    power: f32,
    power_rate: f32,
    position_group: u32,
    position: f32,
    position_rate: f32,
    delay: u16,
    manager: i16,
    animation_tag: u32,
    animation_index: u16,
    kind: u8,
    sleep: u8,
    group: f32,
    dt: f32,
    clamp: u8,
    /// The blocks the position's and the power's steps move.
    position_block: [f32; 7],
    power_block: [f32; 7],
    /// What the valid check answers.
    valid: bool,
}

impl Scene {
    fn new() -> Self {
        Scene {
            flags: 0,
            power_group: NONE,
            power: 0.25,
            power_rate: 0.0,
            position_group: NONE,
            position: 0.5,
            position_rate: 0.0,
            delay: 0,
            manager: -1,
            animation_tag: 0x1234_0001,
            animation_index: 2,
            kind: 7,
            sleep: 0,
            group: 0.75,
            dt: 0.5,
            clamp: 0,
            position_block: MOVING,
            power_block: MOVING,
            valid: true,
        }
    }
}

fn definition(clamp: u8) -> Vec<u8> {
    let mut d = DeviceDefinition::default();
    d.set_clamp(clamp);
    d.set_power_scale(0.5);
    d.set_power_limit(0.125);
    d.set_rate_one(2.0);
    d.set_ease_one(0.5);
    d.set_rate_zero(4.0);
    d.set_ease_zero(0.25);
    d.set_turn_up(0x11);
    d.set_turn_down(0x22);
    d.set_moved_up(0x33);
    d.set_moved_down(0x44);
    d.set_delay(1.0);
    d.set_delay_trigger(0x55);
    d.to_retail()
}

fn writes(s: &Scene) -> Vec<(u32, Vec<u8>)> {
    let mut b = DeviceBody::default();
    b.set_flags(s.flags);
    b.set_power_group(s.power_group);
    b.set_power(s.power);
    b.set_power_rate(s.power_rate);
    b.set_position_group(s.position_group);
    b.set_position(s.position);
    b.set_position_rate(s.position_rate);
    b.set_delay(s.delay);
    let mut a = DeviceAnimation::default();
    a.set_tag(s.animation_tag);
    a.set_index(s.animation_index);
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        (DATA_PTR + 12 + 8, le(BODY)),
        (DATA_PTR + 12 + 3, vec![s.kind]),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (BODY, le(0x1234_0007)),
        (TAGS + 7 * 16 + 8, le(DEFINITION)),
        (DEFINITION + DEFINITION_FROM, definition(s.clamp)),
        (BODY + 0x12a, (s.manager as u16).to_le_bytes().to_vec()),
        (BODY + at::DEVICE, b.to_retail()),
        (BODY + at::POSITION_ANIMATION, a.to_retail()),
        (BODY + at::POWER_ANIMATION, a.to_retail()),
        (BODY + 0xb3, vec![s.sleep]),
        (points::GAME_TIME.base, le(TIME)),
        (TIME + 4, le(s.dt.to_bits())),
        (DEVICE_GROUPS, le(GROUP_ARRAY)),
        (GROUP_ARRAY + DATA, le(GROUP_DATA)),
        (BODY + at::POSITION_TARGET, block(s.position_block)),
        (BODY + at::POWER_TARGET, block(s.power_block)),
        (BODY + 0xc0, vec![0x5a; 0x20]),
        (BODY + 0xc2, vec![0x34, 0x12]),
        (BODY + 0xc4, le(0x3f00_0001)),
        (BODY + 0xc8, le(0x3f00_0002)),
        (0x0046_87a8, le(0x0071_0001)),
        (0x0046_8788, le(0x0071_0002)),
        (device::STEP_NEAR, le(image_word(device::STEP_NEAR, 0x38d1_b717))),
        (device::STEP_TWO, le(image_word(device::STEP_TWO, 2.0f32.to_bits()))),
        (device::STEP_ONE, le(image_word(device::STEP_ONE, 1.0f32.to_bits()))),
        (0x0045_dbbc, le(image_word(0x0045_dbbc, 0.5f32.to_bits()))),
    ];
    for (index, group) in GROUPS {
        w.push((TAGS + (index << 4), le(group)));
    }
    for g in 0..4 {
        w.push((GROUP_DATA + 12 * g + 4, le(s.group.to_bits())));
    }
    w
}

fn stubs(s: &Scene) -> Vec<Stub> {
    vec![
        Stub::new(EFFECT_AT, 4, 16, 0x7777_7777),
        Stub::new(SOUND_ON_OBJECT, 3, 12, 0x7878_7878),
        Stub::new(NOTIFY, 1, 4, 0x1111_1111),
        Stub::new(ANIMATION_SET, 1, 4, 0x3333_3333),
        Stub::new(ANIMATION_PLAY, 4, 16, 0x4444_4444),
        Stub::new(ANIMATION_VALID, 0, 0, 0x6600_0000 | u32::from(s.valid)),
        Stub::new(MACHINE_WAKE, 1, 4, 0x8888_8888),
        Stub::new(MACHINE_WAKE_PATH, 1, 4, 0x9999_9900),
    ]
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(update_entry(cx))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    let positioned = flags::POSITIONED;
    vec![
        ("positioned, moved", Scene { flags: positioned, ..base() }),
        ("positioned, not moved", Scene { flags: positioned, position_block: ARRIVED, power_block: ARRIVED, ..base() }),
        ("positioned with an animation", Scene { flags: positioned, manager: 0x130, ..base() }),
        ("positioned, done", Scene { flags: positioned | flags::POSITION_DONE, ..base() }),
        ("a stale moving bit", Scene { flags: positioned | flags::MOVING | flags::POSITION_DONE, ..base() }),
        ("position at its group", Scene { position_group: 1, position: 0.75, ..base() }),
        ("position at its group, wake", Scene { position_group: 1, position: 0.75, flags: flags::WAKE, delay: 9, ..base() }),
        ("position at its group, moving", Scene { position_group: 1, position: 0.75, position_rate: 0.5, ..base() }),
        (
            "group differs, long rested",
            Scene { position_group: 1, delay: 8, position_rate: 100.0, ..base() },
        ),
        (
            "group differs, falling rate clipped",
            Scene { position_group: 1, delay: 8, position_rate: -100.0, ..base() },
        ),
        (
            "group differs, limited step stands still",
            Scene { position_group: 1, delay: 8, position_rate: 0.5, ..base() },
        ),
        (
            "rate turns down",
            Scene { position_group: 1, delay: 8, position_rate: 0.5, ..base() },
        ),
        (
            "group differs with animation, position moves",
            Scene {
                position_group: 1,
                delay: 8,
                position_rate: 2.0,
                manager: 0x130,
                ..base()
            },
        ),
        (
            "group differs with animation, wake",
            Scene { position_group: 1, delay: 8, position_rate: 2.0, manager: 0x130, flags: flags::WAKE, ..base() },
        ),
        ("an unnamed animation", Scene { position_group: 1, delay: 8, manager: 0x130, animation_index: 0xffff, ..base() }),
        ("a none animation tag", Scene { position_group: 1, delay: 8, manager: 0x130, animation_tag: NONE, ..base() }),
        ("the delay counts to one", Scene { position_group: 1, position: 0.0, delay: 0, ..base() }),
        ("the delay counts past one", Scene { position_group: 1, position: 0.0, delay: 3, ..base() }),
        ("the delay wraps", Scene { position_group: 1, position: 0.0, delay: 0xffff, ..base() }),
        ("a negative delay", Scene { position_group: 1, position: 0.0, delay: 0xfff0, ..base() }),
        ("position above the group, rested", Scene { position_group: 1, position: 1.5, delay: 0, ..base() }),
        ("the clamp bit", Scene { position_group: 1, delay: 8, position_rate: 1.0, clamp: 3, ..base() }),
        ("power half-way", Scene { position_group: 1, delay: 8, power: 0.5, position_rate: 1.0, ..base() }),
        ("a nan position", Scene { position_group: 1, delay: 8, position: f32::NAN, ..base() }),
        ("a nan rate", Scene { position_group: 1, delay: 8, position_rate: f32::NAN, ..base() }),
        ("powered", Scene { flags: flags::POWERED, ..base() }),
        ("powered, not moved", Scene { flags: flags::POWERED, position_block: ARRIVED, power_block: ARRIVED, manager: 0x130, ..base() }),
        ("powered, done", Scene { flags: flags::POWERED | flags::POWER_DONE, ..base() }),
        ("positioned and powered", Scene { flags: positioned | flags::POWERED, ..base() }),
        ("a power group, moves", Scene { power_group: 2, ..base() }),
        (
            "a power group with animation",
            Scene { power_group: 2, manager: 0x130, ..base() },
        ),
        (
            "a power group, animation invalid",
            Scene {
                power_group: 2,
                manager: 0x130,
                valid: false,
                ..base()
            },
        ),
        ("a power group at rest", Scene { power_group: 2, group: 0.25, ..base() }),
        ("a power group at rest, moving", Scene { power_group: 2, group: 0.25, power_rate: 1.0, ..base() }),
        ("a power group, no change", Scene { power_group: 2, ..base() }),
        ("a positioned device skips the group", Scene { flags: positioned | flags::POSITION_DONE, power_group: 2, ..base() }),
        ("wake a machine", Scene { flags: positioned | flags::POSITION_DONE | flags::WAKE, ..base() }),
        ("wake a machine, awake", Scene { flags: positioned | flags::POSITION_DONE | flags::WAKE, sleep: 3, ..base() }),
        ("wake, another type", Scene { flags: positioned | flags::POSITION_DONE | flags::WAKE, kind: 9, ..base() }),
        ("wake, a type past 31", Scene { flags: positioned | flags::POSITION_DONE | flags::WAKE, kind: 39, ..base() }),
        ("wake with a position group", Scene { position_group: 1, position: 0.75, flags: flags::WAKE, ..base() }),
        ("wake with neither", Scene { flags: flags::WAKE, ..base() }),
        ("every flag", Scene { flags: 0xffff_ffff, ..base() }),
    ]
}

#[test]
fn the_typed_update_matches_the_lifted_one() {
    for (name, s) in scenes() {
        let w = writes(&s);
        let st = stubs(&s);
        let case = Case {
            point: points::DEVICE_UPDATE.base,
            writes: &w,
            regs: Regs { ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[OBJECT],
            stubs: &st,
            watch: &[(BODY + at::DEVICE, 0x20), (BODY + at::POSITION_TARGET, 0x40)],
        };
        if !check(name, &case, &entry) {
            return;
        }
    }
}

/// Alone, over fake callees: the position's step is Rust, so only the
/// animation play and the notify are callouts.
#[test]
fn the_entry_steps_the_position_in_rust() {
    use guest_layout::entry::testing;
    use guest_layout::memory::GuestMemory;
    let s = Scene { flags: flags::POSITIONED, ..Scene::new() };
    let mut g = guest_layout::testing::FakeGuest::new();
    g.map(STACK - 0x800, 0x1000);
    for (at, b) in writes(&s) {
        g.put(at, &b);
    }
    g.put_u32(STACK + 4, OBJECT);
    let run = testing::run(&entry, g, Regs { esp: STACK, ..Default::default() }, |_c, _| Regs::default());
    assert_eq!(run.result, Ok(Ret::new(1, 4)));
    let targets: Vec<u32> = run.calls.iter().map(|c| c.target).collect();
    assert_eq!(targets.first(), Some(&ANIMATION_PLAY));
    assert!(targets.contains(&NOTIFY));
    // The block short of its target at 0.25 steps past it: it arrives at
    // 1.0, and the animation plays there.
    let play = &run.calls[0];
    assert_eq!((play.esi, play.args.clone()), (Some(BODY + 0x18c), vec![1.0f32.to_bits(), 0, CALLBACK, OBJECT]));
    assert_eq!(run.guest.u32(BODY + at::POSITION_TARGET).unwrap(), 1.0f32.to_bits());
    assert_eq!(run.guest.u32(BODY + at::POSITION).unwrap(), 1.0f32.to_bits());
    assert_ne!(run.guest.u32(BODY + at::DEVICE).unwrap() & flags::POSITION_DONE, 0);
    assert_ne!(run.guest.u32(BODY + at::DEVICE).unwrap() & 4, 0);
}
