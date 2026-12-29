//! Where a level that is cut is read from: the owner's disc, or the levels
//! they brought from another game (docs/apps/studio/whole-levels.md, "Levels of
//! other games").
//!
//! A level that was brought over is a map like any of the disc's once the
//! store has built it, so it is read as they are. Only the shaders that kept
//! the other game's form are not: whoever knows that game gives a [`Paint`]
//! with the level. No game is named here.

use std::collections::BTreeSet;

use anyhow::{Context, Result, anyhow};
use editor_core::MapSource;
use map::Map;
use scenario_core::geometry::{RawFiles, scenario_bsps};
use scenario_core::scene::resource_files;
use structure_import::Picture;
use structure_pack::Recipes;
use structure_pack::recipe::LevelRow;

use crate::looks::Looks;
use crate::structures::{self, Structures};

/// What a shader of another game looks like.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Painted {
    /// Its base map.
    pub picture: Option<Picture>,
    /// The picture's clear texels are holes.
    pub cut_out: bool,
}

/// The structure BSP a shader is drawn in: its number in the level, and the
/// one the files beside the level know it by.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Stood {
    pub bsp: u32,
    pub checksum: u32,
}

/// Reads the shaders of another game.
pub trait Paint {
    /// What the shader whose tag is `shader` looks like. `None` for one it
    /// can't read.
    fn paint(&mut self, shader: &[u8], on: Stood) -> Option<Painted>;
}

/// A level that was brought over, to be read.
pub struct Brought {
    pub source: scenario_core::MapSource,
    /// For the shaders that are not the game's own, when it has any.
    pub paint: Option<Box<dyn Paint>>,
}

/// The levels that are on this machine and not on the disc.
pub trait Elsewhere: Send + Sync {
    /// Each with the name a recipe has it by.
    fn levels(&self) -> Vec<LevelRow>;
    fn open(&self, level: &str) -> Result<Brought>;

    /// What each of its structure BSPs is called. Whoever knows it without
    /// opening the level says so.
    fn parts(&self, level: &str) -> Result<Vec<String>> {
        Sources::parts_of(&self.open(level)?)
    }
}

/// Everything a cut can be from.
#[derive(Copy, Clone)]
pub struct Sources<'a> {
    pub disc: &'a MapSource,
    pub elsewhere: Option<&'a dyn Elsewhere>,
}

impl<'a> Sources<'a> {
    pub fn disc(disc: &'a MapSource) -> Sources<'a> {
        Sources {
            disc,
            elsewhere: None,
        }
    }

    /// The levels there are, those of the disc first, each in its own order.
    pub fn levels(&self) -> Result<Vec<LevelRow>> {
        let named = self.disc.map_names();
        let there: BTreeSet<String> = named.iter().map(|n| n.to_ascii_lowercase()).collect();
        let mut out = known()?.levels;
        out.retain(|l| there.contains(&l.name));
        out.extend(self.elsewhere.map(|e| e.levels()).unwrap_or_default());
        Ok(out)
    }

    /// What there is to say of a level. One that is not here says so.
    pub fn row(&self, level: &str) -> Result<LevelRow> {
        if let Some(row) = known()?.level(level) {
            return Ok(row.clone());
        }
        let brought = self.elsewhere.map(|e| e.levels()).unwrap_or_default();
        let brought = brought.into_iter().find(|l| l.name == level);
        brought.with_context(|| {
            format!("the level {level} is not here: it is no level of the Halo 2 disc, and not one that was imported from another game")
        })
    }

    /// What each structure BSP of an open level is called.
    pub fn parts_of(level: &Brought) -> Result<Vec<String>> {
        parts(&mut level.source.open()?)
    }

    /// What each structure BSP of a level is called, in their order.
    pub fn parts(&self, level: &str) -> Result<Vec<String>> {
        if known()?.level(level).is_some() {
            return parts(&mut self.disc.open_map(level)?);
        }
        let from = self.elsewhere.ok_or_else(|| anyhow!("{level} is not here"))?;
        from.parts(level)
    }

    /// Reads a level, and what its materials are drawn with into `then`.
    pub(crate) fn read<T>(&self, level: &str, then: impl Then<T>) -> Result<T> {
        if known()?.level(level).is_some() {
            let read = structures::level(self.disc, level, false)?;
            return then.with(read, Looks::open(self.disc, level)?);
        }
        let from = self.elsewhere.ok_or_else(|| anyhow!("{level} is not here"))?;
        let brought = from.open(level)?;
        let read = read_brought(&brought, level)?;
        let looks = Looks::of(
            brought.source.open()?,
            resource_files(&brought.source),
            brought.paint,
        );
        then.with(read, looks)
    }

    /// The level's faces, collision and things alone.
    pub fn structures(&self, level: &str) -> Result<Structures> {
        if known()?.level(level).is_some() {
            return structures::level(self.disc, level, false);
        }
        let from = self.elsewhere.ok_or_else(|| anyhow!("{level} is not here"))?;
        read_brought(&from.open(level)?, level)
    }
}

/// What is done with a level that is open, whatever its file is read through.
pub(crate) trait Then<T> {
    fn with<R: std::io::Read + std::io::Seek>(self, read: Structures, looks: Looks<R>)
    -> Result<T>;
}

fn read_brought(from: &Brought, level: &str) -> Result<Structures> {
    let mut map = from.source.open()?;
    let mut raw = RawFiles::open(&from.source)?;
    structures::read_open(&mut map, &mut raw, level, false, true)
}

/// The names of an open level's structure BSPs, as a person reads them.
fn parts<R: std::io::Read + std::io::Seek>(map: &mut Map<R>) -> Result<Vec<String>> {
    let bsps = scenario_bsps(map)?;
    let name = |(i, id): (usize, &map::TagId)| {
        let path = map.tag(*id).ok().and_then(|t| t.name.as_deref());
        part_name(i, path)
    };
    Ok(bsps.iter().enumerate().map(name).collect())
}

/// What a person reads for the level's structure BSP `i`, by its tag's path.
pub fn part_name(i: usize, path: Option<&str>) -> String {
    let last = path.and_then(|p| p.rsplit('\\').next());
    last.map_or_else(|| format!("part {}", i + 1), |n| n.replace('_', " "))
}

fn known() -> Result<Recipes> {
    Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))
}

#[cfg(test)]
#[path = "elsewhere_tests.rs"]
mod tests;
