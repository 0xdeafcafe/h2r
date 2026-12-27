//! What a material is a picture of.

use serde::{Deserialize, Serialize};

/// What a material is a picture of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Grass,
    Dirt,
    Sand,
    Snow,
    Rock,
    ForerunnerFloor,
    ForerunnerWall,
}

impl Kind {
    /// What it is called in a sentence.
    pub fn words(self) -> &'static str {
        match self {
            Kind::Grass => "grass",
            Kind::Dirt => "dirt",
            Kind::Sand => "sand",
            Kind::Snow => "snow",
            Kind::Rock => "rock",
            Kind::ForerunnerFloor => "Forerunner floor",
            Kind::ForerunnerWall => "Forerunner wall",
        }
    }

    /// What a name says it is: a material's tag path, or the name of the
    /// surface the game gives it (`tough_terrain_sand`). The end of a path
    /// counts before its folders. `None` when it does not say; many ground
    /// materials are called no more than "ground".
    pub fn of(name: &str) -> Option<Kind> {
        let name = name.to_ascii_lowercase();
        let words = |part: &str| -> Vec<String> {
            part.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_owned).collect()
        };
        let starts = |w: &str, list: &[&str]| list.iter().any(|l| w.starts_with(l));
        if name.contains("forerunner") {
            let all = words(&name);
            if all.iter().any(|w| starts(w, &["floor", "tile", "plate"])) {
                return Some(Kind::ForerunnerFloor);
            }
            if all.iter().any(|w| starts(w, &["wall", "panel", "metal", "trim"])) {
                return Some(Kind::ForerunnerWall);
            }
        }
        name.rsplit(['/', '\\', ':']).find_map(|part| {
            words(part).iter().find_map(|w| match w.as_str() {
                // Words that only begin like one of those below.
                "sandstone" => Some(Kind::Rock),
                w if starts(w, &["rocket", "dirty", "frosted"]) => None,
                w if starts(w, &["grass", "moss", "lawn", "turf"]) => Some(Kind::Grass),
                w if starts(w, &["dirt", "mud", "soil"]) => Some(Kind::Dirt),
                w if starts(w, &["sand", "beach", "dune"]) => Some(Kind::Sand),
                w if starts(w, &["snow", "frost"]) || w == "ice" => Some(Kind::Snow),
                w if starts(w, &["rock", "stone", "cliff", "granite", "boulder"]) => Some(Kind::Rock),
                _ => None,
            })
        })
    }
}
