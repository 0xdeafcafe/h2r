//! Levels somebody deleted (docs/games/h1/asset-store.md, "Deleting a
//! level").
//!
//! | File | Means |
//! |---|---|
//! | `<store>/<game>/away/<stem>.toml` | the level's entry, put aside: no list has the level, and every file it reads is still there, so moving the entry back undoes it |
//! | `<store>/<game>/away.txt` | the levels whose files are gone, a stem a line |
//!
//! An import converts neither again unless the level is named.

use std::collections::BTreeSet;
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

use crate::LevelEntry;
use crate::key::Game;

/// The folder of the entries put aside, in a game's store folder.
pub const DIR: &str = "away";
/// The list of the levels whose files are gone, beside it.
pub const FREED: &str = "away.txt";

fn entry_file(game: Game, root: &Path, folder: &str, stem: &str) -> PathBuf {
    root.join(game.dir()).join(folder).join(format!("{stem}.toml"))
}

/// The entries put aside whose files are all there, by stem. One that does
/// not read is left out.
pub fn held(game: Game, root: &Path) -> Vec<LevelEntry> {
    LevelEntry::list_folder(&root.join(game.dir()).join(DIR))
}

/// The levels whose files are gone.
pub fn freed(game: Game, root: &Path) -> BTreeSet<String> {
    let text = hostfs::read_to_string(root.join(game.dir()).join(FREED)).unwrap_or_default();
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect()
}

/// Every level that was deleted.
pub fn stems(game: Game, root: &Path) -> BTreeSet<String> {
    let mut out = freed(game, root);
    out.extend(held(game, root).into_iter().map(|e| e.stem));
    out
}

fn write_freed(game: Game, root: &Path, stems: &BTreeSet<String>) -> Result<()> {
    let file = root.join(game.dir()).join(FREED);
    if stems.is_empty() {
        return match hostfs::remove_file(&file) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let part = file.with_extension("txt.part");
    hostfs::write(&part, stems.iter().map(|s| format!("{s}\n")).collect::<String>())?;
    hostfs::rename(&part, &file)
}

/// Put the entries of `levels` aside. One that is not listed is an error
/// with nothing moved.
pub fn hide(game: Game, root: &Path, levels: &[String]) -> Result<()> {
    if let Some(none) = levels.iter().find(|l| !matches!(LevelEntry::read_in(game, root, l), Ok(Some(_)))) {
        return Err(Error::new(ErrorKind::NotFound, format!("the store has no level {none}")));
    }
    hostfs::create_dir_all(root.join(game.dir()).join(DIR))?;
    move_all(game, root, levels, ["levels", DIR])
}

/// Put the entries of `levels` back in the list. One that is not aside is
/// an error with nothing moved.
pub fn put_back(game: Game, root: &Path, levels: &[String]) -> Result<()> {
    let held = held(game, root);
    if let Some(none) = levels.iter().find(|l| !held.iter().any(|e| e.stem == **l)) {
        return Err(Error::new(ErrorKind::NotFound, format!("the files of {none} are not there any more")));
    }
    move_all(game, root, levels, [DIR, "levels"])
}

/// Move each entry, or none: those moved go back when one does not.
fn move_all(game: Game, root: &Path, levels: &[String], [from, to]: [&str; 2]) -> Result<()> {
    for (n, stem) in levels.iter().enumerate() {
        if let Err(e) = hostfs::rename(entry_file(game, root, from, stem), entry_file(game, root, to, stem)) {
            for stem in &levels[..n] {
                let _ = hostfs::rename(entry_file(game, root, to, stem), entry_file(game, root, from, stem));
            }
            return Err(e);
        }
    }
    Ok(())
}

/// The files of `levels` are gone or about to go: their entries go, and
/// they are known as deleted.
pub fn give_up(game: Game, root: &Path, levels: &[String]) -> Result<()> {
    let mut all = freed(game, root);
    all.extend(levels.iter().cloned());
    write_freed(game, root, &all)?;
    levels.iter().try_for_each(|stem| remove(&entry_file(game, root, DIR, stem)))
}

/// `stem` was converted again, so it is deleted no more.
pub fn forget(game: Game, root: &Path, stem: &str) -> Result<()> {
    let mut all = freed(game, root);
    if all.remove(stem) {
        write_freed(game, root, &all)?;
    }
    remove(&entry_file(game, root, DIR, stem))
}

fn remove(file: &Path) -> Result<()> {
    match hostfs::remove_file(file) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    const G: Game = Game::Halo3;

    fn store(stems: &[&str]) -> tempfile::TempDir {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("halo3/levels");
        fs::create_dir_all(&dir).unwrap();
        for stem in stems {
            let entry = format!("stem = \"{stem}\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo3\"\nscenario = 'scnr:halo3\\levels\\{stem}'\n");
            fs::write(dir.join(format!("{stem}.toml")), entry).unwrap();
        }
        t
    }

    fn listed(root: &Path) -> Vec<String> {
        LevelEntry::list_in(G, root).into_iter().map(|e| e.stem).collect()
    }

    fn names(all: &[&str]) -> Vec<String> {
        all.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_level_put_aside_is_in_no_list_and_comes_back_as_it_was() {
        let t = store(&["guardian", "narrows", "pit"]);
        let before = LevelEntry::list_in(G, t.path());
        hide(G, t.path(), &names(&["guardian", "pit"])).unwrap();
        assert_eq!(listed(t.path()), ["narrows"]);
        assert_eq!(LevelEntry::find(t.path(), "halo3_pit").unwrap(), None);
        assert_eq!(stems(G, t.path()).into_iter().collect::<Vec<_>>(), ["guardian", "pit"]);
        put_back(G, t.path(), &names(&["guardian", "pit"])).unwrap();
        assert_eq!(LevelEntry::list_in(G, t.path()), before);
        assert!(stems(G, t.path()).is_empty());
    }

    #[test]
    fn with_one_that_is_not_there_none_is_moved() {
        let t = store(&["guardian"]);
        assert!(hide(G, t.path(), &names(&["guardian", "pit"])).is_err());
        assert_eq!(listed(t.path()), ["guardian"]);
        hide(G, t.path(), &names(&["guardian"])).unwrap();
        assert!(put_back(G, t.path(), &names(&["guardian", "pit"])).is_err());
        assert!(listed(t.path()).is_empty());
    }

    #[test]
    fn one_whose_files_are_gone_is_known_until_it_is_converted_again() {
        let t = store(&["guardian", "pit"]);
        hide(G, t.path(), &names(&["guardian", "pit"])).unwrap();
        give_up(G, t.path(), &names(&["guardian"])).unwrap();
        assert!(put_back(G, t.path(), &names(&["guardian"])).is_err());
        assert_eq!((freed(G, t.path()).len(), held(G, t.path()).len(), stems(G, t.path()).len()), (1, 1, 2));
        forget(G, t.path(), "guardian").unwrap();
        forget(G, t.path(), "pit").unwrap();
        assert!(stems(G, t.path()).is_empty() && !t.path().join("halo3/away.txt").exists());
    }
}
