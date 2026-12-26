//! A chain worked out a piece at a time against each effect over the whole
//! of a sound, on made-up noise (no game data).
use super::*;
use crate::fx::{Band, BandShape};

const RATE: u32 = 16_000;

/// Noise that is the same every time, `sides` of it different.
fn noise(frames: usize, sides: usize) -> Vec<f32> {
    let mut seed = 5u32;
    let mut frame = [0.0; BUS];
    (0..frames)
        .flat_map(|_| {
            for s in &mut frame[..sides] {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                *s = 0.6 * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0);
            }
            if sides == 1 { [frame[0]; 2] } else { frame }
        })
        .collect()
}

/// A streaming effect over all of `buf` in one block, and what it holds back.
fn played(effect: &Effect, mut buf: Vec<f32>) -> Vec<f32> {
    let mut stream = Stream::new(std::slice::from_ref(effect), RATE, &Pool::new()).unwrap();
    let late = stream.latency() * BUS;
    buf.resize(buf.len() + late, 0.0);
    stream.process(&mut buf);
    buf.drain(..late);
    buf
}

fn scaled(buf: &[f32], k: f64) -> Vec<f32> {
    buf.iter().map(|s| (f64::from(*s) * k) as f32).collect()
}

fn limiter() -> Effect {
    Effect::Limiter {
        ceiling_dbfs: -6.0,
        release_ms: 30.0,
    }
}

fn echo() -> Effect {
    Effect::Echo {
        delay_ms: 300.0,
        feedback: 0.4,
        mix: 0.5,
    }
}

/// Less than a piece, and more than two.
const LENGTHS: [usize; 4] = [0, 1, 3_000, 2 * PIECE + 77];

#[test]
fn an_effect_that_runs_as_it_plays_is_the_same_in_pieces() {
    let effects = [
        Effect::Gain { db: -3.0 },
        limiter(),
        Effect::Eq {
            bands: vec![Band {
                shape: BandShape::Peak,
                hz: 900.0,
                gain_db: 6.0,
                q: 1.0,
            }],
        },
    ];
    for frames in LENGTHS {
        let input = noise(frames, 2);
        for effect in &effects {
            let out = run(
                std::slice::from_ref(effect),
                input.clone(),
                RATE,
                &Pool::new(),
            );
            assert!(
                out.unwrap() == played(effect, input.clone()),
                "{}, {frames} frames",
                effect.name()
            );
        }
    }
}

#[test]
fn an_effect_that_hears_it_all_first_is_the_same_in_pieces() {
    for (frames, sides) in LENGTHS.into_iter().flat_map(|n| [(n, 1), (n, 2)]) {
        let input = noise(frames, sides);
        let through = |effect| run(&[effect], input.clone(), RATE, &Pool::new()).unwrap();
        let what = format!("{frames} frames, {sides} sides");

        let peak = input.iter().fold(0f32, |m, s| m.max(s.abs()));
        let want = if peak > 0.0 {
            scaled(&input, gain_of(-3.0) / f64::from(peak))
        } else {
            input.clone()
        };
        assert!(
            through(Effect::NormalisePeak { dbfs: -3.0 }) == want,
            "{what}"
        );

        let l = if sides == 1 {
            let left: Vec<f32> = input.iter().step_by(2).copied().collect();
            audio::meter::measure_f32(&left, 1, RATE)
        } else {
            audio::meter::measure_f32(&input, 2, RATE)
        };
        for lufs in [-30.0, 0.0] {
            let want = if l.lufs > SILENCE_DB + 1.0 {
                let db = (lufs - l.lufs).min(-1.0 - l.peak_dbfs);
                scaled(&input, 10f64.powf(db / 20.0))
            } else {
                input.clone()
            };
            let effect = Effect::NormaliseLoudness {
                lufs,
                ceiling_dbfs: -1.0,
            };
            assert!(through(effect) == want, "to {lufs}, {what}");
        }

        let want: Vec<f32> = input.chunks(2).rev().flatten().copied().collect();
        assert!(through(Effect::Reverse) == want, "{what}");
    }
}

#[test]
fn a_chain_is_its_effects_one_after_another_and_a_tail() {
    let input = noise(9_000, 2);
    let chain = [limiter(), Effect::Reverse, echo(), limiter()];
    let mut want = played(&limiter(), input.clone());
    want = want.chunks(2).rev().flatten().copied().collect();
    // Only what comes after the reverse has a tail: 8 repeats of 4800.
    want.resize(want.len() + 8 * 4800 * 2, 0.0);
    want = played(&limiter(), played(&echo(), want));
    assert!(run(&chain, input, RATE, &Pool::new()).unwrap() == want);
}

#[test]
fn a_piece_is_a_little_of_the_work() {
    let mut whole = Whole::new(
        vec![Effect::NormalisePeak { dbfs: -1.0 }, limiter()],
        noise(10 * PIECE, 2),
        RATE,
        Pool::new(),
    );
    let mut pieces = 1;
    while !whole.step().unwrap() {
        pieces += 1;
    }
    // Ten to find the peak and ten to scale; the limiter in smaller ones.
    assert!(pieces >= 20 + 10 * PIECE / PLAYED, "{pieces}");
}

#[test]
fn a_chain_of_nothing_is_done_at_once() {
    let mut whole = Whole::new(Vec::new(), noise(10, 2), RATE, Pool::new());
    assert!(whole.step().unwrap());
    assert!(whole.finish() == noise(10, 2));
}
