//! Effects as settings: a clip, a track and the whole mix each carry a
//! [`Chain`] of them, applied in order.
mod automation;
pub use automation::EffectPoint;
mod denoise;
mod dynamics;
mod filters;
pub use filters::eq_response_db;
mod long;
mod rich;
mod sample_edit;
pub use sample_edit::{SampleChannel, SampleEdit, SamplePoint};
pub mod presets;
pub(crate) mod run;
mod space;
mod stretch;
pub(crate) mod whole;

use serde::{Deserialize, Serialize};

use crate::edit::{DEFAULT_CEILING_DBFS, MAX_GAIN_DB, reorder};

/// The shape of one band of [`Effect::Eq`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandShape {
    /// A bell round `hz`.
    #[default]
    Peak,
    /// Everything below `hz`.
    LowShelf,
    /// Everything above `hz`.
    HighShelf,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Band {
    #[serde(default)]
    pub shape: BandShape,
    pub hz: f64,
    pub gain_db: f64,
    /// Width: higher is narrower.
    #[serde(default = "flat_q")]
    pub q: f64,
}

/// Frames of a source, at the project's rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SourceRange {
    pub source: String,
    pub from: u64,
    pub len: u64,
}

fn flat_q() -> f64 {
    std::f64::consts::FRAC_1_SQRT_2
}

fn ceiling() -> f64 {
    DEFAULT_CEILING_DBFS
}

fn slope() -> u32 {
    12
}

fn knee() -> f64 {
    6.0
}

fn yes() -> bool {
    true
}

fn is_start(frame: &u64) -> bool {
    *frame == 0
}

fn is_true(on: &bool) -> bool {
    *on
}

/// One effect and its settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    Gain {
        db: f64,
    },
    /// One gain so the largest sample is at `dbfs`.
    NormalisePeak {
        dbfs: f64,
    },
    /// One gain so the integrated loudness is `lufs`, or as near as keeps
    /// the largest sample under `ceiling_dbfs`: the `normalise` edit.
    NormaliseLoudness {
        lufs: f64,
        #[serde(default = "ceiling")]
        ceiling_dbfs: f64,
    },
    Eq {
        bands: Vec<Band>,
    },
    /// Cuts below `hz`, `slope` dB an octave (12, 24, 36 or 48).
    HighPass {
        hz: f64,
        #[serde(default = "slope")]
        slope: u32,
    },
    /// Cuts above `hz`.
    LowPass {
        hz: f64,
        #[serde(default = "slope")]
        slope: u32,
    },
    /// Above `threshold_db`, `ratio` dB in makes 1 dB out.
    Compressor {
        threshold_db: f64,
        ratio: f64,
        attack_ms: f64,
        release_ms: f64,
        #[serde(default = "knee")]
        knee_db: f64,
        #[serde(default)]
        makeup_db: f64,
    },
    /// No sample leaves above `ceiling_dbfs`.
    Limiter {
        #[serde(default = "ceiling")]
        ceiling_dbfs: f64,
        release_ms: f64,
    },
    /// Repeats `delay_ms` apart, each `feedback` of the one before.
    Echo {
        delay_ms: f64,
        feedback: f64,
        mix: f64,
    },
    /// A room, through the game mixer's own reverb.
    Reverb {
        decay_s: f64,
        #[serde(default)]
        pre_delay_ms: f64,
        /// How much sooner the highs die than the lows, 0 to 1.
        damping: f64,
        mix: f64,
    },
    /// Soft overload: `db` of drive, `mix` of it heard.
    Drive {
        db: f64,
        mix: f64,
    },
    /// Higher or lower, the same length.
    Pitch {
        semitones: f64,
    },
    /// `factor` times as fast, the same pitch.
    Speed {
        factor: f64,
    },
    Reverse,
    ClickRemoval {
        threshold: f64,
    },
    HumRemoval {
        hz: u32,
        harmonics: u32,
    },
    Deesser {
        hz: f64,
        threshold_db: f64,
        reduction_db: f64,
    },
    NoiseGate {
        threshold_db: f64,
        attack_ms: f64,
        release_ms: f64,
    },
    Chorus {
        rate_hz: f64,
        depth: f64,
        mix: f64,
    },
    Flanger {
        rate_hz: f64,
        depth: f64,
        feedback: f64,
        mix: f64,
    },
    Phaser {
        rate_hz: f64,
        depth: f64,
        mix: f64,
    },
    Tremolo {
        rate_hz: f64,
        depth: f64,
    },
    Wah {
        rate_hz: f64,
        depth: f64,
        mix: f64,
    },
    StereoWidth {
        width: f64,
    },
    Mono,
    DcOffsetRemoval,
    Invert,
    Vocoder {
        carrier_hz: f64,
        mix: f64,
    },
    Room {
        space: RoomKind,
        mix: f64,
    },
    Paulstretch {
        ratio: f64,
        window_ms: f64,
        seed: u64,
    },
    SlidingStretch {
        start_speed: f64,
        end_speed: f64,
        start_semitones: f64,
        end_semitones: f64,
    },
    Automation {
        #[serde(default, skip_serializing_if = "is_start")]
        offset: u64,
        points: Vec<EffectPoint>,
    },
    SampleEdit {
        edit: SampleEdit,
    },
    /// Takes out the steady noise heard alone in `sample`.
    NoiseRemoval {
        sample: SourceRange,
        /// How far the noise is turned down.
        reduce_db: f64,
        /// How far over the noise a sound must be to be kept.
        sensitivity_db: f64,
        /// Bins each side the turn-down is spread over.
        smooth_bins: u32,
    },
}

/// Acoustics from Studio's room presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoomKind {
    Small,
    Large,
    Cave,
    Corridor,
}

impl RoomKind {
    pub fn settings(self) -> (f64, f64, f64) {
        match self {
            Self::Small => (0.32, 4.0, 0.62),
            Self::Large => (1.7, 18.0, 0.48),
            Self::Cave => (4.6, 43.0, 0.32),
            Self::Corridor => (1.1, 29.0, 0.58),
        }
    }
}

fn within(name: &str, v: f64, lo: f64, hi: f64) -> Result<(), String> {
    if (lo..=hi).contains(&v) {
        Ok(())
    } else {
        Err(format!("{name}: {v} is not from {lo} to {hi}"))
    }
}

fn check_motion(rate_hz: f64, depth: f64, mix: f64) -> Result<(), String> {
    within("rate_hz", rate_hz, 0.01, 30.0)?;
    within("depth", depth, 0.0, 1.0)?;
    within("mix", mix, 0.0, 1.0)
}

const LOWEST_HZ: f64 = 10.0;
const HIGHEST_HZ: f64 = 24_000.0;

/// How long `frames` frames are at `factor` times the speed.
pub fn stretched(frames: u64, factor: f64) -> u64 {
    if frames == 0 || factor == 1.0 {
        frames
    } else {
        ((frames as f64 / factor).round() as u64).max(1)
    }
}

impl Effect {
    pub(crate) fn noise_ranges(&self) -> impl Iterator<Item = &SourceRange> {
        let direct = if let Effect::NoiseRemoval { sample, .. } = self {
            Some(sample)
        } else {
            None
        };
        let points = if let Effect::Automation { points, .. } = self {
            points.as_slice()
        } else {
            &[]
        };
        direct.into_iter().chain(points.iter().filter_map(|point| {
            if let Effect::NoiseRemoval { sample, .. } = &point.effect {
                Some(sample)
            } else {
                None
            }
        }))
    }

    pub fn name(&self) -> &'static str {
        match self {
            Effect::Gain { .. } => "gain",
            Effect::NormalisePeak { .. } => "normalise_peak",
            Effect::NormaliseLoudness { .. } => "normalise_loudness",
            Effect::Eq { .. } => "eq",
            Effect::HighPass { .. } => "high_pass",
            Effect::LowPass { .. } => "low_pass",
            Effect::Compressor { .. } => "compressor",
            Effect::Limiter { .. } => "limiter",
            Effect::Echo { .. } => "echo",
            Effect::Reverb { .. } => "reverb",
            Effect::Drive { .. } => "drive",
            Effect::Pitch { .. } => "pitch",
            Effect::Speed { .. } => "speed",
            Effect::Reverse => "reverse",
            Effect::ClickRemoval { .. } => "click_removal",
            Effect::HumRemoval { .. } => "hum_removal",
            Effect::Deesser { .. } => "deesser",
            Effect::NoiseGate { .. } => "noise_gate",
            Effect::Chorus { .. } => "chorus",
            Effect::Flanger { .. } => "flanger",
            Effect::Phaser { .. } => "phaser",
            Effect::Tremolo { .. } => "tremolo",
            Effect::Wah { .. } => "wah",
            Effect::StereoWidth { .. } => "stereo_width",
            Effect::Mono => "mono",
            Effect::DcOffsetRemoval => "dc_offset_removal",
            Effect::Invert => "invert",
            Effect::Vocoder { .. } => "vocoder",
            Effect::Room { .. } => "room",
            Effect::Paulstretch { .. } => "paulstretch",
            Effect::SlidingStretch { .. } => "sliding_stretch",
            Effect::Automation { .. } => "automation",
            Effect::SampleEdit { .. } => "sample_edit",
            Effect::NoiseRemoval { .. } => "noise_removal",
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let db = |name: &str, v: f64| within(name, v, -MAX_GAIN_DB, MAX_GAIN_DB);
        let hz = |v: f64| within("hz", v, LOWEST_HZ, HIGHEST_HZ);
        let pass = |f: f64, slope: u32| {
            hz(f)?;
            if [12, 24, 36, 48].contains(&slope) {
                Ok(())
            } else {
                Err(format!("slope: {slope} is not 12, 24, 36 or 48"))
            }
        };
        match self {
            Effect::Gain { db: v } => db("db", *v),
            Effect::NormalisePeak { dbfs } => within("dbfs", *dbfs, -MAX_GAIN_DB, 0.0),
            Effect::NormaliseLoudness { lufs, ceiling_dbfs } => {
                within("lufs", *lufs, -70.0, 0.0)?;
                within("ceiling_dbfs", *ceiling_dbfs, -MAX_GAIN_DB, 0.0)
            }
            Effect::Eq { bands } => bands.iter().try_for_each(|b| {
                hz(b.hz)?;
                db("gain_db", b.gain_db)?;
                within("q", b.q, 0.1, 30.0)
            }),
            Effect::HighPass { hz, slope } | Effect::LowPass { hz, slope } => pass(*hz, *slope),
            Effect::Compressor {
                threshold_db,
                ratio,
                attack_ms,
                release_ms,
                knee_db,
                makeup_db,
            } => {
                within("threshold_db", *threshold_db, -MAX_GAIN_DB, 0.0)?;
                within("ratio", *ratio, 1.0, 100.0)?;
                within("attack_ms", *attack_ms, 0.0, 1000.0)?;
                within("release_ms", *release_ms, 0.0, 5000.0)?;
                within("knee_db", *knee_db, 0.0, 40.0)?;
                db("makeup_db", *makeup_db)
            }
            Effect::Limiter {
                ceiling_dbfs,
                release_ms,
            } => {
                within("ceiling_dbfs", *ceiling_dbfs, -MAX_GAIN_DB, 0.0)?;
                within("release_ms", *release_ms, 0.0, 5000.0)
            }
            Effect::Echo {
                delay_ms,
                feedback,
                mix,
            } => {
                within("delay_ms", *delay_ms, 1.0, 5000.0)?;
                within("feedback", *feedback, 0.0, 0.95)?;
                within("mix", *mix, 0.0, 1.0)
            }
            Effect::Reverb {
                decay_s,
                pre_delay_ms,
                damping,
                mix,
            } => {
                within("decay_s", *decay_s, 0.1, 20.0)?;
                within("pre_delay_ms", *pre_delay_ms, 0.0, 300.0)?;
                within("damping", *damping, 0.0, 1.0)?;
                within("mix", *mix, 0.0, 1.0)
            }
            Effect::Drive { db, mix } => {
                within("db", *db, 0.0, MAX_GAIN_DB)?;
                within("mix", *mix, 0.0, 1.0)
            }
            Effect::Pitch { semitones } => within("semitones", *semitones, -24.0, 24.0),
            Effect::Speed { factor } => within("factor", *factor, 0.25, 4.0),
            Effect::Reverse | Effect::Mono | Effect::DcOffsetRemoval | Effect::Invert => Ok(()),
            Effect::ClickRemoval { threshold } => within("threshold", *threshold, 0.001, 1.0),
            Effect::HumRemoval { hz, harmonics } => {
                if ![50, 60].contains(hz) {
                    return Err("Choose 50 or 60 Hz".into());
                }
                within("harmonics", f64::from(*harmonics), 1.0, 16.0)
            }
            Effect::Deesser {
                hz: cutoff,
                threshold_db,
                reduction_db,
            } => {
                hz(*cutoff)?;
                within("threshold_db", *threshold_db, -96.0, 0.0)?;
                within("reduction_db", *reduction_db, 0.0, 48.0)
            }
            Effect::NoiseGate {
                threshold_db,
                attack_ms,
                release_ms,
            } => {
                within("threshold_db", *threshold_db, -96.0, 0.0)?;
                within("attack_ms", *attack_ms, 0.1, 1000.0)?;
                within("release_ms", *release_ms, 1.0, 5000.0)
            }
            Effect::Chorus {
                rate_hz,
                depth,
                mix,
            }
            | Effect::Phaser {
                rate_hz,
                depth,
                mix,
            }
            | Effect::Wah {
                rate_hz,
                depth,
                mix,
            } => check_motion(*rate_hz, *depth, *mix),
            Effect::Flanger {
                rate_hz,
                depth,
                feedback,
                mix,
            } => {
                check_motion(*rate_hz, *depth, *mix)?;
                within("feedback", *feedback, -0.85, 0.85)
            }
            Effect::Tremolo { rate_hz, depth } => check_motion(*rate_hz, *depth, 1.0),
            Effect::StereoWidth { width } => within("width", *width, 0.0, 2.0),
            Effect::Vocoder { carrier_hz, mix } => {
                within("carrier_hz", *carrier_hz, 40.0, 1000.0)?;
                within("mix", *mix, 0.0, 1.0)
            }
            Effect::Room { mix, .. } => within("mix", *mix, 0.0, 1.0),
            Effect::Paulstretch {
                ratio, window_ms, ..
            } => {
                within("ratio", *ratio, 1.0, 20.0)?;
                within("window_ms", *window_ms, 20.0, 1500.0)
            }
            Effect::SlidingStretch {
                start_speed,
                end_speed,
                start_semitones,
                end_semitones,
            } => {
                within("start_speed", *start_speed, 0.25, 4.0)?;
                within("end_speed", *end_speed, 0.25, 4.0)?;
                within("start_semitones", *start_semitones, -24.0, 24.0)?;
                within("end_semitones", *end_semitones, -24.0, 24.0)
            }
            Effect::Automation { points, .. } => automation::check(points),
            Effect::SampleEdit { edit } => edit.check(),
            Effect::NoiseRemoval {
                sample,
                reduce_db,
                sensitivity_db,
                smooth_bins,
            } => {
                if sample.len == 0 {
                    return Err("sample: it holds no frames".into());
                }
                within("reduce_db", *reduce_db, 0.0, MAX_GAIN_DB)?;
                within("sensitivity_db", *sensitivity_db, 0.0, 24.0)?;
                within("smooth_bins", f64::from(*smooth_bins), 0.0, 12.0)
            }
        }
    }
}

/// An effect in a chain, on or off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Slot {
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub on: bool,
    pub effect: Effect,
}

/// Effects one after another.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Chain {
    pub slots: Vec<Slot>,
}

impl Chain {
    /// The effects that are on, in order.
    pub fn active(&self) -> impl DoubleEndedIterator<Item = &Effect> {
        self.slots.iter().filter(|s| s.on).map(|s| &s.effect)
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Put `effect` at `at` (the end by default); its place.
    pub fn insert(&mut self, effect: Effect, at: Option<usize>) -> Result<usize, String> {
        effect.check()?;
        let at = at.unwrap_or(self.slots.len());
        if at > self.slots.len() {
            return Err(format!("at {at}: the chain has {}", self.slots.len()));
        }
        self.slots.insert(at, Slot { on: true, effect });
        Ok(at)
    }

    pub fn remove(&mut self, index: usize) -> Result<Slot, String> {
        if index >= self.slots.len() {
            return Err(format!("index {index}: the chain has {}", self.slots.len()));
        }
        Ok(self.slots.remove(index))
    }

    pub fn reorder(&mut self, from: usize, to: usize) -> Result<(), String> {
        reorder(&mut self.slots, from, to)
    }

    pub fn slot_mut(&mut self, index: usize) -> Result<&mut Slot, String> {
        let n = self.slots.len();
        self.slots
            .get_mut(index)
            .ok_or_else(|| format!("index {index}: the chain has {n}"))
    }

    /// How long `frames` frames are after the chain, without the tail an
    /// echo or a reverb leaves.
    pub fn frames(&self, frames: u64) -> u64 {
        self.active().fold(frames, |n, e| match e {
            Effect::Speed { factor } => stretched(n, *factor),
            Effect::Paulstretch { ratio, .. } => stretched(n, ratio.recip()),
            Effect::SlidingStretch {
                start_speed,
                end_speed,
                ..
            } => stretched(n, (start_speed + end_speed) * 0.5),
            _ => n,
        })
    }

    /// Whether the chain plays its input backwards.
    pub fn reversed(&self) -> bool {
        self.active().filter(|e| **e == Effect::Reverse).count() % 2 == 1
    }

    /// The source ranges the chain learns noise from.
    pub fn samples(&self) -> impl Iterator<Item = &SourceRange> {
        self.slots
            .iter()
            .flat_map(|slot| slot.effect.noise_ranges())
    }

    pub fn check(&self) -> Result<(), String> {
        for (i, s) in self.slots.iter().enumerate() {
            s.effect
                .check()
                .map_err(|e| format!("effect {i} ({}): {e}", s.effect.name()))?;
        }
        Ok(())
    }
}

impl From<Vec<Effect>> for Chain {
    fn from(effects: Vec<Effect>) -> Self {
        Chain {
            slots: effects
                .into_iter()
                .map(|effect| Slot { on: true, effect })
                .collect(),
        }
    }
}

#[cfg(test)]
#[path = "fx/rich_tests.rs"]
mod rich_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
#[path = "fx_tests.rs"]
mod tests;
