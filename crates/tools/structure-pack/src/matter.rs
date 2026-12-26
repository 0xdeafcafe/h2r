//! What a face is made of, as far as cutting a structure out goes: the
//! structure itself, or the ground, plants, water and sky round it.
//!
//! Read from the material's name. `building_kit::MaterialKind` tells stone
//! from rock; this adds what it puts together (glass comes along, water and
//! sky do not) and the words a recipe file gives for one level.

use building_kit::{Material, MaterialKind};

use crate::recipe::Kind;

#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Matter {
    Built,
    /// Gives off light. Part of the structure.
    Glow,
    /// Part of the structure.
    Glass,
    Ground,
    Plant,
    Water,
    /// Sky, and what is never drawn.
    Unseen,
}

impl Matter {
    /// Whether a structure is made of it.
    pub fn belongs(self) -> bool {
        matches!(self, Matter::Built | Matter::Glow | Matter::Glass)
    }

    pub fn name(self) -> &'static str {
        match self {
            Matter::Built => "built",
            Matter::Glow => "glow",
            Matter::Glass => "glass",
            Matter::Ground => "ground",
            Matter::Plant => "plant",
            Matter::Water => "water",
            Matter::Unseen => "unseen",
        }
    }
}

/// Words that say what a material is in one level, whatever its name reads
/// as otherwise.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Words {
    pub ground: Vec<String>,
    pub built: Vec<String>,
    /// Natural rock that stands by itself, an arch or a spire: a structure
    /// of its own kind, and ground to every other.
    pub rock: Vec<String>,
    /// Whether it is a rock that is looked for, and not what someone built.
    pub rocks: bool,
}

impl Words {
    /// These words as a structure of `kind` is read with them.
    pub fn of(&self, kind: Kind) -> Words {
        Words {
            rocks: kind == Kind::Rock,
            ..self.clone()
        }
    }
}

/// Folders of plants.
const PLANT_FOLDERS: &[&str] = &[
    "nature\\trees\\",
    "nature\\flora\\",
    "nature\\bush\\",
    "decorators\\",
];
/// The start of a word of a plant's name.
const PLANTS: &[&str] = &[
    "tree", "leaf", "leaves", "bark", "trunk", "palm", "vine", "fern", "frond", "bush", "lily",
    "kelp", "weed", "foliage", "branches",
];
/// Whole words of a surface of water, or of what falls or drifts.
const WATERS: &[&str] = &[
    "water",
    "waterfall",
    "waterfalls",
    "falls",
    "ocean",
    "waves",
    "foam",
    "fog",
    "mist",
];
/// The start of a word of what someone made, though the name has "ground"
/// or "sand" in it as well.
const MADE: &[&str] = &[
    "concrete", "metal", "steel", "plate", "highway", "pier", "seawall",
];
/// Whole words of what runs between buildings and joins none of them.
const STREETS: &[&str] = &[
    "street", "streets", "road", "roads", "sidewalk", "pavement", "asphalt", "kerb", "curb",
];
/// Whole words of light drawn in the air.
const BEAMS: &[&str] = &["volume", "volumetric", "lightshaft", "godray", "godrays"];
/// The start of a word of rock and ground `MaterialKind` has no word for.
const GROUNDS: &[&str] = &["stalag", "grotto", "mounds", "excavation", "reef"];
/// Nature whatever else the name says.
const ROCKS: &[&str] = &["cliff", "rock", "boulder", "terrain"];

/// Whether a material's name is a street's, which [`matter`] has as ground: a
/// structure stands on it. A thing put down by itself is none.
pub fn is_street(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let name = name.rsplit(['\\', '/']).next().unwrap_or(&name);
    name.split('_').any(|p| STREETS.contains(&p))
}

/// What `material` is.
pub fn matter(material: &Material, words: &Words) -> Matter {
    let path = material.name.to_ascii_lowercase().replace('/', "\\");
    let name = path.rsplit('\\').next().unwrap_or(&path);
    if words.rock.iter().any(|w| name.contains(w.as_str())) {
        return if words.rocks {
            Matter::Built
        } else {
            Matter::Ground
        };
    }
    match read(material, words) {
        // What someone built is nothing to a rock.
        is if words.rocks && is.belongs() => Matter::Unseen,
        is => is,
    }
}

fn read(material: &Material, words: &Words) -> Matter {
    let path = material.name.to_ascii_lowercase().replace('/', "\\");
    let name = path.rsplit('\\').next().unwrap_or(&path);
    let parts: Vec<&str> = name.split('_').filter(|p| !p.is_empty()).collect();
    let starts = |list: &[&str]| parts.iter().any(|p| list.iter().any(|w| p.starts_with(w)));
    let says = |list: &[String]| list.iter().any(|w| name.contains(w.as_str()));

    if says(&words.built) {
        return Matter::Built;
    }
    if says(&words.ground) {
        return Matter::Ground;
    }
    if parts.iter().any(|p| BEAMS.contains(p)) {
        return Matter::Unseen;
    }
    let sky = parts
        .iter()
        .any(|p| p.starts_with("sky") && !p.starts_with("skylight"));
    if path.contains("skies\\") || name.contains("invisible") || sky || starts(&["cloud"]) {
        return Matter::Unseen;
    }
    if PLANT_FOLDERS.iter().any(|f| path.contains(f)) || starts(PLANTS) {
        return Matter::Plant;
    }
    if starts(ROCKS) || starts(GROUNDS) {
        return Matter::Ground;
    }
    // "ground_water" is wet ground, "pool_water" is water. A level's own
    // name can start with "water" as well, so only whole words count.
    let ground = starts(&["ground"]);
    if !ground && parts.iter().any(|p| WATERS.contains(p)) {
        return Matter::Water;
    }
    if starts(MADE) {
        return Matter::Built;
    }
    if parts.iter().any(|p| STREETS.contains(p)) {
        return Matter::Ground;
    }
    if ground {
        return Matter::Ground;
    }
    // "underwater" and the like say where it is, not what.
    let rest: Vec<&str> = parts
        .iter()
        .filter(|p| !p.contains("water"))
        .copied()
        .collect();
    // Clear though its name is not: the part is drawn transparent.
    let clear = material.kind == MaterialKind::Clear
        && MaterialKind::of_name(&material.name, false) != MaterialKind::Clear;
    match MaterialKind::of_name(&rest.join("_"), false) {
        MaterialKind::Light => Matter::Glow,
        MaterialKind::Natural => Matter::Ground,
        MaterialKind::Clear => Matter::Glass,
        MaterialKind::Built | MaterialKind::Metal if clear => Matter::Glass,
        MaterialKind::Built | MaterialKind::Metal => Matter::Built,
        MaterialKind::Dressing if name == "invalid" => Matter::Unseen,
        // A crack comes along with the wall it is on.
        MaterialKind::Dressing if name.contains("crack") || name.contains("decal") => Matter::Built,
        MaterialKind::Dressing => Matter::Plant,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str) -> Matter {
        matter(&Material::new(name, false), &Words::default())
    }

    #[test]
    fn a_material_is_what_its_name_says() {
        use Matter::*;
        for (name, want) in [
            (r"shaders\base\wall_panel", Built),
            (r"shaders\base\ground_concrete", Built),
            (r"shaders\base\street_straight", Ground),
            (r"shaders\base\street_metal_grate", Built),
            (r"shaders\base\sunlight_volume", Unseen),
            (r"shaders\base\block_snow", Built),
            (r"shaders\base\chamber_wall_underwater", Built),
            (r"shaders\base\light_strip", Glow),
            (r"shaders\base\floor_glass", Glass),
            (r"shaders\base\roof_skylight", Glass),
            (r"shaders\base\wet_ground_water", Ground),
            (r"shaders\base\waterfield_cliff_a", Ground),
            (r"shaders\base\hill_mounds", Ground),
            (r"shaders\base\treebark", Plant),
            (r"shaders\nature\trees\card", Plant),
            (r"shaders\base\pool_water", Water),
            (r"shaders\skies\dome", Unseen),
            (r"shaders\base\invisible_wall", Unseen),
            (r"shaders\invalid", Unseen),
            (r"shaders\base\wall_crack", Built),
            (r"shaders\base\pipe_rusty", Built),
            (r"shaders\base\swordfern", Plant),
        ] {
            assert_eq!(read(name), want, "{name}");
        }
    }

    #[test]
    fn a_part_drawn_transparent_is_glass_unless_it_is_water_or_sky() {
        let clear = |name: &str| matter(&Material::new(name, true), &Words::default());
        assert_eq!(clear("panel"), Matter::Glass);
        assert_eq!(clear("pool_water"), Matter::Water);
        assert_eq!(clear("sky_haze"), Matter::Unseen);
    }

    #[test]
    fn a_standing_rock_is_ground_to_all_but_itself() {
        let words = Words {
            rock: vec!["arch".into()],
            ..Words::default()
        };
        let read = |name: &str, kind| matter(&Material::new(name, false), &words.of(kind));
        assert_eq!(read("red_arch", Kind::Building), Matter::Ground);
        assert_eq!(read("red_arch", Kind::Rock), Matter::Built);
        assert_eq!(read("wall_panel", Kind::Rock), Matter::Unseen);
        assert_eq!(read("cliff_wall", Kind::Rock), Matter::Ground);
    }

    #[test]
    fn a_levels_own_words_come_first() {
        let words = Words {
            ground: vec!["slide".into()],
            built: vec!["cliff_house".into()],
            ..Words::default()
        };
        let read = |name: &str| matter(&Material::new(name, false), &words);
        assert_eq!(read("red_slide"), Matter::Ground);
        assert_eq!(read("cliff_house_wall"), Matter::Built);
        assert_eq!(read("cliff_wall"), Matter::Ground);
    }
}
