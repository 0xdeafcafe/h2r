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
