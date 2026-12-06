use super::*;
use crate::lights::block_on;

const OBJECT: u32 = 0xe200_0001;
const BODY: u32 = 0x7000_0000;
const NONE: u32 = u32::MAX;

/// A host that answers from fields and logs its callouts.
struct Fake {
    state: MachineState,
    door: MachineDoor,
    def: MachineDefinition,
    record: DeviceAnimation,
    config: u16,
    component: u32,
    effect: u32,
    driver: Option<u32>,
    tick: u32,
    network: u8,
    group_value: f32,
    parent: u32,
    near: Vec<u32>,
    candidate: Candidate,
    facing: Facing,
    rate: CycleRate,
    entries: Vec<(i32, bool, f32)>,
    log: Vec<String>,
}

impl Fake {
    fn new() -> Self {
        let mut def = MachineDefinition::default();
        def.set_radius(2.0);
        def.set_timeout(1.0);
        def.set_scale_low(0.25);
        def.set_scale_high(0.75);
        let mut state = MachineState::default();
        state.set_group(NONE);
        let mut record = DeviceAnimation::default();
        record.set_tag(0x1234_0001);
        record.set_index(2);
        Fake {
            state,
            door: MachineDoor::default(),
            def,
            record,
            config: 0,
            component: NONE,
            effect: NONE,
            driver: None,
            tick: 0,
            network: 0,
            group_value: 0.0,
            parent: NONE,
            near: Vec::new(),
            candidate: Candidate { group: NONE, ..Candidate::default() },
            facing: Facing { forward: [1.0, 0.0, 0.0], centre: [0.0; 3] },
            rate: CycleRate { value: 0.5, above: true },
            entries: Vec::new(),
            log: Vec::new(),
        }
    }
}

impl MachineHost for Fake {
    fn object(&self) -> u32 {
        OBJECT
    }
    fn body_address(&self) -> u32 {
        BODY
    }
    fn state(&self) -> MachineState {
        self.state.clone()
    }
    fn door(&self) -> MachineDoor {
        self.door.clone()
    }
    fn definition(&self) -> MachineDefinition {
        self.def.clone()
    }
    fn config(&self) -> u16 {
        self.config
    }
    fn component(&self) -> u32 {
        self.component
    }
    fn effect(&self) -> u32 {
        self.effect
    }
    fn animation_record(&self) -> DeviceAnimation {
        self.record.clone()
    }
    fn driver(&self) -> Option<u32> {
        self.driver
    }
    fn dt(&self) -> f32 {
        0.5
    }
    fn tick(&self) -> u32 {
        self.tick
    }
    fn network_mode(&self) -> u8 {
        self.network
    }
    fn epsilon(&self) -> f32 {
        0.001
    }
    fn word_scale(&self) -> f32 {
        100.0
    }
    fn group_value(&self, _: u32) -> f32 {
        self.group_value
    }
    fn parent(&self) -> u32 {
        self.parent
    }
    fn fallback_radius(&self) -> f32 {
        9.0
    }
    fn candidate(&self, _: u32) -> Candidate {
        self.candidate
    }
    fn ancestor(&self, _: u32) -> Ancestor {
        Ancestor { post: true, parent: NONE }
    }
    fn cycle_rate(&self, _: f32, _: &MachineDefinition) -> CycleRate {
        self.rate
    }
    fn door_entry(&mut self, index: i32, set: bool, scaled: f32) {
        self.entries.push((index, set, scaled));
    }
    fn set_flags(&mut self, flags: u32) {
        self.state.set_flags(flags);
    }
    fn set_position(&mut self, v: f32) {
        self.state.set_position(v);
    }
    fn set_position_rate(&mut self, v: f32) {
        self.state.set_position_rate(v);
    }
    fn set_timer(&mut self, v: i32) {
        self.door.set_timer(v);
    }
    fn set_group_value(&mut self, group: u32, v: f32) {
        self.log.push(format!("group value {group} {v}"));
    }
    async fn component_update(&mut self, component: u32, value: f32) {
        self.log.push(format!("component {component} {value}"));
    }
    async fn driver_reset(&mut self, _: u32, value: f32) {
        self.log.push(format!("reset {value}"));
    }
    async fn driver_play(&mut self, _: u32, value: f32, _: u32, _: u32) {
        self.log.push(format!("play {value}"));
    }
    async fn attach_effect(&mut self, effect: u32) {
        self.log.push(format!("effect {effect}"));
    }
    async fn notify(&mut self, _: u32) {
        self.log.push("notify".into());
    }
    async fn spatial_visit(&mut self, radius: f32) -> Vec<u32> {
        self.log.push(format!("visit {radius}"));
        self.near.clone()
    }
    async fn door_forward(&mut self, _: u32) -> Facing {
        self.log.push("forward".into());
        self.facing
    }
    async fn group_set(&mut self, group: u32, value: f32) {
        self.log.push(format!("group {group} {value}"));
    }
    async fn reset(&mut self, _: u32) {
        self.log.push("object reset".into());
    }
    async fn awake(&mut self, _: u32) {
        self.log.push("awake".into());
    }
    async fn wake_post(&mut self, _: u32) -> u32 {
        self.log.push("wake post".into());
        0x3333_3300
    }
    async fn asleep(&mut self, _: u32) -> u32 {
        self.log.push("asleep".into());
        0x4444_4400
    }
}

fn cycling() -> Fake {
    let mut h = Fake::new();
    h.def.set_kind(2);
    h
}

fn door() -> Fake {
    let mut h = Fake::new();
    h.def.set_kind(0);
    h.near = vec![0xe300_0005];
    // The object's low bits stagger it: tick 3 over object 1 visits.
    h.tick = 3;
    h
}

#[test]
fn an_idle_machine_asks_the_guest_whether_it_sleeps() {
    let mut h = Fake::new();
    h.def.set_kind(1);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["asleep"]);
    assert_eq!(eax, 0x4444_4400);
}

#[test]
fn the_component_follows_the_power_at_least_zero_or_one() {
    let mut h = Fake::new();
    h.def.set_kind(1);
    h.config = 1 << 12;
    h.component = 3;
    h.state.set_power(0.5);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["component 3 0.5", "asleep"]);
    assert_eq!(eax, 0x4444_4401);
    // Near zero with bit 10: the floor is one.
    let mut h = Fake::new();
    h.def.set_kind(1);
    h.config = 1 << 12 | 1 << 10;
    h.component = 3;
    h.state.set_power(0.0);
    block_on(update(&mut h));
    assert_eq!(h.log, ["component 3 1", "asleep"]);
    // Near zero without it: nothing; and a NaN power counts as far.
    let mut h = Fake::new();
    h.def.set_kind(1);
    h.config = 1 << 12;
    h.component = 3;
    block_on(update(&mut h));
    assert_eq!(h.log, ["asleep"]);
    h.log.clear();
    h.state.set_power(f32::NAN);
    block_on(update(&mut h));
    assert_eq!(h.log, ["component 3 0", "asleep"]);
}

#[test]
fn a_cycling_machine_advances_the_position_and_tells_the_guest() {
    let mut h = cycling();
    h.state.set_position(0.25);
    h.state.set_position_rate(7.0);
    h.state.set_group(4);
    h.effect = 9;
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["effect 9", "notify", "group value 4 0.5", "asleep"]);
    assert_eq!(h.state.position(), 0.5);
    assert_eq!(h.state.position_rate(), 0.0);
    assert_eq!(eax, 0x4444_4401);
}

#[test]
fn a_cycling_machine_wraps_and_plays_its_driver() {
    let mut h = cycling();
    h.state.set_position(0.875);
    h.driver = Some(BODY + 0x130);
    block_on(update(&mut h));
    // 0.875 + 0.5 * 0.5 = 1.125, wrapped to 0.125.
    assert_eq!(h.log, ["reset 0.875", "play 1", "reset 0", "notify", "play 0.125", "asleep"]);
    assert_eq!(h.state.position(), 0.125);
}

#[test]
fn a_cycling_machine_below_the_threshold_does_nothing() {
    let mut h = cycling();
    h.rate = CycleRate { value: 0.0, above: false };
    h.state.set_position(0.25);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["asleep"]);
    assert_eq!((h.state.position(), eax & 0xff), (0.25, 0));
}

#[test]
fn a_door_on_its_tick_blocks_what_stands_in_a_closed_way() {
    let mut h = door();
    // Door flags 0 and position 0: the forward test. Behind the door blocks.
    h.state.set_group(2);
    h.door.set_flags(4);
    h.candidate.position = [-1.0, 0.0, 0.0];
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["visit 2", "forward", "group 2 1", "asleep"]);
    assert_eq!(eax & 0xff, 1);
    // In front of the door does not.
    let mut h = door();
    h.state.set_group(2);
    h.door.set_flags(4);
    h.candidate.position = [1.0, 0.0, 0.0];
    block_on(update(&mut h));
    assert_eq!(h.log, ["visit 2", "forward", "asleep"]);
}

#[test]
fn a_door_visits_every_fourth_tick_outside_network_mode_four() {
    let mut h = door();
    h.tick = 1;
    block_on(update(&mut h));
    assert_eq!(h.log, ["asleep"]);
    let mut h = door();
    h.tick = 3;
    h.network = 4;
    block_on(update(&mut h));
    assert_eq!(h.log, ["asleep"]);
    // Tick 3 over object 1 visits.
    let mut h = door();
    block_on(update(&mut h));
    assert_eq!(h.log[0], "visit 2");
    // No radius: the body's own.
    let mut h = door();
    h.def.set_radius(0.0);
    block_on(update(&mut h));
    assert_eq!(h.log[0], "visit 9");
}

#[test]
fn an_open_door_blocks_without_looking() {
    let mut h = door();
    h.state.set_position(0.5);
    h.state.set_group(2);
    h.door.set_flags(4);
    block_on(update(&mut h));
    assert_eq!(h.log, ["visit 2", "group 2 1", "asleep"]);
}

#[test]
fn what_the_door_ignores_does_not_block() {
    for c in [
        Candidate { kind: 1, group: NONE, ..Candidate::default() },
        Candidate { kind: 0, body_bit_2: true, group: NONE, ..Candidate::default() },
        Candidate { kind: 0, definition_bit_14: true, group: NONE, ..Candidate::default() },
    ] {
        let mut h = door();
        h.state.set_group(2);
        h.candidate = c;
        block_on(update(&mut h));
        assert_eq!(h.log, ["visit 2", "asleep"], "{c:?}");
    }
    // A marked type-1 object is tested; without door bits 4 and 8 it blocks.
    let mut h = door();
    h.state.set_group(2);
    h.candidate = Candidate { kind: 1, definition_bit_20: true, group: NONE, ..Candidate::default() };
    block_on(update(&mut h));
    assert_eq!(h.log, ["visit 2", "group 2 1", "asleep"]);
}

#[test]
fn the_door_words_follow_the_position_through_the_range() {
    let mut h = door();
    h.tick = 1;
    h.door.set_range_start(3);
    h.door.set_range_count(2);
    h.state.set_position(0.5);
    h.state.set_group(1);
    block_on(update(&mut h));
    // (0.75 - 0.25) * 0.5 + 0.25 = 0.5, scaled by 100; the group is
    // open, so the bits are set.
    assert_eq!(h.entries, [(3, true, 50.0), (4, true, 50.0)]);
    // Out-of-range values clamp.
    let mut h = door();
    h.tick = 1;
    h.door.set_range_start(-1);
    h.door.set_range_count(1);
    h.state.set_position(100.0);
    block_on(update(&mut h));
    assert_eq!(h.entries, [(-1, false, 100.0)], "no group: the bit clears");
}

#[test]
fn an_open_door_counts_and_drops_its_group_at_the_timeout() {
    let mut h = door();
    h.tick = 1;
    h.state.set_position(1.0);
    h.state.set_group(1);
    h.door.set_timer(2);
    let eax = block_on(update(&mut h));
    // 3 * 0.5 = 1.5 > 1.
    assert_eq!(h.log, ["group 1 0", "asleep"]);
    assert_eq!((h.door.timer(), eax & 0xff), (3, 1));
    // Bit 1 holds the timer at zero.
    let mut h = door();
    h.tick = 1;
    h.state.set_position(1.0);
    h.door.set_flags(2);
    h.door.set_timer(2);
    block_on(update(&mut h));
    assert_eq!(h.door.timer(), 0);
}

#[test]
fn the_wake_bit_resets_and_wakes() {
    let mut h = Fake::new();
    h.def.set_kind(1);
    h.state.set_flags(flags::WAKE | 0x10);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["object reset", "awake", "wake post"]);
    assert_eq!(h.state.flags(), 0x10);
    assert_eq!(eax, 0x3333_3301);
}

#[test]
fn a_post_ancestor_wakes_the_machine() {
    let mut h = Fake::new();
    h.def.set_kind(1);
    h.parent = 0xe100_0002;
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["awake", "wake post"]);
    assert_eq!(eax, 0x3333_3301);
}
