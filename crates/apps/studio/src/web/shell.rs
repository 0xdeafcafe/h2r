//! The web build's window (docs/apps/studio-web/web-editor.md, "The window"): the
//! menu bar, the dockspace and its panels, over the maps of a disc image or
//! game folder the page's disc worker reads. Nothing here touches the
//! browser: the page hands the disc's maps and a map's document ranges in
//! as [`Incoming`] and takes [`Request`]s out, so the same code builds and
//! tests on the host.
//!
//! The document and its methods are `h2_web`'s (`WebDoc`, `api`), the
//! subset of Studio's tag document the browser has; the panels call the
//! agent API's functions by their Studio names (`tag.data`, `tag.set`,
//! `tag.elements`, `doc.undo`).

use std::collections::HashMap;
use std::sync::Arc;

use dear_imgui_rs::{
    DockLayout, DockLayoutApply, DockNodeFlags, DockSplit, Id, Key, ListClipper, StyleColor, TableColumnFlags,
    TableFlags, Ui, WindowKey,
};
use h2_web::api;
use h2_web::doc::{Access, WebDoc};
use h2_web::ranges::{self, Ranges, SentMap};
use h2_web::scenario::{self, Session};
use map::TagId;
use serde_json::Value;

use super::files::Files;
use super::gated::{self, GATED};
use super::level::{Gpu, Level, Screens};
use super::tree::{self, Folder, TagTree};
use crate::theme::{self, icon};

/// One step of the element path: a toolbar verb, as the native window's
/// `ui::controls::ghost` draws it (that module is the native build's).
fn crumb(ui: &Ui, text: &str, id: &str) -> bool {
    theme::button(ui, &format!("{text}###{id}"), theme::ButtonKind::Ghost)
}

/// The chevron between two steps, as `ui::controls::crumb_separator`.
fn crumb_separator(ui: &Ui) {
    ui.same_line_with_spacing(0.0, 4.0);
    let [x, y] = ui.cursor_screen_pos();
    ui.dummy([5.0, theme::control_h()]);
    theme::chevron_on(&theme::paint(), [x + 2.5, y + theme::control_h() * 0.5], theme::Chevron::Right, 5.0, theme::FAINT);
    ui.same_line_with_spacing(0.0, 4.0);
}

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
/// level (docs/apps/studio-web/studio-crates.md, "Memory").
pub fn max_level_bytes(memory: u64) -> u64 {
    memory.saturating_sub(RESERVED) / 6
}

/// The module's memory, which `scripts/studio-web.sh` sets and which does
/// not grow. A native test has no such limit.
pub fn memory() -> u64 {
    #[cfg(target_arch = "wasm32")]
    return std::arch::wasm32::memory_size::<0>() as u64 * 65536;
    #[cfg(not(target_arch = "wasm32"))]
    return u64::MAX;
}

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
}

/// What the page hands the shell.
#[derive(Debug)]
pub enum Incoming {
    /// Something is being read: its name.
    Reading(String),
    /// A disc image or game folder is open: its name and its maps.
    Disc { name: String, maps: Vec<DiscMap> },
    /// A map's document, as the byte ranges the disc worker's load read
    /// (`h2_web::ranges::Ranges::encode`): its file name and the buffer.
    Opened { file: String, ranges: Vec<u8> },
    /// The open map's scenario document, as the parts of its files the disc
    /// worker's read of it touched (`h2_web::scenario::encode`).
    Scenario { file: String, files: Vec<u8> },
    /// The disc worker wrote the patched map and the browser downloads it.
    Saved { name: String, bytes: u64 },
    /// The disc or folder the site remembers (`web/src/halo2/remember.ts`),
    /// which File > Continue opens, or none.
    Remembered(Option<String>),
    /// Something could not be read or written.
    Failed(String),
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
    /// Open the map at this [`DiscMap::path`] of the open disc.
    OpenMap(String),
    /// Read the scenario document of the map opened last.
    OpenScenario,
    /// Write the open map with these changes (a level's,
    /// `h2_web::scenario::save_carried`, or the tag document's alone,
    /// `h2_web::ranges::encode_patches`) from the disc and download it as
    /// `name`.
    Save { name: String, patches: Vec<u8> },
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

/// The download name for an edited copy of `file`: `zanzibar.map` gives
/// `zanzibar.edited.map`, so it never replaces the source by name alone.
pub fn edited_name(file: &str) -> String {
    let stem = file.strip_suffix(".map").unwrap_or(file);
    format!("{stem}.edited.map")
}

/// How a log line reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Info,
    Good,
    Bad,
}

/// One map open in the window. Its bytes stay on the disc: its file
/// (`WebStudio::files`) holds what its load read, and the save is written
/// by the disc worker.
struct Opened {
    doc: WebDoc,
    file: String,
    tree: TagTree,
    /// The level itself, once asked for. It is read from the disc's bytes,
    /// so tag edits do not show in it.
    level: Option<Level>,
}

/// The open disc image or game folder.
struct Disc {
    name: String,
    maps: Vec<DiscMap>,
}

/// Which panels are shown.
struct Shown {
    maps: bool,
    tags: bool,
    fields: bool,
    viewport: bool,
    log: bool,
    gated: bool,
}

/// The panels' stable identities (the native editor's `ui::layout` keys).
#[derive(Clone)]
struct Keys {
    maps: WindowKey,
    tags: WindowKey,
    fields: WindowKey,
    viewport: WindowKey,
    log: WindowKey,
    gated: WindowKey,
}

fn key(id: &str, icon: &str, title: &str) -> WindowKey {
    WindowKey::new(id, format!("{icon} {title}")).expect("a valid window key")
}

impl Keys {
    fn new() -> Self {
        Self {
            maps: key("web-maps", icon::DISC, "Maps"),
            tags: key("web-tags", icon::TREE, "Tags"),
            fields: key("web-fields", icon::SLIDERS, "Tag data"),
            viewport: key("web-viewport", icon::EYE, "Viewport"),
            log: key("web-log", icon::LOG, "Log"),
            gated: key("web-gated", icon::INFO, "Not in the browser"),
        }
    }

    /// The default layout: the disc's maps over the tag tree on the left,
    /// the fields in the centre in front of the viewport, what is left out
    /// on the right, the log along the bottom. In a node the last tab
    /// listed is in front.
    fn layout(&self) -> DockLayout {
        let centre = DockLayout::tabs([&self.viewport, &self.fields]);
        let middle = DockLayout::split(DockSplit::Right, 0.27, DockLayout::tabs([&self.gated]), centre);
        let left = DockLayout::split(DockSplit::Up, 0.32, DockLayout::tabs([&self.maps]), DockLayout::tabs([&self.tags]));
        DockLayout::split(
            DockSplit::Down,
            0.18,
            DockLayout::tabs([&self.log]),
            DockLayout::split(DockSplit::Left, 0.26, left, middle),
        )
    }
}

/// An edit the field rows ask for, applied after they are drawn.
enum FieldAction {
    /// `tag.set` at `path`.
    Set { path: String, value: Value },
    /// Show the element at `path` (empty: the tag's root).
    Open(String),
}

/// Studio's window in the browser.
pub struct WebStudio {
    keys: Keys,
    layout: DockLayout,
    apply: DockLayoutApply,
    /// The dockspace, once it was drawn.
    dock: Option<Id>,
    shown: Shown,
    /// The level's screens, and whether they are in front of the panels.
    screens: Screens,
    level_front: bool,
    disc: Option<Disc>,
    /// The disc or folder the site remembers, for File > Continue.
    remembered: Option<String>,
    /// A map asked for while the open one has edits: opened on a second
    /// ask.
    switch_to: Option<String>,
    /// The files a document opens: the open map, over what the tools wrote.
    files: Files,
    open: Option<Opened>,
    /// The tag the Tag data panel shows, and the element in it.
    selected: Option<TagId>,
    element: String,
    /// The Tag data panel's rows (`tag.data`), until something changes.
    rows: Option<Result<Vec<Value>, String>>,
    /// Text being typed into a field, by its path.
    edits: HashMap<String, String>,
    show_unnamed: bool,
    filter: String,
    /// The filter the hits were found for, and the hits.
    hits: Option<(String, Vec<usize>)>,
    log: Vec<(Tone, String)>,
    log_moved: bool,
    reading: Option<String>,
    requests: Vec<Request>,
}

impl Default for WebStudio {
    fn default() -> Self {
        Self::new()
    }
}

impl WebStudio {
    pub fn new() -> Self {
        let keys = Keys::new();
        let layout = keys.layout();
        let mut s = Self {
            keys,
            layout,
            apply: DockLayoutApply::IfMissing,
            dock: None,
            screens: Screens::new(),
            level_front: false,
            shown: Shown { maps: true, tags: true, fields: true, viewport: true, log: true, gated: true },
            disc: None,
            remembered: None,
            switch_to: None,
            files: Files::new(),
            open: None,
            selected: None,
            element: String::new(),
            rows: None,
            edits: HashMap::new(),
            show_unnamed: false,
            filter: String::new(),
            hits: None,
            log: Vec::new(),
            log_moved: false,
            reading: None,
            requests: Vec::new(),
        };
        s.say(
            Tone::Info,
            "ick in the browser. File > Open disc image or Open game folder, or drop one on the window. \
             The disc stays on your machine: it is read where it is, a few kilobytes at a time, and nothing is uploaded.",
        );
        s
    }

    /// What the page should do, in order; taken once.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Something from the page.
    pub fn incoming(&mut self, event: Incoming) {
        match event {
            Incoming::Reading(name) => {
                self.say(Tone::Info, format!("Reading {name}..."));
                self.reading = Some(name);
            }
            Incoming::Disc { name, maps } => self.open_disc(name, maps),
            Incoming::Opened { file, ranges } => self.open_ranges(file, ranges),
            Incoming::Scenario { file, files } => self.open_scenario(file, files),
            Incoming::Saved { name, bytes } => {
                self.reading = None;
                if let Some(level) = self.level_mut() {
                    level.saved(bytes);
                }
                self.say(Tone::Good, format!("Saved {name}: {bytes} bytes. Your browser downloads it."));
            }
            Incoming::Remembered(name) => self.remembered = name,
            Incoming::Failed(why) => {
                self.reading = None;
                self.say(Tone::Bad, why);
            }
        }
    }

    /// A disc image or game folder is open: list its maps. The map open
    /// before, if any, stays open until another is picked.
    pub fn open_disc(&mut self, name: String, maps: Vec<DiscMap>) {
        self.reading = None;
        self.say(Tone::Good, format!("Opened {name}: {} maps. Pick one in the Maps panel.", maps.len()));
        self.shown.maps = true;
        self.switch_to = None;
        self.disc = Some(Disc { name, maps });
    }

    /// Open a map from the ranges the disc worker sent, in place of the
    /// one open: they become the map's file, and the document opens that.
    pub fn open_ranges(&mut self, file: String, sent: Vec<u8>) {
        self.reading = None;
        let loaded = Ranges::decode(&sent).and_then(|r| match too_big(&file, r.held()) {
            Some(why) => Err(why),
            None => SentMap::new(r),
        });
        // The decoded ranges are the copy that is kept.
        drop(sent);
        let loaded = loaded.and_then(|map| {
            let (files, path) = self.files.with_map(&file, map).map_err(|e| e.to_string())?;
            let doc = scenario::load_tags(files.fs(), &path, tags::registry::Registry::builtin())?;
            Ok((files, doc))
        });
        match loaded {
            Ok((files, doc)) => {
                files.install();
                self.files = files;
                let tree = TagTree::build(doc.tags());
                self.say(
                    Tone::Good,
                    format!("Opened {file}: {} ({}), {} tags.", doc.name, doc.scenario_path, doc.tags().len()),
                );
                self.open = Some(Opened { doc, file, tree, level: None });
                self.select(None);
                self.hits = None;
            }
            Err(e) => self.say(Tone::Bad, format!("{file}: {e}")),
        }
    }

    /// Ask the page for the open map's scenario document.
    pub fn ask_scenario(&mut self) {
        if self.open.as_ref().is_some_and(|o| o.level.is_none()) && self.reading.is_none() {
            self.requests.push(Request::OpenScenario);
        }
    }

    /// Open the scenario document of the open map from the files the disc
    /// worker sent, which take the place of the map's file: the tag
    /// document's bytes are in them too.
    pub fn open_scenario(&mut self, file: String, sent: Vec<u8>) {
        self.reading = None;
        // Another map was opened, or this one closed, while it was read.
        if self.file() != Some(file.as_str()) {
            return;
        }
        if let Some(why) = level_too_big(&file, sent.len() as u64, memory()) {
            self.say(Tone::Bad, why);
            return;
        }
        let decoded = scenario::decode(&sent);
        drop(sent);
        let loaded = decoded.and_then(|parts| {
            let maps = parts
                .into_iter()
                .map(|(name, r)| Ok((name, SentMap::new(r)?)))
                .collect::<Result<Vec<_>, String>>()?;
            let files = self.files.with_files(maps).map_err(|e| e.to_string())?;
            let level = scenario::open(Arc::clone(files.fs()), &scenario::maps_path(&file))?;
            Ok((files, level))
        });
        match loaded {
            Ok((files, level)) => {
                files.install();
                self.files = files;
                self.say(Tone::Good, format!("Read the level {file}: {}.", level.status()));
                if let Some(o) = self.open.as_mut() {
                    o.level = Some(Level::on(level));
                    self.level_front = true;
                }
            }
            Err(e) => self.say(Tone::Bad, format!("{file}: its level: {e}")),
        }
    }

    /// The open map's scenario document, once it is read.
    pub fn scenario(&self) -> Option<&Session> {
        Some(self.level()?.session())
    }

    fn level(&self) -> Option<&Level> {
        self.open.as_ref()?.level.as_ref()
    }

    fn level_mut(&mut self) -> Option<&mut Level> {
        self.open.as_mut()?.level.as_mut()
    }

    /// Whether the level's screens are in front of the tag panels.
    pub fn level_in_front(&self) -> bool {
        self.level_front && self.level().is_some()
    }

    /// Bring the open map's level to the front, reading it first if it is
    /// not there: it comes to the front when it is.
    pub fn show_level(&mut self) {
        match self.level_mut() {
            Some(level) => {
                level.show();
                self.level_front = true;
            }
            None => self.ask_scenario(),
        }
    }

    /// Bring the maps, the tags and their fields to the front.
    pub fn show_tags(&mut self) {
        self.level_front = false;
    }

    /// Ask the page for the map at `path` of the open disc. With edits to
    /// the open map, the first ask warns and the second opens it.
    pub fn ask_map(&mut self, path: &str) {
        let edited = self.open.as_ref().and_then(|o| {
            let file = &o.file;
            (o.doc.can_undo() || o.level.as_ref().is_some_and(Level::edited)).then(|| {
                format!("{file} has edits that are not saved. Pick {path} again to open it and drop them, or File > Save patched copy first.")
            })
        });
        if let Some(why) = edited
            && self.switch_to.as_deref() != Some(path)
        {
            self.say(Tone::Bad, why);
            self.switch_to = Some(path.to_owned());
            return;
        }
        self.switch_to = None;
        // The level before goes first: two do not fit beside each other.
        if let Some(o) = self.open.as_mut() {
            o.level = None;
        }
        self.requests.push(Request::OpenMap(path.to_owned()));
    }

    /// The open map's file name.
    pub fn file(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.file.as_str())
    }

    /// The files a document opens, the open map's among them.
    pub fn files(&self) -> &Files {
        &self.files
    }

    /// The window's title: the map, after `* ` while it has edits.
    pub fn title(&self) -> String {
        match &self.open {
            None => crate::brand::title(None),
            Some(o) if o.doc.can_undo() || o.level.as_ref().is_some_and(Level::edited) => crate::brand::title(Some(&format!("* {}", o.file))),
            Some(o) => crate::brand::title(Some(&o.file)),
        }
    }

    fn say(&mut self, tone: Tone, text: impl Into<String>) {
        self.log.push((tone, text.into()));
        self.log_moved = true;
    }

    fn select(&mut self, tag: Option<TagId>) {
        self.selected = tag;
        self.element.clear();
        self.changed();
    }

    /// Something the rows show changed: query them again.
    fn changed(&mut self) {
        self.rows = None;
        self.edits.clear();
    }

    fn close(&mut self) {
        self.switch_to = None;
        if let Some(o) = self.open.take() {
            self.files = self.files.without_map();
            self.files.install();
            self.say(Tone::Info, format!("Closed {}.", o.file));
        }
        self.select(None);
        self.hits = None;
    }

    /// What Undo and Redo can do: to the level while it is in front, to the
    /// tags otherwise.
    fn can_undo_redo(&self) -> (bool, bool) {
        if self.level_front
            && let Some(level) = self.level()
        {
            return (level.can_undo(), level.can_redo());
        }
        self.open.as_ref().map_or((false, false), |o| (o.doc.can_undo(), o.doc.can_redo()))
    }

    fn undo(&mut self) {
        if self.level_front
            && let Some(level) = self.level_mut()
        {
            return level.undo();
        }
        let Some(o) = self.open.as_mut() else { return };
        if let Some(label) = o.doc.undo() {
            self.say(Tone::Info, format!("Undid {label}."));
            self.changed();
        }
    }

    fn redo(&mut self) {
        if self.level_front
            && let Some(level) = self.level_mut()
        {
            return level.redo();
        }
        let Some(o) = self.open.as_mut() else { return };
        if let Some(label) = o.doc.redo() {
            self.say(Tone::Info, format!("Redid {label}."));
            self.changed();
        }
    }

    /// Ask the disc worker to write the copy with the edits in it, which the
    /// browser then downloads: the changes go there, and the map's bytes are
    /// read from the disc there, not here. The level's changes and the
    /// tags' are one save when the level is open.
    pub fn save(&mut self) {
        let Some(o) = self.open.as_mut() else { return };
        let patches = o.doc.patches();
        if patches.is_empty() && !o.level.as_ref().is_some_and(Level::edited) {
            let why = format!("{} has no edits to save.", o.file);
            return self.say(Tone::Info, why);
        }
        let name = edited_name(&o.file);
        let changes = match o.level.as_mut() {
            Some(level) => level.save(&name, patches),
            None => Ok(ranges::encode_patches(&patches)),
        };
        match changes {
            Ok(patches) => {
                self.say(Tone::Info, format!("Saving {name}..."));
                self.reading = Some(name.clone());
                self.requests.push(Request::Save { name, patches });
            }
            Err(why) => self.say(Tone::Bad, format!("{name} was not saved: {why}")),
        }
    }

    /// One frame of the window: the menu bar, and under it the level's
    /// screens or the docked panels.
    pub fn frame(&mut self, ui: &Ui, gpu: &mut Gpu<'_>) {
        self.shortcuts(ui);
        self.menu_bar(ui);
        match self.open.as_mut().and_then(|o| o.level.as_mut()) {
            Some(level) if self.level_front => {
                // The panels keep their places while they are not drawn. A
                // dockspace over the whole window would take the level's
                // clicks.
                if let Some(id) = self.dock {
                    ui.dock_space_raw(id, [0.0, 0.0], DockNodeFlags::KEEP_ALIVE_ONLY, None);
                }
                let area = ui.main_viewport();
                self.screens.frame(ui, gpu, level, area.work_pos(), area.work_size());
                for (tone, text) in level.news() {
                    self.say(tone, text);
                }
                return;
            }
            Some(_) => {}
            None => {
                self.level_front = false;
                self.screens.close(gpu);
            }
        }
        let apply = std::mem::replace(&mut self.apply, DockLayoutApply::IfMissing);
        match ui.dockspace().layout(&self.layout, apply).build() {
            Ok(id) => self.dock = Some(id),
            Err(e) => self.say(Tone::Bad, format!("dockspace: {e}")),
        }
        // The window labels borrow the keys as the panels borrow `self`.
        let keys = self.keys.clone();
        if self.shown.maps {
            let mut shown = true;
            ui.window(&keys.maps).opened(&mut shown).build(|| self.maps_panel(ui));
            self.shown.maps = shown;
        }
        if self.shown.tags {
            let mut shown = true;
            ui.window(&keys.tags).opened(&mut shown).build(|| self.tags_panel(ui));
            self.shown.tags = shown;
        }
        if self.shown.fields {
            let mut shown = true;
            ui.window(&keys.fields).opened(&mut shown).build(|| self.fields_panel(ui));
            self.shown.fields = shown;
        }
        if self.shown.viewport {
            let mut shown = true;
            ui.window(&keys.viewport).opened(&mut shown).build(|| self.viewport_panel(ui));
            self.shown.viewport = shown;
        }
        if self.shown.gated {
            let mut shown = true;
            ui.window(&keys.gated).opened(&mut shown).build(|| gated_panel(ui));
            self.shown.gated = shown;
        }
        if self.shown.log {
            let mut shown = true;
            ui.window(&keys.log).opened(&mut shown).build(|| self.log_panel(ui));
            self.shown.log = shown;
        }
    }

    fn shortcuts(&mut self, ui: &Ui) {
        let io = ui.io();
        let command = io.key_ctrl() || io.key_super();
        if !command {
            return;
        }
        let shift = io.key_shift();
        let typing = io.want_text_input();
        if ui.is_key_pressed(Key::O) {
            self.requests.push(if shift { Request::PickFolder } else { Request::PickDisc });
        }
        if ui.is_key_pressed(Key::S) && self.open.is_some() {
            self.save();
        }
        // A text field keeps its own undo while it has the keyboard.
        if typing {
            return;
        }
        if ui.is_key_pressed(Key::Z) {
            if shift { self.redo() } else { self.undo() }
        }
        if ui.is_key_pressed(Key::Y) {
            self.redo();
        }
    }

    fn menu_bar(&mut self, ui: &Ui) {
        let Some(_bar) = ui.begin_main_menu_bar() else {
            return;
        };
        let open = self.open.is_some();
        if let Some(_m) = ui.begin_menu("File") {
            if theme::MenuEntry::new("Open disc image...").icon(icon::DISC).key("Ctrl+O").show(ui) {
                self.requests.push(Request::PickDisc);
            }
            if theme::MenuEntry::new("Open game folder...").icon(icon::FOLDER_OPEN).key("Ctrl+Shift+O").show(ui) {
                self.requests.push(Request::PickFolder);
            }
            if theme::MenuEntry::new("Open map files...").icon(icon::MAP).show(ui) {
                self.requests.push(Request::PickMap);
            }
            if let Some(name) = self.remembered.clone()
                && theme::MenuEntry::new(&format!("Continue with {name}")).show(ui)
            {
                self.requests.push(Request::ContinueLast);
            }
            ui.separator();
            let no_map = (!open).then_some("Open a map first");
            if theme::menu_item(ui, format!("{} Save patched copy", icon::SAVE), Some("Ctrl+S"), false, no_map) {
                self.save();
            }
            if theme::menu_item(ui, "Close map", None, false, no_map) {
                self.close();
            }
            gated_item(ui, "Open package or project...", "Packages and projects");
            ui.separator();
            if theme::MenuEntry::new("Back to h2r").show(ui) {
                self.requests.push(Request::Navigate("../".to_owned()));
            }
        }
        if let Some(_m) = ui.begin_menu("Edit") {
            let (can_undo, can_redo) = self.can_undo_redo();
            if theme::menu_item(ui, format!("{} Undo", icon::UNDO), Some("Ctrl+Z"), false, (!can_undo).then_some("Nothing to undo")) {
                self.undo();
            }
            if theme::menu_item(ui, format!("{} Redo", icon::REDO), Some("Ctrl+Shift+Z"), false, (!can_redo).then_some("Nothing to redo")) {
                self.redo();
            }
        }
        if let Some(_m) = ui.begin_menu("View") {
            let s = &mut self.shown;
            for (label, flag) in [
                ("Maps", &mut s.maps),
                ("Tags", &mut s.tags),
                ("Tag data", &mut s.fields),
                ("Viewport", &mut s.viewport),
                ("Log", &mut s.log),
                ("Not in the browser", &mut s.gated),
            ] {
                if theme::MenuEntry::new(label).checked(*flag).show(ui) {
                    *flag = !*flag;
                }
            }
            ui.separator();
            if theme::MenuEntry::new("Unnamed fields").checked(self.show_unnamed).show(ui) {
                self.show_unnamed = !self.show_unnamed;
                self.changed();
            }
            ui.separator();
            if theme::MenuEntry::new("Reset layout").icon(icon::LAYERS).show(ui) {
                self.shown = Shown { maps: true, tags: true, fields: true, viewport: true, log: true, gated: true };
                self.apply = DockLayoutApply::Replace;
                self.show_tags();
            }
        }
        if let Some(_m) = ui.begin_menu("Tools") {
            if theme::MenuEntry::new("Tags").icon(icon::BOX).checked(!self.level_front).show(ui) {
                self.show_tags();
            }
            let no_map = (!open).then_some("Open a map first");
            if theme::menu_item(ui, format!("{} Scenario", icon::MAP), None, self.level_front, no_map) {
                self.show_level();
            }
            ui.separator();
            gated_item(ui, "HUD", "HUD editor");
            for tool in ["Scripts", "Playlists", "UI Screens", "Textures", "Modeling", "Animation", "Sound"] {
                gated_item(ui, tool, "Scripts, Playlists, UI Screens, Textures, Modeling, Animation and Sound tools");
            }
            ui.separator();
            gated_item(ui, "Play", "Play and pair");
            gated_item(ui, "Console", "Console");
        }
        let level = self.open.as_mut().and_then(|o| o.level.as_mut()).filter(|_| self.level_front);
        if let Some(level) = level
            && let Some(_m) = ui.begin_menu("Window")
        {
            self.screens.window_menu(ui, level);
        }
        if let Some(_m) = ui.begin_menu("Help") {
            let no_level = self.level().is_none().then_some("Open a level first: Tools > Scenario");
            if theme::menu_item(ui, "Keyboard shortcuts", None, false, no_level)
                && let Some(level) = self.level_mut()
            {
                level.show_keys();
                self.level_front = true;
            }
            if theme::MenuEntry::new("What is not in the browser").icon(icon::INFO).show(ui) {
                self.shown.gated = true;
                self.show_tags();
            }
            ui.text_disabled("Your disc stays on your machine; nothing is uploaded.");
        }
        // The open map and its edits, after the menus.
        ui.separator();
        match (&self.open, &self.reading) {
            (_, Some(name)) => ui.text_disabled(format!("Reading {name}...")),
            (Some(o), None) => {
                let edited = o.doc.tags().iter().filter(|t| o.doc.is_changed(t.id)).count();
                if edited > 0 {
                    ui.text_colored(theme::WARN, format!("{}  {edited} tags edited", o.file));
                } else {
                    ui.text_disabled(o.file.as_str());
                }
            }
            (None, None) => match &self.disc {
                Some(d) => ui.text_disabled(format!("{}: no map open", d.name)),
                None => ui.text_disabled("No disc open"),
            },
        }
    }

    /// The open disc's maps, or how to open one.
    fn maps_panel(&mut self, ui: &Ui) {
        let Some(disc) = self.disc.as_ref() else {
            ui.text_wrapped(
                "Open your Halo 2 disc image or game folder. It is read where it is, and the game uses the same one.",
            );
            ui.spacing();
            if let Some(name) = self.remembered.clone()
                && theme::ButtonKind::Primary.draw(ui, format!("{} Continue with {name}", icon::DISC))
            {
                self.requests.push(Request::ContinueLast);
            }
            if theme::ButtonKind::Secondary.draw(ui, format!("{} Open disc image…", icon::DISC)) {
                self.requests.push(Request::PickDisc);
            }
            let folder = format!("{} Open game folder…", icon::FOLDER_OPEN);
            let width = theme::action_width(ui, &folder, theme::ButtonKind::Secondary);
            if ui.item_rect_max()[0] + ui.clone_style().item_spacing()[0] + width
                <= ui.cursor_screen_pos()[0] + ui.content_region_avail()[0]
            {
                ui.same_line();
            }
            if theme::ButtonKind::Secondary.draw(ui, folder) {
                self.requests.push(Request::PickFolder);
            }
            ui.text_disabled("Or drop a disc image, a folder or .map files on the window.");
            return;
        };
        ui.text(disc.name.as_str());
        ui.text_disabled(format!("{} maps", disc.maps.len()));
        let open_file = self.open.as_ref().map(|o| o.file.clone());
        let mut pick = None;
        ui.child_window("##disc-maps").build(ui, || {
            for m in &disc.maps {
                let label = format!("{}  {}##map-{}", m.file(), m.kind, m.path);
                let open = open_file.as_deref() == Some(m.file());
                if ui.selectable_config(label).selected(open).build() {
                    pick = Some(m.path.clone());
                }
                ui.set_item_tooltip(format!("{} · {} · {} MB", m.path, m.scenario, m.bytes / 1_000_000));
            }
        });
        if let Some(path) = pick {
            self.ask_map(&path);
        }
    }

    /// The open map's level: what was read of it, and the way to it.
    fn viewport_panel(&mut self, ui: &Ui) {
        let mut ask = false;
        match self.open.as_ref() {
            None => ui.text_wrapped("Pick a map in the Maps panel to open its level."),
            Some(o) => match o.level.as_ref() {
                Some(level) => {
                    ui.text(o.file.as_str());
                    ui.text_wrapped(level.session().status());
                    ask = theme::ButtonKind::Secondary.draw(ui, format!("{} Show the level", icon::MAP));
                    ui.text_disabled("Read from the disc: edits to its tags do not show there.");
                }
                None if self.reading.is_some() => ui.text_disabled("Reading..."),
                None => {
                    ask = theme::ButtonKind::Secondary.draw(ui, format!("{} Open the level", icon::MAP));
                    ui.text_disabled("Its placements and structure, read where they are on the disc.");
                }
            },
        }
        if ask {
            self.show_level();
        }
        ui.separator();
        level_limits(ui);
    }

    fn tags_panel(&mut self, ui: &Ui) {
        if self.open.is_none() {
            ui.text_wrapped(match self.disc {
                Some(_) => "Pick a map in the Maps panel to see its tags.",
                None => "Open a disc image or game folder (File > Open), then pick a map.",
            });
            return;
        }
        ui.set_next_item_width(-1.0);
        ui.input_text("##tag-filter", &mut self.filter)
            .hint(format!("{} Filter by group:path", icon::SEARCH))
            .build();
        let mut pick = None;
        let selected = self.selected;
        let Some(o) = self.open.as_ref() else { return };
        if self.filter.trim().is_empty() {
            ui.child_window("##tag-tree").build(ui, || {
                for g in &o.tree.groups {
                    let node = theme::tree_node(ui, &format!("group-{}", g.group), &format!("{}  ({})", g.group, g.count), dear_imgui_rs::TreeNodeFlags::empty());
                    if let Some(_node) = node {
                        folder(ui, &o.doc, &g.root, selected, &mut pick);
                    }
                }
            });
        } else {
            let stale = self.hits.as_ref().is_none_or(|(f, _)| *f != self.filter);
            if stale {
                self.hits = Some((self.filter.clone(), tree::matching(o.doc.tags(), &self.filter)));
            }
            let hits = self.hits.as_ref().map(|(_, h)| h.as_slice()).unwrap_or_default();
            ui.text_disabled(format!("{} tags", hits.len()));
            ui.child_window("##tag-hits").build(ui, || {
                for i in ListClipper::new(hits.len()).begin(ui).iter() {
                    let t = &o.doc.tags()[hits[i]];
                    let label = format!("{}:{}##hit{}", tags::defs::fourcc_text(t.group), t.name, t.id.0);
                    if ui.selectable_config(label).selected(selected == Some(t.id)).build() {
                        pick = Some(t.id);
                    }
                }
            });
        }
        if let Some(tag) = pick {
            self.select(Some(tag));
        }
    }

    fn fields_panel(&mut self, ui: &Ui) {
        let (Some(o), Some(tag)) = (self.open.as_ref(), self.selected) else {
            ui.text_disabled("Pick a tag in the Tags panel to see its fields.");
            return;
        };
        let Some(entry) = o.doc.tag(tag) else {
            ui.text_disabled("That tag is not in the open map.");
            return;
        };
        let group = tags::defs::fourcc_text(entry.group);
        ui.text(format!("{group}:{}", entry.name));
        if o.doc.is_changed(tag) {
            ui.same_line();
            ui.text_colored(theme::WARN, "edited");
        }
        match &entry.access {
            Access::Edit => {}
            Access::Read(why) => ui.text_colored(theme::DIM, format!("Read only: {why}")),
            Access::None(why) => {
                ui.text_colored(theme::DIM, *why);
                return;
            }
        }
        // The element shown: the root, then each list step back up to it.
        let mut open_path = None;
        if crumb(ui, "root", "root") {
            open_path = Some(String::new());
        }
        let mut walked = String::new();
        for part in self.element.split('.').filter(|p| !p.is_empty()) {
            if !walked.is_empty() {
                walked.push('.');
            }
            walked.push_str(part);
            crumb_separator(ui);
            if crumb(ui, part, &format!("crumb-{walked}")) {
                open_path = Some(walked.clone());
            }
        }
        ui.separator();
        if self.rows.is_none() {
            self.rows = Some(api::fields(&o.doc, tag, &self.element, self.show_unnamed));
        }
        let mut actions = Vec::new();
        match self.rows.as_ref() {
            Some(Ok(rows)) if rows.is_empty() => ui.text_disabled("No fields."),
            Some(Ok(rows)) => draw_rows(ui, rows, &mut self.edits, &mut actions),
            Some(Err(e)) => ui.text_colored(theme::ERROR, e.as_str()),
            None => {}
        }
        if let Some(path) = open_path {
            actions.push(FieldAction::Open(path));
        }
        for action in actions {
            match action {
                FieldAction::Open(path) => {
                    self.element = path;
                    self.changed();
                }
                FieldAction::Set { path, value } => self.set(tag, &path, &value),
            }
        }
    }

    /// `tag.set` on the open map, logged.
    fn set(&mut self, tag: TagId, path: &str, value: &Value) {
        let Some(o) = self.open.as_mut() else { return };
        match api::set(&mut o.doc, tag, path, value) {
            Ok(done) => {
                let shown = done.get("value").map(show).unwrap_or_default();
                self.say(Tone::Info, format!("{path} = {shown}"));
            }
            Err(e) => self.say(Tone::Bad, e),
        }
        self.changed();
    }

    fn log_panel(&mut self, ui: &Ui) {
        let moved = std::mem::take(&mut self.log_moved);
        ui.child_window("##log-lines").build(ui, || {
            for (tone, line) in &self.log {
                let colour = match tone {
                    Tone::Info => theme::TEXT,
                    Tone::Good => theme::OK,
                    Tone::Bad => theme::ERROR,
                };
                let _c = ui.push_style_color(StyleColor::Text, colour);
                ui.text_wrapped(line);
            }
            if moved {
                ui.set_scroll_here_y(1.0);
            }
        });
    }
}

/// A menu item for a part the browser leaves out: greyed, with why.
fn gated_item(ui: &Ui, label: &str, name: &str) {
    let why = match gated::find(name) {
        Some(g) => format!("Not in the browser: {}", g.why),
        None => "Not in the browser".to_owned(),
    };
    theme::menu_item(ui, label, None, false, Some(&why));
}

/// A folder of the tag tree: its subfolders, then its tags.
fn folder(ui: &Ui, doc: &WebDoc, f: &Folder, selected: Option<TagId>, pick: &mut Option<TagId>) {
    for sub in &f.folders {
        let node = theme::tree_node(ui, &format!("dir-{}", sub.name), &format!("{} {}", icon::FOLDER, sub.name), dear_imgui_rs::TreeNodeFlags::empty());
        if let Some(_node) = node {
            folder(ui, doc, sub, selected, pick);
        }
    }
    for (leaf, index) in &f.tags {
        let t = &doc.tags()[*index];
        let edited = doc.is_changed(t.id);
        let label = format!("{} {leaf}##tag{}", icon::FILE, t.id.0);
        let _c = edited.then(|| ui.push_style_color(StyleColor::Text, theme::WARN));
        if ui.selectable_config(label).selected(selected == Some(t.id)).build() {
            *pick = Some(t.id);
        }
        if let Access::None(why) = &t.access {
            ui.set_item_tooltip(*why);
        }
    }
}

/// A row's value as text: strings bare, null as `none`, the rest as JSON.
pub fn show(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => "none".to_owned(),
        other => other.to_string(),
    }
}

/// The value typed into a field, read in the form of the value it had:
/// text for a string field (empty: none), JSON otherwise, with a bare
/// list of numbers (`1, 2, 3`) taken as an array.
pub fn parse_typed(text: &str, was: &Value) -> Result<Value, String> {
    let t = text.trim();
    match was {
        Value::String(_) | Value::Null => Ok(if t.is_empty() || t == "none" { Value::Null } else { Value::String(t.to_owned()) }),
        Value::Array(_) if !t.starts_with('[') => {
            serde_json::from_str(&format!("[{t}]")).map_err(|e| format!("{t:?}: {e}"))
        }
        _ => serde_json::from_str(t).map_err(|e| format!("{t:?}: {e}")),
    }
}

/// The number of elements a list row has, when the row is a list.
fn list_count(row: &Value) -> Option<u64> {
    let count = row.get("count")?.as_u64()?;
    // A data field has a count too, but shows its bytes as text.
    (!row["value"].is_string()).then_some(count)
}

/// The field rows, a table of label, value and type.
fn draw_rows(ui: &Ui, rows: &[Value], edits: &mut HashMap<String, String>, actions: &mut Vec<FieldAction>) {
    let flags = TableFlags::BORDERS_INNER_V | TableFlags::ROW_BG | TableFlags::RESIZABLE | TableFlags::SCROLL_Y;
    let Some(_t) = ui.begin_table_with_flags("##fields", 3, flags) else {
        return;
    };
    ui.table_setup_column_stretch_weight("Field", TableColumnFlags::NONE, 0.35);
    ui.table_setup_column_stretch_weight("Value", TableColumnFlags::NONE, 0.5);
    ui.table_setup_column_stretch_weight("Type", TableColumnFlags::NONE, 0.15);
    ui.table_setup_scroll_freeze(0, 1);
    ui.table_headers_row();
    for (i, row) in rows.iter().enumerate() {
        let _id = ui.push_id(i);
        ui.table_next_row();
        ui.table_next_column();
        let label = row["label"].as_str().unwrap_or_default();
        let edited = row["edited"].as_bool().unwrap_or(false);
        let named = row["named"].as_bool().unwrap_or(true);
        let colour = if edited {
            theme::WARN
        } else if named {
            theme::TEXT
        } else {
            theme::DIM
        };
        ui.text_colored(colour, label);
        let mut tip = String::new();
        if let Some(d) = row["description"].as_str().filter(|d| !d.is_empty()) {
            tip.push_str(d);
        }
        if edited {
            if !tip.is_empty() {
                tip.push_str("\n\n");
            }
            tip.push_str(&format!("In the file: {}", show(&row["file_value"])));
        }
        if !tip.is_empty() {
            ui.set_item_tooltip(tip);
        }
        ui.table_next_column();
        value_cell(ui, row, edits, actions);
        ui.table_next_column();
        let kind = row["type"].as_str().unwrap_or_default();
        match row["unit"].as_str() {
            Some(unit) => ui.text_disabled(format!("{kind} ({unit})")),
            None => ui.text_disabled(kind),
        }
    }
}

/// One row's value: a list opens its elements, an enum is a choice, flags
/// are boxes, anything else is typed; a field the editor does not write
/// shows its value and why.
fn value_cell(ui: &Ui, row: &Value, edits: &mut HashMap<String, String>, actions: &mut Vec<FieldAction>) {
    let path = row["path"].as_str().unwrap_or_default().to_owned();
    let value = &row["value"];
    let editable = row["editable"].as_bool().unwrap_or(false);
    if let Some(count) = list_count(row) {
        if count == 0 {
            ui.text_disabled("empty list");
            return;
        }
        let preview = format!("{count} elements");
        if let Some(_combo) = theme::combo(ui, "##list", &preview, ui.content_region_avail()[0]) {
            for i in ListClipper::new(count as usize).begin(ui).iter() {
                if ui.selectable(format!("{path}[{i}]")) {
                    actions.push(FieldAction::Open(format!("{path}[{i}]")));
                }
            }
        }
        return;
    }
    if !editable {
        ui.text_disabled(show(value));
        if let Some(why) = row["read_only"].as_str() {
            ui.set_item_tooltip(why);
        }
        return;
    }
    if let Some(choices) = row["choices"].as_array() {
        let current = show(value);
        if let Some(_combo) = theme::combo(ui, "##enum", current.as_str(), ui.content_region_avail()[0]) {
            for c in choices {
                let name = c["name"].as_str().unwrap_or_default();
                if ui.selectable_config(name).selected(name == current).build() && name != current {
                    actions.push(FieldAction::Set { path: path.clone(), value: Value::String(name.to_owned()) });
                }
            }
        }
        return;
    }
    if let Some(bits) = row["bits"].as_array() {
        let set: Vec<String> = value
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
            .unwrap_or_default();
        let node = theme::tree_node(ui, &format!("bits-{path}"), &format!("{} of {} set", set.len(), bits.len()), dear_imgui_rs::TreeNodeFlags::empty());
        if let Some(_node) = node {
            for b in bits {
                let name = b["name"].as_str().unwrap_or_default();
                let mut on = set.iter().any(|s| s == name);
                if theme::checkbox(ui, name, &mut on) {
                    let mut next: Vec<Value> =
                        set.iter().filter(|s| s.as_str() != name).map(|s| Value::String(s.clone())).collect();
                    if on {
                        next.push(Value::String(name.to_owned()));
                    }
                    actions.push(FieldAction::Set { path: path.clone(), value: Value::Array(next) });
                }
            }
        }
        return;
    }
    let current = show(value);
    let text = edits.entry(path.clone()).or_insert_with(|| current.clone());
    ui.set_next_item_width(-1.0);
    let entered = ui.input_text("##v", text).enter_returns_true(true).build();
    let active = ui.is_item_active();
    if entered || ui.is_item_deactivated_after_edit() {
        let typed = text.clone();
        edits.remove(&path);
        if typed.trim() != current {
            match parse_typed(&typed, value) {
                Ok(v) => actions.push(FieldAction::Set { path, value: v }),
                Err(e) => {
                    edits.insert(path, typed);
                    ui.set_item_tooltip(e);
                }
            }
        }
    } else if !active {
        // Follow the field (undo, another element) while not typing.
        *text = current;
    }
}

/// What a level lacks here, beside the way to it.
fn level_limits(ui: &Ui) {
    if let Some(g) = gated::find("The level's art") {
        ui.text(g.name);
        ui.text_wrapped(format!("Not in the browser: {}.", g.why));
    }
}

/// Every part the browser build leaves out, and what stands in for it.
fn gated_panel(ui: &Ui) {
    ui.text_wrapped("ick in the browser is the native editor's shell, its tag tree, its tag fields and its level viewport. These parts stay in h2studio for now:");
    ui.spacing();
    let flags = TableFlags::BORDERS_INNER_V | TableFlags::ROW_BG | TableFlags::RESIZABLE;
    let Some(_t) = ui.begin_table_with_flags("##gated", 2, flags) else {
        return;
    };
    ui.table_setup_column_stretch_weight("Part", TableColumnFlags::NONE, 0.35);
    ui.table_setup_column_stretch_weight("Why, and what stands in", TableColumnFlags::NONE, 0.65);
    ui.table_headers_row();
    for g in GATED {
        ui.table_next_row();
        ui.table_next_column();
        ui.text_wrapped(g.name);
        ui.table_next_column();
        ui.text_wrapped(g.why);
        if g.instead != "none" {
            ui.text_colored(theme::DIM, format!("Instead: {}", g.instead));
        }
    }
}
