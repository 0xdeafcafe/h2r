//! The web build's window (docs/apps/studio-web/web-editor.md, "The
//! window"): the menu bar, and under it the editor's own pages
//! (`web/editor.rs`), over the maps of a disc image or game folder the
//! page's disc worker reads. Nothing here touches the browser: the page
//! hands the disc's maps and a map's document ranges in as [`Incoming`] and
//! takes [`Request`]s out, so the same code builds and tests on the host.
//!
//! A map opens in two steps: its tags, then its level, which is read as
//! soon as they are there.

/// The game that plays in the page: its bar, its keys and what it is asked.
#[cfg(not(any(feature = "native", test)))]
mod play;

use std::sync::Arc;

use dear_imgui_rs::{MouseButton, Ui};
use crate::app::shortcuts::Command as Shortcut;
use h2_web::on_demand::{self, DiscBytes};
use h2_web::ranges::{Ranges, SentMap};
use h2_web::scenario::{self, Session};
use ::workspace::one_level::LevelRow;
use ::workspace::xbox::Check;

use super::editor::{Editor, Gpu};
use super::files::Files;
use super::gated;
use super::kept::Kept;
use super::made::{self, Built, Own};
use super::others;
use super::restart::{self, MapRecord, Session as RestoreSession};
use super::start::{Ask, BodyHeard, Disc, FilmAsk, FilmHeard, Lay, LiveAsk, LiveHeard};
use crate::theme::{self, Theme, icon};
use crate::ui::kit::{self, icon::Icon, menu::{self, MenuRow}, tips::Bound};

/// The most Studio holds for one map's tags: the bytes the disc worker's
/// load read (the header, tag index, strings and metadata; never the map's
/// raw data). An open map holds these bytes and its metadata once more in
/// its document. The largest map measured sends under 10 MiB
/// (docs/apps/studio-web/notes/document-memory.md).
pub const MAX_HELD_BYTES: u64 = 32 << 20;

/// The module's memory below the Dear ImGui provider's `GLOBAL_BASE`: Rust's
/// data and stack, and nothing a map can have.
const RESERVED: u64 = 64 << 20;

/// The most the files of a level's scenario document may take in a module
/// of `memory` bytes. While it opens, Studio holds them twice (the page's
/// buffer and the files), the document is about three times their size, and
/// the last sixth is Dear ImGui's and the tags'. 256 MiB gives 32 MiB,
/// which a multiplayer level fits; 512 MiB gives 74 MiB, for a campaign
/// level, and 1 GiB leaves room for its art beside it (docs/apps/studio-web/studio-crates.md, "Memory").
pub fn max_level_bytes(memory: u64) -> u64 {
    memory.saturating_sub(RESERVED) / 6
}

/// The most kept of the pictures, models and sounds a page has shown, in a
/// module of `memory` bytes, beside the open map's documents: 16 MiB of
/// 256 MiB, 32 MiB of 512 MiB and 64 MiB of 1 GiB (docs/apps/studio-web/web-editor.md,
/// "Bytes read on demand").
pub fn max_kept_bytes(memory: u64) -> u64 {
    (memory / 16).clamp(16 << 20, 64 << 20)
}

/// The module's memory, which `scripts/studio-web.sh` sets and which does
/// not grow. A native test has no such limit.
pub fn memory() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return std::arch::wasm32::memory_size::<0>() as u64 * 65536;
    #[cfg(not(target_arch = "wasm32"))]
    return u64::MAX;
}

/// What a page has to have free for a step of a level's art or for one model
/// more: more than any of them takes, and some for the interface.
pub const SPARE: usize = 128 << 20;

/// Whether the module can still hold `bytes` more. Memory that runs out ends
/// the page, so what can be left out asks first. It asks in pieces as large as
/// the largest list of a level.
pub fn room_for(bytes: usize) -> bool {
    const PIECE: usize = 32 << 20;
    // A native test has no such limit.
    if cfg!(not(target_arch = "wasm32")) {
        return true;
    }
    let mut held: Vec<Vec<u8>> = Vec::new();
    (0..bytes.div_ceil(PIECE)).all(|_| {
        let mut piece = Vec::new();
        let fits = piece.try_reserve_exact(PIECE).is_ok();
        held.push(std::hint::black_box(piece));
        fits
    })
}

/// Where the visitor's packages are, of what the tools write
/// (`package_doc`).
const PACKAGES: &str = "/data/packages/";
const SAVE_MAP: &str = "Save into the package";

/// The game's executable, beside the maps: the tables its materials and models
/// are drawn with are in it (`web/src/halo2/studio/model.ts`, `EXECUTABLE`).
pub const EXECUTABLE: &str = "default.xbe";

/// The map whose lists name a disc's levels, and the most kept of it.
const MENU: &str = "mainmenu.map";
const MENU_KEPT: u64 = 16 << 20;

/// One map of the open disc image or game folder, as the disc worker
/// reported it (`web/src/halo2/report.ts`, `MapReport`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscMap {
    /// Its path as the disc lists it (`/maps/zanzibar.map`, or a folder's
    /// `halo2/maps/zanzibar.map`): what [`Request::OpenMap`] names.
    pub path: String,
    /// Its name from the map's header.
    pub name: String,
    /// Its cache kind (`multiplayer`, `campaign`, `shared`...).
    pub kind: String,
    pub scenario: String,
    pub bytes: u64,
}

impl DiscMap {
    /// The file name the path ends in.
    pub fn file(&self) -> &str {
        self.path.rsplit(['/', '\\']).next().unwrap_or(&self.path)
    }

    /// That name without its ending: `03a_oldmombasa`.
    pub fn stem(&self) -> &str {
        let file = self.file();
        file.rsplit_once('.').map_or(file, |(stem, _)| stem)
    }
}

/// The buildings cut out of one level of the visitor's disc
/// (`level_read::chunks::cut`).
#[derive(Debug)]
pub struct Cut {
    pub bytes: Vec<u8>,
    /// The browser had them from an earlier cut.
    pub kept: bool,
    /// Why it does not have them for the next visit.
    pub unkept: Option<String>,
}

/// The ready-made structures cut out of one level of the visitor's disc
/// (`level_read::pack_levels`): the files of the pack by their path in it, but
/// for the textures, which the page has.
#[derive(Debug, Default)]
pub struct Structures {
    pub files: Vec<(String, Vec<u8>)>,
    /// The browser had them from an earlier cut.
    pub kept: bool,
    /// Why it does not have them for the next visit.
    pub unkept: Option<String>,
}

/// What the page hands the shell.
#[derive(Debug)]
pub enum Incoming {
    /// Something is being read: its name.
    Reading(String),
    ReadCancelled,
    /// A disc image or game folder is open ([`super::start::Disc`]).
    Disc { name: String, maps: Vec<DiscMap>, executable: u64, fonts: Vec<(String, u64)> },
    /// A map's document, as the byte ranges the disc worker's load read
    /// (`h2_web::ranges::Ranges::encode`): its file name and the buffer.
    /// `laid` when its saved geometry ([`Lay`]) is in it.
    Opened { file: String, ranges: Vec<u8>, laid: bool },
    /// The saved geometry of the map `file` did not go on it, and the disc's
    /// own opens.
    Unlaid { file: String, why: String },
    /// The open map's scenario document, as the parts of its files the disc
    /// worker's read of it touched (`h2_web::scenario::encode`).
    Scenario { file: String, files: Vec<u8> },
    /// The answer to a [`Request::ReadBytes`], or why there is none.
    Bytes { id: u32, got: Result<Vec<u8>, String> },
    /// The disc worker wrote the patched map and the browser downloads it.
    Saved { name: String, bytes: u64 },
    /// The patch asked for by [`Request::Patch`] of the map `file`: the
    /// SHA-256 of the map and the patch, or why there is none.
    Patched { file: String, got: Result<(String, Vec<u8>), String> },
    /// The SHA-256 asked for by [`Request::Sum`] of the map `file`, or why
    /// there is none.
    Summed { file: String, got: Result<String, String> },
    /// How far the cut of a level's buildings is: `done` of `of`, 0 while that
    /// is not known.
    Cutting { level: String, doing: String, done: usize, of: usize },
    /// The buildings of a level asked for by [`Request::Cut`], or why there
    /// are none. A cut that was stopped sends nothing.
    Cut { level: String, got: Result<Cut, String> },
    /// How far the cut of a level's ready-made structures is, as `Cutting`.
    StructuresCutting { level: String, doing: String, done: usize, of: usize },
    /// Those of a level that a [`Request::Structures`] or a
    /// [`Request::KeptStructures`] asked for, or why there are none. A cut that
    /// was stopped sends nothing.
    StructuresCut { level: String, got: Result<Structures, String> },
    /// The map `map` is next of those whose tags are listed, after `done` of
    /// `of`.
    Listing { map: String, done: usize, of: usize },
    /// The tags of one map (`h2_web::tag_lists`), or why they are not taken.
    Listed { map: String, got: Result<Vec<u8>, String> },
    /// No more lists come for a [`Request::Lists`]: `missing` maps of `of` are
    /// still to be read, `failed` could not be, and `unkept` is why the
    /// browser does not have them for the next visit.
    Lists { missing: usize, of: usize, failed: Vec<String>, unkept: Option<String> },
    /// The level `map` is next of those looked through for a value, after
    /// `done` of `of`.
    ValuesReading { map: String, done: usize, of: usize },
    /// What was found in one (`tag_document::values::Results` as JSON).
    ValuesFound(String),
    /// Every level is looked through, or why not.
    ValuesDone(Option<String>),
    /// The map `map` is next of those read for the palettes, after `done` of
    /// `of`.
    PalettesReading { map: String, done: usize, of: usize },
    /// The palettes' catalogue (`level_palettes::Catalogue` as JSON) and what of
    /// the maps did not decode, or why there is none. `unkept` is why the browser
    /// does not have it for the next visit.
    Palettes { got: Result<(Vec<u8>, Vec<String>), String>, unkept: Option<String> },
    /// The picture asked for as `id`, or why there is none.
    Picture { id: String, got: Result<tag_pictures::Picture, String> },
    /// The step the build of a map is at: `done` of `of` are behind it.
    Building { doing: String, done: usize, of: usize },
    /// The map asked for by [`Request::Build`], or why there is none. A build
    /// that was stopped sends nothing.
    Built(Result<Built, String>),
    /// The level the build of a package is at: `done` of `of` are behind it.
    Packing { doing: String, done: usize, of: usize },
    /// What a [`Request::Pack`] made of each level the package changes, or why
    /// it made none. A build that was stopped sends nothing.
    Packed(Result<Vec<LevelRow>, String>),
    /// The step a [`Request::Xbox`] is at: `done` of `of` are behind it.
    MakingXbox { doing: String, done: usize, of: usize },
    /// What came of it: what the original Xbox gets of the level, and whether
    /// something of the disc is in the file, or why there is none. One that
    /// was stopped sends nothing.
    MadeXbox(Result<(Check, bool), String>),
    StructureExported { name: String, notes: Vec<String> },
    /// What the encoder says of a short film's video.
    Film(FilmHeard),
    /// What the page says of the camera, for `body_camera::page`.
    Body(BodyHeard),
    Live(LiveHeard),
    /// A file of the visitor's own that was picked: a material, a script, a
    /// sound, a package or a picture.
    File { name: String, bytes: Vec<u8> },
    LevelMesh { name: String, bytes: Vec<u8> },
    /// A sound or a package that was dropped on the window.
    Dropped { name: String, bytes: Vec<u8> },
    /// The disc or folder the site remembers (`web/src/halo2/remember.ts`),
    /// which File > Continue opens, or none.
    Remembered(Option<String>),
    DiscStorage(super::start::DiscStorage),
    DiscNote(String),
    /// The other games' discs and converted levels, whenever they change.
    Others(others::Told),
    /// A file of the tools' own that the page kept from the last visit.
    Kept { path: String, bytes: Vec<u8> },
    /// A file the page's games have too, a Forge map or a prefab, as another
    /// wrote it; no bytes when it is gone.
    ForgeFile { path: String, bytes: Option<Vec<u8>> },
    /// The host has checked for a disc it can reopen.
    StartupFinished,
    /// A map or its scenario could not be read.
    OpenFailed(String),
    /// What the page says of the game that plays in it.
    Game(GameSays),
    /// Something could not be read or written.
    Failed(String),
}

/// What the page says of the game that plays in it (`HostEvent`'s `play*`,
/// web/src/halo2/studio/model.ts).
#[derive(Debug)]
pub enum GameSays {
    /// How the game made ready ahead of the first Play stands.
    Ready { state: String, words: String, share: Option<f32> },
    /// The step a start is at.
    Step { words: String, share: Option<f32> },
    Note(String),
    /// Its first picture came.
    Started,
    /// It ended by itself, with why when it did not mean to.
    Ended(Option<String>),
    /// It has the keys and the mouse, or gave them back.
    Focus(bool),
    /// F5 or F6 was pressed while it has them.
    Key { key: String, shift: bool },
    /// The answer to a call, as JSON, or why there is none.
    Answer { id: u32, got: Result<String, String> },
}

/// What the shell asks of the page.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    /// Show the picker for a disc image (`.iso`, `.xiso`).
    PickDisc,
    /// Show the folder picker for a game folder.
    PickFolder,
    /// Show the picker for loose `.map` files.
    PickMap,
    /// Open the disc or folder the site remembers.
    ContinueLast,
    DiscStorage(&'static str),
    DiscIso(String),
    /// Open the map at this [`DiscMap::path`] of the open disc, or the one
    /// made here at [`made::path_of`], whose package is `own`, with its saved
    /// geometry laid over it.
    OpenMap { path: String, lay: Option<Lay>, own: Option<Own> },
    /// Stop the disc or level read in progress.
    StopRead,
    /// Read the scenario document of the map opened last.
    OpenScenario,
    /// Read parts of the open map's files (`h2_web::on_demand`).
    ReadBytes(on_demand::Ask),
    /// Read parts of the disc's main menu, whether a map is open or not:
    /// [`super::start::Start::menu`]. Its answer is an [`Incoming::Bytes`] too.
    ReadNames(on_demand::Ask),
    /// Write the open map with these changes (a level's,
    /// `h2_web::scenario::save_carried`, or the tag document's alone,
    /// `h2_web::ranges::encode_patches`) from the disc and download it as
    /// `name`.
    Save { name: String, patches: Vec<u8> },
    /// Make the patch from the open map to itself with a level's geometry
    /// `changes` in it (`h2_web::scenario::patch`), for a package to keep.
    /// `text` is its description.
    Patch { text: String, changes: Vec<u8> },
    /// Sum the open map as the disc has it, for a map variant to name.
    Sum,
    /// Show the picker for a material saved before (`.h2shader`).
    PickMaterial,
    /// Show the picker for a picture (PNG or JPEG).
    PickPicture,
    /// Show the picker for a game type script (`.rules`).
    PickScript,
    /// Show the picker for a sound (`.wav`, `.flac`).
    PickSound,
    /// Show the picker for a clip's file (`.glb`, `.gltf`, `.jma`).
    PickClip,
    /// Show the picker for a model's file (`.glb`, `.gltf`, `.obj`).
    PickMesh,
    /// Pick the mesh from which a new level is built.
    PickLevelMesh,
    /// Download the first BSP with the saved geometry, if there is any.
    ExportStructure { file: String, lay: Option<Lay>, from_disc: bool },
    /// Show the picker for a file of text that ends so (`.hsc`, `.txt`).
    PickText(&'static str),
    /// Show the picker for the archive of a package (`.h2pkg`).
    PickPackage,
    /// Cut the buildings out of this level of the disc, unless the browser
    /// has them from before (docs/apps/studio-web/web-editor.md,
    /// "Buildings").
    Cut(String),
    /// End the cut that runs, which then sends nothing.
    StopCut,
    /// Cut the ready-made structures out of this level of the disc, unless the
    /// browser has them from before (docs/apps/studio/structure-pack.md, "In
    /// the browser").
    Structures(String),
    /// Those of these levels that the browser has from before.
    KeptStructures(Vec<String>),
    /// End the cut of structures that runs, which then sends nothing.
    StopStructures,
    /// The tags of every map of the disc, as the browser has them from before,
    /// or with `read` the maps it lacks read too
    /// (docs/apps/studio-web/web-editor.md, "Every map's tags at once").
    Lists { read: bool },
    /// End that reading, which then sends nothing.
    StopLists,
    /// What every map of the disc can place
    /// (docs/apps/studio-web/web-editor.md, "What every map has"), as
    /// [`super::start::Ask::Palettes`] asks for it.
    Palettes(&'static str),
    /// End that reading, which then sends nothing.
    StopPalettes,
    /// Draw pictures of the disc's things: [`super::start::Ask::Pictures`].
    Pictures(String),
    /// Look through the levels' values: [`super::start::Ask::Values`].
    Values(String),
    /// End that search.
    StopValues,
    /// Build a map out of the open disc (docs/apps/studio-web/web-editor.md,
    /// "A map made here"), or the package `own` again, with the ready-made
    /// structures of the levels `structures`, which the page has.
    Build { ask: String, own: Option<Own>, mesh: Option<(String, Vec<u8>)>, structures: Vec<String> },
    /// End the build that runs, which then sends nothing.
    StopBuild,
    /// Build a package on levels of the open disc
    /// (docs/apps/studio-web/web-editor.md, "A package built"), with the
    /// `files` of what the build applies.
    Pack { ask: String, files: Vec<(String, Vec<u8>)> },
    /// End the build that runs, which then sends nothing.
    StopPack,
    /// Download this level as that build made it.
    PackedLevel(String),
    /// Make a level of the open disc for the original Xbox
    /// (docs/apps/studio/xbox-export.md, "In the browser"), with the `files`
    /// of what goes in and the package `own` of one that was made here.
    Xbox { ask: String, own: Option<Own>, files: Vec<(String, Vec<u8>)> },
    /// End that, which then sends nothing, and let go of the file it made.
    StopXbox,
    /// Download that file under this name.
    SaveXbox(String),
    /// Let go of the maps built for the package of this name.
    ForgetMade(String, Vec<String>),
    /// Show the picker for a disc of this game, or open the one the site
    /// remembers (docs/apps/studio-web/web-editor.md, "Halo and Halo 3").
    PickOther(others::Game),
    /// Show the picker for a folder with discs and loose maps of Halo in it.
    PickOtherFolder,
    /// Take the disc of this game off.
    ForgetOther(others::Game),
    /// Convert these levels of its disc.
    Convert { game: others::Game, levels: Vec<String> },
    /// End the conversion that runs, which keeps the levels that are done.
    StopConvert,
    /// What the video of a short film has for the page's encoder.
    Film(FilmAsk),
    /// What motion capture has for the camera.
    Body(body_camera::page::Ask),
    /// What Live is asked for.
    Live(LiveAsk),
    /// Open the site's sign-in in a tab of its own.
    SignIn,
    /// Download `bytes` as the file `name`.
    Download { name: String, bytes: Vec<u8> },
    /// Keep a file of the tools' own for the next visit, or drop it when it
    /// is gone (`crate::web::kept`).
    Keep { path: String, bytes: Option<Vec<u8>> },
    /// Most recent state for a clean reload of the tab.
    Workspace(Vec<u8>),
    /// A frame of the reopened workspace made it to the canvas.
    WorkspaceRestored,
    /// Whether reloading would lose edits the workspace cannot keep exactly.
    BeforeLeaving(bool),
    /// Start the open map in the page's own game: `ask` is a `PlayAsk`
    /// (web/src/halo2/studio/model.ts), and `patches` its changes as
    /// [`Request::Save`] has them.
    Play { ask: String, patches: Vec<u8> },
    /// Anything else of that game: `playStop`, `playFocus`, `playSize` and
    /// `playCall`, and what goes with it.
    Game(&'static str, String),
    /// Go to another page of the site.
    Navigate(String),
}

/// Why a map's ranges are not opened: more than [`MAX_HELD_BYTES`].
pub fn too_big(file: &str, held: u64) -> Option<String> {
    (held > MAX_HELD_BYTES).then(|| {
        format!(
            "{file} is too big to open in the browser: its tags take {} MiB, and the most is {} MiB. h2studio opens it.",
            held.div_ceil(1 << 20),
            MAX_HELD_BYTES >> 20
        )
    })
}

/// Why a level's files are not opened in a module of `memory` bytes: more
/// than [`max_level_bytes`].
pub fn level_too_big(file: &str, held: u64, memory: u64) -> Option<String> {
    let most = max_level_bytes(memory);
    (held > most).then(|| {
        format!(
            "The level {file} is too big to read in the browser: it takes {} MiB, and the most is {} MiB. Its tags stay open, and h2studio opens the level.",
            held.div_ceil(1 << 20),
            most >> 20
        )
    })
}

/// Why a file of the visitor's own is not opened in a module of `memory`
/// bytes. A sound is held as it came and as it is worked on, at three times
/// its size and more: 256 MiB takes one of 16 MiB, a minute and a half of
/// stereo.
pub fn file_too_big(name: &str, held: u64, memory: u64) -> Option<String> {
    let most = memory / 16;
    (held > most).then(|| {
        format!(
            "{name} is too big to open in the browser: it is {} MiB, and the most is {} MiB. h2studio opens it.",
            held.div_ceil(1 << 20),
            most >> 20
        )
    })
}

/// Why the buildings of `level` are not taken into a module of `memory`
/// bytes: they are read out of the page's copy, and held twice while the
/// style's other levels are cut.
pub fn cut_too_big(level: &str, held: u64, memory: u64) -> Option<String> {
    let most = memory / 8;
    (held > most).then(|| {
        format!(
            "the buildings of {level} are too much for the browser: they take {} MiB, and the most is {} MiB",
            held.div_ceil(1 << 20),
            most >> 20
        )
    })
}

/// Why the structures of `level` are not taken into a module of `memory`
/// bytes that has `held` bytes of other levels' already: all of them stay in
/// it.
pub fn structures_too_big(level: &str, more: u64, held: u64, memory: u64) -> Option<String> {
    let most = memory / 8;
    (more.saturating_add(held) > most).then(|| {
        format!(
            "the structures of {level} are too much for the browser beside the others: they take {} MiB, and there is room for {} MiB",
            more.div_ceil(1 << 20),
            most.saturating_sub(held) >> 20
        )
    })
}

/// Why the list of a map's tags is not taken into a module of `memory`
/// bytes: what every map holds stays in it.
pub fn list_too_big(held: u64, memory: u64) -> Option<String> {
    let most = memory / 64;
    (held > most).then(|| format!("the list of its tags takes {} MiB, and the most is {} MiB", held.div_ceil(1 << 20), most >> 20))
}

/// The download name for an edited copy of `file`: `zanzibar.map` gives
/// `zanzibar.edited.map`, so it never replaces the source by name alone.
pub fn edited_name(file: &str) -> String {
    let stem = file.strip_suffix(".map").unwrap_or(file);
    format!("{stem}.edited.map")
}

/// Whether the file `name` is a sound's.
fn is_sound(name: &str) -> bool {
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    ["wav", "flac"].iter().any(|s| end.eq_ignore_ascii_case(s))
}

/// Whether the file `name` can have a model or an animation in it.
fn is_mesh(name: &str) -> bool {
    let end = name.rsplit_once('.').map_or("", |(_, end)| end);
    ["glb", "gltf", "obj", "jma"].iter().any(|s| end.eq_ignore_ascii_case(s))
}

/// Whether the file `name` is the archive of a package.
fn is_package(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".h2pkg")
}

/// How a log line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Bad,
}

/// Studio's window in the browser.
pub struct WebStudio {
    /// The pages, and the map they show.
    editor: Editor,
    /// A map asked for while the open one has edits: opened on a second
    /// ask.
    switch_to: Option<String>,
    /// The map made here that is on its way.
    awaits: Option<String>,
    /// The files a document opens: the open map, over what the tools wrote.
    files: Files,
    kept: Kept,
    requests: Vec<Request>,
    map: Option<MapRecord>,
    map_requested: Option<MapRecord>,
    /// What the page said of the game that plays in it, since the last frame.
    #[cfg(not(any(feature = "native", test)))]
    heard: Vec<GameSays>,
    restart: Restart,
}

#[derive(Default)]
struct Restart {
    pending: Option<RestoreSession>,
    opening: bool,
    touched: bool,
    host_ready: bool,
    // Preserve a record with an unavailable map until the person works on.
    blocked: bool,
    newest: Option<RestoreSession>,
    checkpoint: Option<Vec<u8>>,
    sampled_at: Option<timeline::host_clock::Instant>,
    saved_at: Option<timeline::host_clock::Instant>,
    needs_save: bool,
    write_failed: bool,
    /// The level open on the last visit, whose disc is not there: it opens
    /// once that disc is.
    waits: Option<MapRecord>,
}

impl Default for WebStudio {
    fn default() -> Self {
        Self::new()
    }
}

// The host tests use no_editor, which has no preview or backdrop.
#[cfg(not(any(feature = "native", test)))]
impl WebStudio {
    pub(crate) fn backdrop(&self) -> crate::app::pose_background::Backdrop {
        self.editor.backdrop()
    }

    pub(crate) fn preview_light(&mut self) -> &mut crate::app::object_light::PreviewLight {
        self.editor.preview_light()
    }

    pub(crate) fn set_backdrop(&mut self, backdrop: crate::app::pose_background::Backdrop) {
        self.editor.set_backdrop(backdrop);
    }
}

impl WebStudio {
    pub fn new() -> Self {
        let files = Files::new();
        files.install();
        Self {
            editor: Editor::new(), switch_to: None, awaits: None, files, kept: Kept::default(),
            requests: Vec::new(), map: None, map_requested: None, restart: Restart::default(),
            #[cfg(not(any(feature = "native", test)))]
            heard: Vec::new(),
        }
    }

    /// What the page should do, in order; taken once.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Something from the page.
    pub fn incoming(&mut self, event: Incoming) {
        if matches!(&event, Incoming::File { .. } | Incoming::Dropped { .. } | Incoming::LevelMesh { .. }) {
            self.input();
        }
        match event {
            Incoming::Reading(name) => {
                let start = self.editor.start_mut();
                start.reading = Some(name);
                start.can_cancel_read = true;
            }
            Incoming::ReadCancelled => {
                self.read();
                self.map_requested = None;
                self.awaits = None;
                self.editor.level_unread();
                self.input();
                self.restart.pending = None;
                self.restart.opening = false;
                self.say(Tone::Info, "Reading cancelled");
            }
            Incoming::Disc { name, maps, executable, fonts } => self.open_disc(Disc { name, maps, executable, fonts }),
            Incoming::Opened { file, ranges, laid } => self.open_ranges(file, ranges, laid),
            Incoming::Unlaid { file, why } => {
                let why = format!("The geometry you saved for {file} is not shown: {why}. The level opens as the disc has it, and the saved geometry is still kept");
                self.say(Tone::Bad, why);
            }
            Incoming::Scenario { file, files } => self.open_scenario(file, files),
            Incoming::Bytes { id, got } => {
                // Asks are numbered across both: the one that did not ask
                // leaves the answer alone.
                let start = self.editor.start();
                for disc in start.bytes.iter().chain(&start.menu) {
                    disc.landed(id, got.as_deref().map_err(Clone::clone));
                }
            }
            Incoming::Saved { name, bytes } => {
                self.read();
                self.editor.saved(bytes);
                self.say(Tone::Info, format!("Saved {name}: {bytes} bytes. Your browser downloads it"));
            }
            Incoming::Patched { file, got } => {
                self.read();
                self.editor.geometry_patched(&file, got);
            }
            Incoming::Summed { file, got } => self.editor.map_summed(&file, got),
            Incoming::Cutting { level, doing, done, of } => self.editor.building_heard(&level, &doing, done, of),
            Incoming::Cut { level, got } => self.editor.building_cut(&level, got),
            Incoming::StructuresCutting { level, doing, done, of } => self.editor.structures_cutting(&level, doing, done, of),
            Incoming::StructuresCut { level, got } => self.editor.structures_cut(&level, got),
            Incoming::Listing { map, done, of } => self.editor.map_listing(&map, done, of),
            Incoming::Listed { map, got } => self.editor.map_listed(&map, got),
            Incoming::Lists { missing, of, failed, unkept } => self.editor.maps_listed(missing, of, failed, unkept),
            Incoming::ValuesReading { map, done, of } => self.editor.values_reading(map, done, of),
            Incoming::ValuesFound(found) => self.editor.values_found(&found),
            Incoming::ValuesDone(why) => self.editor.values_done(why),
            Incoming::PalettesReading { map, done, of } => self.editor.palettes_reading(map, done, of),
            Incoming::Palettes { got, unkept } => self.editor.palettes_came(got, unkept),
            Incoming::Picture { id, got } => self.editor.disc_picture_came(id, got),
            Incoming::Building { doing, done, of } => self.editor.map_building(doing, done, of),
            Incoming::Built(got) => self.editor.map_built(got),
            Incoming::Packing { doing, done, of } => self.editor.package_building(doing, done, of),
            Incoming::Packed(got) => self.editor.package_built(got),
            Incoming::MakingXbox { doing, done, of } => self.editor.xbox_making(doing, done, of),
            Incoming::MadeXbox(got) => self.editor.xbox_made(got),
            Incoming::Film(what) => self.editor.film_heard(what),
            Incoming::Body(what) => what.tell(),
            Incoming::Live(what) => self.editor.live_heard(what),
            Incoming::StructureExported { name, notes } => {
                self.read();
                for note in notes {
                    self.say(Tone::Info, &note);
                }
                self.say(Tone::Info, format!("Exported {name}. Your browser downloads it"));
            }
            Incoming::LevelMesh { name, bytes } => self.editor.new_map_from_mesh(name, bytes),
            Incoming::File { name, bytes } if name.to_ascii_lowercase().ends_with(".h2shader") => self.editor.open_material(&name, &bytes),
            Incoming::File { name, bytes } if name.to_ascii_lowercase().ends_with(".rules") => self.editor.open_script(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if self.editor.takes_match(&name) => self.editor.match_came(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if self.editor.takes_camera(&name) => self.editor.camera_came(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if Editor::takes_text(&name) => self.editor.text_came(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if Editor::takes_variant(&name) => self.editor.variant_came(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if Editor::takes_playlists(&name) => self.editor.playlists_came(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if is_package(&name) => self.editor.package_came(&name, &bytes),
            Incoming::File { name, bytes } | Incoming::Dropped { name, bytes } if Editor::takes_font(&name, &bytes) => self.editor.font_came(&name, bytes),
            Incoming::File { name, bytes } if is_sound(&name) => self.editor.sound_came(&name, &bytes),
            Incoming::File { name, bytes } if is_mesh(&name) => self.editor.mesh_came(&name, &bytes, true),
            Incoming::Dropped { name, bytes } if is_mesh(&name) => self.editor.mesh_came(&name, &bytes, false),
            Incoming::File { name, bytes } => self.editor.picture_came(name, bytes),
            Incoming::Dropped { name, bytes } if Editor::takes_picture(&name) => self.editor.picture_dropped(&name, &bytes),
            Incoming::Dropped { name, bytes } => self.editor.sound_dropped(&name, &bytes),
            Incoming::Remembered(name) => self.editor.start_mut().remembered = name,
            Incoming::DiscStorage(storage) => self.editor.start_mut().disc_storage = storage,
            Incoming::DiscNote(why) => self.say(Tone::Info, why),
            Incoming::Others(told) => self.editor.start_mut().others.take(told),
            Incoming::Kept { path, bytes } if path == restart::FILE => self.read_workspace(&bytes, false),
            Incoming::Kept { path, bytes } if path == restart::RELOAD => self.read_workspace(&bytes, true),
            Incoming::Kept { path, bytes } => match self.kept.put_back(&self.files, &path, &bytes) {
                Ok(()) => self.editor.files_came_back(),
                Err(why) => self.say(Tone::Bad, format!("{path} did not come back from the last visit: {why}")),
            },
            Incoming::ForgeFile { path, bytes } => match self.kept.take(&self.files, &path, bytes.as_deref()) {
                Ok(true) => self.editor.forge_file_came(&path),
                // Changed here in the meantime, and on its way to the host.
                Ok(false) => {}
                Err(why) => self.say(Tone::Bad, format!("{path} was not taken from the game's Forge: {why}")),
            },
            Incoming::StartupFinished => {
                self.restart.host_ready = true;
                if !self.restart.opening {
                    if let Some(map) = self.restart.pending.as_ref().and_then(|state| state.map.clone()) {
                        let file = map.path.rsplit('/').next().unwrap_or(&map.path);
                        self.say(Tone::Info, format!("Open {} again to go on with {file}", map.disc));
                        self.restart.waits = Some(map);
                        self.leave_workspace_map();
                    } else {
                        self.finish_workspace();
                    }
                }
            }
            Incoming::OpenFailed(why) => {
                self.read();
                self.map_requested = None;
                if self.restart.opening && self.map.is_none() {
                    self.refuse_workspace_map(format!("Workspace: {why}"));
                } else if self.restart.opening {
                    self.say(Tone::Bad, format!("Workspace: {why}"));
                    self.finish_workspace();
                } else {
                    self.say(Tone::Bad, why);
                    self.editor.level_unread();
                }
            }
            #[cfg(not(any(feature = "native", test)))]
            Incoming::Game(says) => self.game_says(says),
            #[cfg(any(feature = "native", test))]
            Incoming::Game(_) => {}
            Incoming::Failed(why) => {
                self.read();
                self.say(Tone::Bad, why);
            }
        }
    }

    /// Nothing is being read any more.
    fn read(&mut self) {
        let start = self.editor.start_mut();
        start.reading = None;
        start.can_cancel_read = false;
    }

    pub fn input(&mut self) {
        self.restart.touched = true;
        self.restart.blocked = false;
        self.restart.sampled_at = None;
        self.editor.cancel_restore_focus();
    }

    pub fn opening_workspace(&self) -> bool {
        self.restart.opening && !self.restart.touched
    }

    fn read_workspace(&mut self, bytes: &[u8], reload: bool) {
        match RestoreSession::decode(bytes) {
            Ok(mut state) => {
                if !reload {
                    state.workspace.open_on_home();
                }
                if !self.restart.touched {
                    self.editor.prepare_workspace(&state.workspace);
                }
                self.restart.pending = Some(state);
            }
            Err(why) => self.say(Tone::Bad, format!("Workspace could not come back: {why}")),
        }
    }

    fn refuse_workspace_map(&mut self, why: String) {
        self.say(Tone::Bad, why);
        self.leave_workspace_map();
    }

    /// Brings the last visit's pages back without its level's.
    fn leave_workspace_map(&mut self) {
        self.restart.blocked = !self.restart.touched;
        if let Some(state) = self.restart.pending.as_mut() {
            state.workspace.drop_map_pages();
        }
        self.finish_workspace();
    }

    fn finish_workspace(&mut self) {
        self.restart.opening = false;
        if let Some(state) = self.restart.pending.take() {
            self.editor.restore_workspace(&state.workspace, !self.restart.touched);
            self.requests.push(Request::WorkspaceRestored);
        }
    }

    /// IndexedDB checkpoints share the tools' own file batch. The host
    /// keeps the newest sample for a clean reload of this tab.
    fn checkpoint_workspace(&mut self, now: timeline::host_clock::Instant) {
        use std::time::Duration;

        let dirty = self.editor.restart_needs_save();
        if dirty != self.restart.needs_save {
            self.restart.needs_save = dirty;
            self.requests.push(Request::BeforeLeaving(dirty));
        }
        if !self.restart.host_ready || self.restart.pending.is_some() || self.restart.blocked {
            return;
        }
        if self.restart.sampled_at.is_none_or(|at| now.duration_since(at) >= Duration::from_millis(200)) {
            self.restart.sampled_at = Some(now);
            let state = RestoreSession { map: self.map.clone(), workspace: self.editor.workspace() };
            if self.restart.newest.as_ref() != Some(&state) {
                match state.encode() {
                    Ok(bytes) => {
                        self.requests.push(Request::Workspace(bytes.clone()));
                        self.restart.checkpoint = Some(bytes);
                        self.restart.write_failed = false;
                    }
                    Err(why) if !self.restart.write_failed => {
                        self.restart.write_failed = true;
                        self.say(Tone::Bad, format!("Workspace was not kept: {why}"));
                    }
                    Err(_) => {}
                }
                self.restart.newest = Some(state);
            }
        }
        if self.restart.saved_at.is_none_or(|at| now.duration_since(at) >= Duration::from_secs(2))
            && let Some(bytes) = self.restart.checkpoint.take()
        {
            self.restart.saved_at = Some(now);
            self.requests.push(Request::Keep { path: restart::FILE.into(), bytes: Some(bytes) });
        }
    }

    /// A disc image or game folder is open: list its maps on Home. The map
    /// open before, if any, stays open until another is picked.
    pub fn open_disc(&mut self, disc: Disc) {
        self.read();
        self.switch_to = None;
        self.say(Tone::Info, format!("Opened {}: {} maps", disc.name, disc.maps.len()));
        let menu = disc.maps.iter().find(|map| map.file().eq_ignore_ascii_case(MENU));
        let menu = menu.map(|map| DiscBytes::new(vec![(MENU.to_owned(), map.bytes, None)], MENU_KEPT));
        let start = self.editor.start_mut();
        start.disc = Some(disc);
        start.menu = menu;
        start.discs += 1;
        // A single map needs no pick.
        let only = match start.disc.as_ref().map(|disc| &disc.maps[..]) {
            Some([map]) => Some(map.path.clone()),
            _ => None,
        };
        if let Some(map) = self.restart.pending.as_ref().and_then(|state| state.map.clone()) {
            if !self.restart.touched && map.matches(start.disc.as_ref().expect("the disc just opened")) {
                self.restart.opening = self.ask_map_with(&map.path, map.saved_geometry);
                if self.restart.opening {
                    return;
                }
                self.restart.blocked = true;
                // The refusal from ask_map_with already names this map.
                if let Some(state) = self.restart.pending.as_mut() {
                    state.workspace.drop_map_pages();
                }
                self.finish_workspace();
            } else if !self.restart.touched {
                self.refuse_workspace_map(format!("Workspace: {} is unavailable on the opened disc", map.path));
            } else {
                self.restart.pending = None;
            }
            return;
        }
        if self.restart.pending.is_some() {
            return;
        }
        self.editor.show_home();
        let disc = self.editor.start().disc.as_ref();
        if let Some(map) = self.restart.waits.take_if(|map| disc.is_some_and(|disc| map.matches(disc)))
            && self.map.is_none()
        {
            self.ask_map_with(&map.path, map.saved_geometry);
        } else if let Some(path) = only {
            self.ask_map(&path);
        }
    }

    /// Open a map's tags from the ranges the disc worker sent, in place of
    /// the map that is open, and ask for its level.
    pub fn open_ranges(&mut self, file: String, sent: Vec<u8>, laid: bool) {
        self.read();
        let loaded = Ranges::decode(&sent).and_then(|mut r| {
            if let Some(why) = too_big(&file, r.held() + r.links.len() as u64) {
                return Err(why);
            }
            let links = (!r.links.is_empty()).then(|| h2_web::tag_lists::MapTags::decode(&r.links)).transpose()?;
            r.links = Vec::new();
            Ok((SentMap::new(r)?, links))
        });
        // The decoded ranges are the copy that is kept.
        drop(sent);
        // Its packages' models are built on the file by its name.
        let made = self.awaits.take().filter(|name| made::path_of(name).ends_with(&format!("/{file}")));
        let start = self.editor.start_mut();
        let was = (start.file.replace(file.clone()), std::mem::replace(&mut start.made, made));
        let loaded = loaded.and_then(|(map, links)| {
            let bytes = self.disc_bytes(vec![(file.clone(), map)]);
            let files = self.files.with_disc(&bytes).map_err(|e| e.to_string())?;
            let level = self.editor.open_tags(&files, &scenario::maps_path(&file), self.restart.opening)?;
            Ok((files, bytes, level, links))
        });
        match loaded {
            Ok((files, bytes, level, links)) => {
                self.editor.start_mut().links = links;
                // What plays is the map that was open.
                #[cfg(not(any(feature = "native", test)))]
                self.editor.game().stop();
                files.install();
                self.files = files;
                self.map = self.map_requested.take();
                self.editor.start_mut().bytes = Some(bytes);
                let with = if laid { ", with the geometry you saved" } else { "" };
                self.say(Tone::Info, format!("Opened {file}: {} tags{with}", self.editor.tags()));
                let start = self.editor.start_mut();
                start.laid = laid;
                if level {
                    self.ask_scenario();
                } else {
                    self.finish_workspace();
                }
            }
            Err(e) => {
                let start = self.editor.start_mut();
                (start.file, start.made) = was;
                self.incoming(Incoming::OpenFailed(format!("{file}: {e}")));
            }
        }
    }

    /// The open map's files, the map first: what was `sent` of each, and
    /// the disc's other maps, of which nothing was. The document reads the
    /// shared caches among them; a sky takes pieces of any.
    fn disc_bytes(&self, sent: Vec<(String, SentMap)>) -> DiscBytes {
        use hostfs::ReadOnly;
        let mut files: Vec<_> = sent.into_iter().map(|(name, map)| (name, map.size(), Some(map))).collect();
        let maps = self.editor.start().disc.iter().flat_map(|disc| &disc.maps);
        for map in maps {
            let name = map.file().to_ascii_lowercase();
            if !files.iter().any(|(n, ..)| n.eq_ignore_ascii_case(&name)) {
                files.push((name, map.bytes, None));
            }
        }
        let executable = self.editor.start().disc.as_ref().map_or(0, |disc| disc.executable);
        if executable > 0 {
            files.push((EXECUTABLE.to_owned(), executable, None));
        }
        let fonts = self.editor.start().disc.iter().flat_map(|disc| &disc.fonts);
        files.extend(fonts.map(|(name, bytes)| (name.clone(), *bytes, None)));
        DiscBytes::new(files, max_kept_bytes(memory()))
    }

    /// Ask the page for the open map's scenario document.
    pub fn ask_scenario(&mut self) {
        let start = self.editor.start();
        if let Some(file) = &start.file
            && start.reading.is_none()
            && self.scenario().is_none()
        {
            let reading = format!("the level {file}");
            self.editor.start_mut().reading = Some(reading);
            self.requests.push(Request::OpenScenario);
        }
    }

    /// Open the scenario document of the open map from the files the disc
    /// worker sent, which take the place of the map's file: the tag
    /// document's bytes are in them too.
    pub fn open_scenario(&mut self, file: String, sent: Vec<u8>) {
        self.read();
        // Another map was opened, or this one closed, while it was read.
        if self.file() != Some(file.as_str()) {
            return;
        }
        if let Some(why) = level_too_big(&file, sent.len() as u64, memory()) {
            self.incoming(Incoming::OpenFailed(why));
            return;
        }
        let decoded = scenario::decode(&sent);
        drop(sent);
        let loaded = decoded.and_then(|parts| {
            let maps = parts
                .into_iter()
                .map(|(name, r)| Ok((name, SentMap::new(r)?)))
                .collect::<Result<Vec<_>, String>>()?;
            let bytes = self.disc_bytes(maps);
            let files = self.files.with_disc(&bytes).map_err(|e| e.to_string())?;
            let level = scenario::open_shape(Arc::clone(files.fs()), &scenario::maps_path(&file))?;
            Ok((files, bytes, level))
        });
        match loaded {
            Ok((files, bytes, (level, details))) => {
                files.install();
                self.files = files;
                self.editor.start_mut().bytes = Some(bytes);
                self.say(Tone::Info, format!("Read the level {file}: {}", level.status()));
                self.editor.open_level(level, details, self.restart.opening);
                self.finish_workspace();
            }
            Err(e) => self.incoming(Incoming::OpenFailed(format!("{file}: its level: {e}"))),
        }
    }

    /// The open map's scenario document, once it is read.
    pub fn scenario(&self) -> Option<&Session> {
        self.editor.scenario()
    }

    /// Whether the level's page is in front.
    pub fn level_in_front(&self) -> bool {
        self.editor.level_in_front()
    }

    /// Bring the open map's level to the front, reading it first if it is
    /// not there: it comes to the front when it is.
    pub fn show_level(&mut self) {
        if self.scenario().is_some() {
            self.editor.show_level();
        } else {
            self.editor.wait_for_level();
            self.ask_scenario();
        }
    }

    /// Bring the disc and its maps to the front.
    pub fn show_home(&mut self) {
        self.editor.show_home();
    }

    /// Ask the page for the map at `path` of the open disc. With edits to
    /// the open map, the first ask warns and the second opens it. Geometry
    /// that was saved of it is laid over it.
    pub fn ask_map(&mut self, path: &str) {
        self.ask_map_with(path, true);
    }

    /// Ask for the open map again, as the disc has it.
    pub fn ask_bare(&mut self) {
        let start = self.editor.start();
        let disc_s = || start.maps().find(|m| Some(m.file()) == start.file.as_deref()).map(|m| m.path.clone());
        let open = start.made.as_deref().map(made::path_of).or_else(disc_s);
        if let Some(path) = open {
            self.ask_map_with(&path, false);
        }
    }

    fn ask_map_with(&mut self, path: &str, saved: bool) -> bool {
        let name = made::name_of(path);
        let called = name.unwrap_or(path);
        if let Some(reading) = self.editor.start().reading.clone() {
            self.say(Tone::Info, format!("{reading} is being read: open {called} after it"));
            return false;
        }
        if let Some(file) = self.file()
            && let Some(why) = left_behind(file, called, self.editor.unsaved())
            && self.switch_to.as_deref() != Some(path)
        {
            self.say(Tone::Bad, why);
            self.switch_to = Some(path.to_owned());
            return false;
        }
        let own = match name.map(|name| self.files.in_written(|| made::own(name, false))).transpose() {
            Ok(own) => own,
            Err(why) => {
                self.say(Tone::Bad, why);
                return false;
            }
        };
        if own.is_some() && self.editor.start().disc.is_none() {
            self.say(Tone::Bad, "Open your Halo 2 disc first: a map you made takes its sounds and shared pictures from it");
            return false;
        }
        let start = self.editor.start();
        self.map_requested = start.disc.as_ref().and_then(|disc| {
            if let Some(name) = name {
                return Some(MapRecord {
                    disc: disc.name.clone(), name: name.into(), path: path.into(), scenario: String::new(),
                    bytes: 0, saved_geometry: saved, own: true,
                });
            }
            start.maps().find(|map| map.path == path).map(|map| MapRecord::from_disc(disc, map, saved))
        });
        self.awaits = name.map(str::to_owned);
        self.switch_to = None;
        // The level before goes first: two do not fit beside each other.
        self.editor.close_level();
        let lay = if saved { self.editor.saved_geometry(path.rsplit(['/', '\\']).next().unwrap_or(path)) } else { None };
        self.requests.push(Request::OpenMap { path: path.to_owned(), lay, own });
        true
    }

    /// The open map's file name.
    pub fn file(&self) -> Option<&str> {
        self.editor.start().file.as_deref()
    }

    #[cfg(test)]
    pub fn editor(&self) -> &Editor {
        &self.editor
    }

    /// The files a document opens, the open map's among them.
    pub fn files(&self) -> &Files {
        &self.files
    }

    /// The open map's files, for what is read of them when it is needed.
    pub fn bytes(&self) -> Option<&DiscBytes> {
        self.editor.start().bytes.as_ref()
    }

    /// The page has the visitor's keys, or something else does.
    pub fn front(&mut self, front: bool) {
        self.editor.front(front);
    }

    /// Tells the visitor what there is to tell of the long jobs.
    pub fn tell(&mut self, reach: &mut crate::app::notices::Reach) -> crate::app::notices::Back {
        self.editor.tell(reach)
    }

    /// The window's title: the level by its name, after `* ` while it has
    /// edits.
    pub fn title(&self) -> String {
        let name = self.file().map(|file| self.editor.name_of(file));
        match name {
            Some(name) if self.editor.level_edited() || self.editor.tags_edited() => crate::brand::title(Some(&format!("* {name}"))),
            name => crate::brand::title(name.as_deref()),
        }
    }

    pub(super) fn say(&mut self, tone: Tone, text: impl AsRef<str>) {
        self.editor.say(tone, text.as_ref());
    }

    fn close(&mut self) {
        self.switch_to = None;
        self.map = None;
        self.map_requested = None;
        #[cfg(not(any(feature = "native", test)))]
        self.editor.game().stop();
        if let Some(file) = self.editor.start_mut().file.take() {
            self.editor.close();
            let start = self.editor.start_mut();
            (start.bytes, start.made, start.links) = (None, None, None);
            self.files = self.files.without_map();
            self.files.install();
            self.say(Tone::Info, format!("Closed {file}"));
            self.editor.show_home();
        }
    }

    /// Save what is edited of the open map, its tags and its level, into the
    /// package saves go to.
    fn save_map(&mut self) {
        if self.editor.can_save() {
            self.editor.save_map();
        } else if let Some(file) = self.file().map(str::to_owned) {
            self.say(Tone::Info, format!("{file} has no edits to save"));
        }
    }

    /// Ask the disc worker to write the copy with the edits in it, which the
    /// browser then downloads: the changes go there, and the map's bytes are
    /// read from the disc there, not here.
    pub fn save(&mut self) {
        let Some(file) = self.file().map(str::to_owned) else { return };
        // What is painted is written beside bytes that may be on their way.
        if self.editor.save_waits() {
            return self.editor.start_mut().ask(Ask::Copy);
        }
        let name = edited_name(&file);
        match self.editor.save(&name) {
            Ok(Some(patches)) => {
                self.say(Tone::Info, format!("Saving {name}"));
                self.editor.start_mut().reading = Some(name.clone());
                self.requests.push(Request::Save { name, patches });
            }
            Ok(None) => self.say(Tone::Info, format!("{file} is as the disc has it: there is nothing to put in a copy")),
            Err(why) => self.say(Tone::Bad, format!("{name} was not saved: {why}")),
        }
    }

    /// One frame of the window: the menu bar, and under it the page in
    /// front.
    pub fn frame(&mut self, ui: &Ui, gpu: &mut Gpu<'_>) {
        kit::begin_frame(ui);
        self.shortcuts(ui);
        #[cfg(not(any(feature = "native", test)))]
        self.play_keys(ui);
        self.menu_bar(ui);
        let area = ui.main_viewport();
        let (pos, size) = (area.work_pos(), area.work_size());
        #[cfg(not(any(feature = "native", test)))]
        let (pos, size) = self.command_strip(ui, pos, size);
        self.editor.frame(ui, gpu, pos, size);
        #[cfg(not(feature = "native"))]
        if let Some(fix) = crate::ui::states::pressed_fix() {
            use crate::app::panel_state::Fix;
            match fix {
                Fix::OpenFolder => self.requests.push(Request::PickFolder),
                _ => self.editor.open_dialog(),
            }
        }
        kit::end_frame(ui);
        self.requests.extend(body_camera::page::asks().into_iter().map(Request::Body));
        // A drag writes its file when it is let go of.
        if !ui.is_mouse_down(MouseButton::Left) {
            let changed = self.kept.changed(&self.files);
            // The draft of a tag is a file too, written at every edit.
            if changed.iter().any(|(path, _)| path.starts_with(PACKAGES)) {
                self.editor.files_changed();
            }
            self.requests.extend(changed.into_iter().map(|(path, bytes)| Request::Keep { path, bytes }));
        }
        self.ask_bytes();
        for ask in self.editor.start_mut().take() {
            match ask {
                Ask::Disc => self.requests.push(Request::PickDisc),
                Ask::Folder => self.requests.push(Request::PickFolder),
                Ask::Files => self.requests.push(Request::PickMap),
                Ask::Last => self.requests.push(Request::ContinueLast),
                Ask::DiscStorage(kind) => self.requests.push(Request::DiscStorage(kind)),
                Ask::DiscIso(path) => self.requests.push(Request::DiscIso(path)),
                Ask::Map(path) => self.ask_map(&path),
                Ask::Bare => self.ask_bare(),
                Ask::Picture => self.requests.push(Request::PickPicture),
                Ask::Script => self.requests.push(Request::PickScript),
                Ask::Sound => self.requests.push(Request::PickSound),
                Ask::Clip => self.requests.push(Request::PickClip),
                Ask::Mesh => self.requests.push(Request::PickMesh),
                Ask::Text(ends) => self.requests.push(Request::PickText(ends)),
                Ask::Package => self.requests.push(Request::PickPackage),
                Ask::Copy => self.save(),
                Ask::Patch { text, changes } => self.requests.push(Request::Patch { text, changes }),
                Ask::Sum => self.requests.push(Request::Sum),
                Ask::Cut(level) => self.requests.push(Request::Cut(level)),
                Ask::StopRead => self.requests.push(Request::StopRead),
                Ask::StopCut => self.requests.push(Request::StopCut),
                Ask::Structures(level) => self.requests.push(Request::Structures(level)),
                Ask::KeptStructures(levels) => self.requests.push(Request::KeptStructures(levels)),
                Ask::StopStructures => self.requests.push(Request::StopStructures),
                Ask::Lists { read } => self.requests.push(Request::Lists { read }),
                Ask::StopLists => self.requests.push(Request::StopLists),
                Ask::Palettes(how) => self.requests.push(Request::Palettes(how)),
                Ask::StopPalettes => self.requests.push(Request::StopPalettes),
                Ask::Pictures(asks) => self.requests.push(Request::Pictures(asks)),
                Ask::Values(asked) => self.requests.push(Request::Values(asked)),
                Ask::StopValues => self.requests.push(Request::StopValues),
                Ask::Build { ask, own, mesh, structures } => self.requests.push(Request::Build { ask, own, mesh, structures }),
                Ask::StopBuild => self.requests.push(Request::StopBuild),
                Ask::Pack { ask, files } => self.requests.push(Request::Pack { ask, files }),
                Ask::StopPack => self.requests.push(Request::StopPack),
                Ask::PackedLevel(map) => self.requests.push(Request::PackedLevel(map)),
                Ask::Xbox { ask, own, files } => self.requests.push(Request::Xbox { ask, own, files }),
                Ask::StopXbox => self.requests.push(Request::StopXbox),
                Ask::SaveXbox(name) => self.requests.push(Request::SaveXbox(name)),
                Ask::ForgetMade(name, kept) => self.requests.push(Request::ForgetMade(name, kept)),
                Ask::OtherDisc(game) => self.requests.push(Request::PickOther(game)),
                Ask::OtherFolder => self.requests.push(Request::PickOtherFolder),
                Ask::ForgetOther(game) => self.requests.push(Request::ForgetOther(game)),
                Ask::Convert { game, levels } => self.requests.push(Request::Convert { game, levels }),
                Ask::StopConvert => self.requests.push(Request::StopConvert),
                Ask::Film(ask) => self.requests.push(Request::Film(ask)),
                Ask::Live(ask) => self.requests.push(Request::Live(ask)),
                Ask::SignIn => self.requests.push(Request::SignIn),
                Ask::Download { name, bytes } => self.requests.push(Request::Download { name, bytes }),
            }
        }
        #[cfg(not(any(feature = "native", test)))]
        self.play_asks(ui);
        self.checkpoint_workspace(timeline::host_clock::Instant::now());
    }

    /// Ask the page for the parts of the disc the pages found missing.
    pub fn ask_bytes(&mut self) {
        let start = self.editor.start();
        let of = |disc: &Option<DiscBytes>| disc.as_ref().map(DiscBytes::take_asks).unwrap_or_default();
        let (names, asks) = (of(&start.menu), of(&start.bytes));
        self.requests.extend(names.into_iter().map(Request::ReadNames));
        self.requests.extend(asks.into_iter().map(Request::ReadBytes));
    }

    /// The keys of the menu bar. The rest are the pages'.
    fn shortcuts(&mut self, ui: &Ui) {
        use crate::app::shortcuts::{self, Command, Context};
        use crate::ui::interact;
        let typing = interact::text_active(ui);
        for chord in interact::pressed(ui) {
            let Some(command) = shortcuts::resolve(interact::context(), chord) else { continue };
            if typing && !chord.cmd { continue }
            if shortcuts::resolve(Context::Global, chord) != Some(command) { continue }
            match command {
                Command::OpenSource => self.editor.open_dialog(),
                Command::Row("new-map") => self.editor.new_map(),
                Command::Row("maps") if !self.editor.script_in_front() => self.requests.push(Request::PickFolder),
                Command::Save => self.save_in_front(),
                Command::Undo if !typing => self.editor.undo(),
                Command::Redo if !typing => self.editor.redo(),
                _ => {}
            }
        }
    }

    fn save_command(&self) -> (&'static str, Option<&'static str>) {
        let editor = &self.editor;
        if editor.material_in_front() { ("Save the material", None) }
        else if editor.script_in_front() { ("Save the script", None) }
        else if editor.sound_in_front() { ("Save the sound", None) }
        else if editor.picture_in_front() { ("Save the picture", None) }
        else if editor.screen_in_front() { ("Keep the UI screens", None) }
        else if let Some(words) = editor.setup_in_front() { (words, None) }
        else if editor.forge_in_front() { ("Save the Forge variant", None) }
        else if editor.playlists_in_front() { ("Save the playlists", None) }
        else if editor.controls_in_front() {
            ("Save cursors and buttons", (!editor.controls_dirty()).then_some("No cursor or button sets have changed"))
        }
        else if editor.film_in_front() { ("Save the short film", editor.film_save_off()) }
        else if editor.mocap_in_front() { ("Put it in the game", editor.mocap_save_off()) }
        else if editor.font_in_front() { ("Download the font", None) }
        else if editor.pose_in_front() { ("Keep the pose…", None) }
        else if editor.strings_in_front() {
            ("Save the strings", (!editor.strings_can_save()).then_some("The displayed language has no unsaved strings"))
        }
        else { (SAVE_MAP, self.save_map_off()) }
    }

    fn save_map_off(&self) -> Option<&'static str> {
        if self.file().is_none() {
            Some("Open a map first")
        } else {
            (!self.editor.can_save()).then_some("The map has no change to save")
        }
    }

    fn save_in_front(&mut self) {
        let handled = self.editor.save_material() || self.editor.save_script() || self.editor.save_sound()
            || self.editor.save_picture() || self.editor.save_screen() || self.editor.save_setup()
            || self.editor.save_forge() || self.editor.save_playlists() || self.editor.save_controls() || self.editor.save_font()
            || self.editor.save_film() || self.editor.save_mocap()
            || self.editor.save_pose() || self.editor.save_strings();
        if !handled {
            self.save_map();
        }
    }

    #[cfg(not(any(feature = "native", test)))]
    fn command_strip(&mut self, ui: &Ui, pos: [f32; 2], size: [f32; 2]) -> ([f32; 2], [f32; 2]) {
        use crate::ui::kit::layout::{Area, Dock, Edge, Len};
        use crate::ui::kit::{bar, button::Tool, tokens};
        let mut dock = Dock::new(ui, Area::new(pos, size));
        let strip = dock.cut(Edge::Top, Len::Is(tokens::size::toolbar()));
        let pages = dock.rest();
        crate::ui::shell::row(ui, "##browser-command-strip", strip, || {
            let width = strip.width();
            bar::top(ui, bar::Top::Tools, width);
            bar::tools(ui, "browser-command-strip-more", width, 0.0, |end, _| {
                if end != bar::End::Left {
                    return;
                }
                if Tool::new("web-new", Icon::New, "New", "Choose what to make").key(Bound::Shell(Shortcut::Row("new-map"))).show(ui) {
                    self.editor.new_map();
                }
                bar::next(ui);
                if Tool::new("web-open", Icon::Open, "Open", "Choose a level, tag or package").key(Bound::Shell(Shortcut::OpenSource)).show(ui) {
                    self.editor.open_dialog();
                }
                bar::next(ui);
                let off = self.save_command().1;
                if Tool::new("web-save", Icon::Save, "Save", "Saves the document in front").key(Bound::Shell(Shortcut::Save)).off(off).show(ui) {
                    self.save_in_front();
                }
                bar::gap(ui);
                let undo = (!self.editor.can_undo()).then_some("Nothing to undo");
                if Tool::new("web-undo", Icon::Undo, "Undo", "Undoes the last edit").key(Bound::Shell(Shortcut::Undo)).off(undo).show(ui) {
                    self.editor.undo();
                }
                bar::next(ui);
                let redo = (!self.editor.can_redo()).then_some("Nothing to redo");
                if Tool::new("web-redo", Icon::Redo, "Redo", "Repeats the last undone edit").key(Bound::Shell(Shortcut::Redo)).off(redo).show(ui) {
                    self.editor.redo();
                }
                bar::gap(ui);
                self.play_tools(ui);
            });
        });
        (pages.corners().0, pages.size())
    }

    fn menu_bar(&mut self, ui: &Ui) {
        let heads = ["&File", "&Edit", "&View", "&Level", "&Tag", "&Game", "&Animate", "T&ools", "&Window", "&Help"];
        if !menu::heads_fit(ui, ui.main_viewport().work_size()[0], &heads) {
            menu::viewport_bar(ui, "web-compact-menu", &["&File", "&Edit", "&More", "&Help"], |ui, head| match head {
                0 => self.file_menu(ui),
                1 => self.edit_menu(ui),
                2 => {
                    for (n, label) in heads.iter().enumerate().take(9).skip(2) {
                        let label = label.replace('&', "");
                        menu::sub(ui, &label, &label, "", None, || self.menu_heading(ui, n));
                    }
                }
                3 => self.help_menu(ui),
                _ => {}
            });
            return;
        }
        menu::viewport_bar(ui, "web-menu", &heads, |ui, head| self.menu_heading(ui, head));
    }

    fn menu_heading(&mut self, ui: &Ui, head: usize) {
        match head {
            0 => self.file_menu(ui),
            1 => self.edit_menu(ui),
            2 => self.view_menu(ui),
            3 => self.level_menu(ui),
            4 => self.tag_menu(ui),
            5 => self.game_menu(ui),
            6 => self.animate_menu(ui),
            7 => self.tools_menu(ui),
            8 => self.editor.window_menu(ui),
            9 => self.help_menu(ui),
            _ => {}
        }
    }

    fn view_menu(&mut self, ui: &Ui) {
        menu::sub_with_icon(ui, "theme", "Theme", "Choose the colours of ick", None, Some(Icon::Colour), || {
            for theme in Theme::ALL {
                let (id, name, tip) = theme.command();
                if MenuRow::new(id, name).does(tip).radio(theme::choice() == theme).show(ui)
                    && let Err(why) = theme::choose(theme)
                {
                    self.say(Tone::Bad, format!("The theme was not kept: {why}"));
                }
            }
        });
    }

    fn file_menu(&mut self, ui: &Ui) {
        let no_map = self.file().is_none().then_some("Open a map first");
        if MenuRow::new("studio-new", "New...").icon(Icon::New).key(Bound::Shell(Shortcut::Row("new-map"))).show(ui) {
            self.editor.new_map();
        }
        menu::sub(ui, "file-new", "New document", "Makes a material or a level from a mesh", None, || {
            if menu_item(ui, "New level from mesh...", None, false, self.editor.new_map_from_mesh_off()) {
                self.requests.push(Request::PickLevelMesh);
            }
            if MenuRow::new("New material", "New material").icon(Icon::Material).show(ui) {
                self.editor.new_material();
            }
            #[cfg(all(feature = "web", any(feature = "native", not(test))))]
            {
                use crate::ui::picture_actions::{BROWSER_OFF, NEW, NEW_DOES};
                MenuRow::new("web-new-picture-references", NEW)
                    .icon(Icon::Star).does(NEW_DOES).off(Some(BROWSER_OFF)).show(ui);
            }
        });
        if MenuRow::new("studio-open", "Open...").icon(Icon::Open).key(Bound::Shell(Shortcut::OpenSource)).show(ui) {
            self.editor.open_dialog();
        }
        menu::sub(ui, "file-open", "Open from this device", "Choose the kind of file to open", None, || {
            if MenuRow::new("Open game folder...", "Open game folder...").icon(Icon::FolderOpen).key(Bound::Shell(Shortcut::Row("maps"))).show(ui) {
                self.requests.push(Request::PickFolder);
            }
            if MenuRow::new("Open map files...", "Open map files...").icon(Icon::Level).show(ui) {
                self.requests.push(Request::PickMap);
            }
            if MenuRow::new("Open a package...", "Open a package...").icon(Icon::Package).show(ui) {
                self.requests.push(Request::PickPackage);
            }
            if MenuRow::new("Open material...", "Open material...").show(ui) {
                self.requests.push(Request::PickMaterial);
            }
            if MenuRow::new("Open game type script...", "Open game type script...").show(ui) {
                self.requests.push(Request::PickScript);
            }
            if MenuRow::new("Open a sound...", "Open a sound...").show(ui) {
                self.editor.pick_sound();
            }
        });
        if let Some(name) = self.editor.start().remembered.clone()
            && menu_item(ui, &format!("Continue with {name}"), None, false, None)
        {
            self.requests.push(Request::ContinueLast);
        }
        menu::rule(ui);
        let (words, off) = match self.scenario() {
            Some(_) => ("Show the level", None),
            None => ("Open the level", no_map.or_else(|| self.editor.start().reading.as_ref().map(|_| "Something is being read"))),
        };
        if MenuRow::new(words, words).off(off).show(ui) {
            self.show_level();
        }
        let (save, off) = self.save_command();
        if MenuRow::new("web-save-front", save).icon(Icon::Save).key(Bound::Shell(Shortcut::Save)).off(off).show(ui) {
            self.save_in_front();
        }
        if save != SAVE_MAP && self.file().is_some()
            && MenuRow::new("web-save-level", SAVE_MAP).icon(Icon::Save).off(self.save_map_off()).show(ui)
        {
            self.save_map();
        }
        if menu_item(ui, "Bring back the replaced map", None, false, self.editor.bring_back_off()) {
            self.editor.bring_back();
        }
        menu::sub(ui, "file-export", "Export", "Downloads a file", None, || {
            if self.editor.sound_in_front() && menu_item(ui, "Download the sound", None, false, None) {
                self.editor.download_sound();
            }
            if menu_item(ui, "Save patched copy", None, false, no_map) && !self.editor.offer_level_copy() {
                self.save();
            }
            let structure_off = no_map.or_else(|| self.editor.structure_export_off())
                .or_else(|| self.editor.start().reading.as_ref().map(|_| "A read is in progress"));
            if menu_item(ui, "Export structure as GLB...", None, false, structure_off)
                && let Some(file) = self.file().map(str::to_owned)
            {
                let (lay, from_disc) = self.editor.structure_export(&file);
                self.requests.push(Request::ExportStructure { file, lay, from_disc });
            }
            if menu_item(ui, "Export map for the original Xbox (2004)...", None, false, self.editor.xbox_off()) {
                self.editor.export_xbox();
            }
        });
        menu::rule(ui);
        if menu_item(ui, "Close map", None, false, no_map) {
            self.close();
        }
        if MenuRow::new("Back to h2r", "Back to h2r").show(ui) {
            self.requests.push(Request::Navigate("../".to_owned()));
        }
    }

    fn edit_menu(&mut self, ui: &Ui) {
        if self.editor.controls_in_front() {
            let unchanged = (!self.editor.controls_dirty()).then_some("No cursor or button sets have changed");
            if menu_item(ui, "Revert cursors and buttons", None, false, unchanged) {
                self.editor.discard_controls();
            }
            menu::rule(ui);
        }
        let no_undo = (!self.editor.can_undo()).then_some("Nothing to undo");
        if MenuRow::new(&format!("{} Undo", icon::UNDO), "Undo").icon(Icon::Undo).key(Bound::Shell(Shortcut::Undo)).off(no_undo).show(ui) {
            self.editor.undo();
        }
        let no_redo = (!self.editor.can_redo()).then_some("Nothing to redo");
        if MenuRow::new(&format!("{} Redo", icon::REDO), "Redo").icon(Icon::Redo).key(Bound::Shell(Shortcut::Redo)).off(no_redo).show(ui) {
            self.editor.redo();
        }
        #[cfg(not(any(feature = "native", test)))]
        {
            use crate::app::shortcuts::Command;
            menu::rule(ui);
            for (command, label, tip) in [
                (Command::Cut, "Cut", "Cut from the focused panel"),
                (Command::Copy, "Copy", "Copy from the focused panel"),
                (Command::Paste, "Paste", "Paste into the focused panel"),
            ] {
                if MenuRow::new(label, label).key(Bound::Shell(command)).does(tip).show(ui) {
                    self.editor.edit_clipboard(ui, command);
                }
            }
        }
    }

    fn game_menu(&mut self, ui: &Ui) {
        if menu_item(ui, "HUD", None, false, self.editor.screens_off()) {
            self.editor.show_hud();
        }
        if MenuRow::new("Game types", "Game types").show(ui) {
            self.editor.show_game_types();
        }
        if MenuRow::new("Game type script", "Game type script").show(ui) {
            self.editor.show_script();
        }
        if MenuRow::new("Skulls", "Skulls").show(ui) {
            self.editor.show_skulls();
        }
        if MenuRow::new("Campaigns", "Campaigns").show(ui) {
            self.editor.show_campaigns();
        }
        if MenuRow::new("Playlists", "Playlists").show(ui) {
            self.editor.show_playlists();
        }
        if menu_item(ui, "Menus and HUD", None, false, self.editor.screens_off()) {
            self.editor.show_screens();
        }
        menu::rule(ui);
        #[cfg(not(any(feature = "native", test)))]
        menu::sub_with_icon(ui, "game-play", "Play", "Play the open level in this page", None, Some(Icon::Play), || self.play_rows(ui));
    }

    fn tag_menu(&mut self, ui: &Ui) {
        if MenuRow::new("Strings", "Strings").show(ui) {
            self.editor.show_strings();
        }
        if MenuRow::new("Fonts", "Fonts").show(ui) {
            self.editor.show_fonts();
        }
        if MenuRow::new("Cursors and buttons", "Cursors and buttons").icon(Icon::Controller).show(ui) {
            self.editor.show_controls();
        }
        let no_tag = (!self.editor.has_colour_tag()).then_some("Open a tag first");
        if menu_item(ui, "Change tag colours together...", None, false, no_tag) {
            self.editor.change_colours(false);
        }
    }

    fn level_menu(&mut self, ui: &Ui) {
        if MenuRow::new("Skybox", "Skybox").show(ui) {
            self.editor.show_skybox();
        }
        let no_level = self.scenario().is_none().then_some("Open the level first");
        if menu_item(ui, "Change level colours together...", None, false, no_level) {
            self.editor.change_colours(true);
        }
        if menu_item(ui, "Block-out", None, self.editor.blocking_out(), no_level) {
            self.editor.switch_blockout();
        }
        if menu_item(ui, "Forge", None, self.editor.forging(), self.editor.forge_off()) {
            self.editor.switch_forge();
        }
        if menu_item(ui, "Scripts", None, false, no_level) {
            self.editor.show_scripts();
        }
    }

    fn animate_menu(&mut self, ui: &Ui) {
        if menu_item(ui, "New motion capture", None, false, None) {
            self.editor.new_mocap();
        }
        if menu_item(ui, "New short film", None, false, None) {
            self.editor.new_film();
        }
        let no_level = self.scenario().is_none().then_some("Open the level first");
        if menu_item(ui, "Cinematics", None, false, no_level) {
            self.editor.show_cinematics();
        }
        if menu_item(ui, "New camera track...", None, false, no_level) {
            self.editor.new_camera_track();
        }
        if menu_item(ui, "Pose a character", None, false, no_level) {
            self.editor.show_pose();
        }
    }

    fn tools_menu(&mut self, ui: &Ui) {
        if MenuRow::new("Changes", "Open package").icon(Icon::Package).show(ui) {
            self.editor.show_changes();
        }
        if MenuRow::new("Live account", "Live account").icon(Icon::Players)
            .does("Opens this site's sign-in in a new tab. Ick here uses the account it has").show(ui)
        {
            self.editor.live_account();
        }
        gated_item(ui, "Console", "Console");
        menu::rule(ui);
        if MenuRow::new("Settings", "Settings").show(ui) {
            self.editor.show_settings();
        }
    }

    fn help_menu(&mut self, ui: &Ui) {
        if MenuRow::new("web-guide", "Guide").key(Bound::Shell(Shortcut::Row("guide"))).show(ui) {
            self.editor.show_guide();
        }
        if MenuRow::new("Keyboard shortcuts", "Keyboard shortcuts").show(ui) {
            self.editor.show_keys();
        }
        if MenuRow::new("What is not in the browser", "What is not in the browser").icon(Icon::Info).show(ui) {
            self.editor.show_missing();
        }
    }
}

/// What the open map has that is saved nowhere.
#[derive(Default, Clone, Copy)]
pub struct Unsaved {
    /// Of the level, what no package holds.
    pub placed: bool,
    /// Tags of its own that no package makes yet.
    pub made: bool,
    pub shapes: bool,
    pub clips: bool,
    /// The mouths of its lines, and their words.
    pub mouths: bool,
    /// Its cinematics.
    pub cinematics: bool,
    /// What Firefight or Siege has of it.
    pub setup: bool,
    pub tags: bool,
}

/// What is not saved of the open map `file` when the map `path` takes its
/// place, or nothing. The tags' edits are kept as a draft; the rest goes.
pub fn left_behind(file: &str, path: &str, unsaved: Unsaved) -> Option<String> {
    let lost = [(unsaved.placed, "what you placed"), (unsaved.made, "the tags you made"), (unsaved.shapes, "the shapes you changed"), (unsaved.clips, "the clips you changed"), (unsaved.mouths, "the mouths you drew"), (unsaved.cinematics, "the cinematics you changed"), (unsaved.setup, "the Firefight or Siege setup you changed")];
    let lost: Vec<&str> = lost.into_iter().filter(|(is, _)| *is).map(|(_, what)| what).collect();
    let mut said = Vec::new();
    if !lost.is_empty() {
        said.push(format!("not saved, and lost: {}", lost.join(", ")));
    }
    if unsaved.tags {
        said.push("changes to its tags are not saved, and are offered when it opens again".to_owned());
    }
    if said.is_empty() {
        return None;
    }
    Some(format!("{file}: {}. Save from the File menu, or open {path} again to go on", said.join("; ")))
}

/// A menu command with its existing item ID and optional shortcut.
fn menu_item(ui: &Ui, words: &str, key: Option<&'static str>, checked: bool, off: Option<&str>) -> bool {
    let bound = if key == Some("Ctrl+S") { Bound::Shell(Shortcut::Save) } else { key.map_or(Bound::None, Bound::Own) };
    MenuRow::new(words, words).key(bound).mark(checked).off(off).show(ui)
}

/// A menu item for a part the browser leaves out: greyed, with why.
fn gated_item(ui: &Ui, label: &str, name: &str) {
    let why = match gated::find(name) {
        Some(g) => format!("Not in the browser: {}", g.why),
        None => "Not in the browser".to_owned(),
    };
    menu_item(ui, label, None, false, Some(&why));
}
