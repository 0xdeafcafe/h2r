//! The settings file of a sound, `<name>.sound.yaml`.
use std::fmt;

use key_curves::mouth::{Amounts, MouthKeys};
use serde::de::value::{MapAccessDeserializer, SeqAccessDeserializer};
use serde::de::{MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

use crate::edit::{Edit, MAX_GAIN_DB};

/// What a line's mouth does: the bytes the game plays, or the keys they
/// are made from (docs/tools/cine-edit/mouth-keys.md).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Mouth {
    /// One jaw-aperture byte per 30 Hz tick ([`crate::lipsync`]); none for
    /// an unvoiced line.
    Bytes(Vec<u8>),
    /// A weight for each shape. No shapes at all is a closed mouth.
    Keys(MouthKeys),
}

impl Default for Mouth {
    fn default() -> Self {
        Mouth::Bytes(Vec::new())
    }
}

impl Mouth {
    /// The line is unvoiced: it has no curve, which is not a closed mouth.
    pub fn is_none(&self) -> bool {
        matches!(self, Mouth::Bytes(b) if b.is_empty())
    }

    /// The curve the game plays for a line `ticks` long. Bytes stay as they
    /// are.
    pub fn bytes(&self, ticks: usize) -> Vec<u8> {
        match self {
            Mouth::Bytes(b) => b.clone(),
            Mouth::Keys(k) => k.bytes(ticks, &Amounts::JAW),
        }
    }
}

impl From<Vec<u8>> for Mouth {
    fn from(bytes: Vec<u8>) -> Self {
        Mouth::Bytes(bytes)
    }
}

impl<'de> Deserialize<'de> for Mouth {
    /// A list is bytes and a map is keys, so a mistake in either is
    /// reported as that mistake.
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        struct Either;

        impl<'de> Visitor<'de> for Either {
            type Value = Mouth;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "a list of bytes, or a map of mouth shapes")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, seq: A) -> Result<Mouth, A::Error> {
                Vec::deserialize(SeqAccessDeserializer::new(seq)).map(Mouth::Bytes)
            }

            fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<Mouth, A::Error> {
                MouthKeys::deserialize(MapAccessDeserializer::new(map)).map(Mouth::Keys)
            }
        }

        from.deserialize_any(Either)
    }
}

fn one() -> f64 {
    1.0
}

fn is_first(range: &usize) -> bool {
    *range == 0
}

/// One permutation: a WAV file of the package, played with a weight.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Permutation {
    /// The WAV's path in the package.
    pub file: String,
    /// Which of the sound's pitch ranges it is a take of. The source WAV is
    /// of the first, and each range follows the one before it.
    #[serde(default, skip_serializing_if = "is_first")]
    pub range: usize,
    /// How often it is picked against the others (above zero).
    #[serde(default = "one")]
    pub weight: f64,
    #[serde(default)]
    pub gain_db: f64,
    /// How often it is skipped when it would repeat, 0 to 1.
    #[serde(default)]
    pub skip_fraction: f64,
    /// Edits of this permutation's file, as the sound's own `edits`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
    /// What its mouth does; left out for an unvoiced line.
    #[serde(default, skip_serializing_if = "Mouth::is_none")]
    pub mouth: Mouth,
}

/// What `set` changes of a permutation; a field left `None` stays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PermutationPatch {
    pub weight: Option<f64>,
    pub gain_db: Option<f64>,
    pub skip_fraction: Option<f64>,
}

impl Permutation {
    pub fn new(file: &str) -> Self {
        Permutation {
            file: file.to_owned(),
            range: 0,
            weight: 1.0,
            gain_db: 0.0,
            skip_fraction: 0.0,
            edits: Vec::new(),
            mouth: Mouth::default(),
        }
    }

    fn check(&self) -> Result<(), String> {
        let f = &self.file;
        if f.is_empty() || f.starts_with(['/', '\\']) || f.contains("..") || f.contains('\0') {
            return Err(format!("{f:?} is not a path inside the package"));
        }
        if !(self.weight.is_finite() && self.weight > 0.0) {
            return Err(format!("weight {}: above zero", self.weight));
        }
        if !(self.gain_db.is_finite() && self.gain_db.abs() <= MAX_GAIN_DB) {
            return Err(format!("gain_db {}: within {MAX_GAIN_DB} dB", self.gain_db));
        }
        if !(0.0..=1.0).contains(&self.skip_fraction) {
            return Err(format!("skip_fraction {}: 0 to 1", self.skip_fraction));
        }
        Ok(())
    }
}

/// A sound's settings: what the WAV does not say. The WAV itself is
/// never rewritten.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SoundDoc {
    /// A sound class, by name or number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// The edits of the source WAV, in order; the build and `sound.render`
    /// apply them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub edits: Vec<Edit>,
    /// The sound's other permutations, after the source WAV's own.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub permutations: Vec<Permutation>,
    /// The item writes over the map's `snd!` at its `tag` in place (the
    /// sound keeps its datum, flags, class, gain and distances) rather than
    /// adding a new one; the build refuses a `tag` the map lacks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    /// At its loudest up to the first, silent past the second, world units;
    /// what the sound or its class has when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<[f64; 2]>,
    /// How much lower and higher it may play each time, cents; what the
    /// sound has when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pitch_cents: Option<[i16; 2]>,
    /// The lowest and highest gain the game draws, dB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume_db: Option<[f64; 2]>,
    /// Write all takes with this rate and channel layout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<crate::GameFormat>,
    /// The source WAV's mouth, as a permutation's `mouth`.
    #[serde(default, skip_serializing_if = "Mouth::is_none")]
    pub mouth: Mouth,
    /// The words the game shows while a script of the map plays the sound;
    /// what it shows already, or nothing, when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subtitle: Option<String>,
}

impl SoundDoc {
    /// The file's text; an empty file is an empty document.
    pub fn from_yaml(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            return Ok(Self::default());
        }
        let doc: SoundDoc = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        doc.check()?;
        Ok(doc)
    }

    pub fn to_yaml(&self) -> String {
        serde_yaml_ng::to_string(self).unwrap_or_default()
    }

    /// Every permutation's settings, no file twice, and the pitch ranges one
    /// after the other.
    pub fn check(&self) -> Result<(), String> {
        self.distance.map_or(Ok(()), crate::target::check_distance)?;
        self.pitch_cents.map_or(Ok(()), crate::target::check_pitch)?;
        self.volume_db.map_or(Ok(()), crate::target::check_volume)?;
        self.format.map_or(Ok(()), crate::GameFormat::check)?;
        if self.subtitle.as_ref().is_some_and(|s| s.trim().is_empty()) {
            return Err("subtitle: it has no words; leave it out to show none".into());
        }
        let mut range = 0;
        for (i, p) in self.permutations.iter().enumerate() {
            p.check().map_err(|e| format!("permutation {i}: {e}"))?;
            if p.range > 0 && !self.replace {
                return Err(format!(
                    "permutation {i}: range {}: a sound that is not the map's has one pitch range, 0",
                    p.range
                ));
            }
            if p.range != range && p.range != range + 1 {
                return Err(format!(
                    "permutation {i}: range {}: it comes after range {range}, so it is of that one or the next",
                    p.range
                ));
            }
            range = p.range;
            if self.permutations[..i].iter().any(|q| q.file == p.file) {
                return Err(format!("permutation {i}: {} is listed twice", p.file));
            }
        }
        Ok(())
    }

    /// The edit list `permutation` names (the source WAV's when `None`).
    pub fn edits_mut(&mut self, permutation: Option<usize>) -> Result<&mut Vec<Edit>, String> {
        match permutation {
            None => Ok(&mut self.edits),
            Some(i) => {
                let n = self.permutations.len();
                self.permutations
                    .get_mut(i)
                    .map(|p| &mut p.edits)
                    .ok_or_else(|| format!("permutation {i}: the sound lists {n}"))
            }
        }
    }

    /// What `permutation`'s mouth does (the source WAV's when `None`).
    pub fn mouth_mut(&mut self, permutation: Option<usize>) -> Result<&mut Mouth, String> {
        match permutation {
            None => Ok(&mut self.mouth),
            Some(i) => {
                let n = self.permutations.len();
                self.permutations
                    .get_mut(i)
                    .map(|p| &mut p.mouth)
                    .ok_or_else(|| format!("permutation {i}: the sound lists {n}"))
            }
        }
    }

    /// Add a permutation file; its place.
    pub fn add_permutation(&mut self, p: Permutation) -> Result<usize, String> {
        p.check()?;
        if self.permutations.iter().any(|q| q.file == p.file) {
            return Err(format!("{} is listed already", p.file));
        }
        self.permutations.push(p);
        Ok(self.permutations.len() - 1)
    }

    pub fn remove_permutation(&mut self, index: usize) -> Result<Permutation, String> {
        if index >= self.permutations.len() {
            return Err(format!("permutation {index}: the sound lists {}", self.permutations.len()));
        }
        Ok(self.permutations.remove(index))
    }

    pub fn set_permutation(&mut self, index: usize, patch: &PermutationPatch) -> Result<(), String> {
        let n = self.permutations.len();
        let p = self
            .permutations
            .get_mut(index)
            .ok_or_else(|| format!("permutation {index}: the sound lists {n}"))?;
        let mut next = p.clone();
        next.weight = patch.weight.unwrap_or(next.weight);
        next.gain_db = patch.gain_db.unwrap_or(next.gain_db);
        next.skip_fraction = patch.skip_fraction.unwrap_or(next.skip_fraction);
        next.check()?;
        *p = next;
        Ok(())
    }

    pub fn reorder_permutations(&mut self, from: usize, to: usize) -> Result<(), String> {
        let n = self.permutations.len();
        crate::edit::reorder(&mut self.permutations, from, to)
            .map_err(|_| format!("from {from}, to {to}: the sound lists {n}"))
    }
}
