//! Meter the same timeline stretch through two versions of the mixer.
use audio::meter::{Meter, SILENCE_DB};

use super::{BLOCK, Mixer};
use crate::pool::BUS;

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
