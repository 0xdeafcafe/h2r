//! The fixed bar under the main menu (docs/apps/studio/frame.md): the
//! global bar (Go to, where edits go, the one game) above the chain row.
//! There are no destinations and no document tabs: a document is a link of
//! the chain. Every control is one of `controls`' kinds
//! (docs/apps/studio/frame.md, "Controls").

use dear_imgui_rs::{Condition, StyleColor, StyleVar, Ui, WindowFlags};

use super::controls;
use super::play::PlayUi;
use crate::app::{Action, App};
use crate::play::pair::Request;
use crate::theme::{self, Fonts};
use crate::update::Restart;

/// The window's padding at its left and right edges.
pub(super) const EDGE: f32 = theme::BAR_PAD_X;
/// The game pill's height (`theme::pill_labelled`), centred in the row.
const PILL_H: f32 = 24.0;
/// The picker that opens the command bar (Cmd+K).
const GO_TO: &str = "Go to";

pub(super) enum Command {
    /// The command bar: Go to anything.
    Find,
}

/// One row for the global bar, one for the chain.
pub(super) const fn height(home: bool) -> f32 {
    if home { theme::BAR } else { 2.0 * theme::BAR }
}

/// The rows of the bar's own window: the global bar. The chain row under
/// it is a window of its own ([`chain`]).
const ROWS: f32 = theme::BAR;

/// Draw the bar. A click on a tab is an [`Action`], run with the frame's.
pub(super) fn draw(
    ui: &Ui,
    app: &mut App,
    play: &mut PlayUi,
    fonts: &Fonts,
    dialogs: bool,
    actions: &mut Vec<Action>,
) -> Option<Command> {
    let mut command = None;
    let vp = ui.main_viewport();
    let pos = vp.work_pos();
    let width = vp.work_size()[0];
    let bar_height = ROWS;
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
            let _font = ui.push_font(fonts.regular);
            let row = (theme::BAR - ui.frame_height()) * 0.5;

            // The link keeps the right edge.
            let view = play.play.displayed_link(app);
            let issue_label = view.issue_summary().map(|summary| {
                let headline = view.text
                    .strip_suffix(&format!(" · {summary}"))
                    .unwrap_or(&view.text);
                format!("{headline}\n{summary}")
            });
            let pill_width = {
                let _font = issue_label.as_ref().map(|_| ui.push_font(fonts.caption));
                let label = issue_label.as_deref().unwrap_or(&view.text);
                controls::menu_pill_width(ui, label)
            };
            let style = ui.clone_style();
            let spacing = style.item_spacing()[0];
            let pad = style.frame_padding()[0] * 2.0;
            let nav_width: f32 = controls::menu_width(ui, "Workspace") + controls::menu_width(ui, "Engine") + controls::menu_width(ui, "Content") + ui.calc_text_size(format!("{GO_TO}{}", controls::ELLIPSIS))[0]
                + pad
                + spacing
                + super::package_bar::width(ui, app);
            // "Update ready", "Game out of date", "Restart needed": at the
            // link's left (`update::Update::bar_items`).
            let update_items = app.update.bar_items();
            let update_width: f32 = update_items
                .iter()
                .map(|item| ui.calc_text_size(item.label)[0] + pad + spacing)
                .sum();
            let show_link = width - pill_width - update_width - nav_width > 2.0 * EDGE;
            let link_start = width - EDGE - if show_link { pill_width } else { 0.0 };
            ui.set_cursor_pos([EDGE, row]);
            if controls::picker(ui, GO_TO, "bar-studio") {
                command = Some(Command::Find);
            }
            ui.set_item_tooltip("Go to anything: levels, tags, commands (Cmd+K)");
            ui.same_line();
            workspace_menu(ui, app);
            ui.same_line();
            if let Some(_menu) = controls::menu(ui, "Content", "bar-content", "Content workspaces") {
                if ui.menu_item("Tag Repository") {
                    super::frame::show_repository(app);
                }
                if app.session.is_open() && ui.menu_item("Map tags") {
                    app.frame.home = false;
                    app.frame.repository = false;
                    app.frame.drawer = Some(crate::app::frame::Drawer::MapTags);
                }
                if ui.menu_item("Text") {
                    actions.push(Action::OpenText);
                }
            }
            ui.same_line();
            if let Some(_menu) = controls::menu(ui, "Engine", "bar-engine", "Engine workspaces") {
                if ui.menu_item("VR") {
                    actions.push(Action::OpenEngineVr);
                }
                if ui.menu_item("UI screens") {
                    actions.push(Action::SetTool(crate::app::ToolKind::UiScreens));
                }
                if ui.menu_item("HUD") {
                    actions.push(Action::SetTool(crate::app::ToolKind::Hud));
                }
            }
            super::package_bar::draw(ui, app, play, &view, dialogs, actions);
            if !show_link {
                ui.set_item_tooltip(&view.text);
                return;
            }

            let mut restart = None;
            let mut x = link_start - update_width;
            for item in &update_items {
                ui.set_cursor_pos([x, row]);
                x += ui.calc_text_size(item.label)[0] + pad + spacing;
                if controls::action(ui, item.label, &format!("update-{:?}", item.kind)) {
                    restart = Some(item.kind);
                }
                ui.set_item_tooltip(&item.tip);
            }
            match restart {
                Some(Restart::Studio) => actions.push(Action::RestartStudio),
                Some(Restart::Game) => {
                    play.play.request(Request::Stop);
                    play.play.request(Request::StartOwn);
                }
                None => {}
            }

            let clicked = {
                let _font = issue_label.as_ref().map(|_| ui.push_font(fonts.caption));
                let label = issue_label.as_deref().unwrap_or(&view.text);
                ui.set_cursor_pos([link_start, ((theme::BAR - PILL_H) * 0.5).round()]);
                controls::menu_pill(ui, theme::link_colour(view.tone), label, "link-pill")
            };
            // The one game: its pill is a menu (pair, the Engine bench, the
            // patches that wait), drawn by `PlayUi::link_popup`.
            if let Some(why) = &view.why {
                ui.set_item_tooltip(why);
            }
            play.bar_pill(ui, app, &view, clicked);
        });
    command
}

fn workspace_menu(ui: &Ui, app: &mut App) {
    let Some(_menu) = controls::menu(ui, "Workspace", "bar-workspace", "Home and panel layout") else {
        return;
    };
    if ui.menu_item_enabled_selected_no_shortcut("Home", app.frame.home, true) {
        app.frame.home = !app.frame.home;
    }
    if app.frame.repository
        && (crate::app::places::here_map(app).is_some() || app.loaded_halo1().is_some())
        && ui.menu_item("Return to map")
    {
        app.frame.home = false;
        app.frame.repository = false;
        app.frame.chain.restore(app.scenario_link());
    }
    if app.frame.home || super::frame::full_width_editor(app) {
        return;
    }
    let index = super::frame::panel_index(app);
    let layout = &mut app.frame.panels[index];
    let browser = if index == 0 { "Tag browser" } else { "Viewport" };
    ui.separator();
    if ui.menu_item_enabled_selected_no_shortcut("Lock layout", layout.locked, true) {
        layout.locked = !layout.locked;
    }
    if ui.menu_item_enabled_selected_no_shortcut(browser, !layout.browser_hidden, !layout.locked && !layout.editor_hidden) {
        layout.browser_hidden = !layout.browser_hidden;
    }
    if ui.menu_item_enabled_selected_no_shortcut("Inspector", !layout.editor_hidden, !layout.locked && !layout.browser_hidden) {
        layout.editor_hidden = !layout.editor_hidden;
    }
    let placement = if layout.browser_on_right { "Dock on left" } else { "Dock on right" };
    if ui.menu_item_enabled_selected_no_shortcut(format!("{placement} ({browser})"), false, !layout.locked) {
        layout.browser_on_right = !layout.browser_on_right;
    }
}

/// The chain row, under the bar's row (docs/apps/studio/frame.md).
pub(super) fn chain(ui: &Ui, app: &mut App, fonts: &Fonts) {
    let vp = ui.main_viewport();
    let pos = vp.work_pos();
    let width = vp.work_size()[0];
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
    // The bar's own surface, with no rule above; the hairline at its
    // bottom is the gap to the panes.
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
    ui.window("##studio-chain")
        .flags(flags)
        .position([pos[0], pos[1] + ROWS], Condition::Always)
        .size([width, theme::BAR], Condition::Always)
        .build(|| {
            let _font = ui.push_font(fonts.regular);
            let row = (theme::BAR - ui.frame_height()) * 0.5;
            ui.set_cursor_pos([EDGE, row]);
            super::chain_row::draw(ui, app);
            let y = pos[1] + ROWS + theme::BAR - 0.5;
            ui.get_window_draw_list()
                .add_line([pos[0], y], [pos[0] + width, y], theme::RULE)
                .build();
        });
    super::chain_row::peek_card(ui, app);
}
