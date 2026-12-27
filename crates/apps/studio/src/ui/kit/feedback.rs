//! What a page says back: progress, a message, a toast, and a place with
//! nothing in it.

use dear_imgui_rs::Ui;

use super::button::{Button, Tone, Tool};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{aside, end_at, fill, label, line, mid, text, touch};
use crate::plain;
use crate::theme;

pub(super) const PROGRESS_HEIGHT: f32 = 4.0;

/// A line of progress, `width` wide: how far, or with `None` that
/// something is under way.
pub(crate) fn progress(ui: &Ui, width: f32, done: Option<f32>) {
    progress_of(ui, width, PROGRESS_HEIGHT, done);
}

/// [`progress`], `h` tall.
pub(super) fn progress_of(ui: &Ui, width: f32, h: f32, done: Option<f32>) {
    let [x, y] = ui.cursor_screen_pos();
    progress_at(ui, [x, y], [x + width, y + h], done);
    ui.dummy([width, h]);
}

/// A progress part inside a row or over a picture, without taking layout space.
pub(crate) fn progress_at(ui: &Ui, min: [f32; 2], max: [f32; 2], done: Option<f32>) {
    let [x, y] = min;
    let width = max[0] - x;
    let dl = theme::paint();
    fill(&dl, min, max, t::FIELD);
    match done {
        Some(done) => fill(&dl, min, [x + width * done.clamp(0.0, 1.0), max[1]], t::ACCENT),
        None => {
            let reduced = theme::motion::reduced();
            let along = if reduced { 0.5 } else { (ui.time() % 1.6 / 1.6) as f32 };
            let part = width * 0.25;
            let at = x - part + (width + part) * along;
            fill(&dl, [at.max(x), y], [(at + part).min(max[0]), max[1]], t::ACCENT);
            if !reduced {
                crate::perf::keep_drawing("progress");
            }
        }
    }
}

/// How a message is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Level {
    Info,
    Done,
    Warning,
    Error,
}

impl Level {
    pub(crate) const ALL: [Level; 4] = [Level::Info, Level::Done, Level::Warning, Level::Error];

    pub(crate) fn icon(self) -> Icon {
        match self {
            Level::Info => Icon::Info,
            Level::Done => Icon::Done,
            Level::Warning => Icon::Warning,
            Level::Error => Icon::Error,
        }
    }

    pub(crate) fn colour(self) -> [f32; 4] {
        match self {
            Level::Info => t::INFO,
            Level::Done => t::OK,
            Level::Warning => t::WARN,
            Level::Error => t::ERROR,
        }
    }
}

/// A message in the page: its icon and one line.
pub(crate) fn message(ui: &Ui, level: Level, words: &str, width: f32) {
    let shown = plain::shown(words);
    let words = &*shown;
    let [x, y] = ui.cursor_screen_pos();
    icon::draw(ui, level.icon(), [x, y + 1.0]);
    let at = x + size::ICON + space::ICON;
    text(ui, &theme::paint(), at, y, size::ROW, x + width - at, t::TEXT, words);
    ui.dummy([width, size::ROW]);
}

/// A message as long as it needs to be: its icon, and its words wrapped to
/// `width`.
pub(crate) fn explain(ui: &Ui, level: Level, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    icon::draw(ui, level.icon(), [x, y]);
    let lead = size::ICON + space::ICON;
    ui.set_cursor_screen_pos([x + lead, y]);
    super::words::paragraph(ui, words, t::TEXT, (width - lead).max(1.0));
}

/// How wide a [`state`] that says `words` is.
pub(crate) fn state_width(ui: &Ui, words: &str) -> f32 {
    ui.calc_text_size(words)[0].ceil() + 2.0 * space::WORD
}

/// How the thing before it stands, in a word or two in a thin box, as tall
/// as a field: `Sent`, `Waiting`. `level` colours the words, `None` leaves
/// them dim. It takes no press and no key; its tooltip says why it is so.
pub(crate) fn state(ui: &Ui, id: &str, level: Option<Level>, tip: &Tip<'_>) {
    let on = aside(ui, || touch(ui, &label(tip.name, id), [state_width(ui, tip.name), size::FIELD], tip));
    let dl = theme::paint();
    line(&dl, on.min, on.max, t::BUTTON_LINE);
    let x = on.min[0] + space::WORD;
    text(ui, &dl, x, on.min[1], size::FIELD, on.max[0] - x, level.map_or(t::DIM, Level::colour), tip.name);
}

/// What was pressed of a [`toast`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastHit {
    Act,
    Close,
}

/// A message that comes and goes over the page, with the one thing there
/// is to do about it ("" for none).
pub(crate) fn toast(ui: &Ui, id: &str, level: Level, words: &str, act: &str, does: &str) -> Option<ToastHit> {
    const H: f32 = 30.0;
    let shown = plain::shown(words);
    let words = &*shown;
    let [x, y] = ui.cursor_screen_pos();
    let act_id = format!("{id}-act");
    let button = Button::new(&act_id, act, does).tone(Tone::Link);
    let act_w = if act.is_empty() { 0.0 } else { button.natural(ui) + space::WORD };
    let words_w = ui.calc_text_size(words)[0];
    let w = 3.0 + space::WORD + size::ICON + space::ICON + words_w + space::WORD + act_w + size::FIELD + space::ICON;
    let b = [x + w, y + H];
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::POPUP);
    line(&dl, [x, y], b, t::BUTTON_LINE);
    fill(&dl, [x, y], [x + 3.0, b[1]], level.colour());
    let mut at = x + 3.0 + space::WORD;
    icon::draw(ui, level.icon(), [at, mid(y, H, size::ICON)]);
    at += size::ICON + space::ICON;
    text(ui, &dl, at, y, H, words_w + 1.0, t::TEXT, words);
    at += words_w + space::WORD;
    let mut hit = None;
    if !act.is_empty() {
        ui.set_cursor_screen_pos([at, mid(y, H, size::BUTTON)]);
        if button.show(ui) {
            hit = Some(ToastHit::Act);
        }
        at += act_w;
    }
    ui.set_cursor_screen_pos([at, mid(y, H, size::FIELD)]);
    if Tool::new(&format!("{id}-close"), Icon::Close, "Dismiss", "Puts the message away").key(Bound::None).side(size::FIELD).show(ui) {
        hit = Some(ToastHit::Close);
    }
    end_at(ui, [x, b[1] + space::ICON]);
    hit
}

/// A place with nothing in it: what it is for, and the button that puts
/// something there, if there is one. Whether it was pressed.
pub(crate) fn empty(ui: &Ui, id: &str, icon: Icon, words: &str, hint: &str, act: Option<(&str, &str)>, area: [f32; 2]) -> bool {
    empty_keyed(ui, id, icon, words, hint, act.map(|(words, does)| (words, does, Bound::None)), area)
}

/// [`empty`] whose button a key presses too.
pub(crate) fn empty_keyed(ui: &Ui, id: &str, icon: Icon, words: &str, hint: &str, act: Option<(&str, &str, Bound)>, area: [f32; 2]) -> bool {
    let button = act.map(|(words, does, key)| (Button::new(id, words, does).key(key), None));
    let draw_icon = |_: &theme::Paint, at, side| icon::draw_at(ui, icon, at, side, 0.8);
    empty_contents(ui, area, words, hint, button, Some(draw_icon), false)
}

/// The action that can fill an empty preview.
pub(crate) struct EmptyAction<'a> {
    pub label: &'a str,
    pub id: &'a str,
    pub does: &'a str,
    pub off: Option<&'a str>,
}

/// An empty preview over a picture or its marks, on an opaque card.
pub(crate) fn empty_card(
    ui: &Ui,
    area: [f32; 2],
    glyph: &str,
    title: &str,
    hint: &str,
    action: Option<EmptyAction<'_>>,
) -> bool {
    let button = action.map(|cmd| {
        let button = Button::new(cmd.id, cmd.label, cmd.does).tone(Tone::Primary).off(cmd.off);
        (button, Some(label(cmd.label, cmd.id)))
    });
    let draw_icon = |dl: &theme::Paint, [x, y]: [f32; 2], side: f32| {
        let _icon = theme::icon_size(ui, side);
        let width = ui.calc_text_size(glyph)[0];
        let left = (x + (side - width) * 0.5).round();
        dl.add_text([left, y], theme::ink(t::LINK), glyph);
    };
    empty_contents(ui, area, title, hint, button, (!glyph.is_empty()).then_some(draw_icon), true)
}

fn empty_contents(
    ui: &Ui,
    [w, h]: [f32; 2],
    words: &str,
    hint: &str,
    button: Option<(Button<'_>, Option<String>)>,
    draw_icon: Option<impl FnOnce(&theme::Paint, [f32; 2], f32)>,
    card: bool,
) -> bool {
    let (words, hint) = (plain::shown(words), plain::shown(hint));
    let [x, y] = ui.cursor_screen_pos();
    let pad = if card { space::DIALOG_MARGIN } else { space::EDGE };
    let width = (w - 2.0 * pad).clamp(1.0, size::EMPTY_WIDTH);
    let mid_x = |line_width: f32| (x + (w - line_width) * 0.5).round();
    let room = (h - 2.0 * pad).max(0.0);
    let button_w = button.as_ref().map_or(0.0, |(button, _)| button.natural(ui));
    let button_h = button.as_ref().map_or(0.0, |_| size::BUTTON);
    let text_room = (room - button_h - space::WORD).max(0.0);
    let caption_h = ui.text_line_height();
    let max_lines = ((text_room - size::ROW - space::ICON) / caption_h).floor() as usize;
    let (lines, cut) = empty_lines(ui, &hint, width, max_lines.min(3));
    let title = theme::fit(ui, &words, width);
    let cut = cut || title != words.as_ref();
    let title_h = if text_room >= size::ROW { size::ROW } else { 0.0 };
    let rows_h = if lines.is_empty() { 0.0 } else { space::ICON + lines.len() as f32 * caption_h };
    let gap = if button.is_some() && title_h > 0.0 { space::WORD } else { 0.0 };
    let without_icon = title_h + rows_h + gap + button_h;
    let icon_h = if draw_icon.is_some() && room >= without_icon + size::CHIP + space::WORD { size::CHIP + space::WORD } else { 0.0 };
    let total = without_icon + icon_h;
    let mut at = y + ((h - total) * 0.5).max(0.0).round();
    let dl = theme::paint();
    if card && total > 0.0 {
        let used = lines.iter().map(|line| ui.calc_text_size(line)[0])
            .fold(ui.calc_text_size(&title)[0].max(button_w).max(icon_h), f32::max);
        let a = [(mid_x(used) - pad).max(x), (at - pad).max(y)];
        let b = [(mid_x(used) + used + pad).min(x + w), (at + total + pad).min(y + h)];
        fill(&dl, a, b, t::DOCUMENT);
        line(&dl, a, b, t::LINE);
        super::overlay::keep_out(ui, [a[0], a[1], b[0], b[1]]);
    }
    if let Some(draw) = draw_icon.filter(|_| icon_h > 0.0) {
        draw(&dl, [mid_x(size::CHIP), at], size::CHIP);
        at += icon_h;
    }
    let draw_words = |words: &str, y: f32, height: f32, ink| {
        let size = ui.calc_text_size(words);
        let left = mid_x(size[0]);
        text(ui, &dl, left, y, height, size[0], ink, words);
        if card {
            super::overlay::record_overlay(words, [left, theme::text_top(ui, y, height)], size);
        }
    };
    if title_h > 0.0 {
        draw_words(&title, at, title_h, t::TEXT);
        for (i, row) in lines.iter().enumerate() {
            draw_words(row, at + title_h + space::ICON + i as f32 * caption_h, caption_h, t::DIM);
        }
        at += title_h + rows_h + gap;
    }
    if cut && ui.is_mouse_hovering_rect([x, y], [x + w, at]) {
        ui.tooltip_text(format!("{words} · {hint}"));
    }
    let mut hit = false;
    if let Some((button, audit_label)) = button.filter(|_| room >= button_h && button_w <= width) {
        ui.set_cursor_screen_pos([mid_x(button_w), at]);
        hit = button.show(ui);
        if let Some(audit_label) = audit_label {
            super::audit::record(super::audit::Kind::Action, &audit_label);
        }
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, h]);
    hit
}

fn empty_lines(ui: &Ui, hint: &str, width: f32, max: usize) -> (Vec<String>, bool) {
    let mut rows = Vec::<String>::new();
    let mut cut = false;
    for word in hint.split_whitespace() {
        if let Some(row) = rows.last_mut() {
            let extended = format!("{row} {word}");
            if ui.calc_text_size(&extended)[0] <= width {
                *row = extended;
                continue;
            }
        }
        if rows.len() == max {
            if let Some(last) = rows.last_mut() {
                *last = theme::fit(ui, &format!("{last}…"), width);
            }
            return (rows, true);
        }
        let fitted = theme::fit(ui, word, width);
        cut |= fitted != word;
        rows.push(fitted);
    }
    (rows, cut)
}

#[cfg(all(test, feature = "native"))]
mod empty_tests {
    use super::*;

    #[test]
    fn empty_preview_reserves_the_action_even_when_short() {
        let _turn = crate::headless::ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let (mut ctx, _fonts) = crate::context(None);
        ctx.font_atlas().try_claim_legacy_renderer().unwrap().build();
        ctx.io_mut().set_display_size([640.0, 480.0]);
        ctx.io_mut().set_delta_time(1.0 / 60.0);
        let ui = ctx.frame();
        crate::probe::begin();
        ui.window("Preview")
            .size([360.0, 360.0], dear_imgui_rs::Condition::Always)
            .build(|| {
                for (id, h) in [("short", 64.0), ("full", 200.0)] {
                    let [x, y] = ui.cursor_screen_pos();
                    super::super::audit::begin();
                    let cmd = EmptyAction { label: "Enable Live World", id, does: "Starts it", off: None };
                    assert!(!empty_card(ui, [240.0, h], theme::icon::MAP, "Live World is off",
                        "Preview this level while the simulation stays paused.", Some(cmd)));
                    let rows = super::super::overlay::overlay_texts();
                    assert_eq!(rows.is_empty(), id == "short");
                    let bounds = [x + 12.0, y + 12.0, x + 228.0, y + h - 12.0];
                    assert!(super::super::overlay::check_overlay(&rows, Some(bounds)).is_empty());
                    let cmd = crate::probe::items().into_iter().find(|i| i.label.ends_with(&format!("###{id}"))).unwrap();
                    let [l, t, r, b] = cmd.rect;
                    assert!(l >= bounds[0] && r <= bounds[2] && t >= bounds[1] && b <= bounds[3]);
                    assert!(rows.iter().all(|row| row.rect[3] < t));
                }
            });
        let _ = ctx.render_legacy();
    }
}
