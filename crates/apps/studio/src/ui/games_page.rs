//! The Games page (docs/apps/studio/home.md, "Games"), a page of the strip
//! (`LinkPage::Games`, key `games`): the disc folder's sources and the
//! packages as a list at the left, the picked one beside it with its maps
//! as cards.
//!
//! ```text
//!  Games   ~/disc          [Change...] [Rescan]  [ Search maps  ] [Open file...]
//!  ───────────────────────────────────────────────────────────────────────────
//!  HALO 2                   │ Halo 2 (Xbox disc)                  Installed
//!  ▌● Halo 2 disc      26   │ ~/disc/halo2.iso · 4.4 GB · 26 maps      Reveal
//!   ▲ Map Pack          9   │ ───────────────────────────────────────────────
//!  HALO 1                   │ CAMPAIGN · 14
//!   ○ Halo 1 disc      10   │ ┌────────┐ ┌────────┐ ┌────────┐ ┌────────┐
//!  PACKAGES                 │ │picture │ │picture │ │░poster░│ │picture │
//!   ▣ My content        3   │ └────────┘ └────────┘ └────────┘ └────────┘
//! ```
//!
//! The data is the app's: `app::content_sources` (the folder's scan and each
//! source's install state) and `app::content_library` (every map and package
//! as an [`Item`]). Opening a card pushes its actions; the level opens as
//! World, and this page stays in the strip behind it.
//!
//! Keys (focus follows [`Zone`]): Up and Down move in the
//! focused pane, Left and Right go between the list and the cards, Enter
//! goes into the cards, runs the header button or opens a card, Escape
//! clears the search, else steps back out, Tab cycles the zones, Cmd+F
//! takes the search, and typing a name jumps to it. The row or card the keys
//! are on wears a ring from the first key until the mouse clicks.
use std::path::{Path, PathBuf};

use cmd_import::{Game, Kind, Source, Unknown};
use dear_imgui_rs::{Key, MouseButton, StyleColor, Ui, WindowFlags};

use super::controls::{self, ViewState, drawer};
use super::map_list::MapListUi;
use super::states;
use crate::app::content_library::{self as library, Go, Item, Pic, Section};
use crate::app::content_sources::{opens, source_id};
use crate::app::frame::Drawer;
use crate::app::panel_state::Loading;
use crate::app::{Action, App};
use crate::play::LinkTone;
use crate::theme::welcome::{self, CardLook};
use crate::theme::{self, ButtonKind, icon};
use crate::viewport::Gpu;

/// The source list's width, and under [`NARROW_UNDER`] points of page its
/// narrower width.
const LIST_W: f32 = 260.0;
const LIST_W_NARROW: f32 = 220.0;
const NARROW_UNDER: f32 = 760.0;
/// The head's search field.
const SEARCH_W: f32 = 320.0;
/// The room at a list row's right for its state mark.
const MARK_W: f32 = 22.0;
/// How long a typed name is held for the next letter, in seconds.
const AHEAD_HOLD: f64 = 1.0;
/// Why a file picker is off in a window-less run.
pub(super) const NO_WINDOW: &str = "File pickers open in the window only";

/// What is picked in the list.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Pick {
    /// No source: the disc folder's own state (not set, being read, empty).
    Disc,
    /// A source of the scan, by its id.
    Source(String),
    Mine,
    Downloaded,
    Converted,
    Unread,
}

impl Pick {
    /// Its widget id.
    fn key(&self) -> String {
        match self {
            Pick::Disc => "disc".into(),
            Pick::Source(id) => format!("source-{id}"),
            Pick::Mine => "mine".into(),
            Pick::Downloaded => "downloaded".into(),
            Pick::Converted => "converted".into(),
            Pick::Unread => "unread".into(),
        }
    }
}

/// A source's state, as its row's mark and its chip say it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Installed,
    Stale,
    New,
    Installing,
    Failed,
    Unsupported,
    /// A package row has none.
    Plain,
}

impl Mark {
    /// The word a hover says.
    fn word(self) -> &'static str {
        match self {
            Mark::Installed => "Installed",
            Mark::Stale => "Out of date",
            Mark::New => "Not installed",
            Mark::Installing => "Installing",
            Mark::Failed => "Failed",
            Mark::Unsupported => "Not supported",
            Mark::Plain => "",
        }
    }
}

/// Where the keys act.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Zone {
    /// The head's search field.
    Search,
    #[default]
    List,
    /// The detail's header button.
    Button,
    /// An explicit install alongside a failed check's Retry.
    Install,
    Cards,
}

/// The page's own state, kept across frames and visits.
#[derive(Default)]
pub struct GamesUi {
    /// The row last picked; none until the first look lands.
    pick: Option<Pick>,
    /// The sources named by Home, kept while an install changes their state.
    conversions: Vec<String>,
    query: String,
    zone: Zone,
    /// The card the keys are on, among every card shown.
    card: usize,
    /// Cards to a row in the last draw.
    cols: usize,
    /// Enter was pressed on a card: the next draw opens it.
    open_card: bool,
    /// Enter was pressed on the header button: the next draw runs it.
    press: bool,
    /// The keys want the search field.
    focus_search: bool,
    /// The row or card the keys moved to is brought into view.
    reveal: bool,
    /// The letters typed to jump to a name, and when the last came.
    ahead: (String, f64),
    /// The keys last placed the cursor, so it wears the ring. A click of the
    /// mouse clears it: a row the mouse picked keeps its fill alone.
    by_keys: bool,
}

#[cfg(test)]
impl GamesUi {
    /// Where the keys are: the zone, the card, the search typed, the row
    /// picked and whether the keys placed it (tests).
    pub(crate) fn probe(&self) -> (&'static str, usize, String, Option<String>, bool) {
        let zone = match self.zone {
            Zone::Search => "search",
            Zone::List => "list",
            Zone::Button => "button",
            Zone::Install => "install",
            Zone::Cards => "cards",
        };
        (zone, self.card, self.query.clone(), self.pick.as_ref().map(Pick::key), self.by_keys)
    }
}

impl GamesUi {
    pub(super) fn show_conversions(&mut self, sources: Vec<String>) {
        *self = Self { conversions: sources, reveal: true, ..Default::default() };
    }

    fn rows(&self, model: &Model, filter: &str) -> Vec<Entry> {
        let mut rows = entries(model, filter);
        if !self.conversions.is_empty() {
            rows.retain(|e| matches!(&e.pick, Pick::Source(id) if self.conversions.contains(id)));
        }
        rows
    }

    /// The row in front: the pick while it is still listed, else the first
    /// source that needs something (failed, out of date, not installed),
    /// else the first.
    fn current(&self, model: &Model, list: &[Entry]) -> Pick {
        if let Some(p) = self.pick.as_ref().filter(|p| model.has(p, list)) {
            return p.clone();
        }
        model.first(list)
    }
}

/// One source of the scan, with its state and its maps as cards.
struct Src {
    s: Source,
    name: String,
    id: String,
    mark: Mark,
    /// The installer's last error, while it stands.
    fail: Option<String>,
    items: Vec<Item>,
}

impl Src {
    fn check_failed(&self) -> bool {
        self.mark == Mark::Failed && self.fail.is_none()
    }
}

/// What the page shows, read from the app each frame.
struct Model {
    /// The disc folder, when one is set.
    folder: Option<PathBuf>,
    /// The first look at it has landed.
    looked: bool,
    sources: Vec<Src>,
    unknown: Vec<Unknown>,
    mine: Vec<Item>,
    downloaded: Vec<Item>,
    converted: Vec<Item>,
}

impl Model {
    fn build(app: &App) -> Model {
        let folder = app.content_folder().filter(|f| !f.as_os_str().is_empty());
        let mut sources = Vec::new();
        let mut unknown = Vec::new();
        if let Some(found) = app.content() {
            for (at, s) in found.scan.sources.iter().enumerate() {
                let id = source_id(s);
                let state = app.content_state(s);
                let fail = app
                    .content_last_install()
                    .filter(|(src, _)| *src == id)
                    .and_then(|(_, result)| result.as_ref().err().cloned())
                    .filter(|_| state != "installing");
                let mark = match state {
                    "unsupported" => Mark::Unsupported,
                    "installing" => Mark::Installing,
                    // The installer can convert formats the editor cannot open.
                    _ if opens(s.kind).is_err() => Mark::Unsupported,
                    "probe_failed" => Mark::Failed,
                    _ if fail.is_some() => Mark::Failed,
                    "stale" => Mark::Stale,
                    "installed" => Mark::Installed,
                    _ => Mark::New,
                };
                let mut items = library::source_items(app, s, at);
                // A Halo 3 level opens as the game builds it: nothing
                // before the install.
                if matches!(s.kind, Kind::Halo3Xbox | Kind::Halo3XboxDlc) && state == "new" {
                    for item in items.iter_mut().filter(|i| i.off.is_none()) {
                        item.off = Some("Install Halo 3 first");
                    }
                }
                sources.push(Src { s: s.clone(), name: app.source_display_name(s), id, mark, fail, items });
            }
            unknown = found.scan.unknown.clone();
        }
        Model {
            folder,
            looked: app.content().is_some(),
            sources,
            unknown,
            mine: library::items(app, Section::Mine),
            downloaded: library::items(app, Section::Downloaded),
            converted: library::converted(app),
        }
    }

    /// Whether `pick` is a row of the list (or the disc folder's own state,
    /// while there is no source).
    fn has(&self, pick: &Pick, list: &[Entry]) -> bool {
        match pick {
            Pick::Disc => self.sources.is_empty() && self.unknown.is_empty(),
            other => list.iter().any(|e| e.pick == *other),
        }
    }

    /// The row to start on.
    fn first(&self, list: &[Entry]) -> Pick {
        if self.sources.is_empty() && self.unknown.is_empty() {
            return Pick::Disc;
        }
        [Mark::Failed, Mark::Stale, Mark::New]
            .into_iter()
            .find_map(|mark| list.iter().find(|e| e.mark == mark))
            .or_else(|| list.first())
            .map_or(Pick::Disc, |e| e.pick.clone())
    }

    fn src(&self, id: &str) -> Option<&Src> {
        self.sources.iter().find(|s| s.id == id)
    }

    fn items_of(&self, pick: &Pick) -> &[Item] {
        match pick {
            Pick::Source(id) => self.src(id).map_or(&[], |s| &s.items),
            Pick::Mine => &self.mine,
            Pick::Downloaded => &self.downloaded,
            Pick::Converted => &self.converted,
            Pick::Disc | Pick::Unread => &[],
        }
    }
}

/// One row of the list.
struct Entry {
    pick: Pick,
    /// The group heading it stands under.
    group: &'static str,
    glyph: &'static str,
    name: String,
    mark: Mark,
    count: usize,
    /// How many of its cards the search keeps.
    hits: usize,
    tip: String,
}

/// The list's rows in order: the games with sources (Halo 2, Halo 1,
/// Halo 3), the packages, and the files that could not be read.
fn entries(model: &Model, filter: &str) -> Vec<Entry> {
    let hits = |items: &[Item]| items.iter().filter(|i| library::matches(i, filter)).count();
    let mut out = Vec::new();
    for game in [Game::Halo2, Game::Halo1, Game::Halo3] {
        for src in model.sources.iter().filter(|s| s.s.kind.game() == game) {
            let name = src.name.clone();
            let file = src.s.path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let state = match src.mark {
                Mark::Failed if src.check_failed() => "Probe failed",
                Mark::Failed => "Install failed",
                other => other.word(),
            };
            out.push(Entry {
                pick: Pick::Source(src.id.clone()),
                group: game.label(),
                glyph: if src.s.path.is_file() { icon::DISC } else { icon::FOLDER },
                tip: format!("{} \u{b7} {file} \u{b7} {state}", library::short(src.s.kind)),
                name,
                mark: src.mark,
                count: src.items.len(),
                hits: hits(&src.items),
            });
        }
    }
    let package = |pick: Pick, name: &str, items: &[Item], tip: &str| Entry {
        pick,
        group: "Packages",
        glyph: icon::PACKAGE,
        name: name.to_owned(),
        mark: Mark::Plain,
        count: items.len(),
        hits: hits(items),
        tip: tip.to_owned(),
    };
    let only_unread = model.sources.is_empty() && !model.unknown.is_empty()
        && model.mine.is_empty() && model.downloaded.is_empty() && model.converted.is_empty();
    if !only_unread {
        out.push(package(Pick::Mine, "My content", &model.mine, "Packages you made and the open game type script"));
        out.push(package(Pick::Downloaded, "Downloaded", &model.downloaded, "Packages that came from Live or an import"));
    }
    if !model.converted.is_empty() {
        out.push(package(Pick::Converted, "Converted from Halo 1", &model.converted, "Halo 1 maps converted from your discs"));
    }
    if !model.unknown.is_empty() {
        out.push(Entry {
            pick: Pick::Unread,
            group: "Other",
            glyph: icon::FILE,
            name: "Unread files".into(),
            mark: Mark::Plain,
            count: model.unknown.len(),
            hits: model.unknown.len(),
            tip: "Disc images and maps no source matched".into(),
        });
    }
    out
}

/// Cards under one heading.
struct Group<'a> {
    heading: String,
    items: Vec<&'a Item>,
}

/// The cards the detail shows, by heading. A search shows the matches of
/// every row under that row's name; a source shows its maps by mode; a
/// package list is one run with no heading.
fn groups<'a>(model: &'a Model, list: &[Entry], pick: &Pick, filter: &str) -> Vec<Group<'a>> {
    if !filter.is_empty() {
        return list
            .iter()
            .filter(|e| !matches!(e.pick, Pick::Unread))
            .filter_map(|e| {
                let items: Vec<&Item> = model.items_of(&e.pick).iter().filter(|i| library::matches(i, filter)).collect();
                (!items.is_empty()).then(|| Group { heading: e.name.clone(), items })
            })
            .collect();
    }
    if let Pick::Source(id) = pick
        && model.src(id).is_some_and(|s| s.mark == Mark::Unsupported)
    {
        return Vec::new();
    }
    let items = model.items_of(pick);
    if !matches!(pick, Pick::Source(_)) {
        return if items.is_empty() { Vec::new() } else { vec![Group { heading: String::new(), items: items.iter().collect() }] };
    }
    ["Campaign", "Multiplayer", ""]
        .into_iter()
        .filter_map(|mode| {
            let items: Vec<&Item> = items.iter().filter(|i| i.mode == mode).collect();
            let heading = if mode.is_empty() { "Other" } else { mode };
            (!items.is_empty()).then(|| Group { heading: heading.to_owned(), items })
        })
        .collect()
}

/// A path as a person writes it: the home folder as `~`.
fn shown(path: &Path) -> String {
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from)
        && let Ok(rest) = path.strip_prefix(&home)
    {
        return if rest.as_os_str().is_empty() { "~".into() } else { format!("~/{}", rest.display()) };
    }
    path.display().to_string()
}

/// The whole page: the head across the width, the list at the left and the
/// picked row beside it, each pane with a scroll of its own. `dialogs`
/// lets the page open the system's file pickers.
pub(super) fn draw(ui: &Ui, app: &mut App, st: &mut GamesUi, dialogs: bool, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
    let _tips = ui.push_style_var(dear_imgui_rs::StyleVar::WindowRounding(theme::tooltip_r(0.0)));
    app.poll_content();
    if let Some(source) = app.take_games_source() {
        // A repair must show the source even if the last visit was a search.
        *st = GamesUi { pick: Some(Pick::Source(source)), reveal: true, ..Default::default() };
    }
    // The ring is the keys': a click of the mouse takes it off the row it
    // picked, and the next key of the page puts it back.
    if ui.is_mouse_clicked(MouseButton::Left) || ui.is_mouse_clicked(MouseButton::Right) {
        st.by_keys = false;
    }
    let mut actions: Vec<Action> = Vec::new();
    let model = Model::build(app);
    if model.looked && !st.conversions.is_empty() && !st.conversions.iter().any(|id| model.src(id).is_some()) {
        st.conversions.clear();
    }
    // The keys act on what the last frame drew: the rows and cards the
    // search kept then.
    {
        let filter = st.query.trim().to_lowercase();
        let list = st.rows(&model, &filter);
        let cur = st.current(&model, &list);
        // A rescan can remove the picked row or replace the folder's empty
        // state. Remember the same replacement the list and detail show.
        if (model.looked || model.folder.is_none()) && st.pick.as_ref() != Some(&cur) {
            st.pick = Some(cur.clone());
            st.card = 0;
            if matches!(st.zone, Zone::Button | Zone::Install | Zone::Cards) {
                st.zone = Zone::List;
            }
        }
        let lens: Vec<usize> = groups(&model, &list, &cur, &filter).iter().map(|g| g.items.len()).collect();
        let button = filter.is_empty()
            && match &cur {
                Pick::Source(id) => model.src(id).is_some_and(|s| verb_of(s.mark).is_some()),
                _ => false,
            };
        keys(ui, app, st, &list, &cur, &lens, button, &model);
    }
    head(ui, app, st, &model, dialogs, &mut actions);
    let filter = st.query.trim().to_lowercase();
    let list = st.rows(&model, &filter);
    let cur = st.current(&model, &list);
    let cards = groups(&model, &list, &cur, &filter);

    let width = ui.content_region_avail()[0];
    let list_w = if width < NARROW_UNDER { LIST_W_NARROW } else { LIST_W };
    let scanning = app.content_scanning() && !model.looked;
    theme::panel_pane(ui, "##games-sources", list_w, WindowFlags::empty(), || {
        list_pane(ui, st, &list, &cur, &filter, scanning, !sidebar_has_keys(app));
    });
    drawer::beside(ui);
    theme::panel_body(ui, "##games-detail", || {
        detail_pane(ui, app, st, &model, &list, &cur, &cards, &filter, scanning, dialogs, gpu, pictures, &mut actions);
    });
    st.reveal = false;
    for action in actions {
        app.dispatch(action);
    }
}

// ---- The head ------------------------------------------------------------

/// The head: **Games**, the disc folder, **Change...** and **Rescan**, the
/// search, **Open file...**.
fn head(ui: &Ui, app: &mut App, st: &mut GamesUi, model: &Model, dialogs: bool, actions: &mut Vec<Action>) {
    let folder = model.folder.as_deref().map(shown).unwrap_or_default();
    let path = model.folder.as_ref().map(|f| f.display().to_string()).unwrap_or_default();
    let tip = if path.is_empty() { "Choose the folder that holds your Halo disc images or maps".to_owned() } else { format!("Disc folder: {path}") };
    let scan_off = if model.folder.is_none() { Some("Choose a disc folder first") } else if app.content_scanning() { Some("A scan is running") } else { None };
    let picker_off = (!dialogs).then_some(NO_WINDOW);
    let folder_acts = [
        drawer::Act::button("Change…", "games-change", ButtonKind::Ghost).off(picker_off).tip(&tip),
        drawer::Act::button("Rescan", "games-rescan", ButtonKind::Ghost).off(scan_off).tip("Look in the disc folder again"),
    ];
    let open_acts = [drawer::Act::button("Open file…", "games-open-file", ButtonKind::Ghost)
        .off(picker_off)
        .tip("Open a disc image or a map from anywhere")];
    use controls::page_head::{GAP, acts_width};
    let right = acts_width(ui, &folder_acts) + SEARCH_W + acts_width(ui, &open_acts) + 2.0 * GAP;
    let mut band = controls::page_head::page_head_with_body_padding(
        ui, (icon::DISC, theme::DIM), "Games", &folder, right, theme::WINDOW_PADDING,
    );
    let changed = band.acts(&folder_acts);
    st.focus_search |= super::interact::find_asked(super::interact::Panel::Page);
    if sidebar_has_keys(app) {
        st.focus_search = false;
    }
    band.search_focus("##games-search", "Search maps or paste a path", &mut st.query, SEARCH_W, st.focus_search);
    // Focus requests take effect on a later frame. Follow the input itself,
    // including pointer clicks, before another control becomes the last item.
    if ui.is_item_active() {
        st.focus_search = false;
        st.zone = Zone::Search;
    } else if !st.focus_search && st.zone == Zone::Search {
        st.zone = Zone::List;
    }
    let opened = band.acts(&open_acts);
    band.end();
    match changed {
        Some(0) => choose_folder(app),
        Some(_) => app.content_rescan(),
        None => {}
    }
    if opened.is_some() {
        super::open_source_dialog(actions);
    }
}

/// Pick the disc folder in the system's dialog.
pub(super) fn choose_folder(app: &mut App) {
    if let Some(folder) = crate::ui::file_dialog::FileDialog::new().set_title("Choose the folder holding your Halo discs or maps").pick_folder() {
        app.set_content_folder(folder);
    }
}

// ---- The list ------------------------------------------------------------

fn list_pane(ui: &Ui, st: &mut GamesUi, list: &[Entry], cur: &Pick, filter: &str, scanning: bool, focused: bool) {
    if !st.conversions.is_empty() && controls::action(ui, "Show all sources", "games-show-all-sources") {
        st.conversions.clear();
        st.zone = Zone::List;
    }
    if scanning {
        skeleton(ui);
    }
    let mut group = "";
    for e in list {
        if e.group != group {
            if !group.is_empty() {
                // Drawer rows are flush, including the last one in a group.
                let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
                ui.dummy([0.0, theme::GAP]);
            }
            group = e.group;
            welcome::heading(ui, group, None);
        }
        let id = format!("{}###games-row-{}", e.name, e.pick.key());
        let n = if filter.is_empty() { e.count } else { e.hits };
        let meta = n.to_string();
        let dim = !filter.is_empty() && e.hits == 0;
        let mut row = drawer::Row::new(&id, &e.name)
            .title_fit(theme::fit_key)
            .glyph(e.glyph, theme::DIM)
            .meta(&meta, theme::FAINT)
            .selected(e.pick == *cur)
            .trailing(MARK_W)
            .tip(&e.tip);
        if dim {
            row = row.ink(theme::FAINT);
        }
        let hit = row.draw(ui);
        if e.mark != Mark::Plain {
            let centre = [hit.max[0] - MARK_W * 0.5, (hit.min[1] + hit.max[1]) * 0.5];
            draw_mark(centre, e.mark);
        }
        if e.pick == *cur {
            if focused && st.by_keys && st.zone == Zone::List {
                theme::key_ring(ui);
            }
            if st.reveal && st.zone == Zone::List {
                ui.set_scroll_here_y(0.5);
            }
        }
        if hit.clicked {
            st.pick = Some(e.pick.clone());
            st.zone = Zone::List;
            st.card = 0;
        }
        hit.end(ui);
    }
}

/// Rows of the list's width at rest, while the first look is read.
fn skeleton(ui: &Ui) {
    let dl = theme::paint();
    let _flush = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0; 2]));
    for n in 0..6 {
        let w = ui.content_region_avail()[0];
        let [x, y] = ui.cursor_screen_pos();
        let h = theme::row_h();
        ui.dummy([w, h]);
        let share = [0.8, 0.6, 0.7, 0.5, 0.75, 0.55][n];
        let inset = (h - ui.text_line_height()) * 0.5;
        dl.add_rect([x + 8.0, y + inset], [x + 8.0 + (w - 16.0) * share, y + h - inset], theme::INPUT).rounding(theme::control_r(theme::CONTROL_R)).filled(true).build();
    }
}

/// A state's mark at `centre`: a filled dot installed, a triangle out of
/// date, a ring not installed, a ring with a dot installing, a bang failed,
/// a dash not supported.
fn draw_mark(centre: [f32; 2], mark: Mark) {
    let dl = theme::paint();
    let [x, y] = centre;
    match mark {
        Mark::Installed => {
            dl.add_circle(centre, 4.0, theme::OK).filled(true).build();
        }
        Mark::Stale => {
            dl.add_polyline(vec![[x - 4.5, y + 3.5], [x + 4.5, y + 3.5], [x, y - 4.5], [x - 4.5, y + 3.5]], theme::WARN).thickness(1.75).build();
        }
        Mark::New => {
            dl.add_circle(centre, 3.5, theme::DIM).filled(false).thickness(1.5).build();
        }
        Mark::Installing => {
            dl.add_circle(centre, 4.0, theme::ACCENT).filled(false).thickness(1.5).build();
            dl.add_circle(centre, 1.75, theme::ACCENT).filled(true).build();
        }
        Mark::Failed => {
            dl.add_line([x, y - 4.5], [x, y + 0.5], theme::ERROR).thickness(2.0).build();
            dl.add_circle([x, y + 3.5], 1.1, theme::ERROR).filled(true).build();
        }
        Mark::Unsupported => {
            dl.add_line([x - 3.5, y], [x + 3.5, y], theme::FAINT).thickness(1.5).build();
        }
        Mark::Plain => {}
    }
}

// ---- The detail ----------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn detail_pane(
    ui: &Ui,
    app: &mut App,
    st: &mut GamesUi,
    model: &Model,
    list: &[Entry],
    cur: &Pick,
    cards: &[Group<'_>],
    filter: &str,
    scanning: bool,
    dialogs: bool,
    gpu: &mut Gpu<'_>,
    pictures: &mut MapListUi,
    actions: &mut Vec<Action>,
) {
    if !filter.is_empty() {
        search_results(ui, app, st, filter, cards, gpu, pictures, actions);
        return;
    }
    match cur {
        Pick::Disc => disc_state(ui, app, model, scanning, dialogs),
        Pick::Source(id) => match model.src(id) {
            Some(src) => source(ui, app, st, src, cards, gpu, pictures, actions),
            None => disc_state(ui, app, model, scanning, dialogs),
        },
        Pick::Mine | Pick::Downloaded | Pick::Converted => packages(ui, app, st, cur, model, cards, gpu, pictures, actions),
        Pick::Unread => unread(ui, app, model),
    }
    let _ = list;
}

/// The disc folder with nothing to list: not set, being read, or empty.
fn disc_state(ui: &Ui, app: &mut App, model: &Model, scanning: bool, dialogs: bool) {
    let pressed = match (&model.folder, model.looked) {
        (None, _) => controls::view_state(
            ui,
            ViewState::NoSource,
            "No disc folder yet",
            "Choose the folder that holds your Halo disc images or maps.",
            Some(("Choose folder…", "games-choose-folder")),
        ),
        (Some(folder), false) if scanning => {
            controls::view_state(ui, ViewState::Loading, &format!("Looking in {}", shown(folder)), "", None);
            false
        }
        (Some(folder), _) => controls::view_state(
            ui,
            ViewState::Empty,
            &format!("Nothing found in {}", shown(folder)),
            "Put a Halo disc image or a folder of maps there, then rescan.",
            Some(("Choose another folder…", "games-empty-change")),
        ),
    };
    if pressed {
        if dialogs {
            choose_folder(app);
        } else {
            app.error(NO_WINDOW);
        }
    }
}

/// What a source's header button is: its words and whether it leads.
fn verb_of(mark: Mark) -> Option<&'static str> {
    match mark {
        Mark::New => Some("Install"),
        Mark::Stale => Some("Update"),
        Mark::Failed => Some("Retry"),
        Mark::Installing => Some("Cancel"),
        Mark::Installed | Mark::Unsupported | Mark::Plain => None,
    }
}

/// The chip's words and tone.
fn chip(app: &App, src: &Src) -> (String, LinkTone) {
    match src.mark {
        Mark::Installed => ("Installed".into(), LinkTone::View),
        Mark::Stale => ("Out of date".into(), LinkTone::Warn),
        Mark::New => ("Not installed".into(), LinkTone::Notice),
        Mark::Installing => match app.content_progress().filter(|p| p.source == src.id && p.total > 0) {
            Some(p) => (format!("Installing {} of {}", p.done.min(p.total), p.total), LinkTone::Live),
            None => ("Installing".into(), LinkTone::Live),
        },
        Mark::Failed if src.fail.is_some() => ("Install failed".into(), LinkTone::Warn),
        Mark::Failed => ("Probe failed".into(), LinkTone::Warn),
        Mark::Unsupported => ("Not supported".into(), LinkTone::Idle),
        Mark::Plain => (String::new(), LinkTone::Idle),
    }
}

/// A source: its header, its facts, one notice, then its maps as cards.
#[allow(clippy::too_many_arguments)]
fn source(ui: &Ui, app: &mut App, st: &mut GamesUi, src: &Src, cards: &[Group<'_>], gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    header(ui, app, st, src, actions);
    facts(ui, app, src);
    notice(ui, app, src);
    if src.mark == Mark::Unsupported {
        let _dim = ui.push_style_color(StyleColor::Text, theme::FAINT);
        for map in &src.s.maps {
            ui.text(format!("{} {map}.map", icon::FILE));
        }
        return;
    }
    if src.items.is_empty() {
        ui.text_disabled("This source holds no maps.");
        return;
    }
    card_grid(ui, app, st, cards, gpu, pictures, actions);
}

/// A failed check can be repeated without starting an install.
fn header(ui: &Ui, app: &mut App, st: &mut GamesUi, src: &Src, actions: &mut Vec<Action>) {
    let (word, tone) = chip(app, src);
    let verb = verb_of(src.mark);
    // The room the button takes is the widest verb's, so the chip stands
    // at one place whatever the source needs.
    let slot = ["Install", "Update", "Retry", "Cancel"]
        .iter()
        .map(|v| theme::action_width(ui, v, ButtonKind::Secondary))
        .fold(0.0_f32, f32::max);
    let gap = theme::space().item_spacing[0];
    let (left, right) = (ui.cursor_pos()[0], ui.cursor_pos()[0] + ui.content_region_avail()[0]);
    let chip_w = theme::caption_width(ui, &word) + 2.0 * theme::BADGE_PAD;
    let check = src.check_failed();
    let install_w = theme::action_width(ui, "Install", ButtonKind::Secondary);
    let chip_at = right - slot - gap - chip_w - if check { install_w + gap } else { 0.0 };
    ui.align_text_to_frame_padding();
    let name = controls::fit_text(ui, src.s.kind.label(), (chip_at - left - theme::EDGE).max(48.0));
    {
        let _bold = theme::push_bold(ui);
        ui.text(&name);
    }
    ui.same_line_with_pos(chip_at.max(left));
    theme::link_badge(ui, tone, &word);
    let Some(verb) = verb else { return };
    let other = app
        .content_progress()
        .filter(|p| p.finished.is_none() && p.source != src.id)
        .and_then(|p| app.content_source(&p.source).ok())
        .map(|s| format!("{} is installing", s.kind.game().label()));
    let cancel = src.mark == Mark::Installing;
    let install_id = format!("content-install-{}", src.id);
    let keyboard = std::mem::take(&mut st.press);
    if check {
        ui.same_line_with_pos(right - slot - gap - install_w);
        let install = controls::action_off(ui, "Install", &install_id, other.as_deref());
        if st.by_keys && st.zone == Zone::Install && !sidebar_has_keys(app) {
            theme::key_ring(ui);
        }
        if other.is_none() && (install || (keyboard && st.zone == Zone::Install)) {
            actions.push(Action::InstallContent(src.id.clone()));
        }
    }
    ui.same_line_with_pos(right - theme::action_width(ui, verb, ButtonKind::Secondary));
    let id = if cancel {
        format!("games-cancel-{}", src.id)
    } else if check {
        format!("games-recheck-{}", src.id)
    } else {
        install_id
    };
    let off = if check {
        app.content_scanning().then_some("Checking the disc folder")
    } else if cancel {
        None
    } else {
        other.as_deref()
    };
    let pressed = if cancel {
        controls::action_off(ui, verb, &id, off)
    } else {
        controls::primary_action_off(ui, verb, &id, off)
    };
    if off.is_none() && ui.is_item_hovered() {
        let tip = if cancel {
            "Stop the install".to_owned()
        } else if check {
            "Check the disc folder again without installing anything".to_owned()
        } else {
            format!("Converts the levels of {} into the tag store at {}", library::short(src.s.kind), shown(&app.data_root()))
        };
        ui.set_item_tooltip(controls::tooltip(&tip));
    }
    if st.by_keys && st.zone == Zone::Button && !sidebar_has_keys(app) {
        if cancel {
            theme::key_ring(ui);
        } else {
            theme::primary_key_ring(ui);
        }
    }
    if off.is_none() && (pressed || (keyboard && st.zone == Zone::Button)) {
        if cancel {
            if let Some(p) = app.content_progress() {
                let _ = app.jobs.stop(p.job);
            }
        } else if check {
            app.content_rescan();
        } else {
            actions.push(Action::InstallContent(src.id.clone()));
        }
    }
}

/// The path, the size and the count, with **Reveal** at the right edge.
fn facts(ui: &Ui, app: &mut App, src: &Src) {
    let reveal = theme::action_width(ui, "Reveal###games-reveal", ButtonKind::Ghost);
    let (left, right) = (ui.cursor_pos()[0], ui.cursor_pos()[0] + ui.content_region_avail()[0]);
    let line = format!(
        "{} \u{b7} {} \u{b7} {}",
        shown(&src.s.path),
        cmd_import::ui::size(src.s.bytes),
        crate::app::frame::plural(src.s.maps.len(), "map", "maps"),
    );
    ui.align_text_to_frame_padding();
    let fitted = controls::fit_text(ui, &line, (right - left - reveal - theme::EDGE).max(48.0));
    ui.text_disabled(&fitted);
    if fitted != line && ui.is_item_hovered() {
        controls::tooltip_data(ui, &[src.s.path.display().to_string()]);
    }
    ui.same_line_with_pos(right - reveal);
    if controls::ghost(ui, "Reveal", "games-reveal") {
        app.reveal_path(&src.s.path.display().to_string());
    }
    theme::gap_after_item(ui, theme::GAP);
}

/// The one notice a source has: the install running, how the last one
/// failed, what an install does, or why the source is not opened.
fn notice(ui: &Ui, app: &mut App, src: &Src) {
    if src.mark == Mark::Installing {
        let p = app.content_progress().filter(|p| p.source == src.id);
        let step = p.as_ref().map(|p| p.line.clone()).filter(|l| !l.is_empty()).unwrap_or_else(|| "Installing".to_owned());
        let mut loading = Loading::step(step);
        if let Some(p) = p.filter(|p| p.total > 0) {
            loading = loading.fraction(p.done as f32 / p.total as f32);
        }
        states::loading(ui, &loading);
        return;
    }
    if src.mark == Mark::Failed {
        let (title, why) = match &src.fail {
            Some(e) => ("Install failed", crate::app::panel_state::plain(e)),
            None => ("Probe failed", "Studio could not tell what of this source is installed.".to_owned()),
        };
        controls::view_state(ui, ViewState::Failed, title, &why, None);
        if controls::ghost(ui, "Open log", "games-open-log") {
            app.frame.drawer = Some(Drawer::Jobs);
        }
        if let Some(game) = crate::app::imports::store_game(src.s.kind.game()) {
            ui.same_line();
            if controls::ghost(ui, "Open Imports", "games-open-imports") {
                app.imports_show(true, Some(game));
            }
        }
        return;
    }
    if src.mark == Mark::Unsupported {
        controls::notice(ui, icon::INFO, &format!("Studio does not open {} maps", library::short(src.s.kind)), "", None);
        return;
    }
    if src.mark == Mark::New {
        let text = if matches!(src.s.kind, Kind::Halo3Xbox | Kind::Halo3XboxDlc) {
            "Install converts the disc's levels. An installed level opens as the game builds it."
        } else {
            "Install converts the disc's levels for the game. Its maps open here from the disc."
        };
        controls::notice(ui, icon::INFO, "Not installed", text, None);
    }
}

/// My content, Downloaded or the maps converted from Halo 1.
#[allow(clippy::too_many_arguments)]
fn packages(ui: &Ui, app: &mut App, st: &mut GamesUi, pick: &Pick, model: &Model, cards: &[Group<'_>], gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    if model.items_of(pick).is_empty() {
        match pick {
            Pick::Mine => {
                if controls::view_state(
                    ui,
                    ViewState::Empty,
                    "Nothing of yours yet",
                    "Map packages you make, your content packages and the open game type script show here.",
                    Some(("New scenario", "games-new-scenario")),
                ) {
                    app.window_menus.queued.push(crate::app::commands::menu_bar::WindowItem::NewMap);
                }
            }
            Pick::Downloaded => {
                if controls::view_state(
                    ui,
                    ViewState::Empty,
                    "Nothing downloaded",
                    "Packages from Live or an import, and maps opened from outside the disc folder, show here.",
                    Some(("Open Packages", "games-open-packages")),
                ) {
                    let _ = app.open_page("packages");
                }
            }
            _ => {
                controls::view_state(ui, ViewState::Empty, "Nothing converted yet", "Install a Halo 1 source and its maps are listed here.", None);
            }
        }
        return;
    }
    card_grid(ui, app, st, cards, gpu, pictures, actions);
}

/// The files no source matched, each with **Reveal**.
fn unread(ui: &Ui, app: &mut App, model: &Model) {
    let reveal = theme::control_h();
    for (n, u) in model.unknown.iter().enumerate() {
        let (left, right) = (ui.cursor_pos()[0], ui.cursor_pos()[0] + ui.content_region_avail()[0]);
        let name = u.path.file_name().unwrap_or_default().to_string_lossy();
        ui.align_text_to_frame_padding();
        let line = controls::fit_text(ui, &format!("{} {name} \u{b7} {}", icon::FILE, u.reason), (right - left - reveal - theme::EDGE).max(48.0));
        ui.text(&line);
        ui.same_line_with_pos(right - reveal);
        let tip = controls::tooltip(&format!("Reveal {name} in Finder"));
        if theme::icon_button(ui, icon::FOLDER_OPEN, &format!("games-reveal-{n}"), &tip, false) {
            app.reveal_path(&u.path.display().to_string());
        }
    }
}

/// A search: the path typed when it is one that exists, then every match
/// under the name of the row it is in.
#[allow(clippy::too_many_arguments)]
fn search_results(ui: &Ui, app: &mut App, st: &mut GamesUi, filter: &str, cards: &[Group<'_>], gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    let typed = st.query.trim().to_owned();
    let path = PathBuf::from(&typed);
    let exists = typed.contains(std::path::MAIN_SEPARATOR) && path.exists();
    if exists {
        let name = controls::fit_text(ui, &typed, (ui.content_region_avail()[0] - 80.0).max(64.0));
        if controls::action(ui, &format!("Open {name}"), "games-open-path") {
            actions.push(Action::OpenSource(path));
            st.query.clear();
        }
        theme::gap_after_item(ui, theme::GAP);
    }
    if cards.is_empty() {
        if !exists
            && controls::view_state(ui, ViewState::NoMatches, "No maps match", &format!("Nothing has every word of \u{201c}{filter}\u{201d}."), Some(("Clear search", "games-clear-search")))
        {
            st.query.clear();
        }
        return;
    }
    card_grid(ui, app, st, cards, gpu, pictures, actions);
}

// ---- Cards ---------------------------------------------------------------

/// What a package card says it is.
fn badge_of(item: &Item) -> &'static str {
    if matches!(item.pic, Pic::Level(..)) {
        return "";
    }
    match item.kind {
        "Content package" => "Package",
        "Game type script" => "Game type",
        _ => "Map",
    }
}

/// The file of the source a card's level is in, when it is on a disc folder.
fn source_of(item: &Item) -> Option<&Path> {
    match &item.pic {
        Pic::Level(path, _) => Some(path),
        _ => None,
    }
}

fn card_look(item: &Item, picture: Option<(dear_imgui_rs::TextureId, [u32; 2])>) -> CardLook<'_> {
    let mode = match item.mode {
        "Campaign" => level_sources::Mode::Campaign,
        "Multiplayer" => level_sources::Mode::Multiplayer,
        _ => level_sources::Mode::Shared,
    };
    let level = matches!(item.pic, Pic::Level(..));
    CardLook {
        picture,
        poster: welcome::poster_of(item.game.map_or("", Game::key), mode),
        poster_title: (!level).then_some(item.title.as_str()),
        glyph: if level { icon::MAP } else { icon::PACKAGE },
        title: &item.title,
        line: &item.detail,
        badge: badge_of(item),
    }
}

/// The groups of cards, a heading and a wrapping grid each, the keys' card
/// ringed. A click or Enter on one pushes its actions.
fn card_grid(ui: &Ui, app: &mut App, st: &mut GamesUi, groups: &[Group<'_>], gpu: &mut Gpu<'_>, pictures: &mut MapListUi, actions: &mut Vec<Action>) {
    let w = ui.content_region_avail()[0].max(1.0);
    let step = welcome::CARD_GAP;
    let cols = welcome::columns(w, welcome::CARD_MIN_W, step, welcome::CARD_MAX_COLUMNS);
    st.cols = cols;
    let cw = welcome::column_w(w, cols, step);
    let ch = welcome::card_h(ui, cw);
    let mut flat = 0;
    let mut go = None;
    for (index, group) in groups.iter().enumerate() {
        if index > 0 {
            theme::gap_after_item(ui, theme::GAP);
        }
        if !group.heading.is_empty() {
            welcome::heading(ui, &format!("{} \u{b7} {}", group.heading, group.items.len()), None);
        }
        let [x, y] = ui.cursor_screen_pos();
        for (i, item) in group.items.iter().enumerate() {
            let (col, row) = ((i % cols) as f32, (i / cols) as f32);
            ui.set_cursor_screen_pos([x + col * (cw + step), y + row * (ch + step)]);
            let picture = library::picture(app, &item.pic)
                .and_then(|pic| pictures.picture(gpu, &format!("library-{}", item.id), &pic).map(|t| (t, [pic.width, pic.height])));
            let look = card_look(item, picture);
            let label = format!("{}###{}", item.title, item.widget);
            let clicked = {
                let _off = theme::off(ui, item.off);
                welcome::level_card(ui, &label, cw, &look)
            };
            let here = st.by_keys && st.zone == Zone::Cards && flat == st.card && !sidebar_has_keys(app);
            if here {
                theme::card_key_ring(ui);
                if st.reveal {
                    ui.set_scroll_here_y(0.5);
                }
            }
            if item.off.is_none() && ui.is_item_hovered() {
                let line = [item.title.as_str(), item.detail.as_str(), item.mode].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" \u{b7} ");
                controls::tooltip_data(ui, &[line]);
            }
            if let Some(_menu) = controls::context_menu(ui, &format!("games-card-{}", item.id)) {
                if theme::MenuEntry::new("Open").icon(icon::FOLDER_OPEN).why(item.off).show(ui) {
                    go = Some(*item);
                }
                if let Some(path) = source_of(item) {
                    if theme::MenuEntry::new("Reveal source").icon(icon::FOLDER).show(ui) {
                        app.reveal_path(&path.display().to_string());
                    }
                    if theme::MenuEntry::new("Copy path").icon(icon::COPY).show(ui) {
                        super::interact::set_system_text(ui, &path.display().to_string());
                    }
                }
            }
            if item.off.is_none() && (clicked || (here && std::mem::take(&mut st.open_card))) {
                go = Some(*item);
            }
            flat += 1;
        }
        let rows = group.items.len().div_ceil(cols) as f32;
        ui.set_cursor_screen_pos([x, y]);
        ui.dummy([w, rows * (ch + step) - step]);
    }
    st.open_card = false;
    if let Some(item) = go {
        open(app, item, actions);
    }
}

/// Open `item`: its actions, then where it goes. A level comes up as World
/// and leaves this page in the strip behind it.
fn open(app: &mut App, item: &Item, actions: &mut Vec<Action>) {
    actions.extend(item.actions.iter().cloned());
    match item.go {
        Go::Editor => {}
        Go::GameTypes => actions.push(Action::GameSetup(crate::app::game_setup::SetupAction::Hub(true))),
        Go::Packages => {
            let _ = app.open_page("packages");
        }
    }
}

// ---- Keys ----------------------------------------------------------------

/// Where card `at` is: its group, the group's first card and its place in it.
fn locate(lens: &[usize], at: usize) -> (usize, usize, usize) {
    let mut start = 0;
    for (g, len) in lens.iter().enumerate() {
        if at < start + len {
            return (g, start, at - start);
        }
        start += len;
    }
    let g = lens.len().saturating_sub(1);
    (g, start - lens.last().copied().unwrap_or(0), lens.last().copied().unwrap_or(1).saturating_sub(1))
}

/// The card a key moves to from `at`: Left and Right to the neighbour,
/// Up and Down to the same column of the row above or below, across
/// headings.
fn step_card(lens: &[usize], cols: usize, at: usize, key: Key) -> usize {
    let total: usize = lens.iter().sum();
    if total == 0 {
        return 0;
    }
    let cols = cols.max(1);
    let at = at.min(total - 1);
    let (g, start, o) = locate(lens, at);
    let (col, row) = (o % cols, o / cols);
    match key {
        Key::LeftArrow => at.saturating_sub(1),
        Key::RightArrow => (at + 1).min(total - 1),
        Key::UpArrow if row > 0 => at - cols,
        Key::UpArrow if g > 0 => {
            let (prev, prev_start) = (lens[g - 1], start - lens[g - 1]);
            prev_start + (((prev - 1) / cols) * cols + col).min(prev - 1)
        }
        Key::DownArrow if (row + 1) * cols < lens[g] => (start + (row + 1) * cols + col).min(start + lens[g] - 1),
        Key::DownArrow if g + 1 < lens.len() => start + lens[g] + col.min(lens[g + 1] - 1),
        _ => at,
    }
}

/// The text typed this frame, without control characters.
fn typed(ui: &Ui) -> String {
    ui.with_bound_context(|| {
        // SAFETY: copies the bound context's queue before any other call.
        let queue = unsafe { &(*dear_imgui_rs::sys::igGetIO_Nil()).InputQueueCharacters };
        if queue.Size == 0 {
            return String::new();
        }
        let chars = unsafe { std::slice::from_raw_parts(queue.Data, queue.Size as usize) };
        chars.iter().filter_map(|&n| char::from_u32(n)).filter(|c| !c.is_control()).collect()
    })
}

fn sidebar_has_keys(app: &App) -> bool {
    let library = &app.frame.library;
    library.showing() && (library.inside || library.focus)
}

/// The keys of the page, on the rows and cards of the last frame.
#[allow(clippy::too_many_arguments)]
fn keys(ui: &Ui, app: &App, st: &mut GamesUi, list: &[Entry], cur: &Pick, lens: &[usize], has_button: bool, model: &Model) {
    let io = ui.io();
    if sidebar_has_keys(app) || app.pairing.input.captured() || ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP) {
        return;
    }
    if io.key_ctrl() || io.key_super() || io.key_alt() {
        return;
    }
    let once = |key: Key| ui.is_key_pressed_with_repeat(key, false);
    let again = |key: Key| ui.is_key_pressed(key);
    // A key of the page places the cursor, so it wears the ring.
    if [Key::DownArrow, Key::UpArrow, Key::LeftArrow, Key::RightArrow, Key::Enter, Key::Tab, Key::Escape].into_iter().any(|k| again(k)) {
        st.by_keys = true;
    }
    if st.zone == Zone::Search {
        // The input handles Escape. Clearing the active ID here would
        // write the old edit buffer back over the cleared query in head().
        if again(Key::DownArrow) {
            theme::leave_text();
            st.zone = if !lens.is_empty() && !st.query.trim().is_empty() { Zone::Cards } else { Zone::List };
            st.card = 0;
            return;
        }
        if !once(Key::Tab) {
            return;
        }
        theme::leave_text();
    } else if io.want_text_input() || st.focus_search {
        return;
    }
    let cards = lens.iter().sum::<usize>() > 0;
    let button = has_button && matches!(cur, Pick::Source(_));
    let install = button && matches!(cur, Pick::Source(id) if model.src(id).is_some_and(Src::check_failed));
    if st.zone == Zone::Install && !install {
        st.zone = Zone::List;
    }
    let at = list.iter().position(|e| e.pick == *cur);
    // Escape: the search, else back out of the cards.
    if once(Key::Escape) {
        if !st.query.is_empty() {
            st.query.clear();
        } else if matches!(st.zone, Zone::Cards | Zone::Button | Zone::Install) {
            st.zone = Zone::List;
        }
        return;
    }
    if once(Key::Tab) {
        let ring: Vec<Zone> = [Zone::Search, Zone::List]
            .into_iter()
            .chain(button.then_some(Zone::Button))
            .chain(install.then_some(Zone::Install))
            .chain(cards.then_some(Zone::Cards))
            .collect();
        let here = ring.iter().position(|z| *z == st.zone).unwrap_or(1);
        let next = if io.key_shift() { (here + ring.len() - 1) % ring.len() } else { (here + 1) % ring.len() };
        st.zone = ring[next];
        st.focus_search |= st.zone == Zone::Search;
        st.card = st.card.min(lens.iter().sum::<usize>().saturating_sub(1));
        return;
    }
    match st.zone {
        Zone::Search => {}
        Zone::List => {
            let step = |to: Option<usize>, st: &mut GamesUi| {
                if let Some(e) = to.and_then(|i| list.get(i)) {
                    st.pick = Some(e.pick.clone());
                    st.card = 0;
                    st.reveal = true;
                }
            };
            if again(Key::DownArrow) {
                step(Some(at.map_or(0, |i| (i + 1).min(list.len().saturating_sub(1)))), st);
            } else if again(Key::UpArrow) {
                step(at.map(|i| i.saturating_sub(1)), st);
            } else if once(Key::RightArrow) || once(Key::Enter) {
                if cards {
                    st.zone = Zone::Cards;
                    st.card = 0;
                    st.reveal = true;
                } else if button {
                    st.zone = Zone::Button;
                }
            } else {
                let letters = typed(ui);
                if !letters.is_empty() {
                    let names: Vec<&str> = list.iter().map(|e| e.name.as_str()).collect();
                    if let Some(i) = ahead(st, ui.time(), &letters, &names) {
                        st.by_keys = true;
                        step(Some(i), st);
                    }
                }
            }
        }
        Zone::Button | Zone::Install => {
            if once(Key::Enter) {
                st.press = true;
            } else if again(Key::DownArrow) && cards {
                st.zone = Zone::Cards;
                st.card = 0;
                st.reveal = true;
            } else if again(Key::UpArrow) || once(Key::LeftArrow) {
                st.zone = Zone::List;
            }
        }
        Zone::Cards => {
            if !cards {
                st.zone = Zone::List;
                return;
            }
            let cols = st.cols.max(1);
            let (_, _, o) = locate(lens, st.card);
            let moved = [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow].into_iter().find(|k| again(*k));
            match moved {
                Some(Key::LeftArrow) if o % cols == 0 => st.zone = Zone::List,
                Some(key) => {
                    st.card = step_card(lens, cols, st.card, key);
                    st.reveal = true;
                }
                None if once(Key::Enter) => st.open_card = true,
                None => {
                    let letters = typed(ui);
                    if !letters.is_empty() {
                        let names: Vec<&str> = card_names(model, list, cur, &st.query).collect();
                        if let Some(i) = ahead(st, ui.time(), &letters, &names) {
                            st.by_keys = true;
                            st.card = i;
                            st.reveal = true;
                        }
                    }
                }
            }
        }
    }
}

/// The titles of the cards shown, in the order the keys count them.
fn card_names<'a>(model: &'a Model, list: &[Entry], cur: &Pick, query: &str) -> impl Iterator<Item = &'a str> {
    let filter = query.trim().to_lowercase();
    groups(model, list, cur, &filter).into_iter().flat_map(|g| g.items).map(|i| i.title.as_str()).collect::<Vec<_>>().into_iter()
}

/// The first of `names` that starts with what has been typed in the last
/// second.
fn ahead(st: &mut GamesUi, now: f64, letters: &str, names: &[&str]) -> Option<usize> {
    if now - st.ahead.1 > AHEAD_HOLD {
        st.ahead.0.clear();
    }
    st.ahead = (format!("{}{}", st.ahead.0, letters.to_lowercase()), now);
    names.iter().position(|n| n.to_lowercase().starts_with(&st.ahead.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_without_a_picture_keeps_its_caption_and_file_name_off_the_poster() {
        let source = Source {
            kind: Kind::Halo1Ce,
            path: "h1pc".into(),
            maps: vec!["timberland".into()],
            bytes: 42,
            mtime: 1,
        };
        let items = library::source_items(&App::new(), &source, 0);
        let look = card_look(&items[0], None);
        assert!(look.poster_title.is_none());
        assert_eq!((look.title, look.line), ("timberland", "timberland.map"));
    }

    /// Down and Up keep the column across the rows of a group and across
    /// headings; Left and Right step by one.
    #[test]
    fn cards_move_by_column_across_groups() {
        // Two groups: 6 cards and 3, four to a row.
        let lens = [6, 3];
        assert_eq!(step_card(&lens, 4, 1, Key::DownArrow), 5);
        assert_eq!(step_card(&lens, 4, 2, Key::DownArrow), 5, "the partial row's last card");
        assert_eq!(step_card(&lens, 4, 5, Key::DownArrow), 6 + 1, "the next group's first row");
        assert_eq!(step_card(&lens, 4, 7, Key::UpArrow), 5, "the last row of the group above, clamped");
        assert_eq!(step_card(&lens, 4, 0, Key::UpArrow), 0);
        assert_eq!(step_card(&lens, 4, 8, Key::RightArrow), 8);
        assert_eq!(step_card(&lens, 4, 3, Key::LeftArrow), 2);
        assert_eq!(locate(&lens, 7), (1, 6, 1));
    }
}
