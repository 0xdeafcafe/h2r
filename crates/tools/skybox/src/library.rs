//! The pieces of the game's own skies, and what each one is.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use sky_edit::GameCut;
use tags::repo::{TagKey, TagSource};

use crate::cut::Cutter;
use crate::model::Part;
use crate::record::{names, read};
use crate::shape::{Shape, long};
use crate::{Result, Sources};

/// What a piece is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    Hills,
    Clouds,
    /// Moons and planets.
    Bodies,
    Ring,
    /// Ships, bridges, towers and other things somebody made.
    Built,
    /// Suns, beams, lightning and stars.
    Glows,
    /// What is all round.
    Domes,
}

impl Sort {
    pub const ALL: [Sort; 7] =
        [Sort::Hills, Sort::Clouds, Sort::Bodies, Sort::Ring, Sort::Built, Sort::Glows, Sort::Domes];
}

/// Words in the names of the retail skies' shaders, the first that is found
/// says what the piece is.
const WORDS: [(Sort, &[&str]); 6] = [
    (Sort::Glows, &["glow", "beam", "light", "sun_", "sunset", "star", "point", "cone"]),
    (Sort::Clouds, &["cloud", "smoke", "storm", "fog", "haze", "mist", "atmos", "_vol"]),
    (Sort::Bodies, &["moon", "planet", "earth_"]),
    (
        Sort::Built,
        &[
            "ship",
            "cruiser",
            "fleet",
            "tether",
            "bridge",
            "city",
            "scraper",
            "structure",
            "ruins",
            "wall",
            "panel",
            "skyline",
        ],
    ),
    (Sort::Hills, &["mountain", "mts", "mtdoom", "land", "ground", "terrain", "jungle", "flood", "floor"]),
    (Sort::Domes, &["dome", "space", "gradient", "sky"]),
];

/// What a piece with a shader of this name and this shape is.
pub fn sort_of(shader: &str, shape: &Shape) -> Sort {
    let name = shader.rsplit('\\').next().unwrap_or(shader).to_ascii_lowercase();
    // Only as a word of its own: "string" has it too.
    if name.split('_').any(|w| w == "ring") {
        return Sort::Ring;
    }
    let said = WORDS.iter().find(|(_, words)| words.iter().any(|w| name.contains(w)));
    said.map_or_else(|| if goes_round(shape) > 0.75 { Sort::Domes } else { Sort::Hills }, |s| s.0)
}

/// How much of the horizon a shape is on, 0 to 1.
fn goes_round(shape: &Shape) -> f32 {
    const PARTS: usize = 36;
    let on: BTreeSet<usize> = shape
        .points
        .iter()
        .filter(|p| long([p.at[0], p.at[1], 0.0]) > 1e-3)
        .map(|p| {
            let turn = p.at[1].atan2(p.at[0]) / std::f32::consts::TAU + 0.5;
            ((turn * PARTS as f32) as usize).min(PARTS - 1)
        })
        .collect();
    on.len() as f32 / PARTS as f32
}

/// A piece of the library.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Entry {
    pub cut: GameCut,
    /// The shader's own name, which says best what it is.
    pub name: String,
    pub sort: Sort,
    pub triangles: usize,
    /// How many separate bits it falls into.
    pub bits: usize,
    /// Units from end to end along each way, as large as its own sky has it.
    pub size: [f32; 3],
    /// Where its middle is in its own sky.
    pub at: [f32; 3],
    pub adds: bool,
    pub moves: bool,
    /// The picture a tile of it shows.
    pub picture: Option<String>,
}

/// The `sky ` tags of a map, each with its model and how large it has it.
pub fn skies(src: &mut dyn TagSource) -> Result<Vec<(TagKey, String, f32)>> {
    let mut keys: Vec<TagKey> = src.keys().into_iter().filter(|k| k.group == map::FourCC(*b"sky ")).collect();
    keys.sort();
    let mut out = Vec::new();
    for key in keys {
        let rec = read(src, &key)?;
        if let Some(model) = names(&rec, "model") {
            out.push((key, model.path, crate::open::scale_of(&rec)));
        }
    }
    Ok(out)
}

/// The cut that is a whole part.
pub(crate) fn whole_cut(map: &str, model: &str, part: &Part) -> GameCut {
    GameCut {
        map: map.to_owned(),
        model: model.to_owned(),
        section: part.section,
        part: part.part,
        bit: None,
        shader: part.shader.path.clone(),
    }
}

/// Every piece of the skies of `map`, each model once, in the order they are
/// drawn. A part the game would not draw is left out.
pub fn of_map(cutter: &mut Cutter, sources: &mut dyn Sources, map: &str) -> Result<Vec<Entry>> {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for (_, model, scale) in skies(sources.map(map)?)? {
        if !seen.insert(model.clone()) {
            continue;
        }
        let read = cutter.model(sources, map, &model)?;
        for part in &read.parts {
            let Some(look) = cutter.look(sources, map, &part.shader)? else { continue };
            let [lo, hi] = part.shape.bounds().unwrap_or_default();
            out.push(Entry {
                name: part.shader.path.rsplit('\\').next().unwrap_or_default().to_owned(),
                sort: sort_of(&part.shader.path, &part.shape),
                triangles: part.shape.triangles.len(),
                bits: part.shape.bits().len(),
                size: std::array::from_fn(|i| (hi[i] - lo[i]) * scale),
                at: part.shape.middle().map(|v| v * scale),
                adds: look.adds,
                moves: look.moves,
                picture: look.pictures.first().map(|p| p.picture.path.clone()),
                cut: whole_cut(map, &model, part),
            });
        }
    }
    Ok(out)
}
