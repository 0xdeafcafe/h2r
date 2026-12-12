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

// Raw fixtures, laid out by hand from the stream's layout (`crate::recording`:
// the initial state, twelve accumulator bytes, then events): nothing below
// is built by the encoder under test.

/// Bytes of the initial state and trailer for control version `v`.
fn raw_len(v: u8) -> usize {
    72 + if v >= 2 { 4 } else { 0 } + if v >= 3 { 2 } else { 0 } + if v >= 4 { 2 } else { 0 }
}

/// Where the throttle sits in the initial state.
const THROTTLE_AT: usize = 16;

struct Init {
    flags: u32,
    slots: [u8; 2],
    throttle: [f32; 2],
    vectors: [[f32; 3]; 3],
    acc: [[i16; 2]; 3],
}

impl Default for Init {
    fn default() -> Self {
        Init {
            flags: 0,
            slots: [0xff, 0xff],
            throttle: [0.0; 2],
            vectors: [[1.0, 0.0, 0.0]; 3],
            acc: [[0; 2]; 3],
        }
    }
}

/// The initial state and trailer: animation state, aiming speed, flags,
/// weapon set, two slots, pad, throttle, three vectors, the version's extra
/// fields, then the twelve accumulator bytes.
fn raw_prologue(v: u8, i: &Init) -> Vec<u8> {
    let mut p = vec![0x11, 0x22, 0x33, 0x44, 0x55, 0x66];
    p.extend_from_slice(&i.flags.to_le_bytes());
    p.extend_from_slice(&[0x77, 0x88, i.slots[0], i.slots[1], 0x99, 0xaa]);
    for f in i.throttle {
        p.extend_from_slice(&f.to_le_bytes());
    }
    for v3 in i.vectors {
        for f in v3 {
            p.extend_from_slice(&f.to_le_bytes());
        }
    }
    if v >= 2 {
        p.extend_from_slice(&[0xb1, 0xb2, 0xb3, 0xb4]);
    }
    if v >= 3 {
        p.extend_from_slice(&[0xc1, 0xc2]);
    }
    if v >= 4 {
        p.extend_from_slice(&[0xd1, 0xd2]);
    }
    for a in i.acc {
        p.extend_from_slice(&a[0].to_le_bytes());
        p.extend_from_slice(&a[1].to_le_bytes());
    }
    assert_eq!(p.len(), raw_len(v));
    p
}

/// One event in the smallest delay form.
fn ev(kind: u8, delay: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = match delay {
        0 | 1 => vec![kind << 2 | delay as u8],
        2..=255 => vec![kind << 2 | 2, delay as u8],
        _ => vec![kind << 2 | 3, delay as u8, (delay >> 8) as u8],
    };
    out.extend_from_slice(payload);
    out
}

/// One event in the three-byte delay form whatever the delay.
fn ev_wide(kind: u8, delay: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = vec![kind << 2 | 3, delay as u8, (delay >> 8) as u8];
    out.extend_from_slice(payload);
    out
}

fn le(flags: u32) -> [u8; 4] {
    flags.to_le_bytes()
}

fn pair(a: f32, b: f32) -> Vec<u8> {
    let mut p = a.to_le_bytes().to_vec();
    p.extend_from_slice(&b.to_le_bytes());
    p
}

/// The events as `(absolute tick, type, payload)` and the bytes after the
/// end, read with the layout's own sizes.
fn read_events(bytes: &[u8], v: u8) -> (Vec<(u32, u8, Vec<u8>)>, Vec<u8>) {
    let mut at = raw_len(v);
    let mut tick = 0u32;
    let mut out = Vec::new();
    loop {
        let h = bytes[at];
        at += 1;
        let delay = match h & 3 {
            0 => 0,
            1 => 1,
            2 => {
                at += 1;
                u32::from(bytes[at - 1])
            }
            _ => {
                at += 2;
                u32::from(u16::from_le_bytes([bytes[at - 2], bytes[at - 1]]))
            }
        };
        let kind = h >> 2;
        let len = match kind {
            0 | 1 => 0,
            2 | 3 => 1,
            4 => 4,
            5 | 23 => 2,
            6 => 8,
            7..=14 => 2,
            15..=22 => 4,
            _ => panic!("type {kind}"),
        };
        tick += delay;
        out.push((tick, kind, bytes[at..at + len].to_vec()));
        at += len;
        if kind == 1 {
            return (out, bytes[at..].to_vec());
        }
    }
}

const TAIL: [u8; 3] = [0xde, 0xad, 0xbe];

/// Ten ticks: animation state (2) and flags (4) tied at tick 5, flags off
/// at 10 with the end, and bytes after the end. `swap` puts the flags
/// first.
fn tied(v: u8, swap: bool) -> Vec<u8> {
    let mut s = raw_prologue(v, &Init::default());
    if swap {
        s.extend(ev(4, 5, &le(2)));
        s.extend(ev(2, 0, &[7]));
    } else {
        s.extend(ev(2, 5, &[7]));
        s.extend(ev(4, 0, &le(2)));
    }
    s.extend(ev(4, 5, &le(0)));
    s.extend(ev(1, 0, &[]));
    s.extend_from_slice(&TAIL);
    s
}

/// Zero until the start, `value` from `tick`.
fn step_to(tick: u32, value: f32) -> Vec<Key> {
    vec![
        Key { tick: 0, value: 0.0, interp: Interp::Step },
        Key { tick, value, interp: Interp::Step },
    ]
}

#[test]
fn a_no_op_edit_gives_every_stream_back_byte_for_byte() {
    for v in 0..=4u8 {
        for swap in [false, true] {
            let s = tied(v, swap);
            let curves = Curves::decode(H2, v, &s).unwrap();
            assert_eq!(curves.ticks, 10);
            for c in &curves.channels {
                let (out, ticks) = rewrite(H2, v, &s, &c.name, c.keys.clone()).unwrap();
                assert_eq!((out, ticks), (s.clone(), 10), "v{v} {}", c.name);
            }
        }
    }
    // An encoder-made take, edited by none of its channels.
    let (bytes, _) = encode(&take(), 4).unwrap();
    for c in &Curves::decode(H2, 4, &bytes).unwrap().channels {
        assert_eq!(rewrite(H2, 4, &bytes, &c.name, c.keys.clone()).unwrap().0, bytes, "{}", c.name);
    }
}

#[test]
fn an_edit_keeps_both_orders_of_events_tied_on_a_tick() {
    for swap in [false, true] {
        let s = tied(4, swap);
        let (out, ticks) = rewrite(H2, 4, &s, "throttle_x", step_to(5, 0.5)).unwrap();
        assert_eq!(ticks, 10);
        let (events, tail) = read_events(&out, 4);
        let tie = if swap {
            [(5, 4, le(2).to_vec()), (5, 2, vec![7])]
        } else {
            [(5, 2, vec![7]), (5, 4, le(2).to_vec())]
        };
        // The tick's own events in their order, the new throttle after them.
        assert_eq!(events[..2], tie);
        assert_eq!(events[2], (5, 6, pair(0.5, 0.0)));
        // The flags change at the end tick and the end stay, with the tail.
        assert_eq!(events[3..], [(10, 4, le(0).to_vec()), (10, 1, vec![])]);
        assert_eq!(tail, TAIL);
        // The initial state is the original's.
        assert_eq!(out[..raw_len(4)], s[..raw_len(4)]);
        let back = decode_samples(H2, 4, &out).unwrap();
        assert_eq!((back[4].throttle[0], back[5].throttle[0], back[9].throttle[0]), (0.0, 0.5, 0.5));
    }
}

#[test]
fn a_flag_edit_patches_the_event_that_set_it() {
    for swap in [false, true] {
        let s = tied(4, swap);
        // The flag was on from tick 5; now it comes on at 7.
        let (out, _) = rewrite(H2, 4, &s, "flag_1", step_to(7, 1.0)).unwrap();
        let (events, tail) = read_events(&out, 4);
        let first = if swap { (5, 4, le(0).to_vec()) } else { (5, 2, vec![7]) };
        let second = if swap { (5, 2, vec![7]) } else { (5, 4, le(0).to_vec()) };
        assert_eq!(events[..2], [first, second], "the tie keeps its order, the flags word patched");
        assert_eq!(events[2], (7, 4, le(2).to_vec()));
        assert_eq!(events[3..], [(10, 4, le(0).to_vec()), (10, 1, vec![])]);
        assert_eq!(tail, TAIL);
        let back = decode_samples(H2, 4, &out).unwrap();
        assert_eq!(back.iter().map(|s| s.flags).collect::<Vec<_>>(), [0, 0, 0, 0, 0, 0, 0, 2, 2, 2]);
    }
}

#[test]
fn repeated_and_tick_zero_events_are_patched_in_place() {
    let mut s = raw_prologue(2, &Init::default());
    s.extend(ev(4, 0, &le(1)));
    s.extend(ev(4, 0, &le(4)));
    s.extend(ev(4, 3, &le(5)));
    s.extend(ev(4, 0, &le(4)));
    s.extend(ev(1, 2, &[]));
    assert_eq!(decode_samples(H2, 2, &s).unwrap().iter().map(|s| s.flags).collect::<Vec<_>>(), [4; 5]);
    // Bit 0 on from tick 2.
    let keys = vec![Key { tick: 2, value: 1.0, interp: Interp::Step }];
    let (out, ticks) = rewrite(H2, 2, &s, "flag_0", keys).unwrap();
    assert_eq!(ticks, 5);
    let (events, tail) = read_events(&out, 2);
    assert_eq!(
        events,
        [
            (0, 4, le(1).to_vec()),
            (0, 4, le(4).to_vec()),
            (2, 4, le(5).to_vec()),
            (3, 4, le(5).to_vec()),
            (3, 4, le(5).to_vec()),
            (5, 1, vec![]),
        ]
    );
    assert!(tail.is_empty());
    assert_eq!(out[..raw_len(2)], s[..raw_len(2)]);
    assert_eq!(decode_samples(H2, 2, &out).unwrap().iter().map(|s| s.flags).collect::<Vec<_>>(), [4, 4, 5, 5, 5]);
}

#[test]
fn a_take_of_no_ticks_stays_one() {
    let mut s = raw_prologue(3, &Init::default());
    s.extend(ev(1, 0, &[]));
    s.push(9);
    assert_eq!(decode_samples(H2, 3, &s).unwrap().len(), 1);
    let same = Curves::decode(H2, 3, &s).unwrap().channel("throttle_x").unwrap().keys.clone();
    assert_eq!(rewrite(H2, 3, &s, "throttle_x", same).unwrap(), (s.clone(), 0));
    // The one sample is the initial state: its throttle is patched.
    let keys = vec![Key { tick: 0, value: 0.5, interp: Interp::Linear }];
    let (out, ticks) = rewrite(H2, 3, &s, "throttle_x", keys.clone()).unwrap();
    assert_eq!(ticks, 0);
    let mut want = s.clone();
    want[THROTTLE_AT..THROTTLE_AT + 4].copy_from_slice(&0.5f32.to_le_bytes());
    assert_eq!(out, want);
    // An angle would need an event the take has no tick for: refused.
    assert!(rewrite(H2, 3, &s, "facing_yaw", keys).is_err());
}

#[test]
fn a_flag_edit_leaves_the_initial_vectors_and_slots_alone() {
    for v in 0..=4u8 {
        let init = Init {
            flags: 0x8000_0001,
            slots: [3, 0xfe],
            throttle: [0.3, -0.7],
            vectors: [[0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.6, 0.8, 0.0]],
            acc: [[10, 5], [20, -5], [-30, 0]],
        };
        let mut s = raw_prologue(v, &init);
        s.extend(ev(4, 4, &le(0x8000_0003)));
        s.extend(ev(1, 4, &[]));
        let (out, _) = rewrite(H2, v, &s, "flag_1", step_to(2, 1.0)).unwrap_or_else(|e| panic!("v{v}: {e}"));
        assert_eq!(out[..raw_len(v)], s[..raw_len(v)], "v{v}: initial state and trailer are raw");
        let (events, _) = read_events(&out, v);
        assert_eq!(events[0], (2, 4, le(0x8000_0003).to_vec()), "v{v}: the other bits are the stream's");
        assert_eq!(events[1..], [(4, 4, le(0x8000_0003).to_vec()), (8, 1, vec![])]);
        // Dropping bit 31 patches the flags and nothing else.
        let (out, _) = rewrite(H2, v, &s, "flag_31", vec![]).unwrap();
        let (events, _) = read_events(&out, v);
        assert_eq!(events[0], (4, 4, le(0x0000_0003).to_vec()), "v{v}");
        assert_eq!(out[THROTTLE_AT..raw_len(v)], s[THROTTLE_AT..raw_len(v)], "v{v}: throttle, vectors, trailer");
        assert_eq!(out[..6], s[..6], "v{v}: animation state and aiming speed");
    }
}

#[test]
fn a_throttle_edit_keeps_the_other_axis_raw() {
    let mut s = raw_prologue(1, &Init::default());
    s.extend(ev(6, 3, &pair(0.25, 2.5)));
    s.extend(ev(1, 3, &[]));
    let keys = vec![Key { tick: 0, value: 0.75, interp: Interp::Linear }];
    let (out, _) = rewrite(H2, 1, &s, "throttle_x", keys).unwrap();
    let (events, _) = read_events(&out, 1);
    assert_eq!(events[0], (3, 6, pair(0.75, 2.5)), "y stays 2.5 though a sample reads 1");
    let mut want = s[..raw_len(1)].to_vec();
    want[THROTTLE_AT..THROTTLE_AT + 4].copy_from_slice(&0.75f32.to_le_bytes());
    assert_eq!(out[..raw_len(1)], want[..]);
}

#[test]
fn an_angle_edit_adds_deltas_and_keeps_the_events() {
    let mut s = raw_prologue(4, &Init::default());
    s.extend(ev(8, 2, &[10, 4])); // facing: +10 yaw, +4 pitch
    s.extend(ev(13, 2, &[3, 0])); // aiming and looking: +3 yaw
    s.extend(ev(1, 2, &[]));
    let flat = vec![
        Key { tick: 0, value: 0.0, interp: Interp::Linear },
        Key { tick: 5, value: 0.0, interp: Interp::Linear },
    ];
    let (out, ticks) = rewrite(H2, 4, &s, "facing_yaw", flat).unwrap();
    assert_eq!(ticks, 6);
    let (events, _) = read_events(&out, 4);
    assert_eq!(
        events,
        [(2, 8, vec![10, 4]), (2, 8, vec![0xf6, 0]), (4, 13, vec![3, 0]), (6, 1, vec![])],
        "the stream's events stay; one delta puts the yaw back"
    );
    let back = decode_samples(H2, 4, &out).unwrap();
    let q = |f: fn(&Sample) -> [f32; 3]| back.iter().map(|s| quantize(f(s))).collect::<Vec<_>>();
    assert_eq!(q(|s| s.facing), [[0, 0], [0, 0], [0, 4], [0, 4], [0, 4], [0, 4]]);
    assert_eq!(q(|s| s.aiming), [[0, 0], [0, 0], [0, 0], [0, 0], [3, 0], [3, 0]]);
    assert_eq!(q(|s| s.looking), q(|s| s.aiming));
}

#[test]
fn a_copied_vector_is_split_only_where_the_edit_needs() {
    // One event moves facing and aiming together (the handler copies).
    let mut s = raw_prologue(1, &Init::default());
    s.extend(ev(10, 1, &[6, 0])); // masks 0b011
    s.extend(ev(1, 3, &[]));
    let keys = vec![
        Key { tick: 0, value: 0.0, interp: Interp::Linear },
        Key { tick: 3, value: 0.0, interp: Interp::Linear },
    ];
    let (out, _) = rewrite(H2, 1, &s, "aiming_yaw", keys).unwrap();
    let back = decode_samples(H2, 1, &out).unwrap();
    let yaw = |f: fn(&Sample) -> [f32; 3]| back.iter().map(|s| quantize(f(s))[0]).collect::<Vec<_>>();
    assert_eq!(yaw(|s| s.facing), [0, 6, 6, 6], "the untouched vector keeps its turn");
    assert_eq!(yaw(|s| s.aiming), [0; 4]);
}

#[test]
fn a_compact_long_stream_is_refused_before_any_sample_is_made() {
    let mut s = raw_prologue(1, &Init::default());
    for _ in 0..4096 {
        s.extend(ev_wide(0, 65535, &[]));
    }
    s.extend(ev(1, 0, &[]));
    assert!(s.len() < 20_000);
    let e = decode_samples(H2, 1, &s).unwrap_err();
    assert!(e.contains("268431360"), "{e}");
    assert!(Curves::decode(H2, 1, &s).is_err());
    assert!(rewrite(H2, 1, &s, "throttle_x", step_to(0, 0.5)).is_err());
}

#[test]
fn another_games_stream_is_refused_not_read_as_halo_2() {
    // Halo 1's control flags are two bytes: a flags change before the end.
    let mut s = vec![0u8; crate::recording::prologue_len(Game::Halo1, 1)];
    s.extend(ev(4, 1, &[1, 0]));
    s.extend(ev(1, 1, &[]));
    assert!(decode_samples(Game::Halo1, 1, &s).is_err());
    assert!(Curves::decode(Game::Halo1, 1, &s).is_err());
    assert!(rewrite(Game::Halo1, 1, &s, "flag_0", step_to(1, 1.0)).is_err());
    assert!(decode_samples(H2, 5, &s).is_err(), "no such control version");
}
