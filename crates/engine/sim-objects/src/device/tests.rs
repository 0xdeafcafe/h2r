use super::*;
use crate::lights::block_on;

const OBJECT: u32 = 0xe200_0001;
const BODY: u32 = 0x7000_0000;

/// A host that answers from fields and logs its callouts.
struct Fake {
    body: DeviceBody,
    def: DeviceDefinition,
    record: DeviceAnimation,
    animation: Option<u32>,
    group: f32,
    kind: u8,
    sleep: u8,
    moved: bool,
    stepped_to: f32,
    log: Vec<String>,
}

impl Fake {
    fn new() -> Self {
        let mut def = DeviceDefinition::default();
        def.set_rate_one(2.0);
        def.set_rate_zero(4.0);
        def.set_ease_one(0.5);
        def.set_ease_zero(0.25);
        def.set_delay(1.0);
        let mut body = DeviceBody::default();
        body.set_power_group(u32::MAX);
        body.set_position_group(u32::MAX);
        let mut record = DeviceAnimation::default();
        record.set_tag(0x1234_0001);
        record.set_index(2);
        Fake {
            body,
            def,
            record,
            animation: None,
            group: 1.0,
            kind: 7,
            sleep: 0,
            moved: true,
            stepped_to: 0.5,
            log: Vec::new(),
        }
    }
}

impl DeviceHost for Fake {
    fn object(&self) -> u32 {
        OBJECT
    }
    fn body_address(&self) -> u32 {
        BODY
    }
    fn body(&self) -> DeviceBody {
        self.body.clone()
    }
    fn definition(&self) -> DeviceDefinition {
        self.def.clone()
    }
    fn animation_record(&self, _: u32) -> DeviceAnimation {
        self.record.clone()
    }
    fn animation(&self) -> Option<u32> {
        self.animation
    }
    fn dt(&self) -> f32 {
        0.5
    }
    fn group_value(&self, _: u32) -> f32 {
        self.group
    }
    fn kind(&self) -> u8 {
        self.kind
    }
    fn data(&self) -> u32 {
        0x1111_1100
    }
    fn sleep(&self) -> (u32, u8) {
        (0x2222_2200, self.sleep)
    }
    fn set_flags(&mut self, flags: u32) {
        self.body.set_flags(flags);
    }
    fn set_position(&mut self, v: f32) {
        self.body.set_position(v);
    }
    fn set_position_rate(&mut self, v: f32) {
        self.body.set_position_rate(v);
    }
    fn set_delay(&mut self, v: u16) {
        self.body.set_delay(v);
    }
    async fn step_position(&mut self, _: u32, _: Option<u32>, _: f32) -> Step {
        self.log.push("step position".into());
        Step { moved: self.moved, value: self.stepped_to }
    }
    async fn step_power(&mut self, _: u32, _: Option<u32>) -> bool {
        self.log.push("step power".into());
        self.moved
    }
    async fn notify(&mut self, _: u32) {
        self.log.push("notify".into());
    }
    async fn trigger(&mut self, _: u32, trigger: u32) {
        self.log.push(format!("trigger {trigger:#x}"));
    }
    async fn animation_set(&mut self, record: u32, _: f32) {
        self.log.push(format!("set {:#x}", record - BODY));
    }
    async fn animation_play(&mut self, record: u32, _: f32, _: u32, _: u32) {
        self.log.push(format!("play {:#x}", record - BODY));
    }
    async fn animation_valid(&mut self, _: u32) -> bool {
        true
    }
    async fn limited_step(&mut self, call: Limited) -> bool {
        self.log.push(format!("limited {:#x}", call.step - BODY));
        // The step moves the followed value to the target.
        if call.value - BODY == at::POSITION {
            self.body.set_position(call.target);
        } else {
            self.body.set_power(call.target);
        }
        self.moved
    }
    async fn wake_machine(&mut self, _: u32) {
        self.log.push("wake machine".into());
    }
    async fn wake_path(&mut self, _: u32) -> u32 {
        self.log.push("wake path".into());
        0x3333_3300
    }
}

#[test]
fn a_positioned_device_steps_and_latches_the_done_bit() {
    let mut h = Fake::new();
    h.body.set_flags(flags::POSITIONED | flags::MOVING);
    h.body.set_position(0.25);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["step position", "notify"]);
    assert_eq!(h.body.position(), 0.5);
    assert_eq!(h.body.position_rate(), 0.5);
    assert_eq!(h.body.flags(), flags::POSITIONED | flags::POSITION_DONE);
    assert_eq!(eax, 1);
}

#[test]
fn a_done_device_does_nothing_and_returns_zero() {
    let mut h = Fake::new();
    h.body.set_flags(flags::POSITIONED | flags::POSITION_DONE);
    let eax = block_on(update(&mut h));
    assert!(h.log.is_empty());
    assert_eq!(eax & 0xff, 0);
}

#[test]
fn a_group_that_matches_with_no_rate_resets_the_delay() {
    let mut h = Fake::new();
    h.body.set_position_group(3);
    h.body.set_position(1.0);
    h.body.set_delay(7);
    block_on(update(&mut h));
    assert_eq!(h.body.delay(), 0);
    assert!(h.log.is_empty());
}

#[test]
fn a_group_that_differs_steps_and_triggers() {
    let mut h = Fake::new();
    h.body.set_position_group(3);
    h.body.set_position(0.0);
    // Rested long enough (8 * 0.5 >= 1): the step runs, the rate is
    // clipped to the limit, and the position moves to the group's value.
    h.body.set_delay(8);
    h.body.set_position_rate(100.0);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["limited 0x144", "trigger 0x0", "notify"]);
    assert_eq!(h.body.position(), 1.0);
    assert_eq!(h.body.position_rate(), 4.0, "the rate is clipped to the power's limit");
    assert_eq!(eax & 0xff, 1);
}

/// `1069ad` to `1069b4`: the direction byte is `position rate > 0`, so a rate that is not above zero is clipped to the
/// limit's negation (`106a68` to `106a7c`).
#[test]
fn a_falling_rate_is_clipped_to_the_negated_limit() {
    let mut h = Fake::new();
    h.body.set_position_group(3);
    h.body.set_position(0.0);
    h.body.set_delay(8);
    h.body.set_position_rate(-100.0);
    block_on(update(&mut h));
    assert_eq!(h.body.position_rate(), -4.0);
}

#[test]
fn the_delay_counts_and_triggers_once() {
    let mut h = Fake::new();
    h.body.set_position_group(3);
    h.body.set_position(0.0);
    h.def.set_delay_trigger(0x77);
    // 0 * 0.5 < 1, the position is zero and not above the group: count.
    let eax = block_on(update(&mut h));
    assert_eq!((h.body.delay(), h.log.as_slice(), eax & 0xff), (1, [String::from("trigger 0x77")].as_slice(), 1));
    h.log.clear();
    block_on(update(&mut h));
    assert_eq!((h.body.delay(), h.log.is_empty()), (2, true));
}

#[test]
fn a_power_group_that_differs_steps_the_power() {
    let mut h = Fake::new();
    h.body.set_power_group(2);
    h.body.set_power(0.0);
    h.animation = Some(BODY + 0x130);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["set 0x1ac", "limited 0x138", "notify", "play 0x1ac"]);
    assert_eq!(h.body.power(), 1.0);
    assert_eq!(eax & 0xff, 1);
}

#[test]
fn the_wake_flag_wakes_a_machine_and_clears_when_asleep() {
    let mut h = Fake::new();
    h.body.set_flags(flags::POSITIONED | flags::POSITION_DONE | flags::WAKE);
    let eax = block_on(update(&mut h));
    assert_eq!(h.log, ["wake machine", "wake path"]);
    assert_eq!(eax, 0x2222_2201);
    assert_eq!(h.body.flags() & flags::WAKE, 0);
    // Awake: the flag stays. Another type: no calls.
    let mut h = Fake::new();
    h.body.set_flags(flags::POSITIONED | flags::POSITION_DONE | flags::WAKE);
    h.sleep = 5;
    h.kind = 9;
    let eax = block_on(update(&mut h));
    assert!(h.log.is_empty());
    assert_eq!(eax, 0x2222_2201);
    assert_ne!(h.body.flags() & flags::WAKE, 0);
}
