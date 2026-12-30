//! Levels served by (level, sandbox) (docs/games/h1/asset-store.md, "Build
//! on load").
//!
//! [`LevelMapBackend`] serves `maps\<level>.map` for the level the game
//! opens under the sandbox in force ([`ActiveSandbox`]). The caller's
//! [`LevelBuilds`] (`workspace::level_sandbox::SandboxLevels`) gives the
//! image for the pair, building it when the store has none:
//!
//! | Answer | Served as |
//! |---|---|
//! | `Ok(Some(image))` | the image, through [`StoreFile`] over the store's `raw/` |
//! | `Ok(None)` | native: the inner backend's own file (the disc's bytes for a retail level) |
//! | `Err(why)` | refused, with `why` on stderr once; the open fails and the game returns to the menu |
//!
//! A level changing sandbox, or an image's identity changing under the same
//! sandbox (the store's revision moved), is a changed map
//! ([`Backend::map_changed`]): reported once, and served from the next open
//! with no handle on the old one. A file open keeps the image it opened.
//!
//! Over the DVD ([`LevelMapBackend::new`]) the levels are `maps\<level>.map`.
//! Over the data partition ([`LevelMapBackend::on_paths`]) they are the
//! paths a [`LevelPaths`] table names: the content offers `game_core::new_maps`
//! writes for the store's multiplayer levels (`T:\$c\<offer>\<map>.map`).
//! Everything else is the inner backend's; writes to it pass through, and a
//! level's path is not written.
//!
//! No level is built, opened or checked on the thread that asks for it
//! ([`ahead`]): over a [`LevelPaths`] table a worker keeps every level it
//! names ready under the sandbox in force, and a level that is not ready
//! resolves on a thread of its own while the caller waits for that level.
use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use tags::repo::StoreFile;

mod ahead;

use crate::store_map::{LevelImage, open_image, stream_of};
use crate::{
    ATTR_READONLY, Backend, BasicInfo, DirectoryEntry, Error, HostFile, Metadata, Result,
    VolumeInfo,
    map_override::{is_map_path, resize},
};

/// The sandbox id meaning "the level's own game".
pub const NATIVE: &str = "native";

/// An installed source for individual sandbox axes. The full preset
/// and the Player axis also require the selected mode's representation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SandboxOffer {
    pub id: String,
    pub campaign_player: bool,
    pub multiplayer_player: bool,
}

/// The sandbox in force: set by the game's `game.sandbox`, read at each
/// open. Cheap to clone; every clone is the same setting. It also keeps
/// which levels could not be served under it, for whoever starts a level
/// to say so ([`ActiveSandbox::unserved`]).
#[derive(Clone, Debug)]
pub struct ActiveSandbox(Arc<Mutex<InForce>>);

#[derive(Debug)]
struct InForce {
    id: String,
    unserved: Vec<Unserved>,
    /// The image each level was last opened from, by [`plain_name`]; empty
    /// for its own file.
    opened: HashMap<String, String>,
}

/// A level whose open was refused.
#[derive(Debug)]
struct Unserved {
    /// The level and the map file it was opened as, both by [`plain_name`].
    level: String,
    file: String,
    why: String,
}

/// A level's name as a map file is named: `halo1/a30` and `halo1_a30.map`
/// are both `halo1_a30`.
fn plain_name(name: &str) -> String {
    let name = name.to_ascii_lowercase();
    name.strip_suffix(".map").unwrap_or(&name).replace(['/', '\\'], "_")
}

impl Default for ActiveSandbox {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(InForce {
            id: NATIVE.to_owned(),
            unserved: Vec::new(),
            opened: HashMap::new(),
        })))
    }
}

impl ActiveSandbox {
    fn lock(&self) -> std::sync::MutexGuard<'_, InForce> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The sandbox id in force.
    pub fn get(&self) -> String {
        self.lock().id.clone()
    }

    /// Put `id` in force: the next open of each level reads it. What could
    /// not be served under another sandbox says nothing of this one.
    pub fn set(&self, id: &str) {
        let mut now = self.lock();
        if now.id == id {
            return;
        }
        now.id = id.to_owned();
        now.unserved.clear();
    }

    /// The `LevelId` of the image the level `name` was last opened from,
    /// empty for its own file; `None` for one not opened. The level may be
    /// resolved for other sandboxes since, ahead of its next load.
    pub fn opened(&self, name: &str) -> Option<String> {
        self.lock().opened.get(&plain_name(name)).cloned()
    }

    /// `level` was opened from the image `id`. The level backend notes
    /// each open.
    pub fn note_opened(&self, level: &str, id: Option<&str>) {
        self.lock().opened.insert(plain_name(level), id.unwrap_or_default().to_owned());
    }

    /// Why `name`, a level or its map file's stem, was refused at its last
    /// open under the sandbox in force. `None` for a level that was served
    /// or not opened yet.
    pub fn unserved(&self, name: &str) -> Option<String> {
        let now = self.lock();
        if now.unserved.is_empty() {
            return None;
        }
        let name = plain_name(name);
        now.unserved
            .iter()
            .find(|u| u.level == name || u.file == name)
            .map(|u| u.why.clone())
    }

    /// Forget that `name` was refused: it is about to be opened again, and
    /// a refusal then is noted again.
    pub fn forget_unserved(&self, name: &str) {
        let name = plain_name(name);
        self.lock().unserved.retain(|u| u.level != name && u.file != name);
    }

    /// `level`, opened as `path` under `sandbox`, was refused: why. The level
    /// backend notes each refusal.
    pub fn note_unserved(&self, sandbox: &str, level: &str, path: &str, why: &str) {
        let mut now = self.lock();
        if now.id != sandbox {
            return;
        }
        let level = plain_name(level);
        let file = plain_name(path.rsplit('\\').next().unwrap_or(path));
        now.unserved.retain(|u| u.level != level || u.file != file);
        now.unserved.push(Unserved { level, file, why: why.to_owned() });
    }
}

/// The prefix of a mixed sandbox's id.
pub const MIX_PREFIX: &str = "mix:";

/// Optional campaign choices in a mixed sandbox id. A legacy id uses
/// the campaign preset for the first four and the shared gameplay choice.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CampaignOverrides {
    pub hud: Option<String>,
    pub weapons: Option<String>,
    pub vehicles: Option<String>,
    pub bipeds: Option<String>,
    pub gameplay: Option<String>,
}

/// A sandbox mixed by axis. Each axis names a sandbox or `native`.
/// Project the active mix with [`Self::for_campaign`] or [`Self::for_multiplayer`]
/// before resolving the level's native sandbox and building its image.
/// See docs/games/h1/asset-store.md, "Mixed sandboxes".
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Mix {
    /// HUD style, the player units' HUD alarms, the multiplayer announcer.
    pub hud: String,
    /// `weapon.*` and `equipment.*` roles, `starting`, the grenade rows,
    /// the first-person arms.
    pub weapons: String,
    /// `vehicle.*` roles.
    pub vehicles: String,
    /// The player units and the water sounds.
    pub bipeds: String,
    /// The health model (`health`): Halo 1's (no body regeneration, health
    /// packs, a health meter on every player biped's HUD) or shields with
    /// recharging health; damage and melee too. How things move is
    /// [`Self::physics`].
    pub gameplay: String,
    /// Base sandbox for the campaign.
    pub campaign: String,
    /// The campaign AI cast. An omitted choice follows the campaign sandbox.
    pub characters: String,
    pub campaign_overrides: CampaignOverrides,
    /// Multiplayer AI cast. Older mixes follow the player bipeds.
    pub multiplayer_characters: Option<String>,
    /// How everything moves, in the campaign and in multiplayer: players, AI,
    /// vehicles, thrown grenades, loose objects, jumps and falls. One choice
    /// for the match, whichever sandbox each thing comes from. A mix id that
    /// does not name it has its gameplay's.
    pub physics: String,
}

impl Mix {
    /// The axes' names, in id order.
    pub const AXES: [&'static str; 14] = [
        "hud", "weapons", "vehicles", "bipeds", "gameplay", "campaign", "characters",
        "campaign_hud", "campaign_weapons", "campaign_vehicles", "campaign_bipeds", "campaign_gameplay",
        "multiplayer_characters", "physics",
    ];

    /// Every axis from `id`.
    pub fn uniform(id: &str) -> Self {
        Self {
            hud: id.to_owned(),
            weapons: id.to_owned(),
            vehicles: id.to_owned(),
            bipeds: id.to_owned(),
            gameplay: id.to_owned(),
            campaign: id.to_owned(),
            characters: id.to_owned(),
            campaign_overrides: CampaignOverrides::default(),
            multiplayer_characters: None,
            physics: id.to_owned(),
        }
    }

    /// The axes in id order, with their names.
    pub fn axes(&self) -> [(&'static str, &str); Self::AXES.len()] {
        let c = &self.campaign_overrides;
        [
            ("hud", &self.hud),
            ("weapons", &self.weapons),
            ("vehicles", &self.vehicles),
            ("bipeds", &self.bipeds),
            ("gameplay", &self.gameplay),
            ("campaign", &self.campaign),
            ("characters", &self.characters),
            ("campaign_hud", c.hud.as_deref().unwrap_or(&self.campaign)),
            ("campaign_weapons", c.weapons.as_deref().unwrap_or(&self.campaign)),
            ("campaign_vehicles", c.vehicles.as_deref().unwrap_or(&self.campaign)),
            ("campaign_bipeds", c.bipeds.as_deref().unwrap_or(&self.campaign)),
            ("campaign_gameplay", c.gameplay.as_deref().unwrap_or(&self.gameplay)),
            ("multiplayer_characters", self.multiplayer_characters.as_deref().unwrap_or(&self.bipeds)),
            ("physics", &self.physics),
        ]
    }

    /// The one id every axis takes, when they agree.
    pub fn single(&self) -> Option<&str> {
        let [(_, a), rest @ ..] = self.axes();
        rest.iter().all(|(_, b)| *b == a).then_some(a)
    }

    /// The sandbox id this mix is in force as: the shared id when every axis
    /// agrees, else `mix:hud=..,..,campaign=..`.
    pub fn id(&self) -> String {
        if let Some(one) = self.single() {
            return one.to_owned();
        }
        let parts: Vec<String> = self
            .axes()
            .into_iter()
            .filter(|(k, v)| match *k {
                "campaign_gameplay" | "physics" => *v != self.gameplay,
                "multiplayer_characters" => *v != self.bipeds,
                "characters" | "campaign_hud" | "campaign_weapons" | "campaign_vehicles" | "campaign_bipeds" => *v != self.campaign,
                _ => true,
            })
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        format!("{MIX_PREFIX}{}", parts.join(","))
    }

    /// Reads a sandbox id: a plain id is that id on every axis; a `mix:` id
    /// names six required axes and optional mode-specific choices, in any order.
    pub fn parse(id: &str) -> std::result::Result<Self, String> {
        let Some(body) = id.strip_prefix(MIX_PREFIX) else {
            if id.is_empty() || id.contains([',', '=']) {
                return Err(format!("sandbox id {id:?} is not an id"));
            }
            return Ok(Self::uniform(id));
        };
        let mut got: [Option<String>; Self::AXES.len()] = Default::default();
        for part in body.split(',') {
            let (k, v) = part
                .split_once('=')
                .ok_or_else(|| format!("sandbox id {id:?}: {part:?} is not axis=id"))?;
            let i = Self::AXES.iter().position(|a| *a == k).ok_or_else(|| {
                format!(
                    "sandbox id {id:?}: {k:?} is not one of {}",
                    Self::AXES.join(", ")
                )
            })?;
            if v.is_empty() || v.contains([':', '=']) {
                return Err(format!("sandbox id {id:?}: axis {k} names no sandbox"));
            }
            if got[i].replace(v.to_owned()).is_some() {
                return Err(format!("sandbox id {id:?}: axis {k} is named twice"));
            }
        }
        let [
            Some(hud),
            Some(weapons),
            Some(vehicles),
            Some(bipeds),
            Some(gameplay),
            Some(campaign),
            characters,
            campaign_hud,
            campaign_weapons,
            campaign_vehicles,
            campaign_bipeds,
            campaign_gameplay,
            multiplayer_characters,
            physics,
        ] = got
        else {
            let missing: Vec<&str> = Self::AXES
                .iter()
                .zip(&got[..6])
                .filter(|(_, g)| g.is_none())
                .map(|(a, _)| *a)
                .collect();
            return Err(format!("sandbox id {id:?}: no {}", missing.join(", ")));
        };
        Ok(Self {
            hud,
            weapons,
            vehicles,
            multiplayer_characters: multiplayer_characters.filter(|id| *id != bipeds),
            bipeds,
            physics: physics.unwrap_or_else(|| gameplay.clone()),
            gameplay,
            campaign_overrides: CampaignOverrides {
                hud: campaign_hud,
                weapons: campaign_weapons,
                vehicles: campaign_vehicles,
                bipeds: campaign_bipeds,
                gameplay: campaign_gameplay,
            },
            characters: characters.unwrap_or_else(|| campaign.clone()),
            campaign,
        })
    }

    /// Fold in the campaign choices. Keep overrides which still differ
    /// from the preset so a saved run projects to the same mix on Resume.
    pub fn for_campaign(&self) -> Self {
        let c = &self.campaign_overrides;
        let mut m = self.clone();
        m.hud = c.hud.clone().unwrap_or_else(|| self.campaign.clone());
        m.weapons = c.weapons.clone().unwrap_or_else(|| self.campaign.clone());
        m.vehicles = c.vehicles.clone().unwrap_or_else(|| self.campaign.clone());
        m.bipeds = c.bipeds.clone().unwrap_or_else(|| self.campaign.clone());
        m.gameplay = c.gameplay.clone().unwrap_or_else(|| self.gameplay.clone());
        m.campaign_overrides.gameplay = None;
        m.multiplayer_characters = None;
        m
    }

    /// Campaign settings never change a multiplayer image or its cache key.
    pub fn for_multiplayer(&self) -> Self {
        Self {
            campaign: self.hud.clone(),
            characters: self.multiplayer_characters.clone().unwrap_or_else(|| self.bipeds.clone()),
            campaign_overrides: CampaignOverrides::default(),
            ..self.clone()
        }
    }

    /// Replace `native` in the level's axes and both modes' saved choices.
    pub fn resolve_native(mut self, native: &str) -> Self {
        let c = &mut self.campaign_overrides;
        let overrides = [
            &mut c.hud, &mut c.weapons, &mut c.vehicles, &mut c.bipeds, &mut c.gameplay,
            &mut self.multiplayer_characters,
        ];
        let axes = [
            &mut self.hud, &mut self.weapons, &mut self.vehicles, &mut self.bipeds,
            &mut self.gameplay, &mut self.campaign, &mut self.characters, &mut self.physics,
        ];
        for axis in axes.into_iter().chain(overrides.into_iter().flatten()) {
            if axis.as_str() == NATIVE {
                *axis = native.to_owned();
            }
        }
        self
    }

    /// Whether `id` names a mix of more than one sandbox.
    pub fn is_mix(id: &str) -> bool {
        id.starts_with(MIX_PREFIX)
    }
}

/// Data-partition paths served as store levels: lower-case path to the
/// level's stem. Cheap to clone; every clone is the same table, so the boot
/// can fill it after the VFS is mounted.
#[derive(Clone, Debug, Default)]
pub struct LevelPaths(Arc<Mutex<PathTable>>);

#[derive(Debug, Default)]
struct PathTable {
    paths: BTreeMap<String, String>,
    /// Moves with each change: what the backend's worker compares.
    generation: u64,
}

impl LevelPaths {
    fn lock(&self) -> std::sync::MutexGuard<'_, PathTable> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Serve `path` (partition-relative, any case) as `level`.
    pub fn register(&self, path: &str, level: &str) {
        let mut t = self.lock();
        t.paths
            .insert(path.to_ascii_lowercase(), level.to_ascii_lowercase());
        t.generation += 1;
    }
    /// Replace the whole table.
    pub fn replace(&self, paths: impl IntoIterator<Item = (String, String)>) {
        let paths = paths
            .into_iter()
            .map(|(p, l)| (p.to_ascii_lowercase(), l.to_ascii_lowercase()))
            .collect();
        let mut t = self.lock();
        t.paths = paths;
        t.generation += 1;
    }
    /// The level `path` is served as.
    pub fn level(&self, path: &str) -> Option<String> {
        self.lock().paths.get(&path.to_ascii_lowercase()).cloned()
    }
    /// The levels the table serves, each once.
    pub fn levels(&self) -> Vec<String> {
        let t = self.lock();
        let set: std::collections::BTreeSet<&String> = t.paths.values().collect();
        set.into_iter().cloned().collect()
    }
    fn generation(&self) -> u64 {
        self.lock().generation
    }
    pub fn len(&self) -> usize {
        self.lock().paths.len()
    }
    pub fn is_empty(&self) -> bool {
        self.lock().paths.is_empty()
    }
}

/// What the game's VFS needs to serve store levels: the store's root, the
/// builds, the sandbox in force and the data partition's level paths.
#[derive(Clone, Debug)]
pub struct LevelServe {
    /// The tag store (`<data>/tags`): images read their extents from its `raw/`.
    pub root: PathBuf,
    pub builds: SharedBuilds,
    pub active: ActiveSandbox,
    pub paths: LevelPaths,
    /// The immutable native document of a Studio launch, shared across
    /// the DVD and any content-offer path for the same level.
    pub preview: Option<Arc<StoreFile>>,
}

impl LevelServe {
    /// Pin the exact store layout Studio used for its live edit offsets.
    /// Imported levels also need the builder's sandbox metadata callback.
    pub fn pin_preview(&mut self, stem: &str, hash: &str, imported: bool) -> std::result::Result<(), String> {
        let file = if imported {
            let image = self.builds.with(|b| b.image(stem, NATIVE))?
                .ok_or_else(|| format!("no imported level for {stem}"))?;
            open_image(stem, &image, self.root.join("raw"))?
        } else {
            StoreFile::open(&self.root, stem).map_err(|e| e.to_string())?
        };
        if file.file_hash() != hash {
            return Err(format!("the stored level {stem} changed since Studio opened it. Reopen the level."));
        }
        file.check_raws().map_err(|e| e.to_string())?;
        self.preview = Some(Arc::new(file));
        Ok(())
    }
}

/// Gives the image of a level under a sandbox.
pub trait LevelBuilds: Send {
    /// The identity (`LevelId`, hex) of the image for (`level`, `sandbox`)
    /// without building it; `Ok(None)` when the pair is native.
    fn id(&mut self, level: &str, sandbox: &str) -> std::result::Result<Option<String>, String>;
    /// The image for the pair, built when the store has none; `Ok(None)`
    /// when the pair is native.
    fn image(
        &mut self,
        level: &str,
        sandbox: &str,
    ) -> std::result::Result<Option<LevelImage>, String>;
    /// The build of the pair's image as work to run off the lock, so a long
    /// build holds up no open of another level: `Ok(None)` when the pair is
    /// native, or when this builder builds nothing ahead (the default). Its
    /// `Err` is why the sandbox cannot build the level, as [`Self::image`]
    /// would say. The game's `sandbox.apply` runs it on a worker before it
    /// reloads the level (docs/games/h1/asset-store.md, "Settings"), and
    /// the backend's own threads run it before each image ("Resolved ahead").
    fn build_job(
        &mut self,
        _level: &str,
        _sandbox: &str,
    ) -> std::result::Result<Option<BuildJob>, String> {
        Ok(None)
    }
    /// [`Self::image`] for the pair as work to run off the lock: the image,
    /// built when the store has none, as `image` gives it (and reported as
    /// served as `image` reports it), so the backend's threads hold the
    /// lock only to take the job, never across a build, a store look-up or
    /// a check, and the game thread's [`Self::id`] never waits behind one.
    /// `Ok(None)`: this builder has no such work, and the backend calls
    /// `image` under the lock (the default).
    fn image_job(
        &mut self,
        _level: &str,
        _sandbox: &str,
    ) -> std::result::Result<Option<ImageJob>, String> {
        Ok(None)
    }
}

/// A level's build, taken from [`LevelBuilds::build_job`].
pub type BuildJob = Box<dyn FnOnce() -> std::result::Result<(), String> + Send>;

/// A level's image, taken from [`LevelBuilds::image_job`]: `Ok(None)` when
/// the pair is native.
pub type ImageJob =
    Box<dyn FnOnce() -> std::result::Result<Option<LevelImage>, String> + Send>;

thread_local! {
    static BACKGROUND: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Mark the calling thread a background reader of levels (the Siege
/// census, the bots' nav): no level backend call on it waits for a level
/// to be built, opened or checked, so it never holds the VFS lock across
/// one. A level that is not ready reads as not there yet
/// ([`Error::SharingViolation`]), and [`Backend::resolves_on_use`] says so
/// beforehand; such a reader asks for it ([`Backend::prepare`]) and reads
/// it once it is ready.
pub fn background_reader() {
    BACKGROUND.with(|b| b.set(true));
}

/// `f` as a [`background_reader`], on any thread (the game's included):
/// a census of a map, whose level is read only when it is ready.
pub fn as_background_reader<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            BACKGROUND.with(|b| b.set(self.0));
        }
    }
    let _restore = Restore(BACKGROUND.with(|b| b.replace(true)));
    f()
}

fn on_background_reader() -> bool {
    BACKGROUND.with(std::cell::Cell::get)
}

thread_local! {
    static URGENT: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `f` with its asks ([`Backend::prepare`]) urgent: the player waits for
/// the level (the loading screen's copy, `game_core::map_copy`), so it
/// resolves at a load's priority (`background::load_current`) on a thread
/// of its own, or, when the worker already has it in hand, the worker is
/// raised to that priority until it is done ([`ahead`]). Other asks
/// resolve on the worker at background priority.
pub fn as_urgent<T>(f: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            URGENT.with(|b| b.set(self.0));
        }
    }
    let _restore = Restore(URGENT.with(|b| b.replace(true)));
    f()
}

fn asked_urgently() -> bool {
    URGENT.with(std::cell::Cell::get)
}


/// [`LevelBuilds`] as the backend holds it.
#[derive(Clone)]
pub struct SharedBuilds(pub Arc<Mutex<dyn LevelBuilds>>);

impl std::fmt::Debug for SharedBuilds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SharedBuilds")
    }
}

impl SharedBuilds {
    fn with<T>(&self, f: impl FnOnce(&mut dyn LevelBuilds) -> T) -> T {
        f(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()))
    }

    /// [`LevelBuilds::build_job`] for (`level`, `sandbox`), taken under the
    /// lock and run by the caller without it.
    pub fn build_job(
        &self,
        level: &str,
        sandbox: &str,
    ) -> std::result::Result<Option<BuildJob>, String> {
        self.with(|b| b.build_job(level, sandbox))
    }
}

enum Loaded {
    /// The inner backend's file.
    Native,
    Image(Box<StoreFile>),
    /// The image could not be built or read: why.
    Failed(String),
    /// Not ready, on a background reader, which never waits for a resolve
    /// ([`background_reader`]): loaded again at the next use.
    Pending,
}

struct Held {
    loaded: Loaded,
    /// The sandbox it was loaded under.
    sandbox: String,
    /// The image's `LevelId`, when it is one.
    id: Option<String>,
    opens: usize,
    told: bool,
}

/// Serves `maps\<level>.map` by (level, sandbox) over `inner`.
pub struct LevelMapBackend<B> {
    inner: B,
    builds: SharedBuilds,
    active: ActiveSandbox,
    /// The data partition's level paths; `None` serves `maps\<level>.map`.
    paths: Option<LevelPaths>,
    preview: Option<Arc<StoreFile>>,
    /// By lower-case level name (no extension).
    held: HashMap<String, Held>,
    /// First resolution, then the last pair seen by the slot check. A
    /// guest copy outlives both an idle image eviction and a fresh open
    /// by another reader. Neither may acknowledge a slot change.
    checked: HashMap<String, (String, Option<String>)>,
    /// Levels by last use, newest last: an image no handle holds is dropped
    /// past the newest [`IDLE_IMAGES`] ([`Self::trim`]).
    used: Vec<String>,
    /// Builds, opens and checks levels off the caller's thread, and keeps
    /// the table's levels ready ([`ahead`]).
    ahead: ahead::Ahead,
}

/// Images kept with no handle open: a scan over every level (the lighting
/// rebuild's) opens each in turn, and a held image keeps its whole skeleton
/// in memory (about 200 MB for a Halo 2 campaign level rebuilt for a mix).
const IDLE_IMAGES: usize = 2;

impl<B: Backend> LevelMapBackend<B> {
    /// Serve the levels of the store at `root` over `inner`, each under the
    /// sandbox `active` holds, from the images `builds` gives.
    pub fn new(
        inner: B,
        root: impl Into<PathBuf>,
        builds: SharedBuilds,
        active: ActiveSandbox,
    ) -> Self {
        Self::over(inner, root.into(), builds, active, None)
    }

    fn over(
        inner: B,
        root: PathBuf,
        builds: SharedBuilds,
        active: ActiveSandbox,
        paths: Option<LevelPaths>,
    ) -> Self {
        let ahead = ahead::Ahead::new(builds.clone(), root.join("raw"), active.clone(), paths.clone());
        Self {
            inner,
            builds,
            active,
            paths,
            preview: None,
            held: HashMap::new(),
            checked: HashMap::new(),
            used: Vec::new(),
            ahead,
        }
    }

    /// Wait until every level the table names is ready (or failed) under
    /// the sandbox in force, at most `limit`; `false` when it is not. Only
    /// tests and tools wait: the game never does.
    pub fn settle(&self, limit: std::time::Duration) -> bool {
        self.ahead.settle(limit)
    }

    /// Levels kept ready ahead of their open.
    pub fn ready_levels(&self) -> usize {
        self.ahead.ready()
    }

    pub fn with_preview(mut self, preview: Option<Arc<StoreFile>>) -> Self {
        self.preview = preview;
        self
    }

    fn preview(&self, level: &str) -> Option<&StoreFile> {
        self.preview.as_deref().filter(|f| f.map().eq_ignore_ascii_case(level))
    }

    /// Serve the paths `paths` names (on the data partition) as their
    /// levels, over `inner`; everything else, writes included, is the
    /// inner backend's.
    pub fn on_paths(
        inner: B,
        root: impl Into<PathBuf>,
        builds: SharedBuilds,
        active: ActiveSandbox,
        paths: LevelPaths,
    ) -> Self {
        Self::over(inner, root.into(), builds, active, Some(paths))
    }

    /// The level `path` is served as, if it is one.
    fn key_of(&self, path: &str) -> Option<String> {
        match &self.paths {
            Some(paths) => paths.level(path),
            None => {
                let name = is_map_path(path)?;
                Some(name[..name.len() - 4].to_ascii_lowercase())
            }
        }
    }

    /// Refuses a write to a level's path.
    fn writable(&self, path: &str) -> Result<()> {
        if self.key_of(path).is_some() {
            return Err(Error::AccessDenied);
        }
        Ok(())
    }

    fn load(&self, level: &str) -> Held {
        let sandbox = self.active.get();
        if let Some(file) = self.preview(level) {
            return Held {
                loaded: Loaded::Image(Box::new(file.reader())),
                sandbox,
                id: Some(file.file_hash().to_owned()),
                opens: 0,
                told: false,
            };
        }
        // Built, opened and checked off this thread: ready ahead, or on a
        // thread of its own while this one waits for this level only. A
        // background reader never waits.
        let Some(r) = self.ahead.get(level, &sandbox, !on_background_reader()) else {
            return Held {
                loaded: Loaded::Pending,
                sandbox,
                id: None,
                opens: 0,
                told: false,
            };
        };
        let loaded = match &r.outcome {
            ahead::Outcome::Native => Loaded::Native,
            ahead::Outcome::Image(f) => Loaded::Image(Box::new(f.reader())),
            ahead::Outcome::Failed(why) => Loaded::Failed(why.clone()),
        };
        if !matches!(loaded, Loaded::Failed(_)) {
            self.active.forget_unserved(level);
        }
        Held {
            loaded,
            sandbox,
            id: r.id.clone(),
            opens: 0,
            told: false,
        }
    }

    /// Load `key` again for the pair it would be served under now (`now`,
    /// [`Self::target`]): a ready image of another identity is dropped first.
    fn reload(&mut self, key: &str, now: &(String, Option<String>)) {
        self.ahead.forget_unless(key, &now.0, now.1.as_deref());
        let held = self.load(key);
        self.held.insert(key.to_owned(), held);
    }

    /// The level of a map path, loaded; `None` for any other path.
    fn ensure(&mut self, path: &str) -> Option<String> {
        let key = self.key_of(path)?;
        // A refused stat never reaches opened(), so a previous sandbox's
        // failure must not prevent the next sandbox's first open.
        if self.held.get(&key).is_none_or(|h| {
            matches!(h.loaded, Loaded::Pending)
                || matches!(h.loaded, Loaded::Failed(_)) && h.opens == 0 && h.sandbox != self.active.get()
        }) {
            let held = self.load(&key);
            if !matches!(held.loaded, Loaded::Pending) {
                self.checked.entry(key.clone()).or_insert_with(|| {
                    (held.sandbox.clone(), held.id.clone())
                });
            }
            self.held.insert(key.clone(), held);
        }
        if self.used.last() != Some(&key) {
            self.used.retain(|k| *k != key);
            self.used.push(key.clone());
            self.trim();
        }
        Some(key)
    }

    /// Drops the images no handle holds, past the newest [`IDLE_IMAGES`]
    /// used; a dropped level is loaded again at its next use.
    fn trim(&mut self) {
        let mut idle = 0;
        let mut drop = Vec::new();
        for key in self.used.iter().rev() {
            let Some(h) = self.held.get(key) else { continue };
            if h.opens > 0 || !matches!(h.loaded, Loaded::Image(_)) {
                continue;
            }
            idle += 1;
            if idle > IDLE_IMAGES {
                drop.push(key.clone());
            }
        }
        for key in drop {
            self.held.remove(&key);
            self.used.retain(|k| *k != key);
        }
    }

    /// The pair the level would be served under now.
    fn target(&self, key: &str) -> (String, Option<String>) {
        let sandbox = self.active.get();
        let id = match self.preview(key) {
            Some(file) => Some(file.file_hash().to_owned()),
            None => self.builds.with(|b| b.id(key, &sandbox)).unwrap_or(None),
        };
        (sandbox, id)
    }

    fn refuse(&mut self, path: &str, key: &str) -> Error {
        let h = self.held.get_mut(key).expect("ensured");
        let Loaded::Failed(why) = &h.loaded else {
            unreachable!("served")
        };
        self.active.note_unserved(&h.sandbox, key, path, why);
        if !h.told {
            eprintln!(
                "level maps: {path} under sandbox {}: {why}; the disc's file is not served",
                h.sandbox
            );
            h.told = true;
        }
        Error::FileCorrupt
    }

    /// Whether a look at the level `key` waits for no resolve: it is the
    /// Studio preview, loaded under the sandbox in force, or ready.
    fn warm(&self, key: &str) -> bool {
        let sandbox = self.active.get();
        self.preview(key).is_some()
            || self.held.get(key).is_some_and(|h| {
                h.sandbox == sandbox && !matches!(h.loaded, Loaded::Pending)
            })
            || self.ahead.is_ready(key, &sandbox)
    }

    fn is_native(&self, key: &str) -> bool {

        matches!(self.held.get(key).map(|h| &h.loaded), Some(Loaded::Native))
    }

    /// The `LevelId` of the image `maps\<name>.map` is served from, once it
    /// has been opened; `None` for a native level.
    pub fn level_of(&self, name: &str) -> Option<&str> {
        let key = name
            .strip_suffix(".map")
            .unwrap_or(name)
            .to_ascii_lowercase();
        self.held.get(&key)?.id.as_deref()
    }

    /// The sandbox the level was loaded under, once it has been opened.
    pub fn sandbox_of(&self, name: &str) -> Option<&str> {
        let key = name
            .strip_suffix(".map")
            .unwrap_or(name)
            .to_ascii_lowercase();
        self.held
            .get(&key)
            .filter(|h| !matches!(h.loaded, Loaded::Pending))
            .map(|h| h.sandbox.as_str())
    }
}

pub(crate) fn file_meta(len: u64) -> Metadata {
    let mut m = Metadata {
        basic: BasicInfo {
            attributes: ATTR_READONLY,
            ..Default::default()
        },
        end_of_file: 0,
        allocation_size: 0,
    };
    resize(&mut m, len);
    m
}

impl<B: Backend> Backend for LevelMapBackend<B> {
    fn snapshot_map_bindings(
        &self,
    ) -> std::result::Result<Vec<(String, String)>, crate::StateError> {
        self.inner.snapshot_map_bindings()
    }
    fn opened(&mut self, path: &str) {
        let Some(key) = self.ensure(path) else {
            return self.inner.opened(path);
        };
        if self.held.get(&key).is_some_and(|h| h.opens == 0) {
            let now = self.target(&key);
            if self.held.get(&key).is_some_and(|h| h.sandbox != now.0 || h.id != now.1) {
                self.reload(&key, &now);
            }
        }
        if let Some(h) = self.held.get_mut(&key) {
            h.opens += 1;
            self.active.note_opened(&key, h.id.as_deref());
        }
        if self.is_native(&key) {
            self.inner.opened(path);
        }
    }
    fn closed(&mut self, path: &str) {
        let Some(key) = self.ensure(path) else {
            return self.inner.closed(path);
        };
        let native = self.is_native(&key);
        if let Some(h) = self.held.get_mut(&key) {
            h.opens = h.opens.saturating_sub(1);
        }
        if native {
            self.inner.closed(path);
        }
    }
    fn rescan(&mut self) {
        self.inner.rescan()
    }
    fn read_only(&self) -> bool {
        self.inner.read_only()
    }
    fn stat(&mut self, path: &str) -> Result<Metadata> {
        let Some(key) = self.ensure(path) else {
            return self.inner.stat(path);
        };
        let len = match &self.held[&key].loaded {
            Loaded::Native => return self.inner.stat(path),
            Loaded::Image(f) => f.len(),
            Loaded::Failed(_) => return Err(self.refuse(path, &key)),
            Loaded::Pending => return Err(Error::SharingViolation),
        };
        // Querying the shadowed store file would assemble its own level
        // and apply packages to a second, unrelated set of tags.
        Ok(file_meta(len))
    }
    fn read_directory(&mut self, path: &str) -> Result<Vec<DirectoryEntry>> {
        let mut entries = self.inner.read_directory(path)?;
        for e in &mut entries {
            if e.metadata.is_directory() {
                continue;
            }
            let Some(key) = self.key_of(&format!("{path}\\{}", e.name)) else {
                continue;
            };
            if let Some(Held {
                loaded: Loaded::Image(f),
                ..
            }) = self.held.get(&key)
            {
                resize(&mut e.metadata, f.len());
            }
        }
        Ok(entries)
    }
    fn read_at(&mut self, path: &str, offset: u64, buffer: &mut [u8]) -> Result<usize> {
        let Some(key) = self.ensure(path) else {
            return self.inner.read_at(path, offset, buffer);
        };
        let r = match &mut self.held.get_mut(&key).expect("ensured").loaded {
            Loaded::Native => return self.inner.read_at(path, offset, buffer),
            Loaded::Image(f) => f.read_at(offset, buffer),
            Loaded::Failed(_) => return Err(self.refuse(path, &key)),
            Loaded::Pending => return Err(Error::SharingViolation),
        };
        r.map_err(|e| {
            eprintln!("level maps: {path}: {e}");
            Error::FileCorrupt
        })
    }
    fn volume_info(&mut self) -> Result<VolumeInfo> {
        self.inner.volume_info()
    }
    /// An image is not one host region.
    fn host_file(&mut self, path: &str) -> Option<HostFile> {
        if let Some(key) = self.ensure(path)
            && !self.is_native(&key)
        {
            return None;
        }
        self.inner.host_file(path)
    }
    /// A level served from its image: a stream over the image's bytes
    /// ([`stream_of`]), what the native renderer opens; a refused level
    /// has none; a native one is the inner backend's.
    fn file_source(&mut self, path: &str) -> Option<crate::FileSource> {
        if let Some(key) = self.ensure(path) {
            match &self.held[&key].loaded {
                Loaded::Native => {}
                Loaded::Image(f) => return Some(stream_of(f)),
                Loaded::Failed(_) | Loaded::Pending => return None,
            }
        }
        self.inner.file_source(path)
    }
    /// A reader of its own over the image. A film's worker hashes the map for
    /// seconds after a match starts: a file held open for it would keep the
    /// next match on the build of the last one ([`Self::opened`]).
    fn film_source(&mut self, path: &str) -> Result<Option<crate::FilmMapSource>> {
        if let Some(key) = self.ensure(path) {
            match &self.held[&key].loaded {
                Loaded::Native => {}
                Loaded::Image(f) => return Ok(crate::FilmMapSource::stream(stream_of(f))),
                Loaded::Failed(_) | Loaded::Pending => return Ok(None),
            }
        }
        self.inner.film_source(path)
    }
    fn map_ranges(&mut self, path: &str) -> Option<Vec<(u64, u64)>> {
        if let Some(key) = self.ensure(path)
            && !self.is_native(&key)
        {
            return None;
        }
        self.inner.map_ranges(path)
    }
    fn map_id(&mut self, path: &str) -> Option<content::MapId> {
        if let Some(key) = self.ensure(path)
            && !self.is_native(&key)
        {
            return None;
        }
        self.inner.map_id(path)
    }
    /// On a background reader ([`background_reader`]), a level not ready
    /// under the sandbox in force: a first look there would find it not
    /// there yet. Such a reader leaves it, or asks for it
    /// ([`Backend::prepare`]). On any other thread a first look waits for
    /// the level alone, as the open it is: false.
    fn resolves_on_use(&mut self, path: &str) -> bool {
        match self.key_of(path) {
            Some(key) => on_background_reader() && !self.warm(&key),
            None => self.inner.resolves_on_use(path),
        }
    }

    /// A level not ready: the worker resolves it next, under the sandbox
    /// in force, and keeps it until it is read ([`ahead`]).
    fn prepare(&mut self, path: &str) -> bool {
        match self.key_of(path) {
            Some(key) if !self.warm(&key) => {
                if asked_urgently() {
                    self.ahead.want_now(&key);
                } else {
                    self.ahead.want(&key);
                }
                true
            }
            Some(_) => false,
            None => self.inner.prepare(path),
        }
    }

    fn create(&mut self, path: &str, directory: bool, attributes: u32) -> Result<()> {
        self.writable(path)?;
        self.inner.create(path, directory, attributes)
    }
    fn create_allocated(
        &mut self,
        path: &str,
        directory: bool,
        attributes: u32,
        allocation: u64,
        owner: u64,
    ) -> Result<()> {
        self.writable(path)?;
        self.inner
            .create_allocated(path, directory, attributes, allocation, owner)
    }
    fn overwrite_allocated(&mut self, path: &str, allocation: u64, owner: u64) -> Result<()> {
        self.writable(path)?;
        self.inner.overwrite_allocated(path, allocation, owner)
    }
    fn release_allocation(&mut self, path: &str, owner: u64) -> Result<()> {
        self.inner.release_allocation(path, owner)
    }
    fn write_at(&mut self, path: &str, offset: u64, buffer: &[u8]) -> Result<usize> {
        self.writable(path)?;
        self.inner.write_at(path, offset, buffer)
    }
    fn set_len(&mut self, path: &str, size: u64) -> Result<()> {
        self.writable(path)?;
        self.inner.set_len(path, size)
    }
    fn set_basic_info(&mut self, path: &str, basic: BasicInfo) -> Result<()> {
        self.writable(path)?;
        self.inner.set_basic_info(path, basic)
    }
    fn remove(&mut self, path: &str) -> Result<()> {
        self.writable(path)?;
        self.inner.remove(path)
    }
    fn flush(&mut self, path: &str) -> Result<()> {
        self.inner.flush(path)
    }
    fn format(&mut self) -> Result<()> {
        self.inner.format()
    }
    fn seed(&mut self, seed: &std::path::Path) -> Result<usize> {
        self.inner.seed(seed)
    }
    fn guard_writes(&mut self, scratch: &std::path::Path) -> Result<()> {
        self.inner.guard_writes(scratch)
    }
    fn end_guard(&mut self) {
        self.inner.end_guard()
    }
    fn cleanup(&mut self, path: &str, write_access: bool) -> Result<()> {
        self.inner.cleanup(path, write_access)
    }
    /// Compare with the last slot check even if another reader has
    /// already switched to the new image. An open file stays pinned.
    fn map_changed(&mut self, path: &str) -> bool {
        let Some(key) = self.key_of(path) else {
            return self.inner.map_changed(path);
        };
        // A slot inherited at boot may never have passed through this
        // backend. There is no served id to compare in that case.
        let Some(checked) = self.checked.get(&key) else {
            return self.inner.map_changed(path);
        };
        let now = self.target(&key);
        if *checked == now {
            return self.is_native(&key) && self.inner.map_changed(path);
        }
        let refresh = self.held.get(&key).is_some_and(|h| {
            h.opens == 0 && (h.sandbox != now.0 || h.id != now.1)
        });
        if refresh {
            self.reload(&key, &now);
        }
        self.checked.insert(key, now);
        true
    }
}

#[cfg(test)]
mod mix_tests {
    use super::*;

    #[test]
    fn a_mix_round_trips_and_a_uniform_one_is_its_id() {
        let m = Mix {
            hud: "halo1".into(),
            weapons: "halo2".into(),
            vehicles: "halo1".into(),
            bipeds: NATIVE.into(),
            gameplay: "halo1".into(),
            campaign: "halo2".into(),
            characters: "halo2".into(),
            campaign_overrides: CampaignOverrides::default(),
            multiplayer_characters: None,
            physics: "halo1".into(),
        };
        let id = m.id();
        assert_eq!(
            id,
            "mix:hud=halo1,weapons=halo2,vehicles=halo1,bipeds=native,gameplay=halo1,campaign=halo2"
        );
        assert!(Mix::is_mix(&id));
        assert_eq!(Mix::parse(&id).unwrap(), m);
        assert_eq!(Mix::uniform("halo3").id(), "halo3");
        assert_eq!(Mix::parse("halo3").unwrap(), Mix::uniform("halo3"));
        assert_eq!(
            Mix::parse("mix:campaign=f,gameplay=e,bipeds=a,vehicles=b,weapons=c,hud=d")
                .unwrap()
                .id(),
            "mix:hud=d,weapons=c,vehicles=b,bipeds=a,gameplay=e,campaign=f"
        );
    }

    #[test]
    fn multiplayer_cast_has_its_own_image_key_and_leaves_campaign_alone() {
        let legacy = "mix:hud=halo2,weapons=halo2,vehicles=halo2,bipeds=halo1,gameplay=halo3,campaign=halo3";
        let old = Mix::parse(legacy).unwrap();
        assert_eq!(old.for_multiplayer().characters, "halo1");
        let same = Mix::parse(&format!("{legacy},multiplayer_characters=halo1")).unwrap();
        assert_eq!(same, old);
        assert_eq!(same.id(), legacy);

        let raw = format!("{legacy},multiplayer_characters=halo3");
        let mix = Mix::parse(&raw).unwrap();
        assert_eq!(mix.id(), raw);
        assert!(Mix::parse(&format!("{raw},multiplayer_characters=halo2")).is_err());
        assert_eq!(mix.for_campaign(), old.for_campaign());
        assert_eq!(mix.for_campaign().id(), "halo3");

        let mp = mix.for_multiplayer();
        assert_eq!(mp.bipeds, "halo1");
        assert_eq!(mp.characters, "halo3");
        assert_ne!(mp.id(), old.for_multiplayer().id());
        assert_eq!(mp.for_multiplayer(), mp);
        assert_eq!(Mix::parse(&mp.id()).unwrap().for_multiplayer(), mp);
    }

    #[test]
    fn native_multiplayer_cast_resolves_without_changing_player_or_campaign() {
        let mut mix = Mix::uniform("halo2");
        mix.multiplayer_characters = Some(NATIVE.into());
        assert_eq!(mix.single(), None);
        assert_eq!(mix.for_campaign().id(), "halo2");
        assert_eq!(mix.clone().resolve_native("halo2").id(), "halo2");
        let mp = mix.for_multiplayer().resolve_native("halo1");
        assert_eq!(mp.characters, "halo1");
        assert_eq!(mp.bipeds, "halo2");
        assert_eq!(mp.for_multiplayer(), mp);
        assert_eq!(Mix::parse(&mp.id()).unwrap(), mp);
    }

    #[test]
    fn a_match_has_one_physics_in_both_modes() {
        let id = "mix:hud=halo2,weapons=halo1,vehicles=halo3,bipeds=halo1,gameplay=halo2,campaign=halo3,physics=halo1";
        let mix = Mix::parse(id).unwrap();
        assert_eq!((mix.physics.as_str(), mix.id().as_str()), ("halo1", id));
        assert_eq!(mix.for_campaign().physics, "halo1");
        assert_eq!(mix.for_multiplayer().physics, "halo1");
        assert_eq!(Mix::parse(&mix.for_campaign().id()).unwrap().for_campaign(), mix.for_campaign());
        // No key makes a second one.
        for key in ["campaign_physics", "vehicle_physics", "drive"] {
            assert!(Mix::parse(&format!("{id},{key}=halo2")).is_err(), "{key}");
        }
        // Not chosen: the level's own game, whatever the rest is.
        let mut own = mix.clone();
        own.physics = NATIVE.into();
        for level in ["halo1", "halo2", "halo3"] {
            assert_eq!(own.clone().resolve_native(level).physics, level);
        }
        assert_eq!(Mix::uniform(NATIVE).resolve_native("halo3").id(), "halo3");
    }

    #[test]
    fn a_bad_mix_is_named() {

        for bad in [
            "",
            "mix:hud=halo1",
            "mix:hud=halo1,weapons=halo2,vehicles=halo1,bipeds=halo2,hud=halo3",
            "mix:hud=halo1,weapons=,vehicles=halo1,bipeds=halo2",
            "mix:hud=halo1,guns=halo2,vehicles=halo1,bipeds=halo2",
            "a,b",
        ] {
            assert!(Mix::parse(bad).is_err(), "{bad:?}");
        }
    }
}

#[cfg(test)]
mod mix_campaign_tests {
    use super::*;

    #[test]
    fn campaign_choices_survive_resume_and_never_change_multiplayer() {
        let legacy = "mix:hud=halo1,weapons=halo2,vehicles=halo1,bipeds=halo2,gameplay=halo1,campaign=halo3";
        let raw = format!(
            "{legacy},characters=halo2,campaign_hud=native,campaign_weapons=halo1,\
             campaign_vehicles=halo2,campaign_bipeds=halo1,campaign_gameplay=native"
        );
        let mix = Mix::parse(&raw).unwrap();
        assert_eq!(mix.id(), raw);
        let old = Mix::parse(legacy).unwrap();
        assert_eq!(mix.for_multiplayer(), old.for_multiplayer());
        assert_eq!(old.for_campaign().gameplay, "halo1");
        let run = mix.for_campaign();
        assert_eq!(run.hud, NATIVE);
        assert_eq!(run.weapons, "halo1");
        assert_eq!(run.vehicles, "halo2");
        assert_eq!(run.bipeds, "halo1");
        assert_eq!(run.characters, "halo2");
        assert_eq!(run.gameplay, NATIVE);
        assert_eq!(Mix::parse(&run.id()).unwrap().for_campaign(), run);
        let resolved = run.resolve_native("halo2");
        assert_eq!(resolved.hud, "halo2");
        assert_eq!(resolved.gameplay, "halo2");
        assert_eq!(Mix::parse(&resolved.id()).unwrap().for_campaign().id(), resolved.id());
        assert!(Mix::parse(&format!("{raw},campaign_hud=halo1")).is_err());
    }

    #[test]
    fn a_campaign_level_takes_one_sandbox_and_the_gameplay_axis() {
        let mut m = Mix::uniform("halo2");
        m.weapons = "halo1".into();
        m.gameplay = "halo1".into();
        m.physics = "halo1".into();
        m.campaign = "halo3".into();
        m.characters = m.campaign.clone();
        let c = m.for_campaign();
        assert_eq!(
            c.id(),
            "mix:hud=halo3,weapons=halo3,vehicles=halo3,bipeds=halo3,gameplay=halo1,campaign=halo3"
        );
        m.gameplay = "halo3".into();
        assert!(m.for_campaign().id().ends_with(",campaign=halo3,physics=halo1"), "the physics is its own choice");
        m.physics = "halo3".into();
        assert_eq!(m.for_campaign().id(), "halo3");
        let mp = m.for_multiplayer();
        m.characters = "halo1".into();
        assert_eq!(mp, m.for_multiplayer());
        let cast = m.for_campaign();
        assert_eq!(cast.bipeds, "halo3");
        assert_eq!(cast.characters, "halo1");
        assert!(cast.id().ends_with(",characters=halo1"));
        assert_eq!(Mix::parse(&cast.id()).unwrap(), cast);
        assert!(Mix::parse(&format!("{},characters=halo2", cast.id())).is_err());
    }
}
