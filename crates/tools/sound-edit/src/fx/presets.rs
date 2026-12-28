//! Voices heard through something. Each is an ordinary chain, to be changed
//! once it is laid down. Tuned by us; nothing is taken from the game.
use super::{Band, BandShape, Chain, Effect};

/// A way for a voice to be heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Voice {
    /// Over a radio: narrow, squashed and a little overloaded.
    Radio,
    /// From inside a helmet: dull, close and ringing.
    Helmet,
}

impl Voice {
    pub const ALL: [Voice; 2] = [Voice::Radio, Voice::Helmet];

    pub fn name(self) -> &'static str {
        match self {
            Voice::Radio => "radio",
            Voice::Helmet => "helmet",
        }
    }

    pub fn chain(self) -> Chain {
        let bell = |hz, gain_db, q| Band {
            shape: BandShape::Peak,
            hz,
            gain_db,
            q,
        };
        let limiter = Effect::Limiter {
            ceiling_dbfs: -1.0,
            release_ms: 80.0,
        };
        match self {
            Voice::Radio => vec![
                Effect::HighPass {
                    hz: 400.0,
                    slope: 24,
                },
                Effect::Compressor {
                    threshold_db: -28.0,
                    ratio: 6.0,
                    attack_ms: 3.0,
                    release_ms: 80.0,
                    knee_db: 6.0,
                    makeup_db: 8.0,
                },
                Effect::Drive { db: 9.0, mix: 0.6 },
                Effect::Eq {
                    bands: vec![bell(1800.0, 4.0, 1.0)],
                },
                Effect::LowPass {
                    hz: 3000.0,
                    slope: 24,
                },
                limiter,
            ],
            Voice::Helmet => vec![
                Effect::HighPass {
                    hz: 160.0,
                    slope: 12,
                },
                Effect::Eq {
                    bands: vec![bell(350.0, -3.0, 1.0), bell(950.0, 5.0, 1.4)],
                },
                Effect::Echo {
                    delay_ms: 4.0,
                    feedback: 0.35,
                    mix: 0.35,
                },
                Effect::Reverb {
                    decay_s: 0.25,
                    pre_delay_ms: 2.0,
                    damping: 0.7,
                    mix: 0.15,
                },
                Effect::LowPass {
                    hz: 5200.0,
                    slope: 12,
                },
                limiter,
            ],
        }
        .into()
    }
}

/// Effect stacks named and kept with a project.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Named(std::collections::BTreeMap<String, Chain>);

impl Named {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Chain)> {
        self.0.iter().map(|(name, chain)| (name.as_str(), chain))
    }

    pub fn put(&mut self, name: String, chain: Chain) -> Result<(), String> {
        Self::check_one(&name, &chain)?;
        self.0.insert(name, chain);
        Ok(())
    }

    pub fn get(&self, name: &str) -> Result<&Chain, String> {
        self.0
            .get(name)
            .ok_or_else(|| format!("There is no preset called {name:?}"))
    }

    pub fn remove(&mut self, name: &str) -> Result<(), String> {
        self.0
            .remove(name)
            .map(drop)
            .ok_or_else(|| format!("There is no preset called {name:?}"))
    }

    pub(crate) fn check(&self) -> Result<(), String> {
        self.iter()
            .try_for_each(|(name, chain)| Self::check_one(name, chain))
    }

    fn check_one(name: &str, chain: &Chain) -> Result<(), String> {
        if name.trim() != name
            || name.is_empty()
            || name.chars().count() > 80
            || name.chars().any(char::is_control)
        {
            return Err("Give the preset a name of 1 to 80 characters".into());
        }
        if chain.is_empty() {
            return Err("Add an effect before saving a preset".into());
        }
        if chain.samples().next().is_some()
            || chain
                .slots
                .iter()
                .any(|slot| matches!(slot.effect, Effect::SampleEdit { .. }))
        {
            return Err("Edits to samples and learned noise belong to their original clip".into());
        }
        chain.check()
    }
}

/// Starting settings for the additional effects. Every one can be edited in
/// its stack, including the room name and the stretch endpoints.
pub fn additional() -> Vec<(&'static str, Effect)> {
    use super::RoomKind;
    vec![
        (
            "Remove clicks and pops",
            Effect::ClickRemoval { threshold: 0.17 },
        ),
        (
            "Remove hum",
            Effect::HumRemoval {
                hz: 50,
                harmonics: 5,
            },
        ),
        (
            "De-esser",
            Effect::Deesser {
                hz: 5_000.0,
                threshold_db: -24.0,
                reduction_db: 12.0,
            },
        ),
        (
            "Noise gate",
            Effect::NoiseGate {
                threshold_db: -45.0,
                attack_ms: 4.0,
                release_ms: 100.0,
            },
        ),
        (
            "Chorus",
            Effect::Chorus {
                rate_hz: 0.7,
                depth: 0.65,
                mix: 0.33,
            },
        ),
        (
            "Flanger",
            Effect::Flanger {
                rate_hz: 0.22,
                depth: 0.95,
                feedback: 0.43,
                mix: 0.5,
            },
        ),
        (
            "Phaser",
            Effect::Phaser {
                rate_hz: 0.42,
                depth: 0.75,
                mix: 0.5,
            },
        ),
        (
            "Tremolo",
            Effect::Tremolo {
                rate_hz: 4.0,
                depth: 0.6,
            },
        ),
        (
            "Wah",
            Effect::Wah {
                rate_hz: 1.1,
                depth: 0.65,
                mix: 0.7,
            },
        ),
        ("Stereo width", Effect::StereoWidth { width: 1.3 }),
        ("Mono", Effect::Mono),
        ("Remove DC offset", Effect::DcOffsetRemoval),
        ("Invert polarity", Effect::Invert),
        (
            "Vocoder",
            Effect::Vocoder {
                carrier_hz: 125.0,
                mix: 0.8,
            },
        ),
        (
            "Small room",
            Effect::Room {
                space: RoomKind::Small,
                mix: 0.25,
            },
        ),
        (
            "Large room",
            Effect::Room {
                space: RoomKind::Large,
                mix: 0.25,
            },
        ),
        (
            "Cave",
            Effect::Room {
                space: RoomKind::Cave,
                mix: 0.25,
            },
        ),
        (
            "Corridor",
            Effect::Room {
                space: RoomKind::Corridor,
                mix: 0.25,
            },
        ),
        (
            "Paulstretch",
            Effect::Paulstretch {
                ratio: 4.0,
                window_ms: 240.0,
                seed: 1,
            },
        ),
        (
            "Sliding stretch",
            Effect::SlidingStretch {
                start_speed: 1.0,
                end_speed: 0.6,
                start_semitones: 0.0,
                end_semitones: -3.0,
            },
        ),
    ]
}
