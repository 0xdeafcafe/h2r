//! Studio's keyboard command bar (docs/apps/studio/studio-redesign.md,
//! "Command bar"; docs/apps/studio/frame.md, "Command bar"): a floating
//! panel with one input over a filter strip and the open context, then
//! results in sections, each with a dim header and its count, and a
//! preview of the selected result at the right: by kind a tag's picture or
//! sound, a voice, an item or a level, below its quick actions (`Quick`,
//! each with keys in [`keys`]). A tag row reads name, folder
//! ([`identity`]) and type. With a tag open its fields come first
//! (`fields::find` through `command.list`), then commands, tags and the
//! other destinations. Local clicks and keyboard picks run on the same
//! API instance as socket clients (`command.list`, `command.run`),
//! including its registered providers.
use std::collections::HashSet;

use dear_imgui_rs::{
    DrawListMut, InputTextCallback, Key, ListClipper, MouseButton, Ui, WindowFlags, WindowHoveredFlags,
};
use serde_json::{Value, json};
use studio_proto::method as m;

use super::controls::fit_text;
use super::map_list::MapListUi;
use super::palette_pane::{ItemInfo, VoiceInfo};
use super::tags::preview::{self, Card, PeekKind, Sound, Visual};
use crate::api::Api;
use super::controls;
use crate::app::graph::Address;
use crate::app::{Action, App};
use crate::app::chat_session::{ChatLink, SendState};
use crate::theme::{self, icon};
use crate::viewport::Gpu;
use map::FourCC;
use tags::repo::TagKey;

mod identity;
pub(super) mod keys;
use keys::{Filter, Shortcut};

const POPUP: &str = "Command bar###palette";
/// Rows the bar asks `command.list` for: the open tag's fields, and the
/// other kinds together.
const LIMIT: usize = 200;
/// Rows the fields section shows before its `N more` row, when other
/// sections share the list.
const FIELD_CAP: usize = 8;
/// Rows any other section shows before its `N more` row.
const SECTION_CAP: usize = 5;
/// Rows Page Up and Page Down move: about a list's height.
const ROWS: usize = 15;
/// The panel's widest and tallest, in points (capped by the viewport).
const PANEL_W: f32 = 980.0;
const PANEL_H: f32 = 540.0;
/// The sending card's line on where the reply opens.
const REPLY_LINE: &str = "The reply opens in the Agent panel, in the Console below.";
/// The list's share of the panel's width; the preview takes the rest.
const LIST_SHARE: f32 = 0.58;
/// How long the selection holds still before its preview is read, so
/// typing and arrowing never wait on one.
const SETTLE: f32 = 0.15;
/// Maps a tag's "used by" line names before `+N`.
const MAPS_SHOWN: usize = 6;

#[derive(Clone, Copy, Default)]
pub(super) enum Mode {
    #[default]
    All,
    Open,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::All => "all",
            Self::Open => "open",
        }
    }
}

/// One line of the result list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Item {
    /// A section's dim header and its row count.
    Header { section: Section, count: usize },
    /// `entries[i]`.
    Entry(usize),
    /// The rows a capped section leaves out; Enter or a click shows them.
    More { section: Section, hidden: usize },
    /// Send the query to the agent (docs/apps/studio/studio-chat.md,
    /// "One bar").
    Ask,
}

/// Where the Ask row sits: first (Enter sends) or after the results.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AskAt {
    First,
    Last,
}

/// The Ask row's place for `query` over `entries` in `mode`: none for an
/// empty query or in Go to; first when the bar was opened from the Agent
/// panel (`agent`) or the routing sends the text to the agent
/// ([`crate::api::command::route`]), else last.
fn ask_at(mode: Mode, query: &str, entries: &[Value], agent: bool) -> Option<AskAt> {
    use crate::api::command::{Route, route};
    if matches!(mode, Mode::Open) || query.trim().is_empty() {
        return None;
    }
    Some(if agent || route(query, entries) == Route::Ask { AskAt::First } else { AskAt::Last })
}

impl Item {
    fn selectable(self) -> bool {
        !matches!(self, Item::Header { .. })
    }
}

/// The result sections, by row kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Section {
    Fields,
    Commands,
    /// The API's callable methods (`doc.save_as`): advanced, after the
    /// menus' commands.
    Methods,
    Tags,
    Open,
    Panels,
    Objects,
    Other,
    /// The Ask row's: the agent.
    Agent,
}

impl Section {
    fn of(kind: &str) -> Section {
        match kind {
            "field" => Section::Fields,
            "command" => Section::Commands,
            "method" => Section::Methods,
            "tag" => Section::Tags,
            "level" | "project" | "recent" | "package" | "item" | "voice" | "map" => Section::Open,
            "panel" | "tab" | "scope" => Section::Panels,
            "object" | "placement" => Section::Objects,
            _ => Section::Other,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Section::Fields => "Fields",
            Section::Commands => "Commands",
            Section::Methods => "API methods (advanced)",
            Section::Tags => "Tags",
            Section::Open => "Levels and projects",
            Section::Panels => "Places",
            Section::Objects => "Objects",
            Section::Other => "Other",
            Section::Agent => "Agent",
        }
    }
}

/// The list for `entries` (in `command.list`'s order): the fields
/// section first, then each section in the order its best row comes, the
/// API's methods last. A
/// section shares the list capped ([`FIELD_CAP`], [`SECTION_CAP`]) with
/// a `More` row unless `expanded` holds it; a section alone is whole. The
/// Ask row, under its own header, goes where `ask` puts it.
fn layout(entries: &[Value], expanded: &HashSet<Section>, ask: Option<AskAt>) -> Vec<Item> {
    let mut order: Vec<Section> = Vec::new();
    for e in entries {
        let s = Section::of(text(e, "kind"));
        if !order.contains(&s) {
            order.push(s);
        }
    }
    // Fields first; the API's methods last, an advanced section.
    order.sort_by_key(|s| (*s != Section::Fields, *s == Section::Methods));
    let alone = order.len() == 1;
    let mut items = Vec::new();
    let agent = [Item::Header { section: Section::Agent, count: 1 }, Item::Ask];
    if ask == Some(AskAt::First) {
        items.extend(agent);
    }
    for section in order {
        let rows: Vec<usize> = entries
            .iter()
            .enumerate()
            .filter(|(_, e)| Section::of(text(e, "kind")) == section)
            .map(|(i, _)| i)
            .collect();
        // With the Ask row first the text is a message: the API's methods
        // wait behind one "Show N API methods" row.
        if section == Section::Methods && ask == Some(AskAt::First) && !expanded.contains(&section) {
            items.push(Item::More { section, hidden: rows.len() });
            continue;
        }
        items.push(Item::Header { section, count: rows.len() });
        let cap = match section {
            _ if alone || expanded.contains(&section) => usize::MAX,
            Section::Fields => FIELD_CAP,
            _ => SECTION_CAP,
        };
        items.extend(rows.iter().take(cap).map(|&i| Item::Entry(i)));
        if rows.len() > cap {
            items.push(Item::More { section, hidden: rows.len() - cap });
        }
    }
    if ask == Some(AskAt::Last) {
        items.extend(agent);
    }
    items
}

/// The selectable item `delta` selectable items from `from`, held at
/// the ends; `from` itself when nothing is selectable.
fn step(items: &[Item], from: usize, delta: isize) -> usize {
    let picks: Vec<usize> = (0..items.len()).filter(|&i| items[i].selectable()).collect();
    let Some(at) = picks.iter().position(|&i| i >= from).or(picks.len().checked_sub(1)) else {
        return from;
    };
    let to = (at as isize + delta).clamp(0, picks.len() as isize - 1);
    picks[to as usize]
}

/// The first selectable item of the section after (or before) the one
/// holding `from`, wrapping round.
fn next_section(items: &[Item], from: usize, forward: bool) -> usize {
    let starts: Vec<usize> = (0..items.len())
        .filter(|&i| matches!(items[i], Item::Header { .. }))
        .collect();
    if starts.is_empty() {
        return from;
    }
    let here = starts.iter().rposition(|&s| s <= from).unwrap_or(0);
    let n = starts.len();
    let next = if forward { (here + 1) % n } else { (here + n - 1) % n };
    step(items, starts[next], 0)
}

/// The words a row's text is marked for: the query's, after its prefix
/// character, leaving out `group:` and `in:` filters.
fn marks(query: &str) -> Vec<String> {
    let q = query.trim_start();
    let q = q.strip_prefix(['>', '#', '@', ':', '?', '=']).unwrap_or(q);
    q.split_whitespace()
        .filter(|w| !w.contains(':'))
        .map(str::to_ascii_lowercase)
        .collect()
}

/// The byte ranges of `text` the words cover, in order, merged.
fn spans(text: &str, words: &[String]) -> Vec<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let mut out: Vec<(usize, usize)> = Vec::new();
    for w in words.iter().filter(|w| !w.is_empty()) {
        let mut from = 0;
        while let Some(i) = lower[from..].find(w.as_str()) {
            out.push((from + i, from + i + w.len()));
            from += i + w.len();
        }
    }
    out.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match merged.last_mut() {
            Some(last) if a <= last.1 => last.1 = last.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged
}

/// The keys and clicks of one frame that close or step back the bar.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
struct Pressed {
    escape: bool,
    /// Cmd+K (Ctrl+K) again.
    toggle: bool,
    /// A click on nothing of the bar.
    outside: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    Stay,
    /// Leave an argument form for the list.
    Back,
    Close,
}

/// What a frame's keys do. Esc closes the bar from anywhere in it, except
/// that in an argument form it steps back to the list; the toggle and a
/// click outside always close.
fn verdict(pressed: Pressed, in_form: bool) -> Verdict {
    if pressed.toggle || pressed.outside {
        Verdict::Close
    } else if pressed.escape {
        if in_form { Verdict::Back } else { Verdict::Close }
    } else {
        Verdict::Stay
    }
}

/// The request for keyboard focus on the search field. A window that is
/// still sizing itself drops a focus request, so it is made again every
/// frame until the field is seen active.
#[derive(Default, Debug)]
struct Focus {
    want: bool,
    /// The field gets its caret at the end once active ([`keys::CaretEnd`]).
    caret_end: bool,
}

impl Focus {
    fn ask(&mut self) {
        self.want = true;
        self.caret_end = true;
    }

    /// Whether to request focus this frame.
    fn pending(&self) -> bool {
        self.want
    }

    /// The field's state after it was drawn.
    fn seen(&mut self, active: bool) {
        if active {
            self.want = false;
        }
    }
}

/// A tag group in words for a type chip: the group table's word
/// (`Scenario`, `Biped`, `AI dialogue globals`), else its lower-case code.
fn type_name(group: FourCC) -> String {
    crate::app::kinds::group_label(group)
}

/// A tag row's `tag:<map>:<group>:<path>` id, split.
fn tag_parts(id: &str) -> Option<(&str, FourCC, &str)> {
    let rest = id.strip_prefix("tag:")?;
    let mut parts = rest.splitn(3, ':');
    let (map, group, path) = (parts.next()?, parts.next()?, parts.next()?);
    let group = tags::defs::parse_fourcc(&format!("{group:4}"))?;
    Some((map, group, path))
}

/// A row's type glyph and its ink, the same in the list, the preview and
/// the document's tab: a tag's by its group, a level's the scenario's; a
/// recent document's is its document's (`recent:<doc id>:<title>`, a
/// tag's doc id `<group>:<path>`, the level's `map`), so **Recent** only
/// says when it was open.
fn row_glyph(kind: &str, id: &str) -> theme::type_glyph::Glyph {
    use theme::type_glyph::tag;
    if let Some((_, group, _)) = tag_parts(id) {
        return tag(group);
    }
    if let Some(doc) = id.strip_prefix("recent:") {
        let head = doc.split_once(':').map_or(doc, |(head, _)| head);
        if head == "map" {
            return tag(FourCC(*b"scnr"));
        }
        let group = (head.len() <= 4).then(|| tags::defs::parse_fourcc(&format!("{head:4}"))).flatten();
        if let Some(glyph) = group.map(tag).filter(|g| g.0 != icon::FILE) {
            return glyph;
        }
    }
    match kind {
        "level" | "map" => tag(FourCC(*b"scnr")),
        "field" => (icon::SLIDERS, theme::DIM),
        "placement" | "object" => (icon::CROSSHAIR, theme::DIM),
        "scope" | "panel" | "tab" => (icon::LAYERS, theme::DIM),
        "package" => (icon::PACKAGE, theme::DIM),
        "voice" => (icon::SOUND, theme::DIM),
        "project" => (icon::FOLDER, theme::DIM),
        "command" | "method" | "item" => (icon::ZAP, theme::DIM),
        _ => (icon::FILE, theme::DIM),
    }
}

/// The word a non-tag row's chip shows.
fn kind_word(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "level" | "map" => "Level",
        "project" => "Project",
        "package" => "Package",
        "recent" => "Recent",
        "item" => "Item",
        "voice" => "Voice",
        "object" | "placement" => "Object",
        "panel" | "tab" | "scope" => "Place",
        "field" => "Field",
        _ => return None,
    })
}

/// The line under a list `command.list` cut at [`LIMIT`] rows: said once,
/// so no section's count claims more than it lists.
fn cut_note(rows: usize) -> Option<String> {
    (rows >= LIMIT).then(|| format!("The first {LIMIT} results: type more to narrow them"))
}

/// Why a tag of another level cannot open beside the front tab.
const NOT_SHOWN: &str = "Open its level first: a tag opens in a tab of the shown level";

/// An unqualified result refers to the shown map; a qualified one must
/// match it before resolving a tag by path in that map.
fn shown_result(map: &str, shown: Option<&str>) -> bool {
    map.is_empty() || shown.is_some_and(|shown| shown.eq_ignore_ascii_case(map))
}

/// What the bar is working in: the open map, then the front tab's name.
fn context(map: Option<&str>, front: Option<&str>) -> String {
    match (map, front) {
        (Some(map), Some(front)) if !front.eq_ignore_ascii_case(map) => format!("{map} › {front}"),
        (Some(name), _) | (None, Some(name)) => name.to_owned(),
        (None, None) => "No level open".to_owned(),
    }
}

/// What the preview pane holds for a tag beyond its name.
struct TagInfo {
    id: String,
    size: Option<String>,
    maps: Vec<String>,
}

/// The size and the maps of the tag `key` (row `id`).
fn tag_info(app: &mut App, id: &str, key: &TagKey) -> TagInfo {
    let size = crate::app::tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(key))
        .and_then(|tag| app.shown_tags().tag(tag).map(|entry| entry.size))
        .filter(|size| *size > 0)
        .map(crate::app::map_tags::size_text);
    let maps = app
        .index()
        .ok()
        .and_then(|ix| ix.reach(&Address::tag(key)))
        .unwrap_or_default();
    TagInfo { id: id.to_owned(), size, maps }
}

/// Wrapped text in the dim colour.
fn dim_wrapped(ui: &Ui, text: &str) {
    let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::DIM);
    ui.text_wrapped(text);
}

#[derive(Default)]
pub(super) struct PaletteUi {
    opening: Option<Mode>,
    mode: Mode,
    query: String,
    /// The query changed outside the field (a filter chip): list again.
    stale: bool,
    entries: Vec<Value>,
    items: Vec<Item>,
    expanded: HashSet<Section>,
    /// The selected item of [`Self::items`].
    cursor: usize,
    form: Option<Vec<String>>,
    error: Option<String>,
    focus: Focus,
    /// The cursor's row id and how long (s) it has held still.
    held: (String, f32),
    info: Option<TagInfo>,
    visual: Visual,
    stage: crate::fields::fx::FxUi,
    sound: Sound,
    /// The hover card every tag list offers to, drawn here because the bar
    /// draws each frame after the windows, with the GPU at hand.
    card: Card,
    /// The bitmap an effect or decal row's preview shows, by row id.
    texture: Option<(String, Option<std::path::PathBuf>, Option<String>, u64, Option<TagKey>)>,
    voice: Option<VoiceInfo>,
    item: Option<ItemInfo>,
    /// The row whose slow preview has had its "Loading" frame; the read
    /// follows on the next frame, so the pane answers before it waits.
    loading: String,
    /// The quick action clicked this frame.
    quick: Option<Quick>,
    /// The tag a **Reveal in Tags** asks the window to show.
    reveal: Option<Address>,
    /// The row whose path was just copied.
    copied: String,
    /// Where the Ask row sits in [`Self::items`], if it is there.
    ask: Option<AskAt>,
    /// Opened from the Agent panel: the Ask row comes first.
    agent: bool,
    /// The text the Ask row sent: the bar shows how its send goes until
    /// Rush takes it, then closes.
    sent: Option<String>,
    /// Where the Chat stands (`App::chat_link`), read each frame.
    link: ChatLink,
}

/// A button of the preview pane's action row.
#[derive(Clone, Debug)]
enum Quick {
    /// Enter on the row: what it opens, runs or goes to.
    Open,
    /// A tag of the shown map in a kept tab beside the front one.
    Beside(map::TagId),
    /// The tag in the Tags home.
    Reveal(Address),
    Copy(String),
    /// Play the previewed sound, or stop it.
    Sound,
    /// Send the query to the agent.
    Ask,
    /// A key that was refused: the error says why.
    Stay,
}

impl PaletteUi {
    pub fn open(&mut self, mode: Mode) {
        self.opening = Some(mode);
    }

    pub fn is_open(&self, ui: &Ui) -> bool {
        self.opening.is_some() || ui.is_popup_open(POPUP)
    }

    /// The entry the cursor is on, if it is on one.
    fn selected(&self) -> Option<usize> {
        match self.items.get(self.cursor) {
            Some(Item::Entry(i)) => Some(*i),
            _ => None,
        }
    }

    fn relayout(&mut self) {
        self.items = layout(&self.entries, &self.expanded, self.ask);
    }

    fn close(&mut self, ui: &Ui, api: &mut Api) {
        ui.close_current_popup();
        api.end_command_bar();
    }

    fn back_to_results(&mut self) {
        self.form = None;
        self.focus.ask();
        self.error = None;
    }

    pub fn draw(&mut self, ui: &Ui, app: &mut App, api: &mut Api, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        self.card.draw(ui, app, gpu, pictures);
        let request = app.dialogs.take_want("command-bar");
        let mut query = String::new();
        let mut agent = false;
        if request == Some(true) {
            let (text, destinations) = app.dialogs.command_query.take().unwrap_or_default();
            query = text;
            agent = std::mem::take(&mut app.dialogs.command_agent);
            self.open(if destinations { Mode::Open } else { Mode::All });
        } else if request == Some(false) {
            self.opening = None;
        }
        let opening = self.opening.take();
        if let Some(mode) = opening {
            *self = Self {
                mode,
                focus: Focus { want: true, caret_end: !query.is_empty() },
                query,
                agent,
                // The picture cache outlives one opening.
                visual: std::mem::take(&mut self.visual),
                stage: std::mem::take(&mut self.stage),
                sound: std::mem::take(&mut self.sound),
                card: std::mem::take(&mut self.card),
                ..Self::default()
            };
            api.begin_command_bar();
            ui.open_popup(POPUP);
        }
        if opening.is_none() && !ui.is_popup_open(POPUP) {
            app.dialogs.show("command-bar", false);
            api.end_command_bar();
            return;
        }
        let [vw, vh] = ui.main_viewport().work_size();
        let [vx, vy] = ui.main_viewport().work_pos();
        // Short forms need only their title, the arguments and the action row.
        let width = PANEL_W.min(vw * 0.92);
        let height = if let Some(text) = self.sent.as_deref() {
            sending_height(ui, width, text, app.chat_sent.as_ref(), &app.chat_link)
        } else {
            self.form.as_ref().map_or(PANEL_H, |inputs| {
            let space = theme::Density::Comfortable.space();
            let row = space.control_h + ui.text_line_height() + 2.0 * space.item_spacing[1];
            (row * inputs.len() as f32 + 128.0).min(PANEL_H)
            })
        };
        let size = [width, height.min(vh * 0.8)];
        // SAFETY: plain next-window requests on the UI thread, read by the
        // modal begun next (condition 1 is Always).
        unsafe {
            use dear_imgui_rs::sys;
            sys::igSetNextWindowPos(
                sys::ImVec2 { x: vx + vw * 0.5, y: vy + vh * 0.12 },
                1,
                sys::ImVec2 { x: 0.5, y: 0.0 },
            );
            sys::igSetNextWindowSize(sys::ImVec2 { x: size[0], y: size[1] }, 1);
        }
        let flags = WindowFlags::NO_TITLE_BAR | WindowFlags::NO_RESIZE | WindowFlags::NO_MOVE;
        let Some(_popup) = theme::dialog_surface(ui, POPUP, None, flags) else {
            app.dialogs.show("command-bar", false);
            api.end_command_bar();
            return;
        };
        if request == Some(false) {
            app.dialogs.show("command-bar", false);
            return self.close(ui, api);
        }
        app.dialogs.show("command-bar", true);
        self.link = app.chat_link.clone();
        let io = ui.io();
        let pressed = Pressed {
            escape: ui.is_key_pressed_with_repeat(Key::Escape, false),
            // The press that opens the bar is not also the press that closes it.
            toggle: opening.is_none()
                && (io.key_super() || io.key_ctrl())
                && ui.is_key_pressed_with_repeat(Key::K, false),
            outside: opening.is_none()
                && ui.is_mouse_clicked(MouseButton::Left)
                && !ui.is_window_hovered_with_flags(WindowHoveredFlags::ROOT_AND_CHILD_WINDOWS),
        };
        match verdict(pressed, self.form.is_some()) {
            Verdict::Close => return self.close(ui, api),
            Verdict::Back => return self.back_to_results(),
            Verdict::Stay => {}
        }
        if let Some(text) = self.sent.clone() {
            return self.sending(ui, app, api, &text);
        }

        let width = ui.content_region_avail()[0];
        let enter = ui.is_key_pressed_with_repeat(Key::Enter, false)
            || ui.is_key_pressed_with_repeat(Key::KeypadEnter, false);
        let chosen = self.selected();
        if self.form.is_some() && chosen.is_none() {
            self.form = None;
        }
        if let (Some(inputs), Some(at)) = (self.form.as_mut(), chosen) {
            let entry = &self.entries[at];
            let fields = fields(entry);
            let focus = std::mem::take(&mut self.focus.want);
            let (run, back) = draw_fields(ui, width, entry, fields, inputs, focus);
            if back {
                return self.back_to_results();
            }
            if run || enter {
                match arguments(fields, inputs) {
                    Ok(params) => self.run(ui, app, api, params),
                    Err(error) => self.error = Some(error),
                }
            }
        } else {
            let field_w = (width - theme::control_h() - ui.clone_style().item_spacing()[0]).max(1.0);
            self.search_field(ui, app, api, field_w, opening.is_some());
            let offset = (ui.item_rect_size()[1] - theme::control_h()) * 0.5;
            ui.same_line();
            ui.set_cursor_pos([ui.cursor_pos()[0], ui.cursor_pos()[1] + offset]);
            if theme::icon_button(ui, icon::CLOSE, "palette-close", "Close (Esc)", false) {
                return self.close(ui, api);
            }
            self.strip(ui, app);
            let previous = self.cursor;
            let key = |k| ui.is_key_pressed_with_repeat(k, true);
            let tab = ui.is_key_pressed_with_repeat(Key::Tab, false);
            if key(Key::DownArrow) {
                self.cursor = step(&self.items, self.cursor, 1);
            } else if key(Key::UpArrow) {
                self.cursor = step(&self.items, self.cursor, -1);
            } else if key(Key::PageDown) {
                self.cursor = step(&self.items, self.cursor, ROWS as isize);
            } else if key(Key::PageUp) {
                self.cursor = step(&self.items, self.cursor, -(ROWS as isize));
            } else if key(Key::Home) {
                self.cursor = step(&self.items, 0, 0);
            } else if key(Key::End) {
                self.cursor = step(&self.items, self.items.len(), 0);
            } else if tab {
                // Tab would move the keyboard focus off the input: keep it.
                self.cursor = next_section(&self.items, self.cursor, !ui.io().key_shift());
                self.focus.ask();
            }
            let moved = opening.is_some() || previous != self.cursor;
            let command = ui.io().key_super() || ui.io().key_ctrl();
            let shift = ui.io().key_shift();
            let shortcut = keys::KEYS
                .into_iter()
                .filter(|k| ui.is_key_pressed_with_repeat(*k, false))
                .find_map(|k| keys::shortcut(command, shift, k));
            let clicked = self.body(ui, app, gpu, pictures, width, moved);
            // A key asking for an action this row has not got falls through
            // to Enter when it was Enter.
            let keyed = shortcut.and_then(|s| self.keyed(app, s));
            if let Some(quick) = keyed.or_else(|| self.quick.take()) {
                self.run_quick(ui, app, api, quick);
            } else if enter || clicked {
                self.activate(ui, app, api);
            }
        }
        if let Some(error) = &self.error {
            ui.separator();
            let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::ERROR);
            ui.text_wrapped(error);
        } else if self.form.is_none() {
            self.footer(ui, app);
        }
    }

    /// The big search field with its icon; runs `command.list` when the
    /// text changed (or on opening).
    fn search_field(&mut self, ui: &Ui, app: &mut App, api: &mut Api, width: f32, opening: bool) {
        let [x, y] = ui.cursor_screen_pos();
        let inset = theme::GAP + ui.calc_text_size(icon::SEARCH)[0] + theme::TIGHT;
        let pad_y = (31.0 - ui.text_line_height()) * 0.5;
        let changed = {
            let _pad = ui.push_style_var(dear_imgui_rs::StyleVar::FramePadding([inset, pad_y]));
            if self.focus.pending() {
                ui.set_keyboard_focus_here();
            }
            ui.set_next_item_width(width);
            let query_id = match self.mode {
                Mode::All => "##palette-query",
                Mode::Open => "##open-query",
            };
            ui.input_text(query_id, &mut self.query)
                .hint(match self.mode {
                    Mode::Open => "Open a level, project, tag or object…",
                    Mode::All if self.agent => "Message the agent, or run a command…",
                    Mode::All => "Search tags, maps, fields and commands, or ask the agent",
                })
                .callback(keys::CaretEnd(&mut self.focus.caret_end))
                .callback_flags(InputTextCallback::ALWAYS)
                .build()
        };
        self.focus.seen(ui.is_item_active());
        let h = ui.item_rect_size()[1];
        let draw = ui.get_window_draw_list();
        // A long query (a message for the agent) scrolls the field, and its
        // text would run under the glyph: the glyph's well is painted over it.
        {
            use dear_imgui_rs::StyleColor;
            let face = match (ui.is_item_active(), ui.is_item_hovered()) {
                (true, _) => StyleColor::FrameBgActive,
                (_, true) => StyleColor::FrameBgHovered,
                _ => StyleColor::FrameBg,
            };
            for colour in [ui.style_color(StyleColor::PopupBg), ui.style_color(face)] {
                draw.add_rect([x + 2.0, y + 2.0], [x + inset - 2.0, y + h - 2.0], colour).filled(true).build();
            }
        }
        draw.add_text([x + theme::GAP, y + (h - ui.text_line_height()) * 0.5], theme::DIM, icon::SEARCH);
        let stale = std::mem::take(&mut self.stale);
        if opening || changed || stale {
            self.error = None;
            self.entries.clear();
            self.expanded.clear();
            match api.call(
                app,
                m::COMMAND_LIST,
                json!({"query": self.query, "mode": self.mode.name(), "limit": LIMIT}),
            ) {
                Ok(mut result) => {
                    if let Value::Array(rows) = result["entries"].take() {
                        self.entries = rows;
                    }
                }
                Err(error) => self.error = Some(error.message),
            }
            self.ask = ask_at(self.mode, &self.query, &self.entries, self.agent);
            self.relayout();
            self.cursor = step(&self.items, 0, 0);
        }
    }

    /// The filter chips (the query's prefix) and, at the right, what the
    /// bar is working in: the open map and the front tab.
    fn strip(&mut self, ui: &Ui, app: &App) {
        let [x, _] = ui.cursor_screen_pos();
        let right = x + ui.content_region_avail_width();
        let on = Filter::of(&self.query);
        controls::action_group(ui, |row| {
            for (i, filter) in Filter::ALL.into_iter().enumerate() {
                let label = filter.label(matches!(self.mode, Mode::Open));
                let width = controls::filter_chip_width(ui, None, label);
                if row.item(width, |ui| {
                    controls::filter_chip(ui, None, label, &format!("palette-filter-{i}"), filter == on)
                }) {
                    self.query = filter.apply(&self.query);
                    self.stale = true;
                    self.focus.ask();
                }
            }
        });
        // Paint context in the last chip row's spare space without advancing
        // the cursor or creating a blank row in a narrow palette.
        let room = right - ui.item_rect_max()[0] - 12.0;
        if room > 0.0 {
            let front = app.front_doc().map(|doc| app.doc_title(doc));
            let context = context(app.loaded_map(), front.as_deref());
            let shown = identity::elide_front(&context, room, |s| ui.calc_text_size(s)[0]);
            let width = ui.calc_text_size(&shown)[0];
            let y = ui.item_rect_min()[1] + (ui.item_rect_size()[1] - ui.text_line_height()) * 0.5;
            ui.get_window_draw_list().add_text([right - width, y], theme::DIM, &shown);
        }
    }

    /// The action a shortcut asks of the selected tag, if it has it.
    fn keyed(&mut self, app: &mut App, shortcut: Shortcut) -> Option<Quick> {
        let at = self.selected()?;
        let entry = &self.entries[at];
        let (map, group, path) = tag_parts(text(entry, "id"))?;
        let key = TagKey::new(group, path);
        let enabled = entry["enabled"].as_bool().unwrap_or(true);
        let tag = || shown_result(map, app.shown_map_name()).then(|| crate::app::tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key))).flatten();
        match shortcut {
            Shortcut::Beside if !enabled => None,
            Shortcut::Beside => match tag() {
                Some(tag) => Some(Quick::Beside(tag)),
                None => {
                    self.error = Some(NOT_SHOWN.to_owned());
                    Some(Quick::Stay)
                }
            },
            Shortcut::Reveal => Some(Quick::Reveal(Address::tag(&key))),
            Shortcut::Copy => Some(Quick::Copy(path.to_owned())),
            Shortcut::Sound => {
                let sound = matches!(preview::peek_kind(group), PeekKind::Sound { .. });
                let ready = sound && tag().is_some_and(|tag| !self.sound.is_cold(app, tag));
                ready.then_some(Quick::Sound)
            }
        }
    }

    /// Enter on the cursor: a `More` row shows its section whole; an
    /// entry with arguments opens their form; any other runs.
    fn activate(&mut self, ui: &Ui, app: &mut App, api: &mut Api) {
        match self.items.get(self.cursor).copied() {
            Some(Item::Ask) => self.send_ask(app),
            Some(Item::More { section, .. }) => {
                self.expanded.insert(section);
                self.relayout();
                // The first row it hid now sits where the More row was.
                self.cursor = step(&self.items, self.cursor, 0);
                self.focus.ask();
            }
            Some(Item::Entry(i)) => {
                let entry = &self.entries[i];
                if !entry["enabled"].as_bool().unwrap_or(true) {
                    return;
                }
                let n = fields(entry).len();
                if n > 0 {
                    self.form = Some(vec![String::new(); n]);
                    self.focus.ask();
                    self.error = None;
                } else {
                    self.run(ui, app, api, json!({}));
                }
            }
            _ => {}
        }
    }

    /// The list at the left and the preview at the right. True when a row
    /// was activated by the mouse (a double click, or one click on a
    /// `More` row).
    fn body(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, width: f32, reveal: bool) -> bool {
        let spacing = ui.clone_style().item_spacing()[0];
        let list_w = ((width - spacing) * LIST_SHARE).floor();
        let height = (ui.content_region_avail()[1] - footer_height(ui)).max(theme::row_h());
        if self.items.is_empty() {
            self.held = (String::new(), 0.0);
            self.loading.clear();
            return self.list(ui, app.loaded_map(), width, height, reveal);
        }
        let activated = self.list(ui, app.loaded_map(), list_w, height, reveal);
        ui.same_line();
        // The selection holds still before its preview is read.
        let id = self
            .selected()
            .map(|i| text(&self.entries[i], "id").to_owned())
            .unwrap_or_default();
        if self.held.0 == id {
            self.held.1 += ui.io().delta_time();
        } else {
            self.held = (id, 0.0);
            self.loading.clear();
        }
        let settled = self.held.1 >= SETTLE;
        if !settled && !self.held.0.is_empty() {
            crate::perf::keep_drawing("command preview delay");
        }
        theme::inset_pane(ui, "##palette-preview", [width - list_w - spacing, height], || {
            // Give wrapped actions their actual height, including optional
            // sound and clipboard controls. The preview scrolls below them.
            // The Ask row's preview reads heading, text, then its verb at the
            // foot ([`Self::ask_preview`]).
            self.quick = self.actions(ui, app, settled);
            if self.selected().is_some() {
                ui.separator();
            }
            theme::fixed_pane(ui, "##palette-preview-body", [0.0, ui.content_region_avail()[1].max(theme::row_h())], || {
                self.preview(ui, app, gpu, pictures, settled);
            });
        });
        activated
    }

    /// The pane's action row: buttons for the selected row's kind, each
    /// one an action Studio already has.
    fn actions(&mut self, ui: &Ui, app: &mut App, settled: bool) -> Option<Quick> {
        let at = self.selected()?;
        let entry = &self.entries[at];
        let id = text(entry, "id");
        let kind = text(entry, "kind");
        let off = (!entry["enabled"].as_bool().unwrap_or(true)).then_some("Not available right now");
        let mut quick = None;
        controls::action_group(ui, |row| {
            let mut button = |label: &str, key: &str, off: Option<&str>, what: Quick| {
                if row.action_off(label, &format!("palette-{key}"), off) {
                    quick = Some(what);
                }
            };
            if let Some((map, group, path)) = tag_parts(id) {
                let key = TagKey::new(group, path);
                button("Open", "open", off, Quick::Open);
                let tag = shown_result(map, app.shown_map_name()).then(|| crate::app::tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key))).flatten();
                let beside = match tag {
                    Some(tag) => (None, Quick::Beside(tag)),
                    None => (Some(NOT_SHOWN), Quick::Open),
                };
                button("Open in new tab", "beside", beside.0, beside.1);
                button("Reveal in Tags", "reveal", None, Quick::Reveal(Address::tag(&key)));
                button("Copy path", "copy", None, Quick::Copy(path.to_owned()));
                if matches!(preview::peek_kind(group), PeekKind::Sound { .. }) {
                    let ready = settled && tag.is_some_and(|tag| !self.sound.is_cold(app, tag));
                    let playing = app.audition.state().playing;
                    let label = if playing { "Stop sound" } else { "Play sound" };
                    button(label, "sound", (!ready).then_some("The sound is not read yet"), Quick::Sound);
                }
            } else if kind == "voice" {
                let label = if self.voice.as_ref().is_some_and(|v| v.id() == id && v.needs_setup()) { "Set up voice" } else { "Open" };
                button(label, "open", off, Quick::Open);
            } else {
                let label = match kind {
                    "command" | "method" => "Run",
                    "object" | "placement" => "Go to",
                    "field" => "Go to field",
                    "level" | "map" => "Open level",
                    _ => "Open",
                };
                button(label, "open", off, Quick::Open);
            }
            if self.copied == id {
                row.item(ui.calc_text_size("Copied")[0], |ui| {
                    ui.align_text_to_frame_padding();
                    ui.text_disabled("Copied");
                });
            }
        });
        quick
    }

    fn run_quick(&mut self, ui: &Ui, app: &mut App, api: &mut Api, quick: Quick) {
        self.focus.ask();
        match quick {
            Quick::Open => self.activate(ui, app, api),
            Quick::Beside(tag) => {
                app.dispatch(Action::OpenTagBeside(tag));
                self.close(ui, api);
            }
            Quick::Reveal(address) => {
                self.reveal = Some(address);
                self.close(ui, api);
            }
            Quick::Copy(path) => {
                super::interact::set_system_text(ui, &path);
                if let Some(at) = self.selected() {
                    self.copied = text(&self.entries[at], "id").to_owned();
                }
            }
            Quick::Sound => self.sound.toggle(app),
            Quick::Ask => self.send_ask(app),
            Quick::Stay => {}
        }
    }

    /// The tag **Reveal in Tags** was clicked for, once.
    pub fn take_reveal(&mut self) -> Option<Address> {
        self.reveal.take()
    }

    fn list(&mut self, ui: &Ui, open_map: Option<&str>, width: f32, height: f32, reveal: bool) -> bool {
        let app_link = self.link.clone();
        let words = marks(&self.query);
        let open_map = open_map.map(str::to_owned);
        let mut activated = false;
        theme::fixed_pane(ui, "##palette-results", [width, height], || {
            if self.items.is_empty() {
                ui.text_disabled(if self.query.trim().is_empty() { "Type to search" } else { "No results" });
                return;
            }
            let mut clipper = ListClipper::new(self.items.len()).items_height(theme::row_h()).begin(ui);
            if reveal {
                clipper.include_item_by_index(self.cursor);
            }
            for i in clipper.iter() {
                let item = self.items[i];
                let selected = self.cursor == i;
                let hit = match item {
                    Item::Header { section, count } => {
                        // The Ask row is one action, not a count of results.
                        let count = if section == Section::Agent { String::new() } else { count.to_string() };
                        header(ui, &self.entries, section, &count);
                        false
                    }
                    Item::Entry(e) => entry_row(ui, &self.entries[e], i, selected, &words, open_map.as_deref()),
                    Item::More { section, hidden } => {
                        let label = if section == Section::Methods && self.ask == Some(AskAt::First) {
                            format!("Show {hidden} API methods")
                        } else {
                            format!("{hidden} more")
                        };
                        more_row(ui, i, selected, &label)
                    }
                    Item::Ask => ask_row(ui, i, selected, &self.query, &app_link),
                };
                if hit {
                    self.cursor = i;
                    self.focus.ask();
                    self.error = None;
                    activated = matches!(item, Item::More { .. })
                        || ui.is_mouse_double_clicked(MouseButton::Left);
                }
                if reveal && selected && !ui.is_item_visible() {
                    ui.set_scroll_here_y(0.5);
                }
            }
            // Under the Ask row the note would read as the agent's.
            if let Some(note) = cut_note(self.entries.len()).filter(|_| self.ask.is_none()) {
                ui.text_disabled(note);
            }
        });
        activated
    }

    /// The key hints under the panel: the list's, then what the selected
    /// row's actions answer to.
    fn footer(&self, ui: &Ui, app: &App) {
        ui.separator();
        let command = keys::COMMAND;
        let verb = match self.selected().map(|i| text(&self.entries[i], "kind")) {
            None if self.on_ask() => "ask the agent",
            Some("command" | "method") => "run",
            Some("object" | "placement" | "field") => "go to",
            None => "show more",
            _ => "open",
        };
        let mut hints: Vec<(String, &str)> = vec![("Esc".into(), "close")];
        if !self.items.is_empty() {
            hints.insert(0, ("Enter".into(), verb));
            hints.push(("Tab".into(), "section"));
        }
        let tag = self.selected().and_then(|at| tag_parts(text(&self.entries[at], "id")));
        if let Some((_, group, _)) = tag {
            hints.push((format!("{command}+Enter"), "new tab"));
            hints.push((format!("{command}+Shift+E"), "reveal"));
            hints.push((format!("{command}+Shift+C"), "copy path"));
            if matches!(preview::peek_kind(group), PeekKind::Sound { .. }) {
                let verb = if app.audition.state().playing { "stop" } else { "play" };
                hints.push((format!("{command}+Y"), verb));
            }
        } else if !self.items.is_empty() {
            hints.push(("Up/Down".into(), "move"));
        }
        let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        for (i, (key, what)) in hints.iter().enumerate() {
            if i > 0 {
                if ui.item_rect_max()[0] + 12.0 + theme::key_hint_width(ui, key, what) > right {
                    break;
                }
                ui.same_line_with_spacing(0.0, 12.0);
            }
            theme::key_hint(ui, key, what);
        }
    }

    /// The selected result: type, path, size and users for a tag with its
    /// picture or sound; a level's thumbnail; a command's description.
    fn preview(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, pictures: &mut MapListUi, settled: bool) {
        if self.on_ask() {
            return self.ask_preview(ui, app);
        }
        let Some(at) = self.selected() else {
            ui.text_disabled("Select a result to preview it");
            return;
        };
        let entry = &self.entries[at];
        let id = text(entry, "id");
        let width = ui.content_region_avail()[0];
        let kind = text(entry, "kind");
        if let Some((map, group, path)) = tag_parts(id) {
            let (shape, colour) = theme::type_glyph::tag(group);
            ui.text_colored(colour, shape);
            ui.same_line();
            ui.text_wrapped(identity::split(path).1);
            ui.text_disabled(format!("{} · {}", type_name(group), crate::app::kinds::group_id(group)));
            dim_wrapped(ui, path);
            if !map.is_empty() {
                ui.text_disabled(format!("Map  {map}"));
            }
            if !settled {
                return;
            }
            if !shown_result(map, app.shown_map_name()) {
                ui.text_disabled("Open this level to preview its tag.");
                return;
            }
            let key = TagKey::new(group, path);
            if self.info.as_ref().is_none_or(|i| i.id != id) {
                self.info = Some(tag_info(app, id, &key));
            }
            if let Some(info) = &self.info {
                if let Some(size) = &info.size {
                    ui.text_disabled(format!("Size  {size}"));
                }
                if !info.maps.is_empty() {
                    let more = info.maps.len().saturating_sub(MAPS_SHOWN);
                    let list = info.maps.iter().take(MAPS_SHOWN).cloned().collect::<Vec<_>>().join(", ");
                    let tail = if more > 0 { format!(" +{more}") } else { String::new() };
                    dim_wrapped(ui, &format!("Used by  {list}{tail}"));
                }
            }
            ui.spacing();
            // What the hover card shows for the group, in the bar's own well.
            let kind = preview::peek_kind(group);
            let picture = match kind {
                PeekKind::Picture => Some(key.clone()),
                PeekKind::Texture => {
                    let source = app.source().map(|s| s.path().to_path_buf());
                    let shown = app.shown_map_name().map(str::to_owned);
                    let rev = app.shown_tags().rev();
                    if self.texture.as_ref().is_none_or(|(of, old_source, old_map, old_rev, _)| of != id || *old_source != source || *old_map != shown || *old_rev != rev) {
                        self.texture = Some((id.to_owned(), source, shown, rev, preview::texture_of(app, &key)));
                    }
                    self.texture.as_ref().and_then(|(_, _, _, _, bitmap)| bitmap.clone())
                }
                _ => None,
            };
            if let Some(key) = picture {
                if kind == PeekKind::Texture {
                    ui.text_disabled("A texture it uses, not the rendered result");
                }
                let height = Visual::well_height(width).min(ui.content_region_avail()[1]);
                // A render takes a moment: the pane shows "Loading" for a
                // frame, then reads it.
                if self.visual.is_cold(app, &key) && self.loading != id {
                    self.loading = id.to_owned();
                    crate::perf::keep_drawing("command preview loading");
                    Visual::loading(ui, height);
                } else {
                    self.visual.draw_in_well(ui, app, &key, gpu, pictures, "palette-preview", height);
                }
            } else if kind == PeekKind::Stage {
                if let Some(tag) = crate::app::tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key)) {
                    self.stage.hover(ui, app, tag, gpu, pictures, width);
                } else {
                    ui.text_wrapped(crate::ui::tags::preview::OPEN_TO_PREVIEW);
                }
            } else if let PeekKind::Sound { looping } = kind
                && let Some(tag) = crate::app::tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key))
            {
                if self.sound.is_cold(app, tag) && self.loading != id {
                    self.loading = id.to_owned();
                    crate::perf::keep_drawing("command preview loading");
                    ui.text_disabled("Loading preview\u{2026}");
                } else {
                    self.sound.draw(ui, app, tag, looping);
                }
            }
            return;
        }
        if kind == "voice" {
            if !settled {
                ui.text(text(entry, "label"));
                return;
            }
            if self.voice.as_ref().is_none_or(|v| v.id() != id) {
                self.voice = VoiceInfo::read(app, id);
            }
            match &self.voice {
                Some(voice) => voice.draw(ui),
                None => {
                    ui.text(text(entry, "label"));
                    dim_wrapped(ui, text(entry, "detail"));
                }
            }
            return;
        }
        if kind == "item" {
            ui.text_colored(theme::DIM, icon::ZAP);
            ui.same_line();
            ui.text(text(entry, "label"));
            dim_wrapped(ui, text(entry, "detail"));
            if !settled {
                return;
            }
            if self.item.as_ref().is_none_or(|i| i.id() != id) {
                self.item = Some(ItemInfo::read(app, id));
            }
            ui.spacing();
            if let Some(pic) = self.item.as_ref().and_then(|i| i.picture()).cloned()
                && let Some(tex) = pictures.picture(gpu, "palette-item", &pic)
            {
                let fit = (width / pic.width.max(1) as f32).min(2.0);
                controls::media_image(ui, tex, [pic.width as f32 * fit, pic.height as f32 * fit]);
            }
            return;
        }
        if let Some(stem) = id.strip_prefix("level:h2:") {
            let (shape, colour) = theme::type_glyph::tag(FourCC(*b"scnr"));
            ui.text_colored(colour, shape);
            ui.same_line();
            ui.text(text(entry, "label"));
            dim_wrapped(ui, text(entry, "detail"));
            if app.loaded_map() == Some(stem) {
                ui.text_disabled("Open now");
            }
            ui.spacing();
            let card = app.halo2_card(stem).map(|c| (c.picture.clone(), c.description.clone()));
            if let Some((picture, description)) = card {
                if let Some(pic) = picture
                    && let Some(tex) = pictures.picture(gpu, "palette-level", &pic)
                {
                    let fit = (width / pic.width.max(1) as f32).min(1.0);
                    controls::media_image(ui, tex, [pic.width as f32 * fit, pic.height as f32 * fit]);
                }
                ui.text_wrapped(description);
            }
            return;
        }
        // Commands and the rest: the name, its description, its key.
        let (shape, colour) = row_glyph(kind, id);
        ui.text_colored(colour, shape);
        ui.same_line();
        ui.text(text(entry, "label"));
        if let Some(word) = kind_word(kind) {
            ui.text_disabled(word);
        }
        dim_wrapped(ui, text(entry, "detail"));
        let shortcut = text(entry, "shortcut");
        if !shortcut.is_empty() {
            ui.spacing();
            theme::key_hint(ui, shortcut, "shortcut");
        }
    }

    /// The cursor is on the Ask row.
    fn on_ask(&self) -> bool {
        self.items.get(self.cursor) == Some(&Item::Ask)
    }

    /// The Ask row's Enter: the query to the agent (`App::send_to_agent`),
    /// the bar then showing how the send goes ([`Self::sending`]).
    fn send_ask(&mut self, app: &mut App) {
        let text = self.query.trim().to_owned();
        if text.is_empty() || ask_off(&self.link).is_some() {
            return;
        }
        app.send_to_agent(&text);
        self.sent = Some(text);
        self.error = None;
    }

    /// The Ask row's action row: its one verb.
    fn ask_actions(&mut self, ui: &Ui) -> Option<Quick> {
        let mut quick = None;
        let off = ask_off(&self.link);
        controls::action_group(ui, |row| {
            if row.primary_action_off("Send to agent", "palette-ask", off) {
                quick = Some(Quick::Ask);
            }
        });
        quick
    }

    /// The Ask row's preview: the heading, the text, where it goes and
    /// where the reply shows, what stands in its way, and its verb at the foot.
    fn ask_preview(&mut self, ui: &Ui, app: &App) {
        ui.text_colored(theme::ACCENT, icon::SPARKLES);
        ui.same_line();
        ui.text("Ask the agent");
        ui.spacing();
        ui.text_wrapped(self.query.trim());
        ui.spacing();
        dim_wrapped(ui, &destination(app.chat_session()));
        if let Some((tone, note)) = ask_note(&self.link) {
            let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, tone);
            ui.text_wrapped(note);
        }
        if !self.entries.is_empty() {
            ui.spacing();
            dim_wrapped(ui, match self.ask {
                Some(AskAt::First) => "The results below it run as they always do: pick one to run it instead.",
                _ => "Enter runs the first result, which names the text: pick this row to send it instead.",
            });
        }
        ui.spacing();
        self.quick = self.ask_actions(ui);
    }

    /// The bar after the Ask row sent `text`: how the send goes, where the
    /// reply opens, and the way there. It closes itself once Rush takes the
    /// message, the Agent panel open beneath it.
    fn sending(&mut self, ui: &Ui, app: &mut App, api: &mut Api, text: &str) {
        let sent = app.chat_sent.as_ref().filter(|s| s.text == text);
        if sent.is_some_and(|s| s.state == SendState::Sent) {
            return self.close(ui, api);
        }
        crate::perf::keep_drawing("command bar sending");
        let (tone, line) = send_line(sent, &self.link);
        let width = ui.content_region_avail()[0];
        let head = match tone {
            Tone::Failed => "Not sent to the agent",
            Tone::Waiting => "Waiting to send to the agent",
            Tone::Busy => "Sending to the agent",
        };
        ui.align_text_to_frame_padding();
        ui.text_colored(if tone == Tone::Failed { theme::ERROR } else { theme::ACCENT }, icon::SPARKLES);
        ui.same_line();
        ui.text(head);
        ui.same_line_with_pos(width - theme::control_h());
        if theme::icon_button(ui, icon::CLOSE, "palette-close", "Close (Esc): the message still goes", false) {
            return self.close(ui, api);
        }
        ui.separator();
        dim_wrapped(ui, &format!("\u{201c}{}\u{201d}", clip(text, QUOTE_BYTES)));
        ui.spacing();
        match tone {
            Tone::Busy => crate::ui::states::loading_step(ui, &line),
            Tone::Waiting => {
                let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::WARN);
                ui.text_wrapped(&line);
            }
            Tone::Failed => {
                let _color = ui.push_style_color(dear_imgui_rs::StyleColor::Text, theme::ERROR);
                ui.text_wrapped(&line);
            }
        }
        // A failed send's line says where to try again instead.
        if tone != Tone::Failed {
            dim_wrapped(ui, REPLY_LINE);
        }
        ui.spacing();
        let mut open = false;
        let mut close = false;
        controls::action_group(ui, |row| {
            open = row.primary_action_off("Open Agent panel", "palette-agent", None);
            close = row.action_off("Close", "palette-done", None);
        });
        if open {
            app.command_panel = Some("chat".to_owned());
        }
        if open || close {
            self.close(ui, api);
        }
    }

    fn run(&mut self, ui: &Ui, app: &mut App, api: &mut Api, params: Value) {
        let Some(at) = self.selected() else { return };
        let id = &self.entries[at]["id"];
        match api.call(
            app,
            m::COMMAND_RUN,
            json!({
                "id": id, "query": self.query, "mode": self.mode.name(), "params": params
            }),
        ) {
            Ok(_) => {
                ui.close_current_popup();
                api.end_command_bar();
            }
            Err(error) => self.error = Some(error.message),
        }
    }
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or("")
}

fn fields(entry: &Value) -> &[Value] {
    entry["fields"].as_array().map(Vec::as_slice).unwrap_or(&[])
}

/// A section's header: its title (the fields' names their tag) and, at
/// the right, its count. Not selectable.
fn header(ui: &Ui, entries: &[Value], section: Section, count: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail_width();
    let h = theme::row_h();
    controls::list_heading_space(ui);
    if !ui.is_item_visible() {
        return;
    }
    let title = match section {
        Section::Fields => {
            let tag = entries
                .iter()
                .find_map(|e| e["field"]["tag"].as_str())
                .unwrap_or_default();
            format!("Fields in {tag}")
        }
        s => s.title().to_owned(),
    };
    let ty = y + ((h - ui.text_line_height()) * 0.5).round();
    let pad = theme::space().window_padding[0];
    let count_x = x + w - ui.calc_text_size(count)[0] - pad;
    let draw = ui.get_window_draw_list();
    draw.add_text([x + pad, ty], theme::DIM, fit_text(ui, &title, (count_x - x - 2.0 * pad).max(0.0)));
    draw.add_text([count_x, ty], theme::DIM, count);
    draw.add_line([x, y + h], [x + w, y + h], theme::RAISED).build();
}

/// `text` from `x`, cut to `max` wide, the words' matches in the accent
/// colour; the x it ends at.
fn marked(ui: &Ui, draw: &DrawListMut<'_>, x: f32, y: f32, text: &str, words: &[String], color: [f32; 4], max: f32) -> f32 {
    if max <= 0.0 {
        return x;
    }
    let text = fit_text(ui, text, max);
    let mut at = 0;
    let mut cx = x;
    let mut put = |piece: &str, color| {
        if !piece.is_empty() {
            draw.add_text([cx, y], color, piece);
            cx += ui.calc_text_size(piece)[0];
        }
    };
    for (a, b) in spans(&text, words) {
        put(&text[at..a], color);
        put(&text[a..b], theme::ACCENT);
        at = b;
    }
    put(&text[at..], color);
    cx
}

/// A small rounded chip on the draw list: `text` in `ink` on `fill`, its
/// right edge at `right`; the x it starts at.
#[allow(clippy::too_many_arguments)]
fn chip_at(ui: &Ui, draw: &DrawListMut<'_>, right: f32, y: f32, h: f32, text: &str, fill: [f32; 4], ink: [f32; 4]) -> f32 {
    let w = ui.calc_text_size(text)[0] + 2.0 * theme::BADGE_PAD;
    let x = right - w;
    let chip_h = ui.text_line_height() + 2.0 * theme::TIGHT;
    let top = y + (h - chip_h) * 0.5;
    draw.add_rect([x, top], [x + w, top + chip_h], fill)
        .rounding(theme::pill_r(theme::CONTROL_R, chip_h))
        .filled(true)
        .build();
    draw.add_text([x + theme::BADGE_PAD, top + theme::TIGHT], ink, text);
    x
}

/// One result: its type glyph in the type's colour, the label with its
/// matches marked and, for a field, its crumbs before it and its value
/// and kind at the right; for a tag its folder dim after the name (cut
/// from the front, and its map first when that is not the open one); for
/// any other row its detail; and at the right a chip with the type in
/// words (a tag's group, a level, a project) or the command's shortcut on
/// a key cap.
fn entry_row(
    ui: &Ui,
    entry: &Value,
    i: usize,
    selected: bool,
    words: &[String],
    open_map: Option<&str>,
) -> bool {
    let kind = text(entry, "kind");
    let tag = tag_parts(text(entry, "id"));
    let (glyph, glyph_colour) = row_glyph(kind, text(entry, "id"));
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail_width();
    let height = theme::row_h();
    let clicked = controls::ListRow::new(&format!("##palette-{i}"), selected)
        .keep_open()
        .double_click()
        .draw(ui);
    if !ui.is_item_visible() {
        return clicked;
    }
    let ty = y + ((height - ui.text_line_height()) * 0.5).round();
    let enabled = entry["enabled"] != false;
    let color = if enabled { theme::TEXT } else { theme::DIM };
    let draw = ui.get_window_draw_list();
    let pad = theme::space().window_padding[0];
    draw.add_text([x + pad, ty], glyph_colour, glyph);
    let left = x + pad + 20.0;
    let label = text(entry, "label");
    let label = label.lines().next().unwrap_or("");
    let span = right - left;
    let field = &entry["field"];
    if field.is_object() {
        // [crumbs >] Label ........ value   kind
        let kind_words = text(field, "type");
        let kind_text = fit_text(ui, kind_words, span * 0.2);
        let kind_x = right - ui.calc_text_size(&kind_text)[0] - 8.0;
        draw.add_text([kind_x, ty], theme::DIM, &kind_text);
        let value = text(field, "value");
        let value_max = span * 0.32;
        let value_w = ui.calc_text_size(fit_text(ui, value, value_max))[0];
        let value_x = kind_x - 12.0 - value_w;
        marked(ui, &draw, value_x, ty, value, words, color, value_max);
        let crumbs: Vec<&str> = field["crumbs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect();
        let limit = value_x - 12.0;
        let mut cx = left;
        for crumb in crumbs {
            cx = marked(ui, &draw, cx, ty, crumb, words, theme::DIM, limit - cx);
            cx = marked(ui, &draw, cx, ty, " › ", &[], theme::DIM, limit - cx);
        }
        marked(ui, &draw, cx, ty, label, words, color, limit - cx);
        return clicked;
    }
    // The right end: a type chip, or a shortcut on a key cap.
    let shortcut = text(entry, "shortcut");
    let chip = match (&tag, kind_word(kind)) {
        (Some((_, group, _)), _) => Some(type_name(*group)),
        (_, Some(word)) => Some(word.to_owned()),
        _ => None,
    };
    let mut limit = right - pad;
    if !shortcut.is_empty() {
        limit = chip_at(ui, &draw, limit, y, height, shortcut, theme::RAISED, theme::TEXT) - 8.0;
    } else if let Some(chip) = chip {
        let chip = fit_text(ui, &chip, span * 0.25);
        limit = chip_at(ui, &draw, limit, y, height, &chip, theme::INPUT, theme::DIM) - 8.0;
    }
    let cx = marked(ui, &draw, left, ty, label, words, color, (limit - left).min(span * 0.6));
    let room = limit - cx - 12.0;
    let detail = match &tag {
        Some((map, _, path)) => {
            let place = identity::place(map, path, open_map);
            identity::elide_front(&place, room.max(0.0), |s| ui.calc_text_size(s)[0])
        }
        None => text(entry, "detail").lines().next().unwrap_or("").to_owned(),
    };
    marked(ui, &draw, cx + 12.0, ty, &detail, words, theme::DIM, room);
    clicked
}

/// A capped section's `N more` row (or `Show N API methods`).
fn more_row(ui: &Ui, i: usize, selected: bool, label: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let height = theme::row_h();
    let clicked = controls::ListRow::new(&format!("##palette-more-{i}"), selected)
        .keep_open()
        .draw(ui);
    if ui.is_item_visible() {
        let ty = y + ((height - ui.text_line_height()) * 0.5).round();
        ui.get_window_draw_list()
            .add_text([x + theme::space().window_padding[0] + 20.0, ty], theme::DIM, label);
    }
    clicked
}

/// How much of a long message the sending card quotes.
const QUOTE_BYTES: usize = 280;

/// `text` cut to at most `max` bytes at a character boundary, `…` after.
fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\u{2026}", text[..end].trim_end())
}

/// Why the Ask row cannot send now: the session waits on the owner.
fn ask_off(link: &ChatLink) -> Option<&'static str> {
    (*link == ChatLink::NeedsYou).then_some("Answer the agent's pending question in Rush view first")
}

/// Where the Ask row's text goes and where its reply shows.
fn destination(session: Option<&str>) -> String {
    match session {
        Some(id) => format!(
            "Goes to the agent session {} in the Agent panel, where the reply opens.",
            crate::app::chat_session::short_id(id)
        ),
        None => "Starts a new agent session in the Agent panel, where the reply opens.".to_owned(),
    }
}

/// What stands between the Ask row and a sent message, in its colour.
fn ask_note(link: &ChatLink) -> Option<([f32; 4], String)> {
    Some(match link {
        ChatLink::SignedOut => (theme::WARN, "Not signed in: the Agent panel asks you to sign in to Claude or Codex in Rush, and the message waits until then.".to_owned()),
        ChatLink::NoRush(_) => (theme::WARN, "Rush is not installed: the Agent panel says how to get it, and the message waits.".to_owned()),
        ChatLink::Failed(why) => (theme::WARN, format!("The Agent panel stopped on an error ({}): the message waits for its Try again.", clip(why, 120))),
        ChatLink::NeedsYou => (theme::WARN, "The agent waits on a question or an approval: answer it in Rush view first.".to_owned()),
        ChatLink::Unknown | ChatLink::Checking | ChatLink::Ready => return None,
    })
}

/// How a sent message stands, as the sending card says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Busy,
    /// Held until the owner acts (a sign-in, an install).
    Waiting,
    Failed,
}

/// The sending card's line for the message (`sent`, the last sent) and
/// the Chat's `link`.
fn send_line(sent: Option<&crate::app::chat_session::ChatSend>, link: &ChatLink) -> (Tone, String) {
    let short = sent.map(|s| crate::app::chat_session::short_id(&s.session)).unwrap_or_default();
    match sent.map(|s| &s.state) {
        Some(SendState::Failed(why)) => (
            Tone::Failed,
            format!("Rush did not take it: {}. The message is kept: Try again in the Agent panel sends it.", clip(why.trim(), 200)),
        ),
        Some(SendState::Sending) => (Tone::Busy, format!("Sending to session {short}")),
        _ => match link {
            ChatLink::SignedOut => (Tone::Waiting, "Waiting for a sign-in: sign in to Claude or Codex in the Agent panel and it goes.".to_owned()),
            ChatLink::NoRush(_) => (Tone::Waiting, "Rush is not installed: the Agent panel says how to get it. The message waits.".to_owned()),
            ChatLink::Failed(why) => (Tone::Failed, format!("The Agent panel stopped on an error: {}. The message waits for its Try again.", clip(why.trim(), 200))),
            ChatLink::Ready | ChatLink::NeedsYou => (Tone::Busy, format!("Sending to session {short}")),
            ChatLink::Unknown | ChatLink::Checking => (Tone::Busy, format!("Starting agent session {short}")),
        },
    }
}

/// The sending card's height at `width`: its head, the quote, the
/// state's line, where the reply opens and the buttons, each as wrapped.
fn sending_height(ui: &Ui, width: f32, text: &str, sent: Option<&crate::app::chat_session::ChatSend>, link: &ChatLink) -> f32 {
    let space = theme::space();
    let inner = (width - 2.0 * space.window_padding[0]).max(1.0);
    let wrapped = |s: &str| ui.calc_text_size_with_opts(s, false, inner)[1];
    let (tone, line) = send_line(sent.filter(|s| s.text == text), link);
    let state = wrapped(&line).max(theme::control_h());
    let reply = if tone == Tone::Failed { 0.0 } else { wrapped(REPLY_LINE) };
    let quote = wrapped(&format!("\u{201c}{}\u{201d}", clip(text, QUOTE_BYTES)));
    let gap = space.item_spacing[1];
    2.0 * space.window_padding[1] + 2.0 * theme::control_h() + quote + state + reply + 8.0 * gap + 16.0
}

/// The Ask row: the agent's glyph, **Ask the agent**, the query dim after
/// it, and an `Agent` chip at the right (`Needs you` while it waits).
fn ask_row(ui: &Ui, i: usize, selected: bool, query: &str, link: &ChatLink) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let right = x + ui.content_region_avail_width();
    let height = theme::row_h();
    let clicked = controls::ListRow::new(&format!("##palette-ask-{i}"), selected)
        .keep_open()
        .double_click()
        .draw(ui);
    if !ui.is_item_visible() {
        return clicked;
    }
    let off = ask_off(link).is_some();
    let ty = y + ((height - ui.text_line_height()) * 0.5).round();
    let draw = ui.get_window_draw_list();
    let pad = theme::space().window_padding[0];
    draw.add_text([x + pad, ty], if off { theme::DIM } else { theme::ACCENT }, icon::SPARKLES);
    let left = x + pad + 20.0;
    let (chip, ink) = if off { ("Needs you", theme::WARN) } else { ("Agent", theme::DIM) };
    let limit = chip_at(ui, &draw, right - pad, y, height, chip, theme::INPUT, ink) - 8.0;
    let label = "Ask the agent";
    let cx = marked(ui, &draw, left, ty, label, &[], if off { theme::DIM } else { theme::TEXT }, limit - left);
    let line = query.trim().lines().next().unwrap_or("");
    marked(ui, &draw, cx + 12.0, ty, &format!("\u{201c}{line}\u{201d}"), &[], theme::DIM, limit - cx - 24.0);
    clicked
}

/// The child-to-rule gap, the rule's trailing gap and one row.
fn footer_height(ui: &Ui) -> f32 {
    theme::control_h() + ui.clone_style().item_spacing()[1] * 2.0 + 1.0
}

fn draw_fields(
    ui: &Ui,
    width: f32,
    entry: &Value,
    fields: &[Value],
    inputs: &mut [String],
    focus: bool,
) -> (bool, bool) {
    ui.text_wrapped(text(entry, "label"));
    ui.separator();
    let line = ui.frame_height_with_spacing() + ui.text_line_height_with_spacing();
    let height = (line * fields.len() as f32).min((ui.content_region_avail()[1] - 2.0 * footer_height(ui)).max(line));
    theme::fixed_pane(ui, "##command-args", [width, height], || {
        for (i, (field_def, input)) in fields.iter().zip(inputs).enumerate() {
            let name = text(field_def, "name");
            let shape = text(field_def, "shape");
            let optional = if field_def["required"] == true {
                ""
            } else {
                " (optional)"
            };
            ui.text(format!("{name}{optional}"));
            if focus && i == 0 {
                ui.set_keyboard_focus_here();
            }
            let example = &field_def["example"];
            let hint = if example.is_null() {
                shape.to_owned()
            } else {
                format!(
                    "{shape}   e.g. {}",
                    example
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| example.to_string())
                )
            };
            ui.set_next_item_width(-1.0);
            ui.input_text(format!("##arg-{name}"), input)
                .hint(hint)
                .build();
        }
    });
    controls::action_group(ui, |row| {
        let run = row.primary_action_off("Run", "palette-run", None);
        ui.set_item_tooltip("Run (Enter)");
        let back = row.ghost("Back", "palette-back");
        ui.set_item_tooltip("Back to results (Esc)");
        if fields.len() > 1 {
            row.item(theme::key_hint_width(ui, "Tab", "next argument"), |ui| {
                theme::key_hint(ui, "Tab", "next argument");
            });
        }
        (run, back)
    })
}

/// Text and enum fields accept unquoted text. Structured values and
/// numbers use JSON literals, including explicit null and the empty string.
fn arguments(fields: &[Value], inputs: &[String]) -> Result<Value, String> {
    let mut params = serde_json::Map::new();
    for (spec, input) in fields.iter().zip(inputs) {
        let name = text(spec, "name");
        if input.trim().is_empty() {
            if spec["required"] == true {
                return Err(format!("Enter a value for {name}"));
            }
            continue;
        }
        let shape = text(spec, "shape");
        let scalar = shape.split_whitespace().next().unwrap_or("");
        let literal = match scalar {
            "string" | "path" => serde_json::from_str::<String>(input)
                .unwrap_or_else(|_| input.to_owned())
                .into(),
            _ => match serde_json::from_str(input) {
                Ok(value) => value,
                Err(_)
                    if matches!(
                        scalar,
                        "integer" | "number" | "boolean" | "object" | "array"
                    ) || scalar.starts_with(['[', '{']) =>
                {
                    return Err(format!("{name} expects {shape}"));
                }
                Err(_) => Value::String(input.to_owned()),
            },
        };
        params.insert(name.to_owned(), literal);
    }
    Ok(Value::Object(params))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_context_names_the_map_and_the_front_tab() {
        assert_eq!(context(Some("zanzibar"), Some("rifle")), "zanzibar › rifle");
        assert_eq!(context(Some("zanzibar"), Some("Zanzibar")), "zanzibar");
        assert_eq!(context(None, Some("Start")), "Start");
        assert_eq!(context(None, None), "No level open");
    }

    #[test]
    fn asking_for_focus_puts_the_caret_back_at_the_end() {
        let mut focus = Focus::default();
        focus.ask();
        assert!(focus.pending() && focus.caret_end);
    }

    #[test]
    fn a_recent_document_keeps_its_type_glyph() {
        let scnr = theme::type_glyph::tag(FourCC(*b"scnr"));
        assert_eq!(row_glyph("recent", "recent:map:Ascension"), scnr);
        assert_eq!(row_glyph("level", "level:h2:ascension"), scnr);
        let vehi = theme::type_glyph::tag(FourCC(*b"vehi"));
        assert_eq!(row_glyph("recent", "recent:vehi:objects\\vehicles\\banshee\\banshee:banshee"), vehi);
        assert_eq!(row_glyph("recent", "recent:playlists:Playlists").0, icon::FILE);
    }

    #[test]
    fn a_cut_answer_says_so_once_under_the_list() {
        assert_eq!(cut_note(12), None);
        assert!(cut_note(LIMIT).is_some_and(|n| n.contains(&LIMIT.to_string())));
    }

    #[test]
    fn form_preserves_string_ids_and_parses_typed_arguments() {
        let fields = [
            json!({"name":"name", "shape":"string", "required":true}),
            json!({"name":"at", "shape":"[x,y,z]", "required":true}),
            json!({"name":"snap", "shape":"boolean", "required":false}),
            json!({"name":"count", "shape":"integer", "required":false}),
        ];
        let args = ["007", "[1,2,3]", "false", ""].map(String::from);
        assert_eq!(
            arguments(&fields, &args).unwrap(),
            json!({"name":"007", "at":[1,2,3], "snap":false})
        );
        assert!(arguments(&fields, &["", "bad", "", ""].map(String::from)).is_err());
        assert!(arguments(&fields, &["007", "bad", "", ""].map(String::from)).is_err());
    }

    fn rows(kinds: &[&str]) -> Vec<Value> {
        kinds.iter().map(|k| json!({"kind": k, "label": k})).collect()
    }

    #[test]
    fn fields_come_first_and_sections_cap_with_a_more_row() {
        let mut kinds = vec!["command", "tag"];
        kinds.extend(std::iter::repeat_n("field", 10));
        kinds.push("command");
        let entries = rows(&kinds);
        let items = layout(&entries, &HashSet::new(), None);
        assert_eq!(items[0], Item::Header { section: Section::Fields, count: 10 });
        assert_eq!(items[1], Item::Entry(2));
        assert_eq!(items[1 + FIELD_CAP], Item::More { section: Section::Fields, hidden: 2 });
        // Then the others in the order their best row came.
        assert_eq!(items[2 + FIELD_CAP], Item::Header { section: Section::Commands, count: 2 });
        assert_eq!(items[3 + FIELD_CAP..5 + FIELD_CAP], [Item::Entry(0), Item::Entry(12)]);
        assert_eq!(items[5 + FIELD_CAP], Item::Header { section: Section::Tags, count: 1 });
        // Expanded, the fields are whole.
        let open = layout(&entries, &HashSet::from([Section::Fields]), None);
        assert!(!open.iter().any(|i| matches!(i, Item::More { .. })));
        assert_eq!(open.len(), items.len() + 1);
        // A section alone is never capped.
        let alone = layout(&rows(&["tag"; 30]), &HashSet::new(), None);
        assert_eq!(alone.len(), 31);
    }

    #[test]
    fn the_ask_row_comes_first_unless_the_first_row_names_the_text() {
        let redo = vec![json!({"id": "menu:redo", "kind": "command", "label": "Redo", "detail": "Make the grunts redo the last edit"})];
        // A sentence nothing names goes to the agent: its row first.
        assert_eq!(ask_at(Mode::All, "make the grunts more aggressive", &[], false), Some(AskAt::First));
        assert_eq!(ask_at(Mode::All, "make the grunts redo", &redo, false), Some(AskAt::First), "a description is prose");
        // A row that names the text runs; the Ask row waits under the results.
        assert_eq!(ask_at(Mode::All, "redo", &redo, false), Some(AskAt::Last));
        // From the Agent panel it comes first anyway; never in Go to or for nothing typed.
        assert_eq!(ask_at(Mode::All, "redo", &redo, true), Some(AskAt::First));
        assert_eq!(ask_at(Mode::Open, "make it red", &[], false), None);
        assert_eq!(ask_at(Mode::All, "   ", &[], true), None);
        let first = layout(&redo, &HashSet::new(), Some(AskAt::First));
        assert_eq!(first[..2], [Item::Header { section: Section::Agent, count: 1 }, Item::Ask]);
        assert_eq!(first[step(&first, 0, 0)], Item::Ask, "Enter sends");
        let last = layout(&redo, &HashSet::new(), Some(AskAt::Last));
        assert_eq!(last.last(), Some(&Item::Ask));
        assert_eq!(last[step(&last, 0, 0)], Item::Entry(0), "Enter runs Redo");
        // The Ask row's header leaves a section alone whole.
        let tags = rows(&["tag"; 30]);
        assert_eq!(layout(&tags, &HashSet::new(), Some(AskAt::First)).len(), 33);
        // With the Ask row first, the API's methods wait behind one row;
        // after the results they list as a capped section.
        let methods = rows(&["method"; 12]);
        let first = layout(&methods, &HashSet::new(), Some(AskAt::First));
        assert_eq!(first[2..], [Item::More { section: Section::Methods, hidden: 12 }]);
        let shown = layout(&methods, &HashSet::from([Section::Methods]), Some(AskAt::First));
        assert_eq!(shown.len(), 2 + 1 + 12);
        let last = layout(&methods, &HashSet::new(), Some(AskAt::Last));
        assert_eq!(last[0], Item::Header { section: Section::Methods, count: 12 });
    }

    #[test]
    fn the_sending_card_says_where_the_message_stands() {
        use crate::app::chat_session::ChatSend;
        let id = "0f1e2d3c-4b5a-4697-8877-665544332211";
        let sent = |state| ChatSend { text: "hi".into(), session: id.into(), state };
        let queued = sent(SendState::Queued);
        let (tone, line) = send_line(Some(&queued), &ChatLink::Checking);
        assert_eq!((tone, line.as_str()), (Tone::Busy, "Starting agent session 0f1e2d3c"));
        assert_eq!(send_line(Some(&queued), &ChatLink::SignedOut).0, Tone::Waiting);
        assert_eq!(send_line(Some(&queued), &ChatLink::NoRush("none".into())).0, Tone::Waiting);
        assert_eq!(send_line(Some(&queued), &ChatLink::Failed("boom".into())).0, Tone::Failed);
        let (tone, line) = send_line(Some(&sent(SendState::Sending)), &ChatLink::Ready);
        assert_eq!((tone, line.as_str()), (Tone::Busy, "Sending to session 0f1e2d3c"));
        let (tone, line) = send_line(Some(&sent(SendState::Failed("no such session".into()))), &ChatLink::Ready);
        assert_eq!(tone, Tone::Failed);
        assert!(line.contains("no such session") && line.contains("Try again"), "{line}");
        // The row is off only while the agent waits on the owner.
        assert!(ask_off(&ChatLink::NeedsYou).is_some());
        assert!(ask_off(&ChatLink::SignedOut).is_none());
        assert_eq!(clip("abcdef", 3), "abc\u{2026}");
        assert_eq!(clip("ab", 3), "ab");
        assert!(destination(None).starts_with("Starts a new agent session"));
        assert!(destination(Some(id)).contains("0f1e2d3c"));
    }

    #[test]
    fn keys_skip_headers_and_tab_jumps_sections() {
        let entries = rows(&["field", "field", "command", "command", "tag"]);
        let items = layout(&entries, &HashSet::new(), None);
        // Header, 2 fields, header, 2 commands, header, 1 tag.
        let first = step(&items, 0, 0);
        assert_eq!(first, 1);
        assert_eq!(step(&items, first, 1), 2);
        assert_eq!(step(&items, 2, 1), 4);
        assert_eq!(step(&items, 4, -1), 2);
        assert_eq!(step(&items, 1, -1), 1);
        assert_eq!(step(&items, 1, ROWS as isize), 7);
        assert_eq!(step(&items, items.len(), 0), 7);
        assert_eq!(next_section(&items, 1, true), 4);
        assert_eq!(next_section(&items, 4, true), 7);
        assert_eq!(next_section(&items, 7, true), 1);
        assert_eq!(next_section(&items, 1, false), 7);
    }

    #[test]
    fn esc_closes_from_anywhere_and_steps_back_from_a_form() {
        let none = Pressed::default();
        assert_eq!(verdict(none, false), Verdict::Stay);
        let esc = Pressed { escape: true, ..none };
        assert_eq!(verdict(esc, false), Verdict::Close);
        assert_eq!(verdict(esc, true), Verdict::Back);
        let toggle = Pressed { toggle: true, ..none };
        assert_eq!(verdict(toggle, false), Verdict::Close);
        assert_eq!(verdict(toggle, true), Verdict::Close);
        let outside = Pressed { outside: true, ..none };
        assert_eq!(verdict(outside, true), Verdict::Close);
    }

    #[test]
    fn focus_is_asked_until_the_field_is_seen_active() {
        let mut focus = Focus::default();
        assert!(!focus.pending());
        focus.ask();
        // The first frames of the window may drop the request.
        focus.seen(false);
        focus.seen(false);
        assert!(focus.pending());
        focus.seen(true);
        assert!(!focus.pending());
        // Clicking a row takes the focus away; ask again.
        focus.ask();
        assert!(focus.pending());
    }

    #[test]
    fn tag_types_are_named_in_words() {
        let name = |g: &[u8; 4]| type_name(FourCC(*g));
        assert_eq!(name(b"scnr"), "Scenario");
        assert_eq!(name(b"shad"), "Shader");
        assert_eq!(name(b"bipd"), "Biped");
        assert_eq!(name(b"bitm"), "Bitmap");
        // Every word with capitals past the first letter keeps its initialism.
        for (code, word) in [
            (b"adlg", "AI dialogue globals"),
            (b"mdlg", "AI mission dialogue"),
            (b"hmt ", "HUD messages"),
            (b"hudg", "HUD globals"),
            (b"nhdt", "HUD"),
            (b"sbsp", "Structure BSP"),
            (b"wgit", "UI screen"),
            (b"wgtz", "UI globals"),
            (b"wigl", "Shared UI globals"),
        ] {
            assert_eq!(name(code), word, "{}", String::from_utf8_lossy(code));
        }
        // Unknown to everything: the lower-case code.
        assert_eq!(name(b"zzzz"), "zzzz");
    }

    #[test]
    fn a_tag_row_id_splits_into_map_group_and_path() {
        let (map, group, path) = tag_parts("tag:zanzibar:weap:objects\\weapons\\rifle").unwrap();
        assert_eq!((map, group.0, path), ("zanzibar", *b"weap", "objects\\weapons\\rifle"));
        // A group with a trailing space is written trimmed.
        let (_, group, _) = tag_parts("tag::sky:sky\\day").unwrap();
        assert_eq!(group.0, *b"sky ");
        assert!(tag_parts("level:h2:zanzibar").is_none());
        assert!(tag_parts("tag:zanzibar:weap").is_none());
    }

    #[test]
    fn qualified_results_only_resolve_in_their_own_map() {
        assert!(shown_result("", None));
        assert!(shown_result("Zanzibar", Some("zanzibar")));
        assert!(!shown_result("lockout", Some("zanzibar")));
        assert!(!shown_result("lockout", None));
    }

    #[test]
    fn matches_are_marked_case_blind_and_merged() {
        let words = marks("=  Rounds sec group:weap");
        assert_eq!(words, ["rounds", "sec"]);
        assert_eq!(spans("Rounds per second", &words), [(0, 6), (11, 14)]);
        assert_eq!(spans("aaa", &marks("aa a")), [(0, 3)]);
        assert!(spans("Speed", &marks("")).is_empty());
    }
}
