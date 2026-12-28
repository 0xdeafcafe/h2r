//! The lobby's map variant and the build before Start Game
//! (docs/extensions/forge/forge-map-variants.md, "The lobby" and "Materialising for a
//! match").
//!
//! **The pick.** [`pick`] reads a variant of the lobby's map from the
//! store (`forge::files::variants::load`, with the hash of the installed
//! map), holds its [`MapId`] as `lobby_start::map_variant` and its
//! preparation here. A change of the lobby's map clears it ([`sync`]); so
//! does leaving the lobby ([`clear`]).
//!
//! **The build.** A pick whose package is cached (a package whose receipt
//! matches the id, [`Maps::cached`]) is [`Prep::Ready`] at once. Any other
//! is built once, off the game thread ([`Maps::build`]), and is
//! [`Prep::Building`] until it is done. `game` may not use `tools`, so the
//! composition root supplies the [`Maps`] (`boot`'s `forge_maps`), through
//! [`install`].
//!
//! **Built elsewhere.** A host with no thread to build on (the browser) gives
//! an [`Elsewhere`] beside its [`Maps`] ([`install_elsewhere`]): the map's
//! hash and the build are asked of it and answered later ([`elsewhere`]).
//!
//! **The kit start.** A game started from the lobby in Forge mode is a new
//! map with the kit ([`pick_kit`]): the base map's empty draft in its session
//! form (`forge_doc::session_form`, which asks for the `forge_kit` recipe),
//! built and cached as any pick is. The session opens on that package, so
//! its starting point, flag and item rows have the spare rows the kit's
//! edits take ([`kit_start`]; docs/extensions/forge/forge-editing.md, "The object menu").
//!
//! **Suggestions.** [`suggest`] marks the variants a game variant's `maps`
//! name; the picker opens on the first.
//!
//! **Map packages.** [`map_packages`] gives the store the variants a map
//! package under `<data>/maps` carries.
//!
//! **Goals.** [`goals`] says in the picker which game types a variant has
//! goals for.
//!
//! **What the game thread asks.** A build holds the [`Maps`] until it is
//! done, so the game thread never waits for them: [`known`] keeps the maps'
//! hashes and the variants' goals, read on a thread, and a pick whose base
//! map is not hashed yet opens its document on the build's thread.
//!
//! **The hold.** Start Game is held while the pick builds, and while it is
//! refused: [`hold`] is the status line's sentence, which
//! `crate::lobby_mode::start_refused` and `crate::lobby_status` use. Every
//! refusal is named; none falls back to the original map.
//!
//! **At load.** [`queue_pick`] gives the started game the built package's
//! slot in place of the lobby's map; Original leaves the map as it is.
//! [`playing`] is the map the lobby's Live session names, which is how a
//! member learns the pick.
//!
//! **Matchmaking.** The game's map variant is its playlist entry's, given to
//! the host's draw ([`playlist`]); no pick is made or used.
//!
//! **Other machines.** A member that joins on a variant builds it from the
//! document Live names, ground and all ([`build_document`], which
//! `live_hle::maps::MapGate` calls) and keeps the id it loaded
//! ([`set_loaded`]). One that cannot does not join, and the host's lobby
//! says who and why ([`members`]). A replica and a film's playback have no
//! pick: their running pick is made from that package's own document
//! ([`begin_run_replica`]), so Map Waves plays the set the host's document
//! holds and the log's genesis is the host's.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use content::MapId;
use content_hash::Sha256;
use forge::files::variants::{self, Error};
use forge_doc::ForgeDoc;

pub mod elsewhere;
pub mod goals;
pub mod known;
pub mod map_packages;
pub mod members;
pub mod playlist;

pub use elsewhere::{Elsewhere, install_elsewhere};
pub use known::Installed;

// Both hosts supply the active packages before the lobby reads the store.
pub use forge::files::variants::install_packaged;

/// A named refusal: the rules table's name and the sentence shown where the
/// player is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub code: &'static str,
    pub sentence: String,
}

impl Refusal {
    pub fn new(code: &'static str, sentence: impl Into<String>) -> Self {
        Self {
            code,
            sentence: sentence.into(),
        }
    }

    /// The refusal of a document this build could not read.
    fn unread(e: &forge_doc::Refusal) -> Refusal {
        let (code, sentence) = match e {
            forge_doc::Refusal::Format(_) => (
                "variant_format",
                "This game's map variant was made with another version of Forge.",
            ),
            _ => ("variant_unreadable", "This game's map variant cannot be read."),
        };
        logging::warn!(target: "map_variants", "{sentence} {e}");
        Refusal::new(code, sentence)
    }

    /// A member's refusal, the host's sentence naming whose it is
    /// (`variant_member`).
    pub fn member(gamertag: &str, inner: &Refusal) -> Refusal {
        Refusal::new("variant_member", format!("{gamertag}: {}", inner.sentence))
    }
}

/// What `MapGate` tells a member whose build was refused.
impl From<Refusal> for live_hle::maps::VariantRefusal {
    fn from(r: Refusal) -> Self {
        Self::new(r.code, r.sentence)
    }
}

impl From<Error> for Refusal {
    fn from(e: Error) -> Self {
        match &e {
            Error::Missing(_) => Refusal::new("variant_missing", format!("{e}")),
            e => Refusal::new(e.code(), e.to_string()),
        }
    }
}

/// What the game needs of the maps and the package library: this machine's
/// maps by hash, the packages built, and the build.
pub trait Maps: Send {
    /// The SHA-256 of this machine's map of that name.
    fn installed(&self, map: &str) -> Option<Sha256>;
    /// The built package of `id`, when one whose receipt matches is on this
    /// machine.
    fn cached(&self, id: &MapId) -> Option<PathBuf>;
    /// Build `doc` and write its package; the package's directory.
    fn build(&mut self, doc: &ForgeDoc) -> Result<PathBuf, Refusal>;
}

/// The maps, shared with the build's thread, which holds them while it
/// builds: the game thread asks [`known`].
pub type SharedMaps = Arc<Mutex<Box<dyn Maps>>>;

/// Where a pick's package stands.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Prep {
    /// Building off the game thread.
    Building,
    /// Built, or cached: the package's directory.
    Ready(PathBuf),
    /// A check failed, or the build did.
    Refused(Refusal),
}

/// The lobby's pick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
    /// The base map's name.
    pub map: String,
    /// The lobby's map (its list id) the pick was made on.
    pub lobby_map: Option<u32>,
    /// The variant's file stem in the store.
    pub file: String,
    pub name: String,
    pub id: Option<MapId>,
    pub prep: Prep,
    /// The pick is a Forge session's new map with the kit ([`pick_kit`]),
    /// not a variant of the store.
    pub kit: bool,
    /// The pick's document has an AI ground recipe, which makes the lobby's
    /// map a Firefight map (`ForgeDoc::ground_recipe`; docs/extensions/forge/forge-firefight.md,
    /// "Playing it").
    pub ground: bool,
    /// The pick's document holds a wave set of its own
    /// (`ForgeDoc::waves`): Map Waves plays it ([`running`]).
    pub waves: Option<forge_doc::waves::Def>,
}

type Cell = Arc<Mutex<Option<Picked>>>;

/// The pick, shared with the build's thread. Tests run side by side, each
/// on its own thread: each has its own lobby.
#[cfg(not(test))]
fn cell() -> Cell {
    static PICK: std::sync::OnceLock<Cell> = std::sync::OnceLock::new();
    PICK.get_or_init(Cell::default).clone()
}

#[cfg(test)]
fn cell() -> Cell {
    thread_local! {
        static PICK: Cell = Cell::default();
    }
    PICK.with(Cell::clone)
}

/// The pick the running game was built from ([`begin_run`]), kept apart
/// from the lobby's: the lobby can change its pick while a game plays.
#[cfg(not(test))]
fn run_cell() -> Cell {
    static RUN: std::sync::OnceLock<Cell> = std::sync::OnceLock::new();
    RUN.get_or_init(Cell::default).clone()
}

#[cfg(test)]
fn run_cell() -> Cell {
    thread_local! {
        static RUN: Cell = Cell::default();
    }
    RUN.with(Cell::clone)
}

fn with_pick<T>(f: impl FnOnce(&mut Option<Picked>) -> T) -> T {
    f(&mut cell().lock().unwrap_or_else(|e| e.into_inner()))
}

#[cfg(not(test))]
static MAPS: Mutex<Option<SharedMaps>> = Mutex::new(None);

#[cfg(not(test))]
fn with_maps<T>(f: impl FnOnce(&mut Option<SharedMaps>) -> T) -> T {
    f(&mut MAPS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// Each test thread has its own maps, as it has its own lobby.
#[cfg(test)]
fn with_maps<T>(f: impl FnOnce(&mut Option<SharedMaps>) -> T) -> T {
    thread_local! {
        static MAPS: std::cell::RefCell<Option<SharedMaps>> = const { std::cell::RefCell::new(None) };
    }
    MAPS.with(|m| f(&mut m.borrow_mut()))
}

/// The maps and package library the builds use, from the composition root.
pub fn install(maps: Box<dyn Maps>) {
    with_maps(|m| *m = Some(Arc::new(Mutex::new(maps))));
}

/// What is known of this machine's map `map`, from the installed [`Maps`]
/// (without them there is no map). It never waits: a map not hashed yet is
/// asked for, and [`known::changes`] counts its arrival.
pub fn installed(map: &str) -> Installed {
    match with_maps(|m| m.clone()) {
        Some(maps) => known::hash(&maps, map),
        None => Installed::Read(None),
    }
}

/// [`installed`] for a thread that may wait for the hash, and for a build
/// that holds the maps: not the game thread.
pub fn read_installed(map: &str) -> Option<Sha256> {
    let maps = with_maps(|m| m.clone())?;
    known::read(&known::shared(), &maps, map)
}

/// Whether a map's hash is being read: a list made now may miss variants.
pub fn reading() -> bool {
    known::reading()
}

/// Asks for the hash of each of `maps` with a variant under `data`, on a
/// thread, so the first list opened finds them read.
pub fn prime(data: PathBuf, maps: Vec<String>) {
    let spawned = background::spawn("map-variants", move || {
        for map in maps {
            if variants::list(&data, &map, None).is_ok_and(|listed| !listed.is_empty()) {
                let _ = installed(&map);
            }
        }
    });
    if let Err(e) = spawned {
        logging::info!(target: "map_variants", "the maps with variants are hashed as they are asked for: {e}");
    }
}

/// Marks the map variants `game` suggests among `listed`: those whose
/// document id a suggestion on the base map `base` (this machine's
/// SHA-256 of it) names. Suggestions for another base, or for a variant
/// not on this machine, mark nothing. `game` only suggests: the pick is
/// not changed (docs/extensions/forge/forge-map-variants.md, "How a pick names a map variant").
pub fn suggest(
    listed: &mut [crate::lobby_mode::VariantEntry],
    game: &::variants::portable::Bundle,
    base: &Sha256,
) {
    let ids: Vec<String> = game.suggested_for(base).map(|m| m.variant.clone()).collect();
    for entry in listed {
        if entry.id.is_some_and(|id| ids.contains(&id.to_string())) {
            entry.suggested_for = Some(game.name.clone());
        }
    }
}

/// The lobby's pick.
pub fn picked() -> Option<Picked> {
    with_pick(|p| p.clone())
}

/// Whether the lobby holds a pick on its map `lobby_map` whose document
/// has AI ground: the lobby's map then plays Firefight as a kit map does
/// (`crate::lobby_start::KitMaps`). A refused or building pick counts; the
/// start's hold says why it cannot start.
pub fn ground_on(lobby_map: Option<u32>) -> bool {
    with_pick(|p| {
        p.as_ref()
            .is_some_and(|p| p.ground && !p.kit && p.lobby_map == lobby_map)
    })
}

/// Whether the lobby holds a pick on its map `lobby_map` whose document
/// has a wave set of its own: what the Map Waves entry plays
/// ([`crate::lobby_start::map_waves_refusal`]).
pub fn waves_on(lobby_map: Option<u32>) -> bool {
    with_pick(|p| {
        p.as_ref()
            .is_some_and(|p| p.waves.is_some() && !p.kit && p.lobby_map == lobby_map)
    })
}

/// A game is starting: it is built from the lobby's pick as it stands,
/// kept as [`running`] until the next game starts. A pick that is not
/// built (or none, as in a campaign game) leaves no running pick.
pub fn begin_run() {
    let built = picked().filter(|p| matches!(p.prep, Prep::Ready(_)));
    *run_cell().lock().unwrap_or_else(|e| e.into_inner()) = built;
}

/// The id of the package this machine loaded for a game it did not pick:
/// a member's join, a film's header.
#[cfg(not(test))]
fn loaded_cell() -> Arc<Mutex<Option<MapId>>> {
    static LOADED: std::sync::OnceLock<Arc<Mutex<Option<MapId>>>> = std::sync::OnceLock::new();
    LOADED.get_or_init(Default::default).clone()
}

#[cfg(test)]
fn loaded_cell() -> Arc<Mutex<Option<MapId>>> {
    thread_local! {
        static LOADED: Arc<Mutex<Option<MapId>>> = Arc::default();
    }
    LOADED.with(Arc::clone)
}

/// This machine loads the package `id` for a game it did not pick: a
/// member's join, or a film's playback. `None` when it loads none.
pub fn set_loaded(id: Option<MapId>) {
    *loaded_cell().lock().unwrap_or_else(|e| e.into_inner()) = id;
}

/// The package [`set_loaded`] named.
pub fn loaded() -> Option<MapId> {
    *loaded_cell().lock().unwrap_or_else(|e| e.into_inner())
}

/// A replica or a film's playback starts: the running pick is the document
/// of the package this machine loaded ([`loaded`]), as the host's was its
/// pick's. No loaded package, or one whose document cannot be read, leaves
/// no running pick, and the refusal says why.
pub fn begin_run_replica() -> Result<(), Refusal> {
    let made = match (loaded(), with_maps(|m| m.clone())) {
        (Some(id), Some(maps)) => run_from(&maps, id),
        (Some(_), None) => Err(Refusal::new(
            "variant_build",
            "This game cannot read a map variant's document.",
        )),
        (None, _) => Ok(None),
    };
    let (picked, result) = match made {
        Ok(picked) => (picked, Ok(())),
        Err(refusal) => (None, Err(refusal)),
    };
    *run_cell().lock().unwrap_or_else(|e| e.into_inner()) = picked;
    result
}

/// The document the package in `dir` was built from, which its manifest's
/// one Forge layer names; `None` for a package with no such layer.
pub(crate) fn document_in(dir: &Path) -> Result<Option<ForgeDoc>, Refusal> {
    let unreadable = |why: String| Refusal::new("variant_unreadable", format!("The map's document cannot be read ({why})."));
    let text = hostfs::read_to_string(dir.join(content::manifest::MANIFEST_FILE))
        .map_err(|e| unreadable(e.to_string()))?;
    let manifest = content::Manifest::from_toml(&text).map_err(|e| unreadable(e.to_string()))?;
    let Some(layer) = manifest.forge.first() else {
        return Ok(None);
    };
    let bytes = hostfs::read(dir.join(&layer.document_file)).map_err(|e| unreadable(e.to_string()))?;
    ForgeDoc::from_bytes(&bytes, &forge_doc::Limits::default())
        .map(Some)
        .map_err(|e| unreadable(e.to_string()))
}

/// The running pick of the package `id`, from its document ([`document_in`]).
fn run_from(maps: &SharedMaps, id: MapId) -> Result<Option<Picked>, Refusal> {
    let dir = match known::package(maps, &id) {
        known::Found::Here(dir) => Some(dir),
        known::Found::No => None,
        // The game starts while a variant builds.
        known::Found::Busy => crate::map_select::data_root().and_then(|data| known::on_disk(data, &id)),
    };
    let Some(dir) = dir else {
        return Ok(None);
    };
    let Some(doc) = document_in(&dir)? else {
        return Ok(None);
    };
    Ok(Some(Picked {
        map: doc.base.map.clone(),
        lobby_map: None,
        file: String::new(),
        name: doc.title.clone(),
        id: Some(id),
        prep: Prep::Ready(dir),
        kit: false,
        ground: matches!(doc.ground_recipe(), Ok(Some(_))),
        waves: doc.waves.clone(),
    }))
}

/// Build the package of the document `bytes` with the installed [`Maps`]
/// (`live_hle::maps::MapGate::on_build`): a member's own build of the
/// variant a host named. The package's directory.
pub fn build_document(bytes: &[u8]) -> Result<PathBuf, live_hle::maps::VariantRefusal> {
    let maps = with_maps(|m| m.clone())
        .ok_or_else(|| Refusal::new("variant_build", "This game cannot build a map variant."))?;
    let doc = ForgeDoc::from_bytes(bytes, &forge_doc::Limits::default())
        .map_err(|e| Refusal::unread(&e))?;
    if doc.builder != forge_doc::BuilderVersions::CURRENT {
        return Err(Refusal::new(
            "variant_builder",
            format!("{} was made with another version of Forge.", doc.title),
        )
        .into());
    }
    let built = maps.lock().unwrap_or_else(|e| e.into_inner()).build(&doc);
    Ok(built?)
}

/// The pick the running game was built from ([`begin_run`]); `None` for
/// Original, and before any game has started.
pub fn running() -> Option<Picked> {
    run_cell().lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The running pick set directly, for tests of what plays from it.
#[cfg(any(test, feature = "testing"))]
pub fn set_running(picked: Option<Picked>) {
    *run_cell().lock().unwrap_or_else(|e| e.into_inner()) = picked;
}

/// Pick the variant `file` of `map`, the lobby's map being `lobby_map`, and
/// start its build. A variant that fails a check is held as picked and
/// refused ([`Prep::Refused`]), so Start Game says why. It never waits for
/// `maps`: while the map's hash is not known the checks are the thread's
/// too. The thread the build runs on, when there is one.
pub fn pick(
    data: &Path,
    map: &str,
    lobby_map: Option<u32>,
    file: &str,
    maps: &SharedMaps,
) -> Option<JoinHandle<()>> {
    let mut picked = Picked {
        map: map.to_owned(),
        lobby_map,
        file: file.to_owned(),
        name: file.to_owned(),
        id: None,
        prep: Prep::Building,
        kit: false,
        ground: false,
        waves: None,
    };
    // What the list knows of it stands until its document is opened.
    if known::hash(maps, map) == Installed::Unread
        && let Ok(listed) = variants::list(data, map, None)
        && let Some(listed) = listed.into_iter().find(|l| l.file == file)
    {
        picked.name = listed.name;
        picked.ground = listed.ground;
    }
    let data = data.to_owned();
    begin(picked, maps, Box::new(move |mut picked, installed| {
        match variants::load(&data, &picked.map, &picked.file, installed.as_ref()) {
            Ok(doc) => {
                picked.ground = matches!(doc.ground_recipe(), Ok(Some(_)));
                picked.waves = doc.waves.clone();
                opened(picked, doc)
            }
            Err(e) => {
                picked.prep = Prep::Refused(e.into());
                (picked, None)
            }
        }
    }))
}

/// The base map `map`'s new map with the kit, for a Forge session: its
/// empty draft in the session form, picked and built as a variant is. The
/// installed map's hash is the draft's base; a map this machine does not
/// have is refused by name. The thread the build runs on, when there is
/// one.
pub fn pick_kit(
    map: &str,
    lobby_map: Option<u32>,
    author: &str,
    maps: &SharedMaps,
) -> Option<JoinHandle<()>> {
    let picked = Picked {
        map: map.to_owned(),
        lobby_map,
        file: String::new(),
        name: map.to_owned(),
        id: None,
        prep: Prep::Building,
        kit: true,
        ground: false,
        waves: None,
    };
    let author = author.to_owned();
    begin(picked, maps, Box::new(move |mut picked, installed| {
        let map = picked.map.clone();
        let Some(sha256) = installed else {
            picked.prep = Prep::Refused(Refusal::new(
                "variant_base_missing",
                format!("{map} is not installed on this machine, so Forge cannot add a kit to it."),
            ));
            return (picked, None);
        };
        let mut doc = ForgeDoc {
            format: forge_doc::FORMAT,
            builder: forge_doc::BuilderVersions::CURRENT,
            base: forge_doc::MapRef {
                map: map.clone(),
                sha256,
            },
            sources: vec![],
            title: map,
            author,
            description: String::new(),
            recipes: vec![],
            imports: vec![],
            ops: vec![],
            expect: None,
            waves: None,
        };
        doc.format = doc.required_format();
        opened(picked, forge_doc::session_form(&doc))
    }))
}

/// Opens a pick's document with the base map's hash: the pick with what the
/// document says, and the document, or the pick refused.
type Open = Box<dyn FnOnce(Picked, Option<Sha256>) -> (Picked, Option<ForgeDoc>) + Send>;

/// The pick of `doc`: its name and [`MapId`].
fn opened(mut picked: Picked, doc: ForgeDoc) -> (Picked, Option<ForgeDoc>) {
    picked.name = doc.title.clone();
    match doc.id() {
        Ok(document) => {
            picked.id = Some(MapId::forge(doc.base.sha256, document));
            (picked, Some(doc))
        }
        Err(e) => {
            picked.prep = Prep::Refused(Refusal::new(
                "variant_unreadable",
                format!("{} cannot be read ({e}).", doc.title),
            ));
            (picked, None)
        }
    }
}

/// What is left of a pick: its document to open once the map is hashed, or
/// its map to build.
enum Work {
    Open(Open),
    Build(Box<ForgeDoc>),
}

/// Holds the pick and gets its package: `Ready` at once when it is cached,
/// else built once off the game thread. The document opens here when the
/// map's hash is known, else on that thread too.
fn begin(waiting: Picked, maps: &SharedMaps, open: Open) -> Option<JoinHandle<()>> {
    let (mut picked, work) = match known::hash(maps, &waiting.map) {
        Installed::Unread => (waiting, Work::Open(open)),
        Installed::Read(installed) => {
            let (mut picked, doc) = open(waiting, installed);
            let (Some(doc), Some(id)) = (doc, picked.id) else {
                set(picked);
                return None;
            };
            if let known::Found::Here(dir) = known::package(maps, &id) {
                picked.prep = Prep::Ready(dir);
                set(picked);
                return None;
            }
            (picked, Work::Build(Box::new(doc)))
        }
    };
    let turn = set(picked.clone());
    if elsewhere::installed() {
        elsewhere::go_on(maps, turn, picked, work);
        return None;
    }
    let (maps, pick, state) = (Arc::clone(maps), cell(), known::shared());
    Some(std::thread::spawn(move || {
        // A pick that changed meanwhile keeps its own state.
        let hold = |picked: &Picked| {
            let mut held = pick.lock().unwrap_or_else(|e| e.into_inner());
            if known::is_turn(&state, turn) {
                *held = Some(picked.clone());
            }
        };
        let doc = match work {
            Work::Build(doc) => Some(*doc),
            Work::Open(open) => {
                let installed = known::read(&state, &maps, &picked.map);
                let (now, doc) = open(picked, installed);
                picked = now;
                hold(&picked);
                doc
            }
        };
        let (Some(doc), Some(id)) = (doc, picked.id) else { return };
        picked.prep = {
            let mut maps = maps.lock().unwrap_or_else(|e| e.into_inner());
            match maps.cached(&id) {
                Some(dir) => Prep::Ready(dir),
                None => match maps.build(&doc) {
                    Ok(dir) => Prep::Ready(dir),
                    Err(refusal) => Prep::Refused(refusal),
                },
            }
        };
        hold(&picked);
    }))
}

/// [`pick`] with the installed [`Maps`]; `None` without them (no builder in
/// this build, which refuses the pick by name).
pub fn pick_installed(
    data: &Path,
    map: &str,
    lobby_map: Option<u32>,
    file: &str,
) -> Option<JoinHandle<()>> {
    let Some(maps) = with_maps(|m| m.clone()) else {
        set(Picked {
            map: map.to_owned(),
            lobby_map,
            file: file.to_owned(),
            name: file.to_owned(),
            id: None,
            prep: Prep::Refused(Refusal::new(
                "variant_build",
                format!("{file} cannot be built in this game."),
            )),
            kit: false,
            ground: false,
            waves: None,
        });
        return None;
    };
    pick(data, map, lobby_map, file, &maps)
}

/// Holds `picked`; its turn ([`known::is_turn`]).
fn set(picked: Picked) -> u64 {
    crate::lobby_start::set_map_variant(picked.id);
    with_pick(|p| {
        *p = Some(picked);
        known::next_turn()
    })
}

/// Back to Original: no pick.
pub fn clear() {
    crate::lobby_start::set_map_variant(None);
    forget();
}

/// The lobby's pick, but not the id `lobby_start` holds: the lobby was left
/// (`lobby_start::clear` resets that itself).
pub fn forget() {
    with_pick(|p| {
        *p = None;
        known::next_turn();
    });
}

/// The lobby's map is `lobby_map` now: a pick made on another map is
/// cleared. Called wherever the lobby's state is read, so it also gives
/// `lobby_start` the id of a pick whose document opened on a thread.
pub fn sync(lobby_map: Option<u32>) {
    let held = with_pick(|p| p.as_ref().map(|p| (p.lobby_map, p.id)));
    match held {
        Some((map, _)) if map != lobby_map => clear(),
        Some((_, id)) if crate::lobby_start::map_variant() != id => crate::lobby_start::set_map_variant(id),
        _ => {}
    }
}

/// The sentence Start Game is held with: the pick is building, or refused.
/// `None` for Original and for a built pick.
pub fn hold() -> Option<String> {
    with_pick(|p| {
        let p = p.as_ref()?;
        match &p.prep {
            Prep::Ready(_) => None,
            Prep::Building => Some(match p.id.and_then(|id| elsewhere::doing(&id)) {
                Some(doing) => format!("Building {}\u{2026} {doing}", p.name),
                None => format!("Building {}\u{2026}", p.name),
            }),
            Prep::Refused(r) => Some(r.sentence.clone()),
        }
    })
}

/// The refusal that holds the start, by name.
pub fn refusal() -> Option<Refusal> {
    with_pick(|p| match p.as_ref()?.prep.clone() {
        Prep::Refused(r) => Some(r),
        _ => None,
    })
}

/// Keep the lobby's kit start in step with its mode and map. In Forge
/// mode the lobby's map is built with the kit ([`pick_kit`]) once, when the
/// mode or the map is first Forge's; leaving Forge mode drops it. `base` is
/// the lobby's map name, none when it is not known. A game with no builder
/// ([`install`]) has no kit start: Forge runs on the map as it is, and the
/// kit's adds are refused by name.
pub fn follow_mode(
    forge: bool,
    lobby_map: Option<u32>,
    base: Option<&str>,
    author: impl FnOnce() -> String,
) {
    let held = with_pick(|p| p.as_ref().filter(|p| p.kit).map(|p| p.lobby_map));
    match (forge, held) {
        (false, Some(_)) => clear(),
        (true, Some(_)) if base.is_none() => clear(),
        (true, Some(map)) if map == lobby_map => {}
        (true, _) => {
            if let (Some(base), Some(maps)) = (base, with_maps(|m| m.clone())) {
                pick_kit(base, lobby_map, &author(), &maps);
            }
        }
        (false, None) => {}
    }
}

/// The id of the kit package a Forge session starts on: the pick is a
/// new map with the kit ([`pick_kit`]) and is built.
pub fn kit_start() -> Option<MapId> {
    with_pick(|p| {
        let p = p.as_ref().filter(|p| p.kit)?;
        match (&p.prep, p.id) {
            (Prep::Ready(_), Some(id)) => Some(id),
            _ => None,
        }
    })
}

/// The built package the session selects for the lobby's map.
pub fn package() -> Option<(MapId, PathBuf)> {
    with_pick(|p| {
        let p = p.as_ref()?;
        match (&p.prep, p.id) {
            (Prep::Ready(dir), Some(id)) => Some((id, dir.clone())),
            _ => None,
        }
    })
}

/// The map a game started on the lobby's map `lobby_map` is played on, when
/// the pick there is a built variant: what the lobby's Live session names.
/// The kit start of a Forge session is no variant anyone can fetch.
pub fn playing(lobby_map: u32) -> Option<MapId> {
    with_pick(|p| {
        let p = p.as_ref().filter(|p| !p.kit && p.lobby_map == Some(lobby_map))?;
        matches!(p.prep, Prep::Ready(_)).then_some(p.id).flatten()
    })
}

/// Whether a start in `mode` loads the pick's package: a Forge session its
/// kit start, any other game the variant picked.
fn loads(pick: &Picked, mode: crate::lobby_start::Mode) -> bool {
    matches!(pick.prep, Prep::Ready(_)) && pick.kit == (mode == crate::lobby_start::Mode::Forge)
}

/// The lobby keeps the base map selected. Only the matching multiplayer
/// start takes the pick's installed offer, leaving later play copies alone.
pub fn queue_pick<M: crate::layout_glue::Gm>(memory: &mut M, options: u32) {
    use crate::level_boot::{MODE_MULTIPLAYER, OPT_MAP, OPT_MODE, OPT_PATH, OPT_PATH_LEN};
    // A matchmade game plays its playlist entry's map ([`playlist`]), not a
    // pick left from a custom game's lobby.
    if playlist::matchmade(&*memory) {
        return;
    }
    let Some(pick) = picked().filter(|p| loads(p, crate::lobby_start::mode())) else { return };
    let Some(base) = pick.lobby_map else { return }; // direct boots have their own request
    if options.checked_add(OPT_PATH + OPT_PATH_LEN).is_none()
        || memory.u32(options + OPT_MODE) != Some(MODE_MULTIPLAYER)
        || memory.u32(options + OPT_MAP) != Some(base)
    {
        return;
    }
    let Some(catalogue) = crate::map_select::current() else { return };
    let Some(map) = pick.id.and_then(|id| catalogue.package_map(id)) else { return };
    let mut path = [0; OPT_PATH_LEN as usize];
    if !memory.rd(options + OPT_PATH, &mut path) {
        return;
    }
    let end = path.iter().position(|b| *b == 0).unwrap_or(path.len());
    if let Some(next) = kit_options(base, &path[..end], &pick.map, map) {
        // Write the id and its scenario together.
        if !memory.wr(options + OPT_MAP, &next) {
            logging::warn!(target: "forge", "could not queue {} on {}", pick.name, pick.map);
        }
    }
}

fn kit_options(base: u32, path: &[u8], name: &str, map: &crate::map_select::Map) -> Option<Vec<u8>> {
    let stem = std::str::from_utf8(path).ok()?.rsplit('\\').next()?;
    if !stem.eq_ignore_ascii_case(name) || map.id == base
        || map.path.len() >= crate::level_boot::OPT_PATH_LEN as usize || map.path.contains('\0')
    {
        return None;
    }
    let mut next = vec![0; 4 + crate::level_boot::OPT_PATH_LEN as usize];
    next[..4].copy_from_slice(&map.id.to_le_bytes());
    next[4..4 + map.path.len()].copy_from_slice(map.path.as_bytes());
    Some(next)
}

#[cfg(test)]
mod tests;
