//! Feedback in a scrolling panel and cards floating over a picture.

use std::cell::Cell;

use dear_imgui_rs::{ChildFlags, StyleColor, Ui, WindowFlags, sys};

use crate::app::panel_state::action_does;
use crate::theme;

use super::super::button::{Button, ButtonKind};
use super::super::tips::Bound;
use super::super::tokens::{self as t, size, space};
use super::super::touch::{fill, text};
use super::progress_of;
#[cfg(feature = "native")]
use super::{MESSAGE_W, copy_line};

const EMPTY_WRAP: f32 = 280.0;

/// Nothing to show, centred in the panel.
pub(crate) fn empty_state(ui: &Ui, icon: &str, title: &str, hint: &str) {
    empty_state_in(ui, icon, title, hint, ui.content_region_avail()[1]);
}

/// Nothing to show, centred within a fixed-height preview.
pub(crate) fn empty_state_in(ui: &Ui, icon: &str, title: &str, hint: &str, height: f32) {
    empty_block(ui, icon, title, hint, &[], Some(height), None);
}

/// An empty panel with a command under it. Whether the command was pressed.
pub(crate) fn empty_state_action(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    action: &str,
) -> bool {
    empty_state_keyed(ui, icon, title, hint, action, Bound::None)
}

/// An empty panel whose command has a shortcut.
pub(crate) fn empty_state_keyed(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    action: &str,
    key: Bound,
) -> bool {
    let button = empty_button(action, title, hint, key);
    empty_block(
        ui,
        icon,
        title,
        hint,
        &[button],
        Some(ui.content_region_avail()[1]),
        None,
    )
    .is_some()
}

/// An empty panel with several commands below it. Returns the one pressed.
pub(crate) fn empty_state_actions(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    actions: &[&str],
    centre_height: Option<f32>,
) -> Option<usize> {
    let buttons: Vec<_> = actions
        .iter()
        .map(|action| empty_button(action, title, hint, Bound::None))
        .collect();
    empty_block(ui, icon, title, hint, &buttons, centre_height, None)
}

/// An empty state at the cursor with its text centred across the panel.
pub(crate) fn empty_inline(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    action: Option<&str>,
) -> bool {
    let button = action.map(|action| empty_button(action, title, hint, Bound::None));
    empty_block(ui, icon, title, hint, button.as_slice(), None, None).is_some()
}

/// A centred title with the caller's controls below it.
pub(crate) fn empty_heading(ui: &Ui, title: &str, contents: impl FnOnce()) {
    empty_block(
        ui,
        "",
        title,
        "",
        &[],
        Some(ui.content_region_avail()[1]),
        Some(Box::new(contents)),
    );
}

fn empty_button<'a>(label: &'a str, title: &'a str, hint: &'a str, key: Bound) -> Button<'a> {
    let (does, command) = action_does(label, if hint.is_empty() { title } else { hint });
    Button::from_label(label, ButtonKind::Secondary)
        .does(does)
        .key(command.map_or(key, Bound::Shell))
}

/// The scrolling version of an empty state lays out every line and claims
/// its full height, including the first row of actions.
fn empty_block(
    ui: &Ui,
    icon: &str,
    title: &str,
    hint: &str,
    buttons: &[Button<'_>],
    centre_height: Option<f32>,
    contents: Option<Box<dyn FnOnce() + '_>>,
) -> Option<usize> {
    let width = ui.content_region_avail()[0];
    let [x, y] = ui.cursor_screen_pos();
    let wrap = (width - 2.0 * space::dialog_inset()[0]).clamp(40.0, EMPTY_WRAP);
    let line = ui.text_line_height();
    let title_lines = {
        let _bold = crate::ui::kit::words::push_bold(ui);
        if title.is_empty() {
            Vec::new()
        } else {
            crate::ui::kit::words::wrap_lines(ui, title, wrap)
        }
    };
    let hint_lines = if hint.is_empty() {
        Vec::new()
    } else {
        crate::ui::kit::words::wrap_lines(ui, hint, wrap)
    };
    let glyph_h = if icon.is_empty() {
        0.0
    } else {
        size::TOOL + space::word()
    };
    let title_h = title_lines.len() as f32 * line;
    let hint_h = if hint_lines.is_empty() {
        0.0
    } else {
        space::FIELD + hint_lines.len() as f32 * line
    };
    let action_gap = space::dialog_inset()[0];
    let below_h = if buttons.is_empty() && contents.is_none() {
        0.0
    } else {
        action_gap + crate::ui::kit::tokens::density::control_h()
    };
    let total = glyph_h + title_h + hint_h + below_h;
    let mut at = y + centre_height.map_or(space::edge(), |h| ((h - total) * 0.5).max(0.0).round());
    let centre = x + width * 0.5;
    let dl = theme::paint();
    let paint = |words: &str, at: f32, ink| {
        let w = ui.calc_text_size(words)[0];
        dl.add_text([(centre - w * 0.5).round(), at], theme::ink(ink), words);
    };
    if !icon.is_empty() {
        let _big = ui.push_font_with_size(None, size::TOOL);
        paint(icon, at, theme::FAINT);
        at += glyph_h;
    }
    {
        let _bold = crate::ui::kit::words::push_bold(ui);
        for words in &title_lines {
            paint(words, at, t::TEXT);
            at += line;
        }
    }
    if !hint_lines.is_empty() {
        at += space::FIELD;
        for words in &hint_lines {
            paint(words, at, t::DIM);
            at += line;
        }
    }

    let mut pressed = None;
    if !buttons.is_empty() {
        at += action_gap;
        let gap = ui.clone_style().item_spacing()[0];
        let row = buttons.iter().map(|b| b.natural(ui)).sum::<f32>()
            + gap * buttons.len().saturating_sub(1) as f32;
        ui.set_cursor_screen_pos([(centre - row.min(wrap) * 0.5).round(), at]);
        super::super::bar::action_group(ui, |group| {
            for (i, button) in buttons.iter().enumerate() {
                if group.item(button.natural(ui), |ui| button.show(ui)) {
                    pressed = Some(i);
                }
            }
        });
        at = at.max(ui.item_rect_max()[1]);
    } else if let Some(contents) = contents {
        at += action_gap;
        ui.set_cursor_screen_pos([(centre - wrap * 0.5).round(), at]);
        ui.group(contents);
        at = at.max(ui.item_rect_max()[1]);
    }
    ui.set_cursor_screen_pos([x, at]);
    ui.dummy([0.0, 0.0]);
    pressed
}

/// A state banner with a square rule, optional expandable message and action.
#[cfg(feature = "native")]
pub(crate) fn banner(
    ui: &Ui,
    colour: [f32; 4],
    glyph: &str,
    title: &str,
    detail: Option<&str>,
    action: Option<Button<'_>>,
) -> bool {
    const RULE: f32 = 3.0;
    const INSET: f32 = 10.0;
    let [x, y] = ui.cursor_screen_pos();
    ui.indent_by(INSET);
    let mut pressed = false;
    ui.group(|| {
        crate::ui::kit::words::coloured(ui, colour, glyph);
        ui.same_line();
        {
            let room = ui.content_region_avail()[0].min(MESSAGE_W);
            let _wrap = ui.push_text_wrap_pos(ui.cursor_pos()[0] + room);
            ui.text(title);
        }
        if let Some(detail) = detail {
            copy_line(ui, title, detail, t::DIM);
        }
        pressed = action.is_some_and(|button| button.show(ui));
    });
    ui.unindent_by(INSET);
    fill(
        &theme::paint(),
        [x, y],
        [x + RULE, ui.item_rect_max()[1]],
        colour,
    );
    pressed
}

const LOADING_SHOW: f32 = 0.15;
const BAR_WIDTH: f32 = 140.0;
const SPOKES: usize = 8;

/// Work that is taking long enough to show the current step.
pub(crate) fn loading_line(
    ui: &Ui,
    step: &str,
    fraction: Option<f32>,
    cancel: Option<Button<'_>>,
) -> bool {
    let height = ui.text_line_height();
    let shown = theme::motion::fade_ui(ui, ui.get_id("##loading").raw(), true, LOADING_SHOW, 0.0);
    if shown < 1.0 {
        ui.dummy([BAR_WIDTH, height]);
        return false;
    }
    if let Some(fraction) = fraction {
        let [x, y] = ui.cursor_screen_pos();
        progress_of(ui, BAR_WIDTH, height, Some(fraction));
        let words = format!("{:.0}%", fraction.clamp(0.0, 1.0) * 100.0);
        let width = ui.calc_text_size(&words)[0];
        let filled = BAR_WIDTH * fraction.clamp(0.0, 1.0);
        let left = (filled + space::icon()).min(BAR_WIDTH - width - space::icon());
        text(
            ui,
            &theme::paint(),
            x + left,
            y,
            height,
            width + 1.0,
            t::TEXT,
            &words,
        );
    } else {
        spinner(ui);
    }
    ui.same_line();
    ui.text(format!("{step}..."));
    let Some(cancel) = cancel else { return false };
    ui.same_line();
    cancel.show(ui)
}

fn spinner(ui: &Ui) {
    let side = ui.text_line_height();
    let [x, y] = ui.cursor_screen_pos();
    let radius = side * 0.36;
    let turn = (ui.time() * 8.0) as usize;
    let dl = theme::paint();
    for i in 0..SPOKES {
        let angle = i as f32 / SPOKES as f32 * std::f32::consts::TAU;
        let age = (turn + SPOKES - i) % SPOKES;
        let alpha = 1.0 - age as f32 / SPOKES as f32;
        let at = [
            x + side * 0.5 + angle.cos() * radius,
            y + side * 0.5 + angle.sin() * radius,
        ];
        dl.add_circle(at, side * 0.08, theme::value_ink(theme::faded(theme::look_colour(t::ACCENT), alpha)))
            .filled(true)
            .build();
    }
    ui.dummy([side, side]);
}

/// One step in a running job, with a hollow mark for a pending step.
pub(crate) fn step(ui: &Ui, colour: [f32; 4], pending: bool, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let height = ui.text_line_height();
    let radius = space::FIELD;
    theme::paint()
        .add_circle([x + radius, y + height * 0.5], radius, theme::ink(colour))
        .filled(!pending)
        .build();
    ui.set_cursor_screen_pos([x + 3.0 * radius + 6.0, y]);
    crate::ui::kit::words::coloured(ui, if pending { t::DIM } else { t::TEXT }, words);
}

/// The title of a floating status card.
pub(crate) fn status_title(ui: &Ui, colour: [f32; 4], text: &str) {
    let _font = ui.push_font_with_size(None, ui.text_line_height() + 3.0);
    crate::ui::kit::words::coloured(ui, colour, text);
}

/// A scrollable card a little above the centre of its picture. Its
/// measured height is kept for the next frame.
pub(crate) fn status_card<R>(
    ui: &Ui,
    id: &str,
    card: &str,
    [x, y, width, height]: [f32; 4],
    measured_h: &Cell<f32>,
    draw: impl FnOnce(bool, f32) -> R,
) -> Option<R> {
    let back = ui.cursor_screen_pos();
    let mut result = None;
    let flags = WindowFlags::NO_BACKGROUND | WindowFlags::NO_SAVED_SETTINGS;
    crate::ui::kit::pane::window::placed(
        ui,
        id,
        [x, y],
        [width, height],
        flags,
        ChildFlags::NONE,
        || {
            let compact = height < 260.0;
            let [left, width] = card_column(width);
            let top = card_top(height, measured_h.get(), compact);
            let [ox, oy] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([ox + left, oy + top]);
            let pad = card_pad(compact);
            let face = theme::Around::default()
                .colour(StyleColor::ChildBg, t::POPUP)
                .colour(StyleColor::Border, t::DIALOG_LINE)
                .one(sys::ImGuiStyleVar_ChildRounding, 0.0)
                .pair(sys::ImGuiStyleVar_WindowPadding, pad);
            let flags = ChildFlags::BORDERS
                | ChildFlags::AUTO_RESIZE_Y
                | ChildFlags::ALWAYS_USE_WINDOW_PADDING;
            crate::ui::kit::pane::window::scroll(
                ui,
                card,
                [width, 0.0],
                WindowFlags::empty(),
                flags,
                "the floating status card",
                || {
                    drop(face);
                    let _panel = crate::ui::kit::pane::window::face(ui);
                    result = Some(draw(compact, (width - 2.0 * pad[0]).max(1.0)));
                    // The child's rect is from the last frame. Its rows tell us the
                    // height it will actually ask for when it lays out again.
                    let rows_end = ui.cursor_pos()[1] - ui.clone_style().item_spacing()[1];
                    measured_h.set(rows_end + pad[1]);
                },
            );
        },
    );
    ui.set_cursor_screen_pos(back);
    result
}

pub(crate) fn card_column(width: f32) -> [f32; 2] {
    let margin = (width * 0.06).clamp(6.0, 24.0);
    let column = (width - 2.0 * margin).clamp(1.0, 620.0);
    [((width - column) * 0.5).max(0.0).round(), column]
}

pub(crate) fn card_pad(compact: bool) -> [f32; 2] {
    if compact {
        [space::edge(); 2]
    } else {
        space::dialog_inset()
    }
}

pub(crate) fn card_top(height: f32, card_height: f32, compact: bool) -> f32 {
    if compact {
        space::edge()
    } else {
        ((height - card_height) * 0.45).round().max(space::edge())
    }
}
