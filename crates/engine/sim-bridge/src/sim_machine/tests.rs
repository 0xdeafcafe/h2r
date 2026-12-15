//! The typed machine update against the lifted `1152e0` on one memory and
//! one set of stub callees (`crate::lifted_diff`).

use super::*;
use crate::lifted_diff::{Case, STACK, Stub, check};
use guest_layout::entry::Regs;
use sim_objects::machine::flags;

const ARRAY: u32 = 0x0060_0000;
const DATA_PTR: u32 = 0x0060_0100;
const BODY: u32 = 0x0060_1000;
const TAGS: u32 = 0x0060_2000;
const DEFINITION: u32 = 0x0060_2800;
const TIME: u32 = 0x0060_3000;
const GLOBALS: u32 = 0x0060_3100;
const GROUP_ARRAY: u32 = 0x0060_4000;
const GROUP_DATA: u32 = 0x0060_4100;
const OWNER: u32 = 0x0060_5000;
const LEVEL: u32 = 0x0060_5300;
const SLOTS: u32 = 0x0060_5400;
const BITS: u32 = 0x0060_5800;
const WORDS: u32 = 0x0060_5a00;
const COMPONENTS: u32 = 0x0060_6000;
const COMPONENT_DATA: u32 = 0x0060_6100;
/// The visited object, its body and definition, and a parent.
const NEAR_BODY: u32 = 0x0060_7000;
const NEAR_DEFINITION: u32 = 0x0060_7400;
const PARENT_BODY: u32 = 0x0060_7800;
const OBJECT: u32 = 0xe200_0001;
const NEAR: u32 = 0xe300_0005;
const PARENT: u32 = 0xe100_0002;
const NONE: u32 = u32::MAX;
/// Retail's frame: where the visit's results, the basis and the centre copy
/// lie under the entry.
const FRAME_BASE: u32 = STACK - 0xd8;

fn le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}

/// What a case varies.
#[derive(Clone)]
struct Scene {
    config: u16,
    component: u32,
    power: f32,
    position: f32,
    position_rate: f32,
    group: u32,
    flags: u32,
    door_flags: u32,
    timer: i32,
    range: (i16, i16),
    kind: u16,
    manager: u16,
    tick: u32,
    network: u8,
    parent: u32,
    parent_post: bool,
    group_value: f32,
    effect: u32,
    radius: f32,
    near: Vec<u32>,
    near_kind: u8,
    near_def_bits: u32,
    near_body_bits: u8,
    near_group: u32,
    near_position: [f32; 3],
    /// What the marker answers: found when positive.
    marker: i16,
    forward: [f32; 3],
    centre: [f32; 3],
    count: i16,
}

impl Scene {
    fn new() -> Self {
        Scene {
            config: 0,
            component: NONE,
            power: 0.25,
            position: 0.5,
            position_rate: 3.0,
            group: NONE,
            flags: 0,
            door_flags: 0,
            timer: 0,
            range: (0, 0),
            kind: 1,
            manager: 0xffff,
            tick: 1,
            network: 0,
            parent: NONE,
            parent_post: false,
            group_value: 0.0,
            effect: NONE,
            radius: 2.0,
            near: vec![],
            near_kind: 0,
            near_def_bits: 0,
            near_body_bits: 0,
            near_group: NONE,
            near_position: [1.0, 2.0, 3.0],
            marker: 0,
            forward: [1.0, 0.0, 0.0],
            centre: [0.5, 0.5, 0.5],
            count: 0,
        }
    }
}

fn definition(s: &Scene) -> Vec<u8> {
    let mut d = MachineDefinition::default();
    d.set_rate_one(2.0);
    d.set_rate_zero(4.0);
    d.set_radius(s.radius);
    d.set_kind(s.kind);
    d.set_timeout(1.0);
    d.set_scale_low(0.25);
    d.set_scale_high(0.75);
    d.to_retail()
}

fn floats(v: [f32; 3]) -> Vec<u8> {
    v.iter().flat_map(|f| f.to_bits().to_le_bytes()).collect()
}

fn writes(s: &Scene) -> Vec<(u32, Vec<u8>)> {
    let mut state = MachineState::default();
    state.set_flags(s.flags);
    state.set_power(s.power);
    state.set_group(s.group);
    state.set_position(s.position);
    state.set_position_rate(s.position_rate);
    let mut door = MachineDoor::default();
    door.set_flags(s.door_flags);
    door.set_timer(s.timer);
    door.set_range_start(s.range.0);
    door.set_range_count(s.range.1);
    let mut animation = DeviceAnimation::default();
    animation.set_tag(0x1234_0001);
    animation.set_index(2);
    let mut w = vec![
        (points::OBJECTS.base, le(ARRAY)),
        (ARRAY + DATA, le(DATA_PTR)),
        // The object's header, the visited object's and the parent's.
        (DATA_PTR + 12 + 8, le(BODY)),
        (DATA_PTR + 5 * 12 + 3, vec![s.near_kind]),
        (DATA_PTR + 5 * 12 + 8, le(NEAR_BODY)),
        (DATA_PTR + 2 * 12 + 2, vec![if s.parent_post { 4 } else { 0 }]),
        (DATA_PTR + 2 * 12 + 8, le(PARENT_BODY)),
        (PARENT_BODY + 0x14, le(NONE)),
        (points::TAG_ENTRIES.base, le(TAGS)),
        (BODY, le(0x1234_0007)),
        (TAGS + 7 * 16 + 8, le(DEFINITION)),
        (DEFINITION + at::DEFINITION, definition(s)),
        (BODY + 0xc0, s.config.to_le_bytes().to_vec()),
        (BODY + 0xb4, le(s.component)),
        (BODY + 0xd4, le(s.effect)),
        (BODY + 0x14, le(s.parent)),
        (BODY + 0x3c, le(9.0f32.to_bits())),
        (BODY + 0x30, floats(s.centre)),
        (BODY + 0x12a, s.manager.to_le_bytes().to_vec()),
        (BODY + at::STATE, state.to_retail()),
        (BODY + at::DOOR, door.to_retail()),
        (BODY + at::ANIMATION, animation.to_retail()),
        (points::GAME_TIME.base, le(TIME)),
        (TIME + 4, le(0.5f32.to_bits())),
        (TIME + 8, le(s.tick)),
        (points::GAME_GLOBALS.base, le(GLOBALS)),
        (GLOBALS + 0xc, vec![s.network]),
        (EPSILON, le(0.0001f32.to_bits())),
        (WORD_SCALE, le(32767.0f32.to_bits())),
        (DEVICE_GROUPS, le(GROUP_ARRAY)),
        (GROUP_ARRAY + DATA, le(GROUP_DATA)),
        (points::PHYSICS_COMPONENTS.base, le(COMPONENTS)),
        (COMPONENTS + DATA, le(COMPONENT_DATA)),
        (INDEX_OWNER, le(OWNER)),
        (OWNER + 0x220, le(LEVEL)),
        (LEVEL + 0xc, le(SLOTS)),
        (DOOR_BITS, le(BITS)),
        (DOOR_WORDS, le(WORDS)),
        // The visited object.
        (NEAR_BODY, le(0x1234_0008)),
        (TAGS + 8 * 16 + 8, le(NEAR_DEFINITION)),
        (NEAR_DEFINITION + 0x1ec, le(s.near_def_bits)),
        (NEAR_DEFINITION + 0xbc, le(s.near_def_bits)),
        (NEAR_BODY + 0x10a, vec![s.near_body_bits]),
        (NEAR_BODY + 0x13c, le(s.near_group)),
        (NEAR_BODY + 0x30, floats(s.near_position)),
        // What the callees would leave in retail's frame.
        (FRAME_BASE + 0x98, s.near.iter().flat_map(|d| le(*d)).collect()),
        (FRAME_BASE + 0x64, floats(s.forward)),
        (FRAME_BASE + 0x88, floats(s.centre)),
    ];
    for g in 0..4 {
        w.push((GROUP_DATA + 12 * g + 4, le(s.group_value.to_bits())));
    }
    for i in 0..8u32 {
        w.push((SLOTS + 2 * i, (i as u16 * 9).to_le_bytes().to_vec()));
    }
    // A negative range's first index wraps to slot `0xffff` before its
    // word is read (`11589f movzx eax,dx`): the word must be there, or the
    // typed side faults on the unmapped page.
    w.push((SLOTS.wrapping_add(0x1fffe), 72u16.to_le_bytes().to_vec()));
    w.push((BITS, vec![0x5a; 0x40]));
    w.push((WORDS, vec![0xa5; 0x100]));
    w
}

fn stubs(s: &Scene) -> Vec<Stub> {
    vec![
        Stub::new(COMPONENT_UPDATE, 2, 8, 0x1111_1111),
        Stub::new(DRIVER_RESET, 1, 4, 0x2222_2222),
        Stub::new(DRIVER_PLAY, 4, 16, 0x3333_3333),
        Stub::new(ATTACH_EFFECT, 2, 8, 0x4444_4444),
        Stub::new(NOTIFY, 1, 4, 0x5555_5555),
        Stub::new(points::OBJECT_SPATIAL_VISIT.base, 7, 28, 0x6666_0000 | u32::from(s.count as u16)),
        Stub::new(MARKER_GET, 3, 12, 0x7777_0000 | u32::from(s.marker as u16)),
        Stub::new(BASIS, 0, 0, 0x8888_8888),
        Stub::new(GROUP_SET, 2, 8, 0x9999_9999),
        Stub::new(OBJECT_RESET, 1, 4, 0xaaaa_aaaa),
        Stub::new(AWAKE, 1, 4, 0xbbbb_bbbb),
        Stub::new(points::OBJECT_WAKE_FOR_POST.base, 0, 0, 0xcccc_cc00),
        Stub::new(ASLEEP, 0, 0, 0xdddd_dd00),
    ]
}

/// The lifted update still calls the group set `1071e0`: both sides keep
/// it a stub.
fn entry(cx: Cx) -> EntryFuture {
    Box::pin(update_entry_with(cx, Leaves::Guest))
}

fn scenes() -> Vec<(&'static str, Scene)> {
    let base = Scene::new;
    let door = || Scene { kind: 0, tick: 3, near: vec![NEAR], count: 1, group: 1, ..Scene::new() };
    let driver = 0x130;
    vec![
        ("an idle machine", base()),
        ("a component follows", Scene { config: 1 << 12, component: 3, ..base() }),
        ("a component with the floor", Scene { config: 1 << 12 | 1 << 10, component: 3, power: 0.0, ..base() }),
        ("a component near zero", Scene { config: 1 << 12, component: 3, power: 0.0, ..base() }),
        ("a component, a nan power", Scene { config: 1 << 12, component: 3, power: f32::NAN, ..base() }),
        ("a component, none", Scene { config: 1 << 12 | 1 << 10, ..base() }),
        ("a cycling machine", Scene { kind: 2, ..base() }),
        ("a cycling machine with a group and effect", Scene { kind: 2, group: 1, effect: 7, group_value: 0.5, ..base() }),
        ("a cycling machine with a driver", Scene { kind: 2, manager: driver, ..base() }),
        ("a cycling machine wraps", Scene { kind: 2, position: 0.9, power: 0.5, ..base() }),
        ("a cycling machine wraps with a driver", Scene { kind: 2, position: 0.99, power: 1.0, manager: driver, ..base() }),
        ("a cycling machine, a nan position", Scene { kind: 2, position: f32::NAN, ..base() }),
        ("a cycling machine at rest", Scene { kind: 2, power: 0.0, ..base() }),
        ("a door, no visit", Scene { kind: 0, ..base() }),
        ("a door, the wrong tick", Scene { tick: 1, ..door() }),
        ("a door, network four", Scene { network: 4, ..door() }),
        ("a door, nothing near", Scene { near: vec![], count: 0, ..door() }),
        ("a door, a negative count", Scene { count: -3, ..door() }),
        ("a door blocks, flags zero", door()),
        ("a door with no radius", Scene { radius: 0.0, ..door() }),
        ("a door, door flag one", Scene { door_flags: 1, ..door() }),
        ("a door, forward test behind, marker", Scene { door_flags: 4, position: 0.0, marker: 1, near_position: [-1.0, 0.0, 0.0], ..door() }),
        ("a door, forward test ahead, marker", Scene { door_flags: 4, position: 0.0, marker: 1, near_position: [2.0, 0.0, 0.0], ..door() }),
        ("a door, forward test behind, basis", Scene { door_flags: 4, position: 0.0, marker: 0, near_position: [-1.0, 0.0, 0.0], ..door() }),
        ("a door, forward test ahead, basis", Scene { door_flags: 4, position: 0.0, marker: -1, near_position: [2.0, 1.0, 1.0], ..door() }),
        ("a door, forward test on the plane", Scene { door_flags: 4, position: 0.0, near_position: [0.5, 0.0, 0.0], ..door() }),
        ("a door, flag eight with a group", Scene { door_flags: 8, near_group: 1, near_position: [-1.0, 0.0, 0.0], ..door() }),
        ("a door, flag eight without", Scene { door_flags: 8, ..door() }),
        ("a door, positioned, forward", Scene { door_flags: 4, position: 0.5, ..door() }),
        ("a door, a nan position, forward", Scene { door_flags: 4, position: f32::NAN, ..door() }),
        ("a door ignores a type one", Scene { near_kind: 1, ..door() }),
        ("a door tests a marked type one", Scene { near_kind: 1, near_def_bits: 1 << 20, ..door() }),
        ("a door ignores a body bit", Scene { near_body_bits: 4, ..door() }),
        ("a door ignores a definition bit", Scene { near_def_bits: 1 << 14, ..door() }),
        ("a door blocks, no group", Scene { group: NONE, ..door() }),
        ("a door's words", Scene { kind: 0, range: (1, 3), position: 0.5, group: 1, ..base() }),
        ("a door's words, the group clears", Scene { kind: 0, range: (1, 3), position: 0.0, group: 1, ..base() }),
        ("a door's words, a group value", Scene { kind: 0, range: (2, 2), position: 0.0, group: 1, flags: flags::GROUP_POSITION, group_value: 1.0, ..base() }),
        ("a door's words, no group", Scene { kind: 0, range: (0, 2), position: 0.7, ..base() }),
        ("a door's words, a negative range", Scene { kind: 0, range: (-1, 2), position: 0.7, ..base() }),
        ("a door's words, an empty range", Scene { kind: 0, range: (3, 0), ..base() }),
        ("a door's words clamp high", Scene { kind: 0, range: (1, 1), position: 50.0, ..base() }),
        ("a door's words clamp low", Scene { kind: 0, range: (1, 1), position: -50.0, ..base() }),
        ("a door's words, a nan position", Scene { kind: 0, range: (1, 1), position: f32::NAN, ..base() }),
        ("an open door counts", Scene { kind: 0, position: 1.0, timer: 0, group: 1, ..base() }),
        ("an open door times out", Scene { kind: 0, position: 1.0, timer: 2, group: 1, ..base() }),
        ("an open door times out, no group", Scene { kind: 0, position: 1.0, timer: 2, ..base() }),
        ("an open door held by a flag", Scene { kind: 0, position: 1.0, timer: 2, door_flags: 2 | 1, ..base() }),
        ("an open door in network mode four", Scene { kind: 0, position: 1.0, timer: 2, network: 4, ..base() }),
        ("the wake bit", Scene { flags: flags::WAKE, ..base() }),
        ("the wake bit on a door", Scene { kind: 0, flags: flags::WAKE | 0x10, ..base() }),
        ("a post ancestor", Scene { parent: PARENT, parent_post: true, ..base() }),
        ("a plain ancestor", Scene { parent: PARENT, parent_post: false, ..base() }),
    ]
}

#[test]
fn the_typed_update_matches_the_lifted_one() {
    for (name, s) in scenes() {
        let w = writes(&s);
        let st = stubs(&s);
        let case = Case {
            point: points::MACHINE_UPDATE.base,
            writes: &w,
            regs: Regs { ecx: 0x1111, edx: 0x2222, ..Default::default() },
            stack: &[OBJECT],
            stubs: &st,
            watch: &[
                (BODY + at::STATE, 0x1c),
                (BODY + at::DOOR, 0x12),
                (GROUP_DATA, 0x30),
                (BITS, 0x40),
                (WORDS, 0x100),
            ],
        };
        if !check(name, &case, &entry) {
            return;
        }
    }
}

/// `b8d30` reads `cl` and `b9fc0` reads edi (`1156f4 xor cl,cl`,
/// `11571d xor edi,edi`), so the door's forward test sets both: a register
/// a callout leaves unset is whatever the guest last held, and `b9fc0`
/// writes twelve bytes through a non-zero edi.
#[test]
fn the_door_forward_callouts_zero_cl_and_edi() {
    use guest_layout::entry::testing;
    use guest_layout::testing::FakeGuest;

    let (_, s) = scenes()
        .into_iter()
        .find(|(name, _)| *name == "a door, forward test behind, basis")
        .expect("the basis scene");
    let st = stubs(&s);
    let mut g = FakeGuest::new();
    g.map(STACK - 0x800, 0x1000);
    for (at, bytes) in writes(&s) {
        g.put(at, &bytes);
    }
    g.put_u32(STACK + 4, OBJECT);
    let regs = Regs { esp: STACK, ecx: 0x1111, edi: 0x3333, ..Default::default() };
    let run = testing::run(&entry, g, regs, |c: &GuestCall, mem| {
        let stub = st.iter().find(|x| x.target == c.target).expect("a stubbed callee");
        for (at, v) in stub.effect.into_iter().chain(stub.second) {
            mem.write(at, &v.to_le_bytes()).expect("a mapped effect");
        }
        Regs { eax: stub.eax, xmm0: u128::from(stub.xmm0), ..Default::default() }
    });
    run.result.clone().expect("the update returns");
    let marker = run.calls.iter().find(|c| c.target == MARKER_GET).expect("the marker call");
    assert_eq!(marker.ecx, Some(0), "b8d30's cl");
    let basis = run.calls.iter().find(|c| c.target == BASIS).expect("the basis call");
    assert_eq!(basis.edi, Some(0), "b9fc0's edi");
}
