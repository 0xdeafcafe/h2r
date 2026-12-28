//! Mouth curves over invented curves and clips (no game data).
use super::*;

/// Deterministic bytes from a linear congruential generator.
fn lcg(seed: u32) -> impl FnMut() -> u32 {
    let mut s = seed;
    move || {
        s = s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        s >> 8
    }
}

fn random_curve(len: usize) -> Vec<u8> {
    let mut next = lcg(7);
    (0..len).map(|_| (next() & 0xff) as u8).collect()
}

/// A mouthful: closed, a rise, a hold, a fall, and some chatter.
fn speech_curve() -> Vec<u8> {
    let mut c = vec![0u8; 5];
    c.extend((0..10).map(|i| (i * 20) as u8));
    c.extend([200; 6]);
    c.extend((0..8).rev().map(|i| (i * 25) as u8));
    c.extend([40, 90, 30, 120, 60, 0, 0]);
    c
}

#[test]
fn keys_at_zero_tolerance_redraw_the_curve_exactly() {
    for c in [
        speech_curve(),
        random_curve(300),
        vec![128; 40],
        vec![9],
        vec![0, 255],
    ] {
        let keys = keys_from_curve(&c, 0.0);
        assert_eq!(curve_from_keys(&keys, c.len()).unwrap(), c);
        assert_eq!(keys.first().map(|k| k.tick), Some(0));
        assert_eq!(keys.last().map(|k| k.tick), Some(c.len() - 1));
    }
    assert!(keys_from_curve(&[], 0.0).is_empty());
}

#[test]
fn a_straight_line_is_two_keys() {
    let ramp: Vec<u8> = (0..100).map(|i| (i * 2) as u8).collect();
    let keys = keys_from_curve(&ramp, 0.0);
    assert_eq!(keys.iter().map(|k| k.tick).collect::<Vec<_>>(), vec![0, 99]);
    assert_eq!(keys_from_curve(&[128; 40], 0.0).len(), 2);
    assert_eq!(
        keys_from_curve(&[3], 0.0),
        vec![Key {
            tick: 0,
            value: 3.0 / 255.0
        }]
    );
}

#[test]
fn more_tolerance_keeps_fewer_keys_and_stays_within_it() {
    let c = random_curve(300);
    let mut last = usize::MAX;
    for tol in [0.0f32, 0.01, 0.05, 0.1, 0.3, 0.6, 1.0] {
        let keys = keys_from_curve(&c, tol);
        assert!(keys.len() <= last, "{tol}: {} after {last}", keys.len());
        last = keys.len();
        let redrawn = curve_from_keys(&keys, c.len()).unwrap();
        for (a, b) in c.iter().zip(&redrawn) {
            let off = (f32::from(*a) - f32::from(*b)).abs() / 255.0;
            assert!(off <= tol + 1.0 / 255.0, "{tol}: {a} redrawn as {b}");
        }
    }
    assert_eq!(last, 2);
}

#[test]
fn curves_hold_the_end_keys_and_interpolate_between() {
    let keys = [
        Key {
            tick: 2,
            value: 0.0,
        },
        Key {
            tick: 6,
            value: 1.0,
        },
    ];
    assert_eq!(
        curve_from_keys(&keys, 9).unwrap(),
        vec![0, 0, 0, 64, 128, 191, 255, 255, 255]
    );
    assert_eq!(
        curve_from_keys(
            &[Key {
                tick: 0,
                value: 0.5
            }],
            3
        )
        .unwrap(),
        vec![128; 3]
    );
}

#[test]
fn smooth_joins_ease_in_and_out_between_the_same_key_values() {
    let keys = [Key { tick: 2, value: 0.0 }, Key { tick: 6, value: 1.0 }];
    assert_eq!(
        draw_keys(&keys, 9, Between::Smooth).unwrap(),
        vec![0, 0, 0, 40, 128, 215, 255, 255, 255]
    );
}

#[test]
fn bad_keys_are_refused() {
    let k = |tick, value| Key { tick, value };
    assert!(curve_from_keys(&[], 10).is_err());
    assert!(curve_from_keys(&[k(10, 0.5)], 10).is_err());
    assert!(curve_from_keys(&[k(3, 0.5), k(3, 0.6)], 10).is_err());
    assert!(curve_from_keys(&[k(4, 0.5), k(3, 0.6)], 10).is_err());
    assert!(curve_from_keys(&[k(0, 1.5)], 10).is_err());
    assert!(curve_from_keys(&[k(0, -0.1)], 10).is_err());
    assert!(curve_from_keys(&[k(0, f32::NAN)], 10).is_err());
    assert!(curve_from_keys(&[k(0, f32::INFINITY)], 10).is_err());
}

#[test]
fn key_edits_keep_order_and_refuse_bad_moves() {
    let k = |tick, value| Key { tick, value };
    let mut keys = vec![k(0, 0.0), k(10, 1.0)];
    assert_eq!(add_key(&mut keys, k(5, 0.5)), Ok(1));
    assert_eq!(add_key(&mut keys, k(20, 0.2)), Ok(3));
    // The same tick replaces.
    assert_eq!(add_key(&mut keys, k(5, 0.7)), Ok(1));
    assert_eq!(keys, vec![k(0, 0.0), k(5, 0.7), k(10, 1.0), k(20, 0.2)]);
    assert!(add_key(&mut keys, k(7, 2.0)).is_err());
    assert_eq!(keys.len(), 4);

    assert_eq!(move_key(&mut keys, 1, 9, 0.3), Ok(1));
    assert_eq!(keys[1], k(9, 0.3));
    assert!(move_key(&mut keys, 1, 10, 0.3).is_err());
    assert!(move_key(&mut keys, 1, 0, 0.3).is_err());
    assert!(move_key(&mut keys, 1, 4, f32::NAN).is_err());
    assert!(move_key(&mut keys, 9, 4, 0.3).is_err());
    // The ends move freely outward.
    assert_eq!(move_key(&mut keys, 3, 99, 0.0), Ok(3));
    assert_eq!(keys[1], k(9, 0.3));

    assert_eq!(remove_key(&mut keys, 1), Ok(k(9, 0.3)));
    assert!(remove_key(&mut keys, 3).is_err());
    assert_eq!(remove_key(&mut keys, 0), Ok(k(0, 0.0)));
    assert_eq!(remove_key(&mut keys, 0), Ok(k(10, 1.0)));
    assert_eq!(
        remove_key(&mut keys, 0),
        Err("a curve keeps at least one key".to_string())
    );
    assert_eq!(keys, vec![k(99, 0.0)]);
}

#[test]
fn shapes_follow_the_thresholds() {
    let cases = [
        (0.0, Shape::Closed),
        (0.079, Shape::Closed),
        (0.08, Shape::Narrow),
        (0.329, Shape::Narrow),
        (0.33, Shape::Mid),
        (0.659, Shape::Mid),
        (0.66, Shape::Open),
        (1.0, Shape::Open),
        (f32::NAN, Shape::Closed),
    ];
    for (v, s) in cases {
        assert_eq!(shape_of(v), s, "{v}");
    }
    assert_eq!(
        [Shape::Closed, Shape::Narrow, Shape::Mid, Shape::Open].map(Shape::name),
        ["closed", "narrow", "mid", "open"]
    );
    assert_eq!(
        [
            Class::Silence,
            Class::Vowel,
            Class::Fricative,
            Class::Closure
        ]
        .map(Class::name),
        ["silence", "vowel", "fricative", "closure"]
    );
}

const RATE: u32 = 22050;
/// Frames per mouth tick at 22050 Hz.
const TICK: usize = 735;

/// Silence of `ticks` ticks at 22050 Hz, mono.
fn quiet(ticks: usize) -> Vec<i16> {
    vec![0; ticks * TICK]
}

fn put_sine(pcm: &mut [i16], from_tick: usize, to_tick: usize, amp: f64) {
    for f in from_tick * TICK..to_tick * TICK {
        pcm[f] = (amp * (std::f64::consts::TAU * 220.0 * f as f64 / f64::from(RATE)).sin()).round()
            as i16;
    }
}

fn opts(smoothing: f32) -> AutoOptions {
    AutoOptions {
        gain: 1.0,
        smoothing,
        phonemes: true,
    }
}

#[test]
fn a_sine_burst_opens_the_mouth_and_silence_keeps_it_shut() {
    let mut pcm = quiet(60);
    put_sine(&mut pcm, 15, 36, 16000.0);
    let a = auto(
        &Wave {
            channels: 1,
            rate: RATE,
            pcm,
        },
        60,
        &opts(0.3),
    )
    .unwrap();
    assert_eq!(a.method, "phonemes");
    assert_eq!((a.curve.len(), a.classes.len()), (60, 60));
    assert!(a.curve[..15].iter().all(|&v| v == 0), "{:?}", a.curve);
    assert!(a.curve[18..36].iter().all(|&v| v > 128), "{:?}", a.curve);
    assert!(
        a.classes[15..36].iter().all(|&c| c == Class::Vowel),
        "{:?}",
        a.classes
    );
    assert!(a.curve[48..].iter().all(|&v| v == 0), "{:?}", a.curve);
}

#[test]
fn the_tick_before_a_voiced_onset_is_a_closure() {
    let mut pcm = quiet(40);
    put_sine(&mut pcm, 15, 30, 16000.0);
    let a = auto(
        &Wave {
            channels: 1,
            rate: RATE,
            pcm,
        },
        40,
        &opts(0.0),
    )
    .unwrap();
    let first = a.classes.iter().position(|&c| c != Class::Silence).unwrap();
    assert_eq!(
        (first, a.classes[first], a.classes[first + 1]),
        (14, Class::Closure, Class::Vowel)
    );
    assert_eq!(a.curve[14], 0);
    // The silence after the burst is followed by nothing voiced: no closure.
    assert!(
        a.classes[30..].iter().all(|&c| c == Class::Silence),
        "{:?}",
        a.classes
    );
}

#[test]
fn noise_is_a_fricative_and_opens_less_than_a_vowel() {
    let mut pcm = quiet(90);
    let amp = 16000.0;
    put_sine(&mut pcm, 15, 30, amp);
    // Uniform noise of the sine's RMS: amp / sqrt 2 = b / sqrt 3.
    let b = amp * (1.5f64).sqrt();
    let mut next = lcg(42);
    for f in 45 * TICK..60 * TICK {
        let u = f64::from(next()) / f64::from(1u32 << 24) * 2.0 - 1.0;
        pcm[f] = (u * b).round() as i16;
    }
    let a = auto(
        &Wave {
            channels: 1,
            rate: RATE,
            pcm,
        },
        90,
        &opts(0.0),
    )
    .unwrap();
    assert!(
        a.classes[45..60].iter().all(|&c| c == Class::Fricative),
        "{:?}",
        a.classes
    );
    assert!(
        a.classes[15..30].iter().all(|&c| c == Class::Vowel),
        "{:?}",
        a.classes
    );
    let noise = a.curve[45..60].iter().max().unwrap();
    let sine = a.curve[15..30].iter().min().unwrap();
    assert!(noise < sine, "noise {noise} sine {sine}");
    assert!(*noise > 0);
}

#[test]
fn the_energy_method_is_the_documented_formula() {
    // 3000 Hz: 100 frames a tick. Five ticks at half scale, five at a
    // quarter, then two ticks past the end of the audio.
    let mut pcm = vec![16384i16; 500];
    pcm.extend([8192i16; 500]);
    let o = AutoOptions {
        gain: 1.5,
        smoothing: 0.5,
        phonemes: false,
    };
    let a = auto(
        &Wave {
            channels: 1,
            rate: 3000,
            pcm,
        },
        12,
        &o,
    )
    .unwrap();
    assert_eq!(a.method, "energy");
    let mut prev = 0.0f64;
    let mut curve = Vec::new();
    let mut classes = Vec::new();
    for t in 0..12 {
        let rms = if t < 5 {
            0.5
        } else if t < 10 {
            0.25
        } else {
            0.0
        };
        let v = (rms / 0.5 * 1.5f64).min(1.0);
        prev = 0.5 * prev + 0.5 * v;
        curve.push((prev * 255.0).round() as u8);
        classes.push(if prev > 0.05 {
            Class::Vowel
        } else {
            Class::Silence
        });
    }
    assert_eq!(a.curve, curve);
    assert_eq!(a.classes, classes);
}

#[test]
fn phonemes_need_8000_hz() {
    let pcm: Vec<i16> = (0..8000)
        .map(|i| if i % 8 < 4 { 8000 } else { -8000 })
        .collect();
    let a = auto(
        &Wave {
            channels: 1,
            rate: 4000,
            pcm,
        },
        60,
        &opts(0.0),
    )
    .unwrap();
    assert_eq!(a.method, "energy");
}

#[test]
fn a_silent_clip_is_closed_throughout() {
    let a = auto(
        &Wave {
            channels: 2,
            rate: RATE,
            pcm: vec![0; 2 * RATE as usize],
        },
        30,
        &opts(0.5),
    )
    .unwrap();
    assert_eq!(
        a,
        Auto {
            curve: vec![0; 30],
            classes: vec![Class::Silence; 30],
            method: "phonemes"
        }
    );
}

#[test]
fn bad_options_are_refused() {
    let w = Wave {
        channels: 1,
        rate: RATE,
        pcm: quiet(2),
    };
    assert!(auto(&w, 0, &opts(0.0)).is_err());
    assert!(
        auto(
            &w,
            2,
            &AutoOptions {
                gain: 4.5,
                ..opts(0.0)
            }
        )
        .is_err()
    );
    assert!(
        auto(
            &w,
            2,
            &AutoOptions {
                gain: f32::NAN,
                ..opts(0.0)
            }
        )
        .is_err()
    );
    assert!(auto(&w, 2, &opts(0.96)).is_err());
    assert!(auto(&w, 2, &opts(-0.1)).is_err());
    assert!(
        auto(
            &w,
            2,
            &AutoOptions {
                gain: 4.0,
                ..opts(0.95)
            }
        )
        .is_ok()
    );
}
