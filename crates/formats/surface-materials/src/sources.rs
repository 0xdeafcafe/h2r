//! What a ground can be made of: the ground and the cliffs of the disc's own
//! levels, by kind and by the sort of country they come from.
//!
//! Every entry is a shader a level's own land is drawn with, named by its tag
//! path and the map that holds it. No picture of a disc is here. Nothing a
//! level scatters over its land, stands on it or draws in the air is listed:
//! a plant's shader is called grass as well, and a hill made of it is a hill
//! of cut-out leaves.
//!
//! ```text
//! one ground shader (coag_ground)
//!   base picture    laid once over the whole level: colour, and in its alpha
//!     │             which of the pictures below shows
//!     ├─ first      grass, many times over      -> coagulation_grass
//!     └─ second     pebbles and dirt, likewise  -> coagulation_dirt
//! ```
//!
//! So one shader can be two or three materials here, told apart by [`Part`].
//! How large a picture lies is not in this list: it is measured on the
//! level's own geometry when the material is read
//! (`crate::ground::laid`).

use crate::kind::Kind;

/// The start of a listed material's name, as a ground and the running game
/// name it: `ground/coagulation_grass`.
pub const PREFIX: &str = "ground/";

/// The sort of country a level's land is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Biome {
    /// Grass, dirt and grey cliffs.
    Valley,
    /// Beaches and the land behind them.
    Coast,
    /// Delta Halo: moss, wet stone and scrub.
    Island,
    /// Dry sand and red cliffs.
    Desert,
    /// Snow and dark rock.
    Snow,
    /// Bare stone.
    Barren,
}

impl Biome {
    pub const ALL: [Biome; 6] = [Biome::Valley, Biome::Coast, Biome::Island, Biome::Desert, Biome::Snow, Biome::Barren];

    /// What it is called on a page.
    pub fn words(self) -> &'static str {
        match self {
            Biome::Valley => "Valley",
            Biome::Coast => "Coast",
            Biome::Island => "Island",
            Biome::Desert => "Desert",
            Biome::Snow => "Snow",
            Biome::Barren => "Bare rock",
        }
    }
}

/// Which of a shader's pictures the material is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    /// All of them, multiplied: a shader that blends nothing.
    Whole,
    /// The one of its blended pictures at this place, from 0.
    Blended(usize),
}

/// One thing a ground can be made of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// After [`PREFIX`].
    pub id: &'static str,
    /// What it is called on a page.
    pub title: &'static str,
    pub kind: Kind,
    pub biome: Biome,
    /// The map that holds the shader, as its file is named.
    pub map: &'static str,
    /// The `shad` tag's path.
    pub shader: &'static str,
    pub part: Part,
}

impl Source {
    /// As a ground and the running game name it.
    pub fn name(&self) -> String {
        format!("{PREFIX}{}", self.id)
    }
}

macro_rules! sources {
    ($($id:literal $title:literal $kind:ident $biome:ident $map:literal $shader:literal $part:expr;)*) => {
        &[$(Source {
            id: $id, title: $title, kind: Kind::$kind, biome: Biome::$biome, map: $map,
            shader: concat!("scenarios\\shaders\\", $shader), part: $part,
        }),*]
    };
}

use Part::{Blended, Whole};

/// The list. Of two of a kind in one [`Biome`] the first is the one a look
/// takes.
pub const SOURCES: &[Source] = sources![
    "coagulation_grass" "Coagulation grass" Grass Valley "coagulation" "multi\\halo\\coagulation\\coag_ground" Blended(0);
    "coagulation_dirt" "Coagulation dirt" Dirt Valley "coagulation" "multi\\halo\\coagulation\\coag_ground" Blended(1);
    "coagulation_cliff" "Coagulation cliff" Rock Valley "coagulation" "multi\\halo\\coagulation\\blood_cliffs" Whole;
    "coagulation_rock" "Coagulation rock" Rock Valley "coagulation" "multi\\halo\\coagulation\\coag_rocks" Whole;
    "beaver_creek_grass" "Beaver Creek grass" Grass Valley "beavercreek" "multi\\halo\\beavercreek\\beavercreek_ground" Blended(0);
    "beaver_creek_sand" "Beaver Creek sand" Sand Valley "beavercreek" "multi\\halo\\beavercreek\\beavercreek_ground" Blended(1);
    "beaver_creek_cliff" "Beaver Creek cliff" Rock Valley "beavercreek" "multi\\halo\\beavercreek\\beavercreek_cliff_unwrapped" Blended(0);
    "metropolis_grass" "Metropolis park grass" Grass Valley "03b_newmombasa" "solo\\earthcity\\park_terrain" Blended(1);
    "metropolis_dirt" "Metropolis park dirt" Dirt Valley "03b_newmombasa" "solo\\earthcity\\park_terrain" Blended(0);
    "metropolis_cliff" "Metropolis park cliff" Rock Valley "03b_newmombasa" "solo\\earthcity\\park_cliff" Blended(0);

    "zanzibar_sand" "Zanzibar sand" Sand Coast "zanzibar" "multi\\zanzibar\\zanzibar_ground_beach" Blended(0);
    "zanzibar_dirt" "Zanzibar dirt" Dirt Coast "zanzibar" "multi\\zanzibar\\zanzibar_ground_dirt" Blended(0);
    "zanzibar_grass" "Zanzibar grass" Grass Coast "zanzibar" "multi\\zanzibar\\zanzibar_ground_dirt" Blended(1);
    "zanzibar_cliff" "Zanzibar cliff" Rock Coast "zanzibar" "multi\\zanzibar\\zanzibar_cliff1" Blended(0);
    "old_mombasa_sand" "Old Mombasa sand" Sand Coast "03a_oldmombasa" "solo\\earthcity\\beach_sanddry" Blended(2);
    "headlong_dirt" "Headlong dirt" Dirt Coast "headlong" "multi\\headlong\\headlong_ground" Blended(0);

    "delta_grass" "Delta Halo grass" Grass Island "05a_deltaapproach" "solo\\deltatemple\\ground_bridge" Blended(0);
    "delta_moss" "Delta Halo moss" Grass Island "05a_deltaapproach" "solo\\deltatemple\\ground_moss_a" Whole;
    "delta_scrub" "Delta Halo scrub" Grass Island "08a_deltacliffs" "solo\\deltacontrolroom\\skirun_ground" Blended(1);
    "delta_dirt" "Delta Halo dirt" Dirt Island "05a_deltaapproach" "solo\\deltatemple\\ground_bridge" Blended(1);
    "delta_pebbles" "Delta Halo pebbles" Dirt Island "08a_deltacliffs" "solo\\deltacontrolroom\\skirun_ground" Blended(0);
    "delta_beach" "Delta Halo beach" Sand Island "08a_deltacliffs" "solo\\deltacontrolroom\\beach_ground" Blended(0);
    "delta_cliff" "Delta Halo cliff" Rock Island "05a_deltaapproach" "solo\\deltatemple\\cliff_walls" Whole;
    "delta_granite" "Delta Halo mossy granite" Rock Island "05a_deltaapproach" "solo\\deltatemple\\granite_mossy" Whole;
    "delta_slate" "Delta Halo slate" Rock Island "05a_deltaapproach" "solo\\deltatemple\\ground_bridge" Blended(2);
    "delta_sea_cliff" "Delta Halo sea cliff" Rock Island "08a_deltacliffs" "solo\\deltacontrolroom\\kidney_rock" Blended(0);

    "burial_mounds_sand" "Burial Mounds sand" Sand Desert "burial_mounds" "multi\\burial_mounds\\mounds_ground" Blended(1);
    "burial_mounds_dirt" "Burial Mounds dirt" Dirt Desert "burial_mounds" "multi\\burial_mounds\\mounds_ground" Blended(0);
    "burial_mounds_cliff" "Burial Mounds cliff" Rock Desert "burial_mounds" "multi\\burial_mounds\\cliff_color" Whole;

    "sentinel_snow" "Quarantine Zone snow" Snow Snow "06b_floodzone" "solo\\sentinelhq\\b_hires_snow" Blended(0);
    "lockout_snow" "Lockout snow" Snow Snow "lockout" "multi\\lockout\\snow_drifts" Whole;
    "sentinel_rock" "Quarantine Zone rock" Rock Snow "06b_floodzone" "solo\\sentinelhq\\b_hires_cliff" Blended(1);
    "lockout_rock" "Lockout rock" Rock Snow "lockout" "multi\\lockout\\cliff_rock_snow" Blended(0);

    "waterworks_ground" "Waterworks ground" Dirt Barren "waterworks" "multi\\waterworks\\waterworks_ground" Whole;
    "waterworks_cliff" "Waterworks cliff" Rock Barren "waterworks" "multi\\waterworks\\waterworks_cliff_a" Whole;
    "ascension_ground" "Ascension ground" Dirt Barren "ascension" "multi\\ascension\\ascension_groundbig1" Blended(0);
    "ascension_cliff" "Ascension cliff" Rock Barren "ascension" "multi\\ascension\\ascension_cliff_unwrapped" Blended(0);
];

/// The listed material `name` is ([`Source::name`]).
pub fn source(name: &str) -> Option<&'static Source> {
    let id = crate::lay::read(name).0.strip_prefix(PREFIX)?;
    SOURCES.iter().find(|s| s.id == id)
}

/// The best of `kind` for a ground in `biome`: the first of that country,
/// or the first there is.
pub fn best(kind: Kind, biome: Biome) -> Option<&'static Source> {
    let of = || SOURCES.iter().filter(|s| s.kind == kind);
    of().find(|s| s.biome == biome).or_else(|| of().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_source_is_listed_once_under_its_own_name() {
        for (i, s) in SOURCES.iter().enumerate() {
            assert!(s.id.bytes().all(|b| b.is_ascii_lowercase() || b == b'_'), "{}", s.id);
            assert!(SOURCES[..i].iter().all(|o| o.id != s.id && o.title != s.title), "{}", s.id);
            assert!(SOURCES[..i].iter().all(|o| (o.shader, o.part) != (s.shader, s.part)), "{}", s.id);
            assert_eq!(source(&s.name()), Some(s));
            // A patch holds a name of at most 128 letters.
            assert!(s.name().len() <= 64);
        }
        assert_eq!(source("ground/nothing"), None);
        assert_eq!(source("coagulation_grass"), None);
        assert_eq!(source("starter/human_floor"), None);
    }

    #[test]
    fn a_ground_is_never_made_of_what_only_stands_on_it() {
        for s in SOURCES {
            let path = s.shader;
            assert!(
                path.starts_with("scenarios\\shaders\\multi\\") || path.starts_with("scenarios\\shaders\\solo\\"),
                "{path}"
            );
            for no in ["decorators", "effects", "objects", "foliage", "tree"] {
                assert!(!path.contains(no), "{path}");
            }
        }
    }

    #[test]
    fn each_country_has_its_ground_and_its_cliffs() {
        for biome in Biome::ALL {
            let has = |f: &dyn Fn(Kind) -> bool| SOURCES.iter().any(|s| s.biome == biome && f(s.kind));
            assert!(has(&|k| k == Kind::Rock), "{biome:?}");
            assert!(has(&|k| k != Kind::Rock), "{biome:?}");
        }
        for kind in [Kind::Grass, Kind::Dirt, Kind::Sand, Kind::Snow, Kind::Rock] {
            assert!(best(kind, Biome::Valley).is_some(), "{kind:?}");
        }
        assert_eq!(best(Kind::Rock, Biome::Snow).unwrap().id, "sentinel_rock");
        assert_eq!(
            best(Kind::Snow, Biome::Valley).unwrap().id,
            "sentinel_snow",
            "from elsewhere where a country has none"
        );
    }
}
