//! How far a mouth is behind its sound, over invented speech (no game data).
use super::*;
use crate::lipsync::{self, AutoOptions, HZ};

const RATE: u32 = 12_000;

/// How loud each tick of the invented line is: words of different lengths
/// with uneven gaps.
fn spoken() -> Vec<f32> {
    let words = [(4, 5, 0.9), (12, 3, 0.4), (17, 8, 0.7), (31, 4, 1.0), (38, 9, 0.5), (52, 6, 0.8)];
    let mut loud = vec![0.0f32; 75];
    for (from, long, most) in words {
        for n in 0..long {
            let along = (n as f32 + 0.5) / long as f32;
            loud[from + n] = most * (along * std::f32::consts::PI).sin();
        }
    }
    loud
}

/// A tone as loud as `loud` says, tick by tick.
fn wave(loud: &[f32]) -> Wave {
    let per = (RATE / HZ) as usize;
    let sample = |i: usize| (loud[i / per] * 20_000.0 * (i as f32 * 0.09).sin()) as i16;
    Wave { channels: 1, rate: RATE, pcm: (0..loud.len() * per).map(sample).collect() }
}

fn drawn(loud: &[f32]) -> Vec<u8> {
    loud.iter().map(|l| (l * 255.0) as u8).collect()
}

#[test]
fn a_mouth_that_runs_behind_is_found_and_put_right() {
    let loud = spoken();
    let (sound, own) = (wave(&loud), drawn(&loud));
    for by in [-9, -4, 3, 7, 11, 14] {
        let late = earlier(&own, -by);
        assert_eq!(behind(&sound, &late), Ok(by));
        assert_eq!(behind(&sound, &earlier(&late, by)), Ok(0), "{by} put right");
    }
}

#[test]
fn a_mouth_drawn_from_its_sound_already_matches() {
    let loud = spoken();
    let sound = wave(&loud);
    let how = AutoOptions { gain: 1.0, smoothing: 0.0, phonemes: true };
    let curve = lipsync::auto(&sound, loud.len(), &how).unwrap().curve;
    assert_eq!(behind(&sound, &curve), Ok(0));
    assert_eq!(behind(&sound, &earlier(&curve, -1)), Ok(0), "a tick is not seen");
}

#[test]
fn what_cannot_be_told_says_so() {
    let loud = spoken();
    let own = drawn(&loud);
    assert!(behind(&wave(&loud), &vec![0; loud.len()]).unwrap_err().contains("never opens"));
    assert!(behind(&wave(&vec![0.0; loud.len()]), &own).is_err(), "silence");
    assert!(behind(&wave(&loud), &own[..6]).is_err(), "too short");
}

#[test]
fn a_moved_curve_is_as_long_and_shut_where_nothing_comes_in() {
    assert_eq!(earlier(&[1, 2, 3, 4], 1), [2, 3, 4, 0]);
    assert_eq!(earlier(&[1, 2, 3, 4], -2), [0, 0, 1, 2]);
    assert_eq!(earlier(&[1, 2, 3, 4], 9), [0; 4]);
}

#[test]
fn keys_that_go_over_an_end_stand_at_it() {
    let key = |tick, value| Key { tick, value };
    let keys = [key(0, 0.1), key(3, 0.2), key(8, 0.3), key(9, 0.4)];
    assert_eq!(keys_earlier(&keys, 3, 10), [key(0, 0.2), key(5, 0.3), key(6, 0.4)]);
    assert_eq!(keys_earlier(&keys, -1, 10), [key(1, 0.1), key(4, 0.2), key(9, 0.3)]);
}
