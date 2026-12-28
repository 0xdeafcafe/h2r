//! How water looks, by name. A map has looks of its own; the ones here are
//! there to begin from.

use serde::{Deserialize, Serialize};

use crate::{Result, ShoreKind, bad, within};

/// Waves on open water. They calm down towards the shore.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Waves {
    /// From trough to crest, in world units; 0 is flat.
    pub height: f32,
    /// From one crest to the next, in world units.
    pub length: f32,
    /// How fast crests go, in world units a second.
    pub speed: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Foam {
    /// How far out from the shore it lies, in world units.
    pub width: f32,
    /// How much there is at the shore, 0 to 1.
    pub amount: f32,
    /// How much breaks on the crests of waves, 0 to 1.
    pub crests: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Look {
    pub name: String,
    /// The colour deep water has, in linear light, 0 to 1.
    pub colour: [f32; 3],
    /// How far down it is seen into, in world units: at this depth hardly any
    /// of the bed shows.
    pub clarity: f32,
    pub waves: Waves,
    /// How strong the small ripples on it are, 0 to 1.
    pub ripples: f32,
    pub foam: Foam,
    /// Where the shore of Halo 3's water comes from: its foam at the edges, its
    /// calm shallows and where it fades to clear.
    #[serde(default, skip_serializing_if = "ShoreKind::is_usual")]
    pub shore: ShoreKind,
    /// How much of the sky it mirrors when looked straight down on, 0 to 1.
    pub shine: f32,
    /// One of the game's own water materials, by name, drawn instead of the
    /// numbers here by a renderer that has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<String>,
}

impl Look {
    /// The looks every map has. Their numbers are chosen, not measured.
    pub fn presets() -> Vec<Look> {
        let look = |name: &str,
                    colour,
                    clarity,
                    [height, length, speed]: [f32; 3],
                    ripples,
                    [width, amount, crests]: [f32; 3]| Look {
            name: name.into(),
            colour,
            clarity,
            waves: Waves { height, length, speed },
            ripples,
            foam: Foam { width, amount, crests },
            shore: ShoreKind::Measured,
            shine: 0.03,
            material: None,
        };
        vec![
            look("sea", [0.012, 0.075, 0.095], 5.0, [0.35, 9.0, 2.6], 0.6, [2.2, 0.85, 0.5]),
            look("lake", [0.015, 0.07, 0.065], 4.0, [0.06, 4.0, 1.0], 0.35, [0.5, 0.25, 0.0]),
            look("river", [0.03, 0.08, 0.06], 2.5, [0.05, 2.0, 1.2], 0.8, [0.7, 0.5, 0.0]),
            look("marsh", [0.045, 0.05, 0.018], 0.6, [0.0, 4.0, 0.0], 0.12, [0.4, 0.15, 0.0]),
            look("ice melt", [0.05, 0.17, 0.2], 7.0, [0.03, 3.0, 0.8], 0.3, [0.4, 0.3, 0.0]),
            look("shallows", [0.03, 0.13, 0.12], 9.0, [0.03, 2.5, 0.7], 0.5, [0.9, 0.45, 0.0]),
            look("plain", [0.02, 0.06, 0.07], 3.0, [0.0, 4.0, 0.0], 0.0, [0.0, 0.0, 0.0]),
            // The game's `halo3` water style in these numbers
            // (`h3_render::water::style`): its waves, its foam on crests and
            // how it hides the bed, with the foam of its shore.
            Look { shine: 0.02, ..look("halo 3 water", [0.012, 0.055, 0.065], 6.657, [0.24, 8.0, 2.0], 0.5, [1.5, 0.8, 0.6]) },
        ]
    }

    pub(crate) fn check(&self) -> Result<()> {
        if self.name.trim().is_empty() || self.name.len() > 64 {
            return Err(bad("look", "its name has 1 to 64 letters"));
        }
        let part =
            |what: &str, v: f32, lo: f32, hi: f32| within(&format!("{}'s {what}", self.name), v, lo, hi).map(drop);
        for v in self.colour {
            part("colour", v, 0.0, 1.0)?;
        }
        part("clarity", self.clarity, 0.01, 1_000.0)?;
        part("wave height", self.waves.height, 0.0, 16.0)?;
        part("wave length", self.waves.length, 0.1, 1_000.0)?;
        part("wave speed", self.waves.speed, 0.0, 100.0)?;
        part("ripples", self.ripples, 0.0, 1.0)?;
        part("foam width", self.foam.width, 0.0, 64.0)?;
        part("foam", self.foam.amount, 0.0, 1.0)?;
        part("foam on crests", self.foam.crests, 0.0, 1.0)?;
        part("shine", self.shine, 0.0, 1.0)
    }
}
