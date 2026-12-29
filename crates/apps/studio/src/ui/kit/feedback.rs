//! What a page says back: progress, a message, a toast, and a place with
//! nothing in it.

pub(crate) mod badge;

mod panel;

use panel::{EMPTY_GLYPH, EmptyCopy, empty_glyph};

pub(crate) use panel::{
    empty_heading, empty_inline, empty_state, empty_state_action, empty_state_actions,
    empty_state_in, empty_state_keyed, loading_line, status_card, status_title, step,
};
#[cfg(feature = "native")]
pub(crate) use panel::banner;
#[cfg(feature = "native")]
pub(super) use panel::spinner;
#[cfg(test)]
pub(crate) use panel::{card_column, card_pad, card_top};

use dear_imgui_rs::Ui;

#[cfg(feature = "native")]
mod copy;
#[cfg(feature = "native")]
pub(crate) use copy::{MESSAGE_W, copy_line};

use super::button::{Button, Tone, Tool};
use super::icon::{self, Icon};
use super::layout::{Area, Pad, Stick};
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
    progress_labelled(ui, [width, h], done, t::ACCENT, "");
}

/// A progress bar with a status ink and an optional label.
pub(crate) fn progress_labelled(ui: &Ui, [width, height]: [f32; 2], done: Option<f32>, colour: [f32; 4], words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let end = [x + width, y + height];
    progress_in(ui, [x, y], end, done, colour);
    if !words.is_empty() {
        let inset = space::icon();
        let words_w = ui.calc_text_size(words)[0];
        let filled = width * done.unwrap_or(0.0).clamp(0.0, 1.0);
        let at = (filled + inset).min(width - words_w - inset).max(inset);
        let dl = theme::paint();
        let _clip = dl.clip([x, y], end);
        text(ui, &dl, x + at, y, height, (width - at - inset).max(0.0), t::TEXT, words);
    }
    ui.dummy([width, height]);
}

/// A progress part inside a row or over a picture, without taking layout space.
pub(crate) fn progress_at(ui: &Ui, min: [f32; 2], max: [f32; 2], done: Option<f32>) {
    progress_in(ui, min, max, done, t::ACCENT);
}

/// How much of a limit is used, 0 to 1, across the middle of `cell`.
#[cfg(feature = "native")]
pub(crate) fn meter(cell: Area, used: f32, colour: [f32; 4]) {
    if cell.is_empty() {
        return;
    }
    let ([x, y], [end, _]) = cell.corners();
    let top = mid(y, cell.height(), PROGRESS_HEIGHT);
    let foot = top + PROGRESS_HEIGHT;
    let dl = theme::paint();
    fill(&dl, [x, top], [end, foot], t::METER_TRACK);
    fill(&dl, [x, top], [x + cell.width() * used.clamp(0.0, 1.0), foot], colour);
}

/// Work a pane waits for, over what the pane has already: its name, how
/// much of it is done and a bar, with a line under it. Whether it was
/// pressed.
#[cfg(feature = "native")]
pub(crate) fn pane_work(ui: &Ui, id: &str, words: &str, amount: &str, done: Option<f32>, tip: &Tip<'_>) -> bool {
    let pad = size::READY_BAR;
    let tall = 2.0 * pad + size::BODY_LINE + PANE_WORK_GAP + PROGRESS_HEIGHT + 1.0;
    let whole = Area::here(ui, [ui.content_region_avail()[0], tall]);
    let on = super::touch::tight(ui, || super::touch::touch(ui, &super::touch::label(words, id), whole.size(), tip));
    let (a, b) = (on.min, on.max);
    let dl = theme::paint();
    if on.hovered {
        fill(&dl, a, b, t::BUTTON_HOVER);
    }
    let (left, right, top) = (a[0] + pad, b[0] - pad, a[1] + pad);
    let w = text(ui, &dl, left, top, size::BODY_LINE, right - left, t::TEXT, words);
    let amount_w = ui.calc_text_size(amount)[0].ceil();
    let at = (right - amount_w).max(left + w + space::WORD);
    text(ui, &dl, at, top, size::BODY_LINE, right - at + 1.0, t::DIM, amount);
    let bar = top + size::BODY_LINE + PANE_WORK_GAP;
    progress_at(ui, [left, bar], [right, bar + PROGRESS_HEIGHT], done);
    fill(&dl, [a[0], b[1] - 1.0], b, t::LINE);
    on.ring(ui, &dl, false);
    on.clicked
}

#[cfg(feature = "native")]
const PANE_WORK_GAP: f32 = 6.0;

const JOB_PAD: f32 = 12.0;
const JOB_EDGE: f32 = 1.0;
const JOB_HEIGHT: f32 = 2.0 * (JOB_PAD + JOB_EDGE) + size::BODY_LINE + space::WORD + PROGRESS_HEIGHT;

fn job_bounds(host: Area) -> Area {
    let bottom = 24.0_f32.min((host.height() - JOB_HEIGHT).max(0.0));
    host.inset(Stick::Bottom, [420.0, JOB_HEIGHT], Pad { bottom, ..Pad::sides(JOB_PAD, 0.0) })
}

#[test]
fn picture_job_is_centred_clear_of_the_foot() {
    let job = job_bounds(Area::new([12.0, 4.0], [600.0, 300.0]));
    assert_eq!(job.corners(), ([102.0, 226.0], [522.0, 280.0]));
    assert_eq!(job_bounds(Area::new([0.0; 2], [320.0, 60.0])).size(), [296.0, JOB_HEIGHT]);
}

/// A cancellable job over a live picture. Its own child takes the press
/// before the model behind it can pick a surface or begin a drag.
pub(crate) fn picture_job(ui: &Ui, [x, y, w, h]: [f32; 4], words: &str, stop: Button<'_>) -> bool {
    picture_job_at(ui, [x, y, w, h], words, None, stop)
}

/// A cancellable job that can show how many of its steps have finished.
pub(crate) fn picture_job_at(ui: &Ui, [x, y, w, h]: [f32; 4], words: &str, done: Option<f32>, stop: Button<'_>) -> bool {
    let mut pressed = false;
    let job = job_bounds(Area::new([x, y], [w, h]));
    job.overlay_controls(ui, "##picture-job", |area| {
        let dl = theme::paint();
        let (a, b) = area.paint(t::WINDOW).corners();
        line(&dl, a, b, t::LINE);
        let pad = (JOB_PAD + JOB_EDGE).min(((area.height() - size::field()) * 0.5).max(0.0));
        let content = area.pad(Pad::sides(JOB_PAD + JOB_EDGE, pad));
        let button = content.stick(Stick::Right, [stop.measured_width(ui), size::field()]);
        let width = content.width() - button.width() - JOB_PAD;
        if width > 0.0 {
            let ([left, top], [_, bottom]) = content.corners();
            text(ui, &dl, left, top, size::BODY_LINE, width, t::TEXT, words);
            progress_at(ui, [left, bottom - PROGRESS_HEIGHT], [left + width, bottom], done);
        }
        button.draw(ui, |slot| pressed = stop.beside_field().width(slot.width()).show(ui));
    });
    end_at(ui, [x, y + h]);
    pressed
}

fn progress_in(ui: &Ui, min: [f32; 2], max: [f32; 2], done: Option<f32>, colour: [f32; 4]) {
    let [x, y] = min;
    let width = max[0] - x;
    let dl = theme::paint();
    fill(&dl, min, max, t::FIELD);
    match done {
        Some(done) => fill(&dl, min, [x + width * done.clamp(0.0, 1.0), max[1]], colour),
        None => {
            let reduced = theme::motion::reduced();
            let along = if reduced { 0.5 } else { (ui.time() % 1.6 / 1.6) as f32 };
            let part = width * 0.25;
            let at = x - part + (width + part) * along;
            fill(&dl, [at.max(x), y], [(at + part).min(max[0]), max[1]], colour);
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

const MESSAGE_GAP: f32 = space::WORD;

/// A message in the page: its icon and one line.
pub(crate) fn message(ui: &Ui, level: Level, words: &str, width: f32) {
    message_lines(ui, level, words, width, false);
}

/// Something wrong: its icon, its name standing out, why it matters under
/// that, and what can be done about it side by side. The button pressed.
pub(crate) fn fault(ui: &Ui, level: Level, name: &str, why: &str, buttons: &[Button<'_>], width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    icon::draw_on(ui, &theme::paint(), level.icon(), [x, mid(y, size::BODY_LINE, size::ICON)], size::ICON, 1.0);
    let lead = size::ICON + MESSAGE_GAP;
    let mut hit = None;
    super::layout::column_wide(ui, width, |column| column.inset(Pad { left: lead, ..Pad::all(0.0) }, |column| {
        column.gap(space::ICON);
        column.put(|w| {
            let _bold = super::words::push_bold(ui);
            super::words::paragraph(ui, name, t::TEXT, w);
        });
        column.put(|w| super::words::paragraph(ui, &said(level, why), t::DIM, w));
        if buttons.is_empty() {
            return;
        }
        let sizes: Vec<_> = buttons.iter().map(|b| [b.natural(ui), size::button()]).collect();
        column.put(|w| super::layout::flow(ui, w, [space::EDGE; 2], &sizes, |n, cell| {
            if buttons[n].width(cell.width()).show(ui) {
                hit = Some(n);
            }
        }));
    }));
    hit
}

/// A message as long as it needs to be: its icon, and its words wrapped to
/// `width`.
pub(crate) fn explain(ui: &Ui, level: Level, words: &str, width: f32) {
    message_lines(ui, level, words, width, true);
}

/// How tall [`explain`] makes `words` at `width`.
pub(crate) fn explained_height(ui: &Ui, level: Level, words: &str, width: f32) -> f32 {
    let room = (width - size::ICON - MESSAGE_GAP).max(1.0);
    let words = ui.calc_text_size_with_opts(&*said(level, words), false, room)[1];
    size::MESSAGE_ROW.max((words + 2.0 * mid(0.0, size::MESSAGE_ROW, ui.text_line_height())).ceil())
}

/// The words of a message. One that says something is wrong always has some:
/// this is the one place they are drawn from.
fn said(level: Level, words: &str) -> std::borrow::Cow<'_, str> {
    match level {
        Level::Warning | Level::Error => plain::error(words),
        Level::Info | Level::Done => plain::shown(words),
    }
}

#[test]
fn what_is_wrong_is_always_said() {
    for level in Level::ALL {
        let wrong = matches!(level, Level::Warning | Level::Error);
        for blank in ["", " ", "\n"] {
            assert_eq!(!said(level, blank).trim().is_empty(), wrong, "{level:?} {blank:?}");
        }
        assert_eq!(said(level, "The disc is gone"), "The disc is gone");
    }
}

fn message_lines(ui: &Ui, level: Level, words: &str, width: f32, wrap: bool) {
    let words = said(level, words);
    let flat;
    let words = if !wrap && words.contains(['\n', '\r']) {
        flat = words.split_whitespace().collect::<Vec<_>>().join(" ");
        &flat
    } else {
        words.as_ref()
    };
    let [x, y] = ui.cursor_screen_pos();
    let width = width.max(1.0);
    let row = size::MESSAGE_ROW;
    let dl = theme::paint();
    let _clip = dl.clip([x, y], [x + width, ui.window_pos()[1] + ui.window_size()[1]]);
    icon::draw_on(ui, &dl, level.icon(), [x, mid(y, row, size::ICON)], size::ICON, 1.0);
    let words_w = ui.calc_text_size(words)[0];
    let gap = if !wrap && words_w + size::ICON + MESSAGE_GAP > width
        && words_w + size::ICON + space::ICON <= width
    {
        space::ICON
    } else {
        MESSAGE_GAP
    };
    let lead = size::ICON + gap;
    let mut height = row;
    if wrap && width > lead {
        let room = width - lead;
        let line_h = ui.text_line_height();
        let top = mid(y, row, line_h);
        ui.set_cursor_screen_pos([x + lead, top]);
        super::words::paragraph(ui, words, t::TEXT, room);
        height = row.max(ui.item_rect_size()[1] + 2.0 * (top - y));
        ui.set_cursor_screen_pos([x, y]);
    } else {
        text(ui, &dl, x + lead, y, row, width - lead, t::TEXT, words);
    }
    if wrap {
        ui.dummy([width, height]);
    } else {
        super::touch::tight(ui, || ui.dummy([width, height]));
    }
}

/// How wide a [`state`] that says `words` is.
pub(crate) fn state_width(ui: &Ui, words: &str) -> f32 {
    ui.calc_text_size(words)[0].ceil() + 2.0 * space::word()
}

/// How the thing before it stands, in a word or two in a thin box, as tall
/// as a field: `Sent`, `Waiting`. `level` colours the words, `None` leaves
/// them dim. It takes no press and no key; its tooltip says why it is so.
pub(crate) fn state(ui: &Ui, id: &str, level: Option<Level>, tip: &Tip<'_>) {
    let on = aside(ui, || touch(ui, &label(tip.name, id), [state_width(ui, tip.name), size::field()], &tip.only_says()));
    let dl = theme::paint();
    line(&dl, on.min, on.max, t::BUTTON_LINE);
    let x = on.min[0] + space::word();
    text(ui, &dl, x, on.min[1], size::field(), on.max[0] - x, level.map_or(t::DIM, Level::colour), tip.name);
}

/// The place a status line takes over a picture.
#[derive(Clone, Copy)]
pub(crate) enum PictureNotice {
    /// A quiet line in the middle while the picture is prepared.
    Waiting,
    /// A framed line at the top while the game is busy.
    Busy,
}

/// A status line on a picture without taking any of its layout space.
pub(crate) fn picture_notice(ui: &Ui, [x, y, w, h]: [f32; 4], words: &str, notice: PictureNotice) {
    let pad = match notice {
        PictureNotice::Waiting => [2.0 * space::edge(), 0.0],
        PictureNotice::Busy => space::dialog_inset(),
    };
    let inset = if matches!(notice, PictureNotice::Busy) { 2.0 * space::edge() } else { 0.0 };
    let words = crate::ui::kit::words::fit(ui, words, (w - 2.0 * pad[0] - inset).max(1.0));
    let measured = ui.calc_text_size(&words);
    let text_h = if matches!(notice, PictureNotice::Waiting) { ui.text_line_height() } else { measured[1] };
    let size = [measured[0] + 2.0 * pad[0], text_h + 2.0 * pad[1]];
    let left = (x + (w - size[0]).max(0.0) * 0.5).round();
    let top = match notice {
        PictureNotice::Waiting => (y + (h - text_h).max(0.0) * 0.45).round(),
        PictureNotice::Busy => (y + space::edge()).round(),
    };
    let dl = theme::paint();
    if matches!(notice, PictureNotice::Busy) {
        let end = [left + size[0], top + size[1]];
        fill(&dl, [left, top], end, theme::faded(theme::look_colour(theme::BG), 0.88));
        line(&dl, [left, top], end, t::LINE);
    }
    let at = if matches!(notice, PictureNotice::Waiting) {
        [(x + (w - measured[0]).max(0.0) * 0.5).round(), top]
    } else {
        [left + pad[0], top + pad[1]]
    };
    dl.add_text(at, theme::ink(t::DIM), &words);
    super::overlay::record_overlay(&words, at, [measured[0], text_h]);
}

/// Notices over the top right of a picture, outside its layout and hit areas.
pub(crate) fn picture_toasts<'a>(
    ui: &Ui,
    [x, y, width, height]: [f32; 4],
    notices: impl IntoIterator<Item = (&'a str, Level)>,
) {
    const MAX_WIDTH: f32 = 390.0;
    let [px, py] = space::dialog_inset();
    let width_of_text = (width - 2.0 * (space::edge() + px)).min(MAX_WIDTH);
    if width_of_text < 4.0 * space::edge() {
        return;
    }
    let dl = theme::paint();
    let _clip = dl.clip([x, y], [x + width, y + height]);
    let right = x + width - space::edge();
    let mut top = y + space::edge();
    for (words, level) in notices {
        if top >= y + height - space::edge() {
            break;
        }
        let words = words.split_whitespace().collect::<Vec<_>>().join(" ");
        let words = crate::ui::kit::words::wrap_lines(ui, &words, width_of_text).join("\n");
        let [tw, th] = ui.calc_text_size(&words);
        let left = right - tw.min(width_of_text) - 2.0 * px;
        let bottom = top + th + 2.0 * py;
        toast_face(&dl, [left, top], [right, bottom], level);
        let _text_clip = dl.clip([left + px, top], [right - px, bottom]);
        dl.add_text([left + px, top + py], theme::ink(t::TEXT), &words);
        top = bottom + space::icon();
    }
}

/// A notice's flat face, its edge in the colour of what it is.
fn toast_face(dl: &theme::Paint, a: [f32; 2], b: [f32; 2], level: Level) {
    fill(dl, a, b, t::POPUP);
    line(dl, a, b, level.colour());
}

/// What was pressed of a [`toast`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ToastHit {
    Act,
    Close,
}

/// A message that comes and goes over the page, with the one thing there
/// is to do about it ("" for none), in `room` points. Words with no room are
/// cut, and read whole under the pointer.
pub(crate) fn toast(ui: &Ui, id: &str, level: Level, words: &str, act: &str, does: &str, room: f32) -> Option<ToastHit> {
    let height = size::field().max(size::button()).max(size::ICON) + 10.0;
    let shown = said(level, words);
    let [x, y] = ui.cursor_screen_pos();
    let act_id = format!("{id}-act");
    let button = Button::new(&act_id, act, does).tone(Tone::Link);
    let act_w = if act.is_empty() { 0.0 } else { button.natural(ui) + space::word() };
    let beside = space::word() + size::ICON + space::icon() + space::word() + act_w + size::field() + space::icon();
    let words = crate::ui::kit::words::fit(ui, &shown, (room - beside).max(1.0));
    let words_w = ui.calc_text_size(&words)[0];
    let w = beside + words_w;
    let b = [x + w, y + height];
    let dl = theme::paint();
    toast_face(&dl, [x, y], b, level);
    let mut at = x + space::word();
    icon::draw(ui, level.icon(), [at, mid(y, height, size::ICON)]);
    at += size::ICON + space::icon();
    text(ui, &dl, at, y, height, words_w + 1.0, t::TEXT, &words);
    if words != *shown && ui.is_window_hovered() && ui.is_mouse_hovering_rect([at, y], [at + words_w, b[1]]) {
        super::tips::tooltip_data_now(ui, &crate::ui::kit::words::wrap_lines(ui, &shown, size::FORM_W));
    }
    at += words_w + space::word();
    let mut hit = None;
    if !act.is_empty() {
        ui.set_cursor_screen_pos([at, mid(y, height, size::button())]);
        if button.show(ui) {
            hit = Some(ToastHit::Act);
        }
        at += act_w;
    }
    ui.set_cursor_screen_pos([at, mid(y, height, size::field())]);
    if Tool::new(&format!("{id}-close"), Icon::Close, "Dismiss", "Puts the message away").key(Bound::None).side(size::field()).show(ui) {
        hit = Some(ToastHit::Close);
    }
    end_at(ui, [x, b[1] + space::icon()]);
    hit
}

/// A pane with nothing in it, where nothing is wrong and nothing is to be
/// done about it: one quiet line, in the middle.
pub(crate) fn quiet(ui: &Ui, words: &str, [w, h]: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let shown = crate::ui::kit::words::fit(ui, words, (w - 2.0 * space::EDGE).max(1.0));
    let wide = ui.calc_text_size(&shown)[0].ceil();
    let at = [(x + (w - wide) * 0.5).max(x).round(), mid(y, h, size::row()).max(y)];
    text(ui, &theme::paint(), at[0], at[1], size::row(), wide + 1.0, t::DIM, &shown);
    ui.dummy([w.max(1.0), h.max(1.0)]);
}

/// A place with nothing in it: what it is for, and the button that puts
/// something there, if there is one. Whether it was pressed.
pub(crate) fn empty(ui: &Ui, id: &str, icon: Icon, words: &str, hint: &str, act: Option<(&str, &str)>, area: [f32; 2]) -> bool {
    empty_keyed(ui, id, icon, words, hint, act.map(|(words, does)| (words, does, Bound::None)), area)
}

/// [`empty`] whose button a key presses too.
pub(crate) fn empty_keyed(ui: &Ui, id: &str, icon: Icon, words: &str, hint: &str, act: Option<(&str, &str, Bound)>, area: [f32; 2]) -> bool {
    let button = act.map(|(words, does, key)| Button::new(id, words, does).key(key));
    empty_choices(ui, icon, words, hint, button.as_slice(), area).is_some()
}

/// [`empty`] with more than one way to put something there, side by side.
/// Which was pressed.
pub(crate) fn empty_choices(ui: &Ui, icon: Icon, words: &str, hint: &str, buttons: &[Button<'_>], area: [f32; 2]) -> Option<usize> {
    let draw_icon = |_: &theme::Paint, at, side| icon::draw_at(ui, icon, at, side, 0.8);
    let wrong = matches!(icon, Icon::Warning | Icon::Error) && hint.trim().is_empty();
    let hint = if wrong { plain::NO_REASON } else { hint };
    empty_contents(ui, area, words, hint, buttons, None, Some(draw_icon), false)
}

/// The action that can fill an empty preview.
pub(crate) struct EmptyAction<'a> {
    pub label: &'a str,
    pub id: &'a str,
    pub does: &'a str,
    pub off: Option<&'a str>,
}

/// An empty pane painted over a live input surface, such as a terminal
/// waiting for its first output. Its original hit areas stay in place.
pub(crate) fn empty_overlay(ui: &Ui, glyph: &str, title: &str, hint: &str) {
    let ([x, y], [w, h]) = (ui.window_pos(), ui.window_size());
    let inset = space::dialog_inset()[0];
    let room = (w - 2.0 * inset).clamp(1.0, size::EMPTY_WIDTH);
    let glyph_h = if glyph.is_empty() { 0.0 } else { EMPTY_GLYPH + space::WORD };
    let copy = EmptyCopy::new(ui, title, hint, room, [1, 1]);
    let centre = x + w * 0.5;
    let total = glyph_h + copy.height();
    let top = mid(y, h, total).max(y);
    let dl = theme::paint();
    let _clip = dl.clip([x, y], [x + w, y + h]);
    if glyph_h > 0.0 {
        empty_glyph(ui, &dl, [centre, top], glyph, t::DIM);
    }
    copy.paint(ui, &dl, centre, top + glyph_h, false);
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
        (button, label(cmd.label, cmd.id))
    });
    let (button, audit) = button.unzip();
    let draw_icon = |dl: &theme::Paint, [x, y]: [f32; 2], side: f32| {
        empty_glyph(ui, dl, [x + side * 0.5, y], glyph, t::LINK);
    };
    empty_contents(ui, area, title, hint, button.as_slice(), audit, (!glyph.is_empty()).then_some(draw_icon), true).is_some()
}

fn empty_contents(
    ui: &Ui,
    [w, h]: [f32; 2],
    words: &str,
    hint: &str,
    buttons: &[Button<'_>],
    audit_label: Option<String>,
    draw_icon: Option<impl FnOnce(&theme::Paint, [f32; 2], f32)>,
    card: bool,
) -> Option<usize> {
    let (words, hint) = (plain::shown(words), plain::shown(hint));
    let [x, y] = ui.cursor_screen_pos();
    let pad = if card { space::dialog_margin() } else { space::EDGE };
    let width = (w - 2.0 * pad).clamp(1.0, size::EMPTY_WIDTH);
    let centre = x + w * 0.5;
    let left = |width: f32| (centre - width * 0.5).round();
    let room = (h - 2.0 * pad).max(0.0);
    // As many as fit in one row, the first of them first.
    let mut buttons_w = 0.0_f32;
    let fit: Vec<(&Button<'_>, f32)> = buttons
        .iter()
        .map(|button| (button, button.measured_width(ui)))
        .take_while(|(_, wide)| {
            let gap = if buttons_w > 0.0 { space::WORD } else { 0.0 };
            let fits = room >= size::button() && buttons_w + gap + wide <= width;
            if fits {
                buttons_w += gap + wide;
            }
            fits
        })
        .collect();
    let button_h = if fit.is_empty() { 0.0 } else { size::button() };
    let text_room = (room - button_h - space::WORD).max(0.0);
    let [title_rows, hint_rows] = preview_lines(text_room, size::row(), ui.text_line_height());
    let copy = EmptyCopy::new(ui, &words, &hint, width, [title_rows, hint_rows]);
    let gap = if !fit.is_empty() && copy.height() > 0.0 { space::WORD } else { 0.0 };
    let without_icon = copy.height() + gap + button_h;
    let glyph_h = EMPTY_GLYPH + space::WORD;
    let draw_icon = draw_icon.filter(|_| width >= EMPTY_GLYPH && room >= without_icon + glyph_h);
    let total = without_icon + if draw_icon.is_some() { glyph_h } else { 0.0 };
    let mut at = mid(y, h, total).max(y);
    let dl = theme::paint();
    if card && total > 0.0 {
        let used = copy.width
            .max(buttons_w)
            .max(draw_icon.as_ref().map_or(0.0, |_| EMPTY_GLYPH));
        let a = [(left(used) - pad).max(x), (at - pad).max(y)];
        let b = [(left(used) + used + pad).min(x + w), (at + total + pad).min(y + h)];
        fill(&dl, a, b, t::DOCUMENT);
        line(&dl, a, b, t::LINE);
        super::overlay::keep_out(ui, [a[0], a[1], b[0], b[1]]);
    }
    if let Some(draw) = draw_icon {
        draw(&dl, [left(EMPTY_GLYPH), at], EMPTY_GLYPH);
        at += glyph_h;
    }
    {
        let _clip = dl.clip([x, y], [x + w, y + h]);
        copy.paint(ui, &dl, centre, at, card);
    }
    at += copy.height() + gap;
    if copy.clipped && ui.is_mouse_hovering_rect([x, y], [x + w, at]) {
        if hint.is_empty() {
            crate::ui::kit::tips::now(ui, words.as_ref());
        } else {
            crate::ui::kit::tips::now(ui, format!("{words} · {hint}"));
        }
    }
    let mut hit = None;
    let mut from = left(buttons_w);
    for (n, (button, wide)) in fit.iter().enumerate() {
        ui.set_cursor_screen_pos([from, at]);
        if button.show(ui) {
            hit = Some(n);
        }
        if let Some(audit_label) = &audit_label {
            super::audit::record(super::audit::Kind::Action, audit_label);
        }
        from += wide + space::WORD;
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, h]);
    hit
}

fn preview_lines(room: f32, title: f32, line: f32) -> [usize; 2] {
    let hint = ((room - title - space::FIELD) / line).floor() as usize;
    [usize::from(room >= title), hint.min(3)]
}

#[cfg(test)]
#[test]
fn preview_copy_keeps_hints_under_a_visible_title() {
    assert_eq!(preview_lines(12.0, 20.0, 12.0), [0, 0]);
    assert_eq!(preview_lines(24.0, 20.0, 12.0), [1, 0]);
    assert_eq!(preview_lines(36.0, 20.0, 12.0), [1, 1]);
    assert_eq!(preview_lines(200.0, 20.0, 12.0), [1, 3]);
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
