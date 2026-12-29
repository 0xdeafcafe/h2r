//! Whole levels, to stand in a map as one thing each
//! (docs/apps/studio/whole-levels.md).
//!
//! [`of`] says what there is of a level without reading its geometry: one
//! recipe for each of its structure BSPs. [`read`] takes one into memory,
//! which shows it in the map. It is cut into the player's pack, pictures and
//! all, when the map is built with it ([`crate::pack::add_from`]).

use anyhow::{Context, Result, ensure};
use building_kit::{Library, Style};
use structure_pack::recipe::{LevelRow, Recipe};
use structure_pack::{Level, Packed, Proposal, Taken, whole};

use crate::elsewhere::Sources;

/// A recipe for each structure BSP of the level `row`.
pub fn of(sources: Sources<'_>, row: &LevelRow) -> Result<Vec<Recipe>> {
    Ok(recipes(row, &sources.parts(&row.name)?))
}

/// The same when the names of its structure BSPs are known.
fn recipes(row: &LevelRow, parts: &[String]) -> Vec<Recipe> {
    let is_one = parts.len() == 1;
    let parts = parts.iter().enumerate();
    let recipe = |(bsp, part): (usize, &String)| {
        whole::recipe(row, bsp as u32, (!is_one).then_some(part.as_str()))
    };
    parts.map(recipe).collect()
}

/// All of the structure BSP `recipe` is of, but its pictures. It takes as long
/// as reading the level, which is seconds.
pub fn read(sources: Sources<'_>, recipe: &Recipe) -> Result<Packed> {
    let row = sources.row(&recipe.level)?;
    let read = sources.structures(&recipe.level)?;
    let level = read.levels.get(recipe.bsp as usize).with_context(|| {
        let (title, all) = (&row.title, read.levels.len());
        format!("{title} has {all} parts, numbered from 0: there is no {}", recipe.bsp)
    })?;
    cut(level, &row, recipe)
}

fn cut(level: &Level, row: &LevelRow, recipe: &Recipe) -> Result<Packed> {
    let mut p = Proposal::new(recipe.clone(), Taken::default());
    // Nothing is cut open, so no piece closes it.
    let library = Library::of_modules(&Style::of_level(&row.name), Vec::new());
    p.close(level, &row.words(), &library);
    ensure!(!p.taken.faces.is_empty(), "nothing is drawn in {}", recipe.name);
    Ok(Packed::new(level, &p, &row.title, &|_| None))
}

#[cfg(test)]
#[path = "wholes_tests.rs"]
mod tests;
