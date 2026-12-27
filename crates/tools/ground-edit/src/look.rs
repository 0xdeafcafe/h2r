//! Starting looks: a whole set of materials and rules in one go.
//!
//! A look is a list of kinds of material and the rules each is laid by, and
//! the sort of country they come from. Its materials are the disc's own
//! levels' ground and cliffs ([`Look::offers`], [`crate::materials`]), or
//! what the caller lists ([`Offer`]); a look uses nothing else. When the list
//! lacks one the look cannot do without, it is refused, saying so; one it can
//! is left out, and named.

use serde::{Deserialize, Serialize};

use crate::materials::{Biome, SOURCES};
use crate::paint::{Paint, Repaint};
use crate::rules::{By, Rule, When};
use crate::sheet::Ground;
use crate::{Result, bad};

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

/// A material there is.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// As the running game names it.
    pub name: String,
    /// What it is, when the caller knows: from a role the level names, or
    /// from the surface the game gives the material. [`Kind::of`] its name
    /// when not given.
    #[serde(default)]
    pub kind: Option<Kind>,
}

impl Offer {
    pub fn new(name: impl Into<String>) -> Offer {
        Offer { name: name.into(), kind: None }
    }

    pub fn kind(&self) -> Option<Kind> {
        self.kind.or_else(|| Kind::of(&self.name))
    }
}

/// A set of materials and rules to start from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Look {
    /// Grass, worn to dirt on banks and in hollows, sand at the water, rock
    /// where it is steep.
    GrassAndRock,
    /// The same, of Delta Halo's grass, dirt, beach and cliffs.
    Island,
    /// Sand, with dirt in hollows and rock where it is steep.
    Sand,
    /// The same, of a dry canyon's sand and red cliffs.
    Desert,
    /// Snow, thin on banks and ridges, off the rock where it is steep.
    Snow,
    /// Clean Forerunner floor, with dirt gathered in hollows and wall
    /// material where it is steep.
    ForerunnerFloor,
}

/// What a [`Look`] comes to on one level.
#[derive(Clone, Debug, PartialEq)]
pub struct Dress {
    /// For [`crate::Op::Paint`]. It changes the materials and rules; hand
    /// paint stays where it is, in the new material of its kind, or in the
    /// bottom one when there is none.
    pub paint: Repaint,
    /// What the look would also use and the level does not have.
    pub missing: Vec<Kind>,
}

fn band(by: By, from: Option<f32>, to: Option<f32>, soft: f32) -> When {
    When { by, from, to, soft }
}

fn over(by: By, from: f32, soft: f32) -> When {
    band(by, Some(from), None, soft)
}

fn under(by: By, to: f32, soft: f32) -> When {
    band(by, None, Some(to), soft)
}

/// A rule whose material is filled in once it is picked.
fn lay(strength: f32, ragged: f32, when: When) -> Rule {
    Rule { strength, ragged, ..Rule::new(0, vec![when]) }
}

impl Look {
    pub const ALL: [Look; 6] =
        [Look::GrassAndRock, Look::Island, Look::Sand, Look::Desert, Look::Snow, Look::ForerunnerFloor];

    /// The country its materials come from first.
    pub fn biome(self) -> Biome {
        match self {
            Look::GrassAndRock | Look::ForerunnerFloor => Biome::Valley,
            Look::Island => Biome::Island,
            Look::Sand => Biome::Coast,
            Look::Desert => Biome::Desert,
            Look::Snow => Biome::Snow,
        }
    }

    /// The listed materials in the order the look picks from them: its own
    /// country's before the rest. The Forerunner ones are the starter set's
    /// (content/blockout/materials.yaml).
    pub fn offers(self) -> Vec<Offer> {
        let mut land: Vec<_> = SOURCES.iter().collect();
        // Stable: within a country the list's order stands.
        land.sort_by_key(|s| s.biome != self.biome());
        land.into_iter()
            .map(|s| Offer { name: s.name(), kind: Some(s.kind) })
            .chain(["starter/forerunner_floor", "starter/forerunner_wall"].map(Offer::new))
            .collect()
    }

    /// The kinds, from the bottom up; whether it needs each; the rules of
    /// each.
    fn layers(self) -> Vec<(Kind, bool, Vec<Rule>)> {
        let hollow = |reach: f32, by: f32| under(By::Curve { reach }, -by, by);
        let ridge = |reach: f32, by: f32| over(By::Curve { reach }, by, by);
        let steep = |degrees: f32, soft: f32| over(By::Slope, degrees, soft);
        match self {
            Look::GrassAndRock | Look::Island => vec![
                (Kind::Grass, true, vec![]),
                (Kind::Dirt, false, vec![lay(0.6, 0.8, steep(27.0, 12.0)), lay(0.8, 0.6, hollow(3.0, 0.3))]),
                (Kind::Sand, false, vec![lay(1.0, 0.6, under(By::Water, 2.0, 3.0))]),
                (Kind::Rock, true, vec![lay(1.0, 0.5, steep(40.0, 8.0))]),
            ],
            Look::Sand | Look::Desert => vec![
                (Kind::Sand, true, vec![]),
                (Kind::Dirt, false, vec![lay(0.5, 0.8, hollow(4.0, 0.4))]),
                (Kind::Rock, false, vec![lay(1.0, 0.5, steep(37.0, 8.0))]),
            ],
            Look::Snow => vec![
                (Kind::Snow, true, vec![]),
                (Kind::Dirt, false, vec![lay(0.5, 0.8, steep(30.0, 12.0))]),
                (Kind::Rock, false, vec![lay(0.6, 0.8, ridge(2.0, 0.5)), lay(1.0, 0.5, steep(42.0, 8.0))]),
            ],
            Look::ForerunnerFloor => vec![
                (Kind::ForerunnerFloor, true, vec![]),
                (Kind::Dirt, false, vec![lay(0.5, 0.8, hollow(2.0, 0.2))]),
                (Kind::ForerunnerWall, false, vec![lay(1.0, 0.0, steep(45.0, 4.0))]),
            ],
        }
    }

    /// The look made of `offers`. Of two materials of a kind it takes the
    /// first.
    pub fn dress(self, ground: &Ground, offers: &[Offer]) -> Result<Dress> {
        let pick = |kind: Kind| offers.iter().find(|o| o.kind() == Some(kind));
        let mut paint = Paint { materials: Vec::new(), rules: Vec::new() };
        let mut kinds = Vec::new();
        let mut missing = Vec::new();
        for (kind, needed, rules) in self.layers() {
            let Some(offer) = pick(kind) else {
                if needed {
                    return Err(bad("look", format!("there is no {} material", kind.words())));
                }
                missing.push(kind);
                continue;
            };
            let material = paint.materials.len();
            paint.materials.push(crate::Material::new(offer.name.clone()));
            paint.rules.extend(rules.into_iter().map(|r| Rule { material, ..r }));
            kinds.push(kind);
        }
        // Hand paint goes on, in the nearest thing the new look has.
        let known = |name: &str| offers.iter().find(|o| o.name == name).map_or_else(|| Kind::of(name), Offer::kind);
        let swap = ground
            .paint()
            .materials
            .iter()
            .filter(|m| paint.find(&m.name).is_none())
            .map(|m| {
                let to = known(&m.name).and_then(|k| kinds.iter().position(|&n| n == k)).unwrap_or(0);
                [m.name.clone(), paint.materials[to].name.clone()]
            })
            .collect();
        Ok(Dress { paint: Repaint { paint, swap }, missing })
    }
}
