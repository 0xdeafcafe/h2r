//! The fixed bar under the main menu (docs/apps/studio/frame.md): the
//! global bar (Go to, where edits go, the one game) above the chain row.
//! There are no destinations and no document tabs: a document is a link of
//! the chain. Every control is one of `controls`' kinds
//! (docs/apps/studio/frame.md, "Controls").

use dear_imgui_rs::{Condition, StyleColor, StyleVar, Ui, WindowFlags};

use super::controls;
use super::play::PlayUi;
use crate::app::{Action, App};
use crate::play::LinkView;
use crate::play::pair::Request;
use crate::theme::{self, Fonts, TransportIcon};
use crate::update::Restart;

/// The window's padding at its left and right edges.
pub(super) const EDGE: f32 = 10.0;
/// The picker that opens the command bar (Cmd+K).
const GO_TO: &str = "Go to";

pub(super) enum Command {
    /// The command bar: Go to anything.
    Find,
}

/// One row for the global bar, one for the chain.
pub(super) const fn height() -> f32 {
    2.0 * theme::BAR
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
            let nav_width: f32 = ui.calc_text_size(format!("{GO_TO}{}", controls::ELLIPSIS))[0]
                + pad
                + spacing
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
            if controls::picker(ui, GO_TO, "bar-studio") {
                command = Some(Command::Find);
            }
            ui.set_item_tooltip("Go to anything: levels, tags, commands (Cmd+K)");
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
                let height = ui.calc_text_size(label)[1] + 10.0;
                ui.set_cursor_pos([link_start, (theme::BAR - height).max(0.0) * 0.5]);
                controls::menu_pill(ui, theme::link_colour(view.tone), label, "link-pill")
            };
            // The one game: its pill is a menu (pair, the Engine bench, the
            // patches that wait), drawn by `PlayUi::link_popup`.
            if let Some(why) = &view.why {
                ui.set_item_tooltip(why);
            }
            play.bar_pill(ui, app, &view, clicked);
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
            super::chain_row::draw(ui, app);
        });
    super::chain_row::peek_card(ui, app);
}

/// The aim-select switch's text.
const AIM: &str = "Aim";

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
        width += controls::switch_width(ui, "Edit") + controls::switch_width(ui, AIM) + 2.0 * theme::BAR_SPACING;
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
            play.step_by(app.pairing.inspect.step_ticks());
        }
    }
    if view.paired {
        same_line();
        let enabled = app.pairing.selection.enabled;
        let available = crate::play::Play::can_aim_select(app);
        let disabled = ui.begin_disabled_with_cond(!available);
        if controls::switch(ui, AIM, "aim-select", enabled)
            && let Err(why) = crate::play::Play::set_aim_select(app, !enabled)
        {
            app.error(why);
        }
        ui.set_item_tooltip("Aim select: pick what the crosshair is on in the game");
        drop(disabled);
        same_line();
        play.edit_switch(ui, view);
    }
}
