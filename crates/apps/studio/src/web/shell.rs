//! The web build's window (docs/editor/web-editor.md, "The window"): the
//! menu bar, the dockspace and its panels, over one map the page read into
//! memory. Nothing here touches the browser: the page hands files in as
//! [`Incoming`] and takes [`Request`]s out, so the same code builds and
//! tests on the host.
//!
//! The document and its methods are `h2_web`'s (`WebDoc`, `api`), the
//! subset of Studio's tag document the browser has; the panels call the
//! agent API's functions by their Studio names (`tag.fields`, `tag.set`,
//! `tag.elements`, `doc.undo`).

use std::collections::HashMap;
use std::io::Cursor;

use dear_imgui_rs::{
    DockLayout, DockLayoutApply, DockSplit, Key, ListClipper, StyleColor, TableColumnFlags,
    TableFlags, Ui, WindowKey,
};
use h2_web::api;
use h2_web::doc::{Access, WebDoc};
use map::TagId;
use serde_json::Value;

use super::gated::{self, GATED};
use super::tree::{self, Folder, TagTree};
use crate::theme::{self, icon};

/// The largest map the page reads into memory. The module's memory is one
/// fixed 256 MiB `WebAssembly.Memory` shared with the Dear ImGui provider
/// (Rust and the provider's own data take the first 64 MiB); an open map
/// holds its bytes, its metadata and, while saving, the patched copy.
pub const MAX_MAP_BYTES: u64 = 80 << 20;

/// Where the lite editor, which reads disc images, is served.
pub const LITE_EDITOR: &str = "/editor/lite/";

/// What the page hands the shell.
#[derive(Debug)]
pub enum Incoming {
    /// A file is being read: its name.
    Reading(String),
    /// A file's bytes: its name and contents.
    Opened(String, Vec<u8>),
    /// A file could not be read.
    Failed(String),
}

/// What the shell asks of the page.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    /// Show the file picker.
    PickMap,
    /// Download `bytes` as `name`.
    Download { name: String, bytes: Vec<u8> },
    /// Go to another page of the site.
    Navigate(String),
}

/// Why a picked file is not read, before reading it: a disc image, or a
/// file over [`MAX_MAP_BYTES`].
pub fn refusal(name: &str, size: u64) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    if [".iso", ".xiso", ".xbe", ".zip"].iter().any(|ext| lower.ends_with(ext)) {
        return Some(format!(
            "{name}: Studio in the browser opens one .map file. Disc images open in the lite editor ({LITE_EDITOR})."
        ));
    }
    if size > MAX_MAP_BYTES {
        return Some(format!(
            "{name} is {} MiB; the browser build opens maps up to {} MiB (its memory is fixed at 256 MiB).",
            size >> 20,
            MAX_MAP_BYTES >> 20
        ));
    }
    None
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

/// One map open in the window.
struct Opened {
    doc: WebDoc,
    /// The file as read: the save reads it again through the lossless
    /// writer.
    source: Vec<u8>,
    file: String,
    tree: TagTree,
}

/// Which panels are shown.
struct Shown {
    tags: bool,
    fields: bool,
    viewport: bool,
    log: bool,
    gated: bool,
}

/// The panels' stable identities (the native editor's `ui::layout` keys).
#[derive(Clone)]
struct Keys {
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
            tags: key("web-tags", icon::TREE, "Tags"),
            fields: key("web-fields", icon::SLIDERS, "Fields"),
            viewport: key("web-viewport", icon::EYE, "Viewport"),
            log: key("web-log", icon::LOG, "Log"),
            gated: key("web-gated", icon::INFO, "Not in the browser"),
        }
    }

    /// The default layout: the tree on the left, the fields in the centre
    /// in front of the viewport, what is left out on the right, the log
    /// along the bottom. In a node the last tab listed is in front.
    fn layout(&self) -> DockLayout {
        let centre = DockLayout::tabs([&self.viewport, &self.fields]);
        let middle = DockLayout::split(DockSplit::Right, 0.27, DockLayout::tabs([&self.gated]), centre);
        DockLayout::split(
            DockSplit::Down,
            0.18,
            DockLayout::tabs([&self.log]),
            DockLayout::split(DockSplit::Left, 0.26, DockLayout::tabs([&self.tags]), middle),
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
    shown: Shown,
    open: Option<Opened>,
    /// The tag the Fields panel shows, and the element in it.
    selected: Option<TagId>,
    element: String,
    /// The Fields panel's rows (`tag.fields`), until something changes.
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
            shown: Shown { tags: true, fields: true, viewport: true, log: true, gated: true },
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
        s.say(Tone::Info, "Studio in the browser. File > Open map, or drop a .map on the window. Nothing is uploaded.");
        s
    }

    /// What the page should do, in order; taken once.
    pub fn take_requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// A file from the page.
    pub fn incoming(&mut self, event: Incoming) {
        match event {
            Incoming::Reading(name) => {
                self.say(Tone::Info, format!("Reading {name}..."));
                self.reading = Some(name);
            }
            Incoming::Opened(name, bytes) => self.open_bytes(name, bytes),
            Incoming::Failed(why) => {
                self.reading = None;
                self.say(Tone::Bad, why);
            }
        }
    }

    /// Open `bytes`, a map named `file`, in place of the one open.
    pub fn open_bytes(&mut self, file: String, bytes: Vec<u8>) {
        self.reading = None;
        let len = bytes.len() as u64;
        let loaded = h2_web::doc_open(Cursor::new(&bytes[..]), 0, len);
        match loaded {
            Ok(doc) => {
                let tree = TagTree::build(doc.tags());
                self.say(
                    Tone::Good,
                    format!("Opened {file}: {} ({}), {} tags.", doc.name, doc.scenario_path, doc.tags().len()),
                );
                self.open = Some(Opened { doc, source: bytes, file, tree });
                self.select(None);
                self.hits = None;
            }
            Err(e) => self.say(Tone::Bad, format!("{file}: {e}")),
        }
    }

    /// The open map's file name.
    pub fn file(&self) -> Option<&str> {
        self.open.as_ref().map(|o| o.file.as_str())
    }

    /// The window's title: the map, with a dot while it has edits.
    pub fn title(&self) -> String {
        match &self.open {
            None => "h2r Studio".to_owned(),
            Some(o) if o.doc.can_undo() => format!("{} \u{2022} h2r Studio", o.file),
            Some(o) => format!("{} - h2r Studio", o.file),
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
        if let Some(o) = self.open.take() {
            self.say(Tone::Info, format!("Closed {}.", o.file));
        }
        self.select(None);
        self.hits = None;
    }

    fn undo(&mut self) {
        let Some(o) = self.open.as_mut() else { return };
        if let Some(label) = o.doc.undo() {
            self.say(Tone::Info, format!("Undid {label}."));
            self.changed();
        }
    }

    fn redo(&mut self) {
        let Some(o) = self.open.as_mut() else { return };
        if let Some(label) = o.doc.redo() {
            self.say(Tone::Info, format!("Redid {label}."));
            self.changed();
        }
    }

    /// Write the patched copy and ask the page to download it.
    fn save(&mut self) {
        let Some(o) = self.open.as_ref() else { return };
        let len = o.source.len() as u64;
        let written = map::Map::from_region(Cursor::new(&o.source[..]), 0, len)
            .map_err(|e| e.to_string())
            .and_then(|mut m| {
                let mut out = Cursor::new(Vec::new());
                o.doc.save(&mut m, &mut out)?;
                Ok(out.into_inner())
            });
        let name = edited_name(&o.file);
        let patches = o.doc.patches().len();
        match written {
            Ok(bytes) => {
                self.say(
                    Tone::Good,
                    format!("Saved {name}: {} bytes, {patches} changed runs. Your browser downloads it.", bytes.len()),
                );
                self.requests.push(Request::Download { name, bytes });
            }
            Err(e) => self.say(Tone::Bad, format!("Save: {e}")),
        }
    }

    /// One frame of the window.
    pub fn frame(&mut self, ui: &Ui) {
        self.shortcuts(ui);
        self.menu_bar(ui);
        let apply = std::mem::replace(&mut self.apply, DockLayoutApply::IfMissing);
        if let Err(e) = ui.dockspace().layout(&self.layout, apply).build() {
            self.say(Tone::Bad, format!("dockspace: {e}"));
        }
        // The window labels borrow the keys as the panels borrow `self`.
        let keys = self.keys.clone();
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
            ui.window(&keys.viewport).opened(&mut shown).build(|| viewport_panel(ui));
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
            self.requests.push(Request::PickMap);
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
            if ui.menu_item_with_shortcut(format!("{} Open map...", icon::FOLDER_OPEN), "Ctrl+O") {
                self.requests.push(Request::PickMap);
            }
            if ui.menu_item_enabled_selected_with_shortcut(
                format!("{} Save patched copy", icon::SAVE),
                "Ctrl+S",
                false,
                open,
            ) {
                self.save();
            }
            if ui.menu_item_enabled_selected_no_shortcut("Close map", false, open) {
                self.close();
            }
            ui.separator();
            gated_item(ui, &format!("{} Open disc image or folder...", icon::DISC), "Disc images, game folders and packages");
            if ui.menu_item("Open the lite editor (disc images)") {
                self.requests.push(Request::Navigate(LITE_EDITOR.to_owned()));
            }
            ui.separator();
            if ui.menu_item("Back to h2r") {
                self.requests.push(Request::Navigate("/".to_owned()));
            }
        }
        if let Some(_m) = ui.begin_menu("Edit") {
            let (can_undo, can_redo) = self
                .open
                .as_ref()
                .map_or((false, false), |o| (o.doc.can_undo(), o.doc.can_redo()));
            if ui.menu_item_enabled_selected_with_shortcut(format!("{} Undo", icon::UNDO), "Ctrl+Z", false, can_undo)
            {
                self.undo();
            }
            if ui.menu_item_enabled_selected_with_shortcut(
                format!("{} Redo", icon::REDO),
                "Ctrl+Shift+Z",
                false,
                can_redo,
            ) {
                self.redo();
            }
        }
        if let Some(_m) = ui.begin_menu("View") {
            let s = &mut self.shown;
            for (label, flag) in [
                ("Tags", &mut s.tags),
                ("Fields", &mut s.fields),
                ("Viewport", &mut s.viewport),
                ("Log", &mut s.log),
                ("Not in the browser", &mut s.gated),
            ] {
                if ui.menu_item_enabled_selected_no_shortcut(label, *flag, true) {
                    *flag = !*flag;
                }
            }
            ui.separator();
            if ui.menu_item_enabled_selected_no_shortcut("Unnamed fields", self.show_unnamed, true) {
                self.show_unnamed = !self.show_unnamed;
                self.changed();
            }
            ui.separator();
            if ui.menu_item("Reset layout") {
                self.shown = Shown { tags: true, fields: true, viewport: true, log: true, gated: true };
                self.apply = DockLayoutApply::Replace;
            }
        }
        if let Some(_m) = ui.begin_menu("Tools") {
            ui.menu_item_enabled_selected_no_shortcut(format!("{} Tags", icon::BOX), true, true);
            ui.separator();
            gated_item(ui, &format!("{} Scenario", icon::MAP), "Scenario viewport");
            gated_item(ui, "HUD", "HUD editor");
            for tool in ["Scripts", "Variants", "Playlists", "UI Screens", "Textures", "Modeling", "Animation", "Sound"] {
                gated_item(ui, tool, "Scripts, Variants, Playlists, UI Screens, Textures, Modeling, Animation and Sound tools");
            }
            ui.separator();
            gated_item(ui, "Play", "Play and pair");
            gated_item(ui, "Console", "Console");
        }
        if let Some(_m) = ui.begin_menu("Help") {
            if ui.menu_item("What is not in the browser") {
                self.shown.gated = true;
            }
            ui.text_disabled("Your files stay in this browser tab.");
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
            (None, None) => ui.text_disabled("No map open"),
        }
    }

    fn tags_panel(&mut self, ui: &Ui) {
        if self.open.is_none() {
            ui.text_wrapped("Open a map with File > Open map, or drop a .map file on the window.");
            ui.spacing();
            if ui.button(format!("{} Open map...", icon::FOLDER_OPEN)) {
                self.requests.push(Request::PickMap);
            }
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
                    let node = ui
                        .tree_node_config(format!("group-{}", g.group))
                        .label(format!("{}  ({})", g.group, g.count))
                        .span_avail_width(true)
                        .push();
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
        if ui.small_button("root") {
            open_path = Some(String::new());
        }
        let mut walked = String::new();
        for part in self.element.split('.').filter(|p| !p.is_empty()) {
            if !walked.is_empty() {
                walked.push('.');
            }
            walked.push_str(part);
            ui.same_line();
            ui.text_disabled(">");
            ui.same_line();
            if ui.small_button(format!("{part}##crumb-{walked}")) {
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
    ui.menu_item_enabled_selected_no_shortcut(label, false, false);
    if let Some(g) = gated::find(name) {
        ui.set_item_tooltip(format!("Not in the browser: {}", g.why));
    }
}

/// A folder of the tag tree: its subfolders, then its tags.
fn folder(ui: &Ui, doc: &WebDoc, f: &Folder, selected: Option<TagId>, pick: &mut Option<TagId>) {
    for sub in &f.folders {
        let node = ui
            .tree_node_config(format!("dir-{}", sub.name))
            .label(format!("{} {}", icon::FOLDER, sub.name))
            .span_avail_width(true)
            .push();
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
        ui.set_next_item_width(-1.0);
        if let Some(_combo) = ui.begin_combo("##list", preview) {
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
        ui.set_next_item_width(-1.0);
        if let Some(_combo) = ui.begin_combo("##enum", current.as_str()) {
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
        let node = ui
            .tree_node_config(format!("bits-{path}"))
            .label(format!("{} of {} set", set.len(), bits.len()))
            .push();
        if let Some(_node) = node {
            for b in bits {
                let name = b["name"].as_str().unwrap_or_default();
                let mut on = set.iter().any(|s| s == name);
                if ui.checkbox(name, &mut on) {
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

/// The scenario viewport's place: not in the browser yet.
fn viewport_panel(ui: &Ui) {
    ui.text("The scenario viewport is not in the browser yet.");
    ui.spacing();
    if let Some(g) = gated::find("Scenario viewport") {
        ui.text_wrapped(format!("It {}.", g.why));
    }
    ui.spacing();
    ui.text_disabled("Tags and their fields work without it; see Not in the browser.");
}

/// Every part the browser build leaves out, and what stands in for it.
fn gated_panel(ui: &Ui) {
    ui.text_wrapped("Studio in the browser is the native editor's shell, its tag tree and its tag fields. These parts stay in h2-editor for now:");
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
