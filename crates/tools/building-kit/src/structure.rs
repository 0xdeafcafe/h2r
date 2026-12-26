//! A level as this crate is handed it: triangles with their materials, the
//! room or object each belongs to, and the door openings between rooms.

use serde::{Deserialize, Serialize};

use crate::geom::{Vec2, Vec3};

/// One corner of a face, in level space (world units, +z up).
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct Corner {
    pub position: Vec3,
    pub normal: Vec3,
    pub uv: Vec2,
}

/// What a face belongs to.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// A room of the structure (a cluster).
    Room(u32),
    /// An object built into the structure (an instanced geometry
    /// definition, placed once).
    Object(u32),
}

/// A triangle. Its corners may be in either order: the corners' normals
/// say which side is seen.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct Face {
    pub corners: [Corner; 3],
    /// Into [`Structure::materials`].
    pub material: u16,
    pub part: Part,
}

/// What a material is, as far as a building is concerned.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaterialKind {
    /// Made by someone: stone blocks, panels, tiles.
    Built,
    /// Rock and ground.
    Natural,
    /// Gives off light.
    Light,
    /// Seen through, or not part of a building: glass, water, sky.
    Clear,
}

/// Rock and ground whatever else the name says ("cliff_wall").
const ROCK: &[&str] = &["rock", "cliff", "boulder", "terrain", "grass", "cave"];
const MADE: &[&str] = &[
    "wall", "floor", "brick", "tile", "block", "trim", "column", "pillar", "panel", "slab",
    "stair", "door", "ceiling", "carv", "pattern",
];
const GROUND: &[&str] = &[
    "ground", "moss", "dirt", "mud", "soil", "gravel", "granite", "pebble", "snow", "root", "bark",
    "leaf", "vine", "plant", "beach", "dune",
];
const GLOWING: &[&str] = &["light", "glow", "lamp", "illum", "emissive"];
const SEEN_THROUGH: &[&str] = &["water", "glass", "sky", "foam", "fog"];

impl MaterialKind {
    /// The kind by the shader's tag path, from the words in its last part.
    /// `transparent` is the drawn part's own flag.
    pub fn of_name(path: &str, transparent: bool) -> MaterialKind {
        MaterialKind::read(path, transparent).0
    }

    /// The kind, and whether stone or rock was a guess: the name has no
    /// word for either, or words for both.
    fn read(path: &str, transparent: bool) -> (MaterialKind, bool) {
        let path = path.to_ascii_lowercase();
        let name = path.rsplit(['\\', '/']).next().unwrap_or(&path);
        let has = |words: &[&str]| words.iter().any(|w| name.contains(w));
        if transparent || has(SEEN_THROUGH) {
            return (MaterialKind::Clear, false);
        }
        if has(GLOWING) {
            return (MaterialKind::Light, false);
        }
        let (rock, made) = (has(ROCK), has(MADE));
        let ground = has(GROUND) || (name.contains("sand") && !name.contains("sandstone"));
        let kind = if rock || (ground && !made) {
            MaterialKind::Natural
        } else {
            MaterialKind::Built
        };
        (kind, made == (rock || ground))
    }
}

/// A material by its shader's tag path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Material {
    pub name: String,
    pub kind: MaterialKind,
    /// Whether stone or rock was a guess from an unhelpful name.
    pub guessed: bool,
}

impl Material {
    pub fn new(name: &str, transparent: bool) -> Material {
        let (kind, guessed) = MaterialKind::read(name, transparent);
        Material {
            name: name.to_string(),
            kind,
            guessed,
        }
    }
}

/// A doorway between two rooms: the portal's polygon. The caller hands in
/// only upright openings of a door's size (`pathfind::interior::socket`).
#[derive(Clone, Debug, PartialEq)]
pub struct Opening {
    pub points: Vec<Vec3>,
}

/// One structure BSP of one level.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Structure {
    /// The disc map's name, as [`crate::Style::levels`] has it.
    pub level: String,
    /// Which of the level's structure BSPs.
    pub bsp: u32,
    pub materials: Vec<Material>,
    pub faces: Vec<Face>,
    pub openings: Vec<Opening>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_materials_kind_comes_from_its_name() {
        use MaterialKind::*;
        for (name, want) in [
            (r"shaders\solo\deltatemple\stone_walls", Built),
            (r"shaders\solo\deltatemple\ground_moss_a", Natural),
            (r"shaders\solo\deltatemple\granite_mossy", Natural),
            (r"shaders\solo\rock\temple_plain", Built),
            ("cliff_wall", Natural),
            ("sandstone_plain", Built),
            ("wet_sand", Natural),
            (r"forerunner\lights\light_50_cool", Light),
            ("lake_water", Clear),
        ] {
            assert_eq!(MaterialKind::of_name(name, false), want, "{name}");
        }
        assert_eq!(MaterialKind::of_name("stone_walls", true), Clear);
    }

    #[test]
    fn a_name_with_no_word_or_both_words_is_a_guess() {
        let guessed = |name: &str| Material::new(name, false).guessed;
        assert!(guessed("temple_plain") && guessed("cliff_wall") && guessed("mossy_brick"));
        assert!(!guessed("stone_walls") && !guessed("granite_mossy") && !guessed("lake_water"));
    }
}
