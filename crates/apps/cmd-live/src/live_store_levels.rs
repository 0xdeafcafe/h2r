//! Halo 1 and Halo 3 levels the tag store builds, for the stats site's art
//! (docs/live/live-server/art/live-art.md, "Store levels"): the levels the
//! game lists as `halo1_<stem>` and `halo3_<stem>`
//! (`level_store::key::Game::map_name`, docs/games/h1/asset-store.md, "Map
//! names"), the names the game reports them by to Live
//! (`live_telemetry::game_info`).
//!
//! Each level's image is built as the game builds it
//! (`workspace::level_sandbox::SandboxLevels::image`, a hit when the game or
//! Studio built it already) and read through the same seekable store file
//! (`vfs::store_map::open_image`). The extractor reads maps from host files,
//! so [`write`] lays each image down under a scratch folder
//! ([`scratch`]); [`installed`] only reads the header and the image's build
//! id, so the art's cache key (`Disc::key`) is made without writing a byte.
//!
//! The build id (what the image was built from: the level's tags, the
//! sandbox and the packages) is the fingerprint: a re-imported or re-built
//! level extracts again, an untouched store does not. Levels are listed as
//! [`crate::live_halo1::Found`] so the disc takes them through
//! [`crate::live_art::Disc::add_halo1`] with `game` set on their entries.

use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};

use level_store::key::Game;
use level_store::{LevelEntry, LevelKind};
use vfs::level_map::LevelBuilds as _;

use crate::live_geometry::MapKind;
use crate::live_halo1::{Found, FoundMap, Halo1Map};

/// The header bytes the art's cache key reads of each map.
const HEAD: usize = 2048;

/// The folder [`write`] lays the maps down in: stable for a data root, so
/// the cache key does not depend on the output folder.
pub fn scratch(data: &Path) -> PathBuf {
    data.join("live-art-levels")
}

/// The `game` a store level's manifest entry carries.
fn game_of(game: Game) -> &'static str {
    game.dir()
}

/// Loads the content packages the game boots with (`boot::packages::baked`),
/// which carry the Halo 1 and Halo 3 sandboxes a level's image is built
/// against. The `h2` binary sets it at start; this crate cannot name
/// `boot`. Unset, levels are built against no packages and fail.
pub static PACKAGES: std::sync::OnceLock<fn() -> Vec<workspace::Loaded>> = std::sync::OnceLock::new();

/// The store, and its levels' builder, as the game boots them.
fn builds(data: &Path) -> Result<(workspace::level_sandbox::SandboxLevels, PathBuf), String> {
    let store = content::store::tags_root(data);
    if !store.is_dir() {
        return Err(format!("there is no tag store at {}", store.display()));
    }
    let keys = workspace::sandbox::keys_from_lines(&workspace::sandbox::key_lines(&store)?.join("\n"));
    let images = workspace::level::images_dir(data);
    let (levels, _) = workspace::level_sandbox::SandboxLevels::for_set_keys(
        store.clone(),
        images,
        PACKAGES.get().map(|load| load()).unwrap_or_default(),
        &keys,
    )?;
    Ok((levels, store))
}

/// The image of the level `name` (its qualified map name), opened.
fn open(
    levels: &mut workspace::level_sandbox::SandboxLevels,
    store: &Path,
    name: &str,
) -> Result<(String, tags::repo::StoreFile), String> {
    let image = levels
        .image(name, vfs::level_map::NATIVE)?
        .ok_or_else(|| format!("{name} is not a level the store builds"))?;
    let file = vfs::store_map::open_image(name, &image, store.join("raw"))?;
    Ok((image.id, file))
}

/// The level's texture packs, one a BSP: `<data>/materials/<stem>-bsp<N>/
/// textures.h2tp`, as the Halo 3 import writes them
/// (`level_packs::texture_pack::path_for`). A Halo 1 level has none.
fn texture_packs(data: &Path, stem: &str) -> Vec<PathBuf> {
    (0..64u16)
        .map(|n| level_packs::texture_pack::path_for(data, stem, n))
        .take_while(|p| p.is_file())
        .collect()
}

/// A level's picture: the store's own (`level_store::preview_path`),
/// else, for a Halo 1 campaign level, its card from the import
/// (`<data>/campaigns/halo1/cards/<level>.png`): the store keeps no
/// campaign pictures, and the art then needs no converted `.map`.
fn preview(data: &Path, store: &Path, game: Game, stem: &str) -> Option<PathBuf> {
    level_store::preview_path(&store.join(game.dir()), stem).or_else(|| {
        let card = crate::h1_import::campaign_dir(data)
            .join(content::names::CARDS_DIR)
            .join(format!("{stem}.png"));
        (game == Game::Halo1 && card.is_file()).then_some(card)
    })
}

/// A level's display name: English, else whichever language the import has.
fn display_name(entry: &LevelEntry) -> String {
    let names = &entry.info.names;
    names
        .get("en")
        .or_else(|| names.values().next())
        .cloned()
        .unwrap_or_default()
}

/// Every Halo 1 and Halo 3 level of the store under the data root `data`,
/// by its qualified map name, with its header, size and build id read from
/// its image. A level whose image does not build is said on stderr and left
/// out. Empty when there is no store. The maps' files do not exist until
/// [`write`].
pub fn installed(data: &Path) -> Found {
    let store = content::store::tags_root(data);
    let entries: Vec<(Game, LevelEntry)> = Game::ALL
        .into_iter()
        .flat_map(|g| LevelEntry::list_in(g, &store).into_iter().map(move |e| (g, e)))
        .collect();
    if entries.is_empty() {
        return Found::default();
    }
    let mut built = match builds(data) {
        Ok((levels, store)) => (levels, store),
        Err(e) => {
            eprintln!("store levels: not read: {e}");
            return Found::default();
        }
    };
    let (levels, store) = (&mut built.0, &built.1);
    let folder = scratch(data);
    let mut maps = Vec::new();
    let mut stamp = String::new();
    for (game, entry) in entries {
        let name = game.map_name(&entry.stem);
        // A reader that panics on one level's image says so and goes on.
        let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<_, String> {
            let (id, mut file) = open(levels, store, &name)?;
            let size = u32::try_from(file.len()).map_err(|_| "its image is over 4 GiB".to_string())?;
            let mut head = vec![0u8; HEAD.min(size as usize)];
            file.read_exact(&mut head).map_err(|e| e.to_string())?;
            Ok((id, size, head))
        }))
        .unwrap_or_else(|_| Err("the image reader panicked".into()));
        let (id, size, head) = match read {
            Ok(v) => v,
            Err(e) => {
                eprintln!("store levels: {name}: {e}");
                continue;
            }
        };
        stamp.push_str(&format!("{name}={id}\n"));
        maps.push(FoundMap {
            stem: name.clone(),
            path: folder.join(format!("{name}.map")),
            size,
            head,
            kind: match entry.kind {
                LevelKind::Campaign => MapKind::Campaign,
                LevelKind::Multiplayer => MapKind::Multiplayer,
            },
            info: Halo1Map {
                name: display_name(&entry),
                preview: preview(data, &store, game, &entry.stem),
                game: Some(game_of(game).to_string()),
                packs: texture_packs(data, &entry.stem),
            },
        });
    }
    Found {
        maps,
        failed: Vec::new(),
        stamp: (!stamp.is_empty()).then(|| format!("store levels\n{stamp}").into_bytes()),
    }
}

/// Lays the images of the levels `names` (from
/// [`crate::live_art::Disc::store_level_names`]) down as map files under
/// `folder` ([`scratch`]). A level that cannot be written is returned as a
/// line to say; its geometry then lands in the manifest's `skipped`.
pub fn write(data: &Path, folder: &Path, names: &[String]) -> Vec<String> {
    let mut notices = Vec::new();
    if names.is_empty() {
        return notices;
    }
    let _ = std::fs::remove_dir_all(folder);
    if let Err(e) = std::fs::create_dir_all(folder) {
        return vec![format!("{}: {e}", folder.display())];
    }
    let (mut levels, store) = match builds(data) {
        Ok(v) => v,
        Err(e) => return vec![format!("not read: {e}")],
    };
    for name in names {
        let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| -> Result<(), String> {
            let (_, mut file) = open(&mut levels, &store, name)?;
            let to = folder.join(format!("{name}.map"));
            let mut out = BufWriter::new(File::create(&to).map_err(|e| format!("{}: {e}", to.display()))?);
            std::io::copy(&mut file, &mut out).map_err(|e| e.to_string())?;
            std::io::Write::flush(&mut out).map_err(|e| e.to_string())
        }))
        .unwrap_or_else(|_| Err("the image reader panicked".into()));
        if let Err(e) = done {
            notices.push(format!("{name}: {e}"));
        }
    }
    notices
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_store_has_no_levels() {
        let root = std::env::temp_dir().join(format!("h2-store-art-{}", std::process::id()));
        assert_eq!(installed(&root), Found::default());
        assert!(write(&root, &scratch(&root), &[]).is_empty());
    }

    #[test]
    fn a_halo1_level_without_a_store_picture_takes_its_campaign_card() {
        let root = std::env::temp_dir().join(format!("h2-store-art-card-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let store = content::store::tags_root(&root);
        assert_eq!(preview(&root, &store, Game::Halo1, "a10"), None);
        let cards = crate::h1_import::campaign_dir(&root).join(content::names::CARDS_DIR);
        std::fs::create_dir_all(&cards).unwrap();
        std::fs::write(cards.join("a10.png"), b"png").unwrap();
        assert_eq!(preview(&root, &store, Game::Halo1, "a10"), Some(cards.join("a10.png")));
        assert_eq!(preview(&root, &store, Game::Halo3, "a10"), None, "a card is Halo 1's");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_scratch_folder_belongs_to_the_data_root() {
        assert_eq!(scratch(Path::new("/d")), Path::new("/d/live-art-levels"));
    }
}
