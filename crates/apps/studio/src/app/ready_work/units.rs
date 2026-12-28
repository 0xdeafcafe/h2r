//! The building pieces and the ready-made structures as lists of levels.
//! What was made for this disc and by these rules is not made again.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use editor_core::MapSource;
use level_read::{alone, chunks};
use paced_work::{Unit, Units};
use structure_pack::{Index, Recipes};

use super::levels::{Prepared, is_ready, levels, prepare, prepare_pack};

/// Levels, by map and by name.
type Levels = Vec<(String, String)>;

fn said(e: impl std::fmt::Display) -> String {
    format!("{e:#}")
}

/// How preparing a level went.
fn ended(made: anyhow::Result<Prepared>) -> Result<(), String> {
    match made.map_err(said)? {
        Prepared::Stopped => Err("it was stopped".into()),
        Prepared::AsKept | Prepared::Made => Ok(()),
    }
}

/// `stems` in the order of `known`, with their names for people.
fn named(stems: &[String], known: &Levels) -> Levels {
    let place = |stem: &str| known.iter().position(|(own, _)| own.eq_ignore_ascii_case(stem));
    let mut out: Vec<(usize, (String, String))> = stems.iter().filter_map(|stem| place(stem).map(|at| (at, (stem.clone(), known[at].1.clone())))).collect();
    out.sort_by_key(|(at, _)| *at);
    out.into_iter().map(|(_, level)| level).collect()
}

/// What a list of levels has in common.
struct Of {
    source: Arc<MapSource>,
    known: Levels,
    /// The levels it does, once they are listed.
    levels: OnceLock<Levels>,
}

impl Of {
    fn new(source: Arc<MapSource>, known: Levels) -> Self {
        Self { source, known, levels: OnceLock::new() }
    }

    fn list(&self, stems: &[String], kept: impl Fn(&str) -> bool) -> Vec<Unit> {
        let levels = self.levels.get_or_init(|| named(stems, &self.known));
        levels.iter().map(|(stem, name)| Unit { name: name.clone(), kept: kept(stem) }).collect()
    }

    fn level(&self, at: usize) -> Result<&str, String> {
        self.levels.get().and_then(|levels| levels.get(at)).map(|(stem, _)| stem.as_str()).ok_or_else(|| "no such level".into())
    }
}

/// The building pieces, for the Building tool.
pub(super) struct Pieces {
    of: Of,
    dir: PathBuf,
}

impl Pieces {
    pub(super) fn new(source: Arc<MapSource>, known: Levels) -> Self {
        Self { of: Of::new(source, known), dir: agent_proto::cache_dir().join(chunks::FOLDER) }
    }
}

impl Units for Pieces {
    fn list(&self) -> Result<Vec<Unit>, String> {
        let stems = levels(&self.of.source).map_err(said)?;
        Ok(self.of.list(&stems, |level| is_ready(&self.of.source, level, &self.dir)))
    }

    fn make(&self, at: usize) -> Result<(), String> {
        let level = self.of.level(at)?;
        ended(alone(|| prepare(&self.of.source, level, &self.dir, &|| false)))
    }
}

/// The player's pack of structures.
pub(super) struct Structures {
    of: Of,
    data: PathBuf,
}

impl Structures {
    pub(super) fn new(source: Arc<MapSource>, known: Levels, data: PathBuf) -> Self {
        Self { of: Of::new(source, known), data }
    }
}

/// Whether the pack has every structure of `level`, cut as `recipes` say.
fn has_all(index: &Index, recipes: &Recipes, level: &str) -> bool {
    let mut own = recipes.structures.iter().filter(|recipe| recipe.level == level);
    own.all(|recipe| index.get(&recipe.key).is_some_and(|row| row.summary.recipe.cuts_as(recipe)))
}

fn pack_dir(data: &Path) -> PathBuf {
    data.join(structure_pack::pack::FOLDER)
}

impl Units for Structures {
    fn list(&self) -> Result<Vec<Unit>, String> {
        let recipes = Recipes::built_in()?;
        let index = level_read::pack::had(&pack_dir(&self.data)).map_err(said)?;
        let stems: Vec<String> = recipes
            .levels
            .iter()
            .map(|level| level.name.clone())
            .filter(|name| recipes.structures.iter().any(|recipe| recipe.level == *name))
            .collect();
        Ok(self.of.list(&stems, |level| has_all(&index, &recipes, level)))
    }

    fn make(&self, at: usize) -> Result<(), String> {
        let level = self.of.level(at)?;
        ended(alone(|| prepare_pack(&self.of.source, level, &self.data, &|| false)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_go_in_the_order_of_those_opened_lately() {
        let known: Levels = [("zanzibar", "Zanzibar"), ("lockout", "Lockout"), ("turf", "Turf")].map(|(a, b)| (a.into(), b.into())).into();
        let stems = ["lockout", "nowhere", "Zanzibar"].map(str::to_owned);
        assert_eq!(named(&stems, &known), [("Zanzibar".into(), "Zanzibar".into()), ("lockout".to_owned(), "Lockout".to_owned())]);
    }

    /// An empty pack lacks every level that has structures, and none other.
    #[test]
    fn a_level_is_kept_once_the_pack_has_all_of_its_structures() {
        let recipes = Recipes::built_in().unwrap();
        let index = Index::default();
        assert!(has_all(&index, &recipes, "a level with none"));
        for recipe in &recipes.structures {
            assert!(!has_all(&index, &recipes, &recipe.level), "{}", recipe.key);
        }
    }
}
