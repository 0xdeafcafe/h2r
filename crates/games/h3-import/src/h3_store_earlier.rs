//! A level's earlier import, held while the level converts again
//! (docs/games/h3/import.md, "A level that fails").
//!
//! A conversion writes the level's texture packs, water packs and lightmap
//! bundles over the earlier import's as it goes, long before it is known
//! to succeed. [`Earlier::hold`] first links each of those files into
//! `<data>/h3/earlier/<stem>/`, beside the level's entry as it stood. Every
//! writer renames a new file into place, so a held link keeps the old
//! bytes and costs no copy.
//!
//! | The conversion | Then |
//! |---|---|
//! | entered the level | [`Earlier::release`]: the links go |
//! | failed | [`Earlier::give_back`]: the files go back, and what the failed run added goes |
//! | was stopped | the next [`Earlier::hold`] of the level gives them back when the store still has the held entry, and drops them when it has a newer one |

use std::io;
use std::path::{Path, PathBuf};

use h1_store::LevelEntry;
use hostfs::PathExt;

use crate::h3_store_bsp_dirs::files_of_level;

/// The file in a held folder that lists it: the held files' paths under
/// the data root in number order, [`ENTRY`], then the entry's text.
const LIST: &str = "list";

/// The line between the paths and the entry.
const ENTRY: &str = "entry:";

/// One level's earlier import, held.
pub struct Earlier {
    /// The level's entry as it stood.
    pub entry: LevelEntry,
    dir: PathBuf,
    /// Each held file and where it belongs.
    files: Vec<(PathBuf, PathBuf)>,
}

fn dir_of(data: &Path, stem: &str) -> PathBuf {
    data.join("h3").join("earlier").join(stem)
}

fn remove_dir(dir: &Path) -> io::Result<()> {
    match hostfs::remove_dir_all(dir) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl Earlier {
    /// Holds what the earlier import of `entry`'s level wrote outside the
    /// tag store. On an error nothing of the level has changed.
    pub fn hold(data: &Path, entry: &LevelEntry) -> io::Result<Earlier> {
        let dir = dir_of(data, &entry.stem);
        let text = entry.to_toml();
        if let Some(stopped) = Self::left_in(data, &dir, entry, &text) {
            stopped.give_back(data)?;
        }
        remove_dir(&dir)?;
        hostfs::create_dir_all(&dir)?;
        let mut files = Vec::new();
        let mut list = String::new();
        for (n, file) in files_of_level(data, &entry.stem).into_iter().enumerate() {
            let held = dir.join(n.to_string());
            // A file system without links holds a copy.
            if hostfs::link_new(&file, &held).is_err() {
                hostfs::copy(&file, &held)?;
            }
            list.push_str(&file.strip_prefix(data).unwrap_or(&file).to_string_lossy());
            list.push('\n');
            files.push((held, file));
        }
        // Last: a folder whose list does not end with the entry whole was
        // stopped before the conversion wrote anything.
        hostfs::write(dir.join(LIST), format!("{list}{ENTRY}\n{text}"))?;
        Ok(Earlier { entry: entry.clone(), dir, files })
    }

    /// What a stopped run left held in `dir`, when the store's entry
    /// (`text`) is still the one held: that run never entered the level.
    fn left_in(data: &Path, dir: &Path, entry: &LevelEntry, text: &str) -> Option<Earlier> {
        let list = hostfs::read_to_string(dir.join(LIST)).ok()?;
        let paths: Vec<&str> = list.lines().take_while(|l| *l != ENTRY).collect();
        let head: usize = paths.iter().map(|p| p.len() + 1).sum::<usize>() + ENTRY.len() + 1;
        if list.get(head..) != Some(text) {
            return None;
        }
        let files = paths.iter().enumerate().map(|(n, p)| (dir.join(n.to_string()), data.join(p))).collect();
        Some(Earlier { entry: entry.clone(), dir: dir.to_owned(), files })
    }

    /// Puts every held file back where it was and removes the level's
    /// files the failed conversion added.
    pub fn give_back(self, data: &Path) -> io::Result<()> {
        for (held, file) in &self.files {
            if !held.fs_is_file() {
                continue;
            }
            if let Some(folder) = file.parent() {
                hostfs::create_dir_all(folder)?;
            }
            hostfs::rename(held, file)?;
        }
        for file in files_of_level(data, &self.entry.stem) {
            if self.files.iter().any(|(_, f)| *f == file) {
                continue;
            }
            hostfs::remove_file(&file)?;
            // An emptied folder goes; one with other files stays.
            if let Some(folder) = file.parent() {
                let _ = hostfs::remove_dir(folder);
            }
        }
        remove_dir(&self.dir)
    }

    /// Drops what is held: the level has a newer import.
    pub fn release(self) -> io::Result<()> {
        remove_dir(&self.dir)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use level_packs::texture_pack::DIRECTORY;

    fn entry(name: &str) -> LevelEntry {
        LevelEntry {
            stem: "010_jungle".into(),
            kind: h1_store::LevelKind::Campaign,
            source: h1_store::SourceKind::Disc,
            sandbox: "halo3".into(),
            scenario: tags::repo::TagKey::new(map::FourCC(*b"scnr"), name),
            variants: Default::default(),
            info: h1_store::LevelInfo::default(),
        }
    }

    /// Writes as every pack's writer does: a temporary, renamed into place.
    fn write(file: &Path, text: &str) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, text).unwrap();
        std::fs::rename(&tmp, file).unwrap();
    }

    fn read(file: &Path) -> String {
        std::fs::read_to_string(file).unwrap()
    }

    /// The earlier import's files: a slot's texture and water packs, and
    /// a source BSP's texture pack.
    fn imported(data: &Path) -> [PathBuf; 3] {
        let m = data.join(DIRECTORY);
        let files = [
            m.join("010_jungle-bsp0/textures.h2tp"),
            m.join("010_jungle-bsp0/water.h2wp"),
            m.join("010_jungle-source-bsp0/textures.h2tp"),
        ];
        for f in &files {
            write(f, "earlier");
        }
        files
    }

    #[test]
    fn a_failed_conversion_gives_back_every_file_it_wrote_over() {
        let data = tempfile::tempdir().unwrap();
        let [textures, water, source] = imported(data.path());
        let other = data.path().join(DIRECTORY).join("guardian-bsp0/textures.h2tp");
        write(&other, "guardian");
        let held = Earlier::hold(data.path(), &entry("a")).unwrap();
        // The new conversion writes one, removes one, leaves one alone and
        // adds a slot the earlier import did not have.
        write(&textures, "new");
        std::fs::remove_file(&water).unwrap();
        let added = data.path().join(DIRECTORY).join("010_jungle-bsp1/textures.h2tp");
        write(&added, "new");
        held.give_back(data.path()).unwrap();
        for f in [&textures, &water, &source] {
            assert_eq!(read(f), "earlier", "{}", f.display());
        }
        assert!(!added.parent().unwrap().exists(), "the slot it added goes");
        assert_eq!(read(&other), "guardian");
        assert!(!dir_of(data.path(), "010_jungle").exists());
    }

    #[test]
    fn a_conversion_that_entered_the_level_keeps_its_new_files() {
        let data = tempfile::tempdir().unwrap();
        let [textures, ..] = imported(data.path());
        let held = Earlier::hold(data.path(), &entry("a")).unwrap();
        write(&textures, "new");
        held.release().unwrap();
        assert_eq!(read(&textures), "new");
        assert!(!dir_of(data.path(), "010_jungle").exists());
    }

    #[test]
    fn a_stopped_run_gives_back_only_when_it_never_entered_the_level() {
        for (now, want) in [("a", "earlier"), ("b", "new")] {
            let data = tempfile::tempdir().unwrap();
            let [textures, ..] = imported(data.path());
            drop(Earlier::hold(data.path(), &entry("a")).unwrap());
            write(&textures, "new");
            // The next run starts with the entry the stopped one left.
            let held = Earlier::hold(data.path(), &entry(now)).unwrap();
            assert_eq!(read(&textures), want, "entry {now}");
            write(&textures, "newer");
            held.give_back(data.path()).unwrap();
            assert_eq!(read(&textures), want, "entry {now}, given back");
        }
    }

    #[test]
    fn a_level_with_no_packs_is_held_and_given_back() {
        let data = tempfile::tempdir().unwrap();
        Earlier::hold(data.path(), &entry("a")).unwrap().give_back(data.path()).unwrap();
        assert!(!dir_of(data.path(), "010_jungle").exists());
    }
}
