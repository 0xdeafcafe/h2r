//! The meter in parts against the meter in one go, over made-up noise (no
//! game data).
use super::super::{ABSOLUTE_GATE, RELATIVE_GATE, lufs_of, measure, measure_f32};
use super::*;

/// Noise that is the same every time, louder and quieter by turns, with some
/// of it past full scale.
fn noise(samples: usize, mut seed: u32) -> Vec<f32> {
    (0..samples)
        .map(|i| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            let loud = [1.1, 0.3, 0.002, 0.0][i / 9000 % 4];
            loud * (seed as f32 / u32::MAX as f32 * 2.0 - 1.0)
        })
        .collect()
}

fn bits(l: &Levels) -> ([u64; 4], [usize; 3], [u64; 3]) {
    let levels = [l.peak_dbfs, l.rms_dbfs, l.lufs, l.max_momentary_lufs];
    let rest = [l.duration_ms, u64::from(l.rate), u64::from(l.channels)];
    (
        levels.map(f64::to_bits),
        [l.frames, l.clipped, l.clip_runs],
        rest,
    )
}

/// Around a block (3200 frames at 8 kHz) and a step (800), and well past.
const LENGTHS: [usize; 11] = [0, 1, 799, 800, 3199, 3200, 3201, 3999, 4000, 4001, 40_123];

#[test]
fn a_sound_in_parts_has_the_levels_of_the_whole_to_the_bit() {
    for (channels, rate) in [(1, 8_000), (2, 8_000), (2, 11_025), (1, 4_000)] {
        let ch = usize::from(channels);
        for frames in LENGTHS {
            let floats = noise(frames * ch, 7);
            let pcm: Vec<i16> = floats.iter().map(|s| (s * 32768.0) as i16).collect();
            let want = bits(&measure_f32(&floats, channels, rate));
            let want_pcm = bits(&measure(&pcm, channels, rate));
            for part in [1, 7, 800, 100_000] {
                let mut meter = Meter::new(channels, rate);
                floats.chunks(part * ch).for_each(|p| meter.add_f32(p));
                let what = format!("{frames} frames of {channels} at {rate} Hz by {part}");
                assert_eq!(bits(&meter.levels()), want, "{what}");
                let mut meter = Meter::new(channels, rate);
                pcm.chunks(part * ch).for_each(|p| meter.add(p));
                assert_eq!(bits(&meter.levels()), want_pcm, "16 bit, {what}");
            }
        }
    }
}

#[test]
fn the_levels_so_far_are_those_of_what_it_has_heard() {
    let floats = noise(20_000, 3);
    let mut meter = Meter::new(2, 8_000);
    for to in [2_000, 9_000, 20_000] {
        meter.add_f32(&floats[meter.levels().frames * 2..to]);
        let want = measure_f32(&floats[..to], 2, 8_000);
        assert_eq!(bits(&meter.levels()), bits(&want), "{to}");
    }
}

/// [`super::super::gated`] written out in one piece, as the game's meter has
/// always worked it out.
fn gated_in_one(power: &[f64], rate: u32) -> (f64, f64) {
    if power.is_empty() {
        return (SILENCE_DB, SILENCE_DB);
    }
    let block = ((u64::from(rate) * 400 / 1000) as usize).max(1);
    let step = ((u64::from(rate) * 100 / 1000) as usize).max(1);
    let mut prefix = vec![0.0];
    for p in power {
        prefix.push(prefix[prefix.len() - 1] + p);
    }
    let mean = |lo: usize, hi: usize| (prefix[hi] - prefix[lo]) / (hi - lo) as f64;
    let blocks: Vec<f64> = if power.len() <= block {
        vec![mean(0, power.len())]
    } else {
        (0..=(power.len() - block) / step)
            .map(|i| mean(i * step, i * step + block))
            .collect()
    };
    let loudest = blocks.iter().fold(SILENCE_DB, |m, z| m.max(lufs_of(*z)));
    let mut kept: Vec<f64> = blocks;
    kept.retain(|z| lufs_of(*z) > ABSOLUTE_GATE);
    if kept.is_empty() {
        return (SILENCE_DB, loudest);
    }
    let relative = lufs_of(kept.iter().sum::<f64>() / kept.len() as f64) - RELATIVE_GATE;
    kept.retain(|z| lufs_of(*z) > relative);
    if kept.is_empty() {
        return (SILENCE_DB, loudest);
    }
    let mean = kept.iter().sum::<f64>() / kept.len() as f64;
    (lufs_of(mean), loudest)
}

#[test]
fn the_whole_sounds_loudness_is_what_it_was_to_the_bit() {
    for frames in LENGTHS {
        let power: Vec<f64> = noise(frames, 5).iter().map(|s| f64::from(s * s)).collect();
        let (a, b) = super::super::gated(&power, 8_000);
        let (c, d) = gated_in_one(&power, 8_000);
        assert_eq!(
            [a.to_bits(), b.to_bits()],
            [c.to_bits(), d.to_bits()],
            "{frames} frames"
        );
    }
}
