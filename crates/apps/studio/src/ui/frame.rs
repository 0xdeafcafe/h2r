//! Window navigation and the shell's frame. All documents and panes are
//! laid out by `ui::shell` (docs/apps/studio/frame.md).
use crate::ui::kit::words;
use dear_imgui_rs::{Key, StyleVar, Ui};

use super::{Studio, map_is_visible};
use crate::app::frame::{self, NodeType};
use crate::app::graph::Address;
use crate::app::shell::{Body, Page};
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::{bar, row::Table, tips};
use crate::viewport::Gpu;

pub(crate) mod docking;
pub(in crate::ui) mod level_panel;
pub(crate) mod rect;
mod tag_actions;
pub(in crate::ui) use tag_actions::ask_export;
mod tag_header;
mod tag_tabs;
pub(crate) use rect::{PANE, Rect, next, pane, pinned};
pub(crate) use tag_header::{delivery, foreign_game, issue_of, scope_json};
pub(crate) use tag_tabs::{live_mark, tabs_json};

/// The pitch of a head row, points.
#[inline(always)]
fn head_row() -> f32 {
    crate::ui::kit::tokens::size::toolbar()
}

/// Whether the Library's empty state is already in the document.
pub(super) fn bench_is_empty(app: &App) -> bool {
    app.frame.chain.current().is_none() && app.front_doc().is_none() && !map_is_visible(app)
}

/// No map canvas to show: no level is open.
fn repository(app: &App) -> bool {
    app.on_repository()
}

/// The Library shown on everything, its search focused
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

/// The Library shown on the open level's tags (View > Scenario tags), its
/// search focused.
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

/// The live rows with no game to read: what it starts for, or the button
/// that starts it.
fn no_game(ui: &Ui, app: &mut App) {
    use crate::play::need::{self, Need};
    if let Some(need) = need::waiting(app) {
        return super::states::loading_step(ui, need.reason());
    }
    if !need::can_wait(app, Need::Values) {
        return super::states::empty(ui, "Start or pair a game to inspect live objects.");
    }
    if super::states::empty_action(ui, "No game is running. Its live values are read from the game.", "Start the game")
        && let Err(why) = need::ask(app, Need::Values)
    {
        app.error(why);
    }
}

/// What the running game holds of `a`: `bench.live`'s rows, at the cursor.
pub(in crate::ui) fn live_rows(ui: &Ui, app: &mut App, a: &Address) {
    let v = match crate::api::bench::live_json(app, a) {
        Ok(v) if v["paired"] == false => return no_game(ui, app),
        Ok(v) => v,
        Err(why) => return words::muted(ui, why),
    };
    app.pairing.reads_game(std::time::Instant::now());
    if let Some(note) = v["note"].as_str() {
        words::wrapped(ui, note);
    }
    if let Some(needs) = v["needs"].as_str() {
        words::muted(ui, format!("Needs {needs}"));
    }
    if let Some(s) = v.get("summary").filter(|s| !s.is_null()) {
        words::body(ui, format!("{} players", s["players"]));
        words::muted(ui, format!("{}", s["by_type"]));
    }
    let objects = v["objects"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    if objects.is_empty() {
        words::muted(ui, "No live objects");
        return;
    }
    let Some(table) = Table::data(ui, "##live-objects", 3, [0.0; 2]) else { return };
    for name in ["Kind", "Tag", "Position"] {
        table.column(name, None);
    }
    table.head(&[]);
    for o in objects {
        table.row(0.0);
        table.next_cell();
        words::body(ui, o["kind"].as_str().unwrap_or(""));
        table.next_cell();
        words::body(ui, o["tag"].as_str().unwrap_or(""));
        table.next_cell();
        let at: Vec<String> = o["position"].as_array().map(|p| p.iter().map(|n| format!("{:.1}", n.as_f64().unwrap_or(0.0))).collect()).unwrap_or_default();
        words::body(ui, at.join(", "));
    }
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

/// The level: its scenario's link outside the tag lenses.
fn scenario_head(link: &frame::Link) -> bool {
    matches!(&link.address, Address::Tag { key, .. } if key.group.0 == *b"scnr") && !tag_head(link)
}

/// The explanation of each view on a tag's tabs.
pub(super) fn view_does(label: &str) -> &'static str {
    match label {
        "Tag data" => "Every field of the tag, to read and change",
        "Bytes" => "The tag as the raw bytes of its file",
        "Live" => "What the running game holds for it now",
        "Changes" => "What is changed and not saved, with each value before and after",
        "Wave" => "The sound's shape, to hear and cut it",
        "Music" => "The looping sound's tracks and when each plays",
        "Lines" => "Who says what, and the sound of each line",
        "Picture" => "The picture itself, and each smaller size of it",
        "Model" => "The model, to turn round and look at from any side",
        "Shader" => "The surface, on a ball or on the thing that wears it",
        "Animation" => "The model as it moves, clip by clip",
        "Scenario" => "The level: what is in it and where",
        "Weapon" | "Vehicle" | "Biped" => "The thing itself, on its model",
        "Effect" => "What the effect throws out, and when",
        "Sky" => "The sky as the level sees it",
        "HUD" | "Screen" => "The screen as the player sees it",
        "Strings" => "Each line of text, in every language",
        _ => "Its own page, where it is seen and changed",
    }
}

/// Back or Forward through open documents: along the chain's hops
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

/// The lenses of a link, as its tabs: a tag's are its kind tab
/// (`frame::kind_tab`), Tag data, Bytes, Live and
/// Changes (`frame::tag_tabs`); a raw resource's Bytes and Changes. A
/// kind tab's other views (`mouth`, `rig`, `vr`) are lenses inside it, not
/// tabs. **Changes** (`tags::changes`) is the account of what differs.
pub(super) fn lenses(a: &Address) -> Vec<(&'static str, &'static str)> {
    let kind = frame::kind_tab_of(a);
    frame::tag_tabs(a).into_iter().map(|(id, label)| {
        (kind.filter(|k| k.id == id).map_or(id, |k| k.lens), label)
    }).collect()
}

/// A chip pairs a coloured type glyph with a neutral name. Space peeks at its destination.
pub(super) fn chip(ui: &Ui, app: &mut App, a: &Address, id: &str) -> bool {
    let t = NodeType::of(a);
    let clicked = crate::ui::kit::button::inline::chip(ui, theme::type_glyph::address(a), &frame::short_name(a), id);
    if ui.is_item_hovered() {
        app.frame.hovered = Some(a.clone());
        tips::says(ui, format!("Opens in {}: Enter or a click; Space peeks", t.destination));
    }
    clicked
}

/// One hop along the chain from the current document, through the one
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
    /// The page in front and all that is round it, under the bar's rows
    /// (`ui::shell`).
    pub(super) fn frame_body(
        &mut self,
        ui: &Ui,
        app: &mut App,
        gpu: &mut Gpu<'_>,
        top: f32,
        actions: &mut Vec<Action>,
    ) {
        self.turn_to_half(ui, app);
        app.sync_bench();
        self.library.follow(app);
        self.frame_keys(ui, app);
        self.follow_destination(app, actions);
        app.sync_pages();
        if app.frame.panes.fresh && app.front_doc().is_some() {
            app.frame.panes.fresh = false;
            app.frame.drawer.get_or_insert(crate::app::frame::Drawer::Problems);
        }
        // On a page that does not start with it the Library stays until it
        // is closed, or a page that does comes in front.
        app.frame.library.asked &= !app.library_beside();
        if std::mem::take(&mut app.pairing.open_pending) {
            app.frame.drawer = Some(frame::Drawer::Patches);
        }
        // The page in front and the body it draws: the one description the
        // strip lights and `shell.tabs` answers (docs/apps/studio/frame.md,
        // "Pages and focus"). The body is drawn from it, never picked here.
        let page = app.front_page();
        let shown = app.page_body(page);
        let _rounding = ui.push_style_var(StyleVar::WindowRounding(theme::PANE_R));
        // The gaps between the panes are the window's own ground.
        let vp = ui.main_viewport();
        let (origin, extent) = (vp.work_pos(), vp.work_size());
        bar::window_ground(ui, [origin[0], origin[1] + top], [origin[0] + extent[0], origin[1] + extent[1]]);
        // The Cinematic looks through a shot with the level's own camera: it
        // goes back before anything else is seen with it. Its voices stop.
        if page != Page::Cinematics {
            super::screens::cinematic::away(app, &mut self.viewport.camera);
        }
        // The Skybox stands in the level to look at its sky the same way.
        if page != Page::Sky {
            super::screens::skybox::rest(app, &mut self.viewport.camera);
        }
        app.frame.dock_seen.clear();
        let r = Rect::new(origin[0], origin[1] + top, extent[0], extent[1] - top);
        self.page_frame(ui, app, gpu, page, r, actions);
        app.frame.body_drawn = Some(shown.id());
        app.check_body(page, shown);
        // A tab picked changes the page in front, so it waits until the
        // page is drawn and checked.
        super::shell::doc_tabs::answer(&mut self.shell, app, actions);
    }

    /// Cmd+L visits the Library. The key that cycled the side divider
    /// folds and restores the shell panes without changing their widths.
    fn frame_keys(&mut self, ui: &Ui, app: &mut App) {
        let io = ui.io();
        let cmd = io.key_ctrl() || io.key_super();
        // Cmd+L also works while typing in the Library's search.
        if cmd && !io.key_shift() && !io.key_alt() && ui.is_key_pressed_with_repeat(Key::L, false) && !app.pairing.input.captured() {
            app.library_key();
            if !app.frame.library.focus {
                crate::ui::kit::pane::window::release_focus();
            }
            return;
        }
        if io.want_text_input() || app.pairing.input.captured() {
            return;
        }
        if !cmd && !app.frame.panel.locked && ui.is_key_pressed(Key::GraveAccent) {
            self.shell.go(super::shell::Go::Fold);
        }
    }
}

pub(super) fn cinematics_in_front(app: &App) -> bool {
    app.front_page() == Page::Cinematics
}

/// The page in front has the whole width, with no dock: the level's
/// scripts or cinematics, a full-width editor or a page of its own
/// ([`App::page_body`]).
pub(super) fn full_width_editor(app: &App) -> bool {
    matches!(app.page_body(app.front_page()), Body::Scripts | Body::Cinematics | Body::Sky | Body::Bench | Body::Page(_))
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
    fn raw_level_and_its_read_only_tools_share_the_world_layout() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else { return };
        let source = crate::app::map_cards_tests::Temp::new("reference-docks");
        let iso = source.0.join("halo1.iso");
        std::fs::write(&iso, h1_map::testing::campaign_disc()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        app.dispatch(Action::OpenSource(iso));
        app.dispatch(Action::SelectHalo1Map("bloodgulch".into()));
        h.frames(&mut app, 4).unwrap();
        assert_eq!(app.front_page(), Page::World);
        assert_eq!(app.frame.panes.screen, "world");
        h.scene.find("win:###screen-reference-level").unwrap();
        h.scene.find("win:###pane-world-level").unwrap();
        h.scene.find("win:###pane-world-properties").unwrap();
        h.step(&mut app, &Step::Click("##reference-all".into(), Button::Left)).unwrap();
        for (command, pane) in [("geometry-tool", "geometry"), ("squad-tool", "characters"), ("cinematics", "camera-tracks")] {
            let d = crate::app::commands::catalogue::get(command);
            app.dispatch(crate::app::commands::catalogue::action(&app, d).unwrap());
            h.frames(&mut app, 3).unwrap();
            assert!(app.frame.panes.rect(pane).is_some(), "{pane}");
            assert!(app.frame.panes.rect("level").is_some());
            assert_eq!(app.loaded_halo1(), Some("bloodgulch"));
            assert!(!app.is_dirty());
        }
    }

    #[test]
    fn a_pick_follows_history_without_replacing_the_world() {
        use crate::app::graph::Address;
        use crate::app::panes::Place;

        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1280.0, 800.0], 1.0) else { return };
        let source = crate::app::map_cards_tests::Temp::new("pick-dock");
        let path = source.0.join("example.map");
        std::fs::write(&path, scenario_edit::fixture::fixture()).unwrap();
        let mut app = App::new();
        app.set_data_root(source.0.join("data"));
        app.dispatch(Action::OpenSource(path));
        h.frames(&mut app, 4).unwrap();
        let tool = app.world_tool();
        app.frame.panes.edit("world").dock("inspect", Place::Below, Place::Right);
        let face = Address::Other { kind: "game".into(), rest: "face/0/c0/0/0".into() };
        app.hop_to(face.clone(), "primary");
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.world_tool(), tool);
        assert_eq!(app.frame.panes.screen, "world");
        h.scene.find("win:###screen-world").unwrap();
        h.scene.find("win:###pane-world-inspect").unwrap();
        let object = crate::app::places::game_address(0xe0000002);
        app.hop_to(object.clone(), "primary");
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Objects));
        assert_eq!(app.frame.chain.current().unwrap().selection, Some(object.to_string()));
        assert!(app.frame.panes.rect("inspect").is_none());
        h.step(&mut app, &Step::Click("##studio-bar>##bar-back".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.frame.chain.current().unwrap().address, face);
        assert_eq!(app.front_page(), Page::World);
        assert!(app.frame.panes.rect("inspect").is_some());
        h.step(&mut app, &Step::Click("##studio-bar>##bar-forward".into(), Button::Left)).unwrap();
        h.frames(&mut app, 3).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Objects));
    }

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

        // VR over World: its own tab, lit, drawing its own document.
        app.dispatch(Action::OpenEngineVr);
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::Link(LinkPage::Vr));
        assert!(h.scene.find("##document-tabs>###page-vr").is_ok());
        agrees(&app, crate::app::shell::Body::Page(LinkPage::Vr).id());
        h.step(&mut app, &Step::Click("##document-tabs>###document-Map".into(), Button::Left)).unwrap();
        h.capture(&mut app, 2).unwrap();
        assert_eq!(app.front_page(), Page::World);
        assert!(h.scene.find("##document-tabs>###page-vr").is_ok(), "VR stays in the strip");
        agrees(&app, "dock");

        // The Engine pages, Devices and Games draw their own page, whatever the
        // dock shows or hides, and with no game paired say so.
        for link in [LinkPage::Session, LinkPage::Rendering, LinkPage::Objects, LinkPage::Profiler, LinkPage::Devices, LinkPage::Games, LinkPage::Pose, LinkPage::Extract] {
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
