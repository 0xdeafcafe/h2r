//! The converted levels as Studio's page asks for them
//! (docs/apps/web-runtime/web-content.md, "Studio on the page"): what is on
//! the visitor's Halo 1 or Halo 3 disc, what the data root's store holds of
//! it, and one level of the store as the map file the game would load.
//!
//! The page runs this module in a worker of its own with no machine: the
//! discs, the data root (`h2rt_data_open`) and the import steps
//! (`h2rt_import`) are the game's, so a level converted for one is there for
//! the other. A level's file is `workspace::level_sandbox`'s image, the one
//! [`crate::levels::serve`] serves the game, and is kept in the same place.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::Context;
use hostfs::PathExt;
use level_store::LevelEntry;
use level_store::key::Game;
use serde::Serialize;
use tags::repo::StoreFile;

use crate::extra::{ExtraDiscs, Kind};

/// The maps of Halo 1 that are no level, on the disc or in a folder of loose
/// maps.
const NO_LEVEL: [&str; 4] = ["ui", "bitmaps", "sounds", "loc"];

/// A level on a disc or in a folder of loose maps, by its file's name.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct OnDisc {
    pub stem: String,
    pub bytes: u64,
}

/// A level the store has, or one that did not convert.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The game's folder in the store: `halo1` or `halo3`.
    pub game: String,
    pub stem: String,
    /// The map file's name without `.map`: `halo1_a10`.
    pub map: String,
    /// `campaign` or `multiplayer`; empty for one that did not convert.
    pub kind: String,
    /// The level's own name in English, when its source has one.
    pub name: String,
    /// The store has the level, so it opens.
    pub opens: bool,
    /// How many of its tags did not convert.
    pub errors: usize,
    /// The first of those, in words.
    pub why: String,
    /// What its map file is built from: another when the level, or anything of
    /// its game, was converted again.
    pub rev: String,
}

fn stem_of(file: &str) -> Option<&str> {
    let (stem, end) = file.rsplit_once('.')?;
    end.eq_ignore_ascii_case("map").then_some(stem)
}

fn is_level(stem: &str) -> bool {
    !NO_LEVEL.iter().any(|n| n.eq_ignore_ascii_case(stem))
}

/// The levels of the visitor's `kind` disc, and for Halo 1 of the folders
/// `ce` of loose maps, in the order of their names. A name met twice is the
/// disc's, as the import has it.
pub fn on_disc(kind: Kind, extras: &ExtraDiscs, ce: &[PathBuf]) -> Result<Vec<OnDisc>, String> {
    let mut found: BTreeMap<String, u64> = BTreeMap::new();
    let disc = match kind {
        Kind::Halo1 => crate::halo1::disc(extras),
        Kind::Halo3 => crate::halo3::disc(extras),
        Kind::MapPack => return Err("the Map Pack's levels are Halo 2's own".into()),
    };
    if let Some(disc) = disc {
        let read = || -> anyhow::Result<Vec<(String, u64)>> {
            let entries = tag_repo_build::drive::disc_entries(&mut disc.open()?).context("listing its maps")?;
            Ok(match kind {
                Kind::Halo3 => {
                    let playable = h3_import::h3_store_import::playable_maps(&disc)?;
                    let size = |stem: &str| entries.iter().find(|e| e.stem.eq_ignore_ascii_case(stem)).map_or(0, |e| e.len);
                    playable.into_iter().map(|stem| { let len = size(&stem); (stem, len) }).collect()
                }
                _ => entries.into_iter().filter(|e| is_level(&e.stem)).map(|e| (e.stem.to_ascii_lowercase(), e.len)).collect(),
            })
        };
        found.extend(read().map_err(|e| format!("the {} disc: {e:#}", kind.name()))?);
    }
    for dir in ce {
        for entry in hostfs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            if let Some(stem) = stem_of(&name).filter(|s| is_level(s)) {
                let bytes = hostfs::metadata(&path).map_or(0, |m| m.len());
                found.entry(stem.to_ascii_lowercase()).or_insert(bytes);
            }
        }
    }
    Ok(found.into_iter().map(|(stem, bytes)| OnDisc { stem, bytes }).collect())
}

/// What `errors.txt` of a game's store folder says of each level: how many
/// errors, and the first.
fn errors(text: &str) -> BTreeMap<String, (usize, String)> {
    let mut out: BTreeMap<String, (usize, String)> = BTreeMap::new();
    for line in text.lines() {
        let parts: Vec<&str> = line.splitn(6, '\t').collect();
        let ["error", level, group, path, why, ..] = parts[..] else { continue };
        let of = out.entry(level.to_owned()).or_insert_with(|| (0, format!("{group} {path}: {why}")));
        of.0 += 1;
    }
    out
}

/// Every level of Halo 1 and Halo 3 the store under `data` has, and every one
/// it was told would not convert.
pub fn rows(data: &Path) -> Vec<Row> {
    let store = content::store::tags_root(data);
    let mut out = Vec::new();
    for game in [Game::Halo1, Game::Halo3] {
        let text = hostfs::read_to_string(store.join(game.dir()).join("errors.txt")).unwrap_or_default();
        let mut said = errors(&text);
        let rev = format!("{}.{}", level_store::read_revision(game, &store).unwrap_or_default(), workspace::level_sandbox::SANDBOX_BUILD_VERSION);
        let row = |stem: &str, (errors, why): (usize, String)| Row {
            game: game.dir().to_owned(),
            map: game.map_name(stem),
            stem: stem.to_owned(),
            kind: String::new(),
            name: String::new(),
            opens: false,
            errors,
            why,
            rev: rev.clone(),
        };
        for entry in LevelEntry::list_in(game, &store) {
            let said = said.remove(&entry.stem).unwrap_or_default();
            out.push(Row {
                kind: match entry.kind {
                    level_store::LevelKind::Campaign => "campaign",
                    level_store::LevelKind::Multiplayer => "multiplayer",
                }
                .to_owned(),
                name: entry.info.names.get("en").cloned().unwrap_or_default(),
                opens: true,
                ..row(&entry.stem, said)
            });
        }
        // An error a level only shares with others is under no level's name.
        out.extend(said.into_iter().filter(|(stem, _)| !stem.is_empty() && !stem.starts_with('*')).map(|(stem, said)| row(&stem, said)));
    }
    out
}

/// The level of the store called `map` (`halo1_a10`) as the game would load
/// it, built when the store has no image of it.
pub fn level_file(data: &Path, packages: &crate::content::Packages, map: &str) -> Result<StoreFile, String> {
    use vfs::level_map::LevelBuilds as _;
    let store = content::store::tags_root(data);
    if !store.fs_exists() {
        return Err("nothing is converted yet".into());
    }
    let images = workspace::level::images_dir(data);
    let (mut levels, said) = workspace::level_sandbox::SandboxLevels::for_set(store.clone(), images, packages.loaded.clone())?;
    for line in said {
        log(&line);
    }
    let image = levels
        .image(map, vfs::level_map::NATIVE)?
        .ok_or_else(|| format!("{map} is not a converted level"))?;
    // The image is kept for the next time, and for the game.
    if let Err(why) = crate::data_root::sync() {
        log(&why);
    }
    vfs::store_map::open_image(map, &image, store.join("raw"))
}

#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
fn log(line: &str) {
    crate::host::log_line(line);
}

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn log(line: &str) {
    eprintln!("{line}");
}

/// The level the page reads now, and the packages every level is built with.
#[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
pub mod page {
    use super::*;
    use std::cell::RefCell;

    thread_local! {
        static SET: RefCell<Option<crate::content::Packages>> = const { RefCell::new(None) };
        static OPEN: RefCell<Option<StoreFile>> = const { RefCell::new(None) };
    }

    /// What a level is built and read with, which `h2rt_init` installs for
    /// the game. Once a module.
    fn ready() {
        SET.with(|set| {
            set.borrow_mut().get_or_insert_with(|| {
                crate::host::log_panics();
                tags::defs::install(tag_defs_data::FILES);
                crate::content::register_games();
                crate::services::content_set()
            });
        });
    }

    fn json(value: &impl Serialize) -> Result<Vec<u8>, String> {
        serde_json::to_vec(value).map_err(|e| e.to_string())
    }

    pub fn disc(kind: Kind) -> Result<Vec<u8>, String> {
        ready();
        json(&on_disc(kind, &crate::extra::given(), &crate::sources::mount())?)
    }

    pub fn list() -> Result<Vec<u8>, String> {
        ready();
        json(&rows(&content::store::default_data_root()))
    }

    /// Open `map` for [`read`]: its length and its hash.
    pub fn open(map: &str) -> Result<Vec<u8>, String> {
        ready();
        let data = content::store::default_data_root();
        let file = SET.with(|set| level_file(&data, set.borrow().as_ref().expect("ready"), map))?;
        let said = json(&serde_json::json!({ "bytes": file.len(), "hash": file.file_hash() }))?;
        OPEN.with(|open| *open.borrow_mut() = Some(file));
        Ok(said)
    }

    /// `len` bytes of the open level at `offset`, fewer at its end.
    pub fn read(offset: u64, len: usize) -> Result<Vec<u8>, String> {
        OPEN.with(|open| {
            let mut open = open.borrow_mut();
            let file = open.as_mut().ok_or("no level is open")?;
            let mut bytes = vec![0u8; len];
            let n = file.read_at(offset, &mut bytes).map_err(|e| e.to_string())?;
            bytes.truncate(n);
            Ok(bytes)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::disc::BytesDisc;
    use h3_import::fixtures::{RETAIL_MISSIONS, RETAIL_MULTIPLAYER, fixture_disc, retail_listing};

    #[test]
    fn a_halo_3_disc_lists_what_can_be_played() {
        let extras = ExtraDiscs::none().with(Kind::Halo3, BytesDisc(fixture_disc(&retail_listing())));
        let found = on_disc(Kind::Halo3, &extras, &[]).unwrap();
        assert_eq!(found.len(), RETAIL_MULTIPLAYER.len() + RETAIL_MISSIONS.len());
        assert!(found.iter().any(|l| l.stem == "guardian") && !found.iter().any(|l| l.stem == "mainmenu"));
    }

    #[test]
    fn a_folder_of_loose_maps_lists_its_levels_and_not_its_resources() {
        let dir = tempfile::tempdir().unwrap();
        for file in ["dangercanyon.map", "Infinity.MAP", "bitmaps.map", "ui.map", "readme.txt"] {
            std::fs::write(dir.path().join(file), b"map").unwrap();
        }
        let found = on_disc(Kind::Halo1, &ExtraDiscs::none(), &[dir.path().to_owned()]).unwrap();
        let named: Vec<_> = found.iter().map(|l| (&l.stem[..], l.bytes)).collect();
        assert_eq!(named, [("dangercanyon", 3), ("infinity", 3)]);
    }

    #[test]
    fn a_disc_that_does_not_read_says_which() {
        let extras = ExtraDiscs::none().with(Kind::Halo1, BytesDisc(vec![0; 16]));
        let why = on_disc(Kind::Halo1, &extras, &[]).unwrap_err();
        assert!(why.starts_with("the Halo 1 disc: "), "{why}");
    }

    #[test]
    fn the_store_lists_its_levels_and_those_that_did_not_convert() {
        let data = tempfile::tempdir().unwrap();
        let dir = content::store::tags_root(data.path()).join("halo1");
        std::fs::create_dir_all(dir.join("levels")).unwrap();
        std::fs::write(
            dir.join("levels/a10.toml"),
            "stem = 'a10'\nkind = 'campaign'\nsource = 'disc'\nsandbox = 'halo1'\nscenario = 'scnr:halo1\\levels\\a10\\a10'\n",
        )
        .unwrap();
        std::fs::write(
            dir.join("errors.txt"),
            "error\ta10\tshad\thalo1\\glass\tno such pass\nerror\ta10\tshad\thalo1\\wall\tno such pass\nerror\tc10\tsbsp\thalo1\\c10\ttoo large\t30\nerror\t*after the levels\tbipd\tx\ty\n",
        )
        .unwrap();
        let rows = rows(data.path());
        let said: Vec<_> = rows.iter().map(|r| (&r.map[..], r.opens, r.errors, &r.kind[..])).collect();
        assert_eq!(said, [("halo1_a10", true, 2, "campaign"), ("halo1_c10", false, 1, "")]);
        assert_eq!(rows[0].why, "shad halo1\\glass: no such pass");
    }

    #[test]
    fn a_level_with_nothing_converted_is_refused_in_words() {
        let data = tempfile::tempdir().unwrap();
        let why = level_file(data.path(), &crate::services::content_set(), "halo1_a10").err().unwrap();
        assert_eq!(why, "nothing is converted yet");
    }
}
