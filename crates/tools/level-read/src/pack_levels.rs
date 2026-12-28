//! The player's pack of structures cut a level at a time
//! (docs/apps/studio/structure-pack.md, "In the browser").
//!
//! `h2 structures pack` cuts every level and then writes one list. A browser
//! keeps what it cut level by level, so each level has a list of its own
//! beside its files, and [`gather`] makes the pack's list of those that are
//! there.
use std::collections::BTreeSet;
use std::path::Path;

use anyhow::{Context, Result, anyhow, bail};
use content::disc_mark;
use content::store::write_atomic;
use content_hash::Sha256;
use editor_core::MapSource;
use structure_pack::pack::{FORMAT, INDEX, Row};
use structure_pack::{Index, Recipe, Recipes};

use crate::chunks::marks;
use crate::pack::{Portrait, cut, had, in_order, missing};

/// The folder of the pack that the lists of its levels are in.
const LISTS: &str = "levels";
/// Goes up when a level is cut another way, so that what was kept is cut
/// again.
const CUTTER: u32 = 1;

fn recipes() -> Result<Recipes> {
    Recipes::built_in().map_err(|e| anyhow!("the committed levels: {e}"))
}

fn of_level<'a>(all: &'a Recipes, level: &str) -> Vec<&'a Recipe> {
    all.structures.iter().filter(|r| r.level == level).collect()
}

/// A level that structures are cut from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Source {
    /// Its map's name on the disc.
    pub name: String,
    pub title: String,
    /// How many are cut from it.
    pub structures: usize,
}

/// The levels that structures are cut from, in the recipe file's order.
pub fn levels() -> Result<Vec<Source>> {
    let all = recipes()?;
    let counted = all.levels.iter().map(|l| Source { name: l.name.clone(), title: l.title.clone(), structures: of_level(&all, &l.name).len() });
    Ok(counted.filter(|l| l.structures > 0).collect())
}

/// What the structures of `level` are kept under: its name, then a mark of
/// its map, its recipes and the cutter. Another disc's differ.
pub fn cut_key(source: &MapSource, level: &str) -> Result<String> {
    let all = recipes()?;
    let mut says = format!("{CUTTER}\n{FORMAT}\n{:?}\n{:?}\n", all.level(level), of_level(&all, level)).into_bytes();
    says.extend(marks(source, level)?);
    let key = Sha256::of(&says).to_string();
    Ok(format!("{level}.{}", &key[..16]))
}

/// Cuts the structures of `level` into the folder `dir`, each with its
/// picture, and writes the level's own list. Answers how many there are.
pub fn cut_level(source: &MapSource, level: &str, dir: &Path, portrait: Option<Portrait<'_>>) -> Result<usize> {
    let all = recipes()?;
    let row = all.level(level).with_context(|| format!("no structure is cut from a level called {level}"))?;
    let here = of_level(&all, level);
    if here.is_empty() {
        bail!("no structure is cut from {level}");
    }
    let rows = cut(source, row, &here, dir, portrait)?;
    let count = rows.len();
    keep_list(dir, level, rows)?;
    Ok(count)
}

fn keep_list(dir: &Path, level: &str, structures: Vec<Row>) -> Result<()> {
    let index = Index { structures, ..Index::default() };
    write_atomic(&dir.join(LISTS).join(format!("{level}.h2s")), &disc_mark::seal(&index.encode()))?;
    Ok(())
}

/// Writes the pack's list out of those of the levels in `dir`, and answers
/// it. It writes no package round it: a browser has nothing to share one with.
pub fn gather(dir: &Path) -> Result<Index> {
    let mut index = Index::default();
    let mut lists: Vec<_> = match hostfs::read_dir(dir.join(LISTS)) {
        Ok(found) => found.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "h2s")).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e).context("the lists of the levels"),
    };
    lists.sort();
    for at in lists {
        let file = hostfs::read(&at).with_context(|| at.display().to_string())?;
        let list = disc_mark::open(&file).map_err(|e| anyhow!("{}: {e}", at.display()))?;
        let one = Index::decode(list).map_err(|e| anyhow!("{}: {e}", at.display()))?;
        index.renew(one.structures);
    }
    in_order(&mut index, &recipes()?);
    write_atomic(&dir.join(INDEX), &disc_mark::seal(&index.encode()))?;
    Ok(index)
}

/// Cuts those of `recipes` that the pack in `dir` lacks, and puts them on its
/// list: what [`crate::pack::add`] does for a computer's pack, with no lock
/// and no package round it. Answers how many it cut.
pub fn add(source: &MapSource, dir: &Path, wanted: &[Recipe]) -> Result<usize> {
    let mut index = had(dir)?;
    let missing = missing(&index, wanted);
    if missing.is_empty() {
        return Ok(0);
    }
    let all = recipes()?;
    let names: BTreeSet<&str> = missing.iter().map(|r| r.level.as_str()).collect();
    let mut rows = Vec::new();
    for name in names {
        let row = all.level(name).with_context(|| format!("no structure is cut from a level called {name}"))?;
        let here: Vec<&Recipe> = missing.iter().copied().filter(|r| r.level == name).collect();
        rows.extend(cut(source, row, &here, dir, None).with_context(|| name.to_owned())?);
    }
    index.renew(rows);
    in_order(&mut index, &all);
    write_atomic(&dir.join(INDEX), &disc_mark::seal(&index.encode()))?;
    Ok(missing.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use structure_pack::pack::Summary;

    fn row(r: &Recipe) -> Row {
        Row {
            summary: Summary {
                recipe: r.clone(),
                from: "One".into(),
                size: [2.0, 3.0, 4.0],
                triangles: 1,
                objects: 0,
                holes_closed: 0,
                holes_left: 0,
                joints: 0,
                rims: 0,
                solid_faces: 0,
                ladders: 0,
                open: 0.0,
                open_objects: 0,
                things: Vec::new(),
                parted: 0,
                missing: Vec::new(),
            },
            pictures: Vec::new(),
        }
    }

    #[test]
    fn the_levels_of_the_pack_have_all_its_structures() {
        let of: usize = levels().unwrap().iter().map(|l| l.structures).sum();
        assert_eq!(of, recipes().unwrap().structures.len());
        assert!(levels().unwrap().iter().all(|l| l.structures > 0));
    }

    #[test]
    fn the_list_is_of_the_levels_that_are_there_in_the_recipes_order() {
        let t = tempfile::tempdir().unwrap();
        let all = recipes().unwrap();
        let named = levels().unwrap();
        let (first, second) = (named[0].name.as_str(), named[1].name.as_str());
        let keep = |level: &str| keep_list(t.path(), level, of_level(&all, level).into_iter().map(row).collect()).unwrap();
        assert!(gather(t.path()).unwrap().structures.is_empty());
        keep(second);
        keep(first);
        let list = gather(t.path()).unwrap();
        let keys: Vec<&str> = list.structures.iter().map(|r| r.summary.recipe.key.as_str()).collect();
        let want = all.structures.iter().filter(|r| r.level == first || r.level == second);
        assert_eq!(keys, want.map(|r| r.key.as_str()).collect::<Vec<_>>());
        assert_eq!(crate::pack::had(t.path()).unwrap(), list);
        assert!(disc_mark::holds(&std::fs::read(t.path().join(INDEX)).unwrap()));
    }

    #[test]
    fn what_the_pack_has_is_not_cut_again_and_an_unknown_level_is_named() {
        let t = tempfile::tempdir().unwrap();
        let all = recipes().unwrap();
        let level = levels().unwrap()[0].name.clone();
        keep_list(t.path(), &level, of_level(&all, &level).into_iter().map(row).collect()).unwrap();
        gather(t.path()).unwrap();
        // No map is there to cut from, and none is needed.
        let source = MapSource::Folder(t.path().join("maps"));
        let have: Vec<Recipe> = of_level(&all, &level).into_iter().cloned().collect();
        assert_eq!(add(&source, t.path(), &have).unwrap(), 0);
        let other = Recipe { key: "a-rock".into(), level: "nowhere".into(), ..have[0].clone() };
        let why = add(&source, t.path(), &[other]).unwrap_err();
        assert!(why.to_string().contains("nowhere"), "{why}");
    }

    #[test]
    fn a_map_s_key_goes_by_its_bytes() {
        let t = tempfile::tempdir().unwrap();
        let source = MapSource::Folder(t.path().to_path_buf());
        let map = t.path().join("lockout.map");
        std::fs::write(&map, [0u8; 64]).unwrap();
        let one = cut_key(&source, "lockout").unwrap();
        assert!(one.starts_with("lockout."));
        assert_eq!(cut_key(&source, "lockout").unwrap(), one);
        std::fs::write(&map, [1u8; 64]).unwrap();
        assert_ne!(cut_key(&source, "lockout").unwrap(), one);
    }
}
