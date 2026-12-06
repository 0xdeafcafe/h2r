//! The sandbox a level loads in, the store's levels, and what the loaded
//! level was built for (docs/tools/h1/asset-store.md, "Settings" and
//! "Build on load").
//!
//! | Piece | Who sets it | Who reads it |
//! |---|---|---|
//! | the sandbox in force ([`set`]; `game.sandbox`, [`install`]) | the "Sandbox" row (`crate::h1_options`), `--set game.sandbox=<id>` | the vfs level backend, at each open of a level |
//! | the data partition's level paths ([`level_paths`]) | `crate::new_maps`, one content offer per store multiplayer level | the vfs level backend over the data partition |
//! | what each loaded level was built for ([`record`], [`loaded`]) | the boot's level builds, as each image is served | `crate::health` (its `health`), `crate::hud` (its `hud`), `crate::loaded_map` (its `formats`) |
//! | the store's levels ([`store_levels`]) | `h2 import halo1` (`<data>/tags/halo1/levels/`), `h2 import halo3` (`<data>/tags/halo3/levels/`) | `crate::level_boot` (`--level`), `crate::new_maps`, `crate::campaigns` |
//!
//! All of it is safe from any thread and takes no guest memory. A level
//! open now keeps what it opened with; `boot::map_slots` drops the game's
//! cached copy of a level whose image changed (`Backend::map_changed`).
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

pub use vfs::level_map::NATIVE;
use vfs::level_map::{ActiveSandbox, LevelPaths};

static ACTIVE: LazyLock<ActiveSandbox> = LazyLock::new(ActiveSandbox::default);
static PATHS: LazyLock<LevelPaths> = LazyLock::new(LevelPaths::default);
static LOADED: LazyLock<Mutex<HashMap<String, Built>>> = LazyLock::new(Mutex::default);

/// Tests that move the sandbox in force hold this, so they don't race.
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

/// Puts sandbox `id` (`native` or a sandbox of the set) in force: each
/// level's next open is built for it.
pub fn set(id: &str) {
    ACTIVE.set(id);
}

/// The sandbox id in force.
pub fn get() -> String {
    ACTIVE.get()
}

/// The sandbox in force, as the VFS's level backend holds it.
pub fn active() -> ActiveSandbox {
    ACTIVE.clone()
}

/// The data partition's level paths, as the VFS's level backend holds them.
pub fn level_paths() -> LevelPaths {
    PATHS.clone()
}

/// Sets the sandbox from `store`'s `game.sandbox` now, and again each time
/// it changes. Once, at boot.
pub fn install(store: &settings::Store) {
    set(crate::setting_defs::game_sandbox(store));
    store.on_change(crate::setting_defs::GAME_SANDBOX.key, move |v| {
        let settings::Value::Int(v) = v else {
            return;
        };
        let settings::Kind::Choice(choices) = crate::setting_defs::GAME_SANDBOX.kind else {
            return;
        };
        if let Some(c) = choices.iter().find(|c| c.value == *v) {
            set(c.name);
        }
    });
}

/// What a served level's image was built for: its entry's sandbox and the
/// two things a sandbox changes beside its tags.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// The sandbox id.
    pub sandbox: String,
    /// Its `health` is Halo 1's.
    pub halo1_health: bool,
    /// Its `hud` is Halo 1's.
    pub halo1_hud: bool,
    /// Its `hud` is Halo 3's (docs/tools/h3/hud.md).
    pub halo3_hud: bool,
    /// The image's format table: each tag in Halo 1's or Halo 3's format,
    /// by datum. [`crate::loaded_map::republish`] installs it for the native
    /// simulation (`sim_tags::formats`) at each start.
    pub formats: tags::repo::FormatTable,
}

/// Records that the level `name` (the map's name, any case) is served from
/// an image built as `built`, or from its own file (`None`).
pub fn record(name: &str, built: Option<Built>) {
    let mut loaded = LOADED.lock().unwrap_or_else(|e| e.into_inner());
    let key = name.trim().to_ascii_lowercase();
    match built {
        Some(b) => {
            loaded.insert(key, b);
        }
        None => {
            loaded.remove(&key);
        }
    }
}

/// What the level `name` (the loaded map's name) was built for, when it is
/// served from a built image.
pub fn loaded(name: &str) -> Option<Built> {
    LOADED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&name.trim().to_ascii_lowercase())
        .cloned()
}

/// The cloud layer file the import converted for the map `name` when it is
/// served from a store level's built image ([`loaded`]):
/// `<data>/tags/<game>/levels/<stem>/clouds.yaml` (`h1store::clouds_path`;
/// docs/tools/h1/assets/sky.md, "Clouds"). `None` for a disc map, or a name
/// the store has no level of. The file may be absent: the level's sky has
/// no cloud layer.
pub fn level_clouds(data_root: &Path, name: &str) -> Option<std::path::PathBuf> {
    loaded(name)?;
    h1store::clouds_path(&content::store::tags_root(data_root), name.trim())
}

/// A level of the store (`<data>/tags/<game>/levels/<stem>.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreLevel {
    /// The store's stem.
    pub stem: String,
    /// The store folder of the game it was imported from (`halo1`,
    /// `halo3`): its entry and card are in `<data>/tags/<folder>/levels/`.
    pub folder: &'static str,
    /// Its scenario's path: the game opens `<basename of it>.map`.
    pub scenario: String,
    pub kind: crate::level_boot::Kind,
    /// Imported from a community map (`h1store::SourceKind::official` is
    /// false): the map select lists it under Custom Maps.
    pub community: bool,
}

impl StoreLevel {
    /// The map file's stem the game opens it by: its scenario's basename.
    pub fn map(&self) -> &str {
        self.scenario.rsplit('\\').next().unwrap_or(&self.stem)
    }
}

fn store_level(game: h1store::key::Game, e: h1store::LevelEntry) -> StoreLevel {
    StoreLevel {
        kind: match e.kind {
            h1store::LevelKind::Campaign => crate::level_boot::Kind::Campaign,
            h1store::LevelKind::Multiplayer => crate::level_boot::Kind::Multiplayer,
        },
        folder: game.dir(),
        community: !e.source.official(),
        scenario: e.scenario.path,
        stem: e.stem,
    }
}

/// The store's levels, by stem: every entry `h2 import halo1` and
/// `h2 import halo3` wrote. A stem two games hold is the first's
/// (`h1store::key::Game::ALL`), as `h1store::LevelEntry::read` finds it.
pub fn store_levels(data_root: &Path) -> Vec<StoreLevel> {
    let root = content::store::tags_root(data_root);
    let mut out: Vec<StoreLevel> = Vec::new();
    for game in h1store::key::Game::ALL {
        for e in h1store::LevelEntry::list_in(game, &root) {
            if out.iter().any(|l| l.stem == e.stem) {
                continue;
            }
            out.push(store_level(game, e));
        }
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    out
}

/// The levels of one game's store folder (`halo1`, `halo3`), by stem, with
/// no other game's entry hiding one of the same stem.
pub fn game_levels(data_root: &Path, game: h1store::key::Game) -> Vec<StoreLevel> {
    let root = content::store::tags_root(data_root);
    h1store::LevelEntry::list_in(game, &root)
        .into_iter()
        .map(|e| store_level(game, e))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sandbox_and_the_loaded_levels_hold_what_was_set() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set("halo2");
        assert_eq!(get(), "halo2");
        assert_eq!(active().get(), "halo2", "the VFS's handle sees it");
        set(NATIVE);
        let b = Built {
            sandbox: "halo1".into(),
            halo1_health: true,
            halo1_hud: true,
            halo3_hud: false,
            formats: Default::default(),
        };
        record("BloodGulch", Some(b.clone()));
        assert_eq!(loaded("bloodgulch"), Some(b));
        record("bloodgulch", None);
        assert_eq!(loaded("bloodgulch"), None);
    }

    #[test]
    fn the_setting_moves_the_sandbox() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = settings::Store::defaults(crate::setting_defs::ALL);
        install(&s);
        assert_eq!(get(), NATIVE);
        s.set(
            crate::setting_defs::GAME_SANDBOX.key,
            settings::Value::Int(crate::setting_defs::SANDBOX_HALO1),
        )
        .unwrap();
        assert_eq!(get(), "halo1");
        s.set(
            crate::setting_defs::GAME_SANDBOX.key,
            settings::Value::Int(crate::setting_defs::SANDBOX_NATIVE),
        )
        .unwrap();
        assert_eq!(get(), NATIVE);
    }

    #[test]
    fn store_levels_list_the_entries_with_the_map_they_open() {
        let d = std::env::temp_dir().join(format!("h2-sandbox-levels-{}", std::process::id()));
        let levels = content::store::tags_root(&d).join("halo1").join("levels");
        std::fs::create_dir_all(&levels).unwrap();
        std::fs::write(
            levels.join("island_v2.toml"),
            "stem = \"island_v2\"\nkind = \"multiplayer\"\nsource = \"ce\"\nsandbox = \"halo1\"\nscenario = \"scnr:halo1\\\\levels\\\\ce\\\\island\"\n",
        )
        .unwrap();
        std::fs::write(
            levels.join("a10.toml"),
            "stem = \"a10\"\nkind = \"campaign\"\nsource = \"disc\"\nsandbox = \"halo1\"\nscenario = \"scnr:halo1\\\\levels\\\\a10\\\\a10\"\n",
        )
        .unwrap();
        let halo3 = content::store::tags_root(&d).join("halo3").join("levels");
        std::fs::create_dir_all(&halo3).unwrap();
        std::fs::write(
            halo3.join("guardian.toml"),
            "stem = \"guardian\"\nkind = \"multiplayer\"\nsource = \"disc\"\nsandbox = \"halo2\"\nscenario = \"scnr:halo3\\\\levels\\\\multi\\\\guardian\\\\guardian\"\n",
        )
        .unwrap();
        let levels = store_levels(&d);
        let _ = std::fs::remove_dir_all(&d);
        let got: Vec<(&str, &str, &str, crate::level_boot::Kind)> =
            levels.iter().map(|l| (l.stem.as_str(), l.map(), l.folder, l.kind)).collect();
        assert_eq!(
            got,
            [
                ("a10", "a10", "halo1", crate::level_boot::Kind::Campaign),
                ("guardian", "guardian", "halo3", crate::level_boot::Kind::Multiplayer),
                ("island_v2", "island", "halo1", crate::level_boot::Kind::Multiplayer),
            ]
        );
        // Only the community map's level (source `ce`) is the community's.
        let community: Vec<&str> =
            levels.iter().filter(|l| l.community).map(|l| l.stem.as_str()).collect();
        assert_eq!(community, ["island_v2"]);
    }
}
