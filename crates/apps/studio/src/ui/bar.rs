//! The fixed bar under the main menu (docs/apps/studio/frame.md): one row
//! holding Maps, Modes, Assets, Devices, Live, Package, command search
//! and the active game at the right edge. Maps, Modes and Assets are the
//! command catalogue's ribbons (`app::commands::catalogue`), the same
//! rows the command bar, the menu bar and `shell.menus` list.
//! Open document tabs sit in the strip below this bar.
//! Every control is one of `controls`' kinds
//! (docs/apps/studio/frame.md, "Controls").

use dear_imgui_rs::{Condition, StyleColor, StyleVar, Ui, WindowFlags};

use super::controls::{self, MenuItem};
use super::play::{LINK_POPUP, PlayUi};
use crate::app::commands::catalogue::{self, Menu, Run};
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
    pub open_menu: Option<&'static str>,
    pub picker: &'a mut super::chain_row::LevelPicker,
    pub pictures: &'a mut super::map_list::MapListUi,
    pub rebuild: &'a mut super::rebuild::RebuildUi,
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
    let _rounding = ui.push_style_var(StyleVar::WindowRounding(theme::PANE_R));
    let _border = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let _padding = ui.push_style_var(StyleVar::WindowPadding([EDGE, 0.0]));
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
    controls::anchored_window(ui, "##studio-bar", controls::Host::main(ui), controls::Anchor::TopLeft, [0.0, 0.0], flags)
        .size([width, bar_height], Condition::Always)
        .build(|| {
            let _tips = ui.push_style_var(StyleVar::WindowRounding(theme::TOOLTIP_R));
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
                + controls::menu_width(ui, Menu::Maps.title())
                + controls::menu_width(ui, Menu::Modes.title())
                + controls::menu_width(ui, Menu::Assets.title())
                + controls::menu_width(ui, &live_label(app))
                + super::package_bar::width(ui, app);
            // "Update ready", "Game out of date", "Restart needed": at the
            // link's left (`update::Update::bar_items`).
            let update_items = app.update.bar_items();
            let update_width: f32 = update_items
                .iter()
                .map(|item| controls::button_width(ui, item.label))
                .sum();
            // Rebuild game and Compare, at their left.
            let rebuild_width = super::rebuild::width(ui, app);
            let update_width = update_width + rebuild_width;
            let search_min = theme::search_button_width(ui);
            let compact_game = controls::status_menu_width(ui, "Game");
            let (badge, tint) = device_status(app.device_build.state);
            let device_glyph = Some((icon::MONITOR_SMARTPHONE, tint));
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
            if let Some(id) = level.open_menu {
                ui.open_popup(id);
            }
            // The Scenarios row opens its picker under the Maps button.
            let maps_at = [ui.cursor_screen_pos()[0], pos[1] + bar_height + 2.0];
            catalogue_menu(ui, app, actions, Menu::Maps, "Scenarios, Forge and the lightmaps");
            if app.dialogs.take_want_if("scenarios", true) {
                ui.open_popup(super::chain_row::MAPS_POPUP);
            }
            super::chain_row::maps_popup(ui, app, level.picker, level.pictures, level.gpu, maps_at);
            ui.same_line();
            catalogue_menu(ui, app, actions, Menu::Modes, "Game types, skulls, campaigns and map modes");
            ui.same_line();
            catalogue_menu(ui, app, actions, Menu::Assets, "Tags, strings, the interface and the workbenches");
            ui.same_line();
            // A launcher at rest like the ribbons beside it: the open
            // Devices page is marked once, by its tab in the strip.
            if controls::document_tab_marked(ui, device_word, "bar-devices", false, device_glyph, device_badge, false) {
                command = Some(Command::Devices);
            }
            if let Some(status) = badge {
                ui.set_item_tooltip(format!("Open device log · {status} · {}", app.device_build.command));
            } else {
                ui.set_item_tooltip(format!("Devices: {}", catalogue::get("device-builds").explain));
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
            if controls::search(ui, "bar-studio", theme::SEARCH_SCOPE, search_w) && command.is_none() {
                command = Some(Command::Find);
            }
            controls::bar_bottom_rule(ui);
            if link_w == 0.0 { return; }

            let mut restart = None;
            let mut x = link_start - update_width;
            if rebuild_width > 0.0 {
                ui.set_cursor_pos([x, row]);
                super::rebuild::button(ui, app, level.rebuild);
                x += rebuild_width;
            }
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
            // The session menu holds the engine controls; Pending edits and the Inspect pages are in the Game menu.
            match &view.why {
                Some(why) => ui.set_item_tooltip(controls::tooltip(why)),
                None if link_w < session_width => ui.set_item_tooltip(&view.text),
                None => ui.set_item_tooltip("The engine link: controls, aim selection and sending edits"),
            }
            play.session_menu(ui, app, &view, clicked);
            theme::chrome_rule(ui);
        });
    command
}

/// A bar menu of the command catalogue (`commands::catalogue`): its groups
/// as columns of rows, each with its one-line explanation, or why it is
/// off, and the page in front marked. A pick runs the command; Scenarios
/// opens the scenario picker under the Maps button.
fn catalogue_menu(ui: &Ui, app: &mut App, actions: &mut Vec<Action>, menu: Menu, tip: &str) {
    debug_assert!(menu.ribbon(), "{} is no ribbon", menu.title());
    let groups = catalogue::shown_groups(app, menu);
    let title = menu.title();
    // `bar-menu-`: the Scenarios row is `bar-maps`, and a test target
    // names a widget by a part of its id (`script::Scene::find`).
    let id = format!("bar-menu-{}", title.to_lowercase());
    let picked = controls::ribbon(ui, title, &id, tip, &groups, |id| {
        let d = catalogue::get(id);
        MenuItem::new(id, format!("bar-{id}"), d.icon, d.label, d.explain)
            .shortcut(d.shortcut())
            .off(catalogue::off(app, d))
            .current(catalogue::current(app, d))
    });
    let Some(id) = picked else {
        return;
    };
    let d = catalogue::get(id);
    match d.run {
        _ if id == "maps" => {
            ui.open_popup(super::chain_row::MAPS_POPUP);
        }
        Run::Window(item) => app.window_menus.queued.push(item),
        _ => actions.extend(catalogue::action(app, d)),
    }
}

/// The service stays visible alongside the account name.
fn live_label(app: &App) -> String {
    app.shown_gamertag().map_or_else(|| "Live account".to_owned(), |name| format!("Live ({name})"))
}

/// The Studio's one Live account (docs/apps/studio/agent-api/agent-api.md, "Live
/// account"): the gamertag signed in, Sign out, or the gamertag and
/// sign-in code that sign in. The Forge window's **Sign in to Live** opens
/// it ([`crate::app::live_account::LiveAccount::open_menu`]). A Live
/// admin also gets **Playlists...**, which opens the Playlists page.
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
            // Playlists are a Live admin's tool: no row for anyone else.
            if app.live_account.is_admin() {
                let rows = [
                    controls::MenuRow::Rule,
                    controls::MenuRow::Item(
                        MenuItem::new(
                            "playlists",
                            "bar-live-playlists",
                            icon::LOG,
                            "Playlists...",
                            "The playlist file Live serves: maps and variants",
                        )
                        .current(app.page_key(app.front_page()) == "playlists"),
                    ),
                ];
                if controls::rich_rows(ui, &rows, false).is_some() {
                    actions.push(Action::OpenPage("playlists".into()));
                }
            }
        }
        None => {
            ui.set_next_item_width(220.0);
            ui.input_text("##bar-live-gamertag", &mut app.live_account.gamertag_draft)
                .hint("Gamertag")
                .build();
            ui.set_next_item_width(220.0);
            ui.input_text("##bar-live-code", &mut app.live_account.code_draft)
                .hint("Sign-in code")
                .password(true)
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
}
