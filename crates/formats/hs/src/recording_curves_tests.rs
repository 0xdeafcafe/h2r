//! Streams read as channels and written back, within the encoder's unit.
use super::*;
use crate::recording::{Game, decode_stream, prologue_len};
use crate::recording_capture::{direction, encode, quantize};

const H2: Game = Game::Halo2;

fn still() -> Sample {
    Sample {
        facing: [1.0, 0.0, 0.0],
        aiming: [1.0, 0.0, 0.0],
        looking: [1.0, 0.0, 0.0],
        second_weapon: -1,
        ..Sample::default()
    }
}

/// A take: a walk that ramps up, a turn, a held flag and a weapon change.
fn take() -> Vec<Sample> {
    (0..120u32)
        .map(|t| {
            let mut s = still();
            s.throttle = [(t as f32 / 40.0).min(1.0), 0.0];
            let yaw = if t < 30 { 0 } else { ((t - 30) as i16 * 4).min(300) };
            s.facing = direction([yaw, 0]);
            s.aiming = direction([yaw, (t as i16 / 2).min(40)]);
            s.looking = s.aiming;
            if (50..80).contains(&t) {
                s.flags = 0b101;
            }
            if t >= 100 {
                s.weapon = 1;
            }
            s
        })
        .collect()
}

fn same(a: &Sample, b: &Sample, at: usize) {
    for i in 0..2 {
        assert!((a.throttle[i] - b.throttle[i]).abs() <= 0.011, "throttle {i} at {at}");
    }
    assert_eq!((a.flags, a.weapon, a.second_weapon), (b.flags, b.weapon, b.second_weapon), "at {at}");
    for (x, y) in [(a.facing, b.facing), (a.aiming, b.aiming), (a.looking, b.looking)] {
        let (p, q) = (quantize(x), quantize(y));
        for i in 0..2 {
            let d = (f32::from(p[i]) - f32::from(q[i])).abs() * DEGREES_PER_UNIT;
            assert!(d <= 0.5 + DEGREES_PER_UNIT + 1e-3, "angle {i} off {d} degrees at {at}");
        }
    }
}

#[test]
fn a_take_survives_keys_and_back() {
    let samples = take();
    let (stream, ticks) = encode(&samples, 4).unwrap();
    assert_eq!(ticks, 120);
    let curves = Curves::decode(H2, 4, &stream).unwrap();
    assert_eq!(curves.ticks, 120);
    let names: Vec<_> = curves.channels.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names[..2], ["throttle_x", "throttle_y"]);
    // Flag bits 0 and 2 were ever set, bit 1 never.
    assert!(names.contains(&"flag_0") && names.contains(&"flag_2") && !names.contains(&"flag_1"));
    // The reducer keeps few keys: a still channel is two, a ramp a few.
    assert_eq!(curves.channel("throttle_y").unwrap().keys.len(), 2);
    assert!(curves.channel("throttle_x").unwrap().keys.len() < 6);
    let flag = &curves.channel("flag_0").unwrap().keys;
    assert_eq!(flag.iter().map(|k| (k.tick, k.value)).collect::<Vec<_>>(), [(0, 0.0), (50, 1.0), (80, 0.0)]);

    let (again, ticks2) = curves.encode(4).unwrap();
    assert_eq!(ticks2, 120);
    let back = decode_samples(H2, 4, &again).unwrap();
    assert_eq!(back.len(), samples.len());
    for (i, (a, b)) in samples.iter().zip(&back).enumerate() {
        same(a, b, i);
    }
    assert_eq!(decode_stream(H2, 4, &again).unwrap().ticks, 120);
}

#[test]
fn a_fixture_stream_decodes_to_keys_encodes_and_decodes_again() {
    // The editor tests' shape: a prologue of odd bytes, a throttle event,
    // an aiming_speed event and the end.
    let mut s: Vec<u8> = (0..prologue_len(H2, 1)).map(|i| (i as u8).wrapping_mul(7).wrapping_add(1)).collect();
    s.extend_from_slice(&[(6 << 2) | 2, 4]);
    s.extend_from_slice(&0.5f32.to_le_bytes());
    s.extend_from_slice(&[0; 4]);
    s.extend_from_slice(&[(3 << 2) | 1, 5]);
    s.extend_from_slice(&[(1 << 2) | 2, 2]);
    let first = decode_samples(H2, 1, &s).unwrap();
    assert_eq!(first.len(), 7);
    assert_eq!(first[3].throttle, first[0].throttle);
    assert_eq!(first[4].throttle, [0.5, 0.0]);
    let curves = curves_of(&first);
    let (again, _) = curves.encode(1).unwrap();
    let second = decode_samples(H2, 1, &again).unwrap();
    assert_eq!(second.len(), 7);
    for (i, (a, b)) in first.iter().zip(&second).enumerate() {
        same(a, b, i);
    }
}

#[test]
fn a_turn_in_one_delta_reads_for_every_masked_vector() {
    let mut takes = vec![still(); 4];
    takes[2].facing = direction([10, 0]);
    takes[2].aiming = takes[2].facing;
    takes[3] = takes[2];
    takes[3].aiming = direction([10, 300]);
    let (s, _) = encode(&takes, 1).unwrap();
    let back = decode_samples(H2, 1, &s).unwrap();
    assert_eq!(quantize(back[2].facing), [10, 0]);
    assert_eq!(quantize(back[2].aiming), [10, 0]);
    assert_eq!(quantize(back[2].looking), [0, 0]);
    assert_eq!(quantize(back[3].aiming), [10, 300]);
    assert_eq!(quantize(back[3].facing), [10, 0]);
}

#[test]
fn interpolation_and_edits() {
    let mut c = Channel {
        name: "throttle_x".into(),
        keys: vec![
            Key { tick: 10, value: 1.0, interp: Interp::Step },
            Key { tick: 0, value: 0.0, interp: Interp::Linear },
            Key { tick: 20, value: 0.0, interp: Interp::Smooth },
            Key { tick: 20, value: 0.5, interp: Interp::Smooth },
        ],
    };
    c.normalize();
    assert_eq!(c.keys.len(), 3, "one key a tick, the later wins");
    assert_eq!(c.value_at(5.0), 0.5);
    assert_eq!(c.value_at(15.0), 1.0, "step holds");
    assert_eq!(c.value_at(99.0), 0.5);
    c.keys[1].interp = Interp::Smooth;
    assert!((c.value_at(15.0) - 0.75).abs() < 1e-6, "smoothstep midpoint");

    let mut curves = Curves { ticks: 30, channels: vec![] };
    curves.set_keys("throttle_x", c.keys.clone()).unwrap();
    curves.set_keys("flag_3", vec![Key { tick: 5, value: 1.0, interp: Interp::Linear }]).unwrap();
    assert_eq!(curves.channel("flag_3").unwrap().keys[0].interp, Interp::Step, "flags step");
    let s = curves.samples();
    assert_eq!(s.len(), 30);
    assert_eq!((s[4].flags, s[5].flags), (0, 8));
    assert!(curves.set_keys("nope", vec![]).is_err());
    assert!(curves.set_keys("throttle_x", vec![]).is_err());
    assert!(curves.set_keys("throttle_x", vec![Key { tick: 30, value: 0.0, interp: Interp::Step }]).is_err());
    curves.set_keys("flag_3", vec![]).unwrap();
    assert!(curves.channel("flag_3").is_none());
    assert_eq!(Interp::parse("Smooth"), Some(Interp::Smooth));
    assert_eq!(kind("flag_32"), None);
}

/// A take's stream with an animation-state event (type 2) and an aiming
/// speed event (type 3) put in at ticks 10 and 60, and a marked initial
/// animation state and grenade.
fn retail_like() -> Vec<u8> {
    use crate::recording::{Field, initial_fields};
    use crate::recording_edit::{Ev, Stream};
    let (bytes, _) = encode(&take(), 4).unwrap();
    let mut s = Stream::parse(H2, 4, &bytes).unwrap();
    let mut at = 0;
    for (f, len) in initial_fields(H2, 4) {
        if matches!(f, Field::AnimationState | Field::GrenadeIndex) {
            s.prologue[at..at + len].fill(0x5a);
        }
        at += len;
    }
    // Insert by absolute tick, splitting the delay it lands in.
    for (tick, kind, payload) in [(10u32, 2u8, 7u8), (60, 3, 9)] {
        let mut t = 0u32;
        let mut i = 0;
        while t + u32::from(s.events[i].delay) <= tick && s.events[i].kind != 1 {
            t += u32::from(s.events[i].delay);
            i += 1;
        }
        let gap = tick - t;
        s.events[i].delay -= gap as u16;
        s.events.insert(i, Ev { kind, delay: gap as u16, head_len: 1, payload: vec![payload] });
    }
    let bytes = s.encode();
    let d = decode_stream(H2, 4, &bytes).unwrap();
    let foreign: Vec<_> = d.events.iter().filter(|e| e.kind == 2 || e.kind == 3).map(|e| e.tick).collect();
    assert_eq!(foreign, [10, 60]);
    bytes
}

#[test]
fn an_edit_keeps_the_events_the_encoder_never_writes() {
    let bytes = retail_like();
    let keys = vec![
        Key { tick: 0, value: 0.0, interp: Interp::Linear },
        Key { tick: 20, value: 0.5, interp: Interp::Linear },
        Key { tick: 119, value: 0.0, interp: Interp::Linear },
    ];
    let (out, ticks) = rewrite(H2, 4, &bytes, "throttle_x", keys).unwrap();
    assert_eq!(ticks, 120);
    let d = decode_stream(H2, 4, &out).unwrap();
    assert_eq!(d.ticks, 120);
    let kept: Vec<_> = d.events.iter().filter(|e| e.kind == 2 || e.kind == 3).map(|e| (e.tick, e.kind, e.payload[0])).collect();
    assert_eq!(kept, [(10, 2, 7), (60, 3, 9)]);
    // The initial state's animation state and grenade survive.
    let before = decode_stream(H2, 4, &bytes).unwrap();
    for name in ["animation_state", "grenade_index"] {
        let get = |d: &crate::recording::Decoded| d.initial.fields.iter().find(|f| f.0 == name).map(|f| f.1.clone());
        assert_eq!(get(&d), get(&before), "{name}");
    }
    // The throttle is the edit's.
    let s = decode_samples(H2, 4, &out).unwrap();
    assert!((s[20].throttle[0] - 0.5).abs() < 0.011);
}

#[test]
fn an_untouched_channel_writes_the_events_it_had() {
    let bytes = retail_like();
    let keep = |stream: &[u8]| {
        decode_stream(H2, 4, stream)
            .unwrap()
            .events
            .into_iter()
            .filter(|e| e.kind != 6)
            .map(|e| (e.tick, e.kind, e.payload))
            .collect::<Vec<_>>()
    };
    let keys = vec![Key { tick: 0, value: 0.25, interp: Interp::Linear }];
    let (out, _) = rewrite(H2, 4, &bytes, "throttle_y", keys).unwrap();
    // Every event but the throttle's is the same, tick for tick and byte
    // for byte: the angle deltas, the flags, the weapon, the foreign ones.
    assert_eq!(keep(&bytes), keep(&out));
    assert_eq!(decode_samples(H2, 4, &out).unwrap()[100].throttle[1], 0.25);
}

#[test]
fn flag_bits_are_named_where_the_executable_reads_them() {
    assert_eq!(label("flag_1"), "flag_1 (jump)");
    assert_eq!(label("flag_2"), "flag_2 (flashlight)");
    assert_eq!(label("flag_21"), "flag_21 (action)");
    assert_eq!(label("flag_0"), "flag_0");
    assert_eq!(label("weapon"), "weapon");
}
