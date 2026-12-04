//! The fixed bar under the main menu
//! (docs/apps/studio/frame.md): the global bar, with the workspace
//! destinations, the package stack and the game link, above the chain row.
//! There is no strip of document tabs: a document is a link of the chain.

use dear_imgui_rs::{Condition, StyleColor, StyleVar, Ui, WindowFlags};

use super::play::{PlayUi, link_icon};
use crate::app::shell::Scope;
use crate::app::{Action, App};
use crate::play::LinkView;
use crate::play::pair::Request;
use crate::theme::{self, Fonts, TransportIcon};
use crate::update::Restart;

/// The window's padding at its left and right edges.
const EDGE: f32 = 10.0;
const NAV: [&str; 7] = ["Home", "Content", "Packages", "Find…", "New…", "VR poses", "Game"];

pub(super) enum Command {
    Find,
    NewLevel,
    Content,
    Packages,
    VrPoses,
    Game,
}

/// One row for the destinations and the game link, one for the chain.
pub(super) const fn height() -> f32 {
    2.0 * theme::BAR
}

/// The rows of the bar's own window: the destinations. The chain row under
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
                theme::pill_width(ui, link_icon(view.tone), label)
            };
            let style = ui.clone_style();
            let spacing = style.item_spacing()[0];
            let pad = style.frame_padding()[0] * 2.0;
            let nav_width: f32 = NAV.iter().map(|label| ui.calc_text_size(label)[0] + pad + spacing).sum::<f32>()
                + super::package_bar::width(ui, app);
            let link_width = link_width(ui, &view, pill_width);
            // "Update ready", "Game out of date", "Restart needed": at the
            // link's left (`update::Update::bar_items`).
            let update_items = app.update.bar_items();
            let update_width: f32 = update_items
                .iter()
                .map(|item| ui.calc_text_size(item.label)[0] + pad + spacing)
                .sum();
            let show_link = width - link_width - update_width - nav_width > 2.0 * EDGE;
            let link_start = width - EDGE - if show_link { link_width } else { 0.0 };
            ui.set_cursor_pos([EDGE, row]);
            let home = app.home_front();
            if destination(ui, "Home###workbench-home", home) && !home {
                actions.push(Action::ShowHome);
            }
            ui.set_item_tooltip("Home: the levels and the packages");
            ui.same_line();
            if destination(ui, "Content###workbench-content", app.scope() == Scope::Disc) {
                command = Some(Command::Content);
            }
            ui.same_line();
            if destination(ui, "Packages###workbench-packages", app.scope() == Scope::Package) {
                command = Some(Command::Packages);
            }
            ui.same_line();
            if ui.button("Find…###workbench-find") {
                command = Some(Command::Find);
            }
            ui.set_item_tooltip("Find levels and assets");
            ui.same_line();
            if ui.button("New…###workbench-new") {
                ui.open_popup("##workbench-create");
            }
            if let Some(_popup) = ui.begin_popup("##workbench-create") {
                if ui.menu_item("Level…") {
                    command = Some(Command::NewLevel);
                }
                if ui.menu_item("Project…") {
                    actions.push(Action::PickEditTarget);
                }
            }
            ui.same_line();
            if ui.button("VR poses###workbench-vr") {
                command = Some(Command::VrPoses);
            }
            ui.same_line();
            if destination(
                ui,
                "Game###workbench-game",
                app.scope() == Scope::Level && play.level_game_visible(),
            ) {
                command = Some(Command::Game);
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
                let _tone = ui.push_style_color(StyleColor::Button, theme::ACCENT);
                if ui.button(format!("{}###update-{:?}", item.label, item.kind)) {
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
                let height = ui.calc_text_size(label)[1] + 10.0;
                ui.set_cursor_pos([link_start, (theme::BAR - height).max(0.0) * 0.5]);
                theme::pill(ui, theme::link_colour(view.tone), link_icon(view.tone), label)
            };
            if issue_label.is_some() {
                ui.set_item_tooltip("Show patches");
                if clicked {
                    app.pairing.open_pending = true;
                    super::open_panel(app, "patches");
                }
            } else if let Some(why) = &view.why {
                ui.set_item_tooltip(why);
            }
            play.bar_pill(ui, app, &view, clicked && issue_label.is_none());
            link(ui, app, play, &view, row);
        });
    command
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
    let _bg = ui.push_style_color(StyleColor::WindowBg, theme::BAR_BG);
    ui.window("##studio-chain")
        .flags(flags)
        .position([pos[0], pos[1] + ROWS], Condition::Always)
        .size([width, theme::BAR], Condition::Always)
        .build(|| {
            let _font = ui.push_font(fonts.regular);
            let row = (theme::BAR - ui.frame_height()) * 0.5;
            ui.set_cursor_pos([EDGE, row]);
            super::chain_row::draw(ui, app, (width - 2.0 * EDGE).max(0.0));
        });
    super::chain_row::peek_card(ui, app);
}

fn destination(ui: &Ui, label: &str, active: bool) -> bool {
    let _active = active.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
    ui.button(label)
}

/// The width of the link pill and the controls that follow it.
fn link_width(ui: &Ui, view: &LinkView, pill_width: f32) -> f32 {
    let buttons = [
        view.can_play,
        view.can_stop,
        view.controls.can_toggle_pause(view.paused),
        view.paused && view.controls.step.is_none(),
    ];
    let mut width = pill_width
        + (theme::BAR_BUTTON + theme::BAR_SPACING)
            * buttons.into_iter().filter(|&on| on).count() as f32;
    if view.paired {
        width += theme::edit_switch_width(ui) + theme::BAR_BUTTON + 2.0 * theme::BAR_SPACING;
    }
    width
}

/// The game link: the pill, then the transport buttons and the Edit
/// switch when the link allows them.
fn link(ui: &Ui, app: &mut App, play: &mut PlayUi, view: &LinkView, row: f32) {
    let same_line = || {
        ui.same_line_with_spacing(0.0, theme::BAR_SPACING);
        ui.set_cursor_pos([ui.cursor_pos()[0], row]);
    };
    if view.can_play {
        same_line();
        if theme::transport_button(ui, TransportIcon::Play, "Play (F5)") {
            play.play.request(Request::Play);
        }
    }
    if view.can_stop {
        same_line();
        if theme::transport_button(ui, TransportIcon::Stop, "Stop (Shift+F5)") {
            play.play.request(Request::Stop);
        }
    }
    if view.controls.can_toggle_pause(view.paused) {
        same_line();
        let (icon, text, request) = if view.paused {
            (TransportIcon::Play, "Resume", Request::Resume)
        } else {
            (TransportIcon::Pause, "Pause", Request::Pause)
        };
        if theme::transport_button(ui, icon, text) {
            play.play.request(request);
        }
    }
    if view.paused && view.controls.step.is_none() {
        same_line();
        if theme::transport_button(ui, TransportIcon::Step, "Step") {
            play.step();
        }
    }
    if view.paired {
        same_line();
        let enabled = app.pairing.selection.enabled;
        let available = crate::play::Play::can_aim_select(app);
        let disabled = ui.begin_disabled_with_cond(!available);
        let tone = enabled.then(|| ui.push_style_color(StyleColor::Button, theme::ACCENT));
        if ui.button_with_size(theme::icon::CROSSHAIR, [theme::BAR_BUTTON, ui.frame_height()])
            && let Err(why) = crate::play::Play::set_aim_select(app, !enabled)
        {
            app.error(why);
        }
        ui.set_item_tooltip("Aim select");
        drop(tone);
        drop(disabled);
        same_line();
        play.edit_switch(ui, view);
    }
}
