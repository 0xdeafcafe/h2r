//! What a conversation has beside its words while it works, waits or is
//! listed: the last steps under the present one, what may be done with an
//! answer, a message that waits, a choice of a question, a conversation in
//! the list, who can answer, and how many answers came further down
//! (docs/apps/studio/component-kit.md, "What a conversation is made of").

use dear_imgui_rs::Ui;

use super::{AFTER_MARK, STEP, place};
use crate::theme;
use crate::ui::kit::button::Button;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::motion;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, hair, label, line, mid, over, passed_by, text, touch};
use crate::ui::kit::words;

/// The line beside the last steps, how far their words are from the left, and
/// the room between them and the line they are under.
const RAIL: f32 = 7.0;
const LIVE_LEFT: f32 = 24.0;
const LIVE_OVER: f32 = 6.0;

/// One of the last steps under what works now.
pub(crate) struct Live<'a> {
    pub words: &'a str,
    /// What came of it.
    pub came: &'a str,
    /// It did not work.
    pub bad: bool,
}

/// How tall [`live`] is with `n` steps.
pub(crate) fn live_height(n: usize) -> f32 {
    if n == 0 { 0.0 } else { LIVE_OVER + n as f32 * STEP }
}

/// The last steps, one under another beside a line. They are read, not
/// pressed: the line over them folds all of them open.
pub(crate) fn live(ui: &Ui, all: &[Live<'_>], width: f32) {
    if all.is_empty() {
        return;
    }
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let top = y + LIVE_OVER;
    let foot = top + all.len() as f32 * STEP;
    fill(&dl, [x + RAIL, top], [x + RAIL + 1.0, foot], t::STEP_RAIL);
    for (n, step) in all.iter().enumerate() {
        let row = top + n as f32 * STEP;
        let left = x + LIVE_LEFT;
        let came = ui.calc_text_size(step.came)[0].ceil().min(width * 0.5);
        text(ui, &dl, x + width - came, row, STEP, came + 1.0, if step.bad { t::GOLD } else { t::DIM }, step.came);
        let end = if step.came.is_empty() { x + width } else { x + width - came - space::WORD };
        text(ui, &dl, left, row, STEP, end - left, t::DIM, step.words);
        place("live", [left, row], [x + width, row + STEP]);
    }
    end_at(ui, [x, foot]);
}

/// Something that can be done with an answer.
pub(crate) struct Act<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub words: &'a str,
    pub does: &'a str,
    /// Why it cannot be done now.
    pub off: Option<&'a str>,
}

/// The room at the sides of an [`Act`], its icon, and how tall it is.
const ACT: [f32; 3] = [6.0, 13.0, 22.0];
const ACTS_APART: f32 = 2.0;

/// What can be done with the answer over it, quiet until it is pointed at.
/// The words stand under the answer's, so the first ground begins a little
/// left of them. The one pressed.
pub(crate) fn acts(ui: &Ui, all: &[Act<'_>], width: f32) -> Option<usize> {
    let [pad, side, tall] = ACT;
    let [x, y] = ui.cursor_screen_pos();
    let end = x + width;
    let mut left = x - pad;
    let mut hit = None;
    for (n, act) in all.iter().enumerate() {
        let whole = 2.0 * pad + side + 5.0 + ui.calc_text_size(act.words)[0].ceil();
        // With no room for its words the icon says it, and the tip in full.
        let wide = if left + whole > end { 2.0 * pad + side } else { whole };
        ui.set_cursor_screen_pos([left, y]);
        let on = {
            let _off = crate::ui::kit::touch::disabled::off(ui, act.off);
            touch(ui, &label(act.words, act.id), [wide, tall], &Tip::new(act.words, act.does))
        };
        let dl = theme::paint();
        let lit = act.off.is_none() && (on.hovered || on.focused);
        if lit {
            fill(&dl, on.min, on.max, if on.held { t::BUTTON_PRESS } else { t::FIELD_HOVER });
        }
        icon::draw_at(ui, act.icon, [left + pad, mid(y, tall, side)], side, if act.off.is_some() { 0.45 } else { 1.0 });
        let ink = if act.off.is_some() { t::DISABLED } else if lit { t::TEXT } else { t::DIM };
        let from = left + pad + side + 5.0;
        if wide == whole {
            text(ui, &dl, from, y, tall, left + wide - pad - from + 1.0, ink, act.words);
        }
        on.ring(ui, &dl, false);
        place("act", on.min, on.max);
        if on.clicked && act.off.is_none() {
            hit = Some(n);
        }
        left += wide + ACTS_APART;
    }
    end_at(ui, [x, y + tall]);
    hit
}

/// How tall a message that waits is, over the box.
const WAITS: f32 = 26.0;

/// A message that waits its turn. Pressed, it is to be changed.
pub(crate) fn waits(ui: &Ui, id: &str, said: &str, note: &str, does: &str, width: f32) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let on = touch(ui, &label(said, id), [width, WAITS], &Tip::new(said, does));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::TALK_CARD, t::FIELD_HOVER, t::BUTTON_PRESS));
    icon::draw(ui, Icon::Clock, [x + space::WORD, mid(y, WAITS, size::ICON)]);
    let wide = ui.calc_text_size(note)[0].ceil();
    let right = x + width - space::WORD - wide;
    text(ui, &dl, right, y, WAITS, wide + 1.0, t::DIM, note);
    let left = x + space::WORD + AFTER_MARK;
    text(ui, &dl, left, y, WAITS, right - space::WORD - left, t::LABEL, said);
    on.ring(ui, &dl, false);
    place("waits", on.min, on.max);
    end_at(ui, [x, y + WAITS]);
    on.clicked
}

/// One of the answers to a question.
pub(crate) struct Choose<'a> {
    pub id: &'a str,
    pub words: &'a str,
    /// What picking it means.
    pub means: &'a str,
    /// Its number in the list, from 1, and how many there are. The key of the
    /// number picks it.
    pub number: usize,
    pub of: usize,
    pub on: bool,
    /// More than one can be picked.
    pub several: bool,
}

/// How tall a [`Choose`] is, the mark in it, and the room at its sides.
const CHOICE: [f32; 3] = [30.0, 12.0, 10.0];
/// The keys that pick one.
const NUMBERS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];

impl Choose<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let [tall, side, pad] = CHOICE;
        let [x, y] = ui.cursor_screen_pos();
        let does = if self.means.is_empty() { "Picks this answer" } else { self.means };
        let key = self.number.checked_sub(1).and_then(|n| NUMBERS.get(n)).map_or(Bound::None, |key| Bound::Own(key));
        let on = touch(ui, &label(self.words, self.id), [width, tall], &Tip::new(self.words, does).key(key));
        let dl = theme::paint();
        let rest = if self.on { t::SELECTED_CARD } else { t::BUTTON };
        fill(&dl, on.min, on.max, if self.on { rest } else { on.ease(rest, t::BUTTON_HOVER, t::BUTTON_PRESS) });
        if self.on {
            line(&dl, on.min, on.max, t::LINK);
        }
        let mark = [x + pad, mid(y, tall, side)];
        if self.several {
            line(&dl, mark, mark.map(|v| v + side), if self.on { t::LINK } else { t::TICK_EDGE });
            if self.on {
                fill(&dl, mark.map(|v| v + 3.0), mark.map(|v| v + side - 3.0), t::LINK);
            }
        } else {
            let middle = mark.map(|v| v + side * 0.5);
            let (radius, thick) = if self.on { (side * 0.5 - 2.0, 4.0) } else { (side * 0.5 - 0.5, 1.0) };
            dl.add_circle(middle, radius, theme::ink(if self.on { t::LINK } else { t::TICK_EDGE })).thickness(thick).build();
        }
        let note = if self.on { format!("{} of {}", self.number, self.of) } else { self.number.to_string() };
        let wide = ui.calc_text_size(&note)[0].ceil();
        let right = x + width - pad - wide;
        text(ui, &dl, right, y, tall, wide + 1.0, t::DIM, &note);
        let left = x + pad + side + space::WORD;
        text(ui, &dl, left, y, tall, right - space::WORD - left, t::TEXT, self.words);
        on.ring(ui, &dl, false);
        place("choice", on.min, on.max);
        end_at(ui, [x, y + tall]);
        on
    }
}

/// What stands before the name of a conversation in the list.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mark {
    None,
    Dot([f32; 4]),
    /// It works.
    Ring,
}

/// A conversation in the list: its name, and under it what it waits for or
/// did last.
pub(crate) struct Chat<'a> {
    pub id: &'a str,
    /// The id of the button that has its menu.
    pub more: &'a str,
    pub mark: Mark,
    pub name: &'a str,
    pub line: &'a str,
    /// At the right: what it is about, and when.
    pub note: &'a str,
    /// The one that was open last.
    pub here: bool,
}

/// The room at the sides of a [`Chat`] and over its name, a line of it, and
/// its dot.
const CHAT: [f32; 2] = [12.0, 5.0];
const CHAT_LINE: f32 = 17.0;
const CHAT_DOT: f32 = 7.0;
const CHAT_GAP: f32 = 6.0;

/// What happened to a [`Chat`].
pub(crate) struct ChatHit {
    pub at: Touch,
    /// Its button was pressed.
    pub more: bool,
}

impl Chat<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> ChatHit {
        let [x, y] = ui.cursor_screen_pos();
        let tall = size::TWO_LINE_ROW;
        let dots = CHAT[0] + size::ICON + space::ICON;
        let on = touch(ui, &label(self.name, self.id), [width - dots, tall], &Tip::new(self.name, "Opens it, to read and go on with").note(self.line));
        let (min, max) = ([x, y], [x + width, y + tall]);
        let lit = over(ui, min, max) || on.focused;
        ui.set_cursor_screen_pos([x + width - dots, y]);
        let more = {
            // The menu key opens the same menu, so the ring passes it by.
            let _passed = passed_by(ui);
            touch(ui, &label("More", self.more), [dots, tall], &Tip::new("More", "Rename it, or delete it").key(Bound::Own("Menu")))
        };
        let layers = theme::Layers::split();
        layers.fills();
        let dl = theme::paint();
        let ground = if self.here { Some(t::SELECTED_IDLE) } else { lit.then_some(t::FIELD_HOVER) };
        if let Some(ground) = ground {
            fill(&dl, min, max, ground);
        }
        layers.labels();
        let dl = theme::paint();
        let top = y + CHAT[1];
        let mut left = x + CHAT[0];
        match self.mark {
            Mark::None => {}
            Mark::Dot(ink) => {
                let half = CHAT_DOT * 0.5;
                dl.add_circle([left + half, mid(top, CHAT_LINE, CHAT_DOT) + half], half, theme::ink(ink)).filled(true).build();
                place("dot", [left, mid(top, CHAT_LINE, CHAT_DOT)], [left + CHAT_DOT, mid(top, CHAT_LINE, CHAT_DOT) + CHAT_DOT]);
                left += CHAT_DOT + CHAT_GAP;
            }
            Mark::Ring => {
                motion::ring(ui, [left, mid(top, CHAT_LINE, size::ICON)]);
                left += size::ICON + CHAT_GAP;
            }
        }
        let mut end = x + width - CHAT[0];
        if lit || more.hovered {
            icon::draw(ui, Icon::More, [end - size::ICON, mid(top, CHAT_LINE, size::ICON)]);
            end -= size::ICON + CHAT_GAP;
        }
        let note = ui.calc_text_size(self.note)[0].ceil().min(width * 0.5);
        text(ui, &dl, end - note, top, CHAT_LINE, note + 1.0, t::DIM, self.note);
        {
            let _bold = words::push_bold(ui);
            text(ui, &dl, left, top, CHAT_LINE, end - note - space::WORD - left, t::TEXT, self.name);
        }
        text(ui, &dl, x + CHAT[0], top + CHAT_LINE, CHAT_LINE, width - 2.0 * CHAT[0], t::DIM, self.line);
        on.ring(ui, &dl, false);
        drop(layers);
        place("chat", min, max);
        end_at(ui, [x, y + tall]);
        ChatHit { more: more.clicked, at: Touch { min, max, ..on } }
    }
}

/// How tall one who can answer is, and the button at its right.
const WHO: f32 = 48.0;

/// One who can answer: its name, how it stands, and the one thing that gets
/// it ready. Whether that was pressed.
pub(crate) fn who(ui: &Ui, name: &str, stands: &str, does: &Button<'_>, width: f32) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let max = [x + width, y + WHO];
    let dl = theme::paint();
    fill(&dl, [x, y], max, t::TALK_CARD);
    let wide = does.natural(ui).min(width * 0.5);
    let left = x + CHAT[0];
    let end = max[0] - CHAT[0] - wide;
    let top = mid(y, WHO, 2.0 * CHAT_LINE);
    {
        let _bold = words::push_bold(ui);
        text(ui, &dl, left, top, CHAT_LINE, end - space::WORD - left, t::TEXT, name);
    }
    text(ui, &dl, left, top + CHAT_LINE, CHAT_LINE, end - space::WORD - left, t::DIM, stands);
    ui.set_cursor_screen_pos([end, mid(y, WHO, size::BUTTON)]);
    let hit = does.width(wide).show(ui);
    place("who", [x, y], max);
    end_at(ui, [x, max[1]]);
    hit
}

/// How tall [`newest`] is, and the room at its sides.
const NEWEST: [f32; 2] = [24.0, 10.0];

/// How large [`newest`] is with `said` in it.
pub(crate) fn newest_size(ui: &Ui, said: &str) -> [f32; 2] {
    [ui.calc_text_size(said)[0].ceil() + size::ICON + CHAT_GAP + 2.0 * (NEWEST[1] + hair(ui)), NEWEST[0]]
}

/// Over the foot of a conversation that is read further up: goes to its end.
pub(crate) fn newest(ui: &Ui, id: &str, said: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let of = newest_size(ui, said);
    let on = touch(ui, &label(said, id), of, &Tip::new(said, "Goes to the end, and stays there as more comes"));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::SELECTED_CARD, t::BUTTON_HOVER, t::BUTTON_PRESS));
    line(&dl, on.min, on.max, t::LINK);
    icon::draw(ui, Icon::Down, [x + NEWEST[1], mid(y, of[1], size::ICON)]);
    let left = x + NEWEST[1] + size::ICON + CHAT_GAP;
    text(ui, &dl, left, y, of[1], on.max[0] - left, t::TEXT, said);
    on.ring(ui, &dl, false);
    place("newest", on.min, on.max);
    on.clicked
}
