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
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + h], t::FIELD);
    match done {
        Some(done) => fill(&dl, [x, y], [x + width * done.clamp(0.0, 1.0), y + h], t::ACCENT),
        None => {
            let reduced = theme::motion::reduced();
            let along = if reduced { 0.5 } else { (ui.time() % 1.6 / 1.6) as f32 };
            let part = width * 0.25;
            let at = x - part + (width + part) * along;
            fill(&dl, [at.max(x), y], [(at + part).min(x + width), y + h], t::ACCENT);
            if !reduced {
                crate::perf::keep_drawing("progress");
            }
        }
    }
    ui.dummy([width, h]);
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
    let at = x + size::ICON + space::icon();
    text(ui, &theme::paint(), at, y, size::row(), x + width - at, t::TEXT, words);
    ui.dummy([width, size::row()]);
}

/// A message as long as it needs to be: its icon, and its words wrapped to
/// `width`.
pub(crate) fn explain(ui: &Ui, level: Level, words: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    icon::draw(ui, level.icon(), [x, y]);
    let lead = size::ICON + space::icon();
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
    let on = aside(ui, || touch(ui, &label(tip.name, id), [state_width(ui, tip.name), size::field()], tip));
    let dl = theme::paint();
    line(&dl, on.min, on.max, t::BUTTON_LINE);
    let x = on.min[0] + space::WORD;
    text(ui, &dl, x, on.min[1], size::field(), on.max[0] - x, level.map_or(t::DIM, Level::colour), tip.name);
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
    let w = 3.0 + space::WORD + size::ICON + space::icon() + words_w + space::WORD + act_w + size::field() + space::icon();
    let b = [x + w, y + H];
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::POPUP);
    line(&dl, [x, y], b, t::BUTTON_LINE);
    fill(&dl, [x, y], [x + 3.0, b[1]], level.colour());
    let mut at = x + 3.0 + space::WORD;
    icon::draw(ui, level.icon(), [at, mid(y, H, size::ICON)]);
    at += size::ICON + space::icon();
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
    ui.set_cursor_screen_pos([at, mid(y, H, size::field())]);
    if Tool::new(&format!("{id}-close"), Icon::Close, "Dismiss", "Puts the message away").key(Bound::None).side(size::field()).show(ui) {
        hit = Some(ToastHit::Close);
    }
    end_at(ui, [x, b[1] + space::icon()]);
    hit
}

/// A place with nothing in it: what it is for, and the button that puts
/// something there, if there is one. Whether it was pressed.
pub(crate) fn empty(ui: &Ui, id: &str, icon: Icon, words: &str, hint: &str, act: Option<(&str, &str)>, area: [f32; 2]) -> bool {
    empty_keyed(ui, id, icon, words, hint, act.map(|(words, does)| (words, does, Bound::None)), area)
}

/// [`empty`] whose button a key presses too.
pub(crate) fn empty_keyed(ui: &Ui, id: &str, icon: Icon, words: &str, hint: &str, act: Option<(&str, &str, Bound)>, area: [f32; 2]) -> bool {
    let (words, hint) = (plain::shown(words), plain::shown(hint));
    let (words, hint) = (&*words, &*hint);
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let tall = 24.0 + space::WORD + 2.0 * size::row() + if act.is_some() { size::BUTTON + space::WORD } else { 0.0 };
    let mut at = y + ((area[1] - tall) * 0.5).max(0.0).round();
    let mid = |w: f32| (x + ((area[0] - w) * 0.5).max(0.0)).round();
    icon::draw_at(ui, icon, [mid(24.0), at], 24.0, 0.8);
    at += 24.0 + space::WORD;
    for (line, ink) in [(words, t::TEXT), (hint, t::DIM)] {
        let w = ui.calc_text_size(line)[0].min(area[0]);
        text(ui, &dl, mid(w), at, size::row(), area[0], ink, line);
        at += size::row();
    }
    let mut hit = false;
    if let Some((words, does, key)) = act {
        let button = Button::new(id, words, does).key(key);
        ui.set_cursor_screen_pos([mid(button.natural(ui)), at + space::WORD]);
        hit = button.show(ui);
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy(area);
    hit
}
