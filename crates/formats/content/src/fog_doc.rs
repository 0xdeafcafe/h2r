//! The fog document (docs/tools/scenario-edit/fog-document.md): a level's own
//! air, and the one mist that lies over it up to a height, in a package. A
//! `fog` item names one, `levels/<map>.fog.toml`.
//!
//! ```toml
//! version = 1
//! map = "example"
//! scenario = 'scnr:scenarios\test\example'
//!
//! [air.near]
//! colour = [0.35, 0.24, 0.22]
//! starts = 12.0
//! full = 190.0
//! thickest = 0.8
//!
//! [mist]
//! height = 1.5
//! colour = [0.4, 0.58, 0.29]
//! thickest = 0.85
//! sight = 9.0
//! deep = 2.0
//!
//! [mist.sheets]
//! like = 'fpch:scenarios\test\example\drift'
//! amount = 0.4
//! far = 20.0
//! speed = 0.5
//! ```
//!
//! Every number is one the game's own `sky ` and `fog ` tags hold.
use serde::{Deserialize, Serialize};

/// The version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// What a fog document's file name ends in.
pub const SUFFIX: &str = ".fog.toml";
/// How the tag drifting sheets are like starts.
pub const DRIFTS: &str = "fpch:";

/// Where a package keeps the document of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{}{SUFFIX}", map.to_ascii_lowercase())
}

/// Fog by distance: none up to `starts`, `thickest` from `full` on.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AirFog {
    /// As a screen shows it, 0 to 1: the game has no fog brighter than
    /// white.
    pub colour: [f32; 3],
    /// World units.
    pub starts: f32,
    pub full: f32,
    /// How much it hides, 0 to 1.
    pub thickest: f32,
}

/// The fog of the air, in place of the two the level's sky has. With neither
/// the air is clear.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelAir {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<AirFog>,
    /// A second one, which lies over the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beyond: Option<AirFog>,
}

/// Mist over a whole level: everything lower than a height is in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelMist {
    /// It lies up to here, in world units.
    pub height: f32,
    /// As [`AirFog::colour`].
    pub colour: [f32; 3],
    /// How much it hides at the most, 0 to 1.
    pub thickest: f32,
    /// How far one sees in it, in world units.
    pub sight: f32,
    /// How far under its height it is whole; it thins out from there up.
    pub deep: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheets: Option<DriftSheets>,
}

/// Torn sheets that drift by an eye in the mist.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DriftSheets {
    /// The map's own drifting fog they have the look of, `fpch:<tag path>`.
    pub like: String,
    /// How much they hide, 0 to 1.
    pub amount: f32,
    /// How far off they are whole, in world units.
    pub far: f32,
    /// How fast they go, in world units a second.
    pub speed: f32,
}

/// A level's own fog. What is `None` is as the level has it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelFog {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub air: Option<LevelAir>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mist: Option<LevelMist>,
}

/// A number of the document: its name, what it is and how far it goes.
type Held = (&'static str, f32, f32, f32);

fn colour(c: [f32; 3]) -> [Held; 3] {
    [
        ("red", c[0], 0.0, 1.0),
        ("green", c[1], 0.0, 1.0),
        ("blue", c[2], 0.0, 1.0),
    ]
}

impl AirFog {
    fn held(&self) -> Vec<Held> {
        let mut out = colour(self.colour).to_vec();
        out.extend([
            ("starts", self.starts, 0.0, 1e5),
            ("full", self.full, 0.01, 1e5),
            ("thickest", self.thickest, 0.0, 1.0),
        ]);
        out
    }

    fn numbers(&mut self) -> Vec<&mut f32> {
        let mut out: Vec<&mut f32> = self.colour.iter_mut().collect();
        out.extend([&mut self.starts, &mut self.full, &mut self.thickest]);
        out
    }
}

impl LevelMist {
    fn held(&self) -> Vec<Held> {
        let mut out = colour(self.colour).to_vec();
        out.extend([
            ("height", self.height, -1e5, 1e5),
            ("thickest", self.thickest, 0.0, 1.0),
            ("sight", self.sight, 0.1, 1e4),
            ("deep", self.deep, 0.01, 1e3),
        ]);
        if let Some(s) = &self.sheets {
            out.extend([
                ("sheets' amount", s.amount, 0.0, 1.0),
                ("sheets' far", s.far, 0.1, 1e4),
                ("sheets' speed", s.speed, 0.0, 100.0),
            ]);
        }
        out
    }

    fn numbers(&mut self) -> Vec<&mut f32> {
        let mut out: Vec<&mut f32> = self.colour.iter_mut().collect();
        out.extend([
            &mut self.height,
            &mut self.thickest,
            &mut self.sight,
            &mut self.deep,
        ]);
        if let Some(s) = &mut self.sheets {
            out.extend([&mut s.amount, &mut s.far, &mut s.speed]);
        }
        out
    }
}

impl LevelFog {
    /// The level's fog is all its own.
    pub fn is_empty(&self) -> bool {
        self.air.is_none() && self.mist.is_none()
    }

    /// It as the file keeps it: every number to a thousandth.
    #[must_use]
    pub fn rounded(mut self) -> Self {
        let air = self.air.iter_mut().flat_map(|a| [&mut a.near, &mut a.beyond]);
        let mut numbers: Vec<&mut f32> = air.flatten().flat_map(AirFog::numbers).collect();
        numbers.extend(self.mist.iter_mut().flat_map(LevelMist::numbers));
        for v in numbers {
            *v = (*v * 1000.0).round() / 1000.0 + 0.0;
        }
        self
    }

    /// Why it cannot be built, in words for the author.
    pub fn problem(&self) -> Option<String> {
        let air = self.air.iter().flat_map(|a| [(&a.near, "fog"), (&a.beyond, "fog further off")]);
        let mut parts: Vec<(&str, Vec<Held>)> = air
            .filter_map(|(fog, name)| Some((name, fog.as_ref()?.held())))
            .collect();
        parts.extend(self.mist.iter().map(|m| ("mist", m.held())));
        for (part, held) in parts {
            // Something that is no number is in no range.
            let out = held.into_iter().find(|(_, v, lo, hi)| !(*lo..=*hi).contains(v));
            if let Some((what, v, lo, hi)) = out {
                return Some(format!("the {part}'s {what} is {v}, and goes from {lo} to {hi}"));
            }
        }
        let fogs = self.air.iter().flat_map(|a| [&a.near, &a.beyond]).flatten();
        if let Some(f) = fogs.into_iter().find(|f| f.full <= f.starts) {
            return Some(format!(
                "a fog starts {} off and is full at {}, which is no further",
                f.starts, f.full
            ));
        }
        let like = &self.mist.as_ref()?.sheets.as_ref()?.like;
        (!like.starts_with(DRIFTS) || like.len() == DRIFTS.len())
            .then(|| format!("{like:?} is no drifting fog: {DRIFTS}<path>"))
    }
}

/// A fog document.
#[derive(Clone, Debug, PartialEq)]
pub struct FogDoc {
    /// The map it is for, as the disc names its file.
    pub map: String,
    /// The map's scenario, `scnr:<tag path>`.
    pub scenario: String,
    pub fog: LevelFog,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    map: String,
    scenario: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    air: Option<LevelAir>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mist: Option<LevelMist>,
}

impl FogDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        /// The version alone, so a newer document is named as one.
        #[derive(Deserialize)]
        struct Newer {
            version: u32,
        }
        let found = toml::from_str::<Newer>(text).map_err(|e| e.message().to_owned())?;
        if found.version > VERSION {
            return Err(format!(
                "the fog document is version {}: this build reads up to {VERSION}",
                found.version
            ));
        }
        let read: Written = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        let fog = LevelFog {
            air: read.air,
            mist: read.mist,
        };
        match fog.problem() {
            Some(why) => Err(why),
            None => Ok(Self {
                map: read.map,
                scenario: read.scenario,
                fog,
            }),
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        if let Some(why) = self.fog.problem() {
            return Err(why);
        }
        toml::to_string(&Written {
            version: VERSION,
            map: self.map.clone(),
            scenario: self.scenario.clone(),
            air: self.fog.air.clone(),
            mist: self.fog.mist.clone(),
        })
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> FogDoc {
        let near = AirFog {
            colour: [0.35, 0.24, 0.22],
            starts: 12.0,
            full: 190.0,
            thickest: 0.8,
        };
        let mist = LevelMist {
            height: 1.0 / 3.0,
            colour: [0.4, 0.58, 0.29],
            thickest: 0.85,
            sight: 9.0,
            deep: 2.0,
            sheets: Some(DriftSheets {
                like: r"fpch:drift".into(),
                amount: 0.4,
                far: 20.0,
                speed: 0.5,
            }),
        };
        FogDoc {
            map: "example".into(),
            scenario: r"scnr:scenarios\test\example".into(),
            fog: LevelFog {
                air: Some(LevelAir {
                    near: Some(near),
                    beyond: None,
                }),
                mist: Some(mist),
            }
            .rounded(),
        }
    }

    #[test]
    fn a_level_s_fog_reads_back_as_it_was_saved() {
        let mut doc = doc();
        assert_eq!(doc.fog.mist.as_ref().unwrap().height, 0.333);
        assert_eq!(FogDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        // Clear air is not the level's own air.
        doc.fog = LevelFog {
            air: Some(LevelAir::default()),
            mist: None,
        };
        let text = doc.to_toml().unwrap();
        assert!(!text.contains("mist"), "{text}");
        assert_eq!(FogDoc::parse(&text).unwrap(), doc);
        assert!(!doc.fog.is_empty() && LevelFog::default().is_empty());
    }

    #[test]
    fn what_the_game_does_not_hold_is_refused_by_name() {
        let refuse = |change: &dyn Fn(&mut LevelAir, &mut LevelMist), why: &str| {
            let mut doc = doc();
            change(doc.fog.air.as_mut().unwrap(), doc.fog.mist.as_mut().unwrap());
            let said = doc.to_toml().unwrap_err();
            assert!(said.contains(why), "{said}");
        };
        refuse(&|_, m| m.colour[1] = 1.5, "mist's green is 1.5");
        refuse(&|_, m| m.sight = f32::NAN, "sight");
        refuse(&|a, _| a.near.as_mut().unwrap().full = 12.0, "no further");
        refuse(
            &|_, m| m.sheets.as_mut().unwrap().like = "bitm:x".into(),
            "no drifting fog",
        );
        let newer = doc().to_toml().unwrap().replace("version = 1", "version = 2");
        assert!(FogDoc::parse(&newer).unwrap_err().contains("reads up to 1"));
    }
}
