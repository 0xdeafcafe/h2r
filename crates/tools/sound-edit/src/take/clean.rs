//! Suggest an editable chain from measurements of the take's source.
use serde::Serialize;

use crate::fx::{Chain, Effect, SourceRange};
use crate::pool::Audio;

/// A profile measured from the unprocessed recording. Its settings are
/// suggestions and can be changed individually after adding them.
#[derive(Clone, Debug, Serialize)]
pub struct Cleanup {
    pub quiet: SourceRange,
    pub floor_db: Option<f64>,
    pub hiss_db: Option<f64>,
    pub hum_hz: Option<u32>,
    pub click_threshold: Option<f64>,
    pub effects: Chain,
}

fn db(power: f64) -> Option<f64> {
    (power > 0.0).then(|| 10.0 * power.log10())
}

/// Measure an unprocessed source range and suggest an effects chain.
pub fn analyse(audio: &Audio, source: &str, from: u64, len: u64) -> Result<Cleanup, String> {
    let end = from
        .checked_add(len)
        .filter(|&end| end <= audio.frames() as u64)
        .ok_or("the cleanup range is outside the recording")?;
    let profile = sound_dsp::noise_profile(audio.rate(), from as usize..end as usize, |i| {
        audio.frame(i)
    })
    .ok_or("the recording has too few frames for cleanup")?;
    let quiet = SourceRange {
        source: source.to_owned(),
        from: profile.quiet.start as u64,
        len: profile.quiet.len() as u64,
    };
    let mut effects = Chain::default();
    if let Some(threshold) = profile.click_threshold {
        effects.insert(Effect::ClickRemoval { threshold }, None)?;
    }
    // Learn the broadband floor before removing individual tones.
    let removal = Effect::NoiseRemoval {
        sample: quiet.clone(),
        reduce_db: 12.0,
        sensitivity_db: 6.0,
        smooth_bins: 3,
    };
    if profile.high_power > 1e-8
        && profile.high_power > profile.floor_power * 0.12
        && profile.loud_power > profile.floor_power * 4.0
        && crate::fx::run::playable(std::iter::once(&removal), audio.rate()).is_ok()
    {
        effects.insert(removal, None)?;
    }
    if let Some(hz) = profile.hum_hz {
        effects.insert(Effect::HumRemoval { hz, harmonics: 4 }, None)?;
    }
    if profile.loud_power > 1e-8 {
        effects.insert(
            Effect::NormaliseLoudness {
                lufs: -18.0,
                ceiling_dbfs: -1.0,
            },
            None,
        )?;
    }
    Ok(Cleanup {
        quiet,
        floor_db: db(profile.floor_power),
        hiss_db: db(profile.high_power),
        hum_hz: profile.hum_hz,
        click_threshold: profile.click_threshold,
        effects,
    })
}
