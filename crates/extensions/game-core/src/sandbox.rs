//! The sandbox a level loads in, the store's levels, and what the loaded
//! level was built for (docs/games/h1/asset-store.md, "Settings" and
//! "Build on load").
//!
//! | Piece | Who sets it | Who reads it |
//! |---|---|---|
//! | the sandbox in force ([`set`], [`install`]) | the sandbox rows (`crate::h1_options`) and `--set game.sandbox=<id>` | the vfs level backend, at each open of a level; `sandbox.apply` (boot's `sandbox_apply`), which builds the running level for it and reloads it |
//! | the data partition's level paths ([`level_paths`]) | `crate::new_maps`, one content offer per store multiplayer level | the vfs level backend over the data partition |
//! | what each loaded level was built for ([`record`], [`loaded`]) | the boot's level builds, as each image is served | `crate::health` (its `health`), `crate::hud` (its `hud`), `crate::loaded_map` (its `formats`) |
//! | the store's levels ([`store_levels`]) | `h2 import halo1` (`<data>/tags/halo1/levels/`), `h2 import halo3` (`<data>/tags/halo3/levels/`) | `crate::level_boot` (`--level`), `crate::new_maps`, `crate::campaigns` |
//!
//! All of it is safe from any thread and takes no guest memory. A level
//! open now keeps what it opened with; `crate::map_slots` drops the game's
//! cached copy of a level whose image changed (`Backend::map_changed`),
//! the running level's included when a game is queued.
use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

pub use vfs::level_map::NATIVE;
use vfs::level_map::{ActiveSandbox, LevelPaths, SandboxOffer};

static ACTIVE: LazyLock<ActiveSandbox> = LazyLock::new(ActiveSandbox::default);
static PATHS: LazyLock<LevelPaths> = LazyLock::new(LevelPaths::default);
/// Each physics and one more: a level's resolves past this drop the oldest.
const RESOLVES_KEPT: usize = 4;

#[derive(Default)]
struct Served {
    // Each level's resolves, newest last, `None` for one served from its
    // own file: the vfs resolves a level ahead for sandboxes other than
    // the one the game opened it under.
    images: HashMap<String, Vec<(String, Option<Built>)>>,
    // The cache header keeps the short name, even when the slot opened
    // a qualified file. Select by the active slot, never the last VFS read.
    active: Option<(String, String)>,
}

impl Served {
    fn activate(&mut self, path: Option<&str>) {
        self.active = path.and_then(|p| {
            let file = p.rsplit('\\').next()?.to_ascii_lowercase();
            let (game, bare) = level_store::key::split_map_name(file.strip_suffix(".map")?)?;
            Some((bare.to_owned(), format!("{}/{bare}", game.dir())))
        });
    }

    /// What the level the header names `name` was built for, by the image
    /// it was opened from (`opened`), else by its newest resolve.
    fn find(&self, name: &str, opened: impl Fn(&str) -> Option<String>) -> Option<&Built> {
        let key = self.active.as_ref().filter(|(bare, _)| bare == name)
            .map_or(name, |(_, qualified)| qualified.as_str());
        let resolves = self.images.get(key)?;
        let from = opened(key).and_then(|id| resolves.iter().find(|(image, _)| *image == id));
        from.or(resolves.last())?.1.as_ref()
    }

    fn record(&mut self, name: String, built: Option<Built>) {
        let image = built.as_ref().map(|b| b.image.clone()).unwrap_or_default();
        let resolves = self.images.entry(name).or_default();
        resolves.retain(|(id, _)| *id != image);
        if resolves.len() == RESOLVES_KEPT {
            resolves.remove(0);
        }
        resolves.push((image, built));
    }
}

static LOADED: LazyLock<Mutex<Served>> = LazyLock::new(Mutex::default);

pub(crate) fn activate(path: Option<&str>) {
    LOADED.lock().unwrap_or_else(|e| e.into_inner()).activate(path);
}

/// Tests that move the sandbox in force hold this, so they don't race.
#[cfg(test)]
pub static TEST_LOCK: Mutex<()> = Mutex::new(());

/// The sandbox a headless run decided for itself (`h2 sim`, the match's
/// `sandbox` key): the run's own, held in memory only. It beats the
/// settings file's preset and per-axis values, the environment and the
/// flags, and nothing is written to the user's settings
/// ([`set_run_override`]).
static RUN_OVERRIDE: Mutex<Option<String>> = Mutex::new(None);

/// The preset value of sandbox `id` (`native`, `halo1`, `halo2`,
/// `halo3`), as the settings hold it.
fn preset_value(id: &str) -> Option<i64> {
    use crate::setting_defs::{SANDBOX_HALO1, SANDBOX_HALO2, SANDBOX_HALO3, SANDBOX_NATIVE};
    match id {
        NATIVE => Some(SANDBOX_NATIVE),
        "halo1" => Some(SANDBOX_HALO1),
        "halo2" => Some(SANDBOX_HALO2),
        "halo3" => Some(SANDBOX_HALO3),
        _ => None,
    }
}

/// The run decides the sandbox: every level opens in `id` (`native`,
/// `halo1`, `halo2` or `halo3`) whatever the settings file, its saved
/// axes, the environment or a flag say, for this process only: the
/// settings are not written. `None` takes it back. An unknown id is an
/// error.
pub fn set_run_override(id: Option<&str>) -> Result<(), String> {
    if let Some(id) = id
        && preset_value(id).is_none()
    {
        return Err(format!("unknown sandbox {id:?} (native, halo1, halo2, halo3)"));
    }
    *RUN_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = id.map(str::to_owned);
    if let Some(id) = id {
        set(id);
    }
    Ok(())
}

/// Play accepts package sources as well as presets. Validate the full mix
/// against this launch's package set before installing any of it. Headless
/// scenario requests retain the narrower preset contract.
pub fn set_play_mix(id: &str, installed: &[&str]) -> Result<(), String> {
    let mix = vfs::level_map::Mix::parse(id)?;
    for (axis, source) in mix.axes() {
        if preset_value(source).is_none() && !installed.contains(&source) {
            return Err(format!("Sandbox source {source:?} for {axis} is not installed"));
        }
    }
    let id = mix.id();
    *RUN_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()) = Some(id.clone());
    set(&id);
    Ok(())
}

/// The sandbox the run decided ([`set_run_override`]).
pub fn run_override() -> Option<String> {
    RUN_OVERRIDE.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Puts sandbox `id` (`native` or a sandbox of the set) in force: each
/// level's next open is built for it.
pub fn set(id: &str) {
    ACTIVE.set(id);
}

/// The sandbox a boot starts levels in: [`NATIVE`] when the boot asked for
/// native levels (`Host::levels_native`), else `saved`, the id the settings
/// say. `saved` is not read for a native boot.
pub fn boot_id(levels_native: bool, saved: impl FnOnce() -> String) -> String {
    if levels_native {
        NATIVE.to_owned()
    } else if let Some(id) = run_override() {
        id
    } else {
        saved()
    }
}

/// The sandbox id in force.
pub fn get() -> String {
    ACTIVE.get()
}

/// The sandboxes the set offers, as the boot resolved them against the
/// store (`boot::store_status::level_serve`); `None` until a boot says.
static OFFERED: Mutex<Option<Vec<SandboxOffer>>> = Mutex::new(None);

/// Names the content of a store level by its build identity.
pub type Fingerprints = std::sync::Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

/// What names a store level's built content (`boot::store_status::level_serve`
/// puts it): `None` until a boot says.
static FINGERPRINTS: Mutex<Option<Fingerprints>> = Mutex::new(None);

/// Puts the function that names a store level's built content by the
/// store's recorded build identity (`workspace::level::Level::id`), which
/// moves with the level's source and the packages laid over it. It never
/// waits: `None` for a level it cannot name now.
pub fn set_fingerprints(f: Fingerprints) {
    *FINGERPRINTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(f);
}

/// The fingerprint of the store level whose map file is `map`
/// (`halo1_a30`), as [`set_fingerprints`] names it; `None` when no boot
/// has said or the level is not named.
pub fn fingerprint(map: &str) -> Option<String> {
    let f = FINGERPRINTS.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    f(map)
}

/// Install the sources the level resolver offers, with a separate player
/// check for each mode. An empty list leaves only the level's own game.
pub fn set_offered(sources: Vec<SandboxOffer>) {
    *OFFERED.lock().unwrap_or_else(|e| e.into_inner()) = Some(sources);
}

/// Whether a source is installed for the non-player axes.
pub fn offers(id: &str) -> bool {
    offers_for(id, None)
}

/// The All and Player rows also require a player for the current mode.
pub(crate) fn offers_for(id: &str, player: Option<map::CacheType>) -> bool {
    let sources = OFFERED.lock().unwrap_or_else(|e| e.into_inner());
    offers_in(sources.as_deref(), id, player)
}

/// Before boot reports the installed set, tools can show every choice.
pub(crate) fn offers_in(sources: Option<&[SandboxOffer]>, id: &str, player: Option<map::CacheType>) -> bool {
    if matches!(id, NATIVE | "custom" | "sandbox") {
        return true;
    }
    sources.is_none_or(|set| set.iter().any(|s| s.id == id && match player {
        Some(map::CacheType::Campaign) => s.campaign_player,
        Some(_) => s.multiplayer_player,
        None => true,
    }))
}

/// The sandbox in force, as the VFS's level backend holds it.
pub fn active() -> ActiveSandbox {
    ACTIVE.clone()
}

/// The data partition's level paths, as the VFS's level backend holds them.
pub fn level_paths() -> LevelPaths {
    PATHS.clone()
}

/// The level the VFS's level backend serves a cache slot's source path as
/// (`map_slots::current_source`): a disc map `d:\maps\<name>.map` is
/// `<name>`, a content package's map is the stem [`level_paths`] names for
/// its file on the data partition. `None` for a path the backend does not
/// serve as a level. `sandbox.apply` builds this level before it reloads
/// (docs/games/h1/asset-store.md, "Settings").
pub fn level_of_slot(source: &str) -> Option<String> {
    if let Some(name) = crate::map_slots::map_name(source) {
        return Some(name);
    }
    let file = crate::map_slots::slot_file(source)?;
    let partition = file.strip_prefix(vfs::DATA_DEVICE)?.strip_prefix('\\')?;
    level_paths().level(partition)
}

/// Set while [`install`]'s callbacks write the settings they keep in step,
/// so those writes don't start the same work again.
static SYNCING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Runs `f` with [`SYNCING`] set; false when it was already set (a write
/// of ours is in flight) and `f` did not run.
fn syncing(f: impl FnOnce()) -> bool {
    use std::sync::atomic::Ordering::SeqCst;
    if SYNCING.swap(true, SeqCst) {
        return false;
    }
    f();
    SYNCING.store(false, SeqCst);
    true
}

/// The preset the multiplayer axes name: their common id, or `custom`.
fn preset_of(store: &settings::Store) -> i64 {
    use crate::setting_defs::{SANDBOX_AXES, SANDBOX_CUSTOM};
    let at = |d: &settings::Def| match store.get(d.key) {
        Some(settings::Value::Int(v)) => v,
        _ => 0,
    };
    let first = at(SANDBOX_AXES[0]);
    if SANDBOX_AXES.iter().all(|d| at(d) == first) { first } else { SANDBOX_CUSTOM }
}

/// Axes a locked run preset can set, including the campaign sandbox.
fn run_preset_axes() -> impl Iterator<Item = &'static settings::Def> {
    use crate::setting_defs::{GAME_SANDBOX_CAMPAIGN, SANDBOX_AXES};
    SANDBOX_AXES.into_iter().chain([&GAME_SANDBOX_CAMPAIGN])
}

/// The preset `store` holds when something other than the default names it
/// and its axes and the campaign sandbox are at their defaults.
fn preset_alone(store: &settings::Store) -> Option<i64> {
    use crate::setting_defs::{GAME_SANDBOX, SANDBOX_CUSTOM};
    use settings::{Source, Value};
    let preset = store.state(GAME_SANDBOX.key)?;
    let Value::Int(v) = preset.value else { return None };
    let named = !matches!(preset.source, Source::Default);
    let axes_default = run_preset_axes()
        .all(|d| store.state(d.key).is_some_and(|s| matches!(s.source, Source::Default)));
    (named && axes_default && v != SANDBOX_CUSTOM).then_some(v)
}

/// Keep the original Gameplay command line working for both modes when
/// campaign Gameplay has no explicit setting. Never copy profile values.
fn apply_gameplay_flag(store: &settings::Store) {
    use crate::setting_defs::{GAME_SANDBOX_CAMPAIGN_GAMEPLAY, GAME_SANDBOX_GAMEPLAY};
    use settings::Source;

    let campaign = GAME_SANDBOX_CAMPAIGN_GAMEPLAY.key;
    let mp = GAME_SANDBOX_GAMEPLAY.key;
    if let Some(old) = store.state(mp)
        && matches!(old.source, Source::Flag(_))
        && store.state(campaign).is_some_and(|s| s.source == Source::Default)
    {
        let _ = store.force(campaign, old.value, mp);
    }
}

/// Applies the startup preset to the axes it covers for this run.
fn apply_start_preset(store: &settings::Store) -> bool {
    use crate::setting_defs::{GAME_SANDBOX, SANDBOX_AXES, SANDBOX_CUSTOM};
    use settings::Value;

    // A sandbox the run decided for itself (`set_run_override`): the preset
    // and every axis, whatever the file saved, and nothing written.
    if let Some(v) = run_override().as_deref().and_then(preset_value) {
        for d in crate::setting_defs::SANDBOX_ALL {
            let _ = store.run_as(d.key, Value::Int(v));
        }
        let _ = store.run_as(GAME_SANDBOX.key, Value::Int(v));
        return true;
    }
    apply_gameplay_flag(store);
    // The run's own start: a locked preset sets the axes it names, a locked
    // axis the preset.
    let preset = store.state(GAME_SANDBOX.key);
    let preset_locked = preset.as_ref().is_some_and(|s| s.locked);
    // A flag on one part overrides just that part of the requested preset.
    if preset_locked {
        if let Some(Value::Int(v)) = preset.map(|s| s.value).filter(|v| *v != Value::Int(SANDBOX_CUSTOM)) {
            for d in run_preset_axes() {
                if !store.state(d.key).is_some_and(|s| s.locked) {
                    let _ = store.run_as(d.key, Value::Int(v));
                }
            }
        }
        return true;
    } else if let Some(v) = preset_alone(store) {
        // A preset saved by itself supplies the multiplayer axes for the run.
        for d in SANDBOX_AXES {
            let _ = store.run_as(d.key, Value::Int(v));
        }
        return true;
    }
    false
}

/// The sandbox id `store` names at boot, using the same preset rules as [`install`].
pub fn boot_id_of(store: &settings::Store) -> String {
    if let Some(id) = run_override().filter(|id| preset_value(id).is_none()) {
        return id;
    }
    apply_start_preset(store);
    crate::setting_defs::sandbox_id(store)
}

/// Puts the sandbox in force at boot and whenever an axis changes. The
/// `game.sandbox` preset stays in step with its multiplayer axes. A locked
/// preset also supplies the campaign sandbox for that run. The individual
/// campaign choices keep their own settings in both cases.
pub fn install(store: &std::sync::Arc<settings::Store>) {
    use crate::setting_defs::{GAME_SANDBOX, SANDBOX_ALL, SANDBOX_AXES, SANDBOX_CUSTOM, sandbox_id};
    use settings::Value;

    // The settings choice lists cannot encode installed package IDs. The
    // process owns a complete mix until exit and leaves the profile alone.
    if let Some(id) = run_override().filter(|id| preset_value(id).is_none()) {
        set(&id);
        return;
    }
    if !apply_start_preset(store) {
        let _ = store.run_as(GAME_SANDBOX.key, Value::Int(preset_of(store)));
    }
    set(&sandbox_id(store));

    let weak = std::sync::Arc::downgrade(store);
    store.on_change(GAME_SANDBOX.key, {
        let weak = weak.clone();
        move |v| {
            let (Some(store), Value::Int(v)) = (weak.upgrade(), v) else {
                return;
            };
            if *v == SANDBOX_CUSTOM {
                return;
            }
            syncing(|| {
                for d in SANDBOX_AXES {
                    let _ = store.set(d.key, Value::Int(*v));
                }
            });
        }
    });
    for d in SANDBOX_ALL {
        let covered = SANDBOX_AXES.iter().any(|a| a.key == d.key);
        store.on_change(d.key, {
            let weak = weak.clone();
            move |_| {
                let Some(store) = weak.upgrade() else {
                    return;
                };
                set(&sandbox_id(&store));
                // Campaign choices never set the multiplayer preset.
                if !covered {
                    return;
                }
                syncing(|| {
                    let _ = store.set(GAME_SANDBOX.key, Value::Int(preset_of(&store)));
                });
            }
        });
    }
}

/// What a served level's image was built for: its entry's sandbox and the
/// model words a sandbox picks beside its tags, each resolved through the
/// games the engine registers (`game_registry`), never read as a game.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    /// The image's `LevelId`; what the vfs says it opened
    /// (`ActiveSandbox::opened`).
    pub image: String,
    /// The sandbox id.
    pub sandbox: String,
    /// Its `health` model word: the model the match runs
    /// ([`crate::health::model_of`]).
    pub health: String,
    /// Its `hud` model word: the HUD the match shows ([`crate::hud::style_of`]).
    pub hud: String,
    /// The game whose rules the match runs (`halo1`, `halo2`, `halo3`):
    /// shields, damage, melee and weapons, by the sandbox's Gameplay. Empty
    /// for Halo 2's.
    pub rules: String,
    /// The game whose physics moves everything in the match (`halo1`,
    /// `halo2`, `halo3`; `sim_objects::movement::physics`), by the sandbox's
    /// Physics. Empty for Halo 2's. [`crate::loaded_map::republish`] starts
    /// the match with both words.
    pub movement: String,
    /// The game the level is of when imported (`halo1`, `halo3`), empty
    /// for a Halo 2 level: what its nav key carries ([`nav_key`]).
    pub game: String,
    /// The image's format table: each tag in Halo 1's or Halo 3's format,
    /// by datum. [`crate::loaded_map::republish`] installs it for the native
    /// simulation (`sim_tags::formats`) at each start.
    pub formats: tags::repo::FormatTable,
}

/// Records that the level `name` (the map's name, any case) resolved to an
/// image built as `built`, or to its own file (`None`).
pub fn record(name: &str, built: Option<Built>) {
    let key = name.trim().to_ascii_lowercase();
    LOADED.lock().unwrap_or_else(|e| e.into_inner()).record(key, built);
}

/// The game the loaded level `name` is of, as the word a sky preset routes by
/// (`content::package::SKY_GAMES`, `game_registry::Game::level_word`): the
/// game of the rules of the sandbox its image was built for
/// ([`loaded`]), else of its health model, when either is not the host's
/// (`game_registry::of_models`); a level served from its own file is the
/// host's. `None` with no game registered.
pub fn game_word(name: &str) -> Option<&'static str> {
    let built = loaded(name);
    let (rules, health) = built.as_ref().map_or(("", ""), |b| (b.rules.as_str(), b.health.as_str()));
    game_registry::of_models(rules, health).map(|g| g.level_word())
}

/// The folder of the imported game the map file `name` is a level of
/// (`halo1_beavercreek` is `halo1`), empty for any other name.
pub fn store_game_of(name: &str) -> String {
    level_store::key::split_map_name(name.trim()).map(|(game, _)| game.dir().to_owned()).unwrap_or_default()
}

/// The nav key of the loaded map `name` (the cache header's name): the
/// name every nav, visibility and spots file of the map is keyed by, with
/// the game of an imported level in it (`bots::cache::nav_key`), so a
/// Halo 1 level and a Halo 2 map of one name keep separate files.
pub fn nav_key(name: &str) -> String {
    let game = loaded(name).map(|b| b.game).unwrap_or_default();
    bots::cache::nav_key(&game, name)
}

/// What the level `name` (the loaded map's name) was built for, when it is
/// served from a built image.
pub fn loaded(name: &str) -> Option<Built> {
    LOADED
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .find(&name.trim().to_ascii_lowercase(), |level| ACTIVE.opened(level))
        .cloned()
}

/// The cloud layer file the import converted for the map `name` when it is
/// served from a store level's built image ([`loaded`]):
/// `<data>/tags/<game>/levels/<stem>/clouds.yaml` (`level_store::clouds_path`;
/// docs/games/h1/assets/sky.md, "Clouds"). `None` for a disc map, or a name
/// the store has no level of. The file may be absent: the level's sky has
/// no cloud layer.
pub fn level_clouds(data_root: &Path, name: &str) -> Option<std::path::PathBuf> {
    loaded(name)?;
    level_store::clouds_path(&content::store::tags_root(data_root), name.trim())
}

/// The world file the import wrote for the map `name` when it is served
/// from a store level's built image, as [`level_clouds`]:
/// `<data>/tags/<game>/levels/<stem>/world.yaml` (`level_store::world_path`;
/// docs/engine/native-render/lighting/day-night.md, "Other games"). The
/// file may be absent: the default planet.
pub fn level_world(data_root: &Path, name: &str) -> Option<std::path::PathBuf> {
    loaded(name)?;
    level_store::world_path(&content::store::tags_root(data_root), name.trim())
}

/// A level of the store (`<data>/tags/<game>/levels/<stem>.toml`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoreLevel {
    /// The store's stem.
    pub stem: String,
    /// The store folder of the game it was imported from (`halo1`,
    /// `halo3`): its entry and card are in `<data>/tags/<folder>/levels/`.
    pub folder: &'static str,
    /// The game it was imported from.
    pub game: level_store::key::Game,
    /// Its scenario's path.
    pub scenario: String,
    pub kind: crate::level_boot::Kind,
    /// Its entry's own data for the menus: name, description, team counts
    /// (`level_store::LevelInfo`).
    pub info: level_store::LevelInfo,
    map: String,
    /// Imported from a community map (`level_store::SourceKind::official` is
    /// false): the map select lists it under Custom Maps.
    pub community: bool,
}

impl StoreLevel {
    /// The map file's stem the game opens it by: its game's folder and its
    /// stem (`halo3_zanzibar`, `halo1_a30`, `level_store::key::Game::map_name`),
    /// for a multiplayer level and a campaign level alike, so no level takes
    /// the name of a Halo 2 map or of another game's level.
    pub fn map(&self) -> &str {
        &self.map
    }

    /// The game opens d:\maps\<basename>.map from the start record or
    /// options. Keep the scenario folders but qualify the filename for both
    /// modes so another game's level with the same basename cannot win.
    pub fn open_scenario(&self) -> String {
        match self.scenario.rsplit_once('\\') {
            Some((dir, _)) => format!("{dir}\\{}", self.map),
            None => self.map.clone(),
        }
    }

    /// The level as the store names it across games: `halo3/zanzibar`
    /// (`level_store::key::split_qualified`).
    pub fn qualified(&self) -> String {
        format!("{}/{}", self.folder, self.stem)
    }
}

fn store_level(game: level_store::key::Game, e: level_store::LevelEntry) -> StoreLevel {
    let kind = match e.kind {
        level_store::LevelKind::Campaign => crate::level_boot::Kind::Campaign,
        level_store::LevelKind::Multiplayer => crate::level_boot::Kind::Multiplayer,
    };
    let map = game.map_name(&e.stem);
    StoreLevel {
        kind,
        folder: game.dir(),
        game,
        community: !e.source.official(),
        scenario: e.scenario.path,
        info: e.info,
        map,
        stem: e.stem,
    }
}

/// Hands the level store the store place of every registered game
/// (`game_registry::Store`, `level_store::key::Game::register`), so the
/// store's list of games is the registry's. A store game the level store
/// already holds must agree with its manifest: folder, key prefix, map
/// names and format. Call it after the games register; idempotent.
///
/// Panics on a manifest that disagrees, or names a format no tag has: a
/// bug in that game's crate, found at the first start.
pub fn register_stores() {
    for (game, s) in game_registry::stores() {
        let format = tags::repo::TagFormat::from_word(s.format)
            .unwrap_or_else(|| panic!("game {}: store format {:?} is no tag format", game.key(), s.format));
        match level_store::key::Game::from_dir(s.dir) {
            Some(held) => assert!(
                held.prefix() == s.key_prefix
                    && held.format() == format
                    && held.map_name("") == s.map_prefix,
                "game {}: its store place {s:?} disagrees with the level store's {held:?}",
                game.key(),
            ),
            None => level_store::key::Game::register(level_store::key::Game::new(s.dir, s.key_prefix, format, game.label())),
        }
    }
}

/// The store's levels, by stem, across all registered folders.
/// A level of each game is its own
/// ([`StoreLevel::map`] has the game in it, campaign or multiplayer); a
/// bare stem two games hold is found as the first's
/// (`level_store::key::Game::all()`) by `level_store::LevelEntry::read`.
pub fn store_levels(data_root: &Path) -> Vec<StoreLevel> {
    let root = content::store::tags_root(data_root);
    let mut out: Vec<StoreLevel> = Vec::new();
    for game in level_store::key::Game::all() {
        for e in level_store::LevelEntry::list_in(game, &root) {
            let level = store_level(game, e);
            if out.iter().any(|l| l.map() == level.map()) {
                continue;
            }
            out.push(level);
        }
    }
    out.sort_by(|a, b| a.stem.cmp(&b.stem));
    out
}

/// The levels of one game's store folder, by stem, with
/// no other game's entry hiding one of the same stem.
pub fn game_levels(data_root: &Path, game: level_store::key::Game) -> Vec<StoreLevel> {
    let root = content::store::tags_root(data_root);
    level_store::LevelEntry::list_in(game, &root)
        .into_iter()
        .map(|e| store_level(game, e))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loaded_level_is_its_guest_games_and_the_store_takes_the_registrys_places() {
        let _held = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        crate::register_games();
        register_stores();
        register_stores();
        assert_eq!(level_store::key::Game::from_dir("halo1").map(|g| g.map_name("a10")), Some("halo1_a10".into()));
        let built = |health: &str, rules: &str| Built {
            image: String::new(),
            sandbox: "x".into(),
            health: health.into(),
            hud: "halo2".into(),
            rules: rules.into(),
            movement: String::new(),
            game: String::new(),
            formats: Default::default(),
        };
        for (name, health, rules, word) in [
            ("t_h3", "halo2", "halo3", "h3"),
            ("t_h1", "halo1", "halo2", "h1"),
            ("t_h1m", "halo2", "halo1", "h1"),
            ("t_h2", "halo2", "halo2", "h2"),
        ] {
            record(name, Some(built(health, rules)));
            assert_eq!(game_word(name), Some(word), "{name}");
            record(name, None);
        }
        assert_eq!(game_word("never_loaded"), Some("h2"), "a level from its own file is the host's");
    }

    #[test]
    fn the_active_slot_selects_the_sandbox_for_a_shared_header_name() {
        let mut served = Served::default();
        let built = |id: &str| Built {
            image: format!("image {id}"),
            sandbox: id.into(),
            health: "halo2".into(),
            hud: id.into(),
            rules: id.into(),
            movement: id.into(),
            game: if id == "halo3" { "halo3".into() } else { String::new() },
            formats: Default::default(),
        };
        let find = |served: &Served| served.find("zanzibar", |_| None).cloned();
        served.record("zanzibar".into(), Some(built("halo2")));
        served.activate(Some(r"\Device\CdRom0\maps\HALO3_ZANZIBAR.MAP"));
        assert!(find(&served).is_none());
        served.record("halo3/zanzibar".into(), Some(built("halo3")));
        assert_eq!(find(&served), Some(built("halo3")));
        served.activate(Some(r"\Device\CdRom0\maps\zanzibar.map"));
        assert_eq!(find(&served), Some(built("halo2")));
        served.activate(Some(r"t:\$C\1234\halo3_zanzibar.map"));
        assert_eq!(find(&served), Some(built("halo3")));
        served.activate(None);
        assert_eq!(find(&served), Some(built("halo2")));
    }

    #[test]
    fn a_level_resolved_ahead_for_another_sandbox_does_not_change_the_loaded_one() {
        let built = |physics: &str| Built {
            image: format!("image {physics}"),
            sandbox: format!("mix:physics={physics}"),
            health: String::new(),
            hud: String::new(),
            rules: String::new(),
            movement: physics.into(),
            game: "halo3".into(),
            formats: Default::default(),
        };
        let mut served = Served::default();
        served.record("050_floodvoi".into(), Some(built("halo1")));
        served.record("050_floodvoi".into(), Some(built("halo2")));
        let moves = |served: &Served, opened: &str| served.find("050_floodvoi", |_| Some(opened.into())).map(|b| b.movement.clone());
        assert_eq!(moves(&served, "image halo1").as_deref(), Some("halo1"));
        served.record("050_floodvoi".into(), None);
        assert_eq!(moves(&served, "image halo1").as_deref(), Some("halo1"));
        assert_eq!(moves(&served, ""), None, "opened from its own file");
        assert_eq!(moves(&served, "a preview"), None, "an image nobody recorded is the newest resolve's");
    }

    #[test]
    fn the_sandbox_and_the_loaded_levels_hold_what_was_set() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set("halo2");
        assert_eq!(get(), "halo2");
        assert_eq!(active().get(), "halo2", "the VFS's handle sees it");
        set(NATIVE);
        let b = Built {
            image: String::new(),
            sandbox: "halo1".into(),
            health: "halo1".into(),
            hud: "halo1".into(),
            rules: String::new(),
            movement: String::new(),
            game: "halo1".into(),
            formats: Default::default(),
        };
        record("BloodGulch", Some(b.clone()));
        assert_eq!(loaded("bloodgulch"), Some(b));
        record("bloodgulch", None);
        assert_eq!(loaded("bloodgulch"), None);
    }

    #[test]
    fn a_run_override_beats_saved_axes_and_writes_nothing() {
        use crate::setting_defs::{self as defs, SANDBOX_AXES};
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("h2-sandbox-override-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // The user saved every axis as Halo 3.
        let (store, _) = defs::load(&dir, &[]);
        for d in SANDBOX_AXES {
            store.set(d.key, settings::Value::Int(defs::SANDBOX_HALO3)).unwrap();
        }
        let saved = std::fs::read_to_string(settings::path_in(&dir)).unwrap();
        assert!(set_run_override(Some("halo4")).is_err());
        set_run_override(Some("halo1")).unwrap();
        let (fresh, _) = defs::load(&dir, &[]);
        assert_eq!(boot_id_of(&fresh), "halo1");
        assert_eq!(boot_id(false, || "saved".into()), "halo1");
        assert_eq!(boot_id(true, || "saved".into()), NATIVE, "a native boot still wins");
        let fresh = std::sync::Arc::new(fresh);
        install(&fresh);
        assert_eq!(get(), "halo1");
        for d in SANDBOX_AXES {
            assert_eq!(fresh.get(d.key), Some(settings::Value::Int(defs::SANDBOX_HALO1)));
        }
        assert_eq!(std::fs::read_to_string(settings::path_in(&dir)).unwrap(), saved, "the file is untouched");
        let mut mix = vfs::level_map::Mix::uniform("halo2");
        mix.vehicles = "local-vehicles".into();
        assert!(set_play_mix(&mix.id(), &[]).is_err());
        assert_eq!(get(), "halo1");
        set_play_mix(&mix.id(), &["local-vehicles"]).unwrap();
        assert_eq!(boot_id_of(&fresh), mix.id());
        install(&fresh);
        assert_eq!(get(), mix.id());
        assert_eq!(std::fs::read_to_string(settings::path_in(&dir)).unwrap(), saved);
        set_run_override(None).unwrap();
        set(NATIVE);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_slot_source_names_the_level_the_backend_serves() {
        assert_eq!(level_of_slot("D:\\MAPS\\Lockout.map").as_deref(), Some("lockout"));
        let offer = 0x4d53_0064_0000_0177;
        let path = crate::new_maps::content_path(offer, "halo1_dangercanyon");
        level_paths().register(&path, "halo1/dangercanyon");
        assert_eq!(
            level_of_slot("t:\\$C\\4D53006400000177\\halo1_dangercanyon.map").as_deref(),
            Some("halo1/dangercanyon")
        );
        assert_eq!(level_of_slot("t:\\$C\\4D53006400000178\\halo1_dangercanyon.map"), None, "not a store level");
        assert_eq!(level_of_slot("w:\\maps\\x.map"), None);
    }

    fn installed() -> std::sync::Arc<settings::Store> {
        let s = std::sync::Arc::new(settings::Store::defaults(crate::setting_defs::ALL));
        install(&s);
        s
    }

    fn put(s: &settings::Store, def: &settings::Def, v: i64) {
        s.set(def.key, settings::Value::Int(v)).unwrap();
    }

    fn int(s: &settings::Store, def: &settings::Def) -> i64 {
        s.get(def.key).and_then(|v| v.as_int()).unwrap()
    }

    #[test]
    fn the_preset_sets_every_axis_and_moves_the_sandbox() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = installed();
        assert_eq!(get(), NATIVE);
        put(&s, &GAME_SANDBOX, SANDBOX_HALO1);
        assert_eq!(get(), "mix:hud=halo1,weapons=halo1,vehicles=halo1,bipeds=halo1,gameplay=halo1,campaign=native,campaign_gameplay=native");
        for d in SANDBOX_AXES {
            assert_eq!(int(&s, d), SANDBOX_HALO1, "{}", d.key);
        }
        assert_eq!(int(&s, &GAME_SANDBOX_CAMPAIGN), SANDBOX_NATIVE, "the preset leaves the campaign's");
        put(&s, &GAME_SANDBOX, SANDBOX_NATIVE);
        assert_eq!(get(), NATIVE);
        for d in SANDBOX_AXES {
            assert_eq!(int(&s, d), SANDBOX_NATIVE, "{}", d.key);
        }
    }

    #[test]
    fn an_axis_sets_the_preset_and_a_mix_id_is_in_force() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = installed();
        put(&s, &GAME_SANDBOX_VEHICLES, SANDBOX_HALO2);
        assert_eq!(int(&s, &GAME_SANDBOX), SANDBOX_CUSTOM);
        assert_eq!(get(), "mix:hud=native,weapons=native,vehicles=halo2,bipeds=native,gameplay=native,campaign=native");
        // Choosing Custom keeps the axes.
        put(&s, &GAME_SANDBOX, SANDBOX_CUSTOM);
        assert_eq!(get(), "mix:hud=native,weapons=native,vehicles=halo2,bipeds=native,gameplay=native,campaign=native");
        // The axes agreeing again is that preset, and the plain id.
        for d in run_preset_axes() {
            put(&s, d, SANDBOX_HALO3);
        }
        assert_eq!(int(&s, &GAME_SANDBOX), SANDBOX_HALO3);
        assert_eq!(get(), "halo3");
        // The campaign's axis alone leaves the preset where it was.
        put(&s, &GAME_SANDBOX_CAMPAIGN, SANDBOX_HALO1);
        assert_eq!(int(&s, &GAME_SANDBOX), SANDBOX_HALO3);
        assert_eq!(get(), "mix:hud=halo3,weapons=halo3,vehicles=halo3,bipeds=halo3,gameplay=halo3,campaign=halo1,campaign_gameplay=halo1");
        put(&s, &GAME_SANDBOX_CAMPAIGN, SANDBOX_HALO3);
        // From a preset, one axis away is custom, the others stay.
        put(&s, &GAME_SANDBOX_HUD, SANDBOX_HALO1);
        assert_eq!(get(), "mix:hud=halo1,weapons=halo3,vehicles=halo3,bipeds=halo3,gameplay=halo3,campaign=halo3");
        assert_eq!(int(&s, &GAME_SANDBOX), SANDBOX_CUSTOM);
        set(NATIVE);
    }

    #[test]
    fn a_flag_on_the_preset_sets_every_axis_for_the_run() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let flag = settings::Flag::parse_set("game.sandbox=halo1").unwrap();
        let (s, p) = settings::Store::load(ALL, None, &|_| None, &[flag]);
        assert!(p.is_empty(), "{p:?}");
        let s = std::sync::Arc::new(s);
        install(&s);
        assert_eq!(get(), "halo1");
        assert_eq!(sandbox_id(&s), "halo1");
        assert_eq!(game_sandbox(&s), "halo1");
        set(NATIVE);
    }

    #[test]
    fn ai_characters_update_the_active_mix_independently() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = installed();
        put(&s, &GAME_SANDBOX_CAMPAIGN, SANDBOX_HALO1);
        assert!(get().ends_with("gameplay=native,campaign=halo1,campaign_gameplay=halo1"));
        put(&s, &GAME_SANDBOX_CHARACTERS, SANDBOX_HALO3);
        assert!(get().ends_with("gameplay=native,campaign=halo1,characters=halo3,campaign_gameplay=halo1"));
        assert_eq!(game_sandbox(&s), "native");
        put(&s, &GAME_SANDBOX, SANDBOX_HALO2);
        assert!(get().ends_with("gameplay=halo2,campaign=halo1,characters=halo3,campaign_gameplay=halo1"));
        put(&s, &GAME_SANDBOX_CHARACTERS, SANDBOX_FOLLOW);
        assert!(get().ends_with("gameplay=halo2,campaign=halo1,campaign_gameplay=halo1"));
        set(NATIVE);
    }

    #[test]
    fn ai_characters_flags_combine_with_the_run_preset() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let flags = ["game.sandbox=halo1", "game.sandbox.characters=halo2"]
            .map(|arg| settings::Flag::parse_set(arg).unwrap());
        let (s, problems) = settings::Store::load(ALL, None, &|_| None, &flags);
        assert!(problems.is_empty(), "{problems:?}");
        let s = std::sync::Arc::new(s);
        let expected = "mix:hud=halo1,weapons=halo1,vehicles=halo1,bipeds=halo1,gameplay=halo1,campaign=halo1,characters=halo2";
        assert_eq!(boot_id_of(&s), expected);
        install(&s);
        assert_eq!(get(), expected);
        assert_eq!(game_sandbox(&s), "halo1");
        set(NATIVE);
    }

    #[test]
    fn multiplayer_cast_flag_overrides_only_the_cast_of_a_run_preset() {
        use crate::setting_defs::*;
        let flags = ["game.sandbox=halo2", "game.sandbox.multiplayer.characters=halo1"]
            .map(|v| settings::Flag::parse_set(v).unwrap());
        let (store, problems) = settings::Store::load(ALL, None, &|_| None, &flags);
        assert!(problems.is_empty(), "{problems:?}");
        let mix = vfs::level_map::Mix::parse(&boot_id_of(&store)).unwrap();
        assert_eq!(mix.for_campaign().id(), "halo2");
        assert_eq!(mix.for_multiplayer().characters, "halo1");
        assert_eq!(mix.for_multiplayer().bipeds, "halo2");
    }

    #[test]
    fn a_native_boot_opens_levels_native_under_a_saved_mix() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let flags: Vec<_> = ["hud", "weapons", "vehicles", "bipeds"]
            .iter()
            .map(|a| settings::Flag::parse_set(&format!("game.sandbox.{a}=halo3")).unwrap())
            .collect();
        let (s, p) = settings::Store::load(ALL, None, &|_| None, &flags);
        assert!(p.is_empty(), "{p:?}");
        let saved = || sandbox_id(&s);
        assert!(saved().starts_with("mix:"), "{}", saved());
        // The play boot takes the saved mix; the lighting boot does not read it.
        set(&boot_id(false, saved));
        assert!(get().starts_with("mix:"), "{}", get());
        set(&boot_id(true, || unreachable!("a native boot reads no saved setting")));
        assert_eq!(get(), NATIVE);
        // The VFS's level backend serves under the sandbox in force.
        assert_eq!(active().get(), NATIVE);
        set(NATIVE);
    }

    #[test]
    fn a_preset_the_file_names_alone_is_the_sandbox_in_force() {
        use crate::setting_defs::*;
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let dir = std::env::temp_dir().join(format!("h2-sandbox-file-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(settings::path_in(&dir), "[game]\nsandbox = \"halo3\"\n").unwrap();
        let (s, p) = load(&dir, &[]);
        assert!(p.is_empty(), "{p:?}");
        // What the boot reads before the registrations.
        // The preset leaves the campaign's axis where it was.
        assert_eq!(boot_id_of(&s), "mix:hud=halo3,weapons=halo3,vehicles=halo3,bipeds=halo3,gameplay=halo3,campaign=native,campaign_gameplay=native");
        let s = std::sync::Arc::new(s);
        install(&s);
        assert_eq!(get(), "mix:hud=halo3,weapons=halo3,vehicles=halo3,bipeds=halo3,gameplay=halo3,campaign=native,campaign_gameplay=native");
        assert_eq!(int(&s, &GAME_SANDBOX), SANDBOX_HALO3);
        for d in SANDBOX_AXES {
            assert_eq!(int(&s, d), SANDBOX_HALO3, "{}", d.key);
        }
        set(NATIVE);
        let _ = std::fs::remove_dir_all(&dir);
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
                ("a10", "halo1_a10", "halo1", crate::level_boot::Kind::Campaign),
                ("guardian", "halo3_guardian", "halo3", crate::level_boot::Kind::Multiplayer),
                ("island_v2", "halo1_island_v2", "halo1", crate::level_boot::Kind::Multiplayer),
            ]
        );
        // Only the community map's level (source `ce`) is the community's.
        let community: Vec<&str> =
            levels.iter().filter(|l| l.community).map(|l| l.stem.as_str()).collect();
        assert_eq!(community, ["island_v2"]);
        let open: Vec<String> = levels.iter().map(StoreLevel::open_scenario).collect();
        assert_eq!(open, [
                r"halo1\levels\a10\halo1_a10",
                r"halo3\levels\multi\guardian\halo3_guardian",
                r"halo1\levels\ce\halo1_island_v2"
            ]);
    }
}

#[cfg(test)]
mod offer_tests {
    use super::{SandboxOffer, offers_in};

    #[test]
    fn a_sandbox_row_lists_special_choices_and_the_offered_sandboxes() {
        let set = ["halo2", "halo1"].map(|id| SandboxOffer {
            id: id.to_owned(),
            campaign_player: true,
            multiplayer_player: true,
        });
        for id in ["native", "custom", "sandbox", "halo1", "halo2"] {
            assert!(offers_in(Some(&set), id, None), "{id}");
        }
        assert!(!offers_in(Some(&set), "halo3", None), "no halo3 sandbox in the set");
        assert!(!offers_in(Some(&[]), "halo2", None), "no store level served: only the level's own");
        assert!(offers_in(Some(&[]), "native", None));
        assert!(offers_in(Some(&[]), "sandbox", None));
        assert!(offers_in(None, "halo3", None), "before a boot has said, every choice");
    }
}
