use super::*;
use crate::lights::block_on;

const AT: usize = 0x440;
const OBJECT: u32 = 0x8001_0002;
const FRAME: u32 = 0x7000;

fn f(v: f32) -> u32 {
    v.to_bits()
}

/// The calls the kernel made, by name, in order, and the weights it gave.
#[derive(Default)]
struct Fake {
    calls: Vec<String>,
    weights: Vec<(Slot, u32)>,
    graph: u32,
    unbound: Vec<Slot>,
    list: usize,
    velocity: [f32; 3],
}

impl PoseHost for Fake {
    fn pose_constants(&self) -> Constants {
        Constants { scale255: 1.0 / 255.0, half: 0.5, one: 1.0 }
    }
    fn facts(&self, _: Datum) -> Facts {
        Facts { graph: self.graph, forward: 2.0, reverse: 4.0, rate: 5.0 }
    }
    async fn pose_velocity(&mut self, _: &mut ObjectRecord, _: u32) -> [f32; 3] {
        self.calls.push("velocity".into());
        self.velocity
    }
    async fn record_init(&mut self, _: &mut ObjectRecord) {
        self.calls.push("init".into());
    }
    async fn find(&mut self, _: &mut ObjectRecord, block: u32, which: usize) -> u32 {
        assert_eq!(block, 0x1_0000 + AT as u32);
        self.calls.push(format!("find {which}"));
        0x100 + which as u32
    }
    async fn indexed(&mut self, _: &mut ObjectRecord, _: u32, index: u32) -> u32 {
        self.calls.push(format!("indexed {index}"));
        0x200 + index
    }
    async fn bind(&mut self, _: &mut ObjectRecord, slot: Slot, graph_datum: u32, animation: u32) -> bool {
        assert_eq!(graph_datum, 5);
        self.calls.push(format!("bind {slot:?} {animation:#x}"));
        !self.unbound.contains(&slot)
    }
    async fn weigh(&mut self, _: &mut ObjectRecord, object: u32, graph: u32, slot: Slot, weight: u32, frame: u32) {
        assert_eq!((object, graph, frame), (OBJECT, self.graph, FRAME));
        self.calls.push(format!("weigh {slot:?}"));
        self.weights.push((slot, weight));
    }
    async fn list_begin(&mut self, _: &mut ObjectRecord, animation: u32) -> bool {
        self.calls.push(format!("list {animation:#x}"));
        self.list > 0
    }
    async fn list_next(&mut self, _: &mut ObjectRecord, _: u32) -> bool {
        self.calls.push("next".into());
        self.list -= 1;
        self.list > 0
    }
    fn list_animation(&self) -> u32 {
        0x300
    }
    fn list_channel(&self) -> u32 {
        2
    }
}

fn vehicle() -> ObjectRecord {
    let mut r = ObjectRecord::with_core(0, 1, 0x500);
    r.body_addr = 0x1_0000;
    r.set_field(ObjectCore::ANIMATION_MANAGER, AT as i16);
    r.set_field(ObjectCore::FORWARD, [0.25, -0.5, 1.0]);
    r.set_field(ObjectCore::UP, [0.75, 2.0, -1.5]);
    r.body[AT + 0x68..][..4].copy_from_slice(&5u32.to_le_bytes());
    r.body[AT + 0x74..][..4].copy_from_slice(&1u32.to_le_bytes());
    r.body[AT + 0x78..][..4].copy_from_slice(&2u32.to_le_bytes());
    r.set_part_field(VehiclePart::STEER, 0.4);
    r.set_part_field(VehiclePart::SPEED, 3.0);
    r.set_part_field(VehiclePart::FRONT_WHEEL_TRAVEL, 2.5);
    r.set_part_field(VehiclePart::BACK_WHEEL_TRAVEL, -1.0);
    r
}

fn run(host: &mut Fake, body: &mut ObjectRecord) {
    block_on(channels(host, body, OBJECT, FRAME));
}

#[test]
fn a_vehicle_with_no_graph_or_no_manager_asks_only_the_velocity() {
    let mut host = Fake::default();
    let mut body = vehicle();
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["velocity"]);

    let mut host = Fake { graph: 0x6200, ..Default::default() };
    let mut body = vehicle();
    body.set_field(ObjectCore::ANIMATION_MANAGER, -1);
    run(&mut host, &mut body);
    assert_eq!(host.calls, ["velocity"]);
}

#[test]
fn a_new_animation_finds_the_channels_and_a_known_one_does_not() {
    let mut host = Fake { graph: 0x6200, unbound: vec![Slot::Main], ..Default::default() };
    let mut body = vehicle();
    run(&mut host, &mut body);
    let mut want = vec!["velocity".to_string(), "init".into()];
    want.extend((0..6).map(|i| format!("find {i}")));
    want.extend((0..3).map(|i| format!("indexed {i}")));
    // Every named channel's record is 0x10N (word +2 is 0): bound or not,
    // none weighs; the list starts and ends; the indexed ones bind.
    want.extend((0..6).map(|i| format!("bind Main {:#x}", 0x100 + i)));
    want.push("list 0x5".into());
    want.extend((0..3).map(|i| format!("bind Main {:#x}", 0x200 + i)));
    assert_eq!(host.calls, want);
    assert_eq!(body.part_field(VehiclePart::ANIMATION), 5);
    assert_eq!(body.part_field(VehiclePart::CHANNELS), [0x100, 0x101, 0x102, 0x103, 0x104, 0x105]);
    assert_eq!(body.part_field(VehiclePart::INDEXED), [0x200, 0x201, 0x202]);

    let mut host = Fake { graph: 0x6200, unbound: vec![Slot::Main], ..Default::default() };
    let mut body = vehicle();
    body.set_part_field(VehiclePart::ANIMATION, 5);
    run(&mut host, &mut body);
    assert!(!host.calls.iter().any(|c| c.starts_with("find") || c.starts_with("indexed")));
}

#[test]
fn a_stationary_vehicle_with_no_forward_limit_passes_the_sse_indefinite_weight() {
    let k = Fake::default().pose_constants();
    let body = vehicle();
    let facts = Facts::default();
    assert_eq!(named_weight(1, &body, &facts, &k, [0.0; 3]), 0xffc0_0000);
}

#[test]
fn the_named_channels_weigh_in_retails_order() {
    let mut host = Fake { graph: 0x6200, velocity: [1.0, 2.0, -3.0], ..Default::default() };
    let mut body = vehicle();
    body.set_part_field(VehiclePart::ANIMATION, 5);
    body.set_part_field(VehiclePart::CHANNELS, [0x100, 0x101, 0x102, 0x103, 0x104, 0x105]);
    body.set_part_field(VehiclePart::INDEXED, [0xffff_0200, 0x201, 0xffff_0202]);
    body.body[0x288 + 4..][..4].copy_from_slice(&f(0.5).to_le_bytes());
    run(&mut host, &mut body);
    let weights: Vec<f32> = host.weights.iter().map(|&(_, w)| f32::from_bits(w)).collect();
    // Steer; the projection; speed 3 over 2 (clamped); the forward speed
    // over the definition; thrust and brake over 5; the indexed 0.5 * 0.5 + 0.5.
    let across = 2.0f32 * 1.0 - -1.5 * -0.5;
    let along = (0.25f32 * -1.5 - 0.75 * 1.0) * 2.0;
    let lift = 0.75f32 * -0.5 - 0.25 * 2.0;
    let projection = ((1.0 * across + along + -3.0 * lift) / 2.0 + 1.0) * 0.5;
    let forward = 1.0f32 * -3.0 + -0.5 * 2.0 + 1.0 * 0.25;
    let forward = forward / 4.0 * 0.5 + 0.5;
    assert_eq!(weights, [0.4, projection, 1.0, forward, 0.5, -0.2, 0.75]);
}

#[test]
fn the_list_entries_weigh_by_their_analog_byte() {
    let mut host = Fake { graph: 0x6200, list: 3, ..Default::default() };
    let mut body = vehicle();
    body.set_part_field(VehiclePart::ANIMATION, 5);
    // Every named and indexed channel is none; the list's channel is 2.
    body.set_part_field(VehiclePart::CHANNELS, [0xffff_0000; 6]);
    body.set_part_field(VehiclePart::INDEXED, [0xffff_0000; 3]);
    body.body[0x398 + 2] = 51;
    run(&mut host, &mut body);
    assert_eq!(host.weights.len(), 3);
    assert!(host.weights.iter().all(|&(s, w)| s == Slot::List && w == f(51.0f32 * (1.0f32 / 255.0))));
    body.body[0x398 + 2] = 0xff;
    let mut host = Fake { graph: 0x6200, list: 1, ..Default::default() };
    run(&mut host, &mut body);
    assert_eq!(host.weights, [(Slot::List, f(1.0))]);
}

struct Sampler {
    live: bool,
    kind: u8,
    calls: Vec<String>,
}

impl SampleHost for Sampler {
    fn named(&self, _: u32) -> bool {
        self.live
    }
    async fn animation(&mut self, _: u32) -> u32 {
        self.calls.push("animation".into());
        0x7400
    }
    fn kind(&self, animation: u32) -> u8 {
        assert_eq!(animation, 0x7400, "the kind of a null animation is never read from memory");
        self.kind
    }
    fn frame(&self, _: u32) -> [u32; 3] {
        [0xf0, 0xf1, 0xf2]
    }
    async fn sample(&mut self, record: u32, weight: u32, a: u32, scale: u32, words: [u32; 3]) {
        self.calls.push(format!("sample {record:#x} {weight:#x} {a:#x} {scale:#x} {words:x?}"));
    }
    async fn overlay(&mut self, record: u32, weight: u32, scale: u32, frame: u32, words: [u32; 3]) {
        self.calls.push(format!("overlay {record:#x} {weight:#x} {scale:#x} {frame:#x} {words:x?}"));
    }
}

#[test]
fn the_callback_samples_the_record_or_its_overlay() {
    let mut host = Sampler { live: true, kind: 0, calls: Vec::new() };
    block_on(sample(&mut host, 0x7300, 0x33, 0x44, CALLBACK_SCALE, FRAME));
    assert_eq!(host.calls, ["animation", "sample 0x7300 0x33 0x44 0x3f800000 [f0, f1, f2]"]);

    let mut host = Sampler { live: true, kind: 0xff, calls: Vec::new() };
    block_on(sample(&mut host, 0x7300, 0x33, 0x44, CALLBACK_SCALE, FRAME));
    assert_eq!(host.calls, ["animation", "overlay 0x7300 0x33 0x3f800000 0x7000 [f0, f1, f2]"]);

    // A record that names no animation has no kind to read (retail reads
    // the low page, zero): it samples, without a memory read at `+12`.
    let mut host = Sampler { live: false, kind: 0xff, calls: Vec::new() };
    block_on(sample(&mut host, 0x7300, 0x33, 0x44, CALLBACK_SCALE, FRAME));
    assert_eq!(host.calls, ["sample 0x7300 0x33 0x44 0x3f800000 [f0, f1, f2]"]);
}
