//! The field panel: every field of a tag element, labelled, with a widget
//! per type, reusable by any tool that edits tags (the Tags tool; a HUD
//! editor showing one widget's element).
//!
//! [`panel`] draws the element at a path from a tag's root and pushes
//! [`Action::Tag`] commands; it never writes itself. It draws the rows of
//! [`row::rows`] on the Sheet grid ([`sheet`], docs/apps/studio/
//! design-standards.md, "The Sheet row"): a change bar (Unsaved, Edited or
//! an unnamed value, [`row::mark`]), the label in words cut to its column
//! with help for the cursor row under the toolbar (storage, range, Disc
//! and Saved values), the control at its
//! type's width class ([`size_of`]: S, M or L), the unit in the number well
//! and a `⋯` row menu (copy, paste, reset to saved or disc, View as, Show
//! in Bytes). A control that cannot fit in the shared column
//! goes under its label. The selected row, list header and element share
//! one accent ([`hierarchy`]). `tag.data` returns the same rows.
//! Numbers drag, one undo step per drag. Vectors carry their axis letters
//! and a reversed range gets a note. Fixed text occupies one box with a
//! byte counter. Short choices use segments and longer ones a dropdown
//! ([`choice`]). Switch grids ([`flags`]) fold and filter when long.
//! A string ID suggests the map's strings as it is typed ([`string_id`]).
//! A reference has a picker and inset arrow, with Clear in the row menu
//! ([`reference`]). Colour and curve wells include their own previews
//! ([`colour`], [`curve`]). Other data opens in Bytes or expands for hex
//! editing. A section whose struct has a note shows it in a box
//! ([`form::note`]). Counts, addresses
//! and resource pointers are shown, never edited. Fields nothing names are
//! labelled by type and offset and shown as their value suggests (a
//! float, an integer or hex), with **Show as** (the dialog) to view them
//! otherwise.
//!
//! Lists have two shapes. The Tags tool draws the one-page form
//! ([`form`]): each list is a header line that folds, with its tabs or
//! stepper and its commands at the right end ([`block_bar`]), and
//! an open one says which element its fields change; an element's
//! empty lists fold behind **Show empty (n)** once there are
//! [`EMPTY_FOLD`] of them. The inspector and a tool's own panel
//! ([`panel`]) list a row per element, one open at a time, with add,
//! duplicate and remove: one line each, so a long list clips, its commands at
//! the row's end or behind **More** where the row is too narrow.
mod block_bar;
mod choice;
mod cursor;
use cursor::Place;
pub mod colour;
pub mod compare;
pub mod curve;
pub mod find;
mod flags;
pub mod form;
pub mod fx;
mod hierarchy;
pub mod model_view;
mod paste;
pub mod picker;
pub mod reference;
pub mod rich;
pub mod row;
pub mod shader;
mod string_id;
mod summary;
pub mod table;
pub mod titles;
pub mod view_as;
mod view_as_ui;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::{
    ListClipper, StyleColor, TreeNodeToken, Ui, WindowHoveredFlags,
};
use map::{FourCC, TagId};
use scenario_edit::{Role, Scenario};
use tags::registry::{Field, FieldView, Hint, Kind, Layout};

pub use row::{Drawn, Link, Row, rows};

use crate::App;
use crate::app::shortcuts::{self, Command as K};
use crate::app::shell::Dest;
use crate::app::tag_api::FieldFocus;
use crate::app::tag_doc::ListChange;
use crate::app::{Action, BlockOp, NavAction, TagAction, TagDoc, TagWrite, ToolKind};
use crate::play::issues::IssueIndex;
use crate::play::{LinkTone, tag_sync::Effect};
use crate::theme::{self, icon};
use crate::ui::controls;
use crate::ui::tags::keys;
use crate::ui::controls::sheet;

/// How an unnamed span is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Float,
    Int,
    Hex,
}

impl View {
    pub const ALL: [Self; 3] = [Self::Float, Self::Int, Self::Hex];

    /// The id in `tag.view` and the saved layout.
    pub fn id(self) -> &'static str {
        match self {
            Self::Float => "decimal",
            Self::Int => "whole_number",
            Self::Hex => "hex",
        }
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|v| v.id() == id)
    }

    /// The picker's words.
    pub fn words(self) -> &'static str {
        match self {
            Self::Float => "Decimal",
            Self::Int => "Whole number",
            Self::Hex => "Hex",
        }
    }
}

/// What the form sets each value beside (docs/apps/studio/tag-editing.md,
/// "Save and live"): nothing, the Saved value (Disc with the enabled
/// packages) or the Disc's, the map as shipped. A row whose value differs
/// says the other one (`was 1200`, `disc 1100`) with a **Revert** to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compare {
    #[default]
    Off,
    Saved,
    Disc,
}

impl Compare {
    pub const ALL: [Compare; 3] = [Compare::Off, Compare::Saved, Compare::Disc];

    /// Its word on the toolbar's switch.
    pub fn label(self) -> &'static str {
        match self {
            Compare::Off => "Off",
            Compare::Saved => "Saved",
            Compare::Disc => "Disc",
        }
    }

    /// Its id in `tag.view`.
    pub fn id(self) -> &'static str {
        match self {
            Compare::Off => "off",
            Compare::Saved => "saved",
            Compare::Disc => "disc",
        }
    }

    pub fn of_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.id() == id)
    }
}

/// How the panel shows unnamed fields, kept in [`crate::App`] and saved
/// with the layout (the `[Studio][Tags]` section of the editor's ini),
/// with the filter row's state, which is not saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Settings {
    /// **Show unnamed fields**: every Unnamed fields group open.
    pub unnamed: bool,
    /// `Show as` per group and offset ([`show_as_key`]).
    pub show_as: BTreeMap<String, View>,
    /// **View as** per float run, by [`view_as_key`]: how a run of 2 to 6
    /// floats is read (bounds, a colour, an angle...), kept for that field
    /// of every tag of the kind.
    pub view_as: BTreeMap<String, view_as::ViewAs>,
    /// The filter row's **Find a field** text; empty shows the rows.
    /// Not saved with the layout.
    pub search: String,
    /// The filter row's **Changed only**: the fields that differ from the
    /// file. Not saved with the layout.
    pub changed: bool,
    /// The toolbar's **Compare**: what a row's value is set beside (none,
    /// Saved or Disc), with its **Revert**. Not saved with the layout.
    pub compare: Compare,
    /// The tab shown for a tag whose group has tag views
    /// ([`rich::tab`]): `""` or `fields` for the field panel. Not saved
    /// with the layout.
    pub tab: String,
    /// The colour picker's recent colours, newest first, as `#aarrggbb`
    /// ([`colour::remember`]).
    pub recent_colours: Vec<String>,
    /// The colour picker's saved palette, as `#aarrggbb`.
    pub saved_colours: Vec<String>,
    /// The colour a swatch's **Copy** holds, as `#aarrggbb`, for any
    /// colour field's **Paste**. Not saved with the layout.
    pub colour_clip: String,
    /// The form's open bars and the element each shows ([`form::Shown`]).
    /// Not saved with the layout.
    pub form: form::Shown,
    /// The lists a person left open, by [`list_key`] (`weap:parts`,
    /// `weap:parts.bones`): a list a tab has not drawn yet opens as the
    /// last one of its kind was left ([`form::Shown::decide`]).
    pub open_lists: BTreeSet<String>,
}

/// The ini section the settings are saved in, after Dear ImGui's own.
const INI_SECTION: &str = "[Studio][Tags]";

impl Settings {
    /// The settings as an ini section.
    pub fn ini(&self) -> String {
        let mut out = format!("{INI_SECTION}\nShowUnnamed={}\n", u8::from(self.unnamed));
        for (key, view) in &self.show_as {
            out.push_str(&format!("ShowAs={key}={}\n", view.id()));
        }
        for (key, kind) in &self.view_as {
            out.push_str(&format!("ViewAs={key}={}\n", kind.id()));
        }
        for hex in &self.recent_colours {
            out.push_str(&format!("RecentColour={hex}\n"));
        }
        for hex in &self.saved_colours {
            out.push_str(&format!("SavedColour={hex}\n"));
        }
        for key in &self.open_lists {
            out.push_str(&format!("OpenList={key}\n"));
        }
        out
    }

    /// The settings in an ini text (defaults where it has none). Dear
    /// ImGui skips the section, having no handler for it.
    pub fn from_ini(text: &str) -> Self {
        let mut out = Self::default();
        let mut inside = false;
        for line in text.lines().map(str::trim) {
            if line.starts_with('[') {
                inside = line == INI_SECTION;
                continue;
            }
            if !inside {
                continue;
            }
            if let Some(v) = line.strip_prefix("ShowUnnamed=") {
                out.unnamed = v == "1";
            } else if let Some(v) = line.strip_prefix("ShowAs=")
                && let Some((key, id)) = v.rsplit_once('=')
                && let Some(view) = View::from_id(id)
            {
                out.show_as.insert(key.to_owned(), view);
            } else if let Some(v) = line.strip_prefix("ViewAs=")
                && let Some((key, id)) = v.rsplit_once('=')
                && let Some(kind) = view_as::ViewAs::from_id(id)
            {
                out.view_as.insert(key.to_owned(), kind);
            } else if let Some(v) = line.strip_prefix("RecentColour=")
                && colour::parse_hex(v).is_some()
                && out.recent_colours.len() < colour::RECENT
            {
                out.recent_colours.push(v.to_owned());
            } else if let Some(v) = line.strip_prefix("SavedColour=")
                && colour::parse_hex(v).is_some()
                && out.saved_colours.len() < colour::SAVED
            {
                out.saved_colours.push(v.to_owned());
            } else if let Some(v) = line.strip_prefix("OpenList=")
                && !v.is_empty()
            {
                out.open_lists.insert(v.to_owned());
            }
        }
        out
    }

    /// Take the part of the settings that belongs to one tab's view (the
    /// search, Changed only, the tab and the open bars), leaving defaults:
    /// what a tag page parks when another tab comes to the front
    /// (`app::tag_view`).
    pub fn take_view(&mut self) -> ViewSettings {
        ViewSettings {
            search: std::mem::take(&mut self.search),
            changed: std::mem::take(&mut self.changed),
            compare: std::mem::take(&mut self.compare),
            tab: std::mem::take(&mut self.tab),
            form: std::mem::take(&mut self.form),
        }
    }

    /// Put a parked tab's view back.
    pub fn put_view(&mut self, view: ViewSettings) {
        self.search = view.search;
        self.changed = view.changed;
        self.compare = view.compare;
        self.tab = view.tab;
        self.form = view.form;
    }
}

/// The settings one tab's view owns ([`Settings::take_view`]); the rest of
/// [`Settings`] is the user's, shared by every tab and saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ViewSettings {
    pub search: String,
    pub changed: bool,
    pub compare: Compare,
    pub tab: String,
    pub form: form::Shown,
}

/// The key a `Show as` choice is kept by: the tag's group, the element's
/// path without indices and the offset (`weap:parts+0x8`), so it holds for
/// every tag of the group and every element of a list.
pub fn show_as_key(group: FourCC, prefix: &str, offset: u32) -> String {
    format!("{}:{}+{offset:#x}", group_text(group), element_shape(prefix))
}

/// The key a **View as** choice is kept by: the tag's group, the element's
/// path without indices and the field's name (`hlmt:render+position_bounds`).
pub fn view_as_key(group: FourCC, prefix: &str, field: &str) -> String {
    let shape = element_shape(prefix);
    let dot = if shape.is_empty() { "" } else { "." };
    format!("{}:{shape}{dot}{field}", group_text(group))
}

/// The key a list's open or folded state is remembered by: the tag's group
/// and the list's path without indices (`weap:parts`, `weap:parts.bones`),
/// so it holds for every tag of the group and every element of a parent.
pub fn list_key(group: FourCC, path: &str) -> String {
    format!("{}:{}", group_text(group), element_shape(path))
}

/// An element prefix without its list indices (`parts[1].bones[2].` is `parts.bones`).
fn element_shape(prefix: &str) -> String {
    let mut shape = String::new();
    let mut depth = 0;
    for c in prefix.trim_end_matches('.').chars() {
        match c {
            '[' => depth += 1,
            ']' => depth -= 1,
            _ if depth == 0 => shape.push(c),
            _ => {}
        }
    }
    shape
}

/// The selected row, which the Bytes lens details: its field
/// and the element it is in. A click on a row selects it; the mouse
/// moving does not change it.
#[derive(Clone, Debug)]
pub struct Selected {
    pub tag: TagId,
    /// The element's address and layout.
    pub at: u32,
    pub layout: Arc<Layout>,
    /// The field's address.
    pub address: u32,
    /// The element's `tag.set` path with its trailing dot (`parts[1].`).
    pub prefix: String,
    /// The field's `tag.set` path (`parts[1].value`): what the selection
    /// holds to through a change of the lists ([`PanelState::keep_selection`]).
    pub path: String,
    /// The tag document's shape revision the address was read at.
    pub shape: u64,
    /// Where the element lay in the loaded file (`TagDoc::element_origin`),
    /// `None` for an element the edits made: what finds it again after an
    /// undo or a load the journal does not cover.
    pub origin: Option<u32>,
}

/// An element whose bytes the Bytes lens shows.
#[derive(Clone, Debug)]
pub struct Element {
    pub tag: TagId,
    pub at: u32,
    pub layout: Arc<Layout>,
}

/// The panel's UI state (one per place the panel is drawn).
#[derive(Default)]
pub struct PanelState {
    summary: summary::State,
    cursor: cursor::Cursor,
    pub(crate) block_keys: bool,
    pub(crate) play_reference: Option<TagId>,
    /// Section fold overrides, scoped to this tag and element.
    sections: HashMap<(TagId, u32, String), bool>,
    storage_order: bool,
    /// The element open per list, by the address of its `(count,
    /// address)` pair; a list with none open is not in it.
    index: HashMap<(TagId, u32), u32>,
    /// The selected row ([`Selected`]).
    pub selected: Option<Selected>,
    /// The element whose bytes are shown: the selected row's, or one
    /// **Show bytes** named.
    pub bytes: Option<Element>,
    /// **Show bytes** was pressed: the Bytes section opens once (taken
    /// by the window that draws it).
    pub open_bytes: std::cell::Cell<bool>,
    /// The settings drawn with ([`PanelState::follow`]); a change waits
    /// for [`PanelState::store`].
    pub settings: Settings,
    settings_changed: bool,
    /// Unnamed fields groups opened for a changed or marked field, by
    /// element address, so a person can fold them again.
    auto_opened: HashSet<(TagId, u32)>,
    /// Text being typed into string ID and data fields, by address.
    text: HashMap<(TagId, u32), String>,
    /// The suggestion list under the string ID box being edited
    /// ([`string_id`]).
    strings: Option<string_id::Open>,
    /// A long list's filter, by the address of its `(count, address)`.
    filters: HashMap<(TagId, u32), String>,
    /// Where each long list ended last frame, from the window's content
    /// top: whether a row is left under its filter pinned at the top.
    list_ends: HashMap<(TagId, u32), f32>,
    /// The elements whose empty lists are shown (**Show empty (n)**), by
    /// element address.
    show_empty: HashSet<(TagId, u32)>,
    /// Lists offer **Open alone** (the Tags tool, on the open map).
    pub open_alone: bool,
    /// A file dialog can open (a window, not a headless run): a reference
    /// row's **Import...** asks for its bundle with one.
    pub dialogs: bool,
    /// The tags shown are a browsed map's ([`PanelState::follow`]): a
    /// reference's **Open** shows its target in place, as a browsed tag
    /// opens no tab of its own.
    browsing: bool,
    /// The pick dialog, while open.
    pick: Option<picker::Open>,
    /// The tags of the open map visited last, newest first
    /// (`App::saved_tags`): the pick dialog's **Recent** row.
    recent: Vec<TagId>,
    /// The curve editor, while open.
    curve: Option<curve::Open>,
    /// The page draws the curve editor in a panel of its own
    /// ([`curve::panel`]), not as a dialog over the form.
    pub curve_docked: bool,
    /// The colour dialog, while open.
    colour: Option<colour::Open>,
    /// The review of a paste of copied fields, while open.
    review: Option<paste::Review>,
    /// The labels the pick dialog lists this frame (every one, clipped or
    /// not): what `tag.choices` returns.
    pub listed: Vec<String>,
    /// Why the last typed value was not taken.
    pub problem: Option<String>,
    focus_target: Option<(TagId, u32)>,
    focus_blocks: Vec<u32>,
    /// The game link the rows are drawn for ([`PanelState::follow`]).
    pub link: Link,
    issues: Option<Arc<IssueIndex>>,
    /// The rows drawn this frame, in order (nested elements included).
    pub drawn: Vec<Drawn>,
    /// The screen top of each row in [`Self::drawn`], index for index:
    /// what the path bar reads to name the topmost visible row.
    pub drawn_y: Vec<f32>,
    /// The tag, element prefix and list paths of the form drawn last: what
    /// the search row's expand and collapse buttons act on.
    expandable: Option<(TagId, String, Vec<String>)>,
    /// The math popover's working copy of a float run, by field address
    /// ([`view_as::Draft`]).
    math: HashMap<(TagId, u32), view_as::Draft>,
    /// One dropdown can be open at a time. Reset its query when it opens.
    choice_filter: String,
    choice_index: usize,
    /// Focus follows a left or right step across a segmented choice.
    choice_focus: Option<(TagId, u32, u32)>,
    /// Overrides for large switch grids, keyed by field address.
    flag_open: HashMap<(TagId, u32), bool>,
    /// The switch to focus on the next frame, by tag, field and bit.
    flag_focus: Option<(TagId, u32, u32)>,
    reveal_foot: Option<(TagId, u32)>,
    /// One pinned line on the tag page, updated by the cursor row.
    pub help_line: String,
}

/// The part of a [`PanelState`] one tab's view owns: the open elements,
/// the selected row, the bytes shown, the lists' filters and folds. A tag
/// page parks it with the tab when another comes to the front
/// (`app::tag_view`).
#[derive(Clone, Debug, Default)]
pub struct PanelView {
    cursor: cursor::Cursor,
    sections: HashMap<(TagId, u32, String), bool>,
    index: HashMap<(TagId, u32), u32>,
    pub selected: Option<Selected>,
    pub bytes: Option<Element>,
    auto_opened: HashSet<(TagId, u32)>,
    filters: HashMap<(TagId, u32), String>,
    show_empty: HashSet<(TagId, u32)>,
}

impl PanelState {
    /// Take this tab's view out of the panel, leaving it as a fresh tab's.
    pub fn take_view(&mut self) -> PanelView {
        self.clear_field_focus();
        self.text.clear();
        self.math.clear();
        self.problem = None;
        self.cursor.editing = false;
        self.help_line.clear();
        PanelView {
            cursor: std::mem::take(&mut self.cursor),
            index: std::mem::take(&mut self.index),
            selected: self.selected.take(),
            bytes: self.bytes.take(),
            sections: std::mem::take(&mut self.sections),
            auto_opened: std::mem::take(&mut self.auto_opened),
            filters: std::mem::take(&mut self.filters),
            show_empty: std::mem::take(&mut self.show_empty),
        }
    }

    /// Put a parked tab's view back into the panel.
    pub fn put_view(&mut self, view: PanelView) {
        self.cursor = view.cursor;
        self.index = view.index;
        self.selected = view.selected;
        self.bytes = view.bytes;
        self.sections = view.sections;
        self.auto_opened = view.auto_opened;
        self.filters = view.filters;
        self.show_empty = view.show_empty;
    }

    /// The panel's settings were changed outside it (a parked tab's view
    /// put back into [`App::tag_fields`]): the next [`Self::follow`] reads
    /// them again.
    pub fn reread_settings(&mut self, app: &App) {
        self.settings = app.tag_fields.clone();
        self.settings_changed = false;
    }
}

impl PanelState {
    /// Draw for the open map's game link and its marks, with the saved
    /// settings.
    pub fn follow(&mut self, app: &App) {
        if !self.settings_changed {
            self.settings = app.tag_fields.clone();
        }
        self.storage_order = !app.tag_views.live.own_first;
        self.link = Link::of(app);
        self.browsing = app.browsing().is_some();
        self.recent = app.saved_tags(true);
        self.issues = match (self.link, &app.pairing.link) {
            (Link::Off, _) | (_, None) => None,
            (_, Some(link)) => Some(link.issues.clone()),
        };
    }

    /// Keep a settings change the panel made (call after drawing).
    pub fn store(&mut self, app: &mut App) {
        if std::mem::take(&mut self.settings_changed) {
            app.tag_fields = self.settings.clone();
        }
    }

    /// Change the settings from a control drawn outside the panel.
    pub fn set_settings(&mut self, settings: Settings) {
        if settings != self.settings {
            self.settings = settings;
            self.settings_changed = true;
        }
    }

    /// The context a row of the element with `prefix` is built in.
    fn context<'a>(&'a self, prefix: &'a str) -> row::Context<'a> {
        row::Context {
            link: self.link,
            issues: self.issues.as_deref().unwrap_or(IssueIndex::empty()),
            prefix,
        }
    }

    pub fn focus_field(&mut self, tag: TagId, focus: FieldFocus) {
        self.clear_field_focus();
        self.focus_target = Some((tag, focus.address));
        for (pair, index) in focus.blocks {
            self.index.insert((tag, pair), index);
            self.focus_blocks.push(pair);
        }
    }

    pub fn clear_field_focus(&mut self) {
        self.focus_target = None;
        self.focus_blocks.clear();
    }

    pub fn has_field_focus(&self, tag: TagId) -> bool {
        self.focus_target.is_some_and(|(id, _)| id == tag)
    }

    /// Keep the selected row on its field through a change of the lists:
    /// an insert, a duplicate or a removal before it, or a new order (the
    /// list went back in the order the game searches it in), moves its
    /// element's index ([`shifted_path`], from [`TagDoc::block_ops_since`]), and its
    /// addresses are read again. An undo, a redo or a load, which the
    /// journal does not cover, finds the element again by where it lay in
    /// the file ([`refound_path`]). A removal of its element, a new element
    /// the journal cannot follow, or a field no longer there, drops it. The
    /// keyboard's picks move or go with it (`ui::interact::moved_field`),
    /// so Cmd+V pastes where the form shows the selection. Called before
    /// each draw.
    pub fn keep_selection(&mut self, doc: &TagDoc) {
        let Some(s) = self.selected.as_mut() else { return };
        let rev = doc.shape_rev();
        if s.shape == rev {
            return;
        }
        let (tag, old) = (s.tag, s.path.clone());
        let path = match doc.block_ops_since(s.shape) {
            Some(ops) => ops
                .into_iter()
                .filter(|(t, ..)| *t == tag)
                .try_fold(old.clone(), |p, (_, pair, op)| shifted_path(doc, tag, &p, pair, op)),
            None => refound_path(doc, tag, &old, s.origin),
        };
        let found = path.and_then(|p| crate::app::tag_api::resolve(doc, tag, &p).ok().map(|f| (p, f)));
        let Some((path, (at, layout, f))) = found else {
            self.selected = None;
            crate::ui::interact::moved_field(tag, &old, None);
            return;
        };
        if self.cursor.field(s.address) && s.address != at + f.offset {
            self.cursor.choose(Place::Field(at + f.offset));
        }
        let moved = self.bytes.as_ref().is_some_and(|b| b.tag == tag && b.at == s.at);
        s.prefix = path.rfind('.').map_or_else(String::new, |dot| path[..=dot].to_owned());
        s.origin = doc.element_origin(tag, at).ok();
        crate::ui::interact::moved_field(tag, &old, Some(&path));
        (s.at, s.address, s.layout, s.path, s.shape) = (at, at + f.offset, layout.clone(), path, rev);
        if moved {
            self.bytes = Some(Element { tag, at, layout });
        }
    }

    /// The selected row of `tag`, built as the panel draws it.
    pub fn selected_row(&self, doc: &TagDoc, tag: TagId) -> Option<Row<'_>> {
        let s = self.selected.as_ref().filter(|s| s.tag == tag)?;
        row::rows(doc, tag, s.at, &s.layout, &self.context(&s.prefix))
            .into_iter()
            .find(|r| r.address == s.address)
    }
}

/// `path` (`parts[1].bones[0].name`) with the index it holds in the list
/// whose `(count, address)` pair is at `pair` moved as `op` moved that
/// element; `None` when `op` removed it. Read after `op`: the steps before
/// the list's are as they were, so its pair is found from them.
pub(crate) fn shifted_path(doc: &TagDoc, tag: TagId, path: &str, pair: u32, op: &ListChange) -> Option<String> {
    let mut out: Vec<String> = Vec::new();
    for step in path.split('.') {
        let indexed = step
            .strip_suffix(']')
            .and_then(|s| s.split_once('['))
            .and_then(|(name, i)| Some((name, i.parse::<u32>().ok()?)));
        let Some((name, k)) = indexed else {
            out.push(step.to_owned());
            continue;
        };
        let list = if out.is_empty() { name.to_owned() } else { format!("{}.{name}", out.join(".")) };
        let here = crate::app::tag_api::resolve(doc, tag, &list).ok().map(|(at, _, f)| at + f.offset);
        let k = match op {
            _ if here != Some(pair) => k,
            ListChange::Op(op) => shifted_index(k, op)?,
            ListChange::Order(order) => order.iter().position(|&from| from == k)? as u32,
        };
        out.push(format!("{name}[{k}]"));
    }
    Some(out.join("."))
}

/// `path` with the index it holds in its last list moved to the element
/// of that list that lay at `origin` in the loaded file
/// (`TagDoc::element_origin`): where an undo, a redo or a load put the
/// element the path held. A path with no list is the root's, which stays.
/// `None` when the element was a new one (`origin` none) or no element of
/// the list now has that origin: the selection needs a new pick.
pub(crate) fn refound_path(doc: &TagDoc, tag: TagId, path: &str, origin: Option<u32>) -> Option<String> {
    let Some((list, rest)) = path.rsplit_once('[') else {
        return Some(path.to_owned());
    };
    let origin = origin?;
    let (_, field) = rest.split_once(']')?;
    let (at, _, f) = crate::app::tag_api::resolve(doc, tag, list).ok()?;
    let Kind::Block(child) = &f.kind else { return None };
    let (n, first) = doc.block(tag, at + f.offset, child)?;
    (0..n)
        .find(|&i| doc.element_origin(tag, first + i * child.size) == Ok(origin))
        .map(|i| format!("{list}[{i}]{field}"))
}

/// Where element `k` of a list is after `op`; `None` when `op` removed it.
fn shifted_index(k: u32, op: &BlockOp) -> Option<u32> {
    match *op {
        BlockOp::Add => Some(k),
        BlockOp::Insert(i) => Some(if k >= i { k + 1 } else { k }),
        BlockOp::Duplicate(i) => Some(if k > i { k + 1 } else { k }),
        BlockOp::Remove(i) if k == i => None,
        BlockOp::Remove(i) => Some(if k > i { k - 1 } else { k }),
        BlockOp::Clear => None,
    }
}

/// Width of the change bar's lead column, in points ([`sheet::LEAD`]).
const DOT: f32 = sheet::LEAD;
/// The width of a string ID's text box and its suggestion list, in
/// points: an M control ([`sheet::M`]).
const TEXT_BOX: f32 = sheet::M;
/// The empty lists an element has before the form folds them behind
/// **Show empty (n)**.
const EMPTY_FOLD: usize = 3;
/// The gap between the boxes of a run.
const RUN_GAP: f32 = sheet::GAP;
const RUN_MIN: f32 = 64.0;

/// Keep long arrays within the value column, including fields whose
/// bytes fail the fixed-text check. Each new line starts at the same x.
fn run_layout(count: usize, width: f32) -> (usize, f32) {
    let columns = ((width + RUN_GAP) / (RUN_MIN + RUN_GAP)).floor() as usize;
    let columns = columns.clamp(1, count.max(1));
    let each = (width - RUN_GAP * (columns - 1) as f32) / columns as f32;
    (columns, each.max(1.0))
}

/// A field's control width on the Sheet grid ([`sheet::Size`]): a number
/// is S ([`sheet::S`], 96); a choice, text, a name, a colour, a range
/// and a vector of up to three are M ([`sheet::VALUE`], 280); a reference,
/// switches, a longer run and internal words are L ([`sheet::WIDE`], 560).
fn size_of(f: &Field) -> sheet::Size {
    use sheet::Size;
    if colour::form(f).is_some() {
        return Size::M;
    }
    match &f.kind {
        Kind::Int { count: 0 | 1, .. } | Kind::Float { count: 0 | 1, .. } | Kind::Word | Kind::Unknown { .. } => Size::S,
        Kind::Int { count: 2 | 3, .. } | Kind::Float { count: 2 | 3, .. } | Kind::Enum { .. } | Kind::Text { .. } | Kind::StringId => Size::M,
        _ => Size::L,
    }
}

/// Keep the choice stable as its value changes. An unknown current value
/// needs room too. Stop measuring once the column is full.
fn choice_width(values: &[String], shown: &str, room: f32, measure: impl Fn(&str) -> f32) -> f32 {
    let mut width = measure(shown) + theme::FIELD_TRAIL_SPACE;
    for (i, name) in values.iter().enumerate() {
        if width >= room {
            return room;
        }
        if row::is_name(name) {
            width = width.max(measure(&row::choice_text(values, i as u32)) + theme::FIELD_TRAIL_SPACE);
        }
    }
    width.ceil().min(room)
}

/// Whether the row is a list with no elements.
fn empty_list(r: &Row) -> bool {
    matches!(r.field.kind, Kind::Block(_)) && r.list.is_some_and(|l| l.count == 0)
}
/// Space between a widget and its unit or chip, in points.
const GAP: f32 = sheet::GAP;
/// The button that picks how an unnamed value is shown.
const SHOW_AS: &str = "Show as";
/// Bytes of a data reference shown and editable as hex.
const DATA_SHOWN: u32 = 4096;
/// Elements a list has before it gets a filter box.
const FILTER_AFTER: u32 = 12;
/// The title a list's element row keeps beside its commands (or its whole
/// width, when shorter) before they go behind **More**.
const ELEMENT_TITLE_MIN: f32 = 120.0;

/// The room an element row's title has after its fold arrow, out of
/// `room`: beside commands `ops` wide (with their gap) while the title keeps
/// its `title` width or [`ELEMENT_TITLE_MIN`], whichever is less (`Ok`),
/// else beside **More**, `more` wide (`Err`).
fn element_title_room(room: f32, title: f32, ops: f32, more: f32) -> Result<f32, f32> {
    if room - ops >= title.min(ELEMENT_TITLE_MIN) {
        Ok(room - ops)
    } else {
        Err((room - more).max(1.0))
    }
}

/// Draw the element at `path` (per step, a block field's offset and the
/// element index) of `tag`'s root: every field, editable where the tag
/// may be written. The empty path is the root.
pub fn panel(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &[(u32, u32)],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    panel_with_marks(
        ui,
        doc,
        tag,
        path,
        st,
        actions,
        PanelRoot::Element,
        &mut |_, _| {},
    );
}

/// The Tags panel can jump to Scene for the scenario it edits.
pub fn tag_panel(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    scene: Option<&Scenario>,
    st: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    panel_with_marks(
        ui,
        doc,
        tag,
        &[],
        st,
        actions,
        PanelRoot::Tags(scene),
        &mut |_, _| {},
    );
}

/// The root panel in the inspector, with reference buttons that keep the
/// placement selection and remember the source field.
pub fn inspector_panel(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    trail: &[TagId],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    panel_with_marks(
        ui,
        doc,
        tag,
        &[],
        st,
        actions,
        PanelRoot::Inspector(trail),
        &mut |_, _| {},
    );
}

pub(crate) enum PanelRoot<'a> {
    /// The Tags tool: the one-page form ([`form`]).
    Tags(Option<&'a Scenario>),
    Inspector(&'a [TagId]),
    /// A tool's own panel over one element ([`panel`]).
    Element,
}

/// The root of `tag` showing only the root fields named in `only` (by
/// their definition names, drawn in the layout's order, every other root
/// field and the Unnamed fields group left out): a tool's panel of the
/// fields that matter up front, edited as [`panel`] edits (the inspector's
/// Sky panel, docs/apps/studio/light-lens.md, "Sky, clouds and sun in the
/// viewport"). A list among them opens its elements whole.
pub fn panel_only(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    only: &'static [&'static str],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
) {
    panel_inner(ui, doc, tag, &[], st, actions, PanelRoot::Element, &mut |_, _| {}, Some(only));
}

/// The panel gives its caller each field address just after the widget is drawn.
pub(crate) fn panel_with_marks(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &[(u32, u32)],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
    root: PanelRoot<'_>,
    mark_field: &mut dyn FnMut(TagId, u32),
) {
    panel_inner(ui, doc, tag, path, st, actions, root, mark_field, None);
}

#[allow(clippy::too_many_arguments)]
fn panel_inner(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &[(u32, u32)],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
    root: PanelRoot<'_>,
    mark_field: &mut dyn FnMut(TagId, u32),
    only: Option<&'static [&'static str]>,
) {
    st.drawn.clear();
    st.drawn_y.clear();
    st.expandable = None;
    st.keep_selection(doc);
    let Some((at, layout)) = doc.resolve(tag, path) else {
        ui.text_disabled("Nothing to show: the element is not in the map's metadata.");
        return;
    };
    let (trail, scene, form) = match root {
        PanelRoot::Tags(scene) => (None, scene, true),
        PanelRoot::Inspector(trail) => (Some(trail), None, false),
        PanelRoot::Element => (None, None, false),
    };
    let mut cx = Cx {
        ui,
        doc,
        tag,
        st,
        actions,
        trail,
        scene,
        mark_field,
        prefix: element_prefix(doc, tag, path),
        trailing: 0.0,
        form_width: ui.content_region_avail()[0],
        body_x: ui.cursor_screen_pos()[0],
        jump_y: None,
        ops_right: 0.0,
        scope: Vec::new(),
        form,
        only,
        row: None,
        math_asked: None,
    };
    let _id = ui.push_id(tag.0 as usize);
    if form {
        cx.st.begin_rows(ui, tag);
        cx.form_head(&layout);
        let _density = theme::density(ui, theme::Density::Form);
        cx.element(at, &layout);
        cx.st.cursor.finish();
        if let Some(y) = cx.jump_y {
            ui.set_scroll_from_pos_y(y - ui.window_pos()[1], 0.5);
        }
    } else {
        // Embedded panels keep their own density.
        let [x, y] = crate::theme::space().item_spacing;
        let _spacing = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([x, (y - 1.0).max(1.0)]));
        cx.element(at, &layout);
    }
    picker::draw(ui, doc, st, actions);
    curve::draw(ui, doc, st, actions);
    colour::draw(ui, doc, st, actions);
    paste::draw(ui, doc, tag, st, actions);
}

/// The `tag.set` path of the element at `path` with its trailing dot
/// (`parts[1].`); empty for the root.
fn element_prefix(doc: &TagDoc, tag: TagId, path: &[(u32, u32)]) -> String {
    let mut out = String::new();
    let Some(mut layout) = doc.layout(tag).cloned() else {
        return out;
    };
    for &(offset, index) in path {
        let Some(f) = layout.field_at(offset) else {
            break;
        };
        out.push_str(&format!("{}[{index}].", f.name));
        let Kind::Block(child) = &f.kind else {
            break;
        };
        let child = child.clone();
        layout = child;
    }
    out
}

struct Cx<'a, 'm> {
    ui: &'a Ui,
    doc: &'a TagDoc,
    tag: TagId,
    st: &'a mut PanelState,
    actions: &'a mut Vec<Action>,
    trail: Option<&'a [TagId]>,
    scene: Option<&'a Scenario>,
    prefix: String,
    mark_field: &'m mut dyn FnMut(TagId, u32),
    /// Width kept after the current row's widget for its chip and **Show
    /// as**.
    trailing: f32,
    /// Measured once outside the sections. An element's indent comes out
    /// of its label column, never out of the control's left edge.
    form_width: f32,
    body_x: f32,
    /// A target in a section scrolls the outer form.
    jump_y: Option<f32>,
    /// The screen x a list row's commands end by ([`Cx::op_line`]).
    ops_right: f32,
    /// The open elements the rows drawn now are inside, outermost first
    /// ([`hierarchy::step`]).
    scope: Vec<String>,
    /// Lists are drawn as the form's bars ([`block_bar`]); a reference
    /// row has **Import...**.
    form: bool,
    /// The root fields drawn, by name ([`panel_only`]); taken by the root
    /// element, so the elements of a list among them show whole.
    only: Option<&'static [&'static str]>,
    /// The Sheet row being drawn ([`Cx::label`] to [`Cx::tail`]).
    row: Option<RowAt>,
    /// The row menu asked for a float run's math popover (by field
    /// address): the run opens it when it draws.
    math_asked: Option<u32>,
}

/// Where the Sheet row being drawn stands: its start and top in screen
/// points (and its start in window points), its grid, where its control
/// went, the control line's top and the row's change mark.
#[derive(Clone, Copy, Debug)]
struct RowAt {
    x: f32,
    top: f32,
    wx: f32,
    grid: sheet::Grid,
    place: sheet::Place,
    control_y: f32,
    mark: sheet::Mark,
    /// Brighten the menu under the pointer, when selected or while open.
    hot: bool,
}

fn key(address: u32) -> u64 {
    0x7461_6700_0000_0000 | u64::from(address)
}

/// The field panel's byte write, with the drag's merge key.
pub(crate) fn write_action(tag: TagId, address: u32, bytes: Vec<u8>, label: &str) -> Action {
    Action::Tag(TagAction::Write(TagWrite {
        tag,
        address,
        bytes,
        label: label.to_owned(),
        merge: Some(key(address)),
    }))
}

pub(crate) fn reference_action(trail: Option<&[TagId]>, prefix: &str, field: &str, tag: TagId) -> Action {
    match trail {
        Some(trail) => Action::Navigate(NavAction::Follow {
            from: trail.to_vec(),
            path: format!("{prefix}{field}"),
            tag,
        }),
        None => Action::Tag(TagAction::Select(tag)),
    }
}

/// Where a reference row's **Open** goes. In the inspector, along its
/// trail with Back to the field ([`reference_action`]); anywhere else, the
/// target's tab through the one resolver ([`App::go`] with its page key
/// `tag:<group>:<path>`), as every other link to the tag opens it. A
/// browsed map's tag opens no tab: it is shown in place.
pub(crate) fn reference_jump(
    doc: &TagDoc,
    trail: Option<&[TagId]>,
    prefix: &str,
    field: &str,
    target: TagId,
    browsing: bool,
) -> Action {
    match doc.tag(target) {
        Some(t) if trail.is_none() && !browsing => {
            Action::Go(Dest::Key(format!("tag:{}:{}", group_text(t.group), t.name)))
        }
        _ => reference_action(trail, prefix, field, target),
    }
}

/// A small command button: off with `why` as its tooltip, else on with
/// `tip`. Whether it was pressed.
fn command(ui: &Ui, label: &str, why: Option<&'static str>, tip: &str) -> bool {
    let clicked = {
        let _off = theme::off(ui, why);
        {
            let (text, id) = label.split_once("##").unwrap_or((label, label));
            crate::ui::controls::ghost(ui, text, id)
        }
    };
    if why.is_none() && ui.is_item_hovered() {
        ui.set_item_tooltip(tip);
    }
    clicked
}

fn le(b: &[u8], at: usize, n: usize) -> u64 {
    let mut v = 0u64;
    for k in (0..n).rev() {
        v = v << 8 | u64::from(b[at + k]);
    }
    v
}

fn sign(v: u64, bytes: usize) -> i64 {
    let shift = 64 - 8 * bytes as u32;
    ((v << shift) as i64) >> shift
}

fn group_text(g: FourCC) -> String {
    tags::defs::fourcc_text(g)
}

/// How an unnamed value is shown: the kept choice for `key`
/// ([`show_as_key`]), else as its bits suggest. Decimal needs four bytes.
pub fn shown_as(settings: &Settings, key: &str, f: &Field, v: u32) -> View {
    let len = f.kind.width();
    match settings.show_as.get(key).copied() {
        Some(View::Float) if len != 4 => View::Int,
        Some(view) => view,
        None if len == 4 => guess(v),
        None => View::Int,
    }
}

/// The guessed view of an unnamed word: a float when its bits read as an
/// ordinary float (or zero), an integer when small, else hex.
pub fn guess(v: u32) -> View {
    let f = f32::from_bits(v);
    if v == 0 {
        View::Int
    } else if f.is_finite() && (1e-4..1e7).contains(&f.abs()) {
        View::Float
    } else if v < 0x10000 || (v as i32) > -0x10000 && (v as i32) < 0 {
        View::Int
    } else {
        View::Hex
    }
}

impl<'a> Cx<'a, '_> {
    /// A row whose widget is a tree node (a list, data): the change bar,
    /// the node labelled in words, then its summary, unit and chip, the
    /// summary at the controls' x ([`Cx::node_lead`]). `open` opens it
    /// this frame (a search hit inside it): asked straight before the tree
    /// node, as the change bar's spacer would take the request.
    fn node(
        &mut self,
        at: u32,
        layout: &Arc<Layout>,
        r: &Row,
        id: String,
        open: bool,
    ) -> Option<TreeNodeToken<'a>> {
        let ui = self.ui;
        hierarchy::row_backdrop(ui, self.is_selected(r));
        let grid = self.grid(VALUE_MIN);
        let [x, y] = ui.cursor_screen_pos();
        let hot = self.is_selected(r) || ui.is_mouse_hovering_rect([x, y], [x + grid.avail, y + theme::control_h()]);
        self.reset_button(r, [x + grid.reset_x, y]);
        if sheet::menu(ui, "##row-more", [x + grid.menu_x, y], hot) || self.row_key(r, "menu") {
            controls::open_popup_below(ui, "##row-menu");
        }
        self.row_menu(at, layout, r);
        self.dot(r);
        let mut lead = self.node_lead(grid, DOT);
        lead.stop = lead.stop.min(x + grid.reset_x - GAP);
        lead.room = lead.room.min((lead.stop - x - DOT - ui.frame_height()).max(1.0));
        if open {
            ui.set_next_item_open(true);
        }
        if self.form && matches!(r.field.kind, Kind::Data) && self.st.cursor.field(r.address) {
            match self.st.cursor.key {
                Some("edit") => {
                    let id = ui.get_id(&id).raw();
                    // SAFETY: queue activation of the tree node on this UI thread.
                    unsafe { dear_imgui_rs::sys::igActivateItemByID(id) };
                }
                Some("left") => ui.set_next_item_open(false),
                Some("right") => ui.set_next_item_open(true),
                _ => {}
            }
        }
        let node = tree_row(ui, &lead, &id, &r.label, None);
        self.hover(at, layout, r);
        if let Some(summary) = &r.summary {
            lead.to_summary(ui);
            let room = (x + grid.reset_x - GAP - ui.cursor_screen_pos()[0]).max(1.0);
            if matches!(r.field.kind, Kind::Data) {
                let width = room.min(sheet::WIDE);
                let preview = self.doc.pair(self.tag, r.address).and_then(|(n, address)| {
                    self.doc.read(self.tag, address, n.min(4)).map(|b| {
                        let more = if n > 4 { " …" } else { "" };
                        format!("{}{more}", hex(&b).to_ascii_uppercase())
                    })
                }).unwrap_or_default();
                let view = if summary == "0 bytes" {
                    theme::field_button_faint(ui, "data-view", summary, theme::Trail::View, width)
                } else {
                    theme::field_preview(ui, "data-view", summary, &preview, width, 0.0, theme::Trail::View)
                };
                ui.set_item_tooltip("Show in Bytes");
                if view {
                    self.select(at, layout, r);
                    self.st.open_bytes.set(true);
                }
            } else {
                let ink = if r.list.is_some_and(|l| l.count == 0) { theme::unset_ink() } else { theme::TEXT };
                ui.text_colored(ink, controls::fit_text(ui, summary, room));
            }
            self.hover(at, layout, r);
        }
        self.tail(r);
        if matches!(r.field.kind, Kind::Data) && self.st.settings.compare != Compare::Off {
            let disc = self.st.settings.compare == Compare::Disc;
            let value = row::baseline(self.doc, self.tag, at, r.field, disc).unwrap_or_else(|| "–".to_owned());
            ui.set_cursor_pos_x(lead.value_x);
            let _caption = theme::push_caption(ui);
            ui.text_colored(theme::FAINT, format!("was {value}"));
        }
        node
    }
}

/// Node labels clip to the grid. Their summary follows the other values.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NodeLead {
    beside: bool,
    /// The label's room after its fold arrow.
    room: f32,
    /// The screen x the label is clipped at.
    stop: f32,
    /// The window x the summary starts at.
    value_x: f32,
}

/// The narrowest a value or summary is beside its label: the kit's
/// field row's ([`controls::FieldPlace`]).
const VALUE_MIN: f32 = 120.0;

impl NodeLead {
    /// A node row from window x `lead` (screen x `screen`) with `avail`
    /// points and a fold arrow `arrow` wide, in a
    /// label column `column` wide.
    fn measured(lead: f32, screen: f32, avail: f32, arrow: f32, stacked: bool, column: f32) -> Self {
        let beside = !stacked && column > arrow + GAP && avail - column >= VALUE_MIN;
        if beside {
            Self { beside, room: column - arrow - GAP, stop: screen + column - GAP, value_x: lead + column }
        } else {
            Self { beside, room: (avail - arrow).max(1.0), stop: screen + avail, value_x: lead }
        }
    }

    /// After the node: the cursor where its summary starts.
    fn to_summary(&self, ui: &Ui) {
        if self.beside {
            ui.same_line_with_pos(self.value_x);
        } else {
            ui.set_cursor_pos_x(self.value_x);
        }
    }
}

/// A tree node labelled `label` as `lead` places it, in `ink` (the
/// labels' dim when `None`): cut to its room only where the row is
/// narrower than the label, and then whole on hover.
fn tree_row<'a>(ui: &'a Ui, lead: &NodeLead, id: &str, label: &str, ink: Option<[f32; 4]>) -> Option<TreeNodeToken<'a>> {
    let shown = crate::ui::controls::fit_text(ui, label, lead.room);
    let node = {
        let _clip = crate::theme::tree_label_clip(ui, lead.stop);
        let _ink = ink.map(crate::theme::tree_label_ink);
        crate::theme::tree_node(ui, id, label, dear_imgui_rs::TreeNodeFlags::empty())
    };
    if shown != label {
        ui.set_item_tooltip(label);
    }
    node
}

impl Cx<'_, '_> {
    fn write(&mut self, address: u32, bytes: Vec<u8>, label: &str) {
        if self.form {
            self.st.cursor.step(self.doc, self.tag, address, &bytes);
        }
        self.actions.push(write_action(self.tag, address, bytes, label));
    }

    /// After a widget: seal the edit when it ends (a committed typing, or
    /// a number box's scrub, `theme::number_settled`).
    fn after(&mut self) {
        if self.ui.is_item_deactivated_after_edit() || theme::number_settled() {
            self.actions.push(Action::Tag(TagAction::Seal));
        }
    }

    fn element(&mut self, at: u32, layout: &Arc<Layout>) {
        let only = self.only.take();
        let shown = row::rows(
            self.doc,
            self.tag,
            at,
            layout,
            &self.st.context(&self.prefix),
        );
        let (mut named, mut unnamed) = row::split(&shown);
        if let Some(only) = only {
            named.retain(|r| only.contains(&r.field.name.as_str()));
            unnamed.clear();
        }
        if self.form && (self.scope.is_empty() || named.iter().any(|r| !r.field.section.is_empty())) {
            // Keep definition order within the two runs of each section.
            named.sort_by_key(|r| matches!(r.field.kind, Kind::Block(_)));
            if self.prefix.is_empty() {
                self.summary(at, layout, &named);
            }
            let own = named.iter().any(|r| r.field.section.is_empty());
            for section in crate::ui::tags::outline::section_order(&layout.fields, !self.st.storage_order) {
                let here: Vec<_> = named.iter().copied().filter(|r| r.field.section == section).collect();
                let foot: Vec<_> = unnamed.iter().copied().filter(|r| r.field.section == section).collect();
                if !here.is_empty() || !foot.is_empty() {
                    self.section(at, layout, &section, &here, &foot, own);
                }
            }
            return;
        }
        self.section_rows(at, layout, &named, &unnamed, false);
    }

    /// One root section per struct. Navigation into a folded layer opens
    /// that layer before drawing its target, including a nested list.
    fn section(&mut self, at: u32, layout: &Arc<Layout>, name: &str, named: &[&Row], foot: &[&Row], own: bool) {
        let ui = self.ui;
        let title = if name.is_empty() {
            self.doc.tag(self.tag).map_or_else(|| "Fields".to_owned(), |t| row::kind_name(self.doc, t.group))
        } else {
            row::section_label(self.doc, layout, name)
        };
        let key = (self.tag, at, name.to_owned());
        let target = named.iter().chain(foot).any(|r| {
            self.st.focus_target == Some((self.tag, r.address))
                || (self.st.has_field_focus(self.tag) && self.st.focus_blocks.contains(&r.address))
        });
        let changed = named.iter().chain(foot).filter(|r| r.edited || r.saved_edited).count();
        let mut open = target || self.st.sections.get(&key).copied().unwrap_or(!own || name.is_empty());
        let place = Place::Section(at, name.to_owned());
        let here = self.st.cursor.visit(place.clone());
        let keypress = self.st.cursor.key.filter(|_| here);
        match keypress {
            Some("left") => open = false,
            Some("right") => open = true,
            Some("edit") => open = !open,
            _ => {}
        }
        let section = sheet::Section {
            fields: named.len(),
            changed,
            menu_requested: keypress == Some("menu"),
            cursor: here && self.st.cursor.by_keys,
            reveal: here && self.st.cursor.moved,
        };
        let names: Vec<_> = named.iter().filter(|r| !matches!(r.field.kind, Kind::Block(_) | Kind::Data))
            .map(|r| r.field.name.clone()).collect();
        let mut clip = crate::ui::interact::fields_clip();
        if let Some(group) = &mut clip {
            group.fields.retain(|f| names.contains(&f.path));
        }
        let paste = self.doc.refusal(self.tag).or_else(||
            clip.as_ref().is_none_or(|g| g.fields.is_empty()).then_some("Copy matching fields first"));
        let can_reset = |r: &Row| r.edited && r.read_only.is_none() && !matches!(r.field.kind, Kind::Block(_) | Kind::Data);
        let reset = (!named.iter().chain(foot).any(|r| can_reset(r)))
            .then_some("No unsaved fields in this section");
        let mut command = None;
        let outer_x = self.body_x;
        let toggled = section.draw(ui, &format!("section-{at:x}-{name}"), &title, &mut open, || {
            for (label, why) in [
                ("Copy section", names.is_empty().then_some("No fields to copy")),
                ("Paste into section", paste),
                ("Reset section to saved", reset),
                ("Fold all others", (!layout.fields.iter().any(|f| f.section != name)).then_some("Only one section")),
                ("Show unnamed here", foot.is_empty().then_some("No unnamed fields")),
            ] {
                if theme::MenuEntry::new(label).why(why).show(ui) {
                    command = Some(label);
                }
            }
        }, || {
            self.body_x = ui.cursor_screen_pos()[0];
            if let Some(text) = form::note(layout, name) {
                form::note_box(ui, text);
            }
            self.section_rows(at, layout, named, foot, true);
        });
        self.body_x = outer_x;
        if toggled {
            self.st.cursor.choose(place.clone());
        }
        if self.st.cursor.here.as_ref() == Some(&place) && self.st.cursor.marked {
            self.st.help_line = format!("{title} · {} fields · {changed} changed", named.len());
        }
        match command {
            Some("Copy section") => self.copy_section(names),
            Some("Paste into section") => {
                if let Some(group) = clip {
                    crate::ui::interact::ask_review(self.tag, self.prefix.trim_end_matches('.').to_owned(), group);
                }
            }
            Some("Reset section to saved") => {
                for r in named.iter().chain(foot).filter(|r| can_reset(r)) {
                    if let Ok(Some(action)) = crate::app::tag_api::reset(self.doc, self.tag, &r.path) {
                        self.actions.push(Action::Tag(action));
                    }
                }
                self.actions.push(Action::Tag(TagAction::Seal));
            }
            Some("Fold all others") => {
                for other in crate::ui::tags::outline::section_order(&layout.fields, true) {
                    self.st.sections.insert((self.tag, at, other), false);
                }
                open = true;
            }
            Some("Show unnamed here") => {
                open = true;
                self.st.reveal_foot = foot.first().map(|r| (self.tag, r.address));
            }
            _ => {}
        }
        self.st.sections.insert(key, open);
    }

    fn copy_section(&mut self, names: Vec<String>) {
        self.actions.push(Action::Clipboard(crate::app::interact::ClipAction::Copy(
            crate::app::interact::Source::Fields {
                tag: self.tag,
                element: self.prefix.trim_end_matches('.').to_owned(),
                names,
            },
        )));
    }

    fn section_rows(&mut self, at: u32, layout: &Arc<Layout>, named: &[&Row], unnamed: &[&Row], root_section: bool) {
        let ui = self.ui;
        let empties: Vec<String> = named.iter().filter(|r| self.form && empty_list(r)).map(|r| r.label.clone()).collect();
        let key = (self.tag, named.first().map_or(at, |r| r.address));
        let fold = empties.len() >= EMPTY_FOLD;
        let hidden = fold
            && !self.st.show_empty.contains(&key)
            && !named.iter().any(|r| empty_list(r) && self.st.focus_target == Some((self.tag, r.address)));
        let mut section = String::new();
        // Lists and folds read as labels: dim, under the section titles.
        let _ink = theme::tree_label_ink(theme::DIM);
        let mut i = 0;
        while i < named.len() {
            let r = named[i];
            i += 1;
            if hidden && empty_list(r) {
                continue;
            }
            if !root_section && r.field.section != section {
                // Back to the element's own fields: a rule ends the
                // section above.
                if r.field.section.is_empty() {
                    crate::theme::section_gap(ui);
                    ui.separator();
                }
                section = r.field.section.clone();
                if !section.is_empty() {
                    // From the labels' x, past the change bar's column: the
                    // title, a hairline, the count and `⋯` on one centre
                    // line (design finding 35).
                    ui.indent_by(DOT);
                    let label = row::section_label(self.doc, layout, &section);
                    let rows = named.iter().filter(|row| row.field.section == section).count();
                    let _id = ui.push_id(r.field.offset as usize);
                    if sheet::section_head(ui, "##section-more", &label, rows) {
                        controls::open_popup_below(ui, "##section-menu");
                    }
                    if let Some(_menu) = controls::begin_popup_below(ui, "##section-menu") {
                        let names: Vec<_> = named.iter()
                            .filter(|row| row.field.section == section && !matches!(row.field.kind, Kind::Block(_) | Kind::Data))
                            .map(|row| row.field.name.clone()).collect();
                        if theme::MenuEntry::new("Copy section").why(names.is_empty().then_some("No fields to copy")).show(ui) {
                            self.copy_section(names.clone());
                        }
                        let mut clip = crate::ui::interact::fields_clip();
                        if let Some(group) = &mut clip {
                            group.fields.retain(|f| names.contains(&f.path));
                        }
                        let why = clip.as_ref().is_none_or(|g| g.fields.is_empty()).then_some("Copy matching fields first");
                        if theme::MenuEntry::new("Paste into section").why(why).show(ui) && let Some(group) = clip {
                            crate::ui::interact::ask_review(self.tag, self.prefix.trim_end_matches('.').to_owned(), group);
                        }
                    }
                    drop(_id);
                    ui.unindent_by(DOT);
                    if let Some(text) = form::note(layout, &section) {
                        form::note_box(ui, text);
                    }
                }
            }
            self.draw_row(at, layout, r);
        }
        if fold {
            self.empty_toggle(key, &empties, hidden);
        }
        if !unnamed.is_empty() {
            self.unnamed(at, layout, unnamed, named.is_empty());
        }
    }

    fn grid(&self, minimum: f32) -> sheet::Grid {
        let inset = (self.ui.cursor_screen_pos()[0] - self.body_x).max(0.0);
        sheet::Grid::inset(self.ui.content_region_avail()[0], self.form_width, inset, minimum)
    }

    fn node_lead(&self, grid: sheet::Grid, gutter: f32) -> NodeLead {
        let ui = self.ui;
        NodeLead::measured(
            ui.cursor_pos()[0],
            ui.cursor_screen_pos()[0],
            ui.content_region_avail()[0],
            ui.frame_height(),
            grid.stacked,
            grid.control_x - gutter,
        )
    }

    /// The line that shows or hides an element's empty lists
    /// (`empties`, their labels): **Show empty (n)**, or **Hide empty (n)**
    /// under them.
    fn empty_toggle(&mut self, key: (TagId, u32), empties: &[String], hidden: bool) {
        let ui = self.ui;
        let n = empties.len();
        let label = if hidden { format!("Show empty ({n})") } else { format!("Hide empty ({n})") };
        ui.indent_by(DOT);
        let clicked = crate::ui::controls::ghost(ui, &label, &format!("empty-lists-{:x}", key.1));
        if ui.is_item_hovered() {
            let mut names = empties.iter().take(16).cloned().collect::<Vec<_>>().join(", ");
            if n > 16 {
                names.push_str(&format!(" and {} more", n - 16));
            }
            ui.set_item_tooltip(format!("Lists with no elements: {names}"));
        }
        ui.unindent_by(DOT);
        if clicked {
            if hidden {
                self.st.show_empty.insert(key);
            } else {
                self.st.show_empty.remove(&key);
            }
        }
    }

    fn draw_row(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        let ui = self.ui;
        let focused = self.st.focus_target == Some((self.tag, r.address));
        let _id = ui.push_id(r.field.offset as usize);
        if self.form {
            let here = self.st.cursor.visit(Place::Field(r.address));
            if focused || (here && self.st.cursor.moved) {
                self.select(at, layout, r);
            }
            if here && self.st.cursor.moved {
                self.st.cursor.moved = false;
                let y = ui.cursor_screen_pos()[1];
                let top = ui.window_pos()[1];
                if y < top || y + theme::control_h() > top + ui.window_size()[1] {
                    self.jump_y = Some(y);
                }
            }
        }
        let _selected = theme::field_row(self.is_selected(r));
        self.st.drawn.push(r.drawn());
        self.st.drawn_y.push(ui.cursor_screen_pos()[1]);
        let [x, y] = ui.cursor_screen_pos();
        let right = x + ui.content_region_avail()[0];
        self.field(at, layout, r);
        if !matches!(r.field.kind, Kind::Block(_)) {
            let bottom = ui.cursor_screen_pos()[1].max(y + theme::control_h());
            // A click reaches the row while another control is held or being
            // typed in: Dear ImGui's plain window hover is off then.
            let over = ui.is_window_hovered_with_flags(WindowHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
                && ui.is_mouse_hovering_rect([x, y], [right, bottom]);
            if self.form && over && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Left) {
                if !self.st.cursor.field(r.address) {
                    self.st.cursor.choose(Place::Field(r.address));
                }
            }
            if over && ui.is_mouse_clicked(dear_imgui_rs::MouseButton::Right) {
                self.select(at, layout, r);
                controls::open_popup_from(ui, "##row-menu", controls::popup_anchor::Rect {
                    min: [right - sheet::MENU, y], max: [right, y + sheet::MENU],
                });
            }
        }
        if self.form && self.st.cursor.field(r.address) {
            let bottom = if matches!(r.field.kind, Kind::Block(_)) {
                y + 30.0
            } else {
                (ui.cursor_screen_pos()[1] - theme::space().item_spacing[1]).max(y + theme::control_h())
            };
            // The outline comes with a key and goes with a click; the help
            // line stays for a row the pointer made current.
            if self.st.cursor.by_keys {
                cursor::ring(ui, [x, y], right, bottom);
            }
            if self.st.cursor.marked {
                self.st.help_line = self.help_body(at, r);
            }
        }
        (self.mark_field)(self.tag, r.address);
        if focused {
            if self.form {
                self.jump_y = Some(y);
            } else {
                ui.set_scroll_here_y(0.5);
            }
            self.st.clear_field_focus();
        }
    }

    /// The element's Unnamed fields group: folded, with what it holds,
    /// unless [`row::opens`] says otherwise. A changed or marked field
    /// opens it once, so it can be folded again.
    fn unnamed(&mut self, at: u32, layout: &Arc<Layout>, group: &[&Row], no_names: bool) {
        let ui = self.ui;
        let no_names = no_names && group.iter().any(|r| !row::storage(r));
        if no_names {
            ui.text_disabled(row::NO_NAMES);
        }
        let key = (self.tag, group[0].address);
        let focus = self
            .st
            .focus_target
            .filter(|(tag, _)| *tag == self.tag)
            .map(|(_, a)| a);
        let marked = group.iter().any(|r| r.edited || r.live.is_some());
        // The toggle, an element nothing names and a focus open it every
        // frame (row::opens with the marks left out).
        let forced = self.st.settings.unnamed || no_names
            || group.iter().any(|r| focus == Some(r.address));
        let reveal = self.st.reveal_foot == Some(key);
        if reveal {
            self.st.reveal_foot = None;
        }
        let open = forced || reveal || (marked && !self.st.auto_opened.contains(&key));
        if marked {
            self.st.auto_opened.insert(key);
        } else {
            self.st.auto_opened.remove(&key);
        }
        // Keep the footer's hit target inside the section and the rows it
        // reveals on the same grid as the named fields.
        if open {
            ui.set_next_item_open(true);
        }
        let full = hierarchy::foot(group);
        let mut lead = self.node_lead(self.grid(VALUE_MIN), 0.0);
        lead.room = (ui.content_region_avail()[0] - ui.frame_height()).max(1.0);
        lead.stop = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        let node = tree_row(ui, &lead, &format!("unnamed{at:x}"), &full, Some(theme::FAINT));
        let Some(_node) = node else { return };
        for r in group {
            self.draw_row(at, layout, r);
        }
    }

    /// The change bar's column of a node row (a list, data): the 2 pt bar
    /// in the row's mark ([`row::mark`]), then the cursor past the column.
    fn dot(&self, r: &Row) {
        let ui = self.ui;
        let x = ui.cursor_pos()[0];
        sheet::bar(ui, row::mark(r), ui.cursor_screen_pos(), ui.frame_height());
        ui.dummy([DOT, 0.0]);
        ui.same_line_with_pos(x + DOT);
    }

    /// Room to keep this control beside its label, before any live chip.
    /// Runs need at least two or three usable boxes. Text, previews and
    /// names share the minimum used for a node's value.
    fn minimum(&self, f: &Field, b: &[u8]) -> f32 {
        if let Some(form) = colour::form(f) {
            return colour::minimum(form);
        }
        match &f.kind {
            Kind::Enum { bytes, values } => choice::width(self.ui, values, le(b, 0, *bytes as usize) as u32),
            Kind::Flags { bytes, bits } => flags::minimum(*bytes, bits, self.form_width),
            Kind::TagRef { .. } | Kind::Datum { .. } => reference::minimum(self.ui, self.doc, &f.kind, b),
            Kind::Int { count, .. } | Kind::Float { count, .. } if *count > 1 => {
                let n = (*count).min(3) as f32;
                n * RUN_MIN + (n - 1.0) * RUN_GAP
            }
            _ if size_of(f) == sheet::Size::S => sheet::S,
            _ => VALUE_MIN,
        }
    }

    /// The row's lead on the Sheet grid ([`sheet::Grid`]): the label in
    /// its fixed column (a selectable: a click selects the row, a
    /// right-click opens its menu), cut to the column with its whole text
    /// as a tooltip, with `⋯` at the row's right edge,
    /// the menu bright while hovered or selected, then the
    /// cursor where the control goes ([`sheet::Grid::place`]), the next
    /// item's width the control's. A control that does not fit beside the
    /// label goes under it, and the label wraps over the row rather than
    /// being cut. [`Cx::tail`] ends the row with its chip and change bar.
    fn label(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, minimum: f32) {
        let ui = self.ui;
        let selected = self.is_selected(r);
        hierarchy::row_backdrop(ui, selected);
        let [x, top] = ui.cursor_screen_pos();
        let wx = ui.cursor_pos()[0];
        let avail = ui.content_region_avail()[0];
        let size = size_of(r.field);
        // Keep a live chip after a control that fills the column.
        let chip = if size == sheet::Size::L {
            r.chip.map_or(0.0, |chip| ui.calc_text_size(chip)[0] + 18.0 + GAP)
        } else {
            0.0
        };
        let grid = self.grid(minimum + chip);
        let mut place = grid.place(size);
        if matches!(r.field.kind, Kind::Enum { .. }) {
            place.w = place.w.min(minimum);
        }
        if chip > 0.0 {
            place.w = (place.w - chip).max(sheet::S.min(place.w));
        }
        // A run of two or three numbers (bounds, a point) is that many
        // boxes up to 88 pt wide, 8 pt apart.
        if let Kind::Int { count: k @ 2..=3, .. } | Kind::Float { count: k @ 2..=3, .. } = r.field.kind
            && colour::form(r.field).is_none()
        {
            let k = k as f32;
            place.w = place.w.min(k * 88.0 + (k - 1.0) * RUN_GAP);
        }
        let bright = selected || r.edited || r.saved_edited;
        let ink = if bright { theme::TEXT } else { theme::DIM };
        // A selectable's rectangle takes half the item spacing above it:
        // a label over its control starts that much down, so it stays in
        // its own row (beside, the frame padding keeps it there).
        let lead_y = if place.under { (ui.clone_style().item_spacing()[1] * 0.5).floor() } else { 0.0 };
        ui.set_cursor_screen_pos([x + grid.label_x, top + lead_y]);
        let room = grid.label_room();
        let lines = if place.under {
            controls::wrap_value(&r.label, room, |s| ui.calc_text_size(s)[0])
        } else {
            vec![controls::fit_text(ui, &r.label, room)]
        };
        let cut = !place.under && lines[0] != r.label;
        {
            let _ink = ui.push_style_color(StyleColor::Text, ink);
            if !place.under {
                ui.align_text_to_frame_padding();
            }
            if lines.len() == 1 && !cut {
                ui.selectable_config(format!("{}##label", r.label))
                    .selected(selected)
                    .size([room, 0.0])
                    .build();
            } else {
                // A cut or wrapped label: one selectable over its lines,
                // which keeps the whole label as its id.
                let [lx, ly] = ui.cursor_screen_pos();
                let line = ui.text_line_height();
                let pad = if place.under { 0.0 } else { theme::space().frame_padding[1] };
                ui.selectable_config(format!("###label-{}", r.label))
                    .selected(selected)
                    .size([room, lines.len() as f32 * line])
                    .build();
                let ink = theme::faded(ink, ui.clone_style().alpha());
                let dl = ui.get_window_draw_list();
                for (i, l) in lines.iter().enumerate() {
                    dl.add_text([lx, ly + pad + i as f32 * line], ink, l);
                }
            }
        }
        if cut && ui.is_item_hovered() {
            ui.set_item_tooltip(&r.label);
        }
        if ui.is_item_clicked() {
            self.click(at, layout, r);
        }
        let below = ui.cursor_screen_pos()[1];
        // Brighten the menu while the row is hot:
        // hovered, selected or with its menu open.
        let control_y = if place.under { below.max(top + theme::control_h()) } else { top };
        let hot = selected
            || (ui.is_window_hovered() && ui.is_mouse_hovering_rect([x, top], [x + avail, control_y + theme::control_h()]))
            || ui.is_popup_open("##row-menu");
        self.reset_button(r, [x + grid.reset_x, top]);
        if sheet::menu(ui, "##row-more", [x + grid.menu_x, top], hot) || self.row_key(r, "menu") {
            self.select(at, layout, r);
            crate::ui::controls::open_popup_below(ui, "##row-menu");
        }
        self.row_menu(at, layout, r);
        ui.set_cursor_screen_pos([x + place.x, control_y]);
        self.trailing = (ui.content_region_avail()[0] - place.w).max(0.0);
        self.row = Some(RowAt { x, top, wx, grid, place, control_y, mark: row::mark(r), hot });
        ui.set_next_item_width(place.w);
    }

    /// The width of the row's control: its place on the grid
    /// ([`Cx::label`]); outside a Sheet row, what is left before the chip.
    fn value_width(&self, _r: &Row) -> f32 {
        match self.row {
            Some(row) => row.place.w,
            None => (self.ui.content_region_avail()[0] - self.trailing).max(1.0),
        }
    }

    /// After the control, draw the live chip and change bar. Only tree
    /// nodes have a suffix outside the well.
    fn tail(&mut self, r: &Row) {
        let ui = self.ui;
        let row = self.row.take();
        if row.is_none() && let Some(unit) = row::suffix(r.field) {
            ui.same_line();
            ui.text_disabled(unit);
        }
        if let Some(chip) = r.chip
            && row.is_none_or(|p| ui.item_rect_max()[0] + GAP + ui.calc_text_size(chip)[0] + 18.0 <= p.x + p.grid.reset_x)
        {
            ui.same_line();
            let warn = r.effect == Effect::Reload || r.sending == Some(row::Sending::NotSent);
            let tone = if warn {
                LinkTone::Warn
            } else {
                LinkTone::View
            };
            theme::link_badge(ui, tone, chip);
            if ui.is_item_hovered() {
                match &r.live {
                    Some(live) => ui.tooltip_text(&live.text),
                    None => ui.tooltip_text(format!("{} {}", r.effect.sentence(), r.why)),
                }
            }
        }
        if let Some(row) = row {
            self.compared(r, row);
            let bottom = ui.item_rect_max()[1].max(row.control_y + theme::control_h());
            sheet::bar(ui, row.mark, [row.x, row.top], bottom - row.top);
        }
        self.trailing = 0.0;
    }

    /// One reset in the reserved slot, including when Compare is off.
    /// Package-only edits reset to disc. An unsaved value normally goes
    /// back to Saved, or to Disc when that is the comparison target.
    fn reset_button(&mut self, r: &Row, at: [f32; 2]) {
        if !(r.edited || r.saved_edited) || r.read_only.is_some() || matches!(r.field.kind, Kind::Block(_) | Kind::Data) {
            return;
        }
        let ui = self.ui;
        let back = ui.cursor_screen_pos();
        let disc = !r.edited || self.st.settings.compare == Compare::Disc;
        let tip = if disc { keys::tip("Reset to disc", "revert_disc") } else { keys::tip("Reset to saved", "revert") };
        let size = sheet::RESET.min(theme::control_h());
        ui.set_cursor_screen_pos(at);
        let id = format!("compare-revert-{:x}", r.address);
        if theme::icon_button_sized(ui, icon::UNDO, &id, &tip, false, size) {
            self.reset_row(r, disc);
        }
        ui.set_cursor_screen_pos(back);
    }

    fn reset_row(&mut self, r: &Row, disc: bool) {
        if r.read_only.is_none() {
            match crate::app::tag_api::reset_to(self.doc, self.tag, &r.path, disc) {
                Ok(Some(action)) => {
                    self.actions.push(Action::Tag(action));
                    self.actions.push(Action::Tag(TagAction::Seal));
                }
                Ok(None) => {}
                Err(why) => self.st.problem = Some(why),
            }
        }
    }

    /// Comparison text takes only space left after the value and chip.
    fn compared(&mut self, r: &Row, row: RowAt) {
        let compare = self.st.settings.compare;
        if compare == Compare::Off {
            return;
        }
        let ui = self.ui;
        let at = r.address - r.field.offset;
        let other = row::baseline(self.doc, self.tag, at, r.field, compare == Compare::Disc).unwrap_or_else(|| "–".into());
        let h = theme::control_h();
        let x = (row.place.x + row.place.w).max(ui.item_rect_max()[0] - row.x) + GAP;
        let text = format!("was {other}");
        let room = row.grid.reset_x - GAP - x;
        if room < 48.0 {
            ui.set_cursor_pos_x(row.wx + row.place.x);
            let _caption = theme::push_caption(ui);
            let shown = controls::fit_text(ui, &text, (row.grid.reset_x - row.place.x).max(1.0));
            ui.text_colored(theme::FAINT, &shown);
            if shown != text {
                ui.set_item_tooltip(&text);
            }
            return;
        }
        let shown = controls::fit_text(ui, &text, room - GAP);
        let y = (row.control_y + (h - ui.text_line_height()) * 0.5).round();
        ui.get_window_draw_list().add_text([row.x + x, y], theme::FAINT, &shown);
        if shown != text && ui.is_mouse_hovering_rect([row.x + x, row.control_y], [row.x + x + room, row.control_y + h]) {
            ui.tooltip_text(&text);
        }
    }

    /// A row's details in words: its type and offset, unit, description,
    /// why it is read-only, when a change takes effect and the evidence.
    /// A node row's tooltip; the pinned line says more ([`Cx::help_body`]).
    fn details(&self, r: &Row) -> String {
        let f = r.field;
        // A named field says its type; its offset is the Bytes tab's and the
        // status bar's. An unnamed one is known by its offset.
        let mut tip = if f.named { r.type_words.to_string() } else { format!("{} at +{:#x}", r.type_words, f.offset) };
        if let Some(unit) = r.unit {
            tip.push_str(&format!(", in {unit}"));
        }
        if !f.named {
            tip.push_str("\nNo definition names this field yet.");
        }
        if let Some(doc) = f.doc.as_deref().filter(|s| !s.is_empty()) {
            tip.push('\n');
            tip.push_str(doc);
        }
        if let Some(why) = r.read_only {
            tip.push('\n');
            tip.push_str(why);
        }
        if self.st.link.connected() {
            tip.push_str(&format!("\n{} {}", r.effect.sentence(), r.why));
        }
        if !f.meaning.is_empty() {
            tip.push('\n');
            tip.push_str(&f.meaning);
        }
        tip
    }

    /// The last item's details when it is hovered (a node row's; a Sheet
    /// row has the help line); a click on it selects the row.
    fn hover(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        let ui = self.ui;
        if !ui.is_item_hovered() {
            return;
        }
        if !self.form && self.row.is_none() {
            ui.set_item_tooltip(self.details(r));
        }
        if ui.is_item_clicked() {
            self.click(at, layout, r);
        }
    }

    /// Keep help in one place even for rows taller than the viewport.
    fn help_body(&self, at: u32, r: &Row) -> String {
        let f = r.field;
        let mut parts = Vec::new();
        if let Some(why) = r.read_only {
            parts.push(why.trim_end_matches('.').to_owned());
        }
        if let Some(text) = f.doc.as_deref().filter(|s| !s.is_empty()) {
            parts.push(text.replace(['\n', '\r'], " "));
        }
        parts.push(row::storage_words(&f.kind));
        if let Some(range) = crate::app::field_range::words(f) {
            parts.push(range);
        } else if let Some((lo, hi)) = row::int_range(&f.kind) {
            parts.push(format!("{} to {}", sheet::grouped(lo), sheet::grouped(hi)));
        }
        if let Some(default) = self.numeric_default(f) {
            parts.push(format!("default {default}"));
        }
        for (label, disc) in [("Disc", true), ("Saved", false)] {
            let value = row::baseline(self.doc, self.tag, at, f, disc).unwrap_or_else(|| "–".to_owned());
            parts.push(format!("{label} {value}"));
        }
        parts.join(" · ")
    }

    /// A click on the row's label: Cmd/Ctrl adds or drops the row from
    /// the rows picked for a group copy, Shift picks the rows from the
    /// last one picked; a plain click picks the row alone.
    fn click(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        use crate::ui::interact::{self as pick, Pick};
        let io = self.ui.io();
        let how = if io.key_shift() {
            Some(Pick::Range)
        } else if io.key_ctrl() || io.key_super() {
            Some(Pick::Toggle)
        } else {
            None
        };
        let pickable = |f: &Field| !matches!(f.kind, Kind::Block(_));
        match how {
            Some(how) if pickable(r.field) => {
                let order: Vec<String> = layout
                    .fields
                    .iter()
                    .filter(|f| pickable(f))
                    .map(|f| f.name.clone())
                    .collect();
                // The row last clicked alone is where a selection starts.
                let seed = self
                    .st
                    .selected
                    .as_ref()
                    .filter(|s| s.tag == self.tag && s.at == at)
                    .and_then(|s| layout.fields.iter().find(|f| at + f.offset == s.address))
                    .filter(|f| pickable(f))
                    .map(|f| f.name.clone());
                pick::pick_row(self.tag, &self.prefix, &r.field.name, how, &order, seed.as_deref());
            }
            Some(_) => {}
            None => pick::clear_rows(),
        }
        if how.is_none() {
            self.select(at, layout, r);
        }
    }

    /// The row's menu (`⋯`, or a right-click on its label): copy its value
    /// or its path; copy the picked rows, or this one, as a group, and paste
    /// a group copied before; reset to the saved or the disc value; view a
    /// float run another way; show the field in Bytes.
    fn row_menu(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        use crate::app::interact::{ClipAction, Source};
        use crate::ui::interact as pick;
        let ui = self.ui;
        let Some(_menu) = crate::ui::controls::begin_popup_below(ui, "##row-menu") else {
            return;
        };
        let f = r.field;
        if matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. }) {
            self.reference_menu(r);
        }
        if matches!(f.kind, Kind::Enum { .. })
            && theme::MenuEntry::new("Enter a number...##pick-number").why(r.read_only).show(ui)
        {
            self.open_picker(r, picker::What::Number);
        }
        if let Kind::Block(child) = &f.kind {
            // A list's row menu is the list's own: its commands and the
            // clipboard ones, together and in reach on a short menu.
            if let Some(list) = r.list {
                let shown = self.st.settings.form.element(self.tag, &r.path).min(list.count.saturating_sub(1));
                let b = form::buttons(self.doc, self.tag, r.address, child, shown, r.read_only);
                self.list_menu(r, &list, child, shown, b);
            }
            return;
        }
        if theme::MenuEntry::new("Copy value").icon(icon::COPY).key(&keys::keys("copy")).show(ui) {
            let value = row::value_text(self.doc, self.tag, at, f);
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Text(value))));
        }
        if theme::MenuEntry::new("Copy path").icon(icon::COPY).show(ui) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Text(r.path.clone()))));
        }
        let element = self.prefix.trim_end_matches('.').to_owned();
        let names = match pick::picked_rows() {
            Some(p) if p.tag == Some(self.tag) && p.prefix == self.prefix && p.names.contains(&f.name) => p.names,
            _ => vec![f.name.clone()],
        };
        let n = names.len();
        let copy_label = if n == 1 { "Copy field".to_owned() } else { format!("Copy {n} fields") };
        if theme::MenuEntry::new(&copy_label).icon(icon::COPY).show(ui) {
            self.actions.push(Action::Clipboard(ClipAction::Copy(Source::Fields {
                tag: self.tag,
                element: element.clone(),
                names,
            })));
        }
        let group = pick::fields_clip();
        let system = pick::system_text(ui);
        let empty = group.is_none() && !pick::value_clip() && system.as_deref().is_none_or(str::is_empty);
        let why = r.read_only.or(empty.then_some("Copy a value, field or section first"));
        if theme::MenuEntry::new("Paste").icon(icon::PLUS).key(&keys::keys("paste")).why(why).show(ui) {
            if let Some(group) = group {
                pick::ask_review(self.tag, element, group);
            } else {
                self.actions.push(Action::Clipboard(ClipAction::Paste {
                    to: crate::app::interact::PasteTo::Field { tag: self.tag, path: r.path.clone() },
                    system,
                }));
            }
        }
        ui.separator();
        for (label, key, disc) in [("Reset to saved", "revert", false), ("Reset to disc", "revert_disc", true)] {
            let reset = crate::app::tag_api::reset_to(self.doc, self.tag, &r.path, disc);
            let why = r.read_only.or(match &reset {
                Ok(Some(_)) => None,
                Ok(None) => Some("Already at this value"),
                Err(why) => Some(why.as_str()),
            });
            if theme::MenuEntry::new(label).icon(icon::UNDO).key(&keys::keys(key)).why(why).show(ui) {
                self.reset_row(r, disc);
            }
        }
        if matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. }) {
            self.reference_menu(r);
        }
        // A float run's other views, and its math popover.
        if let Kind::Float { count, .. } = f.kind
            && view_as::eligible(count as usize)
        {
            ui.separator();
            if let Some(_views) = ui.begin_menu("View as") {
                self.view_as_items(r.address, f, count as usize);
            }
        }
        if matches!(f.kind, Kind::Unknown { .. }) && theme::MenuEntry::new("Show as...").icon(icon::EYE).show(ui) {
            self.open_picker(r, picker::What::ShowAs);
        }
        ui.separator();
        if theme::MenuEntry::new("Show in Bytes").icon(icon::BINARY).show(ui) {
            self.select(at, layout, r);
            self.st.open_bytes.set(true);
        }
    }

    /// Select the row: the Bytes lens details it and shows its
    /// element's bytes.
    fn select(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        if self.form {
            self.st.cursor.choose(Place::Field(r.address));
        }
        // What Cmd+C, Cmd+X, Cmd+V and Cmd+D act on in a field panel.
        crate::ui::interact::pick_field(self.tag, &r.path, matches!(r.field.kind, Kind::Block(_)));
        self.st.selected = Some(Selected {
            tag: self.tag,
            at,
            layout: layout.clone(),
            address: r.address,
            prefix: self.prefix.clone(),
            path: r.path.clone(),
            shape: self.doc.shape_rev(),
            origin: self.doc.element_origin(self.tag, at).ok(),
        });
        self.st.bytes = Some(Element {
            tag: self.tag,
            at,
            layout: layout.clone(),
        });
    }

    fn is_selected(&self, r: &Row) -> bool {
        self.st
            .selected
            .as_ref()
            .is_some_and(|s| s.tag == self.tag && s.address == r.address)
            || crate::ui::interact::row_picked(self.tag, &self.prefix, &r.field.name)
    }

    /// Resolve the definition of the current list element, then the
    /// embedded struct. The registry records a range but not default=.
    fn numeric_default(&self, f: &Field) -> Option<f64> {
        let group = self.doc.tag(self.tag)?.group;
        let mut def = tags::defs::Defs::builtin().group(group)?;
        for part in self.prefix.trim_end_matches('.').split('.').filter(|p| !p.is_empty()) {
            def = def.child(part.split('[').next()?)?;
        }
        if !f.section.is_empty() {
            def = def.child(&f.section)?;
        }
        let text = def.field(&f.name)?.default.as_deref()?;
        match f.kind {
            Kind::Float { hint, .. } => {
                let v = text.parse::<f32>().ok()?;
                Some(f64::from(if hint == Hint::Angle { v.to_degrees() } else { v }))
            }
            _ => text.parse().ok(),
        }
    }

    fn field(&mut self, at: u32, layout: &Arc<Layout>, r: &Row) {
        let ui = self.ui;
        let f = r.field;
        let a = r.address;
        let w = f.kind.width();
        let Some(b) = self.doc.read(self.tag, a, w) else {
            ui.text_disabled(format!("{}: outside the tag's address space", r.label));
            return;
        };
        match &f.kind {
            Kind::Block(child) => return self.block(at, layout, r, child),
            Kind::Data => return self.data(at, layout, r, &b),
            _ => {}
        }
        // One group a row: the next row starts under the tallest of its
        // parts (a wrapped label, a control under it, a note), so no row
        // overlaps its neighbour (finding 17).
        let _row = ui.begin_group();
        self.label(at, layout, r, self.minimum(f, &b));
        if let Some(why) = f.storage_refusal() {
            let hex = b.iter().take(8).map(|v| format!("{v:02X}")).collect::<Vec<_>>().join(" ");
            let more = if b.len() > 8 { " …" } else { "" };
            let _mono = theme::push_code(ui);
            let text = controls::fit_text(ui, &format!("{hex}{more}"), self.value_width(r));
            ui.text_colored(theme::unset_ink(), text);
            ui.set_item_tooltip(format!("{why}  {} bytes", b.len()));
            self.tail(r);
            return;
        }
        self.field_key(r);
        let value_width = self.value_width(r);
        let default = self.numeric_default(f);
        let _numbers = theme::sheet_numbers(row::suffix(f), default);
        // A reference's Open works on a read-only tag, its Change says why
        // it does not. A read-only grid can still expand and filter.
        let is_ref = matches!(f.kind, Kind::TagRef { .. } | Kind::Datum { .. });
        let switches = matches!(f.kind, Kind::Flags { .. });
        let off = crate::theme::read_only(ui, r.read_only.is_some() && !is_ref && !switches);
        // A line under the control: an integer's refused input, a range
        // whose min is above its max.
        let mut note: Option<(String, [f32; 4])> = None;
        match &f.kind {
            // A colour field: its swatch, numbers and picker.
            _ if colour::form(f).is_some() => colour::row(self, r, &b),
            Kind::Text { len } => note = self.fixed_text(a, f, &b, *len, value_width),
            Kind::Int { bytes, signed, count } => {
                note = self.integers(a, f, &b, *bytes, *signed, *count, value_width);
            }
            Kind::Float { count, hint } => {
                note = self.float(a, f, &b, *count, *hint, value_width);
            }
            Kind::Enum { bytes, values } => {
                let current = le(&b, 0, *bytes as usize) as u32;
                note = self.choice(r, current, values, value_width, default);
            }
            Kind::Flags { bytes, bits } => self.flags(at, layout, r, &b, *bytes, bits, value_width),
            Kind::StringId => self.string_id(a, f, &b),
            // The id the row draws is the one `tag.reference` answers with.
            Kind::TagRef { groups } | Kind::Datum { groups } => {
                let id = reference::datum(&f.kind, &b).unwrap_or(u32::MAX);
                // A tag reference's kind word, which a missing tag's well names.
                let word = matches!(f.kind, Kind::TagRef { .. }).then(|| FourCC::from_u32(le(&b, 0, 4) as u32));
                note = self.reference(r, groups, id, word);
            }
            Kind::Word => {
                let mut v = le(&b, 0, 4);
                if crate::theme::number_hex(ui, "##v", &mut v, value_width, 4) {
                    self.write(a, (v as u32).to_le_bytes().to_vec(), &f.name);
                }
                self.after();
            }
            Kind::Raw | Kind::RawSize { .. } | Kind::Bsp => {
                let words: Vec<String> = (0..w as usize / 4)
                    .map(|i| format!("{:#010x}", le(&b, 4 * i, 4)))
                    .collect();
                let _mono = theme::push_code(ui);
                let ink = if b.iter().all(|v| *v == 0) { theme::unset_ink() } else { theme::TEXT };
                ui.text_colored(ink, controls::fit_text(ui, &words.join(" "), value_width));
            }
            Kind::Pad { .. } => {
                let _mono = theme::push_code(ui);
                ui.text_colored(theme::unset_ink(), controls::fit_text(ui, &hex(&b), value_width));
            }
            Kind::Unknown { len } => self.unknown(r, &b, *len),
            Kind::Block(_) | Kind::Data => unreachable!(),
        }
        drop(_numbers);
        if !is_ref && !switches {
            self.hover(at, layout, r);
        }
        off.end();
        // A value that cannot change here: a faint eye in the label column's
        // spare slot, with the reason on hover.
        if let (Some(why), Some(row)) = (r.read_only, self.row)
            && !is_ref
            && !switches
        {
            let h = theme::control_h();
            if !row.hot {
                let y = (row.top + (h - ui.text_line_height()) * 0.5).round();
                ui.get_window_draw_list().add_text([row.x + row.grid.help_x(), y], theme::FAINT, theme::icon::EYE);
            }
            let lo = [row.x + row.place.x, row.control_y];
            if ui.is_window_hovered() && ui.is_mouse_hovering_rect(lo, [lo[0] + row.place.w, lo[1] + h]) {
                ui.tooltip_text(why);
            }
        }
        // A stored value outside the definition's range (a retail value)
        // is kept as it is and said, amber, under the control.
        if note.is_none()
            && crate::app::field_range::of(f).is_some()
            && crate::app::field_range::outside(f, &crate::app::field_range::numbers(&crate::app::tag_api::value(self.doc, self.tag, at, f))).is_some()
        {
            let words = crate::app::field_range::words(f).unwrap_or_default();
            note = Some((format!("Outside its range ({words}): kept as it is."), theme::WARN));
        }
        let place = self.row;
        if self.form && place.is_some() {
            // A control the pointer edits (a number box enters typing on its
            // release, a frame after the click) keeps the row in edit while
            // it is active, so Tab and Escape are the row's.
            if self.st.cursor.field(a) {
                let typed = r.read_only.is_none()
                    && matches!(f.kind, Kind::Int { .. } | Kind::Float { .. } | Kind::Word | Kind::Unknown { .. }
                        | Kind::Text { .. } | Kind::StringId | Kind::Flags { .. })
                    && ui.is_item_active();
                let cursor = &mut self.st.cursor;
                if typed && !cursor.by_keys {
                    cursor.editing = true;
                    cursor.by_pointer = true;
                } else if cursor.by_pointer || (!cursor.by_keys && cursor.key.is_none()) {
                    // The pointer's edit ended with its control, and a key's
                    // edit ended with a click elsewhere.
                    cursor.editing = typed;
                    cursor.by_pointer = typed;
                }
            }
        }
        self.tail(r);
        if let (Some(row), Some((text, tone))) = (place, note) {
            let y = ui.cursor_screen_pos()[1];
            ui.set_cursor_screen_pos([row.x + row.place.x, y]);
            let _caption = theme::push_caption(ui);
            let _wrap = ui.push_text_wrap_pos(row.wx + row.grid.reset_x - GAP);
            ui.text_colored(tone, text);
        }
    }

    /// Open the pick dialog for the row's field.
    fn open_picker(&mut self, r: &Row, what: picker::What) {
        let group = self.doc.tag(self.tag).map_or(FourCC(*b"????"), |t| t.group);
        let kept = show_as_key(group, &self.prefix, r.field.offset);
        self.st.pick = Some(picker::Open::new(self.tag, r.address, r.field, &r.label, kept, what));
    }

    /// An integer run: a box each ([`sheet::integer`]) with its component
    /// letter inside, between the storage type's bounds. A fraction typed
    /// into one (`2.75`) is refused, never stored as `2`: the value stays
    /// and the row says why under itself (the note returned).
    #[allow(clippy::too_many_arguments)]
    fn integers(
        &mut self,
        a: u32,
        f: &Field,
        b: &[u8],
        bytes: u8,
        signed: bool,
        count: u32,
        width: f32,
    ) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let n = bytes as usize;
        let (lo, hi) = row::int_bounds(f).unwrap_or((i64::MIN, i64::MAX));
        let v: Vec<i64> = (0..count as usize)
            .map(|i| {
                let u = le(b, i * n, n);
                if signed { sign(u, n) } else { u as i64 }
            })
            .collect();
        let start = ui.cursor_pos()[0];
        let (columns, each) = run_layout(v.len(), width);
        let mut out = v.clone();
        let (mut changed, mut seal, mut refused) = (false, false, None);
        for (i, x) in v.iter().enumerate() {
            if i % columns != 0 {
                ui.same_line_with_spacing(0.0, RUN_GAP);
            } else if i > 0 {
                ui.set_cursor_pos_x(start);
            }
            let axis = row::axis(f, i);
            let got = sheet::integer(ui, &format!("##v{i}"), *x, each, 0.2, lo, hi, axis);
            if let Some(taken) = got.taken {
                out[i] = taken;
                changed = true;
            }
            if let (Some(axis), None) = (axis, &got.refused) {
                ui.set_item_tooltip(axis);
            }
            refused = refused.or(got.refused);
            seal |= ui.is_item_deactivated_after_edit() || theme::number_settled();
        }
        if changed {
            let mut bytes = Vec::with_capacity(b.len());
            for x in out {
                bytes.extend_from_slice(&x.to_le_bytes()[..n]);
            }
            self.write(a, bytes, &f.name);
        }
        if seal {
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        refused.map(|why| (why, theme::ERROR))
    }

    /// A fixed text field (`char[n]`): one box of its characters,
    /// written NUL padded when the typing ends. Text it cannot hold is
    /// refused under the box (the note returned) and nothing is written.
    fn fixed_text(&mut self, a: u32, f: &Field, b: &[u8], count: u32, width: f32) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let key = (self.tag, a);
        let current = tags::registry::text(b);
        let text = self.st.text.entry(key).or_insert_with(|| current.clone());
        // Keep the counter on this line. Reserve its space only while
        // editing, leaving the full column for the value at rest.
        let editing = theme::editing_input(ui, "##v");
        let reserve = if editing {
            (ui.calc_text_size(format!("{count} / {count}"))[0] + GAP).min(width * 0.5)
        } else {
            0.0
        };
        ui.set_next_item_width((width - reserve).max(1.0));
        let _hint = ui.push_style_color(StyleColor::TextDisabled, theme::unset_ink());
        let entered = theme::field_input(ui, "##v", || ui.input_text("##v", text).auto_select_all(true).hint("None").enter_returns_true(true).build());
        let active = ui.is_item_active();
        let edited = !ui.is_key_pressed(dear_imgui_rs::Key::Escape)
            && (entered || ui.is_item_deactivated_after_edit() || (active && ui.is_key_pressed(dear_imgui_rs::Key::Tab)));
        if edited && *text != current {
            match tags::registry::text_bytes(text, count) {
                Ok(bytes) => {
                    self.write(a, bytes, &f.name);
                    self.actions.push(Action::Tag(TagAction::Seal));
                }
                Err(why) => {
                    *text = current;
                    return Some((why, theme::ERROR));
                }
            }
        } else if active {
            if editing {
                let _caption = theme::push_caption(ui);
                let counter = format!("{} / {count}", text.len());
                ui.same_line_with_spacing(0.0, GAP);
                ui.text_colored(theme::DIM, controls::fit_text(ui, &counter, (reserve - GAP).max(1.0)));
            }
            return tags::registry::text_bytes(text, count).err().map(|why| (why, theme::ERROR));
        } else {
            // Follow undo and edits made elsewhere.
            *text = current;
        }
        None
    }

    /// A float run: a box each, trimmed at rest (an angle in degrees;
    /// stored in radians), its component letter inside (`X Y Z`, `min
    /// max`) and no colour bars. A run of 2 to 6 viewed another way
    /// (**View as** in the row menu) is its summary, which opens the math
    /// popover. A range whose min is above its max is saved as it is, with
    /// an amber note (the note returned).
    fn float(&mut self, a: u32, f: &Field, b: &[u8], count: u32, hint: Hint, width: f32) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let mut v: Vec<f32> = (0..count as usize)
            .map(|i| f32::from_bits(le(b, 4 * i, 4) as u32))
            .collect();
        let run = view_as::eligible(count as usize);
        let chosen = if run { self.chosen_view(f, count as usize) } else { None };
        let mut open_math = self.math_asked.take_if(|at| *at == a).is_some();
        let mut refused: Option<String> = None;
        if let Some(kind) = chosen {
            let text = view_as::summary(kind, &view_as::display(kind, &v, false));
            if theme::field_button(ui, "view-summary", &text, theme::Trail::None, width) {
                open_math = true;
            }
            ui.set_item_tooltip(format!("{text} · Click for the math tool"));
        } else {
            let degrees = hint == Hint::Angle;
            let precision = if degrees { 2 } else { 4 };
            // A drag moves by the field's own step (app/field_units.rs).
            let speed = self
                .doc
                .tag(self.tag)
                .and_then(|t| crate::app::field_units::guide(t.group, &format!("{}{}", self.prefix, f.name), f))
                .map_or(0.01, |g| g.step as f32);
            let start = ui.cursor_pos()[0];
            let (columns, each) = run_layout(v.len(), width);
            for (i, value) in v.iter_mut().enumerate() {
                if i % columns != 0 {
                    ui.same_line_with_spacing(0.0, RUN_GAP);
                } else if i > 0 {
                    ui.set_cursor_pos_x(start);
                }
                let axis = row::axis(f, i);
                let mut shown = if degrees { value.to_degrees() } else { *value };
                let was = shown;
                let changed = theme::number_f32_lettered(ui, &format!("##v-{i}"), &mut shown, each, speed, precision, axis)
                    // Degrees typed back as the box shows them are the radians
                    // stored, not their two places.
                    && !(degrees && format!("{was:.precision$}") == format!("{shown:.precision$}"));
                // A number outside the definition's range is refused, the
                // value kept (`app::field_range`).
                let stored = if degrees { shown.to_radians() } else { shown };
                let verdict = changed.then(|| match crate::app::field_range::outside(f, &[f64::from(stored)]) {
                    Some(x) => Err(format!(
                        "{x} is out of range: must be {}.",
                        crate::app::field_range::words(f).unwrap_or_default()
                    )),
                    None => Ok(()),
                });
                if verdict == Some(Ok(())) {
                    *value = stored;
                    // Keep the untouched components bit-exact.
                    let mut out = b.to_vec();
                    out[4 * i..4 * i + 4].copy_from_slice(&value.to_le_bytes());
                    self.write(a, out, &f.name);
                }
                let why = sheet::checked(ui, verdict);
                if let (Some(axis), None) = (axis, &why) {
                    ui.set_item_tooltip(axis);
                }
                refused = refused.or(why);
                self.after();
            }
        }
        if run {
            self.view_as_popover(a, f, &v, chosen, open_math);
        }
        if let Some(why) = refused {
            return Some((why, theme::ERROR));
        }
        let range = v.len() == 2 && (hint == Hint::Bounds || f.axes == ["min", "max"]);
        if range {
            sheet::bounds_note(v[0], v[1]).map(|text| (text, theme::WARN))
        } else {
            None
        }
    }

    fn unknown(&mut self, r: &Row, b: &[u8], len: u32) {
        let ui = self.ui;
        let (a, f) = (r.address, r.field);
        let v = le(b, 0, len as usize) as u32;
        let group = self.doc.tag(self.tag).map_or(FourCC(*b"????"), |t| t.group);
        let key = show_as_key(group, &self.prefix, f.offset);
        let view = shown_as(&self.st.settings, &key, f, v);
        let n = len as usize;
        // An S box, with Show as after it.
        let width = self.value_width(r).min(sheet::S);
        match view {
            View::Float => {
                let mut x = f32::from_bits(v);
                if crate::theme::number_f32(ui, "##v", &mut x, width, 0.01, 4) {
                    self.write(a, x.to_le_bytes().to_vec(), &f.name);
                }
            }
            View::Hex => {
                let mut x = u64::from(v);
                if crate::theme::number_hex(ui, "##v", &mut x, width, n) {
                    self.write(a, x.to_le_bytes()[..n].to_vec(), &f.name);
                }
            }
            View::Int => {
                let mut x = sign(u64::from(v), n);
                let lim = 1i64 << (8 * n - 1);
                if crate::theme::number_i64(ui, "##v", &mut x, width, 0.2, -lim, lim - 1) {
                    self.write(a, x.to_le_bytes()[..n].to_vec(), &f.name);
                }
            }
        }
        self.after();
        let show = ui.calc_text_size(SHOW_AS)[0] + 2.0 * ui.clone_style().frame_padding()[0] + GAP;
        if let Some(row) = self.row && ui.item_rect_max()[0] + show > row.x + row.grid.reset_x {
            ui.set_cursor_pos_x(row.wx + row.place.x);
        } else {
            ui.same_line();
        }
        if crate::ui::controls::ghost(ui, SHOW_AS, "show-as") {
            self.open_picker(r, picker::What::ShowAs);
        }
        if ui.is_item_hovered() {
            ui.set_item_tooltip(
                "How to show this value: kept for this field of every tag of the kind",
            );
        }
    }

    /// A list: `Parts    2 items` with **Add**; open, one element's fields
    /// directly, or a row per element (`1  scope`, clipped, with a filter
    /// past [`FILTER_AFTER`]) of which one is open at a time. An empty list
    /// is one line and does not open.
    fn block(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, child: &Arc<Layout>) {
        if self.form || self.trail.is_some() {
            return self.block_bar(at, layout, r, child);
        }
        let ui = self.ui;
        let pair = r.address;
        let Some(list) = r.list else {
            ui.text_disabled(format!(
                "{}: its elements are outside the tag's address space",
                r.label
            ));
            return;
        };
        let n = list.count;
        let tag = self.tag;
        let open = self.st.index.get(&(tag, pair)).copied().filter(|&i| i < n);
        // The header's commands wrap at the row's right edge.
        self.ops_right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        if n == 0 {
            self.label(at, layout, r, VALUE_MIN);
            ui.text_disabled(r.summary.as_deref().unwrap_or_default());
            self.hover(at, layout, r);
            self.list_op(pair, child, n, "+ Add##add", BlockOp::Add);
            self.scene_button(at, r, open.unwrap_or(0));
            self.tail(r);
            return;
        }
        let focused = self.st.has_field_focus(tag) && self.st.focus_blocks.contains(&pair);
        let opened = self.node(at, layout, r, format!("blk{pair:x}"), focused);
        self.list_op(pair, child, n, "+ Add##add", BlockOp::Add);
        self.scene_button(at, r, open.unwrap_or(0));
        let Some(_node) = opened else {
            return;
        };
        if n == 1 {
            self.element_ops(r, &list, child, 0, false);
            return self.open_element(r, &list, child, 0);
        }
        // The window's content top on screen, so a list's end is kept
        // across frames whatever the scroll.
        let content_top = ui.window_pos()[1] - ui.scroll_y();
        let mut pin = None;
        let shown = if n > FILTER_AFTER {
            pin = self.filter(r, (tag, pair), content_top);
            let filter = self.st.filters.get(&(tag, pair)).cloned().unwrap_or_default();
            row::matching(self.doc, tag, &list, child, &filter)
        } else {
            (0..n).collect()
        };
        // Pinned, the filter covers the rows that pass under it.
        let _under = pin.map(|(top, [x0, x1, bottom])| ui.push_clip_rect([x0, top], [x1, bottom], true));
        let split = open.and_then(|i| shown.iter().position(|&k| k == i));
        let (above, below) = match split {
            Some(k) => (&shown[..k], &shown[k + 1..]),
            None => (&shown[..], &[][..]),
        };
        for i in ListClipper::new(above.len()).begin(ui).iter() {
            self.element_row(r, &list, child, above[i], false);
        }
        if let Some(k) = split {
            self.element_row(r, &list, child, shown[k], true);
        }
        for i in ListClipper::new(below.len()).begin(ui).iter() {
            self.element_row(r, &list, child, below[i], false);
        }
        if n > FILTER_AFTER {
            self.st.list_ends.insert((tag, pair), ui.cursor_screen_pos()[1] - content_top);
        }
    }

    /// A long list's filter box at its head. While the list is scrolled
    /// past its head and rows of it are still in view (its end last
    /// frame, [`PanelState::list_ends`]), the box stands pinned at the
    /// top of the view on the canvas with a rule under it, so it stays
    /// reachable; its place in the list is kept. Pinned: the top of the
    /// rows' clip under it, and the view's left, right and bottom.
    fn filter(&mut self, r: &Row, key: (TagId, u32), content_top: f32) -> Option<(f32, [f32; 3])> {
        let ui = self.ui;
        let slot = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let h = ui.frame_height();
        let gap = ui.clone_style().item_spacing()[1];
        let (view_min, view_max) = {
            let dl = ui.get_window_draw_list();
            (dl.clip_rect_min(), dl.clip_rect_max())
        };
        let end = self.st.list_ends.get(&key).map(|e| content_top + e);
        // Pinned, the box stands an inset under the view's top edge.
        let inset = (theme::space().window_padding[1] * 0.5).round();
        let bottom = view_min[1] + inset + h + gap;
        let pinned = slot[1] < view_min[1] && end.is_some_and(|e| e > bottom);
        if pinned {
            let dl = ui.get_window_draw_list();
            dl.add_rect([view_min[0], view_min[1]], [view_max[0], bottom], theme::CANVAS).filled(true).build();
            dl.add_line([view_min[0], bottom - 0.5], [view_max[0], bottom - 0.5], theme::RULE).build();
            drop(dl);
            ui.set_cursor_screen_pos([slot[0], view_min[1] + inset]);
        }
        let text = self.st.filters.entry(key).or_default();
        sheet::search(ui, &format!("##filter{:x}", key.1), &format!("Filter {} by title", r.label), text, width);
        if !pinned {
            return None;
        }
        // Its place in the list, through an item (a bare SetCursorPos
        // trips ImGui's boundary check).
        ui.set_cursor_screen_pos(slot);
        ui.dummy([width, h]);
        Some((bottom, [view_min[0], view_max[0], view_max[1]]))
    }

    /// An element's row, `1  scope`, with its commands; open, its fields
    /// below it. Opening one closes the one open before. Every row is one
    /// line, so a long list's clipper keeps one row height: the commands
    /// sit beside the title while it keeps [`ELEMENT_TITLE_MIN`] (or its
    /// own width), else behind **More** at the row's end.
    fn element_row(
        &mut self,
        r: &Row,
        list: &row::List,
        child: &Arc<Layout>,
        i: u32,
        open: bool,
    ) {
        let ui = self.ui;
        let pair = r.address;
        let title = row::element_title(self.doc, self.tag, list.address + i * child.size, child);
        let text = row::element_text(i, title.as_deref());
        let left = ui.cursor_screen_pos()[0];
        let avail = ui.content_region_avail()[0];
        self.ops_right = left + avail;
        let gap = ui.clone_style().item_spacing()[0];
        let arrow = ui.frame_height();
        let ops = self.element_ops_width();
        let room = element_title_room(avail - arrow, ui.calc_text_size(&text)[0], ops + gap, theme::control_h() + gap);
        let inline = room.is_ok();
        let room = room.unwrap_or_else(|w| w);
        let lead = NodeLead { beside: false, room, stop: left + arrow + room, value_x: 0.0 };
        ui.set_next_item_open(open);
        let expanded = tree_row(ui, &lead, &format!("el{pair:x}-{i}"), &text, None);
        if expanded.is_some() != open {
            if expanded.is_some() {
                self.st.index.insert((self.tag, pair), i);
            } else {
                self.st.index.remove(&(self.tag, pair));
            }
        }
        let context = ui.is_item_clicked_with_button(dear_imgui_rs::MouseButton::Right);
        if inline {
            ui.same_line();
            ui.set_cursor_screen_pos([self.ops_right - ops, ui.cursor_screen_pos()[1]]);
            self.element_ops(r, list, child, i, true);
        }
        self.element_more(r, list, child, i, inline, context);
        if expanded.is_some() {
            self.open_element(r, list, child, i);
        }
    }

    /// The commands [`Cx::element_ops`] puts on an element's line, as wide
    /// as they draw.
    fn element_ops_width(&self) -> f32 {
        let ui = self.ui;
        let gap = ui.clone_style().item_spacing()[0];
        let ghost = |text: &str| theme::action_width(ui, text, theme::ButtonKind::Ghost);
        let extra = if self.st.open_alone { theme::control_h() } else { ghost("Show bytes") };
        ghost("Duplicate") + gap + ghost("Delete") + gap + extra
    }

    /// Keep the destructive command in words when there is room.
    fn element_ops(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32, inline: bool) {
        let ui = self.ui;
        let pair = r.address;
        if !inline {
            ui.dummy([0.0, 0.0]);
        }
        for (label, op) in [
            (format!("Duplicate##dup{i}"), BlockOp::Duplicate(i)),
            (format!("Delete##rm{i}"), BlockOp::Remove(i)),
        ] {
            let why = r.read_only.or_else(|| self.doc.block_refusal(self.tag, pair, child, &op));
            if !inline {
                self.op_line(label.split_once("##").unwrap().0);
            } else if matches!(op, BlockOp::Remove(_)) {
                ui.same_line();
            }
            if command(ui, &label, why, "Edit this element") {
                self.run_list_op(pair, child, list.count, op);
            }
        }
        if !inline {
            self.op_line("Show bytes");
            if controls::ghost(ui, "Show bytes", &format!("show-bytes{i}")) {
                self.show_bytes(list, child, i);
            }
            if self.st.open_alone {
                self.op_line("Open alone");
                if controls::ghost(ui, "Open alone", &format!("alone{i}")) {
                    self.open_alone(format!("{}[{i}]", r.path));
                }
            }
        }
    }

    /// A single remaining command gets its own button. A right-click
    /// opens the same menu as More, whether the edit verbs fit or not.
    fn element_more(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32, inline: bool, context: bool) {
        let ui = self.ui;
        let pair = r.address;
        ui.same_line();
        if inline && !self.st.open_alone {
            if controls::ghost(ui, "Show bytes", &format!("show-bytes{i}")) {
                self.show_bytes(list, child, i);
            }
            return;
        }
        let dots = theme::control_h();
        let [_, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([self.ops_right - dots, y]);
        let id = format!("el-more-{pair:x}-{i}");
        if theme::row_dots(ui, &id, "Element actions", dots, ui.is_popup_open(&id)) || context {
            controls::open_popup_below(ui, &id);
        }
        let Some(_menu) = controls::begin_popup_below(ui, &id) else {
            return;
        };
        if self.st.open_alone && theme::MenuEntry::new("Open alone").icon(icon::MAXIMIZE).show(ui) {
            self.open_alone(format!("{}[{i}]", r.path));
        }
        if theme::MenuEntry::new("Show bytes").icon(icon::BINARY).show(ui) {
            self.show_bytes(list, child, i);
        }
        if inline {
            return;
        }
        let n = list.count;
        for (text, op) in [("Duplicate", BlockOp::Duplicate(i)), ("Delete", BlockOp::Remove(i))] {
            let why = r.read_only.or_else(|| self.doc.block_refusal(self.tag, pair, child, &op));
            let entry = theme::MenuEntry::new(text).why(why);
            let (entry, key) = if text == "Duplicate" {
                (entry.icon(icon::COPY), shortcuts::text(K::Duplicate))
            } else {
                (entry.icon(icon::TRASH).danger(), String::new())
            };
            let clicked = entry.key(&key).show(ui);
            if clicked {
                self.run_list_op(pair, child, n, op);
            }
        }
    }

    /// **Open alone**: the element at `path` as the whole panel.
    fn open_alone(&mut self, path: String) {
        self.actions.push(Action::Navigate(NavAction::Go {
            tag: self.tag,
            path: None,
            element: Some(path),
        }));
    }

    /// The fields of element `i`, under its path.
    fn open_element(&mut self, r: &Row, list: &row::List, child: &Arc<Layout>, i: u32) {
        let _id = self.ui.push_id(i as usize);
        let prefix_len = self.prefix.len();
        {
            use std::fmt::Write as _;
            let _ = write!(self.prefix, "{}[{i}].", r.field.name);
        }
        self.element(list.address + i * child.size, child);
        self.prefix.truncate(prefix_len);
    }

    /// Before a command `text` after the line's last item: beside it while
    /// it ends before the row's right edge ([`Cx::ops_right`]), else on a
    /// line of its own.
    fn op_line(&self, text: &str) {
        let ui = self.ui;
        let gap = ui.clone_style().item_spacing()[0];
        let width = theme::action_width(ui, text, theme::ButtonKind::Ghost);
        if ui.item_rect_max()[0] + gap + width <= self.ops_right {
            ui.same_line();
        }
    }

    /// A list command after the line's last item ([`Cx::op_line`]),
    /// disabled with the reason as its tooltip ([`TagDoc::block_refusal`]).
    /// Add and Duplicate open the new element.
    fn list_op(&mut self, pair: u32, child: &Arc<Layout>, n: u32, label: &str, op: BlockOp) {
        let ui = self.ui;
        let why = self.doc.block_refusal(self.tag, pair, child, &op);
        let (text, id) = label.split_once("##").unwrap_or((label, label));
        self.op_line(text);
        let clicked = {
            let _d = theme::off(ui, why);
            crate::ui::controls::ghost(ui, text, id)
        };
        if clicked {
            self.run_list_op(pair, child, n, op);
        }
    }

    /// Run list command `op` on the list at `pair` of `n` elements: Add and
    /// Duplicate open the new element, Insert the blank one.
    fn run_list_op(&mut self, pair: u32, child: &Arc<Layout>, n: u32, op: BlockOp) {
        let tag = self.tag;
        match op {
            BlockOp::Add => {
                self.st.index.insert((tag, pair), n);
            }
            BlockOp::Duplicate(i) => {
                self.st.index.insert((tag, pair), i + 1);
            }
            BlockOp::Insert(i) => {
                self.st.index.insert((tag, pair), i);
            }
            BlockOp::Remove(_) | BlockOp::Clear => {}
        }
        self.actions.push(Action::Tag(TagAction::Block {
            tag,
            pair,
            layout: child.clone(),
            op,
        }));
    }

    /// **Open ... in Scene** on a scenario placement list (or palette) of
    /// the scenario's root, selecting element `i`'s placement.
    fn scene_button(&mut self, at: u32, r: &Row, i: u32) {
        let ui = self.ui;
        let f = r.field;
        let Some(scene) = self.scene.filter(|s| s.tag == self.tag && s.address == at) else {
            return;
        };
        let Some(def) = self.doc.scene_block(self.tag, r.address) else {
            return;
        };
        let text = format!("Open {} in Scene", def.label);
        self.op_line(&text);
        if crate::ui::controls::ghost(ui, &text, "open-in-scene") {
            let block = scene.block(def.kind);
            let index = if f.offset == def.offset {
                let index = i as usize;
                (index < block.len()).then_some(index)
            } else {
                def.role(Role::PaletteIndex).and_then(|field| {
                    (0..block.len()).find(|&index| {
                        scene
                            .get(def.kind, index, field.name)
                            .ok()
                            .and_then(|value| value.as_int())
                            == Some(i64::from(i))
                    })
                })
            };
            self.actions.push(Action::Go(Dest::Tool(ToolKind::Scenario)));
            self.actions
                .push(Action::Select(index.map(|index| (def.kind, index))));
        }
    }

    fn data(&mut self, at: u32, layout: &Arc<Layout>, r: &Row, b: &[u8]) {
        let ui = self.ui;
        let f = r.field;
        let (n, a) = (le(b, 0, 4) as u32, le(b, 4, 4) as u32);
        // A function view: the curve row when the data parses as a
        // function; else the bytes row, with the reason said.
        if f.view == Some(FieldView::Function)
            && n > 0
            && let Some(bytes) = self.doc.read(self.tag, a, n)
            && let Ok(fun) = tags::effects::function::Function::parse(&bytes)
        {
            return curve::row(self, at, layout, r, fun);
        }
        let Some(_node) = self.node(at, layout, r, format!("dat{:x}", r.address), false) else {
            return;
        };
        if f.view == Some(FieldView::Function) {
            ui.text_disabled(curve::not_a_function(self.doc, self.tag, n, a));
        }
        if n == 0 {
            return;
        }
        let shown = n.min(DATA_SHOWN);
        let Some(bytes) = self.doc.read(self.tag, a, shown) else {
            ui.text_disabled("its bytes are outside the tag's address space");
            return;
        };
        let editable = r.read_only.is_none() && n <= DATA_SHOWN;
        let current = hex_lines(&bytes);
        let text = self
            .st
            .text
            .entry((self.tag, a))
            .or_insert_with(|| current.clone());
        let lines = (shown as f32 / 16.0).ceil().clamp(2.0, 16.0);
        theme::field_input(ui, "##hex", || {
            ui.input_text_multiline("##hex", text, [-1.0, lines * ui.text_line_height_with_spacing()])
                .read_only(!editable)
                .build()
        });
        let done = ui.is_item_deactivated_after_edit();
        let active = ui.is_item_active();
        if n > DATA_SHOWN {
            ui.text_disabled(format!(
                "first {DATA_SHOWN} of {n} bytes shown; edit larger data elsewhere"
            ));
        }
        if done && editable {
            let typed = self.st.text.remove(&(self.tag, a)).unwrap_or_default();
            match parse_hex(&typed) {
                Some(new) if new.len() == bytes.len() => {
                    if new != bytes {
                        self.write(a, new, &f.name);
                        self.actions.push(Action::Tag(TagAction::Seal));
                    }
                }
                _ => {
                    self.st.problem = Some(format!(
                        "{}: type exactly {} hex bytes (data keeps its length)",
                        f.name,
                        bytes.len()
                    ))
                }
            }
        } else if !active {
            self.st.text.insert((self.tag, a), current);
        }
    }
}

/// Bytes as space-separated hex.
pub fn hex(b: &[u8]) -> String {
    b.iter()
        .map(|x| format!("{x:02x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Bytes as hex, 16 to a line.
pub fn hex_lines(b: &[u8]) -> String {
    b.chunks(16).map(hex).collect::<Vec<_>>().join("\n")
}

/// Hex digits (any whitespace between bytes) as bytes.
pub fn parse_hex(s: &str) -> Option<Vec<u8>> {
    let digits: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if digits.len() % 2 != 0 {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&digits[i..i + 2], 16).ok())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unnamed_words_show_as_their_value_suggests() {
        assert_eq!(guess(0), View::Int);
        assert_eq!(guess(1.5f32.to_bits()), View::Float);
        assert_eq!(guess(7), View::Int);
        assert_eq!(guess((-3i32) as u32), View::Int);
        assert_eq!(guess(0x8123_4567), View::Hex);
    }

    #[test]
    fn view_as_is_kept_per_group_and_field_path_and_round_trips_the_pref_file() {
        let mode = FourCC(*b"mode");
        assert_eq!(view_as_key(mode, "", "position_bounds"), "mode:position_bounds");
        assert_eq!(view_as_key(mode, "sections[2].", "bounds"), "mode:sections.bounds");
        assert_eq!(
            view_as_key(mode, "parts[0].bones[12].", "bounds"),
            view_as_key(mode, "parts[3].bones[0].", "bounds"),
            "every element of a list shares the choice"
        );
        let mut settings = Settings { unnamed: true, ..Settings::default() };
        settings.view_as.insert(view_as_key(mode, "", "position_bounds"), view_as::ViewAs::Bounds);
        settings.view_as.insert(view_as_key(mode, "", "texcoord_bounds"), view_as::ViewAs::Rect);
        // A key may hold an `=`: the id is after the last one.
        settings.view_as.insert("odd=key".to_owned(), view_as::ViewAs::Euler);
        let ini = format!("[Window][Tags]\nPos=0,0\n\n{}[Docking][Data]\n", settings.ini());
        assert!(ini.contains("ViewAs=mode:position_bounds=bounds\n"), "{ini}");
        assert_eq!(Settings::from_ini(&ini), settings);
        // An id this build does not know is dropped, the rest kept.
        let back = Settings::from_ini("[Studio][Tags]\nViewAs=a=nothing\nViewAs=b=rgb\n");
        assert_eq!(back.view_as.len(), 1);
        assert_eq!(back.view_as.get("b"), Some(&view_as::ViewAs::Rgb));
        // The pref is its own line: the other settings are as they were.
        assert!(Settings::from_ini(&Settings::default().ini()).view_as.is_empty());
    }

    #[test]
    fn show_as_is_kept_per_group_and_offset_and_saved_with_the_layout() {
        let weap = FourCC(*b"weap");
        assert_eq!(show_as_key(weap, "", 0x6), "weap:+0x6");
        assert_eq!(show_as_key(weap, "parts[1].", 0x4), "weap:parts+0x4");
        assert_eq!(
            show_as_key(weap, "parts[0].bones[12].", 0x4),
            show_as_key(weap, "parts[3].bones[0].", 0x4)
        );
        let mut settings = Settings {
            unnamed: true,
            ..Settings::default()
        };
        settings
            .show_as
            .insert(show_as_key(weap, "", 0x6), View::Hex);
        settings
            .show_as
            .insert(show_as_key(weap, "parts[0].", 0x8), View::Float);
        // A list left open is kept by its kind, for every element of its parent.
        assert_eq!(list_key(weap, "parts[3].bones"), "weap:parts.bones");
        assert_eq!(list_key(weap, "parts"), "weap:parts");
        settings.open_lists.insert(list_key(weap, "parts[0].bones"));
        let ini = format!(
            "[Window][Tags]\nPos=0,0\n\n{}[Docking][Data]\n",
            settings.ini()
        );
        assert_eq!(Settings::from_ini(&ini), settings);
        assert_eq!(
            Settings::from_ini("[Window][Tags]\nPos=0,0\n"),
            Settings::default()
        );
        for view in View::ALL {
            assert_eq!(View::from_id(view.id()), Some(view));
        }

        let word = Field {
            offset: 0x6,
            name: "+0x6".into(),
            section: String::new(),
            named: false,
            kind: Kind::Unknown { len: 4 },
            meaning: String::new(),
            doc: None,
            applies: None,
            label: None,
            unit: None,
            reserved: false,
            axes: Vec::new(),
            view: None,
            range: None,
        };
        let key = show_as_key(weap, "", 0x6);
        assert_eq!(shown_as(&settings, &key, &word, 7), View::Hex);
        assert_eq!(
            shown_as(&Settings::default(), &key, &word, 1.5f32.to_bits()),
            View::Float
        );
        let half = Field {
            kind: Kind::Unknown { len: 2 },
            ..word
        };
        let decimal = Settings {
            show_as: [(key.clone(), View::Float)].into(),
            ..Settings::default()
        };
        assert_eq!(
            shown_as(&decimal, &key, &half, 7),
            View::Int,
            "decimal needs four bytes"
        );
    }

    #[test]
    fn hex_round_trips() {
        let b: Vec<u8> = (0..40).collect();
        assert_eq!(parse_hex(&hex_lines(&b)).unwrap(), b);
        assert_eq!(parse_hex("0a 0"), None);
        assert_eq!(parse_hex("zz"), None);
    }

    #[test]
    fn an_insert_or_removal_moves_the_index_of_the_elements_after_it() {
        assert_eq!(shifted_index(1, &BlockOp::Insert(0)), Some(2));
        assert_eq!(shifted_index(1, &BlockOp::Insert(1)), Some(2), "the element there moves up");
        assert_eq!(shifted_index(1, &BlockOp::Insert(2)), Some(1));
        assert_eq!(shifted_index(1, &BlockOp::Duplicate(1)), Some(1), "the copy goes after it");
        assert_eq!(shifted_index(2, &BlockOp::Duplicate(1)), Some(3));
        assert_eq!(shifted_index(2, &BlockOp::Remove(0)), Some(1));
        assert_eq!(shifted_index(2, &BlockOp::Remove(2)), None);
        assert_eq!(shifted_index(2, &BlockOp::Remove(3)), Some(2));
        assert_eq!(shifted_index(2, &BlockOp::Add), Some(2));
        assert_eq!(shifted_index(0, &BlockOp::Clear), None);
    }

    /// An array of numbers wraps before reaching the action slots.
    #[test]
    fn tag_data_number_runs_fit_the_control() {
        assert_eq!(run_layout(3, 280.0), (3, 88.0));
        assert_eq!(run_layout(2, 184.0), (2, 88.0));
        for width in [62.0, 96.0, 164.0, 280.0, 560.0] {
            let (columns, each) = run_layout(32, width);
            assert!(columns < 32 && each >= 62.0);
            assert!(each * columns as f32 + RUN_GAP * (columns - 1) as f32 <= width + 0.01);
        }
    }

    /// A long label clips before the summary. Only a stacked row or
    /// lack of room moves the summary to a second line.
    #[test]
    fn a_node_rows_summary_sits_at_the_column_or_under_its_label() {
        let beside = NodeLead::measured(30.0, 130.0, 500.0, 24.0, false, 232.0);
        assert!(beside.beside);
        assert_eq!((beside.value_x, beside.stop, beside.room), (262.0, 362.0 - GAP, 208.0 - GAP));
        let panel = NodeLead::measured(30.0, 130.0, 380.0, 24.0, true, 192.0);
        assert!(!panel.beside);
        assert_eq!(panel.value_x, 30.0);
        assert!(!NodeLead::measured(30.0, 130.0, 240.0, 24.0, false, 192.0).beside);
    }

    #[test]
    fn an_element_rows_commands_go_behind_more_before_its_title_is_squeezed() {
        assert_eq!(element_title_room(400.0, 60.0, 250.0, 30.0), Ok(150.0));
        // A short title keeps its own width; a long one ELEMENT_TITLE_MIN.
        assert_eq!(element_title_room(310.0, 60.0, 250.0, 30.0), Ok(60.0));
        assert_eq!(element_title_room(309.0, 60.0, 250.0, 30.0), Err(279.0));
        assert_eq!(element_title_room(250.0 + ELEMENT_TITLE_MIN, 900.0, 250.0, 30.0), Ok(ELEMENT_TITLE_MIN));
        // "Show bytes" alone replaces the menu when both edit verbs fit.
        assert_eq!(element_title_room(370.0, 120.0, 250.0, 30.0), Ok(120.0));
        assert_eq!(element_title_room(369.0, 120.0, 250.0, 30.0), Err(339.0));
        assert_eq!(element_title_room(20.0, 900.0, 250.0, 30.0), Err(1.0));
    }

    /// The weapon of `app/tag_tests.rs` on a map whose metadata ends the
    /// file, so its parts list grows.
    fn growing_weapon(dir: &std::path::Path) -> (App, Arc<Layout>) {
        use crate::app::tag_tests;
        let (mut app, ..) = tag_tests::app_with_registry(dir, tag_tests::map_at_end(), tag_tests::registry());
        app.dispatch(Action::SetAllowGrowth(true));
        let (_, _, f) = crate::app::tag_api::resolve(&app.tags, tag_tests::weap_id(), "parts").unwrap();
        let Kind::Block(child) = f.kind else { panic!("parts is a list") };
        (app, child)
    }

    fn parts_op(app: &mut App, child: &Arc<Layout>, op: BlockOp) {
        use crate::app::tag_tests;
        let pair = tag_tests::WEAP + 8;
        app.dispatch(Action::Tag(TagAction::Block { tag: tag_tests::weap_id(), pair, layout: child.clone(), op }));
    }

    fn select(st: &mut PanelState, doc: &TagDoc, path: &str) {
        let tag = crate::app::tag_tests::weap_id();
        let (at, layout, f) = crate::app::tag_api::resolve(doc, tag, path).unwrap();
        let prefix = path.rfind('.').map_or_else(String::new, |d| path[..=d].to_owned());
        st.selected = Some(Selected {
            tag,
            at,
            layout,
            address: at + f.offset,
            prefix,
            path: path.to_owned(),
            shape: doc.shape_rev(),
            origin: doc.element_origin(tag, at).ok(),
        });
    }

    /// The selected row stays on its field when a list changes under it:
    /// an insert before its element moves it to the next index, one after
    /// it leaves it, and a removal of its element drops it. An undo, which
    /// the journal does not cover, finds the element again where it is
    /// now. The keyboard's pick (what Cmd+V pastes to) moves and goes with
    /// the selection.
    #[test]
    fn the_selection_stays_on_its_field_after_an_insert() {
        use crate::ui::interact;
        let dir = std::env::temp_dir().join(format!("h2studio-fields-keep-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, child) = growing_weapon(&dir);
        let tag = crate::app::tag_tests::weap_id();
        let mut st = PanelState::default();
        select(&mut st, &app.tags, "parts[1].value");
        interact::pick_field(tag, "parts[1].value", false);
        let picked = || interact::picked_field().map(|f| f.path);
        let value = |app: &App, st: &PanelState| {
            let s = st.selected.as_ref().unwrap();
            u32::from_le_bytes(app.tags.read(tag, s.address, 4).unwrap().try_into().unwrap())
        };
        assert_eq!(value(&app, &st), 9);

        parts_op(&mut app, &child, BlockOp::Insert(0));
        st.keep_selection(&app.tags);
        let s = st.selected.as_ref().unwrap();
        assert_eq!((s.path.as_str(), s.prefix.as_str()), ("parts[2].value", "parts[2]."));
        assert_eq!(value(&app, &st), 9, "the same field, at its new address");
        assert_eq!(st.selected_row(&app.tags, tag).map(|r| r.path), Some("parts[2].value".to_owned()));
        assert_eq!(picked().as_deref(), Some("parts[2].value"), "Cmd+V goes where the form shows");

        parts_op(&mut app, &child, BlockOp::Insert(3));
        parts_op(&mut app, &child, BlockOp::Duplicate(0));
        st.keep_selection(&app.tags);
        assert_eq!(st.selected.as_ref().unwrap().path, "parts[3].value");
        assert_eq!(value(&app, &st), 9);
        assert_eq!(picked().as_deref(), Some("parts[3].value"));

        // The undo takes the copy away: the element is back at index 2.
        app.dispatch(Action::Undo);
        st.keep_selection(&app.tags);
        assert_eq!(st.selected.as_ref().unwrap().path, "parts[2].value", "an undo finds the element");
        assert_eq!(value(&app, &st), 9);
        assert_eq!(picked().as_deref(), Some("parts[2].value"));

        select(&mut st, &app.tags, "parts[1].value");
        interact::pick_field(tag, "parts[1].value", false);
        parts_op(&mut app, &child, BlockOp::Remove(1));
        st.keep_selection(&app.tags);
        assert!(st.selected.is_none(), "its element was removed");
        assert_eq!(picked(), None, "a paste needs a new pick");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A new order of the list takes the selected row with its element,
    /// one the edits made too, which has no place in the file to be found
    /// again by.
    #[test]
    fn the_selection_goes_where_a_new_order_puts_its_element() {
        use crate::ui::interact;
        let dir = std::env::temp_dir().join(format!("h2studio-fields-order-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (mut app, child) = growing_weapon(&dir);
        let tag = crate::app::tag_tests::weap_id();
        let pair = crate::app::tag_tests::WEAP + 8;
        parts_op(&mut app, &child, BlockOp::Add);
        let mut st = PanelState::default();
        select(&mut st, &app.tags, "parts[2].value");
        interact::pick_field(tag, "parts[2].value", false);
        app.tags.reorder(tag, pair, &child, &[2, 0, 1], "move").unwrap();
        st.keep_selection(&app.tags);
        assert_eq!(st.selected.as_ref().unwrap().path, "parts[0].value", "the added element");
        assert_eq!(interact::picked_field().map(|f| f.path).as_deref(), Some("parts[0].value"));
        app.tags.reorder(tag, pair, &child, &[1, 2, 0], "move").unwrap();
        parts_op(&mut app, &child, BlockOp::Remove(0));
        st.keep_selection(&app.tags);
        assert_eq!(st.selected.as_ref().unwrap().path, "parts[1].value", "an order, then a removal before it");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn choice_fits_the_longest_name_or_unknown_value_up_to_the_column_width() {
        let names = ["off".into(), "_".into(), "automatic".into()];
        let width = |shown, room| choice_width(&names, shown, room, |s| s.len() as f32 * 8.0);
        assert_eq!(width("Off", 280.0), 104.0);
        assert_eq!(width("Automatic", 280.0), 104.0);
        assert_eq!(width("Unknown (23)", 280.0), 128.0);
        assert_eq!(width("Off", 90.0), 90.0);
    }

    mod drawn {
        //! The panel drawn in a real frame (skipped without a wgpu adapter).
        use dear_imgui_rs::{Condition, WindowFlags};

        use super::super::*;
        use crate::app::tag_tests;
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::probe::Item;

        const WINDOW: &str = "fields-test";

        /// `tag`'s element at `path` drawn alone in a window `width` wide,
        /// its rows `indent` in from its left edge, a few frames so the
        /// layout settles. The actions of the last frame.
        fn draw(h: &mut Headless, doc: &TagDoc, path: &[(u32, u32)], st: &mut PanelState, width: f32, indent: f32) -> Vec<Action> {
            let mut actions = Vec::new();
            for _ in 0..3 {
                actions.clear();
                h.draw(|ui| {
                    ui.window("Fields###fields-test")
                        .position([0.0, 0.0], Condition::Always)
                        .size([width, 1000.0], Condition::Always)
                        .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                        .build(|| {
                            if indent > 0.0 {
                                ui.indent_by(indent);
                            }
                            panel(ui, doc, tag_tests::weap_id(), path, st, &mut actions);
                            if indent > 0.0 {
                                ui.unindent_by(indent);
                            }
                        });
                })
                .unwrap();
            }
            actions
        }

        #[track_caller]
        fn rect(h: &Headless, label: &str) -> [f32; 4] {
            h.scene.find(label).expect(label).0
        }

        /// The items the window drew.
        fn items(h: &Headless) -> Vec<Item> {
            h.scene.items.iter().filter(|i| i.window.contains(WINDOW)).cloned().collect()
        }

        /// Nothing the window drew runs past its right edge.
        fn inside(h: &Headless, width: f32) {
            for i in items(h) {
                assert!(i.rect[2] <= width + 0.5, "{} ends at {} past {width}", i.label, i.rect[2]);
            }
        }

        /// The item spacing the panel draws with.
        fn h_spacing() -> f32 {
            crate::theme::space().item_spacing[0]
        }

        fn headless() -> Option<(std::sync::MutexGuard<'static, ()>, Headless)> {
            let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
            Headless::new([1000.0, 1000.0], 1.0).ok().map(|h| (turn, h))
        }

        fn temp(name: &str) -> std::path::PathBuf {
            let dir = std::env::temp_dir().join(format!("h2studio-fields-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// Five or more named options open a real list below the button.
        /// Picking a row writes its original value and closes the list.
        #[test]
        fn a_combo_opens_under_its_button() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("combo");
            let (mut app, ..) = tag_tests::app_with_registry(&dir, tag_tests::kinds_source(), tag_tests::kinds_registry());
            let mut st = PanelState::default();
            crate::probe::want(vec!["##enum-dropdown".into()]);
            let frame = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState| {
                let mut actions = Vec::new();
                h.draw(|ui| {
                    ui.window("Fields###fields-test")
                        .position([0.0, 0.0], Condition::Always)
                        .size([800.0, 900.0], Condition::Always)
                        .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                        .build(|| tag_panel(ui, &app.tags, tag_tests::weap_id(), None, st, &mut actions));
                }).unwrap();
                for action in actions {
                    app.dispatch(action);
                }
            };
            for _ in 0..3 {
                frame(&mut h, &mut app, &mut st);
            }
            let button = rect(&h, "##enum-dropdown");
            assert!(h.scene.find("Shotgun##pick-1").is_err());
            let click = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState, label: &str| {
                let pos = h.scene.find(label).expect(label).1;
                for down in [false, true, false, false, false] {
                    h.mouse(pos, down);
                    frame(h, app, st);
                }
            };
            click(&mut h, &mut app, &mut st, "##enum-dropdown");
            let first = rect(&h, "Undefined##pick-0");
            assert!(first[1] >= button[3] - 1.0 && first[1] <= button[3] + 20.0, "{button:?} {first:?}");
            assert!(first[0] >= button[0] - 1.0 && first[0] < button[2], "{button:?} {first:?}");
            click(&mut h, &mut app, &mut st, "Shotgun##pick-1");
            crate::probe::want(Vec::new());
            assert!(h.scene.find("Shotgun##pick-1").is_err());
            let read = |app: &crate::App| app.tags.read(tag_tests::weap_id(), tag_tests::WEAP + 6, 2).unwrap();
            assert_eq!(read(&app), [1, 0]);
            app.dispatch(Action::Undo);
            assert_eq!(read(&app), [2, 0]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn a_single_remaining_command_is_a_button_and_a_narrow_row_has_one_menu() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("element-actions");
            let (app, ..) = tag_tests::app(&dir);
            let mut st = PanelState::default();
            let tag = tag_tests::weap_id();
            st.open_alone = false;
            st.focus_field(tag, crate::app::tag_api::field_focus(&app.tags, tag, "parts[0].value").unwrap());
            draw(&mut h, &app.tags, &[], &mut st, 700.0, 0.0);
            let wide = items(&h);
            assert!(wide.iter().any(|i| i.label == "Show bytes###show-bytes0"));
            assert!(!wide.iter().any(|i| i.label.contains("el-more-")));
            draw(&mut h, &app.tags, &[], &mut st, 240.0, 0.0);
            let narrow = items(&h);
            for k in 0..2 {
                let menu = format!("el-more-{:x}-{k}", tag_tests::WEAP + 8);
                assert_eq!(narrow.iter().filter(|i| i.label.ends_with(&menu)).count(), 1);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A wide form uses a fixed label width for every control. On
        /// a 320 pt panel the value goes under its label, from the
        /// label's start, and nothing runs past the window. A reference row
        /// is as wide filled as empty, at the same column.
        #[test]
        fn field_rows_take_the_section_column_and_stack_when_narrow() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("widths");
            let (app, ..) = tag_tests::app(&dir);
            let mut st = PanelState::default();

            draw(&mut h, &app.tags, &[], &mut st, 700.0, 0.0);
            let (speed, mode) = (rect(&h, "Speed##label"), rect(&h, "Mode##label"));
            let (speed_v, choose) = (rect(&h, "##v-0"), rect(&h, "Off###choose-0"));
            assert!(choose[0] >= mode[2] && choose[1] < mode[3], "beside: {mode:?} {choose:?}");
            assert!((speed_v[0] - choose[0]).abs() < 0.5, "one value column: {speed_v:?} {choose:?}");
            assert!((speed[0] - mode[0]).abs() < 0.5);
            inside(&h, 700.0);

            draw(&mut h, &app.tags, &[], &mut st, 320.0, 0.0);
            let (mode, choose) = (rect(&h, "Mode##label"), rect(&h, "Off###choose-0"));
            assert!(choose[1] >= mode[3] - 0.5, "stacked: {mode:?} {choose:?}");
            // A selectable's rectangle may take half the item spacing each side.
            let half = h_spacing() * 0.5;
            assert!(
                choose[0] >= mode[0] - 0.5 && choose[0] <= mode[0] + half + 0.5,
                "from the label's start: {mode:?} {choose:?}"
            );
            inside(&h, 320.0);

            // A part's item names the kit; the second part's names no tag.
            let parts = tag_tests::WEAP + 8 - app.tags.tag(tag_tests::weap_id()).unwrap().address;
            let mut widths = Vec::new();
            for index in [0, 1] {
                draw(&mut h, &app.tags, &[(parts, index)], &mut st, 600.0, 0.0);
                let (item, button) = (rect(&h, "Item##label"), rect(&h, "###ref-pick"));
                let value = rect(&h, "##v0");
                assert!(button[0] >= item[2] && button[1] < item[3], "beside its label: {item:?} {button:?}");
                assert!((button[0] - value[0]).abs() < 0.5, "the section's column: {button:?} {value:?}");
                inside(&h, 600.0);
                let end = if index == 0 {
                    let arrow = rect(&h, "##ref-open");
                    assert_eq!((arrow[0], arrow[1], arrow[3]), (button[2], button[1], button[3]));
                    arrow[2]
                } else {
                    assert!(h.scene.find("##ref-open").is_err());
                    button[2]
                };
                widths.push(end - button[0]);
            }
            assert!((widths[0] - widths[1]).abs() < 0.5, "filled and empty alike: {widths:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Deep rows keep the reset and menu slots, stack with their labels
        /// whole (never the cut `###label-` id), and stay inside it.
        #[test]
        fn deep_indentation_stacks_the_rows_inside_the_window() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("deep");
            let (app, ..) = tag_tests::app(&dir);
            let mut st = PanelState::default();
            draw(&mut h, &app.tags, &[], &mut st, 420.0, 250.0);
            let (mode, choose) = (rect(&h, "Mode##label"), rect(&h, "Off###choose-0"));
            assert!(mode[0] >= 250.0, "indented: {mode:?}");
            assert!(choose[1] >= mode[3] - 0.5, "stacked: {mode:?} {choose:?}");
            let menu = rect(&h, "##row-more");
            let last = rect(&h, "Auto###choose-2");
            assert!(last[2] <= menu[0] - sheet::RESET, "{choose:?} {menu:?}");
            inside(&h, 420.0);
            let rows: Vec<_> = st.drawn.iter().map(|d| d.path.as_str()).collect();
            assert_eq!(rows, ["speed", "flags", "mode", "parts"]);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Use the exact form width, without the host window's padding.
        fn draw_form(h: &mut Headless, doc: &TagDoc, st: &mut PanelState, width: f32) {
            for _ in 0..5 {
                h.draw(|ui| {
                    let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([0.0; 2]));
                    ui.window("Fields###fields-test")
                        .position([0.0, 0.0], Condition::Always)
                        .size([width, 1000.0], Condition::Always)
                        .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                        .build(|| tag_panel(ui, doc, tag_tests::weap_id(), None, st, &mut Vec::new()));
                }).unwrap();
            }
        }

        /// The 108 pt left at 380 fits the number. The four named segments
        /// need a full line, still clear of both action slots.
        #[test]
        fn a_number_fits_beside_its_label_while_a_wide_choice_stacks_at_380() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("mixed");
            let (app, ..) = tag_tests::app_with_registry(&dir, tag_tests::kinds_source(), tag_tests::kinds_registry());
            draw_form(&mut h, &app.tags, &mut PanelState::default(), 380.0);
            let (label, number) = (rect(&h, "Speed##label"), rect(&h, "##v-0"));
            assert_eq!(number[0], 208.0);
            assert_eq!(number[2] - number[0], 96.0);
            assert!(number[0] > label[2] && number[1] < label[3] && number[3] > label[1], "{label:?} {number:?}");
            let mode = rect(&h, "Multiplayer weapon type##label");
            let first = rect(&h, "None###choose-0");
            let last = rect(&h, "###choose-4");
            assert!(first[1] >= mode[3] && first[0] == 16.0, "{mode:?} {first:?}");
            assert!(last[2] - first[0] > 108.0 && last[2] <= 316.0, "{first:?} {last:?}");
            inside(&h, 380.0);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// The inherited number and the kind's short choice keep one x.
        /// At 380 the two-column switch grid alone needs a second line.
        #[test]
        fn one_control_x_per_width_class() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("classes");
            static REGISTRY: std::sync::OnceLock<tags::registry::Registry> = std::sync::OnceLock::new();
            let registry = REGISTRY.get_or_init(|| {
                let schema = tags::schema::Schema::parse(
                    "group scnr 0x10 align 4\ngroup weap 0x10 align 4\n  0x8 block 0xc align 4\n    0x0 tagref\n",
                ).unwrap();
                let mut defs = tags::defs::Defs::default();
                defs.parse_into("sections", "\
struct item 0x4
  0x0 f32 speed
group weap 0x10
  0x0 struct item item
  0x4 flags16 flags bits=loud|quiet
  0x6 enum16 mode values=off|on
  0x8 block parts 0xc align 4
    0x0 tagref item groups=itmc
    0x8 u32 value
").unwrap();
                tags::registry::Registry::build(&schema, &defs)
            });
            let (app, ..) = tag_tests::app_with_registry(&dir, tag_tests::map(), registry);
            let tag = tag_tests::weap_id();
            let mut st = PanelState::default();
            st.sections.insert((tag, app.tags.tag(tag).unwrap().address, "item".into()), true);
            for width in [260.0, 380.0, 440.0, 480.0, 620.0, 719.0, 720.0, 800.0] {
                draw_form(&mut h, &app.tags, &mut st, width);
                assert_eq!(st.sections.len(), 2);
                for item in items(&h).iter().filter(|i| i.label.ends_with("##label")) {
                    assert!(!item.window.contains('/'), "nested field row at {width}: {}", item.window);
                }
                let controls = [rect(&h, "##v-0"), rect(&h, "Off###choose-0"), rect(&h, "Loud##b0")];
                let labels = [rect(&h, "Speed##label"), rect(&h, "Mode##label"), rect(&h, "Flags##label")];
                let label = if width < 720.0 { 180.0 } else { 220.0 };
                for ((c, l), at_380) in controls.iter().zip(&labels).zip([false, false, true]) {
                    let under = width == 260.0 || (width == 380.0 && at_380);
                    let expected = sheet::SECTION_PAD[0] + sheet::LEAD + if under { 0.0 } else { label + sheet::LABEL_GAP };
                    assert!((c[0] - expected).abs() < 0.5, "{width}: expected x {expected}: {c:?}");
                    if under {
                        assert!(c[1] >= l[3] - 0.5, "{width}: under: {l:?} {c:?}");
                    } else {
                        assert!(c[0] > l[2] && c[1] < l[3], "{width}: beside: {l:?} {c:?}");
                    }
                }
                inside(&h, width);
            }
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// No row overlaps its neighbour (finding 17), at 1× and 2× and at
        /// each width class: what a row draws ends above the next row's top.
        #[test]
        fn no_row_overlaps_its_neighbour() {
            for scale in [1.0, 2.0] {
                let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
                let Ok(mut h) = Headless::new([1000.0, 1000.0], scale) else { return };
                let dir = temp(&format!("overlap-{scale}"));
                let (app, ..) = tag_tests::app(&dir);
                let mut st = PanelState::default();
                for width in [260.0, 440.0, 900.0] {
                    draw(&mut h, &app.tags, &[], &mut st, width, 0.0);
                    assert!(st.drawn_y.len() >= 4, "{scale}× {width}: {:?}", st.drawn_y);
                    for pair in st.drawn_y.windows(2) {
                        let (top, next) = (pair[0], pair[1]);
                        assert!(next > top, "{scale}× {width}: rows in order: {:?}", st.drawn_y);
                        for i in items(&h).iter().filter(|i| i.rect[1] >= top - 0.5 && i.rect[1] < next - 0.5) {
                            assert!(
                                i.rect[3] <= next + 0.5,
                                "{scale}× {width}: {} ends at {} past the next row's top {next}",
                                i.label,
                                i.rect[3]
                            );
                        }
                    }
                    inside(&h, width);
                }
                drop(turn);
                let _ = std::fs::remove_dir_all(&dir);
            }
        }

        /// A field no definition names is a row of its own in the Unnamed
        /// fields footer. Its Show as command clears the row menu.
        #[test]
        fn an_unnamed_field_is_a_row_with_show_as() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("unnamed");
            let (app, ..) = tag_tests::app_partial(&dir);
            let mut st = PanelState::default();
            st.settings.unnamed = true;
            draw(&mut h, &app.tags, &[], &mut st, 600.0, 0.0);
            let row = st.drawn.iter().find(|d| d.path == "+0x6").expect("the unnamed row is drawn");
            assert!(!row.edited);
            let label = rect(&h, &format!("{}##label", row.label));
            let show_as = rect(&h, "show-as");
            assert!(show_as[0] > label[2] && show_as[1] < label[3], "{label:?} {show_as:?}");
            let menu = items(&h).into_iter().find(|i| i.label.contains("row-more") && (i.rect[1] - show_as[1]).abs() < 1.0).unwrap();
            assert!(show_as[2] <= menu.rect[0] - sheet::RESET);
            inside(&h, 600.0);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A search hit in a folded list opens it on the hit's element: the
        /// field is drawn, and the focus is spent.
        #[test]
        fn a_search_into_a_folded_list_opens_it_on_the_hit() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("search");
            let (app, ..) = tag_tests::app(&dir);
            let tag = tag_tests::weap_id();
            let mut st = PanelState::default();
            draw(&mut h, &app.tags, &[], &mut st, 600.0, 0.0);
            assert!(!st.drawn.iter().any(|d| d.path.starts_with("parts[")), "the list is folded");

            let issues = crate::play::issues::IssueIndex::empty();
            let found = find::find(&app.tags, tag, "", Link::Off, issues, "value", false, false).unwrap();
            let paths: Vec<&str> = found.hits.iter().filter_map(|hit| hit.row["path"].as_str()).collect();
            assert!(paths.contains(&"parts[1].value"), "{paths:?}");
            let focus = crate::app::tag_api::field_focus(&app.tags, tag, "parts[1].value").unwrap();
            st.focus_field(tag, focus);
            draw(&mut h, &app.tags, &[], &mut st, 600.0, 0.0);
            assert!(st.drawn.iter().any(|d| d.path == "parts[1].value"), "{:?}", st.drawn);
            assert!(!st.has_field_focus(tag), "the focus is spent");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A list of 300 elements: one line a row, so the clipper draws only
        /// what shows; the rows the panel counts stay the element's own;
        /// the filter box heads the list, above the open element's fields,
        /// which are drawn. The focus scrolls the window to the element, so
        /// the filter is out of view: a clipped widget reports no label, and
        /// `probe::want` records it by its id.
        #[test]
        fn a_large_list_draws_a_bounded_number_of_rows() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("large");
            let (mut app, child) = super::growing_weapon(&dir);
            for _ in 0..298 {
                super::parts_op(&mut app, &child, BlockOp::Add);
            }
            let tag = tag_tests::weap_id();
            let (n, _) = app.tags.block(tag, tag_tests::WEAP + 8, &child).unwrap();
            assert_eq!(n, 300);
            let mut st = PanelState::default();
            let focus = crate::app::tag_api::field_focus(&app.tags, tag, "parts[150].value").unwrap();
            st.focus_field(tag, focus);
            let filter = format!("##filter{:x}", tag_tests::WEAP + 8);
            crate::probe::want(vec![filter.clone()]);
            for width in [700.0, 260.0] {
                draw(&mut h, &app.tags, &[], &mut st, width, 0.0);
                let rows: Vec<_> = st.drawn.iter().map(|d| d.path.as_str()).collect();
                assert_eq!(rows, ["speed", "flags", "mode", "parts", "parts[150].item", "parts[150].value"], "{width}");
                let visible = items(&h);
                let menus = visible.iter().filter(|i| i.label.contains("el-more-")).count();
                if width < 300.0 {
                    assert!(menus > 0 && menus < 60, "only visible rows have a menu: {menus}");
                }
                assert!(visible.len() < 300, "{width}: {} items for 300 elements", items(&h).len());
                let at = rect(&h, &filter);
                assert!(at[3] <= rect(&h, "Item##label")[1], "{width}: the filter heads the list: {at:?}");
                inside(&h, width);
            }
            crate::probe::want(Vec::new());
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A long list's filter stands at its head while the head is in
        /// view, and pinned at the top of the view, over the rows, while
        /// the list scrolls under it: the open element's fields stay below
        /// it (`tag-list-filter-unscrolled.png`, `-scrolled.png`).
        #[test]
        fn a_long_lists_filter_pins_at_the_top_while_the_list_scrolls() {
            let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(mut h) = Headless::new([600.0, 1000.0], 1.0) else { return };
            let dir = temp("pin");
            let (mut app, child) = super::growing_weapon(&dir);
            for _ in 0..298 {
                super::parts_op(&mut app, &child, BlockOp::Add);
            }
            let tag = tag_tests::weap_id();
            let filter = format!("##filter{:x}", tag_tests::WEAP + 8);
            let shots = std::env::temp_dir().join("studio-frame-shots");
            let _ = std::fs::create_dir_all(&shots);
            let mut st = PanelState::default();
            let at = |st: &mut PanelState, path: &str| {
                let focus = crate::app::tag_api::field_focus(&app.tags, tag, path).unwrap();
                st.focus_field(tag, focus);
            };

            // The list's head in view: the filter in its place, under the
            // list's row.
            at(&mut st, "parts[1].value");
            draw(&mut h, &app.tags, &[], &mut st, 600.0, 0.0);
            let head = rect(&h, &filter);
            let parts = st.drawn_y[st.drawn.iter().position(|d| d.path == "parts").unwrap()];
            assert!(head[1] > parts, "at the list's head: {head:?} under {parts}");
            h.save_drawn(&shots.join("tag-list-filter-unscrolled.png")).unwrap();

            // Scrolled to element 200: pinned at the view's top, the open
            // element's fields under it.
            at(&mut st, "parts[200].value");
            draw(&mut h, &app.tags, &[], &mut st, 600.0, 0.0);
            draw(&mut h, &app.tags, &[], &mut st, 600.0, 0.0);
            let pinned = rect(&h, &filter);
            assert_eq!(items(&h).iter().filter(|i| i.label == filter).count(), 1, "one pinned filter");
            assert_eq!(pinned[3] - pinned[1], head[3] - head[1]);
            assert!(pinned[1] < 40.0, "pinned at the top: {pinned:?}");
            let item = rect(&h, "Item##label");
            assert!(item[1] >= pinned[3], "the fields stay under it: {pinned:?} {item:?}");
            h.save_drawn(&shots.join("tag-list-filter-scrolled.png")).unwrap();
            drop(turn);
            let _ = std::fs::remove_dir_all(&dir);
        }

        fn speed(app: &App) -> f32 {
            let b = app.tags.read(tag_tests::weap_id(), tag_tests::WEAP, 4).unwrap();
            f32::from_le_bytes([b[0], b[1], b[2], b[3]])
        }

        fn key(app: &App, id: TagId) -> String {
            let t = app.tags.tag(id).unwrap();
            format!("tag:{}:{}", group_text(t.group), t.name)
        }

        /// Speed fits beside its label with the library and World present
        /// and after parking World. A drag is one undo step, Tab keeps a
        /// typed value and the edit survives a tab trip.
        #[test]
        fn a_number_row_drags_types_and_keeps_its_edit_over_a_tab_trip() {
            use crate::script::{Button, Step};
            let turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
            let Ok(mut h) = Headless::new([1280.0, 1100.0], 1.0) else { return };
            let dir = temp("studio");
            let (mut app, ..) = tag_tests::app(&dir);
            let (weap, kit) = (tag_tests::weap_id(), scenario_edit::fixture::id(3));
            h.step(&mut app, &Step::Wait(4)).unwrap();
            app.go(Dest::Key(key(&app, weap))).unwrap();
            h.step(&mut app, &Step::Wait(4)).unwrap();
            // A weapon opens on its kind tab: Tag data holds the form.
            h.step(&mut app, &Step::Click("##tag-tab-data".into(), Button::Left)).unwrap();
            h.step(&mut app, &Step::Wait(3)).unwrap();

            let form = app.tag_views.live.drawn.form.expect("the form beside World");
            let narrow = form[2] - form[0];
            assert!((368.0..480.0).contains(&narrow), "narrow form: {form:?}");
            let label = rect(&h, "Speed##label");
            let value = rect(&h, "##v-0");
            let y = (value[1] + value[3]) * 0.5;
            assert!(value[0] > label[2] && label[1] < y && label[3] > y, "beside: {label:?} {value:?}");
            assert_eq!(value[2] - value[0], sheet::S);
            let x = value[0] + 24.0;
            h.step(&mut app, &Step::Move(format!("{x},{y}"))).unwrap();
            h.step(&mut app, &Step::Down).unwrap();
            h.step(&mut app, &Step::Move(format!("{},{y}", x + 60.0))).unwrap();
            h.step(&mut app, &Step::Up).unwrap();
            assert!(speed(&app) > 2.5, "dragged to {}", speed(&app));
            app.dispatch(Action::Undo);
            assert_eq!(speed(&app), 2.5, "the drag is one undo step");

            h.step(&mut app, &Step::Click(format!("{x},{y}"), Button::Left)).unwrap();
            h.step(&mut app, &Step::Wait(3)).unwrap();
            assert!(crate::theme::number_typing().is_some(), "one click puts the box in typing");
            h.step(&mut app, &Step::Type("4".into())).unwrap();
            assert_eq!(crate::theme::number_typing().as_deref(), Some("4"), "the typed text replaces the value");
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Tab, 1)).unwrap();
            h.step(&mut app, &Step::Wait(2)).unwrap();
            assert_eq!(speed(&app), 4.0, "Tab keeps the typed value; still typing: {:?}", crate::theme::number_typing());

            assert!(
                h.studio.tags.panel.cursor_on(tag_tests::WEAP + 4),
                "Tab reaches Flags; cursor at {}, editing {}, outline {}, typing {:?}",
                h.studio.tags.panel.cursor_at(),
                h.studio.tags.panel.editing_row(),
                h.studio.tags.panel.cursor_by_keys(),
                crate::theme::number_typing()
            );
            assert!(h.studio.tags.panel.editing_row());
            let help = &h.studio.tags.panel.help_line;
            assert!(help.contains("Disc ") && help.contains("Saved "), "{help}");
            let flags = tag_tests::WEAP + 4;
            let before = app.tags.read(weap, flags, 2).unwrap();
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Space, 1)).unwrap();
            assert_ne!(app.tags.read(weap, flags, 2).unwrap(), before);
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
            assert_eq!(app.tags.read(weap, flags, 2).unwrap(), before, "Escape cancels the grid edit");
            assert!(h.studio.tags.panel.cursor_on(tag_tests::WEAP + 4));
            assert!(!h.studio.tags.panel.editing_row());
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Escape, 1)).unwrap();
            assert!(!h.studio.tags.panel.cursor_on(tag_tests::WEAP + 4), "a second Escape clears the cursor");

            app.go(Dest::Key(key(&app, kit))).unwrap();
            h.step(&mut app, &Step::Wait(3)).unwrap();
            assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(kit)));
            // Return to the open document. A map-less asset key opens
            // the kind editor and can leave the last form's rows cached.
            app.go(Dest::Doc(crate::app::Doc::Tag(weap))).unwrap();
            app.show_tag_tab(weap, "data", None).unwrap();
            h.step(&mut app, &Step::Wait(4)).unwrap();
            assert_eq!(app.front_doc(), Some(crate::app::Doc::Tag(weap)));
            assert!(app.tag_tab_shown(weap).is_some_and(|t| t.tab == "data"));
            rect(&h, "Speed##label");
            assert_eq!(speed(&app), 4.0);
            let row = h.studio.tags.panel.drawn.iter().find(|d| d.path == "speed").expect("the form is drawn again");
            assert!(row.edited, "marked edited after the trip");

            app.frame.world_beside = Some(false);
            h.step(&mut app, &Step::Wait(4)).unwrap();
            let form = app.tag_views.live.drawn.form.expect("the form with World parked");
            assert!(form[2] - form[0] > narrow, "parking World widens the form: {form:?}");
            let label = rect(&h, "Speed##label");
            let value = rect(&h, "##v-0");
            let y = (label[1] + label[3]) * 0.5;
            assert!(value[0] > label[2] && value[1] < y && value[3] > y, "beside its label: {label:?} {value:?}");
            drop(turn);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
