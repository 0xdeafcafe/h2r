//! The field panel: every field of a tag element, named, with the part of
//! the kit (`ui::kit`) its type takes.
//!
//! [`panel_with_marks`] draws the element at a path from a tag's root and pushes
//! [`Action::Tag`] commands; it never writes itself. It draws the rows of
//! [`row::rows`] ([`mod@rows`], docs/apps/studio/component-kit.md, "Tag
//! forms"): the bar of a changed value, the name, the field in the one
//! value column ([`sheet::Grid`]) with its unit inside it, then what the
//! value was, which a press puts back. A field with no room beside its name
//! goes under it. A right-click or the menu key opens the row's menu (copy,
//! paste, put back to saved or disc, View as, Show in Bytes). `tag.data`
//! returns the same rows.
//!
//! Numbers drag, one undo step per drag; several share the column, and a
//! reversed range gets a note. A choice is a combo ([`choice`]), flags a
//! bordered list two across with the bits nobody named folded at its end
//! ([`flags`]), a string ID one field that finds the map's strings as it is
//! typed ([`string_id`]), a reference its icon and path with open, pick and
//! clear ([`reference`]). A colour and a curve show themselves in their
//! field ([`colour`], [`curve`]). A data field describes what it holds,
//! opens a stored string list where there is one, and leads to Bytes.
//! Counts, addresses and resource pointers are shown, never
//! edited. Fields nothing names are labelled by type and offset and shown
//! as their value suggests (a float, an integer or hex), with **Show as**
//! (the dialog) to view them otherwise.
//!
//! A block list ([`block_bar`]) shows one entry's fields, with the
//! choice of entry in its title or beside the fields. **Show as a table** in its menu sets the entries side by side
//! ([`table`]). An element's empty lists fold behind **Show empty (n)** once
//! there are [`EMPTY_FOLD`] of them.

mod block_bar;
mod choice;
mod cursor;
mod data;
use cursor::Place;
pub mod colour;
pub mod compare;
pub mod curve;
pub mod find;
mod flags;
pub mod form;
#[cfg(feature = "native")]
pub mod fx;
mod level;
mod marks;
pub mod model_view;
pub(crate) mod preview_effect;
mod paste;
pub mod picker;
pub(crate) mod picture;
pub mod reference;
pub mod rich;
pub mod row;
mod rows;
pub mod shader;
mod steer;
pub(crate) mod string_id;
pub mod table;
pub mod titles;
pub mod view_as;
mod view_as_ui;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use dear_imgui_rs::Ui;
use map::{FourCC, TagId};
use scenario_edit::Scenario;
use tags::registry::{Field, Hint, Kind, Layout};
use tags::repo::TagKey;

pub use row::{Drawn, Link, Row, rows};

use crate::App;
use crate::app::field_range;
use crate::app::field_units;
use crate::app::shell::Dest;
use crate::app::tag_api::FieldFocus;
use crate::app::tag_doc::ListChange;
use crate::app::{Action, BlockOp, NavAction, TagAction, TagDoc, TagWrite};
use crate::play::issues::IssueIndex;
use crate::theme;
use crate::ui::kit::form::sheet;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Len, Pad};
use crate::ui::kit::tips;
use tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::{field, list, touch};
use crate::ui::tags::keys;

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
    /// The colours picked last, newest first ([`colour::to_remember`]).
    pub recent_colours: Vec<String>,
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
                && colour::remembered(v).is_some()
                && out.recent_colours.len() < colour::RECENT
            {
                out.recent_colours.push(v.to_owned());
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

/// Fields on their way to other tags (**Copy to other tags**): `names` of
/// the element at `element` of `tag`.
#[derive(Clone, Debug)]
pub(crate) struct CopyTo {
    pub tag: TagId,
    pub element: String,
    pub names: Vec<String>,
    /// The words in the dialog's search, and the tags ticked.
    pub find: String,
    pub to: std::collections::BTreeSet<TagId>,
}

/// A number outside its field's range that was typed and not taken: the row
/// menu writes it all the same. `number` goes `from` bytes into the value.
#[derive(Clone, Debug)]
struct Keep {
    tag: TagId,
    address: u32,
    from: usize,
    number: Vec<u8>,
    words: String,
}

/// The panel's UI state (one per place the panel is drawn).
#[derive(Default)]
pub struct PanelState {
    cursor: cursor::Cursor,
    pub(crate) block_keys: bool,
    /// The search results occupy the column beside this form.
    pub(crate) beside_hits: bool,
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
    /// **Copy to other tags**, while its dialog is open.
    pub(crate) copy_to: Option<CopyTo>,
    /// **Find who else sets it**: what to look for in every tag.
    pub(crate) find_others: Option<String>,
    /// **Steer in 3D**: the tag and the field asked for, until the Tag
    /// screen opens its dialog.
    pub(crate) steer: Option<(TagId, String)>,
    /// The field the pointer is over ([`PanelState::hovered`]).
    hovered: Option<(usize, TagId, String)>,
    /// The settings drawn with ([`PanelState::follow`]); a change waits
    /// for [`PanelState::store`].
    pub settings: Settings,
    settings_changed: bool,
    /// Unnamed fields groups opened for a changed or marked field, by
    /// element address, so a person can fold them again.
    auto_opened: HashSet<(TagId, u32)>,
    /// Text being typed into data fields, by address.
    text: HashMap<(TagId, u32), String>,
    /// The string ID field being typed in, and its list.
    pub(crate) typing: crate::ui::kit::string_id::Typing,
    /// What each list has picked, searched and scrolled to, by the address
    /// of its `(count, address)`.
    picked: HashMap<(TagId, u32), list::Picked>,
    table_sweep: Option<((TagId, u32), table::Sweep)>,
    /// The elements whose unnamed fields are open, by the first one's address.
    unnamed_open: HashSet<(TagId, u32)>,
    /// The open data rows and their search text.
    data_open: HashMap<(TagId, u32), String>,
    /// The tag in front and its transient flag boxes. Expansion choices
    /// belong to the field name and follow it between tags.
    flag_tag: Option<TagId>,
    flag_boxes: HashMap<u32, crate::ui::kit::flags::State>,
    open_flags: HashSet<String>,
    /// The values the open level has of its own ([`level`]).
    level: level::Values,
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
    link_map: Option<String>,
    recent_links: Vec<TagKey>,
    reference_anchor: Option<(TagId, u32, crate::ui::kit::popup_anchor::Rect)>,
    pub(crate) link_new: Option<Vec<FourCC>>,
    pub(crate) link_search: Option<String>,
    /// The curve editor, while open.
    curve: Option<curve::Open>,
    /// The page draws the curve editor in a panel of its own
    /// ([`curve::panel`]), not as a dialog over the form.
    pub curve_docked: bool,
    /// The review of a paste of copied fields, while open.
    review: Option<paste::Review>,
    /// The labels the pick dialog lists this frame (every one, clipped or
    /// not): what `tag.choices` returns.
    pub listed: Vec<String>,
    /// The number a row refused for its range, while the row says so.
    keep: Option<Keep>,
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
    /// The picture a row of numbers has open under it, and the model a
    /// picture is over ([`picture`]).
    pub(crate) pictures: picture::Pictures,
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
    picked: HashMap<(TagId, u32), list::Picked>,
    unnamed_open: HashSet<(TagId, u32)>,
    data_open: HashMap<(TagId, u32), String>,
    show_empty: HashSet<(TagId, u32)>,
}

impl PanelState {
    /// The pointer is over the field at `path`. Kept only when it is another.
    pub(crate) fn hover(&mut self, ui: &Ui, tag: TagId, path: &str) {
        let frame = ui.frame_count();
        match &mut self.hovered {
            Some((when, of, at)) if *of == tag && at == path => *when = frame,
            was => {
                *was = Some((frame, tag, path.to_owned()));
                // The Preview, which shows it, may have drawn already.
                crate::perf::keep_drawing("another field is pointed at");
            }
        }
    }

    /// The field of `tag` the pointer is over, or was in the frame before:
    /// the form can draw after what asks.
    pub(crate) fn hovered(&self, ui: &Ui, tag: TagId) -> Option<&str> {
        let (when, of, path) = self.hovered.as_ref()?;
        (*of == tag && when + 1 >= ui.frame_count()).then_some(path.as_str())
    }

    /// Take this tab's view out of the panel, leaving it as a fresh tab's.
    pub fn take_view(&mut self) -> PanelView {
        self.clear_field_focus();
        self.text.clear();
        self.flag_boxes.clear();
        self.math.clear();
        self.problem = None;
        self.cursor.editing = false;
        self.table_sweep = None;
        self.help_line.clear();
        PanelView {
            cursor: std::mem::take(&mut self.cursor),
            index: std::mem::take(&mut self.index),
            selected: self.selected.take(),
            bytes: self.bytes.take(),
            sections: std::mem::take(&mut self.sections),
            auto_opened: std::mem::take(&mut self.auto_opened),
            picked: std::mem::take(&mut self.picked),
            unnamed_open: std::mem::take(&mut self.unnamed_open),
            data_open: std::mem::take(&mut self.data_open),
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
        self.picked = view.picked;
        self.unnamed_open = view.unnamed_open;
        self.data_open = view.data_open;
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
        self.link_map = app.link_map().map(str::to_owned);
        self.recent_links.clone_from(&app.frame.recent_links);
        if let Some(open) = self.pick.as_mut() {
            open.update_link_peers(app);
        }
        #[cfg(feature = "native")]
        {
            self.issues = match (self.link, &app.pairing.link) {
                (Link::Off, _) | (_, None) => None,
                (_, Some(link)) => Some(link.issues.clone()),
            };
        }
    }

    /// Keep a settings change the panel made (call after drawing).
    pub fn store(&mut self, app: &mut App) {
        if std::mem::take(&mut self.settings_changed) {
            app.tag_fields = self.settings.clone();
        }
        if let Some(open) = &mut self.pick {
            open.request_link_peers(app);
            open.load_link_text(app);
        }
        #[cfg(feature = "native")]
        {
            if let Some(groups) = self.link_new.take() {
                app.open_link_new(groups);
            }
            if let Some(query) = self.link_search.take() {
                app.show_library(Some(crate::app::frame::LibraryScope::Everything));
                app.frame.library.search = Some(query);
            }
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

/// The empty lists an element has before the form folds them behind
/// **Show empty (n)**.
const EMPTY_FOLD: usize = 3;
const RUN_GAP: f32 = space::FIELD;
const RUN_MIN: f32 = size::NUMBER_WELL;

/// The labelled runs in the math popover share this minimum box width.
fn run_layout(count: usize, width: f32) -> (usize, f32) {
    let columns = ((width + RUN_GAP) / (RUN_MIN + RUN_GAP)).floor() as usize;
    let columns = columns.clamp(1, count.max(1));
    let each = (width - RUN_GAP * (columns - 1) as f32) / columns as f32;
    (columns, each.max(1.0))
}

/// One box keeps its normal item rect. Arrays wrap into equal cells.
fn number_run(ui: &Ui, width: f32, count: usize, mut draw: impl FnMut(usize, Area)) {
    let height = size::field();
    if count == 1 {
        draw(0, Area::here(ui, [width, height]));
    } else {
        // Keep the entire run as the row item, including the active number.
        ui.group(|| layout::tiles(ui, width, [RUN_MIN, height], RUN_GAP, count, draw));
    }
}

/// Whether the row is a list with no elements.
fn empty_list(r: &Row) -> bool {
    matches!(r.field.kind, Kind::Block(_)) && r.list.is_some_and(|l| l.count == 0)
}
/// The button that picks how an unnamed value is shown.
const SHOW_AS: &str = "Show as";
/// Bytes of a data reference shown and editable as hex.
const DATA_SHOWN: u32 = 4096;

/// Test fixtures without a document shell or game issue marks.
#[cfg(test)]
pub(crate) fn tag_panel(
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
        scene,
        &mut |_, _| {},
    );
}

/// The tag form, rooted at an entry for Open alone. The panel gives
/// its caller each field address just after the widget is drawn.
pub(crate) fn panel_with_marks(
    ui: &Ui,
    doc: &TagDoc,
    tag: TagId,
    path: &[(u32, u32)],
    st: &mut PanelState,
    actions: &mut Vec<Action>,
    scene: Option<&Scenario>,
    mark_field: &mut dyn FnMut(TagId, u32),
) {
    st.drawn.clear();
    st.drawn_y.clear();
    st.expandable = None;
    st.keep_selection(doc);
    if st.flag_tag != Some(tag) {
        st.flag_tag = Some(tag);
        st.flag_boxes.clear();
    }
    let Some((at, layout)) = doc.resolve(tag, path) else {
        crate::ui::kit::words::muted(ui, "Nothing to show: the element is not in the map's metadata.");
        return;
    };
    let mut cx = Cx {
        ui,
        doc,
        tag,
        st,
        actions,
        scene,
        mark_field,
        prefix: element_prefix(doc, tag, path),
        // The sheet grid measures its nested rails from the root of the form.
        body_x: Area::here(ui, ui.content_region_avail()).corners().0[0],
        entry_x: None,
        jump_y: None,
        depth: 0,
        form: true,
        row: None,
        math_asked: None,
    };
    let _id = ui.push_id(tag.0 as usize);
    let density = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Form);
    crate::ui::kit::form::framed(ui, "tag-form", || {
        cx.st.begin_rows(ui, tag);
        cx.form_head(&layout);
        // The rows have the keys: Tab is theirs, not the ring's.
        crate::ui::kit::keys::hold_tab();
        cx.element(at, &layout);
        cx.st.cursor.finish();
        if let Some(y) = cx.jump_y {
            ui.set_scroll_from_pos_y(y - ui.window_pos()[1], 0.5);
        }
    });
    drop(density);
    picker::draw(ui, doc, st, actions);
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
    scene: Option<&'a Scenario>,
    prefix: String,
    mark_field: &'m mut dyn FnMut(TagId, u32),
    /// The form's left edge. What a section is inside comes out of its
    /// label column, never out of the fields' left edge.
    body_x: f32,
    /// Left edge of the details beside a short list, after its splitter.
    entry_x: Option<f32>,
    /// A target in a section scrolls the outer form.
    jump_y: Option<f32>,
    /// How many open elements the rows drawn now are inside.
    depth: usize,
    /// The tag page's form, which has the row cursor and its keys.
    form: bool,
    /// The Sheet row being drawn, until [`Cx::tail`].
    row: Option<RowAt>,
    /// The row menu asked for a float run's math popover (by field
    /// address): the run opens it when it draws.
    math_asked: Option<u32>,
}

/// The area of the current row, its grid, and the field's place in it.
#[derive(Clone, Copy, Debug)]
struct RowAt {
    area: Area,
    grid: sheet::Grid,
    place: sheet::Place,
}

pub(crate) fn key(address: u32) -> u64 {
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

/// Keep the relative order of every field after a section's leading rows.
fn order_fields(rows: &mut [&Row<'_>], names: &[&str]) {
    rows.sort_by_key(|r| names.iter().position(|&name| name == r.field.name).unwrap_or(names.len()));
}

impl Cx<'_, '_> {
    fn write(&mut self, address: u32, bytes: Vec<u8>, label: &str) {
        if self.form {
            self.st.cursor.step(self.doc, self.tag, address, &bytes);
        }
        self.actions.push(write_action(self.tag, address, bytes, label));
    }

    /// After a widget: seal the edit when it ends (a committed typing, or
    /// a number box's scrub, `crate::ui::kit::number::number_settled`).
    fn after(&mut self) {
        if self.ui.is_item_deactivated_after_edit() || crate::ui::kit::number::number_settled() {
            self.actions.push(Action::Tag(TagAction::Seal));
        }
    }

    fn element(&mut self, at: u32, layout: &Arc<Layout>) {
        let mut shown = row::rows(self.doc, self.tag, at, layout, &self.st.context(&self.prefix));
        let root = self.form && self.depth == 0;
        // The section switch orders Vehicle, Unit and Object. Within
        // Vehicle, keep the driving controls together in either order.
        let vehicle = self.form && self.doc.tag(self.tag).is_some_and(|t| t.group.0 == *b"vehi");
        let seat = vehicle && self.depth == 1 && self.prefix.starts_with("seats[");
        if vehicle && (root || seat) {
            for r in &mut shown {
                if r.field.label.is_some() { continue; }
                let words = match (seat, r.field.name.as_str()) {
                    (false, "vehicle_type") => "Type",
                    (false, "vehicle_flags") => "Flags",
                    (true, "entry_marker_name") => "Entry marker",
                    (true, "yaw") => "Turn limits",
                    _ => continue,
                };
                r.label = words.to_owned();
            }
        }
        let (mut named, unnamed) = row::split(&shown);
        if seat {
            order_fields(&mut named, &["label", "entry_marker_name", "entry_radius", "yaw", "flags", "camera_tracks", "unit_hud_interface"]);
        }
        if !root && named.iter().all(|r| r.field.section.is_empty()) {
            return self.section_rows(at, layout, &named, &unnamed);
        }
        // Keep definition order within the two runs of each section.
        named.sort_by_key(|r| matches!(r.field.kind, Kind::Block(_)));
        if vehicle && root {
            order_fields(&mut named, &["vehicle_type", "vehicle_flags", "maximum_forward_speed", "maximum_reverse_speed", "turn_rate", "seats"]);
        }
        let own = named.iter().any(|r| r.field.section.is_empty());
        let mut n = 0;
        for section in crate::ui::tags::outline::section_order(&layout.fields, !self.st.storage_order) {
            let here: Vec<_> = named.iter().copied().filter(|r| r.field.section == section).collect();
            let foot: Vec<_> = unnamed.iter().copied().filter(|r| r.field.section == section).collect();
            if here.is_empty() && foot.is_empty() {
                continue;
            }
            // An element's own fields need no header of their own: the
            // list's is over them.
            if section.is_empty() && !root {
                self.section_rows(at, layout, &here, &foot);
            } else {
                self.section(n, at, layout, &section, &here, &foot, own);
                n += 1;
            }
        }
    }

    /// What the number `f` of the element being drawn is measured in, and
    /// how it is dragged.
    fn guide(&self, f: &Field) -> Option<field_units::Guide> {
        field_units::guide(self.doc.tag(self.tag)?.group, &format!("{}{}", self.prefix, f.name), f)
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
            form::note_line(ui, &format!("{}: outside the tag's address space", r.label));
            return;
        };
        match &f.kind {
            Kind::Block(child) => return self.block_bar(at, layout, r, child),
            Kind::Data => {
                if let Some(data) = &r.data {
                    self.data(at, layout, r, data);
                }
                return;
            }
            _ => {}
        }
        let Some(place) = self.row else { return };
        let width = place.place.w;
        if let Some(why) = f.storage_refusal() {
            self.shown_only(r, &hex_start(&b), &format!("{why}  {} bytes", b.len()));
            self.tail(r);
            return;
        }
        self.field_key(layout, r);
        let default = self.numeric_default(f);
        let unit = self.guide(f).and_then(|g| g.unit).and_then(|(u, _)| row::suffix(u));
        let numbers = crate::ui::kit::number::sheet_numbers(unit, default);
        // A reference's Open works on a read-only tag, and the kit's other
        // parts say why they are off themselves.
        let typed = matches!(
            f.kind,
            Kind::Int { .. } | Kind::Float { .. } | Kind::Word | Kind::Unknown { .. } | Kind::Text { .. } | Kind::StringId
        );
        let off = crate::ui::kit::field::state::read_only(ui, r.read_only.is_some() && typed && !matches!(f.kind, Kind::StringId));
        // A line under the field: an integer's refused input, a range
        // whose min is above its max.
        let mut note: Option<(String, [f32; 4])> = None;
        match &f.kind {
            // A colour field: its swatch, numbers and picker.
            _ if colour::form(f).is_some() => colour::row(self, r, &b),
            Kind::Text { len } => note = self.fixed_text(r, &b, *len, width),
            Kind::Int { bytes, signed, .. } => note = self.integers(r, &b, *bytes, *signed, width),
            Kind::Float { count, hint } => note = self.float(layout, r, &b, *count, *hint, width),
            Kind::Enum { bytes, values } => {
                let current = le(&b, 0, *bytes as usize) as u32;
                note = self.choice(r, current, values, width, default);
            }
            Kind::Flags { bytes, bits } => ui.group(|| self.flags(at, r, &b, *bytes, bits, width)),
            Kind::StringId => self.string_id(r, &b, width),
            // The id the row draws is the one `tag.reference` answers with.
            Kind::TagRef { groups } | Kind::Datum { groups } => {
                let id = reference::datum(&f.kind, &b).unwrap_or(u32::MAX);
                // A tag reference's kind word, which a missing tag is named by.
                let word = matches!(f.kind, Kind::TagRef { .. }).then(|| FourCC::from_u32(le(&b, 0, 4) as u32));
                note = self.reference(r, groups, id, word, width);
            }
            Kind::Word => {
                let mut v = le(&b, 0, 4);
                if self.boxed(r, None, width, None, |w| crate::ui::kit::number::number_hex(ui, "##v", &mut v, w, 4)) { // tip: the box round it has it
                    self.write(a, (v as u32).to_le_bytes().to_vec(), &f.name);
                }
                self.after();
            }
            Kind::Raw | Kind::RawSize { .. } | Kind::Bsp => {
                let words: Vec<String> = (0..w as usize / 4).map(|i| format!("{:#010x}", le(&b, 4 * i, 4))).collect();
                self.shown_only(r, &words.join(" "), "");
            }
            Kind::Pad { .. } => self.shown_only(r, &hex_start(&b), ""),
            Kind::Unknown { len } => ui.group(|| self.unknown(r, &b, *len, width)),
            Kind::Block(_) | Kind::Data => unreachable!(),
        }
        drop(numbers);
        off.end();
        // A stored value outside the definition's range (a retail value)
        // is kept as it is and said, amber, under the field.
        if note.is_none()
            && field_range::of(f).is_some()
            && field_range::outside(f, &field_range::numbers(&crate::app::tag_api::value(self.doc, self.tag, at, f))).is_some()
        {
            let words = field_range::words(f).unwrap_or_default();
            note = Some((format!("Outside its range ({words}): kept as it is."), theme::WARN));
        }
        // A control the pointer edits (a number box enters typing on its
        // release, a frame after the click) keeps the row in edit while it
        // is active, so Tab and Escape are the row's.
        if self.form && self.st.cursor.field(a) {
            let typed = r.read_only.is_none() && typed && (ui.is_item_active() || self.st.cursor.typing);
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
        self.tail(r);
        if let Some((text, ink)) = note {
            self.under_note(place, &text, ink);
        }
        self.picture_under(at, layout, r, place);
    }

    /// A box of the row's round a part of Dear ImGui's: a number of a run
    /// named by its axis, with the bar of how far it is between the ends
    /// the definition gives.
    fn boxed<T>(&self, r: &Row, axis: Option<&str>, width: f32, along: Option<f32>, draw: impl FnOnce(f32) -> T) -> T {
        let facts = self.facts(r);
        let name = rows::part_name(&r.label, axis);
        let tip = Tip::new(&name, rows::does(r)).note(&facts);
        // Mark the start of the scale even when the fill has zero width.
        // Keep the true fraction and never invent a range for a plain number.
        let axis = rows::axis_ink(axis).or_else(|| (along == Some(0.0)).then_some(crate::ui::kit::tokens::VALUE));
        field::Boxed { tip, width, icon: None, along, axis, change: self.change(r) }.show(self.ui, draw)
    }

    /// A value the page shows and nothing edits: raw words, padding, a
    /// value it cannot store. `why` says why.
    fn shown_only(&self, r: &Row, words: &str, why: &str) {
        let facts = self.facts(r);
        let does = if why.is_empty() { rows::does(r) } else { why };
        let tip = Tip::new(&r.label, does).note(&facts);
        let width = self.value_width();
        field::Shown { ink: theme::DIM, change: self.change(r), ..field::Shown::new("value", tip, words, width) }.show(self.ui);
    }

    /// Open the pick dialog for the row's field.
    fn open_picker(&mut self, r: &Row, what: picker::What) {
        let group = self.doc.tag(self.tag).map_or(FourCC(*b"????"), |t| t.group);
        let kept = show_as_key(group, &self.prefix, r.field.offset);
        let mut open = picker::Open::new(self.tag, r.address, r.field, &r.path, &r.label, kept, what);
        if what == picker::What::Reference {
            open.anchor = self.st.reference_anchor
                .filter(|&(tag, address, _)| tag == self.tag && address == r.address)
                .map(|(_, _, rect)| rect);
            open.from = crate::app::interact::LinkField::new(self.doc, self.st.link_map.as_deref(), self.tag, &r.path);
        }
        self.st.pick = Some(open);
    }

    /// An integer run: a box each ([`sheet::integer`]) between the storage
    /// type's bounds. A fraction typed into one (`2.75`) is refused, never
    /// stored as `2`: the value stays and the row says why under itself
    /// (the note returned).
    fn integers(&mut self, r: &Row, b: &[u8], bytes: u8, signed: bool, width: f32) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let f = r.field;
        let n = bytes as usize;
        let (lo, hi) = row::int_bounds(f).unwrap_or((i64::MIN, i64::MAX));
        let v: Vec<i64> = (0..b.len() / n.max(1))
            .map(|i| {
                let u = le(b, i * n, n);
                if signed { sign(u, n) } else { u as i64 }
            })
            .collect();
        let mut out = v.clone();
        let (mut changed, mut seal, mut refused) = (false, false, None);
        number_run(ui, width, v.len(), |i, cell| {
            let x = v[i];
            let along = if v.len() == 1 { along(f, x as f64).or_else(|| (x == 0).then_some(0.0)) } else { None };
            let got = self.boxed(r, row::axis(f, i), cell.width(), along, |w| {
                sheet::integer(ui, &format!("##v{i}"), x, w, 0.2, lo, hi, None)
            });
            self.part(r, i, cell);
            if let Some(taken) = got.taken {
                out[i] = taken;
                changed = true;
            }
            if got.refused.is_some() {
                sheet::refused_edge(ui);
            }
            // One the storage cannot hold is not offered.
            if let Some(over) = got.over
                && row::int_range(&f.kind).is_none_or(|(lo, hi)| (lo..=hi).contains(&over))
            {
                let number = over.to_le_bytes()[..n].to_vec();
                self.st.keep = Some(Keep { tag: self.tag, address: r.address, from: i * n, number, words: sheet::grouped(over) });
            }
            refused = refused.take().or(got.refused);
            seal |= ui.is_item_deactivated_after_edit() || crate::ui::kit::number::number_settled();
        });
        if changed {
            let mut bytes = Vec::with_capacity(b.len());
            for x in out {
                bytes.extend_from_slice(&x.to_le_bytes()[..n]);
            }
            self.write(r.address, bytes, &f.name);
        }
        if seal {
            self.actions.push(Action::Tag(TagAction::Seal));
        }
        self.refused(r, refused)
    }

    /// The note of a number row that refused what was typed. The row menu
    /// writes it all the same while the note stands ([`Keep`]).
    fn refused(&mut self, r: &Row, why: Option<String>) -> Option<(String, [f32; 4])> {
        let here = self.st.keep.as_ref().is_some_and(|k| k.tag == self.tag && k.address == r.address);
        let Some(why) = why else {
            if here {
                self.st.keep = None;
            }
            return None;
        };
        let how = if here { format!(" {} can keep it anyway.", host_shell::words::keys("Alt+Enter")) } else { String::new() };
        Some((format!("{why}{how}"), theme::ERROR))
    }

    /// A fixed text field (`char[n]`): one box of its characters,
    /// written NUL padded when the typing ends. Text it cannot hold is
    /// refused under the box (the note returned) and nothing is written.
    fn fixed_text(&mut self, r: &Row, b: &[u8], count: u32, width: f32) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let f = r.field;
        let key = (self.tag, r.address);
        let current = tags::registry::text(b);
        let mut text = self.st.text.remove(&key).unwrap_or_else(|| current.clone());
        // The counter shows while it is typed in, and leaves the whole box
        // for the value at rest.
        let editing = crate::ui::kit::field::state::editing_input(ui, "##v");
        let value = Area::here(ui, [width, size::field()]);
        let counter_w = if editing { ui.calc_text_size(format!("{count} / {count}"))[0] + 2.0 * space::FIELD } else { 0.0 };
        let cells = value.columns(&[Len::at_least(1.0), Len::Is(counter_w)], 0.0);
        let entered = self.boxed(r, None, value.width(), None, |_| field::typed(ui, "##v", &mut text, "None", cells[0].width()));
        let counter = cells[1].pad(Pad::sides(space::FIELD, 0.0));
        if !counter.is_empty() {
            let [x, y] = counter.corners().0;
            touch::text(ui, &theme::paint(), x, y, counter.height(), counter.width(), theme::DIM, &format!("{} / {count}", text.len()));
        }
        let active = ui.is_item_active();
        let edited = !ui.is_key_pressed(dear_imgui_rs::Key::Escape)
            && (entered || ui.is_item_deactivated_after_edit() || (active && ui.is_key_pressed(dear_imgui_rs::Key::Tab)));
        let mut refused = None;
        if edited && text != current {
            match tags::registry::text_bytes(&text, count) {
                Ok(bytes) => {
                    self.write(r.address, bytes, &f.name);
                    self.actions.push(Action::Tag(TagAction::Seal));
                }
                Err(why) => {
                    text = current;
                    refused = Some(why);
                }
            }
        } else if active {
            refused = tags::registry::text_bytes(&text, count).err();
        } else {
            // Follow undo and edits made elsewhere.
            text = current;
        }
        self.st.text.insert(key, text);
        refused.map(|why| (why, theme::ERROR))
    }

    /// A float run: a box each, trimmed at rest (an angle in degrees;
    /// stored in radians), the axes in their colours. A run of 2 to 6
    /// viewed another way (**View as** in the row menu) is its summary,
    /// which opens the math popover. A range whose min is above its max is
    /// saved as it is, with an amber note (the note returned).
    fn float(&mut self, layout: &Layout, r: &Row, b: &[u8], count: u32, hint: Hint, width: f32) -> Option<(String, [f32; 4])> {
        let ui = self.ui;
        let (a, f) = (r.address, r.field);
        let value = Area::here(ui, [width, size::field()]);
        let steer = self.steer_room(r, value.width(), count as f32 * (RUN_MIN + RUN_GAP) - RUN_GAP);
        // One button beside a field: Steer in 3D, or its picture.
        let opens = if steer.is_none() { self.picture_room(layout, r, value.width()) } else { None };
        let width = steer.map(|room| room.width).or(opens.map(|room| room.width)).unwrap_or(value.width());
        let mut v: Vec<f32> = (0..count as usize).map(|i| f32::from_bits(le(b, 4 * i, 4) as u32)).collect();
        let run = view_as::eligible(count as usize);
        let chosen = if run { self.chosen_view(f, count as usize) } else { None };
        let mut open_math = self.math_asked.take_if(|at| *at == a).is_some();
        let mut refused: Option<String> = None;
        if let Some(kind) = chosen {
            let text = view_as::summary(kind, &view_as::display(kind, &v, false));
            let facts = self.facts(r);
            let tip = Tip::new(&r.label, "Opens the math tool").note(&facts);
            open_math |= field::Shown { change: self.change(r), ..field::Shown::new("view-summary", tip, &text, width) }.show(ui).clicked;
            self.view_as_popover(a, f, &v, chosen, open_math);
        } else {
            let degrees = hint == Hint::Angle;
            let precision = if degrees { 2 } else { 4 };
            // A drag moves by the field's own step (app/field_units.rs), and
            // the box fills over the range it is known to have.
            let guide = self.guide(f);
            let speed = guide.map_or(0.01, |g| g.step as f32);
            let over = guide.filter(|g| count == 1 && g.fills()).and_then(|g| g.span);
            number_run(ui, width, v.len(), |i, cell| {
                let mut shown = if degrees { v[i].to_degrees() } else { v[i] };
                let was = shown;
                let along = over.map(|(lo, hi, _)| crate::ui::kit::number::bar_fraction(shown, lo as f32, hi as f32))
                    .or_else(|| (count == 1 && shown == 0.0).then_some(0.0));
                let changed = self.boxed(r, row::axis(f, i), cell.width(), along, |w| {
                    crate::ui::kit::number::number_f32(ui, &format!("##v-{i}"), &mut shown, w, speed, precision) // tip: the box round it has it
                })
                    // Degrees typed back as the box shows them are the radians
                    // stored, not their two places.
                    && !(degrees && format!("{was:.precision$}") == format!("{shown:.precision$}"));
                // A number outside the definition's range is refused, the
                // value kept (`app::field_range`).
                let stored = if degrees { shown.to_radians() } else { shown };
                let verdict = changed.then(|| match field_range::outside(f, &[f64::from(stored)]) {
                    Some(x) => {
                        let number = stored.to_le_bytes().to_vec();
                        self.st.keep = Some(Keep { tag: self.tag, address: a, from: 4 * i, number, words: x.to_string() });
                        Err(format!("{x} is out of range: must be {}.", field_range::words(f).unwrap_or_default()))
                    }
                    None => Ok(()),
                });
                if verdict == Some(Ok(())) {
                    v[i] = stored;
                    // Keep the untouched components bit-exact.
                    let mut out = b.to_vec();
                    out[4 * i..4 * i + 4].copy_from_slice(&stored.to_le_bytes());
                    self.write(a, out, &f.name);
                }
                refused = refused.take().or(sheet::checked(ui, verdict));
                self.after();
                self.part(r, i, cell);
                if run && i + 1 == v.len() {
                    // The popup anchors to this box before the run ends.
                    self.view_as_popover(a, f, &v, chosen, open_math);
                }
            });
        }
        let range = v.len() == 2 && (hint == Hint::Bounds || f.axes == ["min", "max"]);
        let one_line = width >= 2.0 * RUN_MIN + RUN_GAP;
        if chosen.is_none() && one_line && v.len() == 2 && (range || self.pictured(layout, r) == Some(field_pictures::Kind::Range)) {
            let shown: Vec<f32> = v.iter().map(|x| if hint == Hint::Angle { x.to_degrees() } else { *x }).collect();
            self.range_track(r, &shown, value.columns(&[Len::Is(width)], 0.0)[0]);
        }
        if let Some(words) = self.picture_words(layout, r) {
            let ink = theme::DIM;
            let w = ui.calc_text_size(&words)[0];
            let right = value.columns(&[Len::Is(width)], 0.0)[0].pad(Pad::sides(space::WORD, 0.0));
            // Its own number keeps the left of the box.
            if w < right.width() * 0.7 {
                let words_at = right.stick(crate::ui::kit::layout::Stick::Right, [w, right.height()]).corners().0;
                touch::text(ui, &theme::paint(), words_at[0], words_at[1], right.height(), w + 1.0, ink, &words);
            }
        }
        if let Some(room) = steer {
            self.steer_beside(r, room);
        }
        if let Some(room) = opens {
            self.picture_beside(layout, r, room);
        }
        if let Some(note) = self.refused(r, refused) {
            return Some(note);
        }
        if range { sheet::bounds_note(v[0], v[1]).map(|text| (text, theme::WARN)) } else { None }
    }

    /// A value nothing names, shown as its bits suggest or as **Show as**
    /// says.
    fn unknown(&mut self, r: &Row, b: &[u8], len: u32, width: f32) {
        let ui = self.ui;
        let (a, f) = (r.address, r.field);
        let v = le(b, 0, len as usize) as u32;
        let group = self.doc.tag(self.tag).map_or(FourCC(*b"????"), |t| t.group);
        let key = show_as_key(group, &self.prefix, f.offset);
        let view = shown_as(&self.st.settings, &key, f, v);
        let n = len as usize;
        let show_as = Button::new("show-as", SHOW_AS, "Chooses how the value shows, for this field of every tag of the kind").beside_field();
        let button_w = show_as.natural(ui);
        let draw = |i, cell: Area| {
            if i == 1 {
                let pressed = show_as.width(cell.width()).show(ui);
                self.part(r, 1, cell);
                if pressed || self.part_pressed(r) == Some(1) {
                    self.open_picker(r, picker::What::ShowAs);
                }
                return;
            }
            let out = self.boxed(r, None, cell.width(), None, |w| match view {
                View::Float => {
                    let mut x = f32::from_bits(v);
                    crate::ui::kit::number::number_f32(ui, "##v", &mut x, w, 0.01, 4).then(|| x.to_le_bytes().to_vec()) // tip: the box round it has it
                }
                View::Hex => {
                    let mut x = u64::from(v);
                    crate::ui::kit::number::number_hex(ui, "##v", &mut x, w, n).then(|| x.to_le_bytes()[..n].to_vec()) // tip: the box round it has it
                }
                View::Int => {
                    let mut x = sign(u64::from(v), n);
                    let lim = 1i64 << (8 * n - 1);
                    crate::ui::kit::number::number_i64(ui, "##v", &mut x, w, 0.2, -lim, lim - 1).then(|| x.to_le_bytes()[..n].to_vec()) // tip: the box round it has it
                }
            });
            if let Some(bytes) = out {
                self.write(a, bytes, &f.name);
            }
            self.after();
            self.part(r, 0, cell);
        };
        let height = size::field();
        if width >= RUN_MIN + RUN_GAP + button_w {
            layout::across(ui, [width, height], &[Len::REST, Len::Is(button_w)], RUN_GAP, draw);
        } else {
            layout::flow(ui, width, [RUN_GAP; 2], &[[width, height], [button_w, height]], draw);
        }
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

    /// The bytes of an open data field, in the value column.
    fn data_bytes(&mut self, r: &Row, place: RowAt, n: u32, a: u32) {
        let ui = self.ui;
        let shown = n.min(DATA_SHOWN);
        let Some(bytes) = self.doc.read(self.tag, a, shown) else {
            return self.under_note(place, "Its bytes are outside the tag's address space", theme::DIM);
        };
        let editable = r.read_only.is_none() && n <= DATA_SHOWN;
        let current = hex_lines(&bytes);
        let text = self.st.text.entry((self.tag, a)).or_insert_with(|| current.clone());
        let lines = (shown as f32 / 16.0).ceil().clamp(2.0, 16.0);
        let size = [place.place.w, lines * ui.text_line_height_with_spacing()];
        let flags = if editable { dear_imgui_rs::InputTextMultilineFlags::empty() } else { dear_imgui_rs::InputTextMultilineFlags::READ_ONLY };
        let pad = Pad { left: place.place.x, bottom: size::form_field(), ..Pad::default() };
        let (done, active) = layout::column_wide(ui, place.area.width(), |column| {
            column.inset(pad, |value| {
                value.put(|_| {
                    field::area_flags(ui, "hex", Tip::new("Bytes", "The field's data as hex digits, 16 bytes to a line"), text, size, flags);
                    (ui.is_item_deactivated_after_edit(), ui.is_item_active())
                })
            })
        });
        if n > DATA_SHOWN {
            let words = format!("The first {DATA_SHOWN} of {n} bytes; more than that is edited elsewhere");
            self.under_note(place, &words, theme::DIM);
        }
        if done && editable {
            let typed = self.st.text.remove(&(self.tag, a)).unwrap_or_default();
            match parse_hex(&typed) {
                Some(new) if new.len() == bytes.len() => {
                    if new != bytes {
                        self.write(a, new, &r.field.name);
                        self.actions.push(Action::Tag(TagAction::Seal));
                    }
                }
                _ => {
                    self.st.problem = Some(format!(
                        "{}: type exactly {} hex bytes (data keeps its length)",
                        r.field.name,
                        bytes.len()
                    ))
                }
            }
        } else if !active {
            self.st.text.insert((self.tag, a), current);
        }
    }
}

/// How far `v`, as the form shows it, is between the ends the definition
/// gives it.
fn along(f: &Field, v: f64) -> Option<f32> {
    let range = field_range::of(f)?;
    Some(crate::ui::kit::number::bar_fraction(v as f32, range.min? as f32, range.max? as f32))
}

/// The first bytes of a value nothing edits.
fn hex_start(b: &[u8]) -> String {
    let more = if b.len() > 16 { " \u{2026}" } else { "" };
    format!("{}{more}", hex(&b[..b.len().min(16)]).to_ascii_uppercase())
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
        assert_eq!(run_layout(3, sheet::VALUE), (3, (sheet::VALUE - 2.0 * RUN_GAP) / 3.0));
        assert_eq!(run_layout(2, 2.0 * RUN_MIN + RUN_GAP), (2, RUN_MIN));
        for width in [RUN_MIN, 96.0, 164.0, 280.0, sheet::VALUE] {
            let (columns, each) = run_layout(32, width);
            assert!(columns < 32 && each >= RUN_MIN);
            assert!(each * columns as f32 + RUN_GAP * (columns - 1) as f32 <= width + 0.01);
        }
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
                            panel_with_marks(ui, doc, tag_tests::weap_id(), path, st, &mut actions, None, &mut |_, _| {});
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

        fn frame(h: &mut Headless, app: &mut crate::App, st: &mut PanelState) {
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
        }

        fn click(h: &mut Headless, app: &mut crate::App, st: &mut PanelState, label: &str) {
            let pos = h.scene.find(label).expect(label).1;
            for down in [false, true, false, false, false] {
                h.mouse(pos, down);
                frame(h, app, st);
            }
        }

        #[test]
        fn reference_pick_waits_for_use_it_and_undo_restores_the_reference() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("pick-reference");
            let (mut app, ..) = tag_tests::app(&dir);
            let tag = tag_tests::weap_id();
            let mut st = PanelState::default();
            st.settings.form.set_open(tag, "parts", true);
            for _ in 0..3 {
                frame(&mut h, &mut app, &mut st);
            }
            let read = |app: &crate::App| app.tags.read(tag, tag_tests::PARTS + 4, 4).unwrap();
            let before = read(&app);
            click(&mut h, &mut app, &mut st, "##ref-pick");
            click(&mut h, &mut app, &mut st, "No tag##pick-none");
            assert_eq!(read(&app), before);
            click(&mut h, &mut app, &mut st, "###pick-use");
            assert_eq!(read(&app), u32::MAX.to_le_bytes());
            assert!(h.scene.find("###pick-use").is_err());
            app.dispatch(Action::Undo);
            assert_eq!(read(&app), before);
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn an_empty_reference_picks_from_its_anchored_list() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("pick-empty-reference");
            let (mut app, ..) = tag_tests::app(&dir);
            let tag = tag_tests::weap_id();
            let kit = scenario_edit::fixture::id(3);
            let mut st = PanelState::default();
            st.follow(&app);
            st.settings.form.set_open(tag, "parts", true);
            st.focus_field(tag, crate::app::tag_api::field_focus(&app.tags, tag, "parts[1].item").unwrap());
            for _ in 0..3 {
                frame(&mut h, &mut app, &mut st);
            }
            let read = |app: &crate::App| app.tags.read(tag, tag_tests::PARTS + 0xc + 4, 4).unwrap();
            assert_eq!(read(&app), u32::MAX.to_le_bytes());
            click(&mut h, &mut app, &mut st, "##ref-pick");
            assert_eq!(read(&app), u32::MAX.to_le_bytes(), "opening the list makes no edit");
            click(&mut h, &mut app, &mut st, &format!("###link-choice-{}", kit.0));
            assert_eq!(read(&app), kit.0.to_le_bytes());
            app.dispatch(Action::Undo);
            assert_eq!(read(&app), u32::MAX.to_le_bytes());
            let _ = std::fs::remove_dir_all(&dir);
        }
        /// A choice opens its list under its field, the one in effect in
        /// sight. Picking a row writes its value as one undo step and closes
        /// the list.
        #[test]
        fn a_choice_opens_its_list_under_its_field() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("combo");
            let (mut app, ..) = tag_tests::app_with_registry(&dir, tag_tests::kinds_source(), tag_tests::kinds_registry());
            let mut st = PanelState::default();
            for _ in 0..3 {
                frame(&mut h, &mut app, &mut st);
            }
            let field = rect(&h, "Needler###choice");
            assert!(h.scene.find("Shotgun###menu-choice-1").is_err());
            click(&mut h, &mut app, &mut st, "Needler###choice");
            let on = rect(&h, "Needler###menu-choice-2");
            let first = rect(&h, "###menu-choice-0");
            assert!(first[1] >= field[3] && first[1] - field[3] < 12.0, "the list starts under the field: {field:?} {first:?}");
            assert!(on[1] > first[1] && on[0] < field[2] && on[2] > field[0], "with the choice in effect in it: {field:?} {on:?}");
            click(&mut h, &mut app, &mut st, "Shotgun###menu-choice-1");
            assert!(h.scene.find("Shotgun###menu-choice-1").is_err());
            let read = |app: &crate::App| app.tags.read(tag_tests::weap_id(), tag_tests::WEAP + 6, 2).unwrap();
            assert_eq!(read(&app), [1, 0]);
            app.dispatch(Action::Undo);
            assert_eq!(read(&app), [2, 0]);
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

        /// The part whose id is `id`, whatever its words are.
        #[track_caller]
        fn part(h: &Headless, id: &str) -> [f32; 4] {
            let end = format!("###{id}");
            items(h).iter().find(|i| i.label.ends_with(&end)).unwrap_or_else(|| panic!("no {id}")).rect
        }

        /// A number, a choice, a list of flags and a reference stand in the
        /// one value column beside their names, and go under them from the
        /// same x where there is no room.
        #[test]
        fn every_field_stands_in_the_one_value_column() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("widths");
            let (app, ..) = tag_tests::app(&dir);
            let mut st = PanelState::default();
            let flag = format!("flags-{:x}-0", tag_tests::WEAP + 4);
            for (width, under) in [(900.0, false), (420.0, false), (250.0, true)] {
                draw(&mut h, &app.tags, &[], &mut st, width, 0.0);
                let rows = [("speed", rect(&h, "##v-0")), ("mode", part(&h, "choice")), ("flags", part(&h, &flag))];
                let x = rows[1].1[0];
                for (path, field) in rows {
                    let name = part(&h, &format!("{path}-name"));
                    // A flag stands inside its list's line.
                    assert!((field[0] - x).abs() <= 1.0, "{width}: {path} at {} beside {x}", field[0]);
                    if under {
                        assert!(field[1] >= name[3] - 1.0, "{width}: {path} under its name: {name:?} {field:?}");
                    } else {
                        assert!(field[0] >= name[2] && field[1] < name[3], "{width}: {path} beside its name: {name:?} {field:?}");
                    }
                }
                let choice = rows[1].1;
                assert!(choice[2] - choice[0] <= sheet::VALUE + 0.5, "{width}: {choice:?}");
                if width == 900.0 {
                    assert!((choice[2] - choice[0] - sheet::VALUE).abs() < 0.5, "the whole column: {choice:?}");
                }
                inside(&h, width);
            }
            // The first part names the kit, the second no tag: one field.
            let parts = tag_tests::WEAP + 8 - app.tags.tag(tag_tests::weap_id()).unwrap().address;
            let [filled, empty] = [0, 1].map(|index| {
                draw(&mut h, &app.tags, &[(parts, index)], &mut st, 900.0, 0.0);
                part(&h, "ref")
            });
            assert_eq!(filled[0], empty[0], "filled and empty alike");
            assert!(filled[2] <= empty[2], "its tools stand inside the column: {filled:?} {empty:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Rows far in keep their names whole and stay inside the window.
        #[test]
        fn a_deep_row_goes_under_its_name_inside_the_window() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("deep");
            let (app, ..) = tag_tests::app(&dir);
            let mut st = PanelState::default();
            draw(&mut h, &app.tags, &[], &mut st, 420.0, 250.0);
            let (name, choice) = (part(&h, "mode-name"), part(&h, "choice"));
            assert!(name[0] >= 250.0, "indented: {name:?}");
            assert!(choice[1] >= name[3] - 1.0, "under: {name:?} {choice:?}");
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

        /// Fields of an inherited section, of the kind's own and of an open
        /// list's entry align within their own column of fields.
        #[test]
        fn the_value_column_keeps_its_place_at_every_depth() {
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
            let root = app.tags.tag(tag).unwrap().address;
            for section in ["item", ""] {
                st.sections.insert((tag, root, section.into()), true);
            }
            st.settings.form.set_open(tag, "parts", true);
            for width in [420.0, 620.0, 720.0, 900.0] {
                draw_form(&mut h, &app.tags, &mut st, width);
                let (speed, mode, item) = (rect(&h, "##v-0"), part(&h, "choice"), part(&h, "ref"));
                assert!((speed[0] - mode[0]).abs() < 1.0, "{width}: {speed:?} {mode:?}");
                if let Ok((edge, _)) = h.scene.find(&format!("##list-{:x}-{:x}-width", tag.0, root + 8)) {
                    assert!(item[0] >= edge[2] + 110.0, "{width}: the entry keeps its label: {item:?} {edge:?}");
                    assert!(item[0] <= edge[2] + 124.0, "{width}: the entry leaves room for its value: {item:?} {edge:?}");
                } else {
                    assert!((item[0] - mode[0]).abs() < 1.0, "{width}: an entry's field: {item:?} {mode:?}");
                }
                inside(&h, width);
            }
            st.beside_hits = true;
            draw_form(&mut h, &app.tags, &mut st, 560.0);
            let mode = part(&h, "choice");
            assert!((mode[2] - mode[0] - crate::ui::kit::tokens::size::FIND_VALUE).abs() <= 1.0, "search keeps space for the old value: {mode:?}");
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// A field no definition names is a row like any other, with the
        /// button that picks how it shows at the end of its field.
        #[test]
        fn an_unnamed_field_is_a_row_with_show_as() {
            let Some((_turn, mut h)) = headless() else { return };
            let dir = temp("unnamed");
            let (app, ..) = tag_tests::app_partial(&dir);
            let mut st = PanelState::default();
            st.settings.unnamed = true;
            draw(&mut h, &app.tags, &[], &mut st, 700.0, 0.0);
            let row = st.drawn.iter().find(|d| d.path == "+0x6").expect("the unnamed row is drawn");
            assert!(!row.edited);
            let (name, show_as) = (part(&h, "+0x6-name"), part(&h, "show-as"));
            assert!(show_as[0] > name[2] && show_as[1] < name[3], "{name:?} {show_as:?}");
            inside(&h, 700.0);
            let _ = std::fs::remove_dir_all(&dir);
        }

        /// Draw exactly one frame so the same control can be driven by
        /// mouse and keyboard and every entry read can be accounted for.
        fn list_frame(h: &mut Headless, picked: &mut crate::ui::kit::list::Picked, n: usize, width: f32) -> Vec<usize> {
            use crate::ui::kit::list::{BlockList, Entry};
            let reads = std::cell::RefCell::new(Vec::new());
            let entry = |i: usize| {
                reads.borrow_mut().push(i);
                Entry { name: format!("Seat {i}"), facts: "Driver".into() }
            };
            h.draw(|ui| {
                let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::WindowPadding([0.0; 2]));
                ui.window("Fields###fields-test")
                    .position([0.0, 0.0], Condition::Always)
                    .size([width, 800.0], Condition::Always)
                    .flags(WindowFlags::NO_TITLE_BAR | WindowFlags::NO_SAVED_SETTINGS)
                    .build(|| {
                        let list = BlockList::new("seats", "Seats", n, &entry);
                        list.show(ui, picked, &mut true, || ui.dummy([40.0, 24.0]));
                    });
            }).unwrap();
            reads.into_inner()
        }

        #[test]
        fn opening_five_thousand_reads_only_the_visible_entries_and_enter_picks() {
            use dear_imgui_rs::Key;
            let Some((_turn, mut h)) = headless() else { return };
            let mut picked = crate::ui::kit::list::Picked::one(4000);
            let draw = |h: &mut Headless, picked: &mut crate::ui::kit::list::Picked| {
                let reads = list_frame(h, picked, 5000, 640.0);
                assert!(reads.len() <= 10 && reads.iter().all(|i| (3996..=4005).contains(i)), "{reads:?}");
            };
            for _ in 0..3 {
                draw(&mut h, &mut picked);
            }
            let [x, y, r, b] = part(&h, "seats-pick");
            for down in [false, true, false, false, false] {
                h.mouse([(x + r) / 2.0, (y + b) / 2.0], down);
                draw(&mut h, &mut picked);
            }
            rect(&h, "###seats-4000");
            for down in [true, false] {
                h.hold(Key::DownArrow, down);
                draw(&mut h, &mut picked);
                assert_eq!(picked.on, 4000, "a preview leaves the fields alone");
            }
            h.hold(Key::Enter, true);
            draw(&mut h, &mut picked);
            h.hold(Key::Enter, false);
            draw(&mut h, &mut picked);
            assert_eq!(picked.on, 4001);
            assert!(h.scene.find("###seats-4001").is_err());
        }

        #[test]
        fn typing_an_entry_number_previews_it_and_escape_keeps_the_pick() {
            use dear_imgui_rs::Key;
            let Some((_turn, mut h)) = headless() else { return };
            let mut picked = crate::ui::kit::list::Picked::one(2);
            for _ in 0..3 {
                list_frame(&mut h, &mut picked, 5000, 640.0);
            }
            let [x, y, r, b] = part(&h, "seats-pick");
            for down in [false, true, false, false, false] {
                h.mouse([(x + r) / 2.0, (y + b) / 2.0], down);
                list_frame(&mut h, &mut picked, 5000, 640.0);
            }
            h.type_text("4999");
            for _ in 0..3 {
                list_frame(&mut h, &mut picked, 5000, 640.0);
            }
            rect(&h, "###seats-4999");
            assert!(h.scene.find("###seats-2").is_err());
            for down in [true, false] {
                h.hold(Key::Escape, down);
                list_frame(&mut h, &mut picked, 5000, 640.0);
            }
            assert_eq!(picked.on, 2);
            assert!(h.scene.find("###seats-4999").is_err());
        }

        #[test]
        fn down_on_the_side_shows_the_next_entry_and_tab_enters_its_first_field() {
            use dear_imgui_rs::Key;
            let Some((_turn, mut h)) = headless() else { return };
            let dir = crate::app::shell_tests::Temp::new("side-keys");
            let (mut app, ..) = tag_tests::app(&dir.0);
            let mut st = PanelState::default();
            for _ in 0..3 {
                frame(&mut h, &mut app, &mut st);
            }
            click(&mut h, &mut app, &mut st, "Parts###list-");
            let tag = tag_tests::weap_id();
            let pair = tag_tests::WEAP + 8;
            rect(&h, &format!("###list-{:x}-{pair:x}-1", tag.0));
            let press = |h: &mut Headless, app: &mut crate::App, st: &mut PanelState, key| {
                for down in [true, false] {
                    h.hold(key, down);
                    frame(h, app, st);
                }
            };
            press(&mut h, &mut app, &mut st, Key::DownArrow);
            assert_eq!(st.settings.form.element(tag, "parts"), 1);
            assert!(st.cursor_on(pair));
            assert!(st.drawn.iter().any(|d| d.path == "parts[1].item"));
            press(&mut h, &mut app, &mut st, Key::Tab);
            assert!(st.cursor_on(tag_tests::PARTS + 0xc));
        }

        #[test]
        fn the_side_scrolls_to_the_pick_and_keeps_it_across_a_resize() {
            let Some((_turn, mut h)) = headless() else { return };
            let mut picked = crate::ui::kit::list::Picked::one(0);
            for _ in 0..3 {
                list_frame(&mut h, &mut picked, 40, 900.0);
            }
            let [_, top, _, bottom] = rect(&h, "###seats-0");
            assert_eq!(bottom - top, crate::ui::kit::tokens::size::form_row());
            picked.follow(39, [38, 39]);
            for width in [900.0, 260.0, 900.0] {
                for _ in 0..3 {
                    list_frame(&mut h, &mut picked, 40, width);
                }
                assert_eq!(picked.on, 39);
                assert_eq!(picked.all.iter().copied().collect::<Vec<_>>(), [38, 39]);
                assert_eq!(h.scene.find("###seats-39").is_ok(), width >= 720.0);
                assert!(h.scene.find("###seats-0").is_err());
                assert!(rect(&h, "##seats-more")[2] <= width);
                assert!(rect(&h, "##seats-tool-0")[2] <= width);
                rect(&h, "2 picked###seats-pick");
            }
        }

        #[test]
        fn empty_and_single_entry_titles_need_no_picker_arrows() {
            let Some((_turn, mut h)) = headless() else { return };
            let mut picked = crate::ui::kit::list::Picked::default();
            for n in [0, 1] {
                for _ in 0..3 {
                    assert_eq!(list_frame(&mut h, &mut picked, n, 260.0).len(), n);
                }
                rect(&h, if n == 0 { "None###seats-pick" } else { "0  Seat 0###seats-pick" });
                rect(&h, "##seats-tool-0");
                assert_eq!(h.scene.find("##seats-more").is_ok(), n == 1);
                for id in ["##seats-prev", "##seats-next", "###seats-0"] {
                    assert!(h.scene.find(id).is_err());
                }
            }
        }

        /// The title of a large list takes no rows from the entry's fields.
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
            let list = format!("###list-{:x}-{:x}-", tag.0, tag_tests::WEAP + 8);
            let entries = |h: &Headless| {
                items(h).iter().filter(|i| i.label.split_once(&list).is_some_and(|(_, n)| n.parse::<u32>().is_ok())).count()
            };
            let mut st = PanelState::default();
            st.settings.form.set_open(tag, "parts", true);
            draw(&mut h, &app.tags, &[], &mut st, 700.0, 0.0);
            assert_eq!(entries(&h), 0, "picker closed");
            part(&h, &format!("list-{:x}-{:x}-pick", tag.0, tag_tests::WEAP + 8));

            let focus = crate::app::tag_api::field_focus(&app.tags, tag, "parts[150].value").unwrap();
            st.focus_field(tag, focus);
            for width in [700.0, 260.0] {
                draw(&mut h, &app.tags, &[], &mut st, width, 0.0);
                let rows: Vec<_> = st.drawn.iter().map(|d| d.path.as_str()).collect();
                assert_eq!(rows, ["speed", "flags", "mode", "parts", "parts[150].item", "parts[150].value"], "{width}");
                assert_eq!(entries(&h), 0, "{width}: picker closed");
                inside(&h, width);
            }
            let mut view = st.settings.form.table(tag, "parts");
            view.table = true;
            st.settings.form.set_table(tag, "parts", view);
            crate::probe::want(vec!["##table-filter".into()]);
            draw(&mut h, &app.tags, &[], &mut st, 900.0, 0.0);
            crate::probe::want(Vec::new());
            assert_eq!(entries(&h), 0, "the table replaces the compact entries");
            assert!(h.scene.find("##table-filter").is_ok());
            rect(&h, &format!("###entry-{:x}-150", tag_tests::WEAP + 8));
            assert!(st.drawn.iter().any(|d| d.path == "parts[150].value"));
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

        /// Speed fits beside its label with the panes beside the form and
        /// with those at its right folded. A drag is one undo step, Tab keeps a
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
            // Its form, whichever view it opens on.
            h.step(&mut app, &Step::Click("###tag-lens-0".into(), Button::Left)).unwrap();
            h.step(&mut app, &Step::Wait(3)).unwrap();

            let form = app.tag_views.live.drawn.form.expect("the form");
            let narrow = form[2] - form[0];
            let label = rect(&h, "###speed-name");
            let value = rect(&h, "##v-0");
            let y = (value[1] + value[3]) * 0.5;
            assert!(value[0] >= label[2] && label[1] < y && label[3] > y, "beside: {label:?} {value:?}");
            assert!(value[2] - value[0] >= sheet::S && value[2] <= form[2], "{form:?} {value:?}");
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
            assert!(crate::ui::kit::number::number_typing().is_some(), "one click puts the box in typing");
            h.step(&mut app, &Step::Type("4".into())).unwrap();
            assert_eq!(crate::ui::kit::number::number_typing().as_deref(), Some("4"), "the typed text replaces the value");
            h.step(&mut app, &Step::Key(dear_imgui_rs::Key::Tab, 1)).unwrap();
            h.step(&mut app, &Step::Wait(2)).unwrap();
            assert_eq!(speed(&app), 4.0, "Tab keeps the typed value; still typing: {:?}", crate::ui::kit::number::number_typing());

            assert!(
                h.studio.tags.panel.cursor_on(tag_tests::WEAP + 4),
                "Tab reaches Flags; cursor at {}, editing {}, outline {}, typing {:?}",
                h.studio.tags.panel.cursor_at(),
                h.studio.tags.panel.editing_row(),
                h.studio.tags.panel.cursor_by_keys(),
                crate::ui::kit::number::number_typing()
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
            rect(&h, "###speed-name");
            assert_eq!(speed(&app), 4.0);
            let row = h.studio.tags.panel.drawn.iter().find(|d| d.path == "speed").expect("the form is drawn again");
            assert!(row.edited, "marked edited after the trip");

            app.frame.aside_folded = true;
            h.step(&mut app, &Step::Wait(4)).unwrap();
            let form = app.tag_views.live.drawn.form.expect("the form");
            assert!(form[2] - form[0] > narrow, "folding the panes widens the form: {form:?}");
            let label = rect(&h, "###speed-name");
            let value = rect(&h, "##v-0");
            let y = (label[1] + label[3]) * 0.5;
            assert!(value[0] >= label[2] && value[1] < y && value[3] > y, "beside its label: {label:?} {value:?}");
            drop(turn);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }
}
