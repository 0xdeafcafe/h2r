//! Meter the same timeline stretch through two versions of the mixer.
use audio::meter::{Meter, SILENCE_DB};

use super::{BLOCK, Mixer};
use crate::pool::BUS;

impl Mixer {
    /// Average spectrum over a few measured windows of a timeline stretch.
    /// Each value is one FFT bin as [Hz, dBFS], with stereo measured in
    /// power so opposite channels cannot cancel.
    pub fn comparison_spectrum(&self, from: u64, to: u64) -> Result<Vec<[f64; 2]>, String> {
        use crate::fft::{Fft, hann};

        const SIZE: usize = 4096;
        const WINDOWS: u64 = 4;
        let count = (to.saturating_sub(from).min(SIZE as u64)) as usize;
        if count < 4 {
            return Ok(Vec::new());
        }
        let fft = Fft::new(SIZE);
        let mut mixer = self.clone();
        let window = hann(count);
        let normal = 2.0 / window.iter().sum::<f64>();
        let mut block = vec![0.0; count * BUS];
        let (mut real, mut imaginary) = (vec![0.0; SIZE], vec![0.0; SIZE]);
        let mut power = vec![0.0; SIZE / 2 + 1];
        let travel = to - from - count as u64;
        let windows = if travel == 0 { 1 } else { WINDOWS };
        for n in 0..windows {
            mixer.seek(from + travel * n / (windows - 1).max(1))?;
            mixer.render(&mut block);
            for side in 0..BUS {
                real.fill(0.0);
                imaginary.fill(0.0);
                for i in 0..count {
                    real[i] = f64::from(block[i * BUS + side]) * window[i] * normal;
                }
                fft.forward(&mut real, &mut imaginary);
                for (i, bin) in power.iter_mut().enumerate() {
                    *bin += real[i].powi(2) + imaginary[i].powi(2);
                }
            }
        }
        let hz = f64::from(self.project().rate) / SIZE as f64;
        let divided_by = windows as f64 * BUS as f64;
        Ok(power.into_iter().enumerate().skip(1).map(|(i, value)| {
            [i as f64 * hz, 10.0 * (value / divided_by).max(1.0e-12).log10()]
        }).collect())
    }
}

/// The levels and playback gain of one side of a comparison.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Compared {
    pub lufs: Option<f64>,
    pub peak_dbfs: Option<f64>,
    pub gain_db: f64,
}

/// Both versions are brought to the quieter integrated loudness, or less
/// when that is needed to keep their sample peaks under -1 dBFS.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Comparison {
    pub before: Compared,
    pub after: Compared,
    pub matched: bool,
}

impl Comparison {
    pub fn measure(before: &Mixer, after: &Mixer, from: u64, to: u64) -> Result<Self, String> {
        if from >= to || to > before.frames().max(after.frames()) {
            return Err("Choose a comparison stretch within the sound".into());
        }
        let meter = |mixer: &Mixer| -> Result<Compared, String> {
            let mut mixer = mixer.clone();
            mixer.seek(from)?;
            let mut meter = Meter::new(BUS as u16, mixer.project().rate);
            let mut block = [0.0; BLOCK * BUS];
            let mut remaining = to - from;
            while remaining != 0 {
                let frames = remaining.min(BLOCK as u64);
                let out = &mut block[..frames as usize * BUS];
                mixer.render(out);
                meter.add_f32(out);
                remaining -= frames;
            }
            let level = meter.levels();
            let peak = (level.peak_dbfs > SILENCE_DB).then_some(level.peak_dbfs);
            let lufs = (level.lufs > SILENCE_DB).then_some(level.lufs);
            Ok(Compared {
                lufs,
                peak_dbfs: peak,
                gain_db: peak.map_or(0.0, |p| (-1.0 - p).min(0.0)),
            })
        };
        let mut before = meter(before)?;
        let mut after = meter(after)?;
        let matched = if let (Some(a), Some(b)) = (before.lufs, after.lufs) {
            let target = (a + before.gain_db).min(b + after.gain_db);
            before.gain_db = target - a;
            after.gain_db = target - b;
            true
        } else {
            false
        };
        Ok(Self {
            before,
            after,
            matched,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Pool, Project, Wave, fx::Effect};

    #[test]
    fn a_stereo_tone_keeps_its_frequency_when_its_channels_are_opposite() {
        let rate = 8192;
        let mut project = Project::new(rate);
        let mut pool = Pool::new();
        let wave = Wave {
            rate,
            channels: 2,
            pcm: (0..rate).flat_map(|i| {
                let tone = (std::f64::consts::TAU * f64::from(i) / 32.0).sin();
                let sample = (16_384.0 * tone).round() as i16;
                [sample, -sample]
            }).collect(),
        };
        pool.add(&mut project, "tone", "tone.wav", &wave, &[]).unwrap();
        let track = project.add_track("Track");
        project.insert_clip(track, "tone", 0).unwrap();
        let mixer = Mixer::new(&project, &pool).unwrap();
        let spectrum = mixer.comparison_spectrum(0, rate.into()).unwrap();
        let [hz, db] = spectrum.into_iter().max_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
        assert_eq!(hz, 256.0);
        assert!((db - 20.0 * 0.5_f64.log10()).abs() < 0.02);
    }

    #[test]
    fn comparison_matches_a_gain_difference_without_boosting_either_side() {
        let rate = 8000;
        let mut project = Project::new(rate);
        let mut pool = Pool::new();
        let wave = Wave {
            rate,
            channels: 1,
            pcm: (0..rate)
                .map(|i| if i % 8 < 4 { 4096 } else { -4096 })
                .collect(),
        };
        pool.add(&mut project, "source", "source.wav", &wave, &[])
            .unwrap();
        let track = project.add_track("Track");
        project.insert_clip(track, "source", 0).unwrap();
        let before = Mixer::new(&project, &pool).unwrap();
        project
            .effects
            .insert(Effect::Gain { db: -9.0 }, None)
            .unwrap();
        let after = Mixer::new(&project, &pool).unwrap();
        let result = Comparison::measure(&before, &after, 0, u64::from(rate)).unwrap();
        assert!(result.matched);
        assert!(result.after.gain_db.abs() < 1e-8);
        assert!((result.before.gain_db + 9.0).abs() < 1e-5);
    }
}
