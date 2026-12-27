//! The mist document (docs/tools/scenario-edit/mist-document.md): the one
//! mist that lies over a whole level up to a height, in a package. A `mist`
//! item names one, `levels/<map>.mist.toml`.
//!
//! ```toml
//! version = 1
//! map = "example"
//! scenario = 'scnr:scenarios\test\example'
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
//! Every number is one the game's own `fog ` tag holds.
use serde::{Deserialize, Serialize};

/// The version this build writes, and the newest it reads.
pub const VERSION: u32 = 1;
/// What a mist document's file name ends in.
pub const SUFFIX: &str = ".mist.toml";
/// How the tag drifting sheets are like starts.
pub const DRIFTS: &str = "fpch:";

/// Where a package keeps the document of `map`.
pub fn file(map: &str) -> String {
    format!("levels/{}{SUFFIX}", map.to_ascii_lowercase())
}

/// Mist over a whole level: everything lower than a height is in it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LevelMist {
    /// It lies up to here, in world units.
    pub height: f32,
    /// As a screen shows it, 0 to 1: the game has no fog brighter than
    /// white.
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

impl LevelMist {
    /// The mist as the file keeps it: to a millimetre or so, and a colour to
    /// what a screen shows.
    #[must_use]
    pub fn rounded(mut self) -> Self {
        fn to(v: &mut f32) {
            *v = (*v * 1000.0).round() / 1000.0 + 0.0;
        }
        self.colour.iter_mut().for_each(to);
        for v in [
            &mut self.height,
            &mut self.thickest,
            &mut self.sight,
            &mut self.deep,
        ] {
            to(v);
        }
        if let Some(s) = &mut self.sheets {
            for v in [&mut s.amount, &mut s.far, &mut s.speed] {
                to(v);
            }
        }
        self
    }

    /// Why it cannot be built, in words for the author.
    pub fn problem(&self) -> Option<String> {
        let ranges = [
            ("height", self.height, -1e5, 1e5),
            ("red", self.colour[0], 0.0, 1.0),
            ("green", self.colour[1], 0.0, 1.0),
            ("blue", self.colour[2], 0.0, 1.0),
            ("thickest", self.thickest, 0.0, 1.0),
            ("sight", self.sight, 0.1, 1e4),
            ("deep", self.deep, 0.01, 1e3),
        ];
        let sheets = self.sheets.iter().flat_map(|s| {
            [
                ("sheets' amount", s.amount, 0.0, 1.0),
                ("sheets' far", s.far, 0.1, 1e4),
                ("sheets' speed", s.speed, 0.0, 100.0),
            ]
        });
        // Something that is no number is in no range.
        let out = ranges
            .into_iter()
            .chain(sheets)
            .find(|(_, v, lo, hi)| !(*lo..=*hi).contains(v));
        if let Some((what, v, lo, hi)) = out {
            return Some(format!(
                "the mist's {what} is {v}, and goes from {lo} to {hi}"
            ));
        }
        let like = &self.sheets.as_ref()?.like;
        (!like.starts_with(DRIFTS) || like.len() == DRIFTS.len())
            .then(|| format!("{like:?} is no drifting fog: {DRIFTS}<path>"))
    }
}

/// A mist document.
#[derive(Clone, Debug, PartialEq)]
pub struct MistDoc {
    /// The map it is for, as the disc names its file.
    pub map: String,
    /// The map's scenario, `scnr:<tag path>`.
    pub scenario: String,
    pub mist: LevelMist,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    version: u32,
    map: String,
    scenario: String,
    mist: LevelMist,
}

impl MistDoc {
    pub fn parse(text: &str) -> Result<Self, String> {
        /// The version alone, so a newer document is named as one.
        #[derive(Deserialize)]
        struct Newer {
            version: u32,
        }
        let found = toml::from_str::<Newer>(text).map_err(|e| e.message().to_owned())?;
        if found.version > VERSION {
            return Err(format!(
                "the mist document is version {}: this build reads up to {VERSION}",
                found.version
            ));
        }
        let read: Written = toml::from_str(text).map_err(|e| e.message().to_owned())?;
        match read.mist.problem() {
            Some(why) => Err(why),
            None => Ok(Self {
                map: read.map,
                scenario: read.scenario,
                mist: read.mist,
            }),
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        if let Some(why) = self.mist.problem() {
            return Err(why);
        }
        toml::to_string(&Written {
            version: VERSION,
            map: self.map.clone(),
            scenario: self.scenario.clone(),
            mist: self.mist.clone(),
        })
        .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc() -> MistDoc {
        MistDoc {
            map: "example".into(),
            scenario: r"scnr:scenarios\test\example".into(),
            mist: LevelMist {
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
            }
            .rounded(),
        }
    }

    #[test]
    fn a_mist_reads_back_as_it_was_saved() {
        let mut doc = doc();
        assert_eq!(doc.mist.height, 0.333);
        assert_eq!(MistDoc::parse(&doc.to_toml().unwrap()).unwrap(), doc);
        doc.mist.sheets = None;
        let text = doc.to_toml().unwrap();
        assert!(!text.contains("sheets"), "{text}");
        assert_eq!(MistDoc::parse(&text).unwrap(), doc);
    }

    #[test]
    fn what_the_game_does_not_hold_is_refused_by_name() {
        let refuse = |change: &dyn Fn(&mut LevelMist), why: &str| {
            let mut doc = doc();
            change(&mut doc.mist);
            let said = doc.to_toml().unwrap_err();
            assert!(said.contains(why), "{said}");
        };
        refuse(&|m| m.colour[1] = 1.5, "green is 1.5");
        refuse(&|m| m.sight = f32::NAN, "sight");
        refuse(
            &|m| m.sheets.as_mut().unwrap().like = "bitm:x".into(),
            "no drifting fog",
        );
        let newer = doc()
            .to_toml()
            .unwrap()
            .replace("version = 1", "version = 2");
        assert!(
            MistDoc::parse(&newer)
                .unwrap_err()
                .contains("reads up to 1")
        );
    }
}
