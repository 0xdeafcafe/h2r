//! The fixed bar under the main menu (docs/apps/studio/frame.md): one row
//! holding Workspace, Content, Engine, Devices, Account, Package, command search
//! and the active game at the right edge.
//! Open document tabs sit in the strip below this bar.
//! Every control is one of `controls`' kinds
//! (docs/apps/studio/frame.md, "Controls").

use dear_imgui_rs::{Condition, StyleColor, StyleVar, Ui, WindowFlags};

use super::controls::{self, MenuItem, MenuRow};
use super::play::{LINK_POPUP, PlayUi};
use crate::app::commands::menu_bar::bar_item;
use crate::app::dock::{Panel, Preset};
use crate::app::{Action, App};
use crate::device_build::State;
use crate::play::pair::Request;
use crate::theme::{self, Fonts, icon};
use crate::update::Restart;

/// The window's padding at its left and right edges.
pub(super) const EDGE: f32 = theme::BAR_PAD_X;

pub(super) enum Command {
    /// The command bar: Go to anything.
    Find,
    Devices,
}

/// One row: the global bar and the chain row share it.
pub(super) const fn height() -> f32 {
    theme::BAR
}

/// What the Maps picker draws its cards with: its search and group, the
/// levels' pictures and the GPU they load on.
pub(super) struct LevelMenu<'a, 'g> {
    pub picker: &'a mut super::chain_row::LevelPicker,
    pub pictures: &'a mut super::map_list::MapListUi,
    pub gpu: &'a mut crate::viewport::Gpu<'g>,
}

/// Keep a way into the game controls when a load message would push
/// them out of the window. The launcher takes only the spare room.
fn bar_widths(available: f32, search: f32, game: f32, compact_game: f32) -> (f32, f32) {
    let limit = available - search;
    let link = if game <= limit { game } else if compact_game <= limit { compact_game } else { 0.0 };
    let room = available - link;
    let launcher = if room >= search + 80.0 { (room * 0.80).clamp(search + 80.0, 340.0) } else { search };
    (launcher, link)
}

fn device_status(state: State) -> (Option<&'static str>, [f32; 4]) {
    match state {
        State::Idle => (None, theme::DIM),
        State::Running => (Some("Running"), theme::ACCENT),
        State::Cancelling => (Some("Stopping"), theme::WARN),
        State::Succeeded => (Some("Done"), theme::OK),
        State::Failed => (Some("Failed"), theme::ERROR),
        State::Cancelled => (Some("Cancelled"), theme::DIM),
    }
}

#[cfg(test)]
mod layout_tests {
    use super::{State, bar_widths, device_status, theme};

    #[test]
    fn the_command_launcher_yields_to_the_game_menu() {
        assert_eq!(bar_widths(940., 60., 250., 75.), (340., 250.));
        assert_eq!(bar_widths(312., 60., 250., 75.), (60., 250.));
        assert_eq!(bar_widths(142., 60., 250., 75.), (60., 75.));
        for room in 60..1000 {
            let (launcher, link) = bar_widths(room as f32, 60., 250., 75.);
            assert!(launcher + link <= room as f32);
        }
    }

    #[test]
    fn device_build_badge_distinguishes_live_and_finished_jobs() {
        assert!(device_status(State::Idle).0.is_none());
        assert_eq!(device_status(State::Running).0, Some("Running"));
        assert_eq!(device_status(State::Cancelling).0, Some("Stopping"));
        assert_eq!(device_status(State::Succeeded), (Some("Done"), theme::OK));
        assert_eq!(device_status(State::Failed), (Some("Failed"), theme::ERROR));
        assert_eq!(device_status(State::Cancelled).0, Some("Cancelled"));
    }
}

/// Draw the global bar and its breadcrumbs.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    play: &mut PlayUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
    level: LevelMenu<'_, '_>,
) -> Option<Command> {
    let mut command = None;
    let vp = ui.main_viewport();
    let pos = vp.work_pos();
    let width = vp.work_size()[0];
    let bar_height = theme::BAR;
    ui.set_next_window_viewport(vp.id());
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_SCROLLBAR
        | WindowFlags::NO_SCROLL_WITH_MOUSE
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV_FOCUS;
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(0.0));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _padding = ui.push_style_var(StyleVar::WindowPadding([EDGE, 0.0]));
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
    ui.window("##studio-bar")
        .flags(flags)
        .position(pos, Condition::Always)
        .size([width, bar_height], Condition::Always)
        .build(|| {
            let _popups = theme::popup_padding(ui);
            // The bar's menus act as one: see `controls::Bar`.
            let _menus = controls::Bar::begin();
            let _font = ui.push_font(fonts.regular);
            let row = ((theme::BAR - theme::control_h()) * 0.5).round();

            // The link keeps the right edge.
            let view = play.play.displayed_link(app);
            let issue_label = view.issue_summary().map(|summary| {
                let headline = view.text
                    .strip_suffix(&format!(" · {summary}"))
                    .unwrap_or(&view.text);
                format!("{headline}\n{summary}")
            });
            let session_width = {
                let _font = issue_label.as_ref().map(|_| ui.push_font(fonts.caption));
                let label = issue_label.as_deref().unwrap_or(&view.text);
                controls::status_menu_width(ui, label)
            };
            let spacing = ui.clone_style().item_spacing()[0];
            let nav_width = spacing
                + controls::menu_width(ui, "Workspace")
                + controls::menu_width(ui, "Content")
                + controls::menu_width(ui, "Engine")
                + controls::menu_width(ui, &live_label(app))
                + super::package_bar::width(ui, app);
            // "Update ready", "Game out of date", "Restart needed": at the
            // link's left (`update::Update::bar_items`).
            let update_items = app.update.bar_items();
            let update_width: f32 = update_items
                .iter()
                .map(|item| controls::button_width(ui, item.label))
                .sum();
            let search_min = theme::search_button_width(ui);
            let compact_game = controls::status_menu_width(ui, "Game");
            let (badge, tint) = device_status(app.device_build.state);
            let device_glyph = Some((icon::PACKAGE, tint));
            let nav_room = width - 2.0 * EDGE - nav_width - update_width - spacing;
            let full_device_width = theme::document_tab_marked_width(ui, "Devices", device_glyph, badge) + spacing;
            let (device_word, device_badge, device_width) = if full_device_width + search_min + compact_game <= nav_room {
                ("Devices", badge, full_device_width)
            } else {
                ("", None, theme::document_tab_marked_width(ui, "", device_glyph, None) + spacing)
            };
            let nav_width = nav_width + device_width;
            let (search_w, link_w) = bar_widths(
                nav_room - device_width, search_min, session_width, compact_game,
            );
            ui.set_cursor_pos([EDGE, row]);
            workspace_menu(ui, app);
            ui.same_line();
            // The Maps row opens its picker under the Content button.
            let content_at = [ui.cursor_screen_pos()[0], pos[1] + bar_height + 2.0];
            content_menu(ui, app, actions);
            super::game_setup::modes_hub(ui, app, actions);
            if app.dialogs.take_want_if("scenarios", true) {
                ui.open_popup(super::chain_row::MAPS_POPUP);
            }
            super::chain_row::maps_popup(ui, app, level.picker, level.pictures, level.gpu, content_at);
            ui.same_line();
            engine_menu(ui, app, actions);
            ui.same_line();
            if controls::document_tab_marked(
                ui, device_word, "bar-devices", app.frame.home && app.frame.devices,
                device_glyph, device_badge, false,
            ) {
                command = Some(Command::Devices);
            }
            if let Some(status) = badge {
                ui.set_item_tooltip(format!("Devices: {status} · {}\nOpen the device log", app.device_build.command));
            } else {
                ui.set_item_tooltip("Devices: build, install and debug apps for Apple devices, Quest and Xbox");
            }
            ui.same_line();
            live_menu(ui, app, actions);
            super::package_bar::draw(ui, app, play, &view, dialogs, actions);
            let link_start = width - EDGE - link_w;
            // The package picker can open a dialog. Its last item then
            // belongs to a different window, so use the measured bar span.
            let after_menus = EDGE + nav_width;
            let max_x = link_start - update_width - spacing - search_w;
            let x = ((width - search_w) * 0.5).min(max_x).max(after_menus);
            ui.set_cursor_pos([x.round(), row]);
            if controls::search(ui, "bar-studio", "Find a tag, map or command (Cmd+K)", search_w) && command.is_none() {
                command = Some(Command::Find);
            }
            controls::bar_bottom_rule(ui);
            if link_w == 0.0 { return; }

            let mut restart = None;
            let mut x = link_start - update_width;
            for item in &update_items {
                ui.set_cursor_pos([x, row]);
                x += controls::button_width(ui, item.label);
                if controls::ghost(ui, item.label, &format!("update-{:?}", item.kind)) {
                    restart = Some(item.kind);
                }
                ui.set_item_tooltip(controls::tooltip(&item.tip));
            }
            match restart {
                Some(Restart::Studio) => actions.push(Action::RestartStudio),
                Some(Restart::Game) => {
                    play.play.request(Request::EndGame);
                    play.play.request(Request::StartOwn);
                }
                None => {}
            }

            let clicked = {
                let compact = link_w < session_width;
                let _font = issue_label.as_ref().filter(|_| !compact).map(|_| ui.push_font(fonts.caption));
                let label = if compact { "Game" } else { issue_label.as_deref().unwrap_or(&view.text) };
                let height = controls::status_menu_height(ui, label);
                ui.set_cursor_pos([link_start, ((theme::BAR - height) * 0.5).round()]);
                controls::status_menu(ui, view.tone, label, "link-pill", LINK_POPUP)
            };
            // The session menu holds the engine controls; the bench and patches are in the Engine menu.
            match &view.why {
                Some(why) => ui.set_item_tooltip(controls::tooltip(why)),
                None if link_w < session_width => ui.set_item_tooltip(&view.text),
                None => ui.set_item_tooltip("The engine link: controls, aim selection and sending edits"),
            }
            play.session_menu(ui, app, &view, clicked);
        });
    command
}

/// One of the bar's workspace commands (`menu_bar::BAR_ITEMS`) as a rich row,
/// keyed by its id.
fn bar_row(id: &'static str) -> MenuItem<&'static str> {
    let item = bar_item(id);
    MenuItem::new(id, format!("bar-{id}"), item.icon, item.title, item.explain)
}

/// What the Content menu holds, in the groups of
/// `menu_bar::CONTENT_GROUPS`: the scenario and what belongs to it, the
/// game types and modes (the Game types & modes window, then Firefight and
/// Siege, listed whatever is open, and Forge: the modes made on a map),
/// the rules and variants that work on any map, the library of strings,
/// fonts, films and tags, and the imports. Each row runs the command
/// `shell.menu` runs for its id.
fn content_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    use crate::app::Surface;
    use crate::app::game_setup::{MapMode, SetupAction};
    use crate::app::level_tab::LevelTab;
    use crate::ui::content_rows::Row;
    let mode_off = app.map_mode_blocker();
    let front_tool = (!app.frame.home && !app.frame.repository).then(|| app.level_tab()).flatten();
    let mode_row = |mode: MapMode, tab: LevelTab| {
        let row = bar_row(mode.word()).current(front_tool == Some(tab));
        match mode_off {
            // Still on: it opens the window that says how to get a map.
            Some(_) => MenuItem { explain: "Needs a multiplayer map: shows how to open one".into(), ..row }.row(),
            None => row.row(),
        }
    };
    let picked = controls::rich_menu(ui, "Content", "bar-content", "Scenarios, game setup, the library and imports: content for every scenario", || {
        let no_level = (!app.session.is_open()).then_some("Open a level first: it lists that level's tags");
        let no_sky = (!app.session.is_open()).then_some("Open a level first: its sky belongs to it");
        let no_water = app.water_off();
        let no_lightmaps = (!app.session.is_open()).then_some("Open a level first: its lightmaps belong to it");
        let no_forge = (!app.session.is_open()).then_some("Open a level first: Forge edits it as a map variant");
        let shown = |surface: Surface| !app.frame.home && app.surface() == surface;
        let new_map = MenuItem::new("new-map", "bar-new-map", icon::PLUS, "New map...", "Name a map, pick a starter and build it");
        vec![
            MenuRow::group("Scenario"),
            bar_row("maps").current(app.session.is_open() && !app.frame.home && !app.frame.repository).row(),
            new_map.row(),
            bar_row("map-tags").off(no_level).row(),
            bar_row("sky").off(no_sky).row(),
            bar_row("water").off(no_water.as_deref()).row(),
            bar_row("lightmaps").off(no_lightmaps).row(),
            MenuRow::group("Game types & modes"),
            bar_row("game-modes").current(app.game_setup.hub).row(),
            mode_row(MapMode::Firefight, LevelTab::Firefight),
            mode_row(MapMode::Siege, LevelTab::Siege),
            bar_row("forge").off(no_forge).row(),
            MenuRow::group("Rules & variants"),
            bar_row("rules-script").row(),
            bar_row("game-variants").row(),
            bar_row("playlists").current(shown(Surface::Playlists)).row(),
            bar_row("skulls").row(),
            bar_row("campaigns").row(),
            MenuRow::group("Library"),
            bar_row("tags").current(app.frame.repository && !app.frame.home).row(),
            bar_row("all").row(),
            bar_row("text").row(),
            bar_row("fonts").row(),
            bar_row("films").current(!app.frame.home && films_shown(app)).row(),
            bar_row("games").current(app.frame.home && !app.frame.devices).row(),
            MenuRow::group("Imports"),
            bar_row("imports").row(),
        ]
    });
    match picked {
        Some("maps") => {
            ui.open_popup(super::chain_row::MAPS_POPUP);
        }
        Some("new-map") => app.dialogs.new_map = Some(Default::default()),
        Some("games") => actions.push(Action::Row(Row::Games)),
        Some("all") => actions.push(Action::Row(Row::All)),
        Some("tags") => actions.push(Action::Row(Row::Tags)),
        Some("map-tags") => actions.push(Action::Row(Row::MapTags)),
        Some("text") => actions.push(Action::OpenText),
        Some("sky") => actions.push(Action::OpenSky),
        Some("water") => actions.push(Action::PlaceWater),
        Some("fonts") => actions.push(Action::OpenFonts),
        Some("lightmaps") => actions.push(Action::OpenLightmaps),
        Some("imports") => actions.push(Action::Row(Row::Imports)),
        Some("films") => actions.push(Action::OpenFilms),
        Some("rules-script") => actions.push(Action::Row(Row::RulesScript)),
        Some("forge") => actions.push(Action::OpenForge),
        Some("game-modes") => actions.push(Action::GameSetup(SetupAction::Hub(true))),
        Some("firefight") => actions.push(Action::GameSetup(SetupAction::OpenMode(MapMode::Firefight))),
        Some("siege") => actions.push(Action::GameSetup(SetupAction::OpenMode(MapMode::Siege))),
        Some("game-variants") => actions.push(Action::GameSetup(crate::app::game_setup::SetupAction::Page(
            crate::app::game_setup::SetupPage::Variants,
        ))),
        Some("skulls") => actions.push(Action::GameSetup(crate::app::game_setup::SetupAction::Page(
            crate::app::game_setup::SetupPage::Skulls,
        ))),
        Some("campaigns") => actions.push(Action::GameSetup(crate::app::game_setup::SetupAction::Page(
            crate::app::game_setup::SetupPage::Campaigns,
        ))),
        Some("playlists") => actions.push(Action::Row(Row::Playlists)),
        _ => {}
    }
}

/// Films & Screenshots is in front: its browser, player or viewer.
fn films_shown(app: &App) -> bool {
    matches!(
        app.frame.chain.current().map(|l| &l.address),
        Some(crate::app::graph::Address::Other { kind, .. }) if crate::app::films::is_kind(kind)
    )
}

/// What the Engine menu holds: the game's own parts and the views of the
/// running game.
fn engine_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    let picked = controls::rich_menu(ui, "Engine", "bar-engine", "VR, UI, HUD, rendering, simulations and benchmarking: the game's own parts", || {
        let no_level = (!app.session.is_open()).then_some("Open a level first: it is tested in one");
        vec![
            bar_row("engine-vr").row(),
            bar_row("engine-ui").row(),
            bar_row("engine-hud").row(),
            bar_row("engine-session").row(),
            bar_row("engine-rendering").row(),
            bar_row("engine-objects").row(),
            bar_row("engine-physics").off(no_level).row(),
            bar_row("map-review").off(no_level).row(),
            bar_row("engine-simulations").off(no_level).row(),
            bar_row("engine-benchmarking").off(no_level).row(),
            MenuRow::Rule,
            bar_row("engine-patches").off(no_level).row(),
        ]
    });
    use crate::ui::content_rows::Row;
    match picked {
        Some("engine-vr") => actions.push(Action::OpenEngineVr),
        // A page of its own: leave Home, the repository and the open link,
        // which would otherwise stay in front of it.
        Some("engine-ui") => open_game_types(app, actions, Action::SetTool(crate::app::ToolKind::UiScreens)),
        Some("engine-hud") => open_game_types(app, actions, Action::SetTool(crate::app::ToolKind::Hud)),
        Some("engine-session") => actions.push(Action::Row(Row::EngineSession)),
        Some("engine-rendering") => actions.push(Action::Row(Row::EngineRendering)),
        Some("engine-objects") => actions.push(Action::Row(Row::EngineObjects)),
        Some("engine-physics") => actions.push(Action::Row(Row::EnginePhysics)),
        Some("map-review") => actions.push(Action::Row(Row::MapReview)),
        Some("engine-simulations") => actions.push(Action::Row(Row::EngineSimulations)),
        Some("engine-benchmarking") => actions.push(Action::OpenEngineBench),
        Some("engine-patches") => actions.push(Action::Row(Row::EnginePatches)),
        _ => {}
    }
}

/// The Live menu's label: the signed-in gamertag, else "Account" (the
/// documents' Live tab already has "Live").
fn live_label(app: &App) -> String {
    app.shown_gamertag().map_or_else(|| "Account".to_owned(), str::to_owned)
}

/// The Studio's one Live account (docs/apps/studio/agent-api/agent-api.md, "Live
/// account"): the gamertag signed in, Sign out, or the gamertag and
/// sign-in code that sign in. The Forge window's **Sign in to Live** opens
/// it ([`crate::app::live_account::LiveAccount::open_menu`]).
fn live_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>) {
    const LIST: &str = "##bar-live-list";
    if std::mem::take(&mut app.live_account.open_menu) {
        ui.open_popup(LIST);
    }
    let label = live_label(app);
    let Some(_list) = controls::menu(ui, &label, "bar-live", "Your h2 Live account: sign in to put things in it") else {
        return;
    };
    let busy = app.live_account.busy().then_some("Live is busy with the last request");
    match app.shown_gamertag().map(str::to_owned) {
        Some(who) => {
            ui.text(format!("{} Signed in to Live as {who}", icon::USERS));
            if controls::action_off(ui, "Sign out", "bar-live-sign-out", busy) {
                actions.push(Action::Live(crate::app::live_account::LiveAction::SignOut));
            }
            ui.set_item_tooltip("Forget this sign-in on this Mac");
        }
        None => {
            ui.set_next_item_width(220.0);
            ui.input_text("##bar-live-gamertag", &mut app.live_account.gamertag_draft)
                .hint("Gamertag")
                .build();
            ui.set_next_item_width(220.0);
            ui.input_text("##bar-live-code", &mut app.live_account.code_draft)
                .hint("Sign-in code")
                .build();
            if controls::action_off(ui, "Sign in", "bar-live-sign-in", busy) {
                actions.push(Action::Live(crate::app::live_account::LiveAction::SignIn {
                    gamertag: app.live_account.gamertag_draft.clone(),
                    code: app.live_account.code_draft.clone(),
                }));
            }
            ui.set_item_tooltip("Sign in with your gamertag and its sign-in code");
        }
    }
    match &app.live_account.note {
        Some(Ok(line)) => ui.text_disabled(line),
        Some(Err(line)) => crate::ui::states::failed(ui, "Live did not take that", line),
        None => {}
    }
    // Codex, which makes the pictures: installed, signed in, the model.
    super::codex_menu::section(ui, app);
}

/// Leave Home, the repository and the level's link for a game type editor.
pub(super) fn open_game_types(app: &mut App, actions: &mut Vec<Action>, action: Action) {
    app.frame.home = false;
    app.frame.repository = false;
    app.frame.chain.restore(None);
    actions.push(action);
}

/// What the Workspace menu does.
#[derive(Clone, Copy)]
enum Pane {
    Home,
    ReturnToMap,
    Lock,
    Browser,
    Inspector,
    Dock,
    Reset,
    Preset(Preset),
    Panel(Panel),
}

/// The icon a panel's row of the Workspace menu has.
fn panel_icon(panel: Panel) -> &'static str {
    match panel {
        Panel::World => icon::MAP,
        Panel::Library => icon::TREE,
        Panel::Bench => icon::SLIDERS,
        Panel::Console => icon::TERMINAL,
        Panel::Problems => icon::ALERT,
        Panel::Jobs => icon::LOG,
        Panel::Imports => icon::PACKAGE,
        _ => icon::LAYERS,
    }
}

fn workspace_menu(ui: &Ui, app: &mut App) {
    let picked = controls::rich_menu(ui, "Workspace", "bar-workspace", "Home and the panes' layout", || {
        let mut rows: Vec<MenuRow<Pane>> = vec![
            MenuItem::new(Pane::Home, "workspace-home", icon::FOLDER_OPEN, "Home", "Your maps, packages and the disc's levels")
                .shortcut(crate::app::shortcuts::text(crate::app::shortcuts::Command::Home))
                .current(app.frame.home)
                .row(),
        ];
        if app.frame.repository
            && (crate::app::places::here_map(app).is_some() || app.loaded_halo1().is_some())
        {
            rows.push(
                MenuItem::new(Pane::ReturnToMap, "workspace-return", icon::MAP, "Return to scenario", "Back to the open level's scenario")
                    .row(),
            );
        }
        if app.frame.home || super::frame::full_width_editor(app) {
            return rows;
        }
        let index = super::frame::panel_index(app);
        let layout = &app.frame.panels[index];
        let dock = &app.frame.docks[index];
        let (browser, about, home) = if index == 0 {
            ("Tag browser", "Show the tag tree", Panel::Library)
        } else {
            ("Viewport", "Show the level's 3D view", Panel::World)
        };
        let locked = layout.locked.then_some("The layout is locked: unlock it first");
        let side = if dock.mirrored() { "left" } else { "right" };
        rows.extend([
            MenuRow::Rule,
            MenuRow::group("Layout"),
            MenuItem::new(Pane::Lock, "workspace-lock", icon::SHIELD, "Lock layout", "Keep the panels where they are")
                .checked(layout.locked)
                .row(),
            MenuItem::new(Pane::Browser, "workspace-browser", icon::TREE, browser, about)
                .checked(dock.is_open(home))
                .off(locked)
                .row(),
            MenuItem::new(Pane::Inspector, "workspace-inspector", icon::SLIDERS, "Inspector", "Show the selection's fields and tools")
                .checked(dock.is_open(Panel::Bench))
                .off(locked)
                .row(),
            MenuItem::new(
                Pane::Dock,
                "workspace-dock",
                icon::MOVE,
                format!("Dock on {side} ({browser})"),
                format!("Move the {} to the {side} edge", browser.to_lowercase()),
            )
            .off(locked)
            .row(),
            MenuItem::new(Pane::Reset, "workspace-reset-layout", icon::UNDO, "Reset layout", "Put every panel back where it starts")
                .off(locked)
                .row(),
            MenuRow::Rule,
            MenuRow::group("Layouts"),
        ]);
        rows.extend(Preset::ALL.into_iter().map(|p| {
            MenuItem::new(Pane::Preset(p), format!("workspace-preset-{}", p.id()), icon::LAYERS, p.label(), p.about())
                .off(locked)
                .row()
        }));
        rows.extend([MenuRow::Rule, MenuRow::group("Panels")]);
        rows.extend(Panel::ALL.into_iter().map(|p| {
            MenuItem::new(Pane::Panel(p), format!("workspace-panel-{}", p.id()), panel_icon(p), p.label(), "Show or close this panel")
                .checked(dock.is_open(p))
                .row()
        }));
        rows
    });
    let Some(picked) = picked else {
        return;
    };
    let index = super::frame::panel_index(app);
    match picked {
        Pane::Home => app.frame.home = !app.frame.home,
        Pane::ReturnToMap => {
            app.frame.home = false;
            app.frame.repository = false;
            app.frame.chain.restore(app.scenario_link());
        }
        Pane::Lock => app.frame.panels[index].locked = !app.frame.panels[index].locked,
        Pane::Browser => {
            let home = if index == 0 { Panel::Library } else { Panel::World };
            let dock = &mut app.frame.docks[index];
            let on = dock.is_open(home);
            // The two homes share a place by default: both go and come.
            for p in [Panel::World, Panel::Library] {
                if on { dock.close(p) } else { dock.open(p) }
            }
        }
        Pane::Inspector => {
            let dock = &mut app.frame.docks[index];
            let on = dock.is_open(Panel::Bench);
            for p in Panel::ALL.into_iter().filter(|p| *p == Panel::Bench || p.tool().is_some()) {
                if on { dock.close(p) } else { dock.open(p) }
            }
        }
        Pane::Dock => app.frame.docks[index].mirror_main(),
        Pane::Reset => app.reset_layout(Preset::Default),
        Pane::Preset(p) => app.reset_layout(p),
        Pane::Panel(p) => app.toggle_panel(p),
    }
}
