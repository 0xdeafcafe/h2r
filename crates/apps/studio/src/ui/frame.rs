//! The one frame (docs/apps/studio/frame.md): the global bar and the chain
//! row (`bar`), then **Here** and the **Bench** with one divider between
//! them (75, 50 or 20 % to Here), then the **Drawer**. Nothing docks or
//! moves: each part is a window pinned to its rectangle ([`pane`]), so the
//! window keeps one shape whatever is open.
//!
//! ```text
//! +----------------------------------------------------------+
//! | global bar: Studio, packages, writes to, the game        |
//! | chain: Here > link > link                                |
//! +---------------------------+-+----------------------------+
//! | HERE                      |||  BENCH: header, strip,     |
//! | World and Outline, or the ||| lenses, body, Links        |
//! | Library when no level     |||                            |
//! +---------------------------+-+----------------------------+
//! | drawer body (when a tab is open)                         |
//! | Library | Patches | Problems | Generate | Console   note |
//! +----------------------------------------------------------+
//! ```
use std::cell::Cell;

use dear_imgui_rs::{Condition, Key, MouseButton, StyleColor, StyleVar, Ui, Window, WindowFlags};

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
pub(crate) mod stage_lens;

/// The gap between two parts.
const GAP: f32 = 6.0;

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
        let w = w.clamp(1.0, (self.size[0] - GAP - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], w, self.size[1]),
            Rect::new(self.pos[0] + w + GAP, self.pos[1], self.size[0] - w - GAP, self.size[1]),
        )
    }

    /// `h` points on top, the rest after a gap below.
    fn split_y(self, h: f32) -> (Rect, Rect) {
        let h = h.clamp(1.0, (self.size[1] - GAP - 1.0).max(1.0));
        (
            Rect::new(self.pos[0], self.pos[1], self.size[0], h),
            Rect::new(self.pos[0], self.pos[1] + h + GAP, self.size[0], self.size[1] - h - GAP),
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
    here: Rect,
    divider: Rect,
    bench: Rect,
    /// Here and the Bench together (the first start's page).
    main: Rect,
    drawer_row: Rect,
    drawer: Option<Rect>,
}

fn regions(ui: &Ui, app: &App, top: f32) -> Regions {
    let vp = ui.main_viewport();
    let (pos, size) = (vp.work_pos(), vp.work_size());
    let all = Rect::new(pos[0], pos[1] + top, size[0], size[1] - top);
    let row_h = theme::BAR;
    let (above, drawer_row) = all.split_y(all.size[1] - row_h - GAP);
    let (main, drawer) = match app.frame.drawer {
        Some(_) => {
            let (m, d) = above.split_y(above.size[1] * 0.64);
            (m, Some(d))
        }
        None => (above, None),
    };
    // On the Repository the tree is the first of three columns, a fixed
    // share; the divider's steps are for a level's World.
    let share = app.frame.split.percent() as f32 / 100.0;
    let here_w = if repository(app) {
        (main.size[0] * 0.28).clamp(260.0, 440.0).round()
    } else {
        ((main.size[0] - GAP) * share).round()
    };
    let (here, rest) = main.split_x(here_w);
    let divider = Rect::new(here.pos[0] + here.size[0], main.pos[1], GAP, main.size[1]);
    Regions { here, divider, bench: rest, main, drawer_row, drawer }
}

/// Whether the frame is on the Repository: no level is open, so Here is the
/// tag tree.
fn repository(app: &App) -> bool {
    !(map_is_visible(app) || app.loaded_halo1().is_some())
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

fn bench_of(app: &App) -> Bench {
    if let Some(l) = app.frame.chain.current() {
        return Bench::Link(l.clone());
    }
    let tool = app.front_doc().is_some_and(frame::sync::off_chain)
        || matches!(
            app.surface(),
            Surface::Textures | Surface::Variants | Surface::Playlists | Surface::UiScreens | Surface::Hud
        ) && app.front_doc() != Some(Doc::Map);
    if tool {
        Bench::Tool
    } else if map_is_visible(app) || app.loaded_halo1().is_some() {
        Bench::Level
    } else {
        Bench::Empty
    }
}

/// The lenses of a link: the bench's own first, the tag's after it.
fn lenses(a: &Address) -> Vec<(&'static str, &'static str)> {
    let t = NodeType::of(a);
    match a {
        // The level's way in (docs/apps/studio/frame.md, "Opening a
        // level"): the scenario's placements by kind, its scripts, its
        // cinematics, then the tag's own lenses.
        Address::Tag { key, .. } if key.group.0 == *b"scnr" => vec![
            ("primary", "Scenario"),
            ("scripts", "Scripts"),
            ("cinematics", "Cinematics"),
            ("fields", "Fields"),
            ("bytes", "Bytes"),
            ("live", "Live"),
            ("patches", "Patches"),
        ],
        Address::Tag { key, .. } if t == NodeType::TAG && key.group.0 == *b"weap" => vec![
            ("primary", "Fields"),
            ("vr", "VR poses"),
            ("bytes", "Bytes"),
            ("live", "Live"),
            ("patches", "Patches"),
        ],
        Address::Tag { .. } if t == NodeType::TAG => {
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
            vec![("primary", "Engine"), ("passes", "Render"), ("live", "Objects")]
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

/// The level's lenses at Here.
const LEVEL_LENSES: [&str; 4] = ["Playtest", "Cinematics", "Scripts", "Live"];

/// A chip: the type's mark and the name in its colour, the destination
/// after it. Hovering it is what Space peeks; a click hops to it.
pub(super) fn chip(ui: &Ui, app: &mut App, a: &Address, id: &str) -> bool {
    let t = NodeType::of(a);
    let text = format!("[{}] {}", t.mark, frame::short_name(a));
    let clicked = theme::chip(ui, t.colour(), &text, id);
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

/// One hop along the chain, the bench open on `lens`.
pub(super) fn hop_lens(app: &mut App, a: Address, lens: &str) {
    let scope = frame::scope_for(&app.frame.chain, app.loaded_map(), None);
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
        self.library.follow(app);
        self.frame_keys(ui, app);
        let r = regions(ui, app, top);
        let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
        if self.first_start(app) {
            let _t = crate::perf::span("ui.first_start");
            let window = pinned(ui.window("##first-start"), r.main, WindowFlags::empty());
            window.build(|| {
                super::workspace::first_start(ui, app, &mut self.workspace, &self.fonts, self.dialogs, actions);
            });
        } else {
            {
                let _t = crate::perf::span("ui.here");
                self.here(ui, app, gpu, r.here, actions);
            }
            if !repository(app) {
                self.divider(ui, app, r.divider);
            }
            let _t = crate::perf::span("ui.bench");
            self.bench(ui, app, gpu, r.bench, actions);
        }
        let _t = crate::perf::span("ui.drawer");
        self.drawer(ui, app, gpu, r.drawer_row, r.drawer, actions);
    }

    /// The first start shows until the store is filled or a source opens.
    /// The first start fills Here and the Bench until there is a store, a
    /// source, or something asked for the Bench (a tool, a link).
    fn first_start(&self, app: &App) -> bool {
        bench_of(app) == Bench::Empty
            && app.workspace_start_page()
            && !self.workspace.dismissed()
            && !app.session.is_open()
            && app.loaded_halo1().is_none()
            && app.halo2_map_entries().is_empty()
    }

    /// ` steps the divider; Cmd+L opens and closes the Library.
    fn frame_keys(&mut self, ui: &Ui, app: &mut App) {
        let io = ui.io();
        if io.want_text_input() || app.pairing.input.captured() {
            return;
        }
        let cmd = io.key_ctrl() || io.key_super();
        if !cmd && ui.is_key_pressed(Key::GraveAccent) {
            app.frame.split = app.frame.split.next();
        }
        if cmd && ui.is_key_pressed(Key::L) {
            app.frame.drawer = match app.frame.drawer {
                Some(Drawer::Library) => None,
                _ => Some(Drawer::Library),
            };
        }
    }

    /// Here: the level's World and Outline, or the Library on the
    /// Repository.
    fn here(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        if repository(app) {
            let window = pinned(ui.window("Library###here-library"), r, WindowFlags::empty());
            window.build(|| super::library::draw(ui, app, &mut self.library, "here", true, actions));
            return;
        }
        // At 75 % the Outline sits beside the World; narrower, under it.
        let (world, outline) = if app.frame.split == Split::Wide {
            let (o, w) = r.split_x((r.size[0] * 0.24).clamp(160.0, 300.0));
            (w, o)
        } else {
            r.split_y(r.size[1] * 0.58)
        };
        {
            let _t = crate::perf::span("ui.outliner");
            self.outliner_window(ui, app, outline, actions);
        }
        let _t = crate::perf::span("ui.viewport");
        self.viewport_window(ui, app, gpu, world, actions);
    }

    /// The one divider: a click steps it, a drag stops at the nearest of
    /// 75, 50 and 20 %.
    fn divider(&mut self, ui: &Ui, app: &mut App, r: Rect) {
        let _pad = ui.push_style_var(StyleVar::WindowPadding([0.0, 0.0]));
        // Narrower than Dear ImGui's smallest window, which would cover
        // the Bench's left edge.
        let _min = ui.push_style_var(StyleVar::WindowMinSize([1.0, 1.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BG);
        let window = pinned(
            ui.window("##frame-divider"),
            r,
            WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
        );
        window.build(|| {
            ui.invisible_button("##divider", r.size);
            let hot = ui.is_item_hovered() || ui.is_item_active();
            if ui.is_item_active() && ui.is_mouse_dragging(MouseButton::Left) {
                let vp = ui.main_viewport();
                let share = (ui.io().mouse_pos()[0] - vp.work_pos()[0]) / vp.work_size()[0].max(1.0);
                app.frame.split = Split::nearest(share);
            } else if ui.is_item_deactivated() && !ui.is_mouse_dragging(MouseButton::Left) {
                app.frame.split = app.frame.split.next();
            }
            ui.set_item_tooltip(format!(
                "Here at {} %: click or ` for 75, 50, 20; drag to the nearest",
                app.frame.split.percent()
            ));
            let x = r.pos[0] + r.size[0] * 0.5;
            ui.get_window_draw_list()
                .add_line([x, r.pos[1]], [x, r.pos[1] + r.size[1]], if hot { theme::ACCENT } else { theme::RULE })
                .thickness(if hot { 2.0 } else { 1.0 })
                .build();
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
        let head_lines = match &bench {
            Bench::Link(l) if matches!(l.address, Address::Tag { .. }) => 3.0,
            Bench::Empty => 1.0,
            _ => 3.0,
        };
        let line = ui.frame_height_with_spacing();
        let head_h = head_lines * line + 12.0;
        let (head, body) = r.split_y(head_h);
        let window = pinned(ui.window("##bench-head"), head, WindowFlags::NO_SCROLLBAR);
        window.build(|| self.bench_head(ui, app, &bench));
        let (body, links) = match &bench {
            Bench::Link(l)
                if body.size[0] > if repository(app) { 480.0 } else { 720.0 }
                    && matches!(&l.address, Address::Tag { .. } | Address::Other { .. }) =>
            {
                let (b, k) = body.split_x(body.size[0] - if repository(app) { 300.0 } else { 250.0 });
                (b, Some((k, l.address.clone())))
            }
            _ => (body, None),
        };
        self.bench_body(ui, app, gpu, &bench, body, actions);
        if let Some((k, a)) = links {
            let window = pinned(ui.window("Links###bench-links"), k, WindowFlags::empty());
            window.build(|| self.links_column(ui, app, &a));
        }
    }

    fn bench_head(&mut self, ui: &Ui, app: &mut App, bench: &Bench) {
        match bench {
            Bench::Empty => {
                ui.text_disabled("Pick a tag in the tree: its fields are here, its links beside them.");
            }
            Bench::Level => {
                let map = crate::app::places::here_map(app).unwrap_or_default();
                controls::readout(ui, &format!("LEVEL  {map}"), Some(NodeType::LEVEL.colour()));
                ui.same_line();
                controls::readout(ui, "level-local: placements, cinematics, scripts", None);
                controls::readout(ui, &format!("EDITS GO TO  {}", app.write_target_name()), None);
                if let Some(i) = controls::segmented(ui, &LEVEL_LENSES, "level-lens", self.level_lens) {
                    self.level_lens = i;
                }
            }
            Bench::Link(l) => {
                let index = app.index().ok();
                let ix = index.as_deref();
                let t = NodeType::of(&l.address);
                let package = app.patch_package(None);
                let edited = match &l.address {
                    Address::Tag { key, .. } => app.edited_for(&::workspace::edits::key_text(key), &package),
                    _ => frame::Edited::default(),
                };
                let c = frame::chip_with(&l.address, ix, edited.changed_by(&package));
                let s = |k: &str| c[k].as_str().unwrap_or("").to_owned();
                let here = app.loaded_map().map(str::to_owned);
                let name = frame::display_name(&l.address, here.as_deref());
                // The level's chip is its name, not "[L] LEVEL" twice.
                let title = if t == NodeType::LEVEL || matches!(&l.address, Address::Tag { key, .. } if key.group.0 == *b"scnr") {
                    format!("LEVEL  {name}")
                } else {
                    format!("[{}] {}  {name}", t.mark, t.name.to_uppercase())
                };
                controls::readout(ui, &title, Some(t.colour()));
                // Where it reaches and comes from, when the Index knows;
                // "not in the tree" and "unknown" say nothing to a user.
                let place = place_facts(&s("reach_text"), &s("origin"));
                let place: Vec<&str> = place.iter().map(String::as_str).collect();
                if !place.is_empty() {
                    ui.same_line();
                    controls::readout(ui, &place.join("   "), None);
                }
                match frame::edit_strip_with(&l.address, ix, &l.scope, Some(&package), &edited) {
                    Some(strip) => {
                        let text = strip["text"].as_str().unwrap_or("").replace('\n', "  ");
                        let warn = (strip["level_scoped"] == true).then_some(theme::WARN);
                        controls::readout(ui, &text, warn);
                    }
                    None => match &l.scope {
                        frame::Scope::Level(m) => controls::readout(
                            ui,
                            &format!("level-local: {m} only   EDITS GO TO  {package}"),
                            Some(theme::WARN),
                        ),
                        frame::Scope::Everywhere => controls::readout(ui, &format!("EDITS GO TO  {package}"), None),
                    },
                }
                // New from this and Bring into are asks about a tag; a
                // level's scenario is the level, not a tag to copy.
                if let Address::Tag { key, .. } = &l.address
                    && key.group.0 != *b"scnr"
                {
                    super::bring::strip(ui, app, &::workspace::edits::key_text(key));
                }
                let cursor = app.frame.chain.cursor;
                let lenses = lenses(&l.address);
                let labels: Vec<&str> = lenses.iter().map(|(_, label)| *label).collect();
                let on = lenses.iter().position(|(id, _)| l.lens == *id).unwrap_or(0);
                if let Some(i) = controls::segmented(ui, &labels, "lens", on)
                    && let Some(c) = cursor
                    && let Some(link) = app.frame.chain.links.get_mut(c)
                {
                    link.lens = lenses[i].0.to_owned();
                }
            }
            Bench::Tool => {}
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
                window.build(|| {
                    ui.text_disabled("No tag selected.");
                });
            }
            // A volume, a surface or a nav pick has no chain link: the
            // level's inspector shows it in the Bench over the lenses.
            Bench::Level
                if app.session.selected_volume().is_some()
                    || app.session.selected_surface().is_some()
                    || app.session.selected_nav().is_some() =>
            {
                self.place_window(ui, app, gpu, r, actions)
            }
            Bench::Level => match LEVEL_LENSES[self.level_lens.min(LEVEL_LENSES.len() - 1)] {
                "Playtest" => {
                    let window = pinned(ui.window(&self.keys.playtest), r, WindowFlags::empty());
                    window.build(|| super::playtest::draw(ui, app, &mut self.playtest_ui, actions));
                }
                "Cinematics" => {
                    app.sync_cinematics();
                    let window = pinned(ui.window(&self.keys.cinematics), r, WindowFlags::empty());
                    let request = window.build(|| super::cinematics::draw(ui, app, actions)).flatten();
                    self.cinematic_request(request);
                }
                "Scripts" => self.scripts_bench(ui, app, r, actions),
                _ => {
                    let map = crate::app::places::here_map(app).unwrap_or_default();
                    self.live_window(ui, app, &Address::Map(map), r);
                }
            },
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
                next(r);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
            }
            (Address::Tag { .. }, "bytes") => {
                let window = pinned(ui.window(&self.keys.bytes), r, WindowFlags::empty());
                window.build(|| {
                    super::tags::hex(ui, app, &self.tags, &self.fonts, gpu, &mut self.map_list, actions);
                });
            }
            // A volume, a surface or a nav pick has no chain link: the
            // level's inspector shows it over the scenario's lens.
            (Address::Tag { key, .. }, "primary")
                if key.group.0 == *b"scnr"
                    && (app.session.selected_volume().is_some()
                        || app.session.selected_surface().is_some()
                        || app.session.selected_nav().is_some()) =>
            {
                self.place_window(ui, app, gpu, r, actions)
            }
            (Address::Tag { key, .. }, "primary") if key.group.0 == *b"scnr" => self.scenario_window(ui, app, r, actions),
            (Address::Tag { key, .. }, "scripts") if key.group.0 == *b"scnr" => self.scripts_bench(ui, app, r, actions),
            (Address::Tag { key, .. }, "cinematics") if key.group.0 == *b"scnr" => {
                app.sync_cinematics();
                let window = pinned(ui.window(&self.keys.cinematics), r, WindowFlags::empty());
                let request = window.build(|| super::cinematics::draw(ui, app, actions)).flatten();
                self.cinematic_request(request);
            }
            (Address::Tag { .. }, "primary") if t == NodeType::SOUND => {
                next(r);
                super::sound::window(ui, app, gpu, &mut self.sound);
            }
            (Address::Tag { key, .. }, "primary") if t == NodeType::BITMAP => {
                let tag = ::workspace::edits::key_text(key);
                let window = pinned(ui.window("Pixels###bench-pixels"), r, WindowFlags::empty());
                window.build(|| super::pixels::draw(ui, app, &tag));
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
            (Address::Tag { .. }, lens) if lens != "vr" => self.fields_window(ui, app, gpu, r, actions),
            (Address::Other { kind, .. }, _) if kind == "place" => self.place_window(ui, app, gpu, r, actions),
            (Address::Other { kind, rest }, "primary") if kind == "brush" => brush_lens::window(ui, app, r, rest),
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
                window.build(|| self.play.vr_lens(ui, app, gpu));
            }
            (Address::Other { kind, .. }, "primary") if kind == "game" => {
                let window = pinned(ui.window(&self.keys.bench), r, WindowFlags::empty());
                window.build(|| super::bench::draw(ui, app));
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

    /// The scenario's own lens: what the Outline does not say. Spawns and
    /// objectives in a line, the scripts and cinematics counts, the
    /// level's size and its BSPs; each row opens its thing (the Outline
    /// already lists every placement by kind).
    fn scenario_window(&mut self, ui: &Ui, app: &mut App, r: Rect, actions: &mut Vec<Action>) {
        use scenario_edit::BlockKind;
        let window = pinned(ui.window("Scenario###bench-scenario"), r, WindowFlags::empty());
        window.build(|| {
            let map = crate::app::places::here_map(app).unwrap_or_default();
            theme::section(ui, format!("SCENARIO  {map}: the whole level"));
            ui.text_wrapped("Click a placement in the picture or the Outline to open it; Back comes to the scenario.");
            // Read first: the rows below write to the app.
            let Some(s) = app.session.scenario() else {
                ui.text_disabled("The level's scenario is still reading");
                return;
            };
            let count = |kind: BlockKind| s.blocks.iter().find(|b| b.def.kind == kind).map_or(0, |b| b.len());
            let starts = count(BlockKind::StartingLocations);
            let flags = count(BlockKind::NetgameFlags);
            let equipment = count(BlockKind::NetgameEquipment);
            let loadout = count(BlockKind::StartingEquipment);
            let plural = |n: usize, one: &str, many: &str| format!("{n} {}", if n == 1 { one } else { many });
            let spawns = [
                (starts, "start location", "start locations"),
                (flags, "netgame flag", "netgame flags"),
                (equipment, "netgame equipment", "netgame equipment"),
                (loadout, "starting equipment", "starting equipment"),
            ]
            .iter()
            .filter(|&&(n, ..)| n > 0)
            .map(|&(n, one, many)| plural(n, one, many))
            .collect::<Vec<_>>()
            .join(", ");
            let first_spawn = [BlockKind::StartingLocations, BlockKind::NetgameFlags, BlockKind::NetgameEquipment, BlockKind::StartingEquipment]
                .into_iter()
                .find(|k| count(*k) > 0);
            app.sync_cinematics();
            let scripts = app
                .scripts_loaded()
                .ok()
                .map(|l| l.entries.iter().filter(|e| e.kind != "global").count());
            let cinematics = match &app.cinematics.rows {
                Some(Ok(rows)) => Some(rows.len()),
                _ => None,
            };
            let groups = app.bsp_groups();
            let geoms = app.bsp_geoms();
            let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
            for g in geoms.iter().filter(|g| !g.is_empty()) {
                for k in 0..3 {
                    lo[k] = lo[k].min(g.min[k]);
                    hi[k] = hi[k].max(g.max[k]);
                }
            }
            let size = (lo[0] <= hi[0]).then(|| [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]);

            let mut open_lens = None;
            let row = |ui: &Ui, id: &str, label: &str, value: &str, enabled: bool| -> bool {
                ui.table_next_row();
                ui.table_next_column();
                let _off = ui.begin_disabled_with_cond(!enabled);
                let clicked = ui.selectable_config(format!("{label}###scn-{id}")).build();
                ui.table_next_column();
                ui.text_disabled(value);
                clicked && enabled
            };
            if let Some(_t) = ui.begin_table("##scenario-rows", 2) {
                let none = "none placed";
                if row(ui, "spawns", "Spawns and objectives", if spawns.is_empty() { none } else { &spawns }, first_spawn.is_some())
                    && let Some(kind) = first_spawn
                {
                    actions.push(Action::Select(Some((kind, 0))));
                }
                let text = scripts.map_or("still reading".to_owned(), |n| plural(n, "script", "scripts"));
                if row(ui, "scripts", "Scripts", &text, scripts.is_some_and(|n| n > 0)) {
                    open_lens = Some("scripts");
                }
                let text = cinematics.map_or("still reading".to_owned(), |n| plural(n, "cinematic", "cinematics"));
                if row(ui, "cinematics", "Cinematics", &text, cinematics.is_some_and(|n| n > 0)) {
                    open_lens = Some("cinematics");
                }
                let text = size.map_or("not read yet".to_owned(), |d| format!("{:.0} x {:.0} x {:.0} units", d[0], d[1], d[2]));
                if row(ui, "size", "Size", &text, size.is_some()) {
                    actions.push(Action::FrameAll);
                }
                for (i, g) in groups.iter().enumerate() {
                    let first = g.clusters.first().or(g.instances.first()).map(|a| a.target);
                    let faces = geometry_edit::areas::faces_label(g.faces());
                    if row(ui, &format!("bsp-{i}"), &g.label, &faces, first.is_some())
                        && let Some(t) = first
                    {
                        actions.push(Action::Area(crate::app::bsp_areas::AreaAction::Select(Some(t))));
                    }
                }
            }
            if let Some(lens) = open_lens
                && let Some(c) = app.frame.chain.cursor
                && let Some(link) = app.frame.chain.links.get_mut(c)
            {
                link.lens = lens.to_owned();
            }
        });
    }

    /// The Fields lens: the tag's every field, Today's field panel.
    fn fields_window(&mut self, ui: &Ui, app: &mut App, gpu: &mut Gpu<'_>, r: Rect, actions: &mut Vec<Action>) {
        let key = self.keys.panels(self.scope).inspector.clone();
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
        let window = pinned(ui.window(&key), r, WindowFlags::empty());
        window.build(|| {
            super::interact::panel(ui, super::interact::Panel::Fields);
            if let Some(view) = app.halo1_view() {
                self.halo1_inspector(ui, app, view, actions);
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
        let window = pinned(ui.window("Live###bench-live"), r, WindowFlags::empty());
        window.build(|| {
            ui.text_disabled("LIVE  read from the paired game's stream");
            match live {
                Ok(v) => {
                    if let Some(note) = v["note"].as_str() {
                        ui.text_wrapped(note);
                    }
                    if let Some(needs) = v["needs"].as_str() {
                        ui.text_disabled(format!("needs: {needs}"));
                    }
                    if let Some(s) = v.get("summary").filter(|s| !s.is_null()) {
                        ui.text(format!("players {}", s["players"]));
                        ui.text_disabled(format!("{}", s["by_type"]));
                    }
                    ui.text(format!("{} live objects", v["count"].as_u64().unwrap_or(0)));
                    for o in v["objects"].as_array().into_iter().flatten().take(64) {
                        ui.text(format!(
                            "{}  {}  at {}",
                            o["kind"].as_str().unwrap_or(""),
                            o["tag"].as_str().unwrap_or(""),
                            o["position"]
                        ));
                    }
                }
                Err(e) => ui.text_disabled(e),
            }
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
    fn links_column(&mut self, ui: &Ui, app: &mut App, a: &Address) {
        if self.links.as_ref().is_none_or(|(at, _)| at != a) {
            self.links = Some((a.clone(), crate::api::bench::links_up_to(app, a, 40)));
        }
        theme::section(ui, "LINKS");
        let Some((_, Some(column))) = self.links.clone() else {
            ui.text_disabled("The Index is still building");
            return;
        };
        let mut to = None;
        let groups = column["groups"].as_array().cloned().unwrap_or_default();
        if groups.is_empty() {
            ui.text_disabled("No links");
        }
        for (g, group) in groups.iter().enumerate() {
            ui.text_disabled(format!(
                "{}  {}",
                group["edge"].as_str().unwrap_or(""),
                group["count"].as_u64().unwrap_or(0)
            ));
            for (i, item) in group["items"].as_array().into_iter().flatten().enumerate() {
                let Some(address) = item["address"].as_str().and_then(|s| Address::parse(s).ok()) else {
                    continue;
                };
                if chip(ui, app, &address, &format!("link-{g}-{i}")) {
                    to = Some(address);
                }
                ui.same_line();
                ui.text_disabled(format!(
                    "> {}  {}",
                    item["destination"].as_str().unwrap_or(""),
                    item["reach_text"].as_str().unwrap_or("")
                ));
            }
        }
        if let Some(a) = to {
            hop(app, a);
        }
    }

    /// A document with no address: today's editor in its list, centre and
    /// inspector, pinned in the Bench.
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
                let (variant, tools) = r.split_x(r.size[0] - side.size[0] - GAP);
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
            (_, Surface::Variants) | (Some(Doc::Rules), _) => self.variant_windows(ui, app, three, actions),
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
        let _pad = ui.push_style_var(StyleVar::WindowPadding([10.0, 0.0]));
        let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
        let window = pinned(
            ui.window("##drawer-row"),
            row,
            WindowFlags::NO_SCROLLBAR | WindowFlags::NO_SCROLL_WITH_MOUSE,
        );
        window.build(|| {
            let y = (theme::BAR - ui.frame_height()) * 0.5;
            ui.set_cursor_pos([10.0, y]);
            for (i, d) in Drawer::ALL.into_iter().enumerate() {
                if i > 0 {
                    ui.same_line_with_spacing(0.0, 2.0);
                }
                let label = match d {
                    // "All": the Bench's Patches lens is one node's.
                    Drawer::Patches => format!("All patches ({})", app.patch_view().rows.len()),
                    Drawer::Problems => format!("Problems ({})", app.problems.rows.len()),
                    _ => d.label().to_owned(),
                };
                let on = app.frame.drawer == Some(d);
                if controls::tab(ui, &label, &format!("drawer-{}", d.id()), on) {
                    app.frame.drawer = if on { None } else { Some(d) };
                }
            }
            // The status line's note, at the row's right.
            let note = self.drawer_note(app);
            let w = ui.calc_text_size(&note)[0];
            let x = row.size[0] - w - 12.0;
            ui.same_line();
            if x > ui.cursor_pos()[0] + 12.0 {
                ui.set_cursor_pos([x, y + 3.0]);
                controls::readout(ui, &note, None);
            }
        });
        drop(_bg);
        drop(_pad);
        let (Some(r), Some(d)) = (body, app.frame.drawer) else {
            return;
        };
        match d {
            Drawer::Library => {
                let window = pinned(ui.window("Library###drawer-library"), r, WindowFlags::empty());
                window.build(|| {
                    let repo = repository(app);
                    super::library::draw(ui, app, &mut self.library, "drawer", repo, actions)
                });
            }
            Drawer::Patches => {
                next(r);
                self.play.patches_window(ui, app, &self.keys.panels(self.scope).patches.clone());
            }
            Drawer::Problems => {
                next(r);
                self.problems_window(ui, app, actions);
            }
            Drawer::Generate => {
                let dialogs = self.dialogs;
                let window = pinned(ui.window("Generate###drawer-generate"), r, WindowFlags::empty());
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

    /// The drawer row's note: the status, the hint, the extraction.
    fn drawer_note(&self, app: &App) -> String {
        if let Some((frac, line)) = app.workspace.progress() {
            return format!("{line}  {:.0} %", frac * 100.0);
        }
        match app.status() {
            Some(editor_core::Status::Error(m)) => format!("{} {m}", theme::icon::ALERT),
            Some(editor_core::Status::Info(m)) => m.clone(),
            None => self.hint.clone().unwrap_or_default(),
        }
    }
}
