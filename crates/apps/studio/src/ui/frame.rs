//! The one frame (docs/apps/studio/frame.md): the global bar and the chain
//! row (`bar`), then the workspace and the Drawer. The workspace is three
//! fixed regions (`docking`): the page, the side panel at its left or right
//! (hidden when asked), and the drawer.
//!
//! ```text
//! +----------------------------------------------------------+
//! | global bar: Studio, packages, writes to, the game        |
//! | chain: Here > link > link                                |
//! +---------------------------+-+----------------------------+
//! | HERE                      |||  BENCH: header, strip,     |
//! | Scenario viewport, or the||| editor and its tools       |
//! | Library when no level     |||                            |
//! +---------------------------+-+----------------------------+
//! | drawer body (when a tab is open)                         |
//! | Console | Problems | Jobs                           note |
//! +----------------------------------------------------------+
//! ```
use std::cell::Cell;

use dear_imgui_rs::{
    Condition, Key, MouseButton, StyleColor, StyleVar, TableColumnFlags, Ui, Window,
    WindowFlags,
};

use super::{Studio, controls, map_is_visible};
use crate::app::frame::{self, Drawer, NodeType};
use crate::app::graph::Address;
use crate::app::shell::{Body, LinkPage, Page};
use crate::app::{Action, App, Doc, Surface};
use crate::theme;
use crate::viewport::Gpu;

/// A pinned part of the frame: no title, no move, no resize, no dock.
pub(crate) const PANE: WindowFlags = WindowFlags::NO_TITLE_BAR
    .union(WindowFlags::NO_MOVE)
    .union(WindowFlags::NO_RESIZE)
    .union(WindowFlags::NO_COLLAPSE)
    .union(WindowFlags::NO_DOCKING)
    .union(WindowFlags::NO_SAVED_SETTINGS)
    .union(WindowFlags::NO_BRING_TO_FRONT_ON_FOCUS);

pub(crate) mod brush_lens;
pub(crate) mod docking;
mod footer;
mod sidebar;
mod level_panel;
pub(crate) mod plan_lens;
pub(crate) mod stage_lens;
mod tag_actions;
mod tag_header;
mod tag_tabs;
pub(crate) use tag_header::{delivery, foreign_game, issue_of, scope_json};
pub(crate) use tag_tabs::{live_mark, tabs_json};

/// The gap between two parts: the hairline the frame's rule fill shows
/// between panes (docs/apps/studio/frame.md).
const PANE_GAP: f32 = theme::PANE_GAP;
/// The pitch of a head row, points.
const HEAD_ROW: f32 = theme::STRIP_H;
/// The divider's hit width, centred on the gap.
const DIVIDER_W: f32 = 7.0;

/// A rectangle of the window, in screen points.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Rect {
    pub pos: [f32; 2],
    pub size: [f32; 2],
}

impl Rect {
    pub(crate) fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { pos: [x, y], size: [w.max(1.0), h.max(1.0)] }
    }

    /// `w` points on the left, the rest after a gap on the right.
    fn split_x(self, w: f32) -> (Rect, Rect) {
        let w = w.clamp(1.0, (self.size[0] - PANE_GAP - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], w, self.size[1]),
            Rect::new(self.pos[0] + w + PANE_GAP, self.pos[1], self.size[0] - w - PANE_GAP, self.size[1]),
        )
    }

    /// `h` points on top, the rest directly below with no gap.
    pub(crate) fn cut_top(self, h: f32) -> (Rect, Rect) {
        let h = h.clamp(1.0, (self.size[1] - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], self.size[0], h),
            Rect::new(self.pos[0], self.pos[1] + h, self.size[0], self.size[1] - h),
        )
    }

    /// `w` points at the left, the rest beside them with no gap.
    pub(crate) fn cut_left(self, w: f32) -> (Rect, Rect) {
        let w = w.clamp(1.0, (self.size[0] - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], w, self.size[1]),
            Rect::new(self.pos[0] + w, self.pos[1], self.size[0] - w, self.size[1]),
        )
    }

    /// `h` points on top, the rest after a gap below.
    fn split_y(self, h: f32) -> (Rect, Rect) {
        let h = h.clamp(1.0, (self.size[1] - PANE_GAP - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], self.size[0], h),
            Rect::new(self.pos[0], self.pos[1] + h + PANE_GAP, self.size[0], self.size[1] - h - PANE_GAP),
        )
    }
}

thread_local! {
    static NEXT: Cell<Option<Rect>> = const { Cell::new(None) };
}

/// The rectangle the next [`pane`] is pinned to: set by the frame before it
/// calls an editor module that builds its own window.
pub(crate) fn next(r: Rect) {
    NEXT.with(|n| n.set(Some(r)));
}

/// A window pinned to the rectangle [`next`] set, with `extra` flags.
pub(crate) fn pane<'ui>(w: Window<'ui>, extra: WindowFlags) -> Window<'ui> {
    // A pane scrolls sideways only when it asks to: a row wider than it
    // (a selectable that fills the line, then another beside it) would
    // otherwise pull it left under its neighbour.
    let w = if extra.contains(WindowFlags::HORIZONTAL_SCROLLBAR) { w } else { w.scroll([0.0, -1.0]) };
    let w = w.flags(PANE | extra);
    match NEXT.with(|n| n.take()) {
        Some(r) => w.position(r.pos, Condition::Always).size(r.size, Condition::Always),
        None => w,
    }
}

/// [`pane`] at `r`.
pub(crate) fn pinned<'ui>(w: Window<'ui>, r: Rect, extra: WindowFlags) -> Window<'ui> {
    next(r);
    pane(w, extra)
}

/// Lists and inspectors flanking a work area. Keep the centre on the
/// canvas and give keyboard focus to the same window as before.
pub(crate) fn side_panel(ui: &Ui, window: Window<'_>, body: impl FnOnce()) {
    window.build(|| {
        let _face = theme::panel_face(ui);
        body();
    });
}

/// The parts' rectangles this frame.
struct Regions {
    /// Everything above the drawer's row: the dock's area.
    above: Rect,
    /// What is above the open drawer: a page that has no dock fills it.
    main: Rect,
    drawer_row: Rect,
    drawer: Option<Rect>,
    /// The drawer's top edge: dragged to resize it.
    drawer_edge: Option<Rect>,
}

fn regions(ui: &Ui, app: &App, top: f32) -> Regions {
    let vp = ui.main_viewport();
    let (pos, size) = (vp.work_pos(), vp.work_size());
    let all = Rect::new(pos[0], pos[1] + top, size[0], size[1] - top);
    let row_h = theme::DRAWER_ROW;
    let (above, drawer_row) = all.split_y(all.size[1] - row_h - PANE_GAP);
    let (main, drawer) = match active_drawer(app) {
        Some(_) => {
            let h = drawer_height(app, above.size[1]);
            let (m, d) = above.split_y(above.size[1] - h);
            (m, Some(d))
        }
        None => (above, None),
    };
    let drawer_edge = drawer.map(|d| Rect::new(d.pos[0], d.pos[1] - PANE_GAP * 0.5 - DIVIDER_W * 0.5, d.size[0], DIVIDER_W));
    Regions { above, main, drawer_row, drawer, drawer_edge }
}

/// The share of `area`'s width the viewport or the tag tree takes when its
/// side panel follows the window (`app::dock::Dock::side_width` unset): the
/// share the Bench in front asks for in a level (`app::bench_share`), and
/// what the tool column leaves when the tools are in front.
fn main_share(app: &App, width: f32) -> f32 {
    use crate::app::bench_share;
    // The dock applies the share after reserving the library and both gaps.
    // Keep the tool's automatic point width relative to the window. An
    // explicit split divides only the space the two panes actually share.
    let window = width - PANE_GAP;
    let total = (window - sidebar::width(app) - PANE_GAP).max(1.0);
    let here = if level_panel::tools_front(app) {
        let basis = if app.bench_share.get(bench_share::class(app)).is_some() { total } else { window };
        total - level_panel::width(app, basis)
    } else {
        let (here, _) = bench_share::widths(total, bench_share::split(app).percent());
        if here == 0.0 { bench_share::HERE_MIN.min(total * 0.5) } else { here }
    };
    (here / total).clamp(0.05, 0.95)
}

/// The drawer's smallest height and the room it leaves above it.
const DRAWER_MIN: f32 = 80.0;
const DRAWER_ROOM: f32 = 160.0;

/// The open drawer's height in a space `above` points tall: the height the
/// user dragged it to, else 36 % of it or what its content asks for, kept between [`DRAWER_MIN`] and
/// what leaves [`DRAWER_ROOM`] above.
fn drawer_height(app: &App, above: f32) -> f32 {
    let max = (above - DRAWER_ROOM).max(DRAWER_MIN);
    app.frame.widths.drawer.unwrap_or_else(|| (above * 0.36).min(content_height(app))).clamp(DRAWER_MIN, max).round()
}

/// The height the open drawer's content asks for when the user has not
/// dragged it: the pending edits drawer is a short table under a heading, the
/// others take the share.
fn content_height(app: &App) -> f32 {
    match active_drawer(app) {
        Some(Drawer::Patches) => 190.0,
        _ => f32::MAX,
    }
}

fn active_drawer(app: &App) -> Option<Drawer> {
    app.frame.drawer
}

/// The one action an empty bench offers.
#[derive(Clone, Copy)]
enum EmptyBench {
    OpenScenario,
    /// Home's Set up tag library page: no tags tree to list.
    SetUpTags,
    /// The open level's tags, which need no library.
    BrowseLevel,
    /// A recent tag, from Pick a tag.
    OpenTag(map::TagId),
}

/// A Tag data or Bytes tab whose tag the open map does not hold: one state
/// in place of the form (`tags_side::lost_tag`), **Close tab** first and
/// **Find by name**, which opens the command bar on the tag's name.
/// Whether it drew. A browsed map, a Halo 1 level and no level at all
/// keep their own views.
fn lost_tag(ui: &Ui, app: &mut App) -> bool {
    use crate::app::tags_side::{LOST_ACTIONS, lost_query};
    let Some(Address::Tag { key, .. }) = app.frame.chain.current().map(|l| l.address.clone()) else {
        return false;
    };
    if app.browsing().is_some() || app.loaded_halo1().is_some() {
        return false;
    }
    let Some(map) = app.loaded_map().map(str::to_owned) else {
        return false;
    };
    if crate::app::tag_api::find_tag(app.shown_tags(), &::workspace::edits::key_text(&key)).is_some() {
        return false;
    }
    let (title, hint) = crate::app::tags_side::lost_tag(&map);
    let height = ui.content_region_avail()[1];
    match theme::empty_state_actions(ui, theme::icon::FILE, &title, &hint, &LOST_ACTIONS, Some(height)) {
        Some(0) => {
            if let Some(c) = app.frame.chain.cursor {
                let _ = app.frame.chain.close(c);
            }
        }
        Some(_) => {
            let query = serde_json::json!({ "query": lost_query(&key.path), "mode": "open" });
            if let Err(crate::app::dialogs::DialogError::Unknown(e) | crate::app::dialogs::DialogError::Refused(e) | crate::app::dialogs::DialogError::Invalid(e)) =
                app.dialog_set("command-bar", true, &query, true)
            {
                app.error(format!("Find by name: {e}"));
            }
        }
        None => {}
    }
    true
}

/// Recent tags Pick a tag lists at most.
const RECENT_SHOWN: usize = 5;

/// Whether the bench draws an empty state: the Tags tab with no tag open
/// draws its one state there and the list beside stays quiet
/// (`ui::library::draw`).
pub(super) fn bench_is_empty(app: &App) -> bool {
    bench_of(app) == Bench::Empty
}

/// The Tags tab's state with no tag open, centred: title, hint and its
/// actions, the primary first; Pick a tag lists the recent tags under it.
/// What was pressed.
fn tags_empty(ui: &Ui, app: &App, state: &crate::app::tags_side::TagsEmpty) -> Option<EmptyBench> {
    use crate::app::tags_side::{EmptyAction, TagsEmpty};
    let glyph = theme::type_glyph::tags_home().0;
    let title = state.title();
    if *state == TagsEmpty::PickTag {
        let recent: Vec<map::TagId> = app.saved_tags(true).into_iter().take(RECENT_SHOWN).collect();
        if recent.is_empty() {
            theme::empty_state(ui, glyph, &title, &state.hint(false));
            return None;
        }
        // The title and the rows as one block, a third of the way down.
        let [x0, y0] = ui.cursor_pos();
        ui.set_cursor_pos([x0, y0 + (ui.content_region_avail()[1] * 0.3).max(0.0)]);
        theme::empty_inline(ui, glyph, &title, &state.hint(true), None);
        let doc = app.shown_tags();
        let room = ui.content_region_avail()[0];
        let w = room.min(280.0);
        let x = ui.cursor_pos()[0] + ((room - w) * 0.5).max(0.0);
        let mut picked = None;
        for id in recent {
            ui.set_cursor_pos([x, ui.cursor_pos()[1]]);
            let text = crate::fields::row::reference_text(doc, id.0);
            if ui.selectable_config(format!("{text}###tags-recent-{}", id.0)).size([w, 0.0]).build() {
                picked = Some(id);
            }
        }
        return picked.map(EmptyBench::OpenTag);
    }
    let acts = state.actions();
    let labels: Vec<&str> = acts.iter().map(|(l, _)| l.as_str()).collect();
    let hint = state.hint(false);
    if labels.is_empty() {
        theme::empty_state(ui, glyph, &title, &hint);
        return None;
    }
    let height = ui.content_region_avail()[1];
    theme::empty_state_actions(ui, glyph, &title, &hint, &labels, Some(height)).map(|i| match acts[i].1 {
        EmptyAction::SetUpLibrary => EmptyBench::SetUpTags,
        EmptyAction::BrowseLevel => EmptyBench::BrowseLevel,
    })
}

/// No map canvas to show: no level is open.
fn repository(app: &App) -> bool {
    app.on_repository()
}

/// The tag library sidebar shown on everything, its search focused
/// ([`App::show_library`]).
pub(super) fn show_repository(app: &mut App) {
    app.show_library(Some(frame::LibraryScope::Everything));
}

/// The Map home: back to the open level, on the tool it was left on. The
/// scenario's own tag editor (its Tag data) gives way to the level.
pub(super) fn show_map(app: &mut App) {
    let tab = app.level_tab().unwrap_or_default();
    if !app.choose_level_tab(tab) {
        app.leave_home();
        // A link page over the map gives way to it.
        if matches!(app.front_page(), Page::Link(_)) {
            app.frame.chain.restore(app.scenario_link());
        }
    }
}

/// The tag library sidebar shown on the open level's tags (Modes > Scenario
/// tags), its search focused.
pub(super) fn show_map_tags(app: &mut App) {
    app.show_library(Some(frame::LibraryScope::Scenario));
}

/// **Open in Tags**: the Tags home at `a`, the global view of the same tag.
pub(super) fn open_in_tags(app: &mut App, library: &mut super::library::LibraryUi, a: &Address) {
    library.select(a);
    show_repository(app);
    app.frame.chain.open(frame::Link {
        address: a.clone(),
        lens: "primary".into(),
        selection: None,
        scope: frame::Scope::Everywhere,
    });
}

/// The type a bench shows, for its header and lenses.
#[derive(Clone, Debug, PartialEq)]
enum Bench {
    /// The chain's link in front.
    Link(frame::Link),
    /// A document with no address yet (a variant, a playlist, a screen, a
    /// voice, the bitmaps, a package): its editor, unchanged inside.
    Tool,
    /// At Here on a level: the level's own lenses.
    Level,
    /// At Here on the Repository.
    Empty,
}

fn tag_form(link: &frame::Link) -> bool {
    matches!(&link.address, Address::Tag { key, .. } if key.group.0 != *b"scnr")
        && (link.lens == "data" || (link.lens == "primary" && NodeType::of(&link.address) == NodeType::TAG))
}

/// A tag heads with one head in every lens: the name and where it lives
/// with the asks at the right, then the lens tabs. A level's scenario is a
/// tag like any other in its tag lenses (Tag data, Bytes, Live, Changes); its
/// `primary` lens is the level, the Map home.
fn tag_head(link: &frame::Link) -> bool {
    match &link.address {
        Address::Tag { key, .. } => key.group.0 != *b"scnr" || frame::TAG_TABS.contains(&link.lens.as_str()),
        _ => false,
    }
}

/// A level's tag in front keeps the World beside it, so an edit to the
/// tag shows in the paired game as it is made. Only the head's **World
/// beside** switch turned off (`beside` `Some(false)`) parks the World and
/// the tag tree, so the editor has the width; the game, the camera and the
/// selection are untouched either way.
fn parks_home(editing: bool, beside: Option<bool>) -> bool {
    editing && beside == Some(false)
}

fn home_parked(app: &App) -> bool {
    !repository(app) && parks_home(app.frame.chain.current().is_some_and(tag_head), app.frame.world_beside)
}

/// The level: its scenario's link outside the tag lenses.
fn scenario_head(link: &frame::Link) -> bool {
    matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"scnr") && !tag_head(link)
}

/// A wide sheet has room for tabs. A narrow one uses a single view picker.
/// The width [`inspector_views`] draws its segmented control in.
fn views_width(ui: &Ui, labels: &[&str]) -> f32 {
    let padding = ui.clone_style().frame_padding()[0] * 2.0;
    labels.iter().map(|label| ui.calc_text_size(label)[0] + padding).sum::<f32>() + 2.0 * labels.len() as f32
}

fn inspector_views(ui: &Ui, labels: &[&str], id: &str, on: usize) -> Option<usize> {
    if labels.len() < 2 {
        return None;
    }
    let padding = ui.clone_style().frame_padding()[0] * 2.0;
    let width: f32 = labels.iter().map(|label| ui.calc_text_size(label)[0] + padding).sum();
    if width <= ui.content_region_avail()[0] {
        return controls::segmented(ui, labels, id, on);
    }
    let current = controls::fit_text(ui, labels[on], (ui.content_region_avail()[0] - 34.0).max(0.0));
    let _picker = controls::menu(ui, &current, id, "Inspector view")?;
    labels.iter().enumerate().find_map(|(i, label)| {
        ui.selectable_config(label).selected(i == on).build().then_some(i)
    })
}

fn bench_of(app: &App) -> Bench {
    if app.textures_in_front() {
        return Bench::Tool;
    }
    if let Some(l) = app.frame.chain.current() {
        return Bench::Link(l.clone());
    }
    let tool = app.front_doc().is_some_and(frame::sync::off_chain)
        || matches!(
            app.surface(),
            Surface::Textures | Surface::Playlists | Surface::UiScreens | Surface::Hud | Surface::Package
        ) && app.front_doc() != Some(Doc::Map);
    if tool {
        Bench::Tool
    } else if map_is_visible(app) || app.loaded_halo1().is_some() {
        Bench::Level
    } else {
        Bench::Empty
    }
}

/// Back or Forward through what the Bench showed: along the chain's hops
/// first (a reference followed, a Links row), else through the tags and
/// documents visited in the open map (`App::navigate`).
pub(super) fn can_step(app: &App, forward: bool) -> bool {
    let chain = &app.frame.chain;
    let hop = if forward { chain.can_forward() } else { chain.cursor.is_some_and(|c| c > 0) };
    hop || (!repository(app) && app.session.is_open() && app.browsing().is_none() && app.can_navigate(forward))
}

pub(super) fn step(app: &mut App, forward: bool) {
    let chain = &mut app.frame.chain;
    let hop = if forward { chain.can_forward() } else { chain.cursor.is_some_and(|c| c > 0) };
    if hop {
        let _ = if forward { chain.forward() } else { chain.back(None) };
    } else if can_step(app, forward) {
        use crate::app::NavAction;
        app.dispatch(Action::Navigate(if forward { NavAction::Forward } else { NavAction::Back }));
    }
}

/// Show tab `n` (1 the first) of the tag page in front, as Alt+Cmd+1 to 5
/// do (`frame::tag_tabs`); nothing off a tag page or past its last tab.
pub(crate) fn pick_tag_tab(app: &mut App, n: usize) {
    let Some(link) = app.frame.chain.current() else { return };
    if !matches!(link.address, Address::Tag { .. } | Address::Raw(_)) {
        return;
    }
    let a = link.address.clone();
    let Some((tab, _)) = n.checked_sub(1).and_then(|i| frame::tag_tabs(&a).into_iter().nth(i)) else { return };
    if let Some(lens) = frame::lens_of(&a, tab, None) {
        tag_header::select_lens(app, lens);
    }
}

/// The lenses of a link, as its tabs: a tag's are its kind tab (its
/// `primary` lens, `frame::kind_tab`), then Tag data, Bytes, Live and
/// Changes (`frame::tag_tabs`); a raw resource's Bytes and Changes. A
/// kind tab's other views (`mouth`, `rig`, `vr`) are lenses inside it, not
/// tabs. **Changes** (`tags::changes`) is the account of what differs.
pub(super) fn lenses(a: &Address) -> Vec<(&'static str, &'static str)> {
    let t = NodeType::of(a);
    match a {
        Address::Tag { .. } => {
            let kind = frame::kind_tab_of(a).map(|k| k.id);
            frame::tag_tabs(a).into_iter().map(|(id, label)| (if Some(id) == kind { "primary" } else { id }, label)).collect()
        }
        Address::Other { kind, .. } if kind == "place" => {
            vec![("primary", "Place"), ("live", "Live"), ("changes", "Changes")]
        }
        Address::Other { kind, rest } if kind == "game" && crate::app::inspect::place_of(rest) != crate::app::inspect::Place::Other => {
            vec![("primary", "Face")]
        }
        Address::Other { kind, rest } if kind == "game" && rest == "vr" => vec![("primary", "VR")],
        Address::Other { kind, .. } if kind == "game" => {
            vec![("primary", "Session"), ("passes", "Render"), ("live", "Objects")]
        }
        Address::Other { kind, .. } if kind == "cine" => vec![("primary", "Timeline"), ("live", "Live")],
        Address::Other { kind, .. } if kind == "hud" || kind == "screen" => {
            vec![("primary", t.destination), ("live", "Live"), ("changes", "Changes")]
        }
        _ => vec![("primary", t.destination)],
    }
}

/// Where a node reaches and comes from, each fact once: "not in the tree"
/// and "unknown" say nothing to a user, and a level's own node (`this
/// level`, from `level`) says its origin in its reach.
fn place_facts(reach: &str, origin: &str) -> Vec<String> {
    let mut facts: Vec<String> = Vec::new();
    for (v, none) in [(reach, "not in the tree"), (origin, "unknown")] {
        if v.is_empty() || v == none || facts.iter().any(|f| f == v) {
            continue;
        }
        if v == "level" && reach == "this level" {
            continue;
        }
        facts.push(v.to_owned());
    }
    facts
}

/// A chip pairs a coloured type glyph with a neutral name. Space peeks at its destination.
pub(super) fn chip(ui: &Ui, app: &mut App, a: &Address, id: &str) -> bool {
    let t = NodeType::of(a);
    let clicked = theme::chip(ui, theme::type_glyph::address(a), &frame::short_name(a), id);
    if ui.is_item_hovered() {
        app.frame.hovered = Some(a.clone());
        ui.set_item_tooltip(format!("Opens in {}: Enter or a click; Space peeks", t.destination));
    }
    clicked
}

/// One hop along the chain from the bench in front, through the one
/// resolver ([`App::hop_to`]).
pub(super) fn hop(app: &mut App, a: Address) {
    app.hop_to(a, "primary");
}

/// Open `a` fresh: the chain becomes that one link (a pick in a list, Cmd+K,
/// Go to, a Problems row).
pub(super) fn open(app: &mut App, a: Address) {
    app.leave_home();
    let scope = frame::scope_for(&app.frame.chain, app.loaded_map(), None);
    app.frame.chain.open(frame::Link { address: a, lens: "primary".into(), selection: None, scope });
}

impl Studio {
    /// Here, the divider, the Bench and the Drawer, under the bar's rows.
    pub(super) fn frame_body(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        top: f32,
        actions: &mut Vec<Action>,
    ) {
        app.sync_bench();
        self.library.follow(app);
        app.frame.library.window = ui.main_viewport().work_size()[0];
        if !app.frame.library.narrow() && self.library_beside(app) {
            // Over a page it does not stand beside, the library stays until
            // it is folded. Elsewhere a wide window has it docked or folded.
            app.frame.library.overlay = false;
        } else if app.frame.library.focus && app.frame.library.narrow() {
            // A request before the first frame did not yet know the width.
            app.frame.library.show();
        }
        self.frame_keys(ui, app);
        app.sync_pages();
        if app.frame.library.overlay && !app.frame.library.narrow() && self.library_beside(app) {
            // The page changed under it to one the library stands beside.
            app.frame.library.overlay = false;
        }
        // The page in front and the body it draws: the one description the
        // strip lights and `shell.tabs` answers (docs/apps/studio/frame.md,
        // "Pages and focus"). The body is drawn from it, never picked here.
        let page = app.front_page();
        let shown = app.page_body(page);
        let r = regions(ui, app, top);
        // A page with a screen of its own (`ui::screens`) has its own panes
        // round it: not the dock, nor the tag library.
        let docked = shown == Body::Dock && !self.shell.has(app, page);
        let _rounding = ui.push_style_var(StyleVar::WindowRounding(theme::PANE_R));
        // The panes sit PANE_GAP apart over one RULE rectangle, so every
        // gap between two of them is one hairline.
        let vp = ui.main_viewport();
        let (origin, extent) = (vp.work_pos(), vp.work_size());
        ui.get_background_draw_list()
            .add_rect(
                [origin[0], origin[1] + top],
                [origin[0] + extent[0], origin[1] + extent[1]],
                theme::LINE_STRONG,
            )
            .filled(true)
            .build();
        // The tag library stands beside the document's pages and the tag
        // tools, docked or folded to its strip (`App::library_beside`). Any
        // other page takes the whole width, and Cmd+L opens the library over
        // its left edge.
        let beside = self.library_beside(app);
        let places = sidebar::places(app, r.main, beside);
        // A page with no dock takes the sidebar's width off its left edge.
        let body_main = if docked || !beside { r.main } else { places.page };
        if !docked {
            app.frame.dock_seen.clear();
            if let (Some(drawer), Some(rect)) = (active_drawer(app), r.drawer) {
                use crate::app::dock::{Area, Panel};
                app.frame.dock_seen.push((Panel::of_drawer(drawer), Area::new(rect.pos[0], rect.pos[1], rect.size[0], rect.size[1])));
            }
            if beside {
                self.sidebar(ui, app, places.sidebar, actions);
                self.sidebar_divider(ui, app, places.sidebar, app.frame.panel.locked);
            }
        }
        // The match is the pages that have no screen yet.
        let screen = self.screen(ui, app, gpu, page, body_main, actions);
        match shown {
            _ if screen => {}
            Body::Page(LinkPage::Home) => self.get_started(ui, app, gpu, body_main, actions),
            Body::Scripts => {
                self.sidebar_tags.release(app);
                if app.pairing.input.captured() && !app.game_window.popped() {
                    app.pairing.input.request_release();
                }
                let _dense = theme::density(ui, theme::Density::Compact);
                self.scripts_bench(ui, app, body_main, actions);
            }
            Body::Cinematics => {
                self.sidebar_tags.release(app);
                self.cinematics_document(ui, app, gpu, body_main, actions);
            }
            Body::Bench => self.bench(ui, app, gpu, body_main, actions),
            Body::Page(page) if page.is_tool() => self.tool_page(ui, app, page, gpu, body_main, actions),
            Body::Page(page) => self.page(ui, app, gpu, page, body_main),
            Body::Dock => {
                let _t = crate::perf::span("ui.dock");
                self.dock_body(ui, app, gpu, r.above, actions);
            }
        }
        app.frame.body_drawn = Some(shown.id());
        self.sidebar_overlay(ui, app, &places, actions);
        // Where the library was drawn, for View > Panels and the agent API:
        // over the page when it is open there, else its strip or body beside
        // the page, and nowhere on a page it was not asked on.
        let drawn = if !docked || places.overlay.is_some() { places.overlay.or_else(|| beside.then_some(places.sidebar)) } else { None };
        if let Some(rect) = drawn {
            use crate::app::dock::{Area, Panel};
            app.frame.dock_seen.retain(|(panel, _)| *panel != Panel::Library);
            app.frame.dock_seen.push((Panel::Library, Area::new(rect.pos[0], rect.pos[1], rect.size[0], rect.size[1])));
        }
        app.check_body(page, shown);
        {
            let _t = crate::perf::span("ui.drawer");
            // The dock draws the drawer's panels itself; a page that has no
            // dock keeps the drawer under it.
            let (body, edge) = if docked { (None, None) } else { (r.drawer, r.drawer_edge) };
            self.drawer(ui, app, gpu, r.drawer_row, body, actions);
            if let (Some(edge), Some(drawer)) = (edge, body) {
                self.drawer_edge(ui, app, edge, drawer.pos[1] + drawer.size[1]);
            }
        }
    }

    /// Whether the tag library stands beside the page in front: a page with
    /// a screen has panes of its own there.
    fn library_beside(&self, app: &App) -> bool {
        app.library_beside() && !self.shell.has(app, app.front_page())
    }

    /// Home, the page the window opens on and falls back to
    /// (docs/apps/studio/home.md): a link page of the strip whose body is
    /// `first_start`. What it opens leaves it in the strip behind the page
    /// that came.
    fn get_started(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let _t = crate::perf::span("ui.first_start");
        let can_resume = app.front_doc().is_some() || app.loaded_map().is_some();
        let window = pinned(ui.window("##first-start"), r, WindowFlags::empty());
        let exit = window.build(|| {
            super::workspace::first_start(
                ui, app, &mut self.workspace, &self.fonts, self.dialogs, actions, can_resume,
                &mut self.map_list, gpu,
            )
        }).flatten();
        use super::workspace::HomeExit;
        match exit {
            Some(HomeExit::NewScenario) => {
                use crate::app::commands::menu_bar::WindowItem;
                self.run_window_item(WindowItem::NewMap, app, actions);
            }
            Some(HomeExit::Repository) => {
                self.workspace.home();
                show_repository(app);
            }
            Some(HomeExit::Packages) => {
                self.workspace.home();
                let name = app.write_target_name();
                app.frame.chain.restore(None);
                hop(app, Address::Other { kind: "pkg".into(), rest: name });
            }
            Some(HomeExit::GameTypes) => {
                self.workspace.home();
                actions.push(Action::GameSetup(crate::app::game_setup::SetupAction::Hub(true)));
            }
            Some(HomeExit::Editor) => {
                app.leave_home();
                self.workspace.home();
            }
            None => {}
        }
    }

    /// A link page that draws its own page over the whole width, whatever
    /// the dock holds or hides: the Engine pages, Devices, Imports and Pose
    /// (docs/apps/studio/frame.md, "Pages and focus"). Each opens with
    /// nothing to show (no game paired, no character) and says what to do.
    fn page(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, page: LinkPage, r: Rect) {
        let _t = crate::perf::span("ui.page");
        let title = format!("{}###page-body-{}", page.title(), page.key());
        // Games has two inset panes below its head. They own the page edges.
        let _flush = (page == LinkPage::Games).then(|| ui.push_style_var(StyleVar::WindowPadding([0.0; 2])));
        let window = pinned(ui.window(&title), r, WindowFlags::empty());
        let (workspace, fonts, dialogs, pose, map_list) = (&mut self.workspace, &self.fonts, self.dialogs, &mut self.pose, &mut self.map_list);
        window.build(|| match page {
            // The Engine pages' head is the page's name alone; what the
            // game reads is their body's.
            LinkPage::Session | LinkPage::Rendering | LinkPage::Objects => {
                controls::page_head(ui, theme::type_glyph::address(&page.address("")), page.title(), "", 0.0).end();
                match page {
                    LinkPage::Session => super::engine_session::draw(ui, app),
                    LinkPage::Rendering => super::engine_rendering::draw(ui, app),
                    _ => super::engine_objects::draw(ui, app),
                }
            }
            LinkPage::Devices => super::workspace::devices_page(ui, app, workspace, fonts, dialogs),
            LinkPage::Imports => super::imports_page::draw(ui, app, Some(super::imports_page::Preview { gpu, pictures: map_list }), dialogs),
            LinkPage::Games => {
                let _usual = theme::popup_padding(ui);
                super::games_page::draw(ui, app, &mut workspace.games, dialogs, gpu, map_list);
            }
            LinkPage::Pose => super::pose::draw(ui, app, gpu, map_list, pose),
            LinkPage::Extract => super::extract_page::draw(ui, app, dialogs),
            // The others draw their link on the Bench (`LinkPage::body`).
            _ => {}
        });
    }

    /// ` steps the divider; Cmd+L shows the map's tags in a level and the
    /// Tags home outside one. Back and Forward (Cmd+[ and Cmd+], mouse
    /// buttons 4 and 5) are `ui::shortcuts`, through [`step`].
    fn frame_keys(&mut self, ui: &Ui, app: &mut App) {
        let io = ui.io();
        let cmd = io.key_ctrl() || io.key_super();
        // Cmd+L also works while typing in the sidebar's search.
        if cmd && !io.key_shift() && !io.key_alt() && ui.is_key_pressed_with_repeat(Key::L, false) && !app.pairing.input.captured() {
            app.library_key();
            if !app.frame.library.focus {
                theme::leave_panel();
            }
            return;
        }
        if io.want_text_input() || app.pairing.input.captured() {
            return;
        }
        if !cmd && !app.frame.panel.locked && ui.is_key_pressed(Key::GraveAccent) {
            let next = crate::app::bench_share::split(app).next();
            crate::app::bench_share::set_user(app, next);
        }
    }

    /// The drawer's top edge: a drag sets its height to the pointer, a
    /// double-click puts back the default share. `bottom` is the drawer's
    /// lower edge.
    fn drawer_edge(&mut self, ui: &Ui, app: &mut App, r: Rect, bottom: f32) {
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
        let window = pinned(
            ui.window("##drawer-edge"),
            r,
            WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
        );
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            ui.invisible_button("##drawer-edge", r.size);
            let hot = ui.is_item_hovered() || ui.is_item_active();
            if hot {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeNS));
            }
            if ui.is_item_hovered() && ui.is_mouse_double_clicked(MouseButton::Left) {
                app.frame.widths.drawer = None;
            } else if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                let y = ui.io().mouse_pos()[1];
                app.frame.widths.drawer = Some((bottom - y).max(DRAWER_MIN));
            }
            ui.set_item_tooltip("Drag to resize the drawer · double-click for the default height");
            if hot {
                let y = r.pos[1] + r.size[1] * 0.5;
                ui.get_window_draw_list()
                    .add_line([r.pos[0], y], [r.pos[0] + r.size[0], y], theme::DIM)
                    .thickness(2.0)
                    .build();
            }
        });
    }

    /// The Bench: the header with the edit strip and the lenses, the body,
    /// and the Links column when there is room.
    fn bench(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let bench = bench_of(app);
        if bench == Bench::Tool {
            // An editor of today, unchanged inside, with its own header.
            self.tool_bench(ui, app, gpu, r, actions);
            return;
        }
        // Films & Screenshots draws its own head: the browser's search, the
        // player's and the viewer's way back (`ui::films`).
        if let Bench::Link(link) = &bench
            && let Address::Other { kind, rest } = &link.address
            && crate::app::films::is_kind(kind)
        {
            let (kind, rest) = (kind.clone(), rest.clone());
            let window = pinned(ui.window("Films###bench-films"), r, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE);
            window.build(|| {
                super::films::draw(ui, app, gpu, &mut self.films, &mut self.map_list, &mut self.play.game_view, &self.fonts, &kind, &rest);
            });
            return;
        }
        if let Bench::Link(link) = &bench
            && let Address::Other { kind, rest } = &link.address
            && kind == "brush" && link.lens == "primary"
        {
            brush_lens::window(ui, app, r, rest, &self.fonts);
            return;
        }
        if let Bench::Link(link) = &bench
            && let Address::Other { kind, rest } = &link.address
            && kind == crate::app::plan_marks::KIND
            && link.lens == "primary"
        {
            plan_lens::window(ui, app, r, rest, &self.fonts, self.dialogs);
            return;
        }
        let head_lines = match &bench {
            // The level's own column has no head: the Map home's tool row
            // names it (`level_panel`).
            Bench::Empty | Bench::Level => 0.0,
            // The VR workspace has its own scene and test toolbar.
            Bench::Link(l) if l.lens == "primary"
                && matches!(&l.address, Address::Other { kind, rest } if kind == "game" && rest == "vr") => 0.0,
            // The Changes page owns its one title (`changes_page::screen`).
            Bench::Link(l) if matches!(&l.address, Address::Other { kind, .. } if kind == "pkg") => 0.0,
            // Strings and Fonts own their one title (`controls::page_header`).
            Bench::Link(l) if matches!(&l.address, Address::Other { kind, .. } if kind == "text" || kind == "font") => 0.0,
            // A tag's head measures itself (`tag_header::height`).
            Bench::Link(l) if tag_head(l) || scenario_head(l) => 1.0,
            // Wide enough, the view picker shares the name row (item 9).
            _ if r.size[0] > 640.0 => 2.0,
            _ => 3.0,
        };
        if head_lines == 0.0 {
            self.bench_body(ui, app, gpu, &bench, r, actions);
            return;
        }
        let line = ui.frame_height_with_spacing().max(HEAD_ROW);
        // A tag's head is its rows and the hairline; the others keep a margin.
        let tight = match &bench {
            Bench::Link(l) => tag_head(l) || scenario_head(l),
            Bench::Level => true,
            _ => false,
        };
        let head_h = match &bench {
            Bench::Link(l) if tag_head(l) => tag_header::height(l, r.size[0]) + crate::ui::tags::grid::TABS_H,
            Bench::Link(l) if scenario_head(l) => crate::ui::tags::grid::HEAD_H,
            _ => head_lines * line + if tight { 0.0 } else { 8.0 },
        };
        let (head, body) = r.cut_top(head_h);
        // Only the measured lens rows supply their own vertical inset.
        // Never let a header's padding leak into the body window below.
        let mut padding = theme::space().window_padding;
        padding[1] = if tight { 0.0 } else { theme::STRIP_INSET_Y };
        let pad = ui.push_style_var(StyleVar::WindowPadding(padding));
        let window = pinned(ui.window("##bench-head"), head, WindowFlags::NO_SCROLLBAR);
        window.build(|| {
            let _tips = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
            let _popups = theme::popup_padding(ui);
            self.bench_head(ui, app, &bench, actions);
            // The head ends in a hairline at its bottom edge.
            let (x, y) = (head.pos[0], head.pos[1] + head.size[1] - 1.0);
            ui.get_window_draw_list()
                .add_line([x, y + 0.5], [x + head.size[0], y + 0.5], theme::LINE_STRONG)
                .build();
        });
        drop(pad);
        // A tag's page ends in its status bar (band F).
        let body = match &bench {
            Bench::Link(l) if tag_head(l) && body.size[1] > 3.0 * super::tags::grid::STATUS_H => {
                let h = super::tags::grid::STATUS_H;
                let (body, bar) = body.cut_top(body.size[1] - h);
                self.status_bar(ui, app, l, bar);
                body
            }
            _ => body,
        };
        self.bench_body(ui, app, gpu, &bench, body, actions);
    }

    /// The tag page's status bar in `r`: `CHROME`, a line on its top.
    fn status_bar(&mut self, ui: &Ui, app: &mut App, l: &frame::Link, r: Rect) {
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        // 24 high: under ImGui's least window size (32) without this.
        let _least = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::CHROME);
        let window = pinned(ui.window("##bench-status"), r, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE);
        let mut click = None;
        window.build(|| {
            let _tips = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
            let [x, y] = r.pos;
            ui.get_window_draw_list().add_line([x, y + 0.5], [x + r.size[0], y + 0.5], theme::LINE_STRONG).build();
            ui.set_cursor_screen_pos(r.pos);
            let help = self.tags.data_active.then_some(self.tags.panel.help_line.as_str()).filter(|h| !h.is_empty());
            click = super::tags::status::bar(ui, app, &l.address, r.size[0], help);
            // The bar places its parts with set_cursor_screen_pos; an
            // item after the last one closes the window cleanly (ImGui's
            // "SetCursorPos extends the window" check aborts otherwise).
            ui.dummy([0.0, 0.0]);
        });
        if click == Some(super::tags::status::StatusClick::Live) {
            tag_header::select_lens(app, "live");
        }
    }

    fn bench_head(&mut self, ui: &Ui, app: &mut App, bench: &Bench, actions: &mut Vec<Action>) {
        match bench {
            Bench::Empty => {}
            Bench::Level => {}
            Bench::Link(l) => {
                if tag_head(l) {
                    self.tag_head_rows(ui, app, l, actions);
                    return;
                }
                if scenario_head(l) {
                    let name = crate::app::crumbs::own_name(l, app.loaded_map())
                        .map_or_else(|| frame::short_name(&l.address), str::to_owned);
                    self.name_row(ui, &name, &[], "lens", 0);
                    return;
                }
                let index = app.index().ok();
                let ix = index.as_deref();
                let package = app.patch_package(None);
                let edited = match &l.address {
                    Address::Tag { key, .. } => app.edited_for(&::workspace::edits::key_text(key), &package),
                    _ => frame::Edited::default(),
                };
                let c = frame::chip_with(&l.address, ix, edited.changed_by(&package));
                let s = |k: &str| c[k].as_str().unwrap_or("").to_owned();
                let here = app.loaded_map().map(str::to_owned);
                // New from this and Bring into are asks about a tag; a
                // level's scenario is the level, not a tag to copy. On a
                // tag's sheet they sit at the right of the lens tabs until
                // one is asked, which takes its own row.
                let bring = match &l.address {
                    Address::Tag { key, .. } if key.group.0 != *b"scnr" => Some(::workspace::edits::key_text(key)),
                    _ => None,
                };
                // The amber dot and "this level only" speak only for a level
                // scope the user chose; before that the head says where
                // edits go and nothing more (item 15).
                let mut picker_done = false;
                let chosen = match &l.address {
                    Address::Tag { key, .. } => self.tags.scope_chosen(key, &package, app.loaded_map()),
                    _ => true,
                };
                let edit_text = || -> (String, bool) {
                    match frame::edit_strip_with(&l.address, ix, &l.scope, Some(&package), &edited) {
                        Some(strip) if strip["level_scoped"] == true && !chosen && edited.patches.iter().all(|p| !p.on) => {
                            (format!("Edits go to {package}"), false)
                        }
                        Some(strip) => (
                            strip["text"].as_str().unwrap_or("").replace('\n', " \u{b7} "),
                            strip["level_scoped"] == true,
                        ),
                        None => match &l.scope {
                            frame::Scope::Level(_) => (format!("Edits go to {package} \u{b7} this level only"), true),
                            frame::Scope::Everywhere => (format!("Edits go to {package}"), false),
                        },
                    }
                };
                if !tag_form(l) {
                    let name = frame::display_name(&l.address, here.as_deref());
                    let room = ui.content_region_avail()[0];
                    let text = controls::fit_text(ui, &name, room);
                    {
                        let _title = ui.push_font(self.fonts.bold);
                        controls::readout(ui, &text, Some(theme::TEXT));
                    }
                    if text != name {
                        ui.set_item_tooltip(&name);
                    }
                    let place = place_facts(&s("reach_text"), &s("origin")).join(" \u{b7} ");
                    if bring.is_some() {
                        // One row: the name, what edits do, the asks at the right.
                        // The body's scope row says what edits do; the head only
                        // speaks when a level scope is chosen (item 15).
                        let (text, warn) = edit_text();
                        let (text, warn) = if warn { (text, warn) } else { (String::new(), false) };
                        let asks = bring_width(ui);
                        ui.same_line();
                        let room = ui.content_region_avail()[0] - asks - 8.0;
                        if !text.is_empty() {
                            scope_caption(ui, &text, warn, room);
                        }
                        if let Some(tag) = &bring {
                            ui.same_line_with_pos(ui.cursor_pos()[0] + ui.content_region_avail()[0] - asks);
                            super::bring::strip(ui, app, tag);
                        }
                    } else {
                        if !place.is_empty() {
                            let room = ui.content_region_avail()[0] - ui.item_rect_size()[0] - 12.0;
                            if ui.calc_text_size(&place)[0] <= room {
                                ui.same_line();
                                controls::readout(ui, &place, None);
                            }
                        }
                        // The view picker sits at the right of the name row
                        // when it fits there (item 9).
                        let lens_list = lenses(&l.address);
                        let lens_labels: Vec<&str> = lens_list.iter().map(|(_, label)| *label).collect();
                        let lens_on = lens_list.iter().position(|(id, _)| l.lens == *id).unwrap_or(0);
                        let at = ui.content_region_avail()[0] - views_width(ui, &lens_labels);
                        if lens_labels.len() >= 2 && at > 8.0 && !tag_form(l) {
                            ui.same_line_with_pos(ui.cursor_pos()[0] + at);
                            let picked = inspector_views(ui, &lens_labels, "lens", lens_on);
                            let cursor = app.frame.chain.cursor;
                            if let Some(i) = picked
                                && let Some(c) = cursor
                                && let Some(link) = app.frame.chain.links.get_mut(c)
                            {
                                link.lens = lens_list[i].0.to_owned();
                            }
                            picker_done = true;
                        }
                        let (text, warn) = edit_text();
                        scope_readout(ui, &text, warn);
                    }
                }
                let cursor = app.frame.chain.cursor;
                let lenses = lenses(&l.address);
                let labels: Vec<&str> = lenses.iter().map(|(_, label)| *label).collect();
                let on = lenses.iter().position(|(id, _)| l.lens == *id).unwrap_or(0);
                if !picker_done
                    && let Some(i) = inspector_views(ui, &labels, "lens", on)
                    && let Some(c) = cursor
                    && let Some(link) = app.frame.chain.links.get_mut(c)
                {
                    link.lens = lenses[i].0.to_owned();
                }
            }
            Bench::Tool => {}
        }
    }

    /// The scenario title and right-aligned view controls, as tabs when
    /// they fit or a menu named for the current view.
    fn name_row(&self, ui: &Ui, name: &str, labels: &[&str], id: &str, on: usize) -> Option<usize> {
        let (x0, y0) = (ui.cursor_pos()[0], ui.cursor_pos()[1]);
        let width = ui.content_region_avail()[0];
        let gap = 12.0;
        // The picker centres by its frame; the text on the row by its line.
        let row = crate::ui::tags::grid::HEAD_H;
        let centred = ((row - ui.frame_height()) * 0.5).round();
        let text_y = ((row - ui.text_line_height()) * 0.5).round();
        let tabs = views_width(ui, labels);
        let menu = controls::menu_width(ui, labels.get(on).copied().unwrap_or(""));
        let glyph = theme::type_glyph::tag(map::FourCC(*b"scnr"));
        let glyph_w = ui.calc_text_size(glyph.0)[0] + 4.0;
        let name_w = glyph_w + {
            let _title = ui.push_font(self.fonts.bold);
            ui.calc_text_size(name)[0]
        };
        let fits = labels.len() < 2 || name_w + gap + tabs <= width;
        let views = if labels.len() < 2 { 0.0 } else if fits { tabs } else { menu };
        ui.set_cursor_pos([x0, y0 + text_y]);
        theme::type_glyph::lead(ui, glyph);
        {
            let _title = ui.push_font(self.fonts.bold);
            let shown = controls::fit_text(ui, name, (width - glyph_w - views - gap).max(0.0));
            controls::readout(ui, &shown, Some(theme::TEXT));
            if shown != name {
                ui.set_item_tooltip(name);
            }
        }
        if labels.len() < 2 {
            return None;
        }
        ui.set_cursor_pos([x0 + width - views, y0 + centred]);
        inspector_views(ui, labels, id, on)
    }

    /// The bench's body for its link, in the window(s) of today's editor.
    fn bench_body(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        bench: &Bench,
        r: Rect,
        actions: &mut Vec<Action>,
    ) {
        match bench {
            Bench::Empty => {
                let window = pinned(ui.window("##bench-empty"), r, WindowFlags::empty());
                let no_map = app.loaded_map().is_none();
                // The prompt follows what the sidebar shows: the art
                // bible's list, tags not there yet, or the tag tree.
                let bible = self.library.showing_bible();
                let level = app.loaded_map().map(|m| (m.to_owned(), app.shown_tags().tags().len()));
                let state = crate::app::tags_side::TagsEmpty::of(
                    level.as_ref().map(|(m, n)| (m.as_str(), *n)),
                    self.library.library(),
                );
                let pressed = window
                    .build(|| {
                        if no_map && !repository(app) {
                            theme::empty_state_action(
                                ui,
                                theme::icon::MAP,
                                "No scenario open",
                                "Open a scenario to see its level and tags.",
                                "Open a scenario\u{2026}",
                            )
                            .then_some(EmptyBench::OpenScenario)
                        } else if bible {
                            // An empty list says why here, once; a pick is asked for
                            // only while there is a row to pick.
                            match self.library.bible_empty().map(super::states::split_what) {
                                Some((title, hint)) => theme::empty_state(ui, theme::icon::SEARCH, title, &hint),
                                None => theme::empty_state(ui, theme::icon::IMAGE, "No card open", "Click a card or an article in the list to read it."),
                            }
                            None
                        } else {
                            // The Tags tab's one state with no tag open: the
                            // list beside stays quiet while this says it
                            // (`app::tags_side::TagsEmpty`).
                            tags_empty(ui, app, &state)
                        }
                    })
                    .flatten();
                match pressed {
                    Some(EmptyBench::OpenScenario) => {
                        use crate::app::commands::menu_bar::WindowItem;
                        self.run_window_item(WindowItem::QuickOpen, app, actions);
                    }
                    Some(EmptyBench::SetUpTags) => {
                        self.workspace.set_up_tags();
                        actions.push(Action::ShowHome);
                    }
                    Some(EmptyBench::BrowseLevel) => {
                        actions.push(Action::Row(crate::ui::content_rows::Row::MapTags));
                    }
                    Some(EmptyBench::OpenTag(id)) => {
                        actions.push(Action::Tag(crate::app::TagAction::Select(id)));
                    }
                    None => {}
                }
            }
            // The level outside the Map home's column (`level_panel`).
            Bench::Level => self.scenario_window(ui, app, gpu, r, actions),
            Bench::Link(l) => self.link_body(ui, app, gpu, l, r, actions),
            Bench::Tool => {}
        }
    }

    fn link_body(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        l: &frame::Link,
        r: Rect,
        actions: &mut Vec<Action>,
    ) {
        let t = NodeType::of(&l.address);
        let lens = l.lens.as_str();
        // A sound's read starts when its page opens, on any tab: the Wave
        // tab and the Tag data tab's player find it read or reading.
        if let Address::Tag { key, .. } = &l.address
            && key.group.0 == *b"snd!"
            && let Some(id) = super::sound::shown_id(app, key)
        {
            let _ = app.sound_read(id);
        }
        match (&l.address, lens) {
            (_, "live") => self.live_window(ui, app, &l.address, r),
            (Address::Tag { .. }, "changes") => {
                let _dense = theme::density(ui, theme::Density::Compact);
                let window = pinned(ui.window("Changes###bench-changes"), r, WindowFlags::empty());
                window.build(|| {
                    if lost_tag(ui, app) {
                        return;
                    }
                    self.changes_lens(ui, app, actions);
                });
            }
            (Address::Other { .. }, "changes") => {
                // The field sheet's lenses are data: the compact density.
                let _dense = theme::density(ui, theme::Density::Compact);
                next(r);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
            }
            (Address::Tag { .. }, "bytes") => {
                let _dense = theme::density(ui, theme::Density::Compact);
                let window = pinned(ui.window(&self.keys.bytes), r, WindowFlags::empty());
                window.build(|| {
                    if lost_tag(ui, app) {
                        return;
                    }
                    super::tags::hex(ui, app, &mut self.tags, &self.fonts, gpu, &mut self.map_list, actions);
                });
            }
            // A volume, a surface or a nav pick has no chain link: the
            // level's inspector shows it over the scenario's lens.
            (Address::Tag { key, .. }, "primary")
                if key.group.0 == *b"scnr"
                    && !repository(app)
                    && (app.session.selected_volume().is_some()
                        || app.session.selected_surface().is_some()
                        || app.session.selected_nav().is_some()) =>
            {
                self.place_window(ui, app, gpu, r, actions)
            }
            (Address::Tag { key, .. }, "primary") if key.group.0 == *b"scnr" && !repository(app) => {
                self.scenario_window(ui, app, gpu, r, actions)
            }
            // A string table is text: the string table of the map.
            (Address::Tag { .. }, "primary") if t == NodeType::TEXT => {
                let window = pinned(ui.window("Strings###bench-text"), r, WindowFlags::empty());
                window.build(|| self.text.draw(ui, app, gpu, &mut self.map_list));
            }
            // The structure BSP's World lens is a summary; the form is Tag data.
            (Address::Tag { key, .. }, "primary") if key.group.0 == *b"sbsp" => {
                let window = pinned(ui.window("Structure###bench-bsp"), r, WindowFlags::empty());
                window.build(|| {
                    super::bsp_summary::draw(ui, app, key, actions);
                });
            }
            (Address::Tag { key, .. }, "primary") if t == NodeType::SOUND => {
                next(r);
                match &key.group.0 {
                    b"snd!" => super::sound::window(ui, app, gpu, &mut self.sound, key),
                    b"lsnd" => super::music::window(ui, app, &mut self.music, key),
                    // A dialogue tag is a list of its lines' sounds.
                    _ => {
                        pane(ui.window("Sound###sound"), WindowFlags::empty()).build(|| {
                            theme::empty_card(ui, &self.fonts, "A dialogue tag lists its lines' sounds: open one from Tag data", || {});
                        });
                    }
                }
            }
            (Address::Tag { key, .. }, "primary") if t == NodeType::BITMAP => {
                let tag = ::workspace::edits::key_text(key);
                let window = pinned(ui.window("Pixels###bench-pixels"), r, WindowFlags::empty());
                window.build(|| super::pixels::draw(ui, app, gpu, &mut self.pixels, &tag));
            }
            (Address::Tag { .. }, "primary") if t == NodeType::ANIMATION => {
                next(r);
                super::anim::window(ui, app, gpu, &mut self.anim);
            }
            // The HUD and the Screen benches: the stage with Draft, Game and
            // Diff, and the parts of what is open.
            (Address::Tag { .. }, "primary") if t == NodeType::HUD || t == NodeType::SCREEN => {
                self.stage_lens(ui, app, gpu, &l.address, t, r, actions)
            }
            (Address::Other { kind, .. }, "primary") if kind == "hud" || kind == "screen" => {
                self.stage_lens(ui, app, gpu, &l.address, t, r, actions)
            }
            // A model of the open map: its preview and its mesh sections.
            (Address::Tag { key, .. }, "primary")
                if matches!(&key.group.0, b"hlmt" | b"mode") && super::level_assets::map_tag(app, key).is_some() =>
            {
                let Some(id) = super::level_assets::map_tag(app, key) else { return };
                let _dense = theme::density(ui, theme::Density::Compact);
                let window = pinned(ui.window("Model###bench-model"), r, WindowFlags::empty());
                window.build(|| self.model_bench(ui, app, gpu, id, actions));
            }
            (Address::Tag { .. }, lens) if lens != "vr" => {
                self.sync_sheet_tab(app, l);
                self.fields_window(ui, app, gpu, r, actions)
            }
            (Address::Other { kind, .. }, _) if kind == "place" => self.place_window(ui, app, gpu, r, actions),
            (Address::Other { kind, rest }, "primary")
                if kind == "game" && crate::app::inspect::place_of(rest) != crate::app::inspect::Place::Other =>
            {
                super::inspect::face_window(ui, app, r, rest)
            }
            (Address::Other { kind, .. }, "passes") if kind == "game" => {
                let window = pinned(ui.window(&self.keys.render_passes), r, WindowFlags::empty());
                window.build(|| super::render_passes::draw(ui, app, &mut self.play.play));
            }
            (Address::Tag { .. }, "vr") => {
                let window = pinned(ui.window("VR poses###bench-vr"), r, WindowFlags::empty());
                window.build(|| self.play.vr_lens(ui, app, gpu, &self.fonts, &mut self.map_list));
            }
            (Address::Other { kind, rest }, "primary") if kind == "game" && rest == "vr" => {
                let window = pinned(ui.window("VR###engine-vr"), r, WindowFlags::empty());
                window.build(|| self.play.vr_lens(ui, app, gpu, &self.fonts, &mut self.map_list));
            }
            (Address::Other { kind, .. }, "primary") if kind == "game" => {
                let window = pinned(ui.window(&self.keys.bench), r, WindowFlags::empty());
                window.build(|| super::bench::draw(ui, app));
            }
            (Address::Other { kind, rest }, _) if kind == "reference" => {
                let window = pinned(ui.window("Card###bench-reference"), r, WindowFlags::empty());
                window.build(|| self.reference.draw(ui, app, gpu, &self.fonts, rest));
            }
            (Address::Other { kind, rest }, _) if kind == "article" => {
                let window = pinned(ui.window("Article###bench-article"), r, WindowFlags::empty());
                window.build(|| self.article.draw(ui, app, &self.fonts, rest));
            }
            (Address::Other { kind, .. }, _) if kind == "text" => {
                let window = pinned(ui.window("Strings###bench-text"), r, WindowFlags::empty());
                window.build(|| self.text.draw(ui, app, gpu, &mut self.map_list));
            }
            (Address::Other { kind, .. }, _) if kind == "font" => {
                let window = pinned(ui.window("Fonts###bench-fonts"), r, WindowFlags::empty());
                let dialogs = self.dialogs;
                window.build(|| super::font_edit::draw(ui, app, gpu, &mut self.map_list, dialogs));
            }
            // A cutscene and the drafts are the Cinematics page's: the
            // panel has that one UI (docs/apps/studio/cinematics.md).
            (Address::Other { kind, rest }, _) if kind == "cine" => {
                let window = pinned(ui.window("Cinematics###bench-cine"), r, WindowFlags::empty());
                window.build(|| {
                    theme::empty_card(ui, &self.fonts, "Cutscenes open on the Cinematics page", || {
                        if controls::action(ui, "Open Cinematics", "bench-cine-open") {
                            if let Some((_, name)) = rest.split_once('/') {
                                actions.push(Action::Cinematic(crate::app::cinematics::CinematicAction::Select(
                                    name.to_owned(),
                                )));
                            }
                            app.choose_level_tab(crate::app::level_tab::LevelTab::Cinematics);
                        }
                    });
                });
            }
            (Address::Other { kind, rest }, _) if kind == "pkg" || kind == "patch" => {
                let named = (kind == "pkg").then(|| rest.clone());
                let dialogs = self.dialogs;
                let window = pinned(ui.window("Changes###bench-packages"), r, WindowFlags::empty());
                window.build(|| super::changes_page::screen(ui, app, named.as_deref(), lens, dialogs, actions));
            }
            _ => {
                let window = pinned(ui.window("##bench-other"), r, WindowFlags::empty());
                window.build(|| {
                    theme::empty_card(
                        ui,
                        &self.fonts,
                        &format!("{} opens in {}: not built yet", t.name, t.destination),
                        || {},
                    );
                });
            }
        }
    }

    fn scenario_window(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let window = pinned(ui.window("Scenario###bench-scenario"), r, WindowFlags::empty());
        side_panel(ui, window, || self.scenario_panel(ui, app, gpu, actions));
    }

    /// A tag's Changes lens (`tags::changes`): the account of what
    /// differs, every column, with **Show beside the form** for a wide
    /// page; under it, folded, the write target's package patches
    /// (`patches::section`), each a column of a change.
    fn changes_lens(&mut self, ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
        let Some(id) = app.shown_tags().selected else {
            ui.text_disabled("No tag is selected.");
            return;
        };
        let st = &mut self.tags;
        if app.tag_views.live.changes_beside == Some(false) {
            if controls::ghost(ui, "Show beside the form", "changes-beside-show") {
                app.tag_views.live.changes_beside = Some(true);
            }
            ui.set_item_tooltip("On a page 1700 points wide and up, the Changes stand beside the Tag data form");
        }
        super::tags::changes::body(ui, app, &mut st.changes, &mut st.changes_view, id, actions);
        theme::section_gap(ui);
        if theme::fold(ui, "Package patches##changes-patches", false) {
            super::patches::section(ui, app, true);
        }
    }

    /// The page's tab and the sheet's tag view kept in step: a kind tab
    /// shows its tag view (a shader's Program, a model's Model), Tag data
    /// the form. A tab the page moved to picks the view; a view the sheet
    /// moved to itself (a shader's **Edit in Tag data**) moves the page.
    fn sync_sheet_tab(&mut self, app: &mut App, l: &frame::Link) {
        use crate::fields::rich::DATA_TAB;
        let kind = frame::kind_tab_of(&l.address);
        let place = l.address.to_string();
        let now = app.tag_fields.tab.clone();
        let moved = matches!(&self.tags.sheet_tab, Some((at, lens, tab)) if *at == place && *lens == l.lens && *tab != now);
        let lens = if moved {
            let lens = match kind {
                Some(k) if k.rich == Some(now.as_str()) => "primary",
                _ => "data",
            };
            if let Some(c) = app.frame.chain.cursor
                && let Some(link) = app.frame.chain.links.get_mut(c)
                && link.address == l.address
            {
                link.lens = lens.to_owned();
            }
            lens.to_owned()
        } else {
            let want = match kind {
                Some(k) if l.lens == "primary" => k.rich.unwrap_or(DATA_TAB),
                _ => DATA_TAB,
            };
            if app.tag_fields.tab != want {
                app.tag_fields.tab = want.to_owned();
            }
            l.lens.clone()
        };
        self.tags.sheet_tab = Some((place, lens, app.tag_fields.tab.clone()));
    }

    /// The Tag data tab: the tag's every field, Today's field panel.
    fn fields_window(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let key = self.keys.panels(self.scope).inspector.clone();
        // The field sheet is data: the compact density.
        let _dense = theme::density(ui, theme::Density::Compact);
        // The toolbar supplies its own vertical inset directly under
        // the tabs. Kind editors keep the panel's usual padding.
        let mut padding = theme::space().window_padding;
        padding[0] = super::tags::grid::EDGE;
        if app.tag_fields.tab == crate::fields::rich::DATA_TAB {
            padding[1] = 0.0;
        }
        let pad = ui.push_style_var(StyleVar::WindowPadding(padding));
        let window = pinned(ui.window(&key), r, WindowFlags::empty());
        window.build(|| {
            let _tips = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
            // Only this window takes it, not its panes and popups: they
            // draw with the usual padding again (a token pushed outside the
            // window cannot end inside it).
            let _usual = ui.push_style_var(StyleVar::WindowPadding(theme::space().window_padding));
            super::interact::panel(ui, super::interact::Panel::TagData);
            if lost_tag(ui, app) {
                return;
            }
            super::tags::fields(ui, app, &mut self.tags, &self.fonts, self.dialogs, gpu, &mut self.map_list, actions);
        });
        drop(pad);
    }

    /// The Place lens: the selected placement's position, rotation,
    /// variant and the rest, as the level's inspector drew them.
    fn place_window(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let key = self.keys.panels(self.scope).inspector.clone();
        let mut state = std::mem::take(&mut self.inspector);
        let _dense = theme::density(ui, theme::Density::Compact);
        let window = pinned(ui.window(&key), r, WindowFlags::empty());
        side_panel(ui, window, || {
            super::interact::panel(ui, super::interact::Panel::TagData);
            if let Some(view) = app.campaign_evolved_view() {
                self.campaign_evolved_inspector(ui, app, view);
                return;
            }
            if let Some(view) = app.halo1_view() {
                self.halo1_inspector(ui, app, view);
                return;
            }
            if let Some(c) = app.compare() {
                super::compare_banner(ui, c);
            }
            super::inspector::draw(ui, &self.fonts, app, &mut state);
            super::modeling::section(ui, app, &mut self.modeling, gpu, &mut self.map_list, actions);
        });
        self.inspector = state;
    }

    /// The Live lens: `bench.live`'s rows.
    fn live_window(&mut self, ui: &Ui, app: &mut App, a: &Address, r: Rect) {
        let live = crate::api::bench::live_json(app, a);
        let _dense = theme::density(ui, theme::Density::Compact);
        let window = pinned(ui.window("Live###bench-live"), r, WindowFlags::empty());
        window.build(|| match live {
            Ok(v) if v["paired"] == false => {
                super::states::empty(
                    ui,
                    "Start or pair a game to inspect live objects.",
                );
            }
            Ok(v) => {
                if let Some(note) = v["note"].as_str() {
                    ui.text_wrapped(note);
                }
                if let Some(needs) = v["needs"].as_str() {
                    ui.text_disabled(format!("Needs {needs}"));
                }
                if let Some(s) = v.get("summary").filter(|s| !s.is_null()) {
                    ui.text(format!("{} players", s["players"]));
                    ui.text_disabled(format!("{}", s["by_type"]));
                }
                let objects = v["objects"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                if objects.is_empty() {
                    ui.text_disabled("No live objects");
                    return;
                }
                if let Some(_t) = ui.begin_table_with_flags("##live-objects", 3, theme::table_flags()) {
                    for name in ["Kind", "Tag", "Position"] {
                        ui.table_setup_column(name, TableColumnFlags::NONE, None);
                    }
                    theme::table_head(ui, &[]);
                    for o in objects.iter().take(64) {
                        ui.table_next_row();
                        ui.table_next_column();
                        ui.text(o["kind"].as_str().unwrap_or(""));
                        ui.table_next_column();
                        ui.text(o["tag"].as_str().unwrap_or(""));
                        ui.table_next_column();
                        let at: Vec<String> = o["position"]
                            .as_array()
                            .map(|p| p.iter().map(|n| format!("{:.1}", n.as_f64().unwrap_or(0.0))).collect())
                            .unwrap_or_default();
                        ui.text(at.join(", "));
                    }
                }
            }
            Err(e) => ui.text_disabled(e),
        });
    }

    /// The level’s script document. Keep the outline beside the code when it fits.
    fn scripts_bench(&mut self, ui: &Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
        let (list, source) = script_panes(r);
        let dialogs = self.dialogs;
        let window = pinned(ui.window(&self.keys.scripts), list, WindowFlags::empty());
        side_panel(ui, window, || {
            super::interact::panel(ui, super::interact::Panel::Scripts);
            app.sync_scripts();
            super::scripts::list(ui, app, &mut self.scripts, &self.fonts, dialogs, actions);
        });
        let window = pinned(ui.window("Script###bench-script"), source, WindowFlags::empty());
        window.build(|| super::scripts::source(ui, app, &mut self.scripts, &self.fonts, actions));
    }

    /// The Links column: is a, uses, used by, seen in, live, as chips.
    fn tool_bench(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let (list, rest) = r.split_x((r.size[0] * 0.24).clamp(160.0, 300.0));
        let (centre, side) = rest.split_x(rest.size[0] - (rest.size[0] * 0.32).clamp(220.0, 360.0));
        let three = [list, centre, side];
        match (app.visible_doc(), app.surface()) {
            (Some(Doc::Voice), _) => {
                next(r);
                super::voices::window(ui, app, &mut self.voices, self.dialogs);
            }
            (Some(Doc::Forge), _) => {
                next(r);
                super::forge_variant::window(
                    ui,
                    app,
                    &mut self.forge_variant,
                    actions,
                    &mut self.forge_palette,
                    gpu,
                    &mut self.map_list,
                );
            }
            (Some(doc @ Doc::SourceAsset(_)), _) => {
                let window = pinned(ui.window("Source###bench-source"), r, WindowFlags::empty());
                window.build(|| super::source_view::draw(ui, app, doc, actions, &mut self.play.play, &self.grip_view));
            }
            (Some(Doc::Package), _) | (_, Surface::Package) => {
                next(r);
                let key = self.keys.package.clone();
                super::package::window(ui, app, &key, &mut self.package, self.dialogs, actions);
            }
            (Some(Doc::Rules), _) => self.rules_window(ui, app, r),
            (Some(Doc::GameContent), _) => self.game_content_window(ui, app, r, actions),
            (Some(doc @ (Doc::Skulls | Doc::Campaigns)), _) => {
                self.game_setup_windows(ui, app, doc, three, actions);
            }
            (_, Surface::Playlists) => self.playlist_windows(ui, app, three, actions),
            (_, Surface::UiScreens) => self.ui_screen_windows(ui, app, gpu, three, actions),
            (_, Surface::Hud) => self.hud_windows(ui, app, gpu, three, actions),
            (_, Surface::Textures) => {
                app.sync_textures();
                self.textures_windows(ui, app, gpu, three, actions);
            }
            _ => {}
        }
    }

    /// The drawer: its tab row at the foot of the window, and the open
    /// tab's body above it.
    fn drawer(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        row: Rect,
        body: Option<Rect>,
        actions: &mut Vec<Action>,
    ) {
        self.footer(ui, app, row);
        let (Some(r), Some(d)) = (body, active_drawer(app)) else {
            return;
        };
        self.drawer_body(ui, app, gpu, d, r, actions);
    }

    /// One drawer tab's body in `r`: under the window for a page with no
    /// dock, else the rectangle its panel got.
    pub(super) fn drawer_body(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        d: Drawer,
        r: Rect,
        actions: &mut Vec<Action>,
    ) {
        match d {
            Drawer::Problems => {
                next(r);
                self.problems_window(ui, app, actions);
            }
            Drawer::Jobs => {
                next(r);
                self.console.jobs_window(ui, app, &self.fonts);
            }
            Drawer::Patches => {
                // The generation pane is there only while an image is
                // picked; the waiting edits take the whole drawer else.
                if app.image_panel.slot.is_none() {
                    next(r);
                    self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
                    return;
                }
                let (waiting, generate) = r.split_x(r.size[0] * 0.5);
                next(waiting);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
                let dialogs = self.dialogs;
                let window = pinned(ui.window("Generate###drawer-generate"), generate, WindowFlags::empty());
                side_panel(ui, window, || super::image_gen::body(ui, app, dialogs, actions, &mut self.image_editor, gpu));
            }
            Drawer::Review => {
                next(r);
                self.review_window(ui, app, actions, gpu);
            }
            Drawer::Console => {
                let (log, console) = r.split_x((r.size[0] * 0.30).min(420.0));
                next(log);
                self.log_window(ui, app);
                next(console);
                let key = super::console::key(self.scope).clone();
                self.console.window(ui, app, self.scope, &key, &self.fonts);
            }
        }
    }


}

/// What edits do, as a row of its own.
fn scope_readout(ui: &Ui, text: &str, warn: bool) {
    scope_caption(ui, text, warn, ui.content_region_avail()[0]);
}

/// The read-out of what edits do in `room` points: fitted, the whole text
/// its tooltip, a leading dot when the edit is level-scoped.
fn scope_caption(ui: &Ui, text: &str, warn: bool, room: f32) {
    const DOT: f32 = 12.0;
    let room = if warn { room - DOT } else { room };
    if warn {
        let [x, y] = ui.cursor_screen_pos();
        let mid = y + ui.text_line_height() * 0.5;
        ui.get_window_draw_list().add_circle([x + 3.0, mid], 3.0, theme::DIM).filled(true).build();
        ui.set_cursor_screen_pos([x + DOT, y]);
    }
    let fitted = controls::fit_text(ui, text, room.max(0.0));
    controls::readout(ui, &fitted, None);
    if fitted != text {
        ui.set_item_tooltip(text);
    }
}

/// The width of New from this and Bring into together.
fn bring_width(ui: &Ui) -> f32 {
    let style = ui.clone_style();
    let buttons: Vec<f32> = ["New from this", "Bring into"]
        .iter()
        .map(|t| ui.calc_text_size(t)[0] + 2.0 * style.frame_padding()[0])
        .collect();
    buttons.iter().sum::<f32>() + style.item_spacing()[0] * (buttons.len() as f32 - 1.0)
}

fn script_panes(r: Rect) -> (Rect, Rect) {
    if r.size[0] >= 780.0 {
        r.split_x((r.size[0] * 0.26).round().clamp(252.0, 396.0))
    } else {
        r.split_y((r.size[1] * 0.32).round().min(238.0))
    }
}

/// The level's Cinematics page is in front ([`App::front_page`]).
pub(super) fn cinematics_in_front(app: &App) -> bool {
    app.front_page() == Page::Cinematics
}

/// The page in front has the whole width, with no dock: the level's
/// scripts or cinematics, a full-width editor or a page of its own
/// ([`App::page_body`]).
pub(super) fn full_width_editor(app: &App) -> bool {
    matches!(app.page_body(app.front_page()), Body::Scripts | Body::Cinematics | Body::Bench | Body::Page(_))
}

#[cfg(test)]
mod place_tests {
    use super::{parks_home, place_facts};

    #[test]
    fn vr_has_its_own_views_without_session_tabs() {
        let game = |rest: &str| super::Address::Other { kind: "game".into(), rest: rest.into() };
        assert_eq!(super::lenses(&game("vr")), [("primary", "VR")]);
        assert_eq!(super::lenses(&game("session")).len(), 3);
    }

    #[test]
    fn scripts_keep_a_readable_source_area() {
        for w in [780., 1024., 1440., 2560.] {
            let (outline, code) = super::script_panes(super::Rect::new(10., 20., w, 640.));
            assert_eq!(outline.size[1], 640.);
            assert!(outline.size[0] >= 252. && code.size[0] >= 520.);
            assert_eq!(code.pos[0] + code.size[0], w + 10.);
        }
        let (outline, code) = super::script_panes(super::Rect::new(10., 20., 640., 580.));
        assert_eq!(outline.size[0], 640.);
        assert!(code.size[1] > 380. && code.pos[1] >= outline.pos[1] + outline.size[1]);
    }

    #[test]
    fn a_tag_in_front_keeps_the_world_beside_until_the_switch_parks_it() {
        assert!(!parks_home(true, None), "an edit is seen in the World as it is made");
        assert!(!parks_home(true, Some(true)));
        assert!(parks_home(true, Some(false)), "World beside off gives the editor the width");
        assert!(!parks_home(false, Some(false)), "no tag in front parks nothing");
    }

    #[test]
    fn a_level_local_node_says_its_level_once() {
        assert_eq!(place_facts("this level", "level"), vec!["this level"]);
        assert_eq!(place_facts("3 maps", "disc"), vec!["3 maps", "disc"]);
        assert!(place_facts("not in the tree", "unknown").is_empty());
    }
}

/// The body drawn is the one the frame's description names, and the strip
/// lights that page (docs/apps/studio/frame.md, "Pages and focus").
/// Skipped without a wgpu adapter.
#[cfg(test)]
mod page_tests {
    use crate::app::shell::{LinkPage, Page};
    use crate::app::{Action, App};
    use crate::headless::Headless;
    use crate::script::{Button, Step};

    #[test]
    fn the_body_drawn_is_the_front_pages_and_workspace_home_shows_home() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else {
            return;
        };
        let source = crate::app::map_cards_tests::Temp::new("frame-pages");
        let path = source.0.join("invented.map");
        std::fs::write(&path, scenario_edit::fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        app.dispatch(Action::OpenSource(path));
        h.capture(&mut app, 4).unwrap();
        let agrees = |app: &App, body: &str| {
            let view = app.frame_view();
            assert_eq!(view["body"], body, "{view}");
            assert_eq!(view["drawn"], body, "{view}");
            assert_eq!(view["agrees"], true, "{view}");
            let strip = view["strip"].as_array().unwrap();
            assert_eq!(strip[0]["key"], "home");
            assert_eq!(strip[0]["pinned"], true);
            let mut lit = strip.iter().filter(|tab| tab["front"] == true);
            assert_eq!(lit.next().expect("a tab is in front")["key"], view["front"]);
            assert!(lit.next().is_none(), "only one tab is in front: {view}");
        };
        assert_eq!(app.front_page(), Page::World);
        agrees(&app, "dock");

        // VR over World: its own tab, lit, drawing the full-width bench.
        app.dispatch(Action::OpenEngineVr);
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Vr));
        assert!(h.scene.find("##document-tabs>###page-vr").is_ok());
        agrees(&app, "bench");
        h.step(&mut app, &Step::Click("##document-tabs>###document-Map".into(), Button::Left)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::World);
        assert!(h.scene.find("##document-tabs>###page-vr").is_ok(), "VR stays in the strip");
        agrees(&app, "dock");

        // The Engine pages, Devices and Imports draw their own page, whatever the
        // dock shows or hides, and with no game paired say so.
        for link in [LinkPage::Session, LinkPage::Rendering, LinkPage::Objects, LinkPage::Devices, LinkPage::Imports, LinkPage::Pose, LinkPage::Extract] {
            app.dispatch(Action::OpenPage(link.key().into()));
            h.capture(&mut app, 2).unwrap();
            assert_eq!(app.front_page(), Page::Link(link));
            assert!(h.scene.find(&format!("##document-tabs>###page-{}", link.key())).is_ok(), "{link:?}");
            agrees(&app, crate::app::shell::Body::Page(link).id());
        }
        h.step(&mut app, &Step::Click("##document-tabs>###document-Map".into(), Button::Left)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::World);
        agrees(&app, "dock");

        // Go > Home brings the tab forward and leaves it there.
        for _ in 0..2 {
            let home = crate::app::commands::catalogue::get("home");
            let go = crate::app::commands::catalogue::action(&app, home).expect("Home runs");
            app.dispatch(go);
            h.capture(&mut app, 2).unwrap();
            assert_eq!(app.front_page(), Page::Link(LinkPage::Home));
            agrees(&app, "page:home");
        }
        assert_eq!(app.frame_view()["mismatches"]["count"], 0);
    }
}
