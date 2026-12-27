use super::*;

#[test]
fn visibility_changes_round_trip_without_consuming_a_header_flag() {
    let mut encoder = BlockEncoder::new();
    let mut object = Object::new(1);
    object.flags = u8::MAX;
    for (tick, hidden) in [false, true, false].into_iter().enumerate() {
        object.hidden = hidden;
        encoder.push(&Frame {
            tick: tick as u32,
            objects: vec![object.clone()],
            ..Frame::default()
        }).unwrap();
    }
    let frames = decode_block(&encoder.finish().unwrap()).unwrap();
    assert_eq!(frames.len(), 3);
    for (frame, hidden) in frames.iter().zip([false, true, false]) {
        let object = frame.object(1).unwrap();
        assert_eq!(object.flags, u8::MAX);
        assert_eq!(object.hidden, hidden);
        assert_eq!(serde_json::to_value(frame).unwrap()["objects"][0]["hidden"], hidden);
    }
    // A version-one object with the highest possible legacy flag byte.
    let mut legacy = QObject::default();
    legacy.head[3] = 255;
    assert!(!legacy.object(1).hidden);
}

fn biped(id: u32, x: f32) -> Object {
    let mut o = Object::new(id);
    o.kind = 0;
    o.tag = 0xe100_0042;
    o.flags = 3;
    o.transform = Transform {
        position: [x, 2.5, -1.25],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        scale: 1.0,
    };
    o.velocity = [0.3, 0.0, 0.0];
    o.anim = Some(Anim {
        graph: 0xe200_0001,
        channels: [
            Channel { graph: 0xe200_0001, inherited: -1, index: 7, frame: x * 0.5 },
            Channel::default(),
            Channel::default(),
        ],
    });
    o.nodes = (0..40)
        .map(|n| {
            let mut m = [0f32; 13];
            m[0] = 1.0;
            m[1] = 1.0;
            m[5] = 1.0;
            m[9] = 1.0;
            m[10] = x + n as f32 * 0.01;
            m[11] = 2.5;
            m[12] = -1.25 + n as f32 * 0.05;
            Node(m)
        })
        .collect();
    o.vitality = Vitality { body: 1.0, shield: 0.75, flags: 0 };
    o.unit = Some(Unit {
        player: 0xec70_0000,
        actor: NONE,
        team: 1,
        seat: -1,
        weapon: 0xe0ff_0003,
        aim: [0.6, 0.8, 0.0],
    });
    o.permutations = vec![0, 2, 1];
    o.sphere = [x, 2.5, -0.6, 0.9];
    o
}

fn crate_at(id: u32) -> Object {
    let mut o = Object::new(id);
    o.kind = 10;
    o.tag = 0xe300_0005;
    o.transform = Transform { position: [4.0, 4.0, 0.0], forward: [0.0, 1.0, 0.0], up: [0.0, 0.0, 1.0], scale: 1.0 };
    o
}

fn player() -> Player {
    Player { id: 0xec70_0000, name: "Chief".into(), team: 1, unit: 0xe0ff_0001, local_user: 0, camo: 0, spawn_grace: 0 }
}

fn frame(tick: u32) -> Frame {
    let x = tick as f32 * 0.1;
    let mut f = Frame {
        tick,
        objects: vec![crate_at(0xe0ff_0002), biped(0xe0ff_0001, x)],
        players: vec![player()],
        ..Default::default()
    };
    if tick == 3 {
        f.events.push(Event::Kill {
            attacker: 0xec70_0000,
            victim: 0xec71_0001,
            code: 5,
            victim_unit: 0xe0f0_0009,
            attacker_unit: 0xe0ff_0001,
            position: Some([1.0, 2.0, 3.0]),
            attacker_position: None,
        });
        f.effects.push(EffectStart {
            id: 0xe500_0001,
            tag: 0xe600_0010,
            object: 0xe0ff_0001,
            position: Some([x, 2.5, -1.0]),
            direction: Some([0.0, 0.6, 0.8]),
            seed: 0x1234_5678_9abc_def0,
        });
        f.sounds.push(SoundStart {
            id: 0x7300_0002,
            tag: 0xe700_0003,
            seed: 99,
            gain: 0.5,
            pitch: -0.25,
            start: 1003,
            source: [7; 17],
            object: 0xe0ff_0001,
            position: Some([x, 2.5, -1.25]),
        });
    }
    if tick >= 4 {
        // The crate is deleted at tick 4.
        f.objects.retain(|o| o.kind != 10);
        f.events.push(Event::Deleted { id: 0xe0ff_0002, object_kind: 10, tag: 0xe300_0005 });
    }
    f
}

#[test]
fn a_block_decodes_to_its_frames_quantised() {
    let mut enc = BlockEncoder::new();
    let frames: Vec<Frame> = (1..=6).map(frame).collect();
    for f in &frames {
        enc.push(f).unwrap();
    }
    let raw = enc.finish().unwrap();
    assert!(enc.is_empty());
    assert_eq!(block_range(&raw).unwrap(), (1, 6));
    let decoded = decode_block(&raw).unwrap();
    let expected: Vec<Frame> = frames.iter().map(Frame::quantised).collect();
    assert_eq!(decoded, expected);
    assert!(decoded[3].object(0xe0ff_0002).is_none(), "the deleted crate is gone");
    assert_eq!(decoded[2].effects[0].seed, 0x1234_5678_9abc_def0);
}

#[test]
fn the_grids_hold_positions_to_a_thousandth() {
    let f = frame(7).quantised();
    let b = f.object(0xe0ff_0001).unwrap();
    assert!((b.transform.position[0] - 0.7).abs() <= 0.5 / POSITION_SCALE);
    assert!((b.unit.unwrap().aim[0] - 0.6).abs() <= 0.5 / AXIS_SCALE + f32::EPSILON);
    // Floats without a grid keep their bits.
    assert_eq!(b.vitality.shield, 0.75);
    assert_eq!(b.anim.unwrap().channels[0].frame, 7.0f32 * 0.1 * 0.5);
}

#[test]
fn a_frame_that_changes_nothing_costs_a_few_bytes() {
    let mut enc = BlockEncoder::new();
    let mut still = frame(1);
    enc.push(&still).unwrap();
    let key = enc.body.len();
    still.tick = 2;
    enc.push(&still).unwrap();
    let delta = enc.body.len() - key;
    assert!(delta <= 8, "an unchanged frame took {delta} bytes");
}

#[test]
fn frames_follow_one_another_and_a_block_fills() {
    let mut enc = BlockEncoder::new();
    enc.push(&frame(10)).unwrap();
    assert!(enc.push(&frame(12)).is_err(), "a tick skipped");
    for t in 11..10 + BLOCK_TICKS {
        enc.push(&frame(t)).unwrap();
    }
    assert!(enc.is_full());
    assert!(enc.push(&frame(10 + BLOCK_TICKS)).is_err());
    let raw = enc.finish().unwrap();
    assert_eq!(block_range(&raw).unwrap(), (10, BLOCK_TICKS));
    // The next block starts with a keyframe of its own.
    enc.push(&frame(10 + BLOCK_TICKS)).unwrap();
    let next = enc.finish().unwrap();
    assert_eq!(decode_block(&next).unwrap(), vec![frame(10 + BLOCK_TICKS).quantised()]);
}

#[test]
fn a_damaged_block_is_refused_by_name() {
    let mut enc = BlockEncoder::new();
    enc.push(&frame(1)).unwrap();
    let raw = enc.finish().unwrap();
    assert!(decode_block(&raw[..raw.len() - 3]).is_err());
    let mut other = raw.clone();
    other[0] = 9;
    assert!(decode_block(&other).unwrap_err().to_string().contains("version 9"));
    let mut longer = raw;
    longer.push(0);
    assert!(decode_block(&longer).is_err());
}

#[test]
fn a_held_frame_repeats_the_one_before_even_across_blocks() {
    let mut enc = BlockEncoder::new();
    enc.push(&frame(1)).unwrap();
    enc.push_held(2).unwrap();
    assert!(enc.push_held(4).is_err(), "a tick skipped");
    let first = decode_block(&enc.finish().unwrap()).unwrap();
    let mut expected = frame(1).quantised();
    expected.tick = 2;
    assert_eq!(first[1], expected);
    // The next block starts held: a keyframe of the same state.
    enc.push_held(3).unwrap();
    let next = decode_block(&enc.finish().unwrap()).unwrap();
    expected.tick = 3;
    assert_eq!(next, vec![expected]);
}
