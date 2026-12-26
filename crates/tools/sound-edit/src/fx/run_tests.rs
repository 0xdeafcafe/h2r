//! Each effect over made-up tones and noise (no game data).
use std::f64::consts::TAU;

use super::presets::Voice;
use super::run::{Stream, tail};
use super::whole::run;
use super::*;
use crate::{Pool, Project, Wave};

const RATE: u32 = 48_000;

/// A sine on both sides, `frames` long.
fn sine(hz: f64, amp: f64, frames: usize) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| [(amp * (TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32; 2])
        .collect()
}

/// Noise that is the same every time, different on each side.
fn noise(amp: f32, frames: usize, mut seed: u32) -> Vec<f32> {
    (0..frames * 2)
        .map(|_| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            amp * (f64::from(seed) / f64::from(u32::MAX) * 2.0 - 1.0) as f32
        })
        .collect()
}

fn rms(buf: &[f32]) -> f64 {
    (buf.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / buf.len() as f64).sqrt()
}

fn peak(buf: &[f32]) -> f32 {
    buf.iter().fold(0.0, |m, s| m.max(s.abs()))
}

fn db(a: f64, b: f64) -> f64 {
    20.0 * (a / b).log10()
}

/// The pitch of the left side, by its rises through zero.
fn hz(buf: &[f32]) -> f64 {
    let left: Vec<f32> = buf.iter().step_by(2).copied().collect();
    let rises: Vec<usize> = (1..left.len())
        .filter(|&i| left[i - 1] <= 0.0 && left[i] > 0.0)
        .collect();
    let (first, last) = (rises[0], rises[rises.len() - 1]);
    (rises.len() - 1) as f64 * f64::from(RATE) / (last - first) as f64
}

fn through(effect: Effect, input: &[f32]) -> Vec<f32> {
    effect.check().unwrap();
    run(&[effect], input.to_vec(), RATE, &Pool::new()).unwrap()
}

/// The meter's levels of a sound that is the same on both sides.
fn levels(buf: &[f32]) -> audio::meter::Levels {
    let left: Vec<f32> = buf.iter().step_by(2).copied().collect();
    audio::meter::measure_f32(&left, 1, RATE)
}

/// The middle half: what is steady.
fn middle(buf: &[f32]) -> &[f32] {
    let quarter = buf.len() / 8 * 2;
    &buf[quarter..quarter * 3]
}

/// A pool holding `noise` as the source "room", and the effect that learns
/// from it.
fn denoiser(room: &[f32]) -> (Pool, Effect) {
    let mut project = Project::new(RATE);
    let mut pool = Pool::new();
    let wave = Wave {
        channels: 2,
        rate: RATE,
        pcm: room.iter().map(|s| (s * 32768.0) as i16).collect(),
    };
    pool.add(&mut project, "room", "room.wav", &wave, &[])
        .unwrap();
    let effect = Effect::NoiseRemoval {
        sample: SourceRange {
            source: "room".into(),
            from: 0,
            len: room.len() as u64 / 2,
        },
        reduce_db: 24.0,
        sensitivity_db: 6.0,
        smooth_bins: 2,
    };
    (pool, effect)
}

#[test]
fn an_effect_sounds_the_same_whatever_the_blocks() {
    let input = noise(0.8, 12_000, 1);
    let (pool, denoise) = denoiser(&noise(0.1, 8_000, 2));
    let effects = [
        Effect::Gain { db: -4.0 },
        Effect::Eq {
            bands: vec![Band {
                shape: BandShape::HighShelf,
                hz: 4000.0,
                gain_db: 5.0,
                q: 0.7,
            }],
        },
        Effect::HighPass {
            hz: 200.0,
            slope: 36,
        },
        Effect::LowPass {
            hz: 6000.0,
            slope: 48,
        },
        Effect::Compressor {
            threshold_db: -20.0,
            ratio: 3.0,
            attack_ms: 2.0,
            release_ms: 50.0,
            knee_db: 6.0,
            makeup_db: 3.0,
        },
        Effect::Limiter {
            ceiling_dbfs: -6.0,
            release_ms: 30.0,
        },
        Effect::Echo {
            delay_ms: 7.0,
            feedback: 0.5,
            mix: 0.5,
        },
        Effect::Reverb {
            decay_s: 0.5,
            pre_delay_ms: 5.0,
            damping: 0.5,
            mix: 0.3,
        },
        Effect::Drive { db: 12.0, mix: 0.7 },
        denoise,
    ];
    for effect in effects {
        let one = std::slice::from_ref(&effect);
        let mut whole = input.clone();
        Stream::new(one, RATE, &pool).unwrap().process(&mut whole);
        let mut parts = input.clone();
        let mut stream = Stream::new(one, RATE, &pool).unwrap();
        for block in parts.chunks_mut(2 * 37) {
            stream.process(block);
        }
        assert!(whole == parts, "{}", effect.name());
        assert!(whole != input, "{} does nothing", effect.name());
    }
}

#[test]
fn normalising_a_peak_puts_it_there() {
    let out = through(
        Effect::NormalisePeak { dbfs: -6.0 },
        &sine(440.0, 0.1, 4800),
    );
    assert!((f64::from(peak(&out)) - 10f64.powf(-0.3)).abs() < 1e-6);
    // Silence has no peak to put anywhere.
    assert_eq!(
        through(Effect::NormalisePeak { dbfs: 0.0 }, &[0.0; 8]),
        [0.0; 8]
    );
}

#[test]
fn normalising_loudness_reaches_the_target_or_the_ceiling() {
    let input = sine(1000.0, 0.05, 48_000);
    let to = |lufs| {
        through(
            Effect::NormaliseLoudness {
                lufs,
                ceiling_dbfs: -1.0,
            },
            &input,
        )
    };
    assert!((levels(&to(-20.0)).lufs + 20.0).abs() < 0.05);
    let loud = levels(&to(0.0));
    assert!((loud.peak_dbfs + 1.0).abs() < 0.01, "{loud:?}");
}

#[test]
fn normalising_agrees_with_the_edit_of_a_mono_sound() {
    let pcm: Vec<i16> = sine(1000.0, 0.1, 48_000)
        .iter()
        .step_by(2)
        .map(|s| (s * 32768.0) as i16)
        .collect();
    let wave = Wave {
        channels: 1,
        rate: RATE,
        pcm,
    };
    let edited = crate::apply(
        &wave,
        &crate::Edit::Normalise {
            lufs: -18.0,
            ceiling_dbfs: -1.0,
        },
    )
    .unwrap();
    let both: Vec<f32> = wave
        .pcm
        .iter()
        .flat_map(|&s| [f32::from(s) / 32768.0; 2])
        .collect();
    let out = through(
        Effect::NormaliseLoudness {
            lufs: -18.0,
            ceiling_dbfs: -1.0,
        },
        &both,
    );
    for (a, b) in edited.pcm.iter().zip(out.iter().step_by(2)) {
        assert!((f32::from(*a) - b * 32768.0).abs() <= 1.0);
    }
}

#[test]
fn passes_keep_one_side_of_their_corner_and_cut_the_other() {
    let level = |effect: Effect, tone: f64| {
        let input = sine(tone, 0.5, 24_000);
        db(rms(middle(&through(effect, &input))), rms(middle(&input)))
    };
    let high = || Effect::HighPass {
        hz: 1000.0,
        slope: 24,
    };
    let low = || Effect::LowPass {
        hz: 1000.0,
        slope: 24,
    };
    // An octave past the corner, about the slope; at it, 3 dB.
    assert!((level(high(), 500.0) + 24.0).abs() < 1.0);
    assert!((level(low(), 2000.0) + 24.0).abs() < 1.0);
    for effect in [high(), low()] {
        assert!((level(effect, 1000.0) + 3.0).abs() < 0.1);
    }
    assert!(level(high(), 8000.0).abs() < 0.1 && level(low(), 100.0).abs() < 0.1);
}

#[test]
fn an_equaliser_band_lifts_its_own_part() {
    let level = |shape, tone: f64| {
        let input = sine(tone, 0.1, 24_000);
        let bands = vec![Band {
            shape,
            hz: 1000.0,
            gain_db: 6.0,
            q: flat_q(),
        }];
        db(
            rms(middle(&through(Effect::Eq { bands }, &input))),
            rms(middle(&input)),
        )
    };
    assert!((level(BandShape::Peak, 1000.0) - 6.0).abs() < 0.05);
    assert!(level(BandShape::Peak, 40.0).abs() < 0.1);
    assert!((level(BandShape::LowShelf, 40.0) - 6.0).abs() < 0.1);
    assert!(level(BandShape::LowShelf, 15_000.0).abs() < 0.1);
    assert!((level(BandShape::HighShelf, 15_000.0) - 6.0).abs() < 0.1);
    assert!(level(BandShape::HighShelf, 40.0).abs() < 0.1);
}

#[test]
fn a_compressor_turns_down_what_is_over_by_its_ratio() {
    let square = |amp: f32| -> Vec<f32> {
        (0..48_000)
            .flat_map(|i| [if i / 50 % 2 == 0 { amp } else { -amp }; 2])
            .collect()
    };
    let effect = |knee_db| Effect::Compressor {
        threshold_db: -26.0,
        ratio: 4.0,
        attack_ms: 5.0,
        release_ms: 50.0,
        knee_db,
        makeup_db: 0.0,
    };
    // -6 dB is 20 over: 5 of them are left.
    let amp = 10f32.powf(-6.0 / 20.0);
    let out = through(effect(0.0), &square(amp));
    assert!((db(f64::from(out[out.len() - 1].abs()), 1.0) + 21.0).abs() < 0.01);
    // Well under it nothing changes, with a knee or without.
    let quiet = square(0.01);
    assert_eq!(through(effect(6.0), &quiet), quiet);
    assert_eq!(through(effect(0.0), &quiet), quiet);
}

#[test]
fn nothing_gets_over_a_limiter_and_quiet_sound_goes_through_in_place() {
    let limiter = || Effect::Limiter {
        ceiling_dbfs: -3.0,
        release_ms: 20.0,
    };
    let top = 10f32.powf(-3.0 / 20.0);
    let out = through(limiter(), &noise(4.0, 20_000, 3));
    assert_eq!(out.len(), 40_000);
    assert!(peak(&out) <= top + 1e-6 && peak(&out) > top * 0.7);
    let quiet = noise(0.5, 20_000, 4);
    let out = through(limiter(), &quiet);
    assert!(out.iter().zip(&quiet).all(|(a, b)| (a - b).abs() < 1e-6));
}

#[test]
fn an_echo_repeats_and_rings_on_after_the_sound() {
    let mut click = vec![0.0; 2 * 480];
    click[0] = 1.0;
    let effect = Effect::Echo {
        delay_ms: 20.0,
        feedback: 0.5,
        mix: 0.8,
    };
    let ring = tail(std::slice::from_ref(&effect), RATE);
    let out = through(effect, &click);
    // 20 ms is 960 frames; 10 halvings are 60 dB.
    assert_eq!((ring, out.len()), (9600, 2 * (480 + 9600)));
    assert_eq!(
        [out[0], out[2 * 960], out[2 * 1920], out[2 * 960 + 1]],
        [1.0, 0.8, 0.4, 0.0]
    );
}

#[test]
fn a_reverb_dies_away() {
    let mut click = vec![0.0; 2 * 480];
    click[..2].fill(1.0);
    let effect = Effect::Reverb {
        decay_s: 0.4,
        pre_delay_ms: 0.0,
        damping: 0.5,
        mix: 1.0,
    };
    let out = through(effect, &click);
    let level = |ms: usize| rms(&out[ms * 96..(ms + 50) * 96]);
    assert!(level(100) > 1e-5, "{}", level(100));
    assert!(db(level(300), level(100)) < -20.0);
}

#[test]
fn speed_changes_the_length_and_not_the_pitch() {
    let input = sine(220.0, 0.5, 48_000);
    for factor in [0.5, 0.8, 1.25, 2.0] {
        let out = through(Effect::Speed { factor }, &input);
        assert_eq!(out.len() as u64, 2 * stretched(48_000, factor));
        assert!(
            (hz(middle(&out)) - 220.0).abs() < 2.0,
            "{factor}: {}",
            hz(middle(&out))
        );
        assert!(
            db(rms(middle(&out)), rms(middle(&input))).abs() < 0.5,
            "{factor}"
        );
    }
    assert_eq!(through(Effect::Speed { factor: 1.0 }, &input), input);
}

#[test]
fn pitch_changes_the_pitch_and_not_the_length() {
    let input = sine(220.0, 0.5, 48_000);
    for (semitones, want) in [(12.0, 440.0), (-12.0, 110.0), (7.0, 329.63)] {
        let out = through(Effect::Pitch { semitones }, &input);
        assert_eq!(out.len(), input.len());
        assert!(
            (hz(middle(&out)) - want).abs() < want * 0.01,
            "{semitones}: {}",
            hz(middle(&out))
        );
    }
}

#[test]
fn reverse_turns_frames_round_and_keeps_the_sides() {
    let out = through(Effect::Reverse, &[1.0, -1.0, 2.0, -2.0, 3.0, -3.0]);
    assert_eq!(out, [3.0, -3.0, 2.0, -2.0, 1.0, -1.0]);
}

#[test]
fn a_tail_does_not_go_round_with_a_reverse() {
    let echo = Effect::Echo {
        delay_ms: 20.0,
        feedback: 0.0,
        mix: 1.0,
    };
    let mut click = vec![0.0; 2 * 2000];
    click[..2].fill(1.0);
    let pool = Pool::new();
    let out = run(&[echo.clone(), Effect::Reverse], click.clone(), RATE, &pool).unwrap();
    assert_eq!(out.len(), click.len());
    assert_eq!((out[2 * 1999], out[2 * 1039]), (1.0, 1.0));
    let out = run(&[Effect::Reverse, echo], click.clone(), RATE, &pool).unwrap();
    assert_eq!(out.len(), 2 * (2000 + 960));
    assert_eq!((out[2 * 1999], out[2 * 2959]), (1.0, 1.0));
}

#[test]
fn noise_learned_from_a_sample_is_turned_down_and_a_tone_is_not() {
    let (pool, effect) = denoiser(&noise(0.02, 48_000, 5));
    // The same kind of noise, but not the same noise.
    let hiss = noise(0.02, 48_000, 6);
    let out = run(std::slice::from_ref(&effect), hiss.clone(), RATE, &pool).unwrap();
    assert_eq!(out.len(), hiss.len());
    let cut = db(rms(middle(&out)), rms(middle(&hiss)));
    assert!(cut < -18.0, "{cut}");

    let tone = sine(1000.0, 0.3, 48_000);
    let both: Vec<f32> = tone.iter().zip(&hiss).map(|(a, b)| a + b).collect();
    let out = run(&[effect], both, RATE, &pool).unwrap();
    // What is left beside the tone, in its place, is less than the hiss was.
    let rest: Vec<f32> = out.iter().zip(&tone).map(|(a, b)| a - b).collect();
    assert!(db(rms(middle(&rest)), rms(middle(&hiss))) < -6.0);
}

#[test]
fn a_noise_sample_too_short_to_learn_from_is_refused_by_name() {
    let (pool, effect) = denoiser(&noise(0.02, 2047, 7));
    let e = run(std::slice::from_ref(&effect), vec![0.0; 100], RATE, &pool).unwrap_err();
    assert!(
        e.starts_with("noise_removal: the noise sample is 2047 frames"),
        "{e}"
    );
    let e = run(&[effect], vec![0.0; 100], RATE, &Pool::new()).unwrap_err();
    assert!(e.contains("room is not loaded"), "{e}");
}

#[test]
fn an_effect_that_is_off_is_not_heard() {
    let mut chain = Chain::from(vec![Effect::Gain { db: 6.0 }, Effect::Reverse]);
    chain.slots.iter_mut().for_each(|s| s.on = false);
    let input = noise(0.5, 100, 8);
    assert_eq!(
        chain.render(input.clone(), RATE, &Pool::new()).unwrap(),
        input
    );
}

#[test]
fn a_voice_preset_narrows_the_sound_and_does_not_clip() {
    let input = noise(0.9, 48_000, 9);
    for voice in Voice::ALL {
        let chain = voice.chain();
        chain.check().unwrap();
        let out = chain.render(input.clone(), RATE, &Pool::new()).unwrap();
        assert!(
            peak(&out) <= 10f32.powf(-1.0 / 20.0) + 1e-6,
            "{}",
            voice.name()
        );
        let level = |tone: f64| {
            let out = chain
                .render(sine(tone, 0.2, 24_000), RATE, &Pool::new())
                .unwrap();
            rms(middle(&out[..48_000]))
        };
        assert!(db(level(50.0), level(1000.0)) < -15.0, "{}", voice.name());
        assert!(
            db(level(15_000.0), level(1000.0)) < -12.0,
            "{}",
            voice.name()
        );
    }
}
