//! The game's sound a project is made for: which tag and take it is saved
//! over, and what the tag then says of how it is heard. The package build
//! writes it (`workspace::sound`).
use serde::{Deserialize, Serialize};

/// The furthest a distance may be, world units.
const FURTHEST: f64 = 10_000.0;
/// The most a pitch may differ, cents: two octaves.
const BEND: i16 = 2_400;

/// Where a project goes. A setting left out keeps what the sound has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// The tag's path (`sound\weapons\rifle\fire`).
    pub tag: String,
    /// The pitch range, and which of its permutations.
    #[serde(default)]
    pub range: usize,
    #[serde(default)]
    pub permutation: usize,
    /// `tag` is a looping sound (`lsnd`), and the parts go into the sounds
    /// this track of it plays.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub looping: Option<Looping>,
    /// A sound class, by name or number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// At its loudest up to the first, silent past the second: world units.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<[f64; 2]>,
    /// How much lower and higher it may play each time, cents.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_cents: Option<[i16; 2]>,
}

/// Which sounds of a looping sound: those of a track, for as it usually goes
/// or for when a script asks for the alternate.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Looping {
    #[serde(default)]
    pub track: usize,
    #[serde(default)]
    pub alternate: bool,
}

impl Target {
    pub fn new(tag: &str) -> Self {
        Target {
            tag: tag.to_owned(),
            ..Target::default()
        }
    }

    pub fn check(&self) -> Result<(), String> {
        let t = &self.tag;
        if t.trim().is_empty()
            || t.starts_with(['/', '\\'])
            || t.contains("..")
            || t.contains(['\0', ':'])
        {
            return Err(format!("{t:?} is not a sound's path"));
        }
        self.distance.map_or(Ok(()), check_distance)?;
        self.pitch_cents.map_or(Ok(()), check_pitch)
    }
}

pub(crate) fn check_distance([near, far]: [f64; 2]) -> Result<(), String> {
    if near.is_finite() && near >= 0.0 && near < far && far <= FURTHEST {
        Ok(())
    } else {
        Err(format!(
            "distance {near} to {far}: the first is less than the second, both from 0 to {FURTHEST}"
        ))
    }
}

pub(crate) fn check_pitch([low, high]: [i16; 2]) -> Result<(), String> {
    if low <= high && low >= -BEND && high <= BEND {
        Ok(())
    } else {
        Err(format!(
            "pitch_cents {low} to {high}: the lower first, both within {BEND}"
        ))
    }
}
