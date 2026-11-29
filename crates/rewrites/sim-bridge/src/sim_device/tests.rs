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
/// The step's out word: the lifted frame's `[esp+20]`, the typed scratch.
const OUT: u32 = STACK - 0x10;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// What a case varies.
#[derive(Clone)]
struct Scene {
    flags: u32,
    position_group: u32,
    position: f32,
    position_rate: f32,
    power_group: u32,
    power: f32,
    power_rate: f32,
    delay: u16,
    manager: i16,
    animation_tag: u32,
    animation_index: u16,
    kind: u8,
    sleep: u8,
    group: f32,
    dt: f32,
    out: f32,
    clamp: u8,
    /// What the step, the limited step and the valid check answer.
    moved: bool,
    limited: bool,
    valid: bool,
    /// The word the limited step writes: the power or the position.
    effect: Option<(u32, f32)>,
}

impl Scene {
    fn new() -> Self {
        Scene {
            flags: 0,
            position_group: NONE,
            position: 0.25,
            position_rate: 0.0,
            power_group: NONE,
            power: 0.5,
            power_rate: 0.0,
            delay: 0,
            manager: -1,
            animation_tag: 0x1234_0001,
            animation_index: 2,
            kind: 7,
            sleep: 0,
            group: 0.75,
            dt: 0.5,
            out: 0.625,
            clamp: 0,
            moved: true,
            limited: true,
            valid: true,
            effect: None,
        }
    }
}

fn definition(clamp: u8) -> Vec<u8> {
    let mut d = DeviceDefinition::default();
    d.set_clamp(clamp);
    d.set_position_scale(0.5);
    d.set_position_limit(0.125);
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
    b.set_position_group(s.position_group);
    b.set_position(s.position);
    b.set_position_rate(s.position_rate);
    b.set_power_group(s.power_group);
    b.set_power(s.power);
    b.set_power_rate(s.power_rate);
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
        (BODY + at::POWER_ANIMATION, a.to_retail()),
        (BODY + at::POSITION_ANIMATION, a.to_retail()),
        (BODY + 0xb3, vec![s.sleep]),
        (points::GAME_TIME.base, le(TIME)),
        (TIME + 4, le(s.dt.to_bits())),
        (DEVICE_GROUPS, le(GROUP_ARRAY)),
        (GROUP_ARRAY + DATA, le(GROUP_DATA)),
        (OUT, le(s.out.to_bits())),
    ];
    for g in 0..4 {
        w.push((GROUP_DATA + 12 * g + 4, le(s.group.to_bits())));
    }
    w
}

fn stubs(s: &Scene) -> Vec<Stub> {
    let limited = Stub {
        edx_low: true,
        effect: s.effect.map(|(at, v)| (at, v.to_bits())),
        ..Stub::new(LIMITED_STEP, 5, 20, 0x7700_0000 | u32::from(s.limited))
    };
    vec![
        Stub::new(STEP_TOWARD, 3, 12, 0x5500_0000 | u32::from(s.moved)),
        Stub::new(NOTIFY, 1, 4, 0x1111_1111),
        Stub::new(TRIGGER, 0, 0, 0x2222_2222),
        Stub::new(ANIMATION_SET, 1, 4, 0x3333_3333),
        Stub::new(ANIMATION_PLAY, 4, 16, 0x4444_4444),
        Stub::new(ANIMATION_VALID, 0, 0, 0x6600_0000 | u32::from(s.valid)),
        limited,
        Stub::new(MACHINE_WAKE, 1, 4, 0x8888_8888),
        Stub::new(MACHINE_WAKE_PATH, 1, 4, 0x9999_9900),
    ]
}

fn entry(cx: Cx) -> EntryFuture {
    Box::pin(update_entry(cx))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    let powered = flags::POWERED;
    let power_at = BODY + at::POWER;
    let position_at = BODY + at::POSITION;
    vec![
        ("powered, moved", Scene { flags: powered, ..base() }),
        ("powered, not moved", Scene { flags: powered, moved: false, ..base() }),
        ("powered with an animation", Scene { flags: powered, manager: 0x130, ..base() }),
        ("powered, done", Scene { flags: powered | flags::POWER_DONE, ..base() }),
        ("a stale moving bit", Scene { flags: powered | flags::MOVING | flags::POWER_DONE, ..base() }),
        ("power at its group", Scene { power_group: 1, power: 0.75, ..base() }),
        ("power at its group, wake", Scene { power_group: 1, power: 0.75, flags: flags::WAKE, delay: 9, ..base() }),
        ("power at its group, moving", Scene { power_group: 1, power: 0.75, power_rate: 0.5, ..base() }),
        (
            "group differs, long rested",
            Scene { power_group: 1, delay: 8, power_rate: 100.0, effect: Some((power_at, 0.75)), ..base() },
        ),
        (
            "group differs, falling rate clipped",
            Scene { power_group: 1, delay: 8, power_rate: -100.0, effect: Some((power_at, 0.75)), ..base() },
        ),
        (
            "group differs, limited step stands still",
            Scene { power_group: 1, delay: 8, power_rate: 0.5, limited: false, ..base() },
        ),
        (
            "rate turns down",
            Scene { power_group: 1, delay: 8, power_rate: 0.5, limited: false, effect: None, ..base() },
        ),
        (
            "group differs with animation, power moves",
            Scene {
                power_group: 1,
                delay: 8,
                power_rate: 2.0,
                manager: 0x130,
                effect: Some((power_at, 0.75)),
                ..base()
            },
        ),
        (
            "group differs with animation, wake",
            Scene { power_group: 1, delay: 8, power_rate: 2.0, manager: 0x130, flags: flags::WAKE, ..base() },
        ),
        ("an unnamed animation", Scene { power_group: 1, delay: 8, manager: 0x130, animation_index: 0xffff, ..base() }),
        ("a none animation tag", Scene { power_group: 1, delay: 8, manager: 0x130, animation_tag: NONE, ..base() }),
        ("the delay counts to one", Scene { power_group: 1, power: 0.0, delay: 0, ..base() }),
        ("the delay counts past one", Scene { power_group: 1, power: 0.0, delay: 3, ..base() }),
        ("the delay wraps", Scene { power_group: 1, power: 0.0, delay: 0xffff, ..base() }),
        ("a negative delay", Scene { power_group: 1, power: 0.0, delay: 0xfff0, ..base() }),
        ("power above the group, rested", Scene { power_group: 1, power: 1.5, delay: 0, ..base() }),
        ("the clamp bit", Scene { power_group: 1, delay: 8, power_rate: 1.0, clamp: 3, ..base() }),
        ("position half-way", Scene { power_group: 1, delay: 8, position: 0.5, power_rate: 1.0, ..base() }),
        ("a nan power", Scene { power_group: 1, delay: 8, power: f32::NAN, ..base() }),
        ("a nan rate", Scene { power_group: 1, delay: 8, power_rate: f32::NAN, ..base() }),
        ("positioned", Scene { flags: flags::POSITIONED, ..base() }),
        ("positioned, not moved", Scene { flags: flags::POSITIONED, moved: false, manager: 0x130, ..base() }),
        ("positioned, done", Scene { flags: flags::POSITIONED | flags::POSITION_DONE, ..base() }),
        ("powered and positioned", Scene { flags: powered | flags::POSITIONED, ..base() }),
        ("a position group, moves", Scene { position_group: 2, effect: Some((position_at, 0.75)), ..base() }),
        (
            "a position group with animation",
            Scene { position_group: 2, manager: 0x130, effect: Some((position_at, 0.75)), ..base() },
        ),
        (
            "a position group, animation invalid",
            Scene {
                position_group: 2,
                manager: 0x130,
                valid: false,
                effect: Some((position_at, 0.75)),
                ..base()
            },
        ),
        ("a position group at rest", Scene { position_group: 2, group: 0.25, ..base() }),
        ("a position group at rest, moving", Scene { position_group: 2, group: 0.25, position_rate: 1.0, ..base() }),
        ("a position group, no change", Scene { position_group: 2, ..base() }),
        ("a powered device skips the group", Scene { flags: powered | flags::POWER_DONE, position_group: 2, ..base() }),
        ("wake a machine", Scene { flags: powered | flags::POWER_DONE | flags::WAKE, ..base() }),
        ("wake a machine, awake", Scene { flags: powered | flags::POWER_DONE | flags::WAKE, sleep: 3, ..base() }),
        ("wake, another type", Scene { flags: powered | flags::POWER_DONE | flags::WAKE, kind: 9, ..base() }),
        ("wake, a type past 31", Scene { flags: powered | flags::POWER_DONE | flags::WAKE, kind: 39, ..base() }),
        ("wake with a power group", Scene { power_group: 1, power: 0.75, flags: flags::WAKE, ..base() }),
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
            watch: &[(BODY + at::DEVICE, 0x20)],
        };
        if !check(name, &case, &entry) {
            return;
        }
    }
}

/// Alone, over fake callees: the power's step gets the records, the value
/// and an out pointer under the entry's stack.
#[test]
fn the_entry_steps_the_power_through_an_out_pointer() {
    use guest_layout::entry::testing;
    use guest_layout::memory::GuestMemory;
    let s = Scene { flags: flags::POWERED, ..Scene::new() };
    let mut g = guest_layout::testing::FakeGuest::new();
    g.map(STACK - 0x800, 0x1000);
    for (at, b) in writes(&s) {
        g.put(at, &b);
    }
    g.put_u32(STACK + 4, OBJECT);
    let run = testing::run(&entry, g, Regs { esp: STACK, ..Default::default() }, |c, mem| match c.target {
        STEP_TOWARD => {
            mem.write(c.args[2], &0.75f32.to_bits().to_le_bytes()).unwrap();
            Regs { eax: 0x100, ..Default::default() }
        }
        NOTIFY => Regs::default(),
        t => panic!("an unexpected callout {t:#x}"),
    });
    assert_eq!(run.result, Ok(Ret::new(1, 4)));
    let c = &run.calls;
    assert_eq!(c.len(), 2);
    assert_eq!(
        (c[0].eax, c[0].ecx, c[0].xmm0, c[0].args.clone()),
        (
            Some(BODY + 0x18c),
            Some(BODY + 0x14c),
            Some(u128::from(0.5f32.to_bits())),
            vec![OBJECT, 0, OUT]
        )
    );
    // al was zero: not moved, so the done bit stays clear; the power took
    // the step's value and the rate its change over the tick.
    assert_eq!(run.guest.u32(BODY + at::POWER).unwrap(), 0.75f32.to_bits());
    assert_eq!(run.guest.u32(BODY + at::POWER_RATE).unwrap(), 0.5f32.to_bits());
    assert_eq!(run.guest.u32(BODY + at::DEVICE).unwrap() & flags::POWER_DONE, 0);
}
