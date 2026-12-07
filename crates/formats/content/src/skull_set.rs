//! A skull set (docs/apps/studio/game-setup.md, "Skulls"): which skulls a
//! package turns on, and the dials of our own skulls' effects, as one TOML
//! file of a `data` item (`skulls/<name>.skulls.toml`).
//!
//! ```toml
//! format = 1
//! name = "Hard landing"
//! description = "Iron, and a fall hurts from lower down."   # optional
//! on = ["iron", "fall_damage"]                              # skull keys, each once
//!
//! [tuning.fall_damage]                                       # only dials moved off their default
//! fall_safe = 2.0
//! ```
//!
//! A skull is named by its key: the settings key without `skulls.`
//! (`game_core::skulls::SKULLS`, which `the_skull_keys_are_the_menus` in
//! game-core holds equal to [`KEYS`]). The dials are the tuning constants of
//! `game_core::skulls_custom` (`FLY_SPEED`, `GRAVITY_SCALE`, `FALL_SAFE`,
//! `FALL_DAMAGE_PER_SPEED`, `GRENADE_CAP`), with the same defaults
//! (`the_dials_default_to_the_skulls_constants` there). A dial left at its
//! default is not written, so a set with none moved has no `[tuning]`.
use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

/// The format this build reads.
pub const FORMAT: u32 = 1;
/// The folder of a package the sets are saved in.
pub const DIR: &str = "skulls";
/// A set's file extension.
pub const EXT: &str = "skulls.toml";
/// The longest name.
pub const MAX_NAME: usize = 48;

/// Every skull's key, in the engine's order: the retail fifteen (byte `n`
/// of the skull array), then ours from index 15.
pub const KEYS: [&str; 21] = [
    "envy",
    "grunt_birthday_party",
    "assassins",
    "thunderstorm",
    "famine",
    "iwhbyd",
    "blind",
    "ghost",
    "black_eye",
    "catch",
    "sputnik",
    "iron",
    "mythic",
    "angry",
    "bandana",
    "acrophobia",
    "low_gravity",
    "fall_damage",
    "unlimited_ammo",
    "unlimited_grenades",
    "invincible",
];

/// How many of [`KEYS`] are the engine's.
pub const RETAIL: usize = 15;

/// One dial of one of our skulls' effects.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dial {
    /// The skull's key.
    pub skull: &'static str,
    /// The dial's key in `[tuning.<skull>]`.
    pub key: &'static str,
    /// The word the editor shows.
    pub label: &'static str,
    /// What it changes, one line.
    pub help: &'static str,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    /// Whole numbers only.
    pub whole: bool,
    /// The unit shown beside the value.
    pub unit: &'static str,
}

/// Every dial, by skull.
pub const DIALS: [Dial; 5] = [
    Dial {
        skull: "acrophobia",
        key: "fly_speed",
        label: "Climb speed",
        help: "How fast a full look up climbs and a full look down sinks",
        min: 1.0,
        max: 12.0,
        default: 4.0,
        whole: false,
        unit: "units/s",
    },
    Dial {
        skull: "low_gravity",
        key: "gravity_scale",
        label: "Gravity",
        help: "The share of the game's gravity that stays on",
        min: 0.1,
        max: 0.9,
        default: 0.5,
        whole: false,
        unit: "x",
    },
    Dial {
        skull: "fall_damage",
        key: "fall_safe",
        label: "Safe landing",
        help: "Landings up to this speed do no harm; a full jump lands at about 2.5",
        min: 1.0,
        max: 10.0,
        default: 3.0,
        whole: false,
        unit: "units/s",
    },
    Dial {
        skull: "fall_damage",
        key: "fall_damage_per_speed",
        label: "Harm",
        help: "Vitality lost for each unit a second past a safe landing",
        min: 0.05,
        max: 2.0,
        default: 0.3,
        whole: false,
        unit: "per unit/s",
    },
    Dial {
        skull: "unlimited_grenades",
        key: "grenade_cap",
        label: "Grenades",
        help: "Each grenade type is kept at this many",
        min: 1.0,
        max: 8.0,
        default: 4.0,
        whole: true,
        unit: "each",
    },
];

/// The dials of `skull`, in order.
pub fn dials(skull: &str) -> impl Iterator<Item = &'static Dial> + '_ {
    DIALS.iter().filter(move |d| d.skull == skull)
}

/// The dial `skull`.`key`.
pub fn dial(skull: &str, key: &str) -> Option<&'static Dial> {
    DIALS.iter().find(|d| d.skull == skull && d.key == key)
}

/// A skull set's file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkullSet {
    pub format: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The skulls the set turns on, by key, in [`KEYS`] order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub on: Vec<String>,
    /// Dials moved off their default, by skull then dial.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub tuning: BTreeMap<String, BTreeMap<String, f32>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("skull set: {0}")]
pub struct SkullSetError(pub String);

fn err<T>(msg: impl Into<String>) -> Result<T, SkullSetError> {
    Err(SkullSetError(msg.into()))
}

impl SkullSet {
    /// An empty set: nothing on, every dial at its default.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format: FORMAT,
            name: name.into(),
            description: None,
            on: Vec::new(),
            tuning: BTreeMap::new(),
        }
    }

    pub fn parse(text: &str) -> Result<Self, SkullSetError> {
        let s: Self = toml::from_str(text).map_err(|e| SkullSetError(e.to_string()))?;
        s.validate()?;
        Ok(s)
    }

    /// The file's text: TOML, keys in the order above.
    pub fn to_text(&self) -> Result<String, SkullSetError> {
        self.validate()?;
        toml::to_string(self).map_err(|e| SkullSetError(e.to_string()))
    }

    pub fn validate(&self) -> Result<(), SkullSetError> {
        if self.format != FORMAT {
            return err(format!("format {} (this build reads {FORMAT})", self.format));
        }
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > MAX_NAME {
            return err(format!("a name is 1 to {MAX_NAME} characters"));
        }
        let mut seen = BTreeSet::new();
        for key in &self.on {
            if !KEYS.contains(&key.as_str()) {
                return err(format!("no skull {key:?}"));
            }
            if !seen.insert(key.as_str()) {
                return err(format!("{key} is on twice"));
            }
        }
        for (skull, set) in &self.tuning {
            if !KEYS.contains(&skull.as_str()) {
                return err(format!("no skull {skull:?}"));
            }
            for (key, value) in set {
                let Some(d) = dial(skull, key) else {
                    return err(format!("{skull} has no dial {key:?}"));
                };
                check(d, *value)?;
            }
        }
        Ok(())
    }

    /// Whether skull `key` is on.
    pub fn is_on(&self, key: &str) -> bool {
        self.on.iter().any(|k| k == key)
    }

    /// Turn skull `key` on or off, keeping [`KEYS`] order.
    pub fn set_on(&mut self, key: &str, on: bool) -> Result<(), SkullSetError> {
        if !KEYS.contains(&key) {
            return err(format!("no skull {key:?}"));
        }
        self.on.retain(|k| k != key);
        if on {
            self.on.push(key.to_owned());
            self.on.sort_by_key(|k| KEYS.iter().position(|x| x == k));
        }
        Ok(())
    }

    /// The value of dial `skull`.`key`: the set's, else its default.
    pub fn value(&self, skull: &str, key: &str) -> Option<f32> {
        let d = dial(skull, key)?;
        Some(self.tuning.get(skull).and_then(|s| s.get(key)).copied().unwrap_or(d.default))
    }

    /// Set a dial; its default removes it from the file.
    pub fn set_value(&mut self, skull: &str, key: &str, value: f32) -> Result<(), SkullSetError> {
        let Some(d) = dial(skull, key) else {
            return err(format!("{skull} has no dial {key:?}"));
        };
        check(d, value)?;
        let set = self.tuning.entry(skull.to_owned()).or_default();
        if value == d.default {
            set.remove(key);
        } else {
            set.insert(key.to_owned(), value);
        }
        if set.is_empty() {
            self.tuning.remove(skull);
        }
        Ok(())
    }
}

fn check(d: &Dial, value: f32) -> Result<(), SkullSetError> {
    if !value.is_finite() || value < d.min || value > d.max {
        return err(format!("{}.{} is {} to {}, not {value}", d.skull, d.key, d.min, d.max));
    }
    if d.whole && value.fract() != 0.0 {
        return err(format!("{}.{} is a whole number, not {value}", d.skull, d.key));
    }
    Ok(())
}

/// The source path a set named `slug` is saved at in a package.
pub fn source_of(slug: &str) -> String {
    format!("{DIR}/{slug}.{EXT}")
}

/// Whether a package file is a skull set's.
pub fn is_source(path: &str) -> bool {
    path.starts_with(&format!("{DIR}/")) && path.ends_with(&format!(".{EXT}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_round_trips_and_writes_only_moved_dials() {
        let mut s = SkullSet::new("Hard landing");
        s.set_on("fall_damage", true).unwrap();
        s.set_on("iron", true).unwrap();
        assert_eq!(s.on, ["iron", "fall_damage"], "kept in engine order");
        s.set_value("fall_damage", "fall_safe", 2.0).unwrap();
        s.set_value("low_gravity", "gravity_scale", 0.5).unwrap();
        let text = s.to_text().unwrap();
        assert!(text.contains("[tuning.fall_damage]"), "{text}");
        assert!(!text.contains("low_gravity"), "a default is not written: {text}");
        let back = SkullSet::parse(&text).unwrap();
        assert_eq!(back, s);
        assert_eq!(back.value("fall_damage", "fall_safe"), Some(2.0));
        assert_eq!(back.value("fall_damage", "fall_damage_per_speed"), Some(0.3));
        s.set_value("fall_damage", "fall_safe", 3.0).unwrap();
        assert!(s.tuning.is_empty(), "back at its default, the dial leaves the file");
        s.set_on("iron", false).unwrap();
        assert_eq!(s.on, ["fall_damage"]);
    }

    #[test]
    fn a_bad_set_is_refused_by_name() {
        let refused = |text: &str| SkullSet::parse(text).unwrap_err().0;
        assert!(refused("format = 2\nname = \"x\"").contains("format 2"));
        assert!(refused("format = 1\nname = \"\"").contains("name"));
        assert!(refused("format = 1\nname = \"x\"\non = [\"flight\"]").contains("flight"));
        assert!(refused("format = 1\nname = \"x\"\non = [\"iron\", \"iron\"]").contains("twice"));
        assert!(refused("format = 1\nname = \"x\"\n[tuning.iron]\nx = 1.0").contains("no dial"));
        assert!(refused("format = 1\nname = \"x\"\n[tuning.low_gravity]\ngravity_scale = 2.0").contains("0.1 to 0.9"));
        assert!(refused("format = 1\nname = \"x\"\n[tuning.unlimited_grenades]\ngrenade_cap = 2.5").contains("whole"));
        assert!(refused("format = 1\nname = \"x\"\ncolour = 1").contains("colour"));
        let mut s = SkullSet::new("x");
        assert!(s.set_on("nope", true).is_err());
        assert!(s.set_value("acrophobia", "fly_speed", 0.0).is_err());
    }

    #[test]
    fn every_dial_names_one_of_our_skulls_and_its_default_is_in_range() {
        for d in DIALS {
            let at = KEYS.iter().position(|k| *k == d.skull).unwrap();
            assert!(at >= RETAIL, "{} is ours", d.skull);
            assert!(d.min <= d.default && d.default <= d.max, "{}.{}", d.skull, d.key);
        }
        assert_eq!(source_of("hard"), "skulls/hard.skulls.toml");
        assert!(is_source("skulls/hard.skulls.toml"));
        assert!(!is_source("data/hard.toml"));
    }
}
