//! A whole structure BSP of a level, to stand in a map like any structure
//! (docs/apps/studio/whole-levels.md).
//!
//! It is a recipe like the rest, so a map names it, and a shared map is cut
//! again from the receiver's own discs. It takes everything: the ground, the
//! plants and the water, all that stops things, seen or not, and all that is
//! placed. What is not wanted is sliced off where it stands ([`crate::slice`]).

use crate::level::{Level, points};
use crate::recipe::{Kind, LevelRow, Recipe, State, Volume, fine};

/// What the key of a whole level begins with, and of nothing else.
pub const KEY: &str = "whole-";

/// What the key of one without its ground ends with.
const BARE: &str = "-bare";

/// Whether `key` is a whole level's, without its ground.
pub fn is_bare(key: &str) -> bool {
    key.starts_with(KEY) && key.ends_with(BARE)
}

/// The key of whole level `key` with its ground, or without.
pub fn key_with(key: &str, ground: bool) -> String {
    let full = if is_bare(key) { &key[..key.len() - BARE.len()] } else { key };
    if ground { full.to_owned() } else { format!("{full}{BARE}") }
}

/// The whole level `of` without the ground, cliffs, plants and water round
/// what was built. It stands where all of it would.
pub fn bare(of: &Recipe) -> Recipe {
    Recipe {
        key: key_with(&of.key, false),
        keep_ground: false,
        ..of.clone()
    }
}

/// The recipe of structure BSP `bsp` of `of`. `part` is what a person calls
/// it, where the level has several.
pub fn recipe(of: &LevelRow, bsp: u32, part: Option<&str>) -> Recipe {
    let plain = |c: char| {
        if c.is_ascii_alphanumeric() {
            c.to_ascii_lowercase()
        } else {
            '-'
        }
    };
    let level: String = of.name.chars().map(plain).collect();
    let name = match part {
        Some(part) => format!("{}, {part}", of.title),
        None => of.title.clone(),
    };
    Recipe {
        key: format!("{KEY}{level}-{bsp}"),
        name,
        part_of: None,
        level: of.name.clone(),
        bsp,
        style: of.style,
        kind: Kind::Level,
        tags: vec!["whole level".into()],
        state: State::Named,
        ground: 0.0,
        front: 0.0,
        keep_ground: true,
        placements: None,
        cut: vec![Volume::Whole { whole: true }],
        leave: Default::default(),
        capped: false,
        close: Vec::new(),
        note: String::new(),
    }
}

/// The height people walk at in a level: the middle one of the places a game
/// is played with, or the lowest thing drawn where there are none. A whole
/// level stands on it, for its recipe is written before it is read.
pub fn floor(level: &Level) -> f32 {
    let mut heights: Vec<f32> = level.played.iter().map(|p| p[2]).collect();
    heights.sort_by(f32::total_cmp);
    if let Some(middle) = heights.get(heights.len() / 2) {
        return fine(*middle);
    }
    let corners = level.structure.faces.iter().flat_map(points);
    let low = corners.map(|p| p[2]).fold(f32::INFINITY, f32::min);
    if low.is_finite() { fine(low) } else { 0.0 }
}

#[cfg(test)]
#[path = "whole_tests.rs"]
mod tests;
