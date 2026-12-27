//! Deleting converted levels, for whoever has a screen or a command for it
//! (docs/games/h1/asset-store.md, "Deleting a level").
//!
//! [`hide`] takes levels off every list and moves no other file, so
//! [`undo`] has them back whole; [`free`] removes what only they read.
//! [`relist`] tells the game after either of the first two, which takes a
//! while and is a worker's.
//! What the player made is asked first: a tag that a package, a level of
//! their own or anything else in the data folder names stays, with all it
//! reads.

use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use h1_store::key::Game;
use h1_store::{Store, Weights, away};
use tags::repo::TagKey;

/// The folders of the data root that ick fills by itself: a tag named in
/// one of these is not one somebody uses.
const OURS: [&str; 18] = [
    "tags",
    "store",
    "materials",
    "lightmaps",
    "disc",
    "disk",
    "finish",
    "ark",
    "films",
    "screenshots",
    "logs",
    "jobs",
    "updates",
    "voices",
    "bots",
    "metadata",
    "movies",
    "maps/cache",
];

/// Whether levels of `game` can be deleted: those that are converted level
/// by level, with a receipt of what each reads.
pub fn deletes(game: Game) -> bool {
    matches!(game, Game::Halo1 | Game::Halo3)
}

/// Takes `levels` off the list. Every file of theirs stays.
pub fn hide(data: &Path, game: Game, levels: &[String]) -> Result<(), String> {
    if !deletes(game) {
        return Err("the levels of this game can't be deleted one by one".to_owned());
    }
    away::hide(game, &content::store::tags_root(data), levels).map_err(|e| e.to_string())
}

/// Puts `levels` back in the list, as they were.
pub fn undo(data: &Path, game: Game, levels: &[String]) -> Result<(), String> {
    away::put_back(game, &content::store::tags_root(data), levels).map_err(|e| e.to_string())
}

/// Makes the game's own list of the levels again, from those there are.
pub fn relist(data: &Path) -> Result<(), String> {
    boot::finish_stamp::refresh_levels(data, boot::store_status::build_levels_index).map(|_| ())
}

/// How much room each level of `game` takes, and what it shares.
pub fn weigh(data: &Path, game: Game) -> Result<Weights, String> {
    let store = Store::open_game(game, content::store::tags_root(data)).map_err(|e| e.to_string())?;
    weigh_in(&store, data, game)
}

fn weigh_in(store: &Store, data: &Path, game: Game) -> Result<Weights, String> {
    let theirs = Named::by_the_player(data, game).map_err(|e| format!("what your own packages use could not be read: {e}"))?;
    let also = |stem: &str| if game == Game::Halo3 { h3_import::h3_store_bsp_dirs::files_of_level(data, stem) } else { Vec::new() };
    store.weigh(&|key| theirs.has(key), &also).map_err(|e| e.to_string())
}

/// Removes the files of `levels` that nothing else needs, for good, and
/// says how much room that gives back. Nothing may convert meanwhile.
pub fn free(data: &Path, game: Game, levels: &BTreeSet<String>) -> Result<u64, String> {
    let root = content::store::tags_root(data);
    let lock = File::options().create(true).truncate(false).write(true).open(root.join(tag_repo_build::compile::LOCK_FILE)).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| format!("the converted levels are in use: {e}"))?;
    let mut store = Store::open_game(game, &root).map_err(|e| e.to_string())?;
    store.finish_going().map_err(|e| e.to_string())?;
    let weights = weigh_in(&store, data, game)?;
    let going = store.give_back(levels, &weights).map_err(|e| e.to_string())?;
    // The images built of the store before are of no use now, and name raw
    // files too.
    workspace::level_sandbox::sweep_data(data);
    store.prune_raws(h1_store::RAW_GRACE).map_err(|e| e.to_string())?;
    drop(lock);
    // The files are gone whether this works or not, and the game makes its
    // list again at its next start when it did not.
    let _ = relist(data);
    Ok(going.bytes)
}

/// The tag paths of one game that some files name.
#[derive(Default)]
struct Named(BTreeSet<Vec<u8>>);

impl Named {
    fn by_the_player(data: &Path, game: Game) -> std::io::Result<Self> {
        let mut out = Self::default();
        let (baked, _) = boot::packages::baked();
        for bytes in baked.iter().flat_map(|p| p.files.values()) {
            out.read(&mut bytes.as_slice(), game)?;
        }
        out.folder(data, data, game, 0)?;
        Ok(out)
    }

    fn folder(&mut self, data: &Path, dir: &Path, game: Game, deep: usize) -> std::io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if OURS.iter().any(|o| path == data.join(o)) {
                continue;
            }
            // One that goes while this runs, or a link to nothing.
            let Ok(meta) = fs::metadata(&path) else { continue };
            // A cache map has its tags in it, and reads none of the store's.
            let map = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("map"));
            if meta.is_dir() && deep < 16 {
                self.folder(data, &path, game, deep + 1)?;
            } else if meta.is_file() && !map {
                self.read(&mut File::open(&path)?, game)?;
            }
        }
        Ok(())
    }

    /// Every path of `game` in `from`: `halo3\` and what can follow it in a
    /// path, whichever way its slashes are and however it is escaped.
    fn read(&mut self, from: &mut dyn Read, game: Game) -> std::io::Result<()> {
        let prefix = game.prefix().trim_end_matches('\\').as_bytes();
        let (mut open, mut last): (Vec<Vec<u8>>, Vec<u8>) = (Vec::new(), Vec::new());
        let mut buffer = vec![0; 64 << 10];
        loop {
            let n = from.read(&mut buffer)?;
            for b in &buffer[..n] {
                let c = if *b == b'/' { b'\\' } else { b.to_ascii_lowercase() };
                if c == b'\\' && last.last() == Some(&c) {
                    continue;
                }
                let part = c.is_ascii_alphanumeric() || b"\\_-+ .()[]&,'#!".contains(&c);
                if part {
                    open.iter_mut().for_each(|p| p.push(c));
                } else {
                    self.0.extend(open.drain(..));
                }
                if c == b'\\' && last.ends_with(prefix) {
                    open.push([prefix, b"\\"].concat());
                }
                last.push(c);
                if last.len() > 64 {
                    last.drain(..32);
                }
            }
            if n == 0 {
                self.0.append(&mut open.into_iter().collect());
                return Ok(());
            }
        }
    }

    /// Whether `key`'s path is named. What follows it, an ending or the
    /// rest of a sentence, is no matter.
    fn has(&self, key: &TagKey) -> bool {
        let path = key.path.to_ascii_lowercase().into_bytes();
        self.0.range(path.clone()..).next().is_some_and(|p| p.starts_with(&path))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use map::FourCC;

    fn key(path: &str) -> TagKey {
        TagKey::new(FourCC(*b"effe"), path.to_owned())
    }

    fn write(data: &Path, file: &str, text: &[u8]) -> PathBuf {
        let path = data.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    #[test]
    fn a_tag_somebody_named_is_found_however_it_is_written() {
        let d = tempfile::tempdir().unwrap();
        write(d.path(), "packages/mine/a.yaml", b"tag: 'effe:halo3\\fx\\Plain'\n");
        write(d.path(), "packages/mine/b.json", b"{\"tag\": \"halo3\\\\fx\\\\escaped\"}");
        write(d.path(), "maps/mine/c.txt", b"the file halo3/fx/slashes.effect is on halo3\\fx\\spaced out");
        write(d.path(), "drafts/d.bin", b"\0\x01halo3\\fx\\binary\0\x07");
        write(d.path(), "maps/mine/level.map", b"halo3\\fx\\in_a_map");
        write(d.path(), "tags/halo3/index", b"halo3\\fx\\in_the_store");
        write(d.path(), "maps/cache/e", b"halo3\\fx\\in_the_cache");
        let named = Named::by_the_player(d.path(), Game::Halo3).unwrap();
        for path in ["plain", "escaped", "slashes", "spaced out", "binary"] {
            assert!(named.has(&key(&format!("halo3\\fx\\{path}"))), "{path}");
        }
        for path in ["in_a_map", "in_the_store", "in_the_cache", "other", "plainer"] {
            assert!(!named.has(&key(&format!("halo3\\fx\\{path}"))), "{path}");
        }
        assert!(!named.has(&key("halo1\\fx\\plain")));
    }

    #[test]
    fn a_path_across_two_reads_is_whole() {
        let mut text = vec![b'.'; (64 << 10) - 9];
        text.extend_from_slice(b"\nhalo1\\weapons\\rifle\n");
        let mut named = Named::default();
        named.read(&mut text.as_slice(), Game::Halo1).unwrap();
        assert!(named.has(&key("halo1\\weapons\\rifle")));
        assert!(!named.has(&key("halo1\\weapons\\pistol")));
    }

    #[test]
    fn only_what_is_converted_level_by_level_is_deleted() {
        assert!(deletes(Game::Halo1) && deletes(Game::Halo3));
        let d = tempfile::tempdir().unwrap();
        for game in Game::all().into_iter().filter(|g| !deletes(*g)) {
            assert!(hide(d.path(), game, &["e10".to_owned()]).is_err());
        }
    }
}
