//! Imported level records and the tag view used to assemble a level.
//! Source discovery, conversion and store mutation belong to the importers.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

pub mod away;
pub mod index;
pub mod key;
mod level;
pub mod picture;
mod view;

pub use level::{
    CLOUDS_FILE, LevelEntry, LevelInfo, LevelKind, MENU_PICTURE, PREVIEW_FILES, RallyPoint, SourceKind, WORLD_FILE, clouds_path,
    group_text, level_dir, parse_group, preview_path, world_path,
};
pub use view::{View, payload_of};

use std::collections::BTreeMap;
use std::path::Path;

use sha2::{Digest, Sha256};

/// A store entry could not be read.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A missing field, malformed value or unreadable file.
    #[error("{file}: {why}")]
    Corrupt {
        /// The file the importer or reader tried to load.
        file: String,
        /// What is wrong.
        why: String,
    },
}

/// The digest of the tag index and canonical entries in stem order.
/// The domain prefix is part of the on-disk format for every game.
pub fn revision(index: &str, levels: &BTreeMap<String, LevelEntry>) -> String {
    let mut h = Sha256::new();
    h.update(b"h1_store revision\0");
    h.update(index);
    for (stem, e) in levels {
        h.update(stem.as_bytes());
        h.update(b"\0");
        h.update(e.to_toml());
    }
    tags::repo::hex(&h.finalize())
}

/// Read the last committed revision without opening or creating the store.
pub fn read_revision(game: key::Game, root: &Path) -> Option<String> {
    hostfs::read_to_string(root.join(game.dir()).join("revision"))
        .ok()
        .map(|t| t.trim().to_owned())
        .filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use key::Game;
    use std::fs;

    #[test]
    fn bare_stems_use_store_order_and_qualified_names_select_a_folder() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        for game in Game::ALL {
            let dir = root.join(game.dir()).join("levels");
            fs::create_dir_all(&dir).unwrap();
            let entry = format!(
                r#"stem = "yard"
kind = "multiplayer"
source = "disc"
sandbox = "{game}"
scenario = 'scnr:{game}\levels\yard'

[variants]
'bitm:{game}\sky' = "copy"

[info.names]
en = "Yard"
"#,
                game = game.dir()
            );
            fs::write(dir.join("yard.toml"), entry).unwrap();
        }
        let bare = LevelEntry::read(root, "yard").unwrap().unwrap();
        assert_eq!(bare.sandbox, "halo1");
        assert_eq!(LevelEntry::list(root), [bare]);
        for name in ["halo3/yard", r"Halo3\yard", "halo3_yard"] {
            let (game, entry) = LevelEntry::find(root, name).unwrap().unwrap();
            assert_eq!(game, Game::Halo3);
            assert_eq!(entry.sandbox, "halo3");
            assert_eq!(entry.info.names["en"], "Yard");
            assert_eq!(entry.variants.values().next().unwrap(), "copy");
            assert_eq!(LevelEntry::from_toml(name, &entry.to_toml()).unwrap(), entry);
        }
        fs::remove_file(root.join("halo3/levels/yard.toml")).unwrap();
        assert_eq!(LevelEntry::find(root, "halo3/yard").unwrap(), None);
    }

    #[test]
    fn revisions_keep_the_on_disk_digest_and_game_specific_paths() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let digest = revision("fixture\n", &BTreeMap::new());
        assert_eq!(digest, "051977214132a21bfb66d472961ed3f7b83855aa6bae9d97cf79dce26e13a7fc");
        assert_eq!(read_revision(Game::Halo3, root), None);
        fs::create_dir(root.join("halo3")).unwrap();
        fs::write(root.join("halo3/revision"), format!("{digest}\n")).unwrap();
        assert_eq!(read_revision(Game::Halo3, root), Some(digest));
        assert_eq!(read_revision(Game::Halo1, root), None);
    }

    #[test]
    fn registered_guest_resolves_by_folder_map_name_and_tag_prefix() {
        let game = Game::new("fixture", "fixture\\", tags::repo::TagFormat::Halo2, "Fixture");
        Game::register(game);
        Game::register(game);
        assert_eq!(Game::all().iter().filter(|g| **g == game).count(), 1);
        assert!(Game::all().starts_with(&Game::ALL));

        let temp = tempfile::tempdir().unwrap();
        let levels = temp.path().join(game.dir()).join("levels");
        fs::create_dir_all(&levels).unwrap();
        fs::write(
            levels.join("stage.toml"),
            r#"stem = "stage"
kind = "campaign"
source = "disc"
sandbox = "halo2"
scenario = 'scnr:fixture\levels\stage'
"#,
        )
        .unwrap();
        for name in ["stage", "FIXTURE/stage", "fixture_stage"] {
            let (found, entry) = LevelEntry::find(temp.path(), name).unwrap().unwrap();
            assert_eq!(found, game);
            assert_eq!(Game::of_key(&entry.scenario), Some(game));
            assert_eq!(LevelEntry::list(temp.path()), [entry]);
        }
    }

    /// An invented mission of `bsps` in the store at `root`.
    fn mission(root: &Path, bsps: &[Option<&str>]) -> LevelEntry {
        use tags::repo::{Body, LooseTag, Node, Region, TagKey, TagRepo, Tree, Value};
        let node = |bytes: Vec<u8>, count: u32, size: u32, fields: Vec<(u32, Value)>| Node { bytes, count, size, align: 4, fields };
        let mut first = vec![0; 0x400];
        first[0x210..0x214].copy_from_slice(&(bsps.len() as u32).to_le_bytes());
        let named = |(i, name): (usize, &Option<&str>)| {
            let key = TagKey::new(map::FourCC(*b"sbsp"), (*name)?);
            Some((i as u32 * 0x44 + 0x14, Value::Ref(key)))
        };
        let tree = Tree {
            region: Region::Metadata,
            nodes: vec![
                node(first, 1, 0x400, vec![(0x210, Value::Block(1))]),
                node(vec![0; bsps.len() * 0x44], bsps.len() as u32, 0x44, bsps.iter().enumerate().filter_map(named).collect()),
            ],
            raws: Vec::new(),
            losses: Vec::new(),
            format: tags::repo::TagFormat::Halo2,
        };
        let key = TagKey::new(map::FourCC(*b"scnr"), r"halo3\levels\stage");
        TagRepo::create(root).unwrap().put(&LooseTag { key, body: Body::Tree(tree) }).unwrap();
        let entry = "stem = \"stage\"\nkind = \"campaign\"\nsource = \"disc\"\nsandbox = \"halo3\"\nscenario = 'scnr:halo3\\levels\\stage'\n";
        LevelEntry::from_toml("stage", entry).unwrap()
    }

    #[test]
    fn a_mission_s_structures_are_read_in_order_without_building_it() {
        let temp = tempfile::tempdir().unwrap();
        let entry = mission(temp.path(), &[Some(r"halo3\b_two"), None, Some(r"halo3\a_one")]);
        let read = entry.structures(temp.path()).unwrap();
        let paths: Vec<_> = read.iter().map(|k| k.as_ref().map(|k| k.path.as_str())).collect();
        assert_eq!(paths, [Some(r"halo3\b_two"), None, Some(r"halo3\a_one")]);
        let other = tempfile::tempdir().unwrap();
        tags::repo::TagRepo::create(other.path()).unwrap();
        assert!(entry.structures(other.path()).unwrap_err().to_string().contains("does not hold it"));
    }

    #[test]
    fn the_games_own_menu_picture_comes_before_a_rendered_card() {
        let temp = tempfile::tempdir().unwrap();
        let game_dir = temp.path().join("halo1");
        assert_eq!(preview_path(&game_dir, "bloodgulch"), None);
        let dir = level_dir(&game_dir, "bloodgulch");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("preview.png"), b"rendered").unwrap();
        assert_eq!(preview_path(&game_dir, "bloodgulch"), Some(dir.join("preview.png")));
        fs::write(dir.join(MENU_PICTURE), b"menu").unwrap();
        assert_eq!(preview_path(&game_dir, "bloodgulch"), Some(dir.join(MENU_PICTURE)));
    }
}
