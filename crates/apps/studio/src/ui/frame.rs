//! The one frame (docs/apps/studio/frame.md): the global bar and the chain
//! row (`bar`), then the workspace and the Drawer. The viewport or tag
//! browser and the editor can be docked on either side or hidden.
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
use crate::app::frame::{self, Drawer, NodeType, Split};
use crate::app::graph::Address;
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
mod level_panel;
pub(crate) mod plan_lens;
pub(crate) mod stage_lens;

/// The gap between two parts: the hairline the frame's rule fill shows
/// between panes (docs/apps/studio/frame.md).
const PANE_GAP: f32 = 1.0;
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
    fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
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
    fn cut_top(self, h: f32) -> (Rect, Rect) {
        let h = h.clamp(1.0, (self.size[1] - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], self.size[0], h),
            Rect::new(self.pos[0], self.pos[1] + h, self.size[0], self.size[1] - h),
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

/// The parts' rectangles this frame.
struct Regions {
    here: Option<Rect>,
    divider: Option<Rect>,
    bench: Option<Rect>,
    /// Here and the Bench together (the first start's page).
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
    let above = if app.frame.home { all } else { above };
    let (main, drawer) = match active_drawer(app) {
        Some(_) => {
            let h = drawer_height(app, above.size[1]);
            let (m, d) = above.split_y(above.size[1] - h);
            (m, Some(d))
        }
        None => (above, None),
    };
    let drawer_edge = drawer.map(|d| Rect::new(d.pos[0], d.pos[1] - PANE_GAP * 0.5 - DIVIDER_W * 0.5, d.size[0], DIVIDER_W));
    // On the Repository the tree is the first of three columns, a fixed
    // share; the divider's steps are for a level's World.
    let panels = app.frame.panels[panel_index(app)];
    let here_w = if repository(app) {
        (main.size[0] * 0.28).clamp(260.0, 440.0).round()
    } else {
        use crate::app::bench_share;
        let total = main.size[0] - PANE_GAP;
        let (width, _) = bench_share::widths(total, bench_share::split(app).percent());
        if level_panel::visible(app) {
            // The viewport is the editor: the tool panel is a narrow
            // column of its own width, or its rail alone.
            total - level_panel::width(app, total)
        } else {
            width
        }
    };
    let here_hidden = here_w <= 0.0 && !repository(app);
    let (here, divider, bench) = match (panels.browser_hidden || here_hidden, panels.editor_hidden) {
        (true, _) => (None, None, Some(main)),
        (_, true) => (Some(main), None, None),
        _ => {
            let left_width = if panels.browser_on_right { main.size[0] - here_w - PANE_GAP } else { here_w };
            let (left, right) = main.split_x(left_width);
            let divider = Rect::new(left.pos[0] + left.size[0] + PANE_GAP * 0.5 - DIVIDER_W * 0.5, main.pos[1], DIVIDER_W, main.size[1]);
            let (here, bench) = if panels.browser_on_right { (right, left) } else { (left, right) };
            let folded = level_panel::visible(app) && app.frame.widths.map_panel_collapsed;
            (Some(here), (!repository(app) && !folded).then_some(divider), Some(bench))
        }
    };
    Regions { here, divider, bench, main, drawer_row, drawer, drawer_edge }
}

/// The drawer's smallest height and the room it leaves above it.
const DRAWER_MIN: f32 = 80.0;
const DRAWER_ROOM: f32 = 160.0;

/// The open drawer's height in a space `above` points tall: the height the
/// user dragged it to, else 36 % of it, kept between [`DRAWER_MIN`] and
/// what leaves [`DRAWER_ROOM`] above.
fn drawer_height(app: &App, above: f32) -> f32 {
    let max = (above - DRAWER_ROOM).max(DRAWER_MIN);
    app.frame.widths.drawer.unwrap_or(above * 0.36).clamp(DRAWER_MIN, max).round()
}

pub(super) fn panel_index(app: &App) -> usize {
    usize::from(!repository(app))
}

fn active_drawer(app: &App) -> Option<Drawer> {
    if app.frame.home {
        return None;
    }
    app.frame.drawer
}

/// The workspace uses the repository layout when the global browser is
/// active or there is no map canvas to show.
fn repository(app: &App) -> bool {
    app.frame.repository || !(map_is_visible(app) || app.loaded_halo1().is_some())
}

pub(super) fn show_repository(app: &mut App) {
    app.frame.home = false;
    app.frame.repository = true;
    if !app.frame.chain.current().is_some_and(|link| {
        matches!(link.address, Address::Tag { .. }) && link.scope == frame::Scope::Everywhere
    }) {
        app.frame.chain.restore(None);
    }
}

/// The Map home: back to the open level, on the tool it was left on. The
/// scenario's own tag editor (its Fields) gives way to the level.
pub(super) fn show_map(app: &mut App) {
    let tab = app.level_tab().unwrap_or_default();
    if !app.choose_level_tab(tab) {
        app.frame.home = false;
        app.frame.repository = false;
    }
}

/// Cmd+L (`toggle`) in a level: the map's tags. With one of its tags on
/// the Bench, the Map tags column beside it shows (Cmd+L hides it again);
/// else the Map home shows its **Map tags** tool (Cmd+L on it goes back to
/// the Outliner).
pub(super) fn show_map_tags(app: &mut App, toggle: bool) {
    use crate::app::level_tab::LevelTab;
    app.frame.home = false;
    app.frame.repository = false;
    if app.frame.chain.current().is_some_and(tag_head) {
        app.frame.tags_column_hidden = toggle && !app.frame.tags_column_hidden;
        return;
    }
    app.frame.tags_column_hidden = false;
    let next = if toggle && app.level_tab() == Some(LevelTab::Tags) { LevelTab::Outliner } else { LevelTab::Tags };
    app.choose_level_tab(next);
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

/// The Map tags column stands beside the Bench: a tag of the open level
/// (not its scenario) is in front, the column is not hidden, and the Bench
/// keeps 420 points for the tag beside it.
fn tags_column(app: &App, link: &frame::Link, r: Rect) -> bool {
    tag_head(link)
        && !repository(app)
        && app.session.is_open()
        && app.browsing().is_none()
        && !app.frame.tags_column_hidden
        && r.size[0] >= super::sidebar_tags::COLUMN_W + 420.0
}

fn tag_form(link: &frame::Link) -> bool {
    matches!(&link.address, Address::Tag { key, .. } if key.group.0 != *b"scnr")
        && (link.lens == "fields" || (link.lens == "primary" && NodeType::of(&link.address) == NodeType::TAG))
}

/// A tag heads with one head in every lens: the name and where it lives
/// with the asks at the right, then the lens tabs. A level's scenario is a
/// tag like any other in its tag lenses (Fields, Bytes, Live, Patches); its
/// `primary` lens is the level, the Map home.
fn tag_head(link: &frame::Link) -> bool {
    match &link.address {
        Address::Tag { key, .. } => key.group.0 != *b"scnr" || frame::TAG_LENSES.contains(&link.lens.as_str()),
        _ => false,
    }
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
    if let Some(l) = app.frame.chain.current() {
        return Bench::Link(l.clone());
    }
    if app.frame.repository {
        return Bench::Empty;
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

/// The tag's primary lens draws an editor of its own in `link_body`
/// (pixels, a wave, a pose, a stage, a model, text, a structure summary);
/// for every other type it is the field form.
fn own_primary(a: &Address) -> bool {
    let t = NodeType::of(a);
    let Address::Tag { key, .. } = a else { return true };
    t == NodeType::TEXT
        || t == NodeType::SOUND
        || t == NodeType::BITMAP
        || t == NodeType::ANIMATION
        || t == NodeType::HUD
        || t == NodeType::SCREEN
        || matches!(&key.group.0, b"sbsp" | b"hlmt" | b"mode")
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

/// A vertical splitter `DIVIDER_W` wide centred on `x`: the pointer's x
/// while it is dragged. Nothing is drawn at rest; hovered, a rule.
fn splitter(ui: &Ui, id: &str, x: f32, y: f32, h: f32) -> Option<f32> {
    let r = Rect::new(x - DIVIDER_W * 0.5, y, DIVIDER_W, h);
    let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
    let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
    let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
    pinned(ui.window(id), r, WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE)
        .build(|| {
            ui.invisible_button("##grip", r.size);
            let active = ui.is_item_active();
            if active || ui.is_item_hovered() {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
                ui.get_window_draw_list()
                    .add_line([x, y], [x, y + h], theme::DIM)
                    .thickness(2.0)
                    .build();
                ui.set_item_tooltip("Drag to resize");
            }
            (active && ui.is_mouse_dragging(MouseButton::Left)).then(|| ui.io().mouse_pos()[0])
        })
        .flatten()
}

/// The Map tags column's width beside a tag: the user's, within the room.
fn tags_column_w(app: &App, room: f32) -> f32 {
    use super::sidebar_tags::COLUMN_W;
    app.frame.widths.tags_column.unwrap_or(COLUMN_W).clamp(180.0, (room - 420.0).max(180.0))
}

/// The lenses of a link: the bench's own first, the tag's after it.
fn lenses(a: &Address) -> Vec<(&'static str, &'static str)> {
    let t = NodeType::of(a);
    match a {
        // A scenario is a tag in its tag lenses; the level it roots is
        // the Map home (`level_panel`), not a lens of the tag.
        Address::Tag { key, .. } if key.group.0 == *b"scnr" => {
            vec![("fields", "Fields"), ("bytes", "Bytes"), ("live", "Live"), ("patches", "Patches")]
        }
        Address::Tag { key, .. } if t == NodeType::TAG && key.group.0 == *b"weap" => vec![
            ("primary", "Fields"),
            ("vr", "VR poses"),
            ("bytes", "Bytes"),
            ("live", "Live"),
            ("patches", "Patches"),
        ],
        // A type with no body of its own in `link_body` (a sky, a light,
        // an effect, a shader) shows the field form as its primary lens:
        // one Fields tab, not two that draw the same form.
        Address::Tag { .. } if !own_primary(a) => {
            vec![("primary", "Fields"), ("bytes", "Bytes"), ("live", "Live"), ("patches", "Patches")]
        }
        Address::Tag { .. } => vec![
            ("primary", t.destination),
            ("fields", "Fields"),
            ("bytes", "Bytes"),
            ("live", "Live"),
            ("patches", "Patches"),
        ],
        Address::Other { kind, .. } if kind == "place" => {
            vec![("primary", "Place"), ("live", "Live"), ("patches", "Patches")]
        }
        Address::Other { kind, rest } if kind == "game" && crate::app::inspect::place_of(rest) != crate::app::inspect::Place::Other => {
            vec![("primary", "Face")]
        }
        Address::Other { kind, .. } if kind == "game" => {
            vec![("primary", "Session"), ("passes", "Render"), ("live", "Objects")]
        }
        Address::Other { kind, .. } if kind == "cine" => vec![("primary", "Timeline"), ("live", "Live")],
        Address::Other { kind, .. } if kind == "hud" || kind == "screen" => {
            vec![("primary", t.destination), ("live", "Live"), ("patches", "Patches")]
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

/// One hop along the chain from the bench in front.
pub(super) fn hop(app: &mut App, a: Address) {
    hop_lens(app, a, "primary");
}

/// Open `a` fresh: the chain becomes that one link (a pick in a list, Cmd+K,
/// Go to, a Problems row).
pub(super) fn open(app: &mut App, a: Address) {
    app.frame.home = false;
    let ask = app.frame.repository.then_some("repository");
    let scope = frame::scope_for(&app.frame.chain, app.loaded_map(), ask);
    app.frame.chain.open(frame::Link { address: a, lens: "primary".into(), selection: None, scope });
}

/// One hop along the chain, the bench open on `lens`.
pub(super) fn hop_lens(app: &mut App, a: Address, lens: &str) {
    app.frame.home = false;
    let ask = app.frame.repository.then_some("repository");
    let scope = frame::scope_for(&app.frame.chain, app.loaded_map(), ask);
    app.frame.chain.hop(frame::Link { address: a, lens: lens.into(), selection: None, scope });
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
        self.tags.follow_edit_scope(app);
        self.library.follow(app);
        self.frame_keys(ui, app);
        let r = regions(ui, app, top);
        let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
        // The panes sit PANE_GAP apart over one RULE rectangle, so every
        // gap between two of them is one hairline.
        let vp = ui.main_viewport();
        let (origin, extent) = (vp.work_pos(), vp.work_size());
        ui.get_background_draw_list()
            .add_rect(
                [origin[0], origin[1] + top],
                [origin[0] + extent[0], origin[1] + extent[1]],
                theme::RULE,
            )
            .filled(true)
            .build();
        if app.frame.home || self.first_start(app) {
            let _t = crate::perf::span("ui.first_start");
            let can_resume = app.frame.repository || bench_of(app) != Bench::Empty || !app.home_front();
            let window = pinned(ui.window("##first-start"), r.main, WindowFlags::empty());
            let exit = window.build(|| {
                super::workspace::first_start(ui, app, &mut self.workspace, &self.fonts, self.dialogs, actions, can_resume)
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
                    app.frame.repository = false;
                    let name = app.write_target_name();
                    app.frame.chain.restore(None);
                    hop(app, Address::Other { kind: "pkg".into(), rest: name });
                }
                Some(HomeExit::GameTypes) => {
                    self.workspace.home();
                    super::bar::open_game_types(app, actions, Action::OpenDoc(crate::app::Doc::Rules));
                }
                Some(HomeExit::Editor) => {
                    app.frame.home = false;
                    self.workspace.home();
                }
                None => {}
            }
        } else if full_width_editor(app) {
            self.bench(ui, app, gpu, r.main, actions);
        } else {
            if let Some(here) = r.here {
                let _t = crate::perf::span("ui.here");
                self.here(ui, app, gpu, here, actions);
            }
            if let Some(bench) = r.bench {
                let _t = crate::perf::span("ui.bench");
                if level_panel::visible(app) {
                    self.level_panel(ui, app, gpu, bench, actions);
                } else {
                    self.bench(ui, app, gpu, bench, actions);
                }
            }
            // After the panes, so its hit area is on top of both.
            if let Some(divider) = r.divider {
                self.divider(ui, app, divider);
            }
        }
        if !app.frame.home {
            let _t = crate::perf::span("ui.drawer");
            self.drawer(ui, app, gpu, r.drawer_row, r.drawer, actions);
            if let (Some(edge), Some(drawer)) = (r.drawer_edge, r.drawer) {
                self.drawer_edge(ui, app, edge, drawer.pos[1] + drawer.size[1]);
            }
        }
    }

    /// An empty editor without a session also starts at Home.
    fn first_start(&self, app: &App) -> bool {
        bench_of(app) == Bench::Empty
            && app.workspace_start_page()
            && app.home_front()
            && !app.frame.repository
            && !app.session.is_open()
            && app.loaded_halo1().is_none()
            && app.halo2_map_entries().is_empty()
    }

    /// ` steps the divider; Cmd+L shows the map's tags in a level and the
    /// Tags home outside one. Back and Forward (Cmd+[ and Cmd+], mouse
    /// buttons 4 and 5) are `ui::shortcuts`, through [`step`].
    fn frame_keys(&mut self, ui: &Ui, app: &mut App) {
        let io = ui.io();
        if io.want_text_input() || app.pairing.input.captured() {
            return;
        }
        let cmd = io.key_ctrl() || io.key_super();
        if !cmd && !app.frame.panels[panel_index(app)].locked && ui.is_key_pressed(Key::GraveAccent) {
            let next = crate::app::bench_share::split(app).next();
            crate::app::bench_share::set_user(app, next);
        }
        if cmd && ui.is_key_pressed(Key::L) {
            app.frame.home = false;
            if !repository(app) && app.session.is_open() {
                show_map_tags(app, true);
            } else {
                show_repository(app);
            }
        }
    }

    /// The scenario owns the viewport. The placement picker opens from its toolbar.
    fn here(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        if repository(app) {
            let window = pinned(ui.window("Library###here-library"), r, WindowFlags::empty());
            window.build(|| super::library::draw(ui, app, &mut self.library, "here", true, gpu, &mut self.map_list, actions));
        } else {
            let _t = crate::perf::span("ui.viewport");
            self.viewport_window(ui, app, gpu, r, actions);
        }
    }

    /// The divider between Here and the Bench: a click steps it and a drag
    /// stops at the nearest of 75, 50 and 20 %; beside the Map home's tool
    /// panel a drag sets the panel's width to the point.
    fn divider(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        let panels = app.frame.panels[panel_index(app)];
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        // Narrower than Dear ImGui's smallest window, which would cover
        // the Bench's left edge.
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, [0.0; 4]);
        let window = pinned(
            ui.window("##frame-divider"),
            r,
            WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
        );
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            let _disabled = ui.begin_disabled_with_cond(panels.locked);
            let clicked = ui.invisible_button("##divider", r.size);
            let hot = ui.is_item_hovered() || ui.is_item_active();
            #[cfg(all(target_os = "macos", feature = "rules-web"))]
            if ui.is_item_active() {
                super::rules_slot::obstruct("splitter");
            }
            let map_panel = level_panel::visible(app);
            if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                let vp = ui.main_viewport();
                let x = ui.io().mouse_pos()[0];
                if map_panel && !panels.browser_on_right {
                    // The Map home's tool panel has a width of its own.
                    level_panel::dragged(app, x, vp.work_pos()[0] + vp.work_size()[0]);
                } else {
                    let share = (x - vp.work_pos()[0]) / vp.work_size()[0].max(1.0);
                    let browser_share = if panels.browser_on_right { 1.0 - share } else { share };
                    crate::app::bench_share::set_user(app, Split::nearest(browser_share));
                }
            } else if clicked && !map_panel && ui.mouse_drag_delta(MouseButton::Left) == [0.0, 0.0] {
                let next = crate::app::bench_share::split(app).next();
                crate::app::bench_share::set_user(app, next);
            }
            if !panels.locked {
                if map_panel {
                    ui.set_item_tooltip("Drag to resize the tools; a tool's icon on the rail folds them away");
                } else {
                    ui.set_item_tooltip(format!(
                        "Viewport at {}% · Click or drag to resize",
                        crate::app::bench_share::split(app).percent()
                    ));
                }
            }
            // Nothing at rest: the gap under it is the rule.
            if hot {
                let x = r.pos[0] + r.size[0] * 0.5;
                ui.get_window_draw_list()
                    .add_line([x, r.pos[1]], [x, r.pos[1] + r.size[1]], theme::DIM)
                    .thickness(2.0)
                    .build();
            }
        });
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
        // A folder of the tree was clicked: its tags as a gallery, over
        // whatever the Bench held (docs/apps/studio/editor-tags.md, "The side").
        if repository(app) && bench != Bench::Tool {
            let front = app.side_front();
            if let Some(folder) = app.frame.side.settle(front.as_deref()).map(str::to_owned) {
                let window = pinned(ui.window("##tags-gallery"), r, WindowFlags::empty());
                window.build(|| self.tags_gallery(ui, app, gpu, &folder, actions));
                return;
            }
        }
        // One of the open level's tags: the Map tags column stands at the
        // Bench's left, so the next tag is one click away
        // (docs/apps/studio/frame.md, "Map tags column").
        let r = match &bench {
            Bench::Link(link) if tags_column(app, link, r) => {
                let (column, rest) = r.split_x(tags_column_w(app, r.size[0]));
                let window = pinned(ui.window("Scenario tags###bench-map-tags"), column, WindowFlags::empty());
                window.build(|| {
                    let _compact = theme::density(ui, theme::Density::Compact);
                    self.map_tags_column(ui, app);
                });
                let edge = column.pos[0] + column.size[0] + PANE_GAP * 0.5;
                if let Some(x) = splitter(ui, "##map-tags-splitter", edge, r.pos[1], r.size[1]) {
                    app.frame.widths.tags_column = Some((x - r.pos[0]).clamp(180.0, (r.size[0] - 420.0).max(180.0)));
                }
                rest
            }
            _ => r,
        };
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
            Bench::Link(l) if tag_head(l) => 2.0,
            Bench::Link(l) if scenario_head(l) => 1.0,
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
        let head_h = head_lines * line + if tight { 0.0 } else { 8.0 };
        let (head, body) = r.cut_top(head_h);
        // The rows are laid out from the window's top edge: a top and
        // bottom padding would push the lens tabs down into the clip, and
        // their descenders (`y`, `p`) with them.
        let _pad = ui.push_style_var(StyleVar::WindowPadding([ui.clone_style().window_padding()[0], 0.0]));
        let window = pinned(ui.window("##bench-head"), head, WindowFlags::NO_SCROLLBAR);
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            self.bench_head(ui, app, &bench);
            // The head ends in a hairline at its bottom edge.
            let (x, y) = (head.pos[0], head.pos[1] + head.size[1] - 1.0);
            ui.get_window_draw_list()
                .add_line([x, y + 0.5], [x + head.size[0], y + 0.5], theme::RULE)
                .build();
        });
        self.bench_body(ui, app, gpu, &bench, body, actions);
    }

    fn bench_head(&mut self, ui: &Ui, app: &mut App, bench: &Bench) {
        match bench {
            Bench::Empty => {}
            Bench::Level => {}
            Bench::Link(l) => {
                if matches!(&l.address, Address::Other { kind, .. } if kind == "text") {
                    let _title = ui.push_font(self.fonts.title);
                    ui.text("Text");
                    return;
                }
                if matches!(&l.address, Address::Other { kind, .. } if kind == "font") {
                    let _title = ui.push_font(self.fonts.title);
                    ui.text("Fonts");
                    return;
                }
                if tag_head(l) {
                    self.tag_head_rows(ui, app, l);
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
        let centred = ((HEAD_ROW - ui.frame_height()) * 0.5).round();
        let text_y = ((HEAD_ROW - ui.text_line_height()) * 0.5).round();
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

    /// The tag head, the same in every lens. Row A: Back and Forward, the
    /// link the Back button returns to, the name (16 pt semibold) with its
    /// type chip and, at the right, the way back to the map, New from this
    /// and Bring into. Row B is the lens tabs. Where edits go is the body's
    /// first row (`tags::edit_line`).
    fn tag_head_rows(&mut self, ui: &Ui, app: &mut App, l: &frame::Link) {
        let Address::Tag { key, .. } = &l.address else { return };
        let here = app.loaded_map().map(str::to_owned);
        let name = frame::display_name(&l.address, here.as_deref());
        let tag = ::workspace::edits::key_text(key);
        let asks = bring_width(ui);
        let width = ui.content_region_avail()[0];
        let pad = 8.0;
        // Row A.
        let (x0, y0) = (ui.cursor_pos()[0], ui.cursor_pos()[1]);
        let centred = ((HEAD_ROW - ui.frame_height()) * 0.5).round();
        let text_y = y0 + ((HEAD_ROW - ui.text_line_height()) * 0.5).round();
        // Back and Forward through the tags visited.
        let square = ((HEAD_ROW - theme::control_h()) * 0.5).round();
        ui.set_cursor_pos([x0, y0 + square]);
        for (id, tip, forward, dir) in [
            ("bench-back", "Back to the tag before (Cmd+[, mouse button 4)", false, theme::Chevron::Left),
            ("bench-forward", "Forward (Cmd+], mouse button 5)", true, theme::Chevron::Right),
        ] {
            let off = ui.begin_disabled_with_cond(!can_step(app, forward));
            if theme::chevron_button(ui, id, tip, dir) {
                step(app, forward);
            }
            off.end();
            ui.same_line_with_spacing(0.0, 2.0);
        }
        let mut x = ui.cursor_pos()[0] + 4.0;
        // The way back to the map, left of the two asks.
        let back = match (app.browsing().map(str::to_owned), &here) {
            (Some(map), _) => Some((format!("Open {map}"), format!("Open {map} in the World, to see and edit it"), Some(map))),
            (None, Some(map)) if app.session.is_open() => {
                Some((format!("Back to {map}"), format!("Back to {map}'s World and its tools"), None))
            }
            _ => None,
        };
        let back_w = back.as_ref().map_or(0.0, |(label, ..)| controls::button_width(ui, label) + pad);
        let right = asks + back_w;
        // The link behind this one names where Back goes.
        let behind = app.frame.chain.cursor.filter(|c| *c > 0).and_then(|c| app.frame.chain.links.get(c - 1)).cloned();
        if let Some(link) = &behind {
            let full = crate::app::crumbs::own_name(link, here.as_deref())
                .map_or_else(|| frame::display_name(&link.address, here.as_deref()), str::to_owned);
            let room = ((width - right - (x - x0)) * 0.3).max(0.0);
            let shown = controls::fit_text(ui, &full, room);
            if room > 40.0 {
                ui.set_cursor_pos([x, y0 + centred]);
                if controls::breadcrumb(ui, &shown, "bench-crumb-behind", false) {
                    step(app, false);
                }
                ui.set_item_tooltip(format!("Back to {full}"));
                controls::crumb_separator(ui);
                ui.same_line_with_spacing(0.0, 4.0);
                x = ui.cursor_pos()[0];
            }
        }
        let glyph = theme::type_glyph::tag(key.group);
        let glyph_w = ui.calc_text_size(glyph.0)[0] + 4.0;
        let group = tags::defs::fourcc_text(key.group);
        let kind = crate::app::kinds::group_word(key.group).unwrap_or(&group).to_owned();
        let type_w = theme::caption_width(ui, &kind) + 2.0 * theme::BADGE_PAD;
        // The name gives way to the type chip, down to 120 points.
        let lead = x - x0;
        let name_room = (width - lead - glyph_w - right - 2.0 * pad - type_w)
            .max(120.0)
            .min((width - lead - glyph_w - right - pad).max(0.0));
        ui.set_cursor_pos([x, text_y]);
        theme::type_glyph::lead(ui, glyph);
        {
            let _title = ui.push_font(self.fonts.title);
            ui.set_cursor_pos([x + glyph_w, y0 + ((HEAD_ROW - ui.text_line_height()) * 0.5).round()]);
            let shown = controls::fit_text(ui, &name, name_room);
            ui.text_colored(theme::TEXT, &shown);
        }
        // The whole path is the name's tooltip; the sheet's path row has it
        // with a copy button.
        ui.set_item_tooltip(format!("{name} · {}", key.path));
        // Then the type chip, while it fits.
        let used = lead + glyph_w + ui.item_rect_size()[0];
        if width - used - right - 2.0 * pad > type_w {
            ui.same_line_with_spacing(0.0, pad);
            ui.set_cursor_pos([ui.cursor_pos()[0], y0 + ((HEAD_ROW - 18.0) * 0.5).round()]);
            theme::badge(ui, theme::DIM, &kind);
            ui.set_item_tooltip(format!("{kind} ({group})"));
        }
        if let Some((label, tip, open)) = back {
            ui.set_cursor_pos([x0 + width - right, y0 + centred]);
            if controls::action(ui, &label, "bench-back-to-map") {
                match open {
                    Some(map) => app.dispatch(Action::SelectMap(map)),
                    None => show_map(app),
                }
            }
            ui.set_item_tooltip(tip);
        }
        // The two asks open popovers: the head keeps its two rows.
        ui.set_cursor_pos([x0 + width - asks, y0 + centred]);
        super::bring::strip(ui, app, &tag);
        // Row B.
        let lenses = lenses(&l.address);
        let labels: Vec<&str> = lenses.iter().map(|(_, label)| *label).collect();
        let on = lenses.iter().position(|(id, _)| l.lens == *id).unwrap_or(0);
        // The tabs are CONTROL_H tall, centred in row B: the text clears the
        // clip and the rule under the row.
        let tab_top = ((HEAD_ROW - theme::control_h()) * 0.5).round();
        ui.set_cursor_pos([x0, y0 + HEAD_ROW + tab_top]);
        if let Some(i) = inspector_views(ui, &labels, "lens", on)
            && let Some(c) = app.frame.chain.cursor
            && let Some(link) = app.frame.chain.links.get_mut(c)
        {
            link.lens = lenses[i].0.to_owned();
        }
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
                let open_one = window
                    .build(|| {
                        // The last level opened and the recent ones, when
                        // there are any (`ui/tags_side.rs`).
                        if self.tags_continue(ui, app, gpu, actions) {
                            return false;
                        }
                        if no_map {
                            theme::empty_state_action(
                                ui,
                                theme::icon::MAP,
                                "No scenario open",
                                "Open a scenario to see its level and tags.",
                                "Open a scenario\u{2026}",
                            )
                        } else {
                            theme::empty_state(
                                ui,
                                theme::icon::FILE,
                                "No tag open",
                                "Pick a tag in Tags to see its preview and fields.",
                            );
                            false
                        }
                    })
                    .unwrap_or(false);
                if open_one {
                    use crate::app::commands::menu_bar::WindowItem;
                    self.run_window_item(WindowItem::QuickOpen, app, actions);
                }
            }
            // The level outside the Map home's column (`level_panel`).
            Bench::Level => self.scenario_window(ui, app, gpu, r, actions),
            Bench::Link(l) => self.link_body(ui, app, gpu, l, r, actions),
            Bench::Tool => {}
        }
    }

    fn cinematic_request(&mut self, request: Option<super::cinematics::GameRequest>) {
        use crate::play::pair::Request;
        match request {
            Some(super::cinematics::GameRequest::Start) => self.play.play.request(Request::Play),
            None => {}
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
        match (&l.address, lens) {
            (_, "live") => self.live_window(ui, app, &l.address, r),
            (Address::Tag { .. }, "patches") | (Address::Other { .. }, "patches") => {
                // The field sheet's lenses are data: the compact density.
                let _dense = theme::density(ui, theme::Density::Compact);
                next(r);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
            }
            (Address::Tag { .. }, "bytes") => {
                let _dense = theme::density(ui, theme::Density::Compact);
                let window = pinned(ui.window(&self.keys.bytes), r, WindowFlags::empty());
                window.build(|| {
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
                let window = pinned(ui.window("Text###bench-text"), r, WindowFlags::empty());
                window.build(|| self.text.draw(ui, app, gpu, &mut self.map_list));
            }
            // The structure BSP's World lens is a summary; the form is Fields.
            (Address::Tag { key, .. }, "primary") if key.group.0 == *b"sbsp" => {
                let window = pinned(ui.window("Structure###bench-bsp"), r, WindowFlags::empty());
                window.build(|| {
                    super::bsp_summary::draw(ui, app, key, actions);
                    if controls::action(ui, "Edit geometry", "bsp-open-geometry") {
                        app.choose_level_tab(crate::app::level_tab::LevelTab::Geometry);
                    }
                    ui.set_item_tooltip("The Scenario home's Geometry tool: pick an area in the viewport and edit its mesh");
                });
            }
            (Address::Tag { .. }, "primary") if t == NodeType::SOUND => {
                next(r);
                super::sound::window(ui, app, gpu, &mut self.sound);
                // A looping sound's music editor (the sound editor draws
                // nothing for one).
                super::music::window(ui, app, &mut self.music);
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
            (Address::Tag { .. }, lens) if lens != "vr" => self.fields_window(ui, app, gpu, r, actions),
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
                let window = pinned(ui.window("Text###bench-text"), r, WindowFlags::empty());
                window.build(|| self.text.draw(ui, app, gpu, &mut self.map_list));
            }
            (Address::Other { kind, .. }, _) if kind == "font" => {
                let window = pinned(ui.window("Fonts###bench-fonts"), r, WindowFlags::empty());
                window.build(|| super::font_edit::draw(ui, app, gpu, &mut self.map_list));
            }
            (Address::Other { kind, rest }, _) if kind == "cine" && rest == "drafts" => {
                let window = pinned(ui.window("Cinematic drafts###bench-cinematic-drafts"), r, WindowFlags::empty());
                window.build(|| super::cinematic_drafts::draw(ui, app, actions));
            }
            (Address::Other { kind, .. }, _) if kind == "cine" => {
                app.sync_cinematics();
                let window = pinned(ui.window(&self.keys.cinematics), r, WindowFlags::empty());
                let request = window.build(|| super::cinematics::draw(ui, app, actions)).flatten();
                self.cinematic_request(request);
            }
            (Address::Other { kind, .. }, _) if kind == "pkg" || kind == "patch" => {
                let dialogs = self.dialogs;
                let window = pinned(ui.window("Packages###bench-packages"), r, WindowFlags::empty());
                window.build(|| {
                    super::package_bar::stack_screen(ui, app, dialogs, actions);
                    super::patches::section(ui, app);
                });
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
        window.build(|| self.scenario_panel(ui, app, gpu, actions));
    }

    /// The Fields lens: the tag's every field, Today's field panel.
    fn fields_window(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let key = self.keys.panels(self.scope).inspector.clone();
        // The field sheet is data: the compact density.
        let _dense = theme::density(ui, theme::Density::Compact);
        let window = pinned(ui.window(&key), r, WindowFlags::empty());
        window.build(|| {
            super::interact::panel(ui, super::interact::Panel::Fields);
            super::tags::fields(ui, app, &mut self.tags, &self.fonts, self.dialogs, gpu, &mut self.map_list, actions);
        });
    }

    /// The Place lens: the selected placement's position, rotation,
    /// variant and the rest, as the level's inspector drew them.
    fn place_window(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let key = self.keys.panels(self.scope).inspector.clone();
        let mut state = std::mem::take(&mut self.inspector);
        let _dense = theme::density(ui, theme::Density::Compact);
        let window = pinned(ui.window(&key), r, WindowFlags::empty());
        window.build(|| {
            super::interact::panel(ui, super::interact::Panel::Fields);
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
                    "No game paired. Start a round, or pair a running game, to see this tag's live objects.",
                );
            }
            Ok(v) => {
                ui.text_disabled("Read from the paired game");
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

    /// The level's scripts: the list over the source.
    fn scripts_bench(&mut self, ui: &Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
        let (list, source) = r.split_y(r.size[1] * 0.4);
        let dialogs = self.dialogs;
        let window = pinned(ui.window(&self.keys.scripts), list, WindowFlags::empty());
        window.build(|| {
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
        match (app.front_doc(), app.surface()) {
            (Some(Doc::Voice), _) => {
                next(r);
                super::voices::window(ui, app, &mut self.voices, self.dialogs);
            }
            (Some(Doc::Forge), _) => {
                let (variant, tools) = r.split_x(r.size[0] - side.size[0] - PANE_GAP);
                next(variant);
                super::forge_variant::window(ui, app, &mut self.forge_variant, actions);
                next(tools);
                self.forge_palette.draw(ui, app, gpu, &mut self.map_list);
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
            (Some(Doc::GameSetup), _) => self.game_setup_windows(ui, app, three, actions),
            (_, Surface::Playlists) => self.playlist_windows(ui, app, three, actions),
            (_, Surface::UiScreens) => self.ui_screen_windows(ui, app, gpu, three, actions),
            (_, Surface::Hud) => self.hud_windows(ui, app, gpu, three, actions),
            (_, Surface::Textures) => self.textures_windows(ui, app, gpu, three, actions),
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
        let _pad = ui.push_style_var(StyleVar::WindowPadding([theme::BAR_PAD_X, 0.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
        let window = pinned(
            ui.window("##drawer-row"),
            row,
            WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
        );
        window.build(|| {
            let _popups = theme::popup_padding(ui);
            let bottom = row.pos[1] + row.size[1];
            ui.get_window_draw_list()
                .add_rect([row.pos[0], bottom - 2.0], [row.pos[0] + row.size[0], bottom], theme::STATUS_STRIP)
                .filled(true)
                .build();
            // The row's top edge is one rule, as the footer above it has.
            ui.get_window_draw_list()
                .add_line([row.pos[0], row.pos[1] + 0.5], [row.pos[0] + row.size[0], row.pos[1] + 0.5], theme::RULE)
                .build();
            let y = (theme::DRAWER_ROW - ui.frame_height()) * 0.5;
            ui.set_cursor_pos([theme::BAR_PAD_X, y]);
            for (i, d) in Drawer::ALL.into_iter().enumerate() {
                if i > 0 {
                    ui.same_line_with_spacing(0.0, theme::SEGMENT_GAP);
                }
                let label = match d {
                    // The edits waiting for the game are jobs: work not done yet.
                    Drawer::Jobs => counted("Jobs", app.patch_view().rows.len()),
                    Drawer::Problems => counted("Problems", app.problems.rows.len()),
                    Drawer::Console => d.label().to_owned(),
                };
                let on = app.frame.drawer == Some(d);
                if controls::tab(ui, &label, &format!("drawer-{}", d.id()), on) {
                    app.frame.drawer = if on { None } else { Some(d) };
                }
            }
            // The Console's Debug filter sits with its tabs.
            if app.frame.drawer == Some(Drawer::Console) {
                ui.same_line_with_spacing(0.0, 12.0);
                controls::toggle(ui, "Debug", "log-debug", &mut self.log_debug);
            }
            // The status line's note, at the row's right, in the room the
            // tabs leave.
            let (alert, note) = self.drawer_note(app);
            ui.same_line();
            let _caption = ui.push_font(self.fonts.caption);
            let glyph = if alert { format!("{} ", theme::icon::ALERT) } else { String::new() };
            let left = ui.cursor_pos()[0] + 12.0;
            let room = row.size[0] - theme::BAR_PAD_X - left;
            let glyph_w = ui.calc_text_size(&glyph)[0];
            if room > glyph_w + 24.0 {
                let text = controls::fit_text(ui, &note, room - glyph_w);
                let w = ui.calc_text_size(&text)[0] + glyph_w;
                ui.set_cursor_pos([row.size[0] - theme::BAR_PAD_X - w, ((theme::DRAWER_ROW - ui.text_line_height()) * 0.5).round()]);
                if alert {
                    ui.text_colored(theme::TEXT, &glyph);
                    ui.same_line_with_spacing(0.0, 0.0);
                    ui.text(&text);
                } else {
                    controls::readout(ui, &text, None);
                }
                if text != note {
                    ui.set_item_tooltip(&note);
                }
            }
        });
        drop(_bg);
        drop(_pad);
        let (Some(r), Some(d)) = (body, active_drawer(app)) else {
            return;
        };
        match d {
            Drawer::Problems => {
                next(r);
                self.problems_window(ui, app, actions);
            }
            // The work waiting or running: the edits not yet in the game,
            // and the generation jobs beside them.
            Drawer::Jobs => {
                let (waiting, generate) = r.split_x(r.size[0] * 0.5);
                next(waiting);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
                let dialogs = self.dialogs;
                let window = pinned(ui.window("Generate###drawer-generate"), generate, WindowFlags::empty());
                window.build(|| super::image_gen::body(ui, app, dialogs, actions, &mut self.image_editor, gpu));
            }
            Drawer::Console => {
                let (log, console) = r.split_x(r.size[0] * 0.5);
                next(log);
                self.log_window(ui, app);
                next(console);
                let key = super::console::key(self.scope).clone();
                self.console.window(ui, app, self.scope, &key, &self.fonts);
            }
        }
    }

    /// The drawer row's note: whether it is an error, and the status, the
    /// hint or the extraction.
    fn drawer_note(&self, app: &App) -> (bool, String) {
        if let Some((frac, line)) = app.workspace.progress() {
            return (false, format!("{line}  {:.0} %", frac * 100.0));
        }
        match app.status() {
            // A path reads as its file name; the tooltip is the status itself.
            Some(editor_core::Status::Error(m)) => (true, super::console::short_paths(m)),
            Some(editor_core::Status::Info(m)) => (false, super::console::short_paths(m)),
            None => (false, self.hint.clone().unwrap_or_default()),
        }
    }
}

/// A drawer tab's label with its count, which is left off when there is none.
fn counted(label: &str, n: usize) -> String {
    if n == 0 { label.to_owned() } else { format!("{label} ({n})") }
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

pub(super) fn full_width_editor(app: &App) -> bool {
    match bench_of(app) {
        Bench::Tool => repository(app) || matches!(app.surface(), Surface::Package | Surface::UiScreens | Surface::Hud | Surface::Playlists | Surface::Textures),
        Bench::Link(link) => matches!(link.address, Address::Other { kind, rest } if kind == "pkg" || kind == "game" && rest == "vr" || crate::app::films::is_kind(&kind)),
        _ => false,
    }
}

#[cfg(test)]
mod place_tests {
    use super::place_facts;

    #[test]
    fn a_level_local_node_says_its_level_once() {
        assert_eq!(place_facts("this level", "level"), vec!["this level"]);
        assert_eq!(place_facts("3 maps", "disc"), vec!["3 maps", "disc"]);
        assert!(place_facts("not in the tree", "unknown").is_empty());
    }
}
