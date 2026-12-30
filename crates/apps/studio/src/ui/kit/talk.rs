//! What a conversation is made of beside its text ([`super::markdown`]):
//! the box that is typed in with the labels over it, a message, the line of
//! what works now and the one it folds to, its steps, a change as a card
//! with the picture of before and after, and what may be asked first
//! (docs/apps/studio/component-kit.md, "What a conversation is made of").

pub(crate) mod states;

use std::cell::Cell;

use dear_imgui_rs::{InputTextCallback, InputTextMultilineFlags, Key, MouseButton, MouseCursor, Ui};

use super::button::Button;
use super::card::{Shown, cover, cover_uv};
use super::field::{CaretEnd, bare, item_focused};
use super::icon::{self, Icon};
use super::layout::{Area, Len, Pad, Stick, across, flow};
use super::markdown;
use super::motion::{self, Swap, ease};
use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, text, touch};
use super::words;
use crate::theme;
use crate::theme::motion::{MAX_STEP, reduced};

/// The most lines the box shows at once, and the least it is tall: there is
/// room for three lines already with one in it.
const LINES: f32 = 10.0;
const COMPOSER_MIN: f32 = 3.0 * LINE + 2.0 * COMPOSER_PAD[1];
/// From the box's edge to what is typed.
const COMPOSER_PAD: [f32; 2] = [10.0, 8.0];
/// A line of plain words here.
const LINE: f32 = 16.0;
/// A message of the owner's: the widest it is, and the room round its words.
const MESSAGE: f32 = 310.0;
const MESSAGE_PAD: [f32; 2] = [12.0, 8.0];
/// The coloured edge along the top of a card, and the room in one.
const EDGE: f32 = 2.0;
const CARD_PAD: Pad = Pad { left: 12.0, top: 10.0 + EDGE, right: 12.0, bottom: 12.0 };
/// The head and the foot of a change's card, and the room at their sides.
const HEAD: f32 = 32.0;
const FOOT: f32 = 40.0;
const SIDE: f32 = 10.0;
/// The line of what works now, the one it folds to, and a step.
pub(crate) const WORK: f32 = 22.0;
pub(crate) const FOLDED: f32 = 22.0;
pub(crate) const STEP: f32 = 20.0;
/// Where the words of either begin, after the mark.
pub(crate) const AFTER_MARK: f32 = size::ICON + space::WORD;
/// The dot of a step.
const DOT: f32 = 5.0;
/// How tall before and after are, for how wide.
const PAIR: f32 = 168.0 / 366.0;
/// The square that is held to move the line between them.
const KNOB: f32 = 20.0;
/// How near the edge the line comes before that side's name goes.
const NAMED: [f32; 2] = [0.16, 0.86];
/// A label over the box, and one of the three things to ask.
const LABEL_PAD: f32 = 6.0;
const LABEL_ICON: f32 = 14.0;
/// A picture over the box: it shows itself.
const LABEL_PICTURE: [f32; 2] = [72.0, 48.0];
const SUGGESTION: f32 = 34.0;
/// Send and Stop.
const GO: [f32; 2] = [28.0, 24.0];
const GO_OFF: f32 = 0.6;
/// The title of an empty conversation: how large its letters are, and a line.
const TITLE: [f32; 2] = [20.0, 26.0];
/// The tallest a picture is among the words.
const PICTURE: f32 = 180.0;

/// Where the parts were drawn in the last frame, for the test that lays a
/// panel out and holds it to its drawing.
#[cfg(test)]
pub(crate) mod placed {
    use std::cell::RefCell;

    thread_local! {
        static ALL: RefCell<Vec<(&'static str, [f32; 2], [f32; 2])>> = const { RefCell::new(Vec::new()) };
    }

    pub(super) fn add(name: &'static str, min: [f32; 2], max: [f32; 2]) {
        ALL.with_borrow_mut(|all| all.push((name, min, max)));
    }

    /// What was drawn since the last call, in order: its name, its corner
    /// and its size.
    pub(crate) fn take() -> Vec<(&'static str, [f32; 2], [f32; 2])> {
        let all = ALL.with_borrow_mut(std::mem::take);
        all.into_iter().map(|(name, a, b)| (name, a, [b[0] - a[0], b[1] - a[1]])).collect()
    }
}

#[cfg(test)]
use placed::add as place;
#[cfg(not(test))]
fn place(_: &'static str, _: [f32; 2], _: [f32; 2]) {}

fn composer_height(line: f32, text: f32) -> f32 {
    (text.clamp(line, LINES * line).ceil() + 2.0 * COMPOSER_PAD[1]).max(COMPOSER_MIN)
}

/// Where a message is typed. Return sends it and Shift and Return begins a
/// line; it grows with what is in it. It has no edge of its own: it stands
/// in a [`composer`].
pub(crate) struct Say<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// Dim words while nothing is typed.
    pub hint: &'a str,
    pub width: f32,
    /// It takes the keyboard now.
    pub take: bool,
}

/// What happened in a [`Say`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SayHit {
    pub sent: bool,
    /// What is typed goes into it.
    pub typing: bool,
}

impl Say<'_> {
    /// How tall it is with `value` in it.
    pub(crate) fn height(&self, ui: &Ui, value: &str) -> f32 {
        let line = ui.text_line_height();
        let room = (self.width - 2.0 * COMPOSER_PAD[0] - size::MARKER).max(1.0);
        // A line begun with nothing on it yet is one too.
        let value = format!("{value}.");
        let tall = ui.calc_text_size_with_opts(&value, false, room)[1];
        composer_height(line, tall)
    }

    /// `end` puts the caret at the end, once, when it is next typed in.
    pub(crate) fn show(&self, ui: &Ui, value: &mut String, end: &mut bool) -> SayHit {
        let [x, y] = ui.cursor_screen_pos();
        let tall = self.height(ui, value);
        let max = [x + self.width, y + tall];
        if self.take {
            ui.set_keyboard_focus_here();
        }
        let was = value.clone();
        // The first line stands in the middle of one of the page's.
        let pad = [COMPOSER_PAD[0], COMPOSER_PAD[1] + ((LINE - ui.text_line_height()) * 0.5).max(0.0)];
        theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, pad);
        // Dear ImGui normally accepts a multiline box on Ctrl+Return.
        // Invert it for plain Return, leaving Shift+Return at the caret.
        let mut flags = InputTextMultilineFlags::WORD_WRAP | InputTextMultilineFlags::ENTER_RETURNS_TRUE;
        if !ui.io().key_shift() {
            flags |= InputTextMultilineFlags::CTRL_ENTER_FOR_NEW_LINE;
        }
        let entered = bare(|| {
            ui.input_text_multiline(format!("##{}", self.id), value, [self.width, tall]).flags(flags).callback(InputTextCallback::ALWAYS, CaretEnd(end)).build()
        });
        theme::pop_vars(1);
        super::focus::edged_by_its_box(ui);
        let (focused, typing) = (item_focused(ui), ui.is_item_active());
        // Escape leaves the box. Dear ImGui would put back what was there
        // before it was typed in, and the message is lost.
        if ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape) {
            *value = was;
        }
        let dl = theme::paint();
        if ui.is_item_visible() {
            crate::paint_probe::text_run(&dl, [x + pad[0], y + pad[1], max[0] - pad[0], max[1] - pad[1]], value, theme::u32_colour(theme::ink(t::TEXT)));
        }
        tips::offer(ui, &self.tip, [x, y], max);
        if value.is_empty() {
            text(ui, &dl, x + pad[0], y + COMPOSER_PAD[1], LINE, self.width - 2.0 * pad[0], t::DIM, self.hint);
        }
        if focused {
            TYPED_IN.set(true);
        }
        place("typed", [x, y], max);
        end_at(ui, [x, y + tall]);
        SayHit { sent: entered, typing }
    }
}

thread_local! {
    /// The box of the [`composer`] drawn now has the keyboard.
    static TYPED_IN: Cell<bool> = const { Cell::new(false) };
}

/// The one box of the foot: labels, what is typed, and a row of who answers
/// and Send. While it `works` its edge is quiet and dots run along its top.
/// `body` has the width inside the edge.
pub(crate) fn composer<T>(ui: &Ui, width: f32, works: bool, body: impl FnOnce(f32) -> T) -> T {
    const RULE: f32 = 1.0;
    let [x, y] = ui.cursor_screen_pos();
    let typed_in = TYPED_IN.replace(false);
    let layers = theme::Layers::split();
    ui.set_cursor_screen_pos([x + RULE, y + RULE]);
    let out = body((width - 2.0 * RULE).max(1.0));
    let foot = ui.cursor_screen_pos()[1] + RULE;
    let max = [x + width, foot];
    layers.fills();
    fill(&theme::paint(), [x, y], max, t::FIELD);
    layers.labels();
    let edge = if TYPED_IN.replace(typed_in) { t::LINK } else if works { t::FIELD_LINE } else { t::ACCENT };
    line(&theme::paint(), [x, y], max, edge);
    if works {
        motion::dots(ui, [x, y], width);
    }
    drop(layers);
    place("composer", [x, y], max);
    end_at(ui, [x, foot]);
    out
}

/// A label over the box: what goes along with a message.
pub(crate) struct Label<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub words: &'a str,
    /// Its kind and what the program is told.
    pub tip: Tip<'a>,
    /// It is a picture, which shows itself once it is read.
    pub picture: Option<Option<Shown>>,
}

/// The labels in rows across `width`. Under the pointer the icon of one is a
/// cross. A picture shows itself, with the cross in its corner. The one
/// pressed.
pub(crate) fn labels(ui: &Ui, all: &[Label<'_>], width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let (mut left, mut top, mut tall) = (x, y, size::BUTTON);
    let mut hit = None;
    for (n, one) in all.iter().enumerate() {
        if let Some(shown) = one.picture {
            let [w, h] = [LABEL_PICTURE[0].min(width), LABEL_PICTURE[1]];
            if left > x && left + w > x + width {
                (left, top) = (x, top + tall + space::ICON);
            }
            tall = h;
            ui.set_cursor_screen_pos([left, top]);
            let on = touch(ui, &label(one.words, one.id), [w, h], &one.tip);
            let dl = theme::paint();
            fill(&dl, on.min, on.max, t::WELL);
            match shown {
                Some(shown) => cover(ui, shown, on.min, on.max, [0.5; 2]),
                None => icon::draw(ui, one.icon, [mid(left, w, size::ICON), mid(top, h, size::ICON)]),
            }
            if on.hovered || on.focused {
                let corner = [on.max[0] - size::BUTTON, top];
                fill(&dl, corner, corner.map(|v| v + size::BUTTON), t::BUTTON);
                icon::draw_at(ui, Icon::Close, corner.map(|v| mid(v, size::BUTTON, LABEL_ICON)), LABEL_ICON, 1.0);
            }
            on.ring(ui, &dl, false);
            place("picture", on.min, on.max);
            if on.clicked {
                hit = Some(n);
            }
            left += w + space::ICON;
            continue;
        }
        let sides = LABEL_ICON + space::ICON + 2.0 * LABEL_PAD;
        let w = (ui.calc_text_size(one.words)[0].ceil() + sides).min(width).min(180.0);
        if left > x && left + w > x + width {
            (left, top, tall) = (x, top + tall + space::ICON, size::BUTTON);
        }
        ui.set_cursor_screen_pos([left, top]);
        let on = touch(ui, &label(one.words, one.id), [w, size::BUTTON], &one.tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(t::BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS));
        let icon = if on.hovered || on.focused { Icon::Close } else { one.icon };
        icon::draw_at(ui, icon, [left + LABEL_PAD, mid(top, size::BUTTON, LABEL_ICON)], LABEL_ICON, 1.0);
        text(ui, &dl, left + LABEL_PAD + LABEL_ICON + space::ICON, top, size::BUTTON, w - sides + 1.0, t::TEXT, one.words);
        on.ring(ui, &dl, false);
        place("label", on.min, on.max);
        if on.clicked {
            hit = Some(n);
        }
        left += w + space::ICON;
    }
    end_at(ui, [x, if all.is_empty() { y } else { top + tall }]);
    hit
}

/// What the button at the end of the [`composer`] does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Go {
    Send,
    Stop,
}

/// The size of [`go`].
pub(crate) const GO_SIZE: [f32; 2] = GO;

/// Send or Stop, as large as [`GO_SIZE`]. `off` says why it does nothing.
pub(crate) fn go(ui: &Ui, what: Go, id: &str, does: &str, key: Bound, off: Option<&str>) -> bool {
    let (name, icon, face, over) = match what {
        Go::Send if off.is_some() => ("Send", Icon::SendUp, t::BUTTON, t::BUTTON),
        Go::Send => ("Send", Icon::SendUp, t::ACCENT, t::ACCENT_HOVER),
        Go::Stop => ("Stop", Icon::Halt, t::BUTTON, t::BUTTON_HOVER),
    };
    let on = {
        let _off = super::touch::disabled::off(ui, off);
        touch(ui, &label(name, id), GO, &Tip::new(name, does).key(key))
    };
    let dl = theme::paint();
    let seen = if off.is_some() { GO_OFF } else { 1.0 };
    let ink = if off.is_some() { face } else { on.ease(face, over, t::ACCENT_PRESS) };
    fill(&dl, on.min, on.max, theme::faded(ink, seen));
    icon::draw_at(ui, icon, [mid(on.min[0], GO[0], size::ICON), mid(on.min[1], GO[1], size::ICON)], size::ICON, seen);
    on.ring(ui, &dl, what == Go::Send);
    place("go", on.min, on.max);
    on.clicked && off.is_none()
}

/// What the owner said, at the right, as wide as its words need.
pub(crate) fn yours(ui: &Ui, id: &str, said: &str, width: f32) -> Touch {
    let [x, y] = ui.cursor_screen_pos();
    let [side, over] = MESSAGE_PAD;
    let most = width.min(MESSAGE);
    let wide = (markdown::typed_width(ui, said) + 2.0 * side).min(most).max(1.0);
    let room = (wide - 2.0 * side).max(1.0);
    let left = x + width - wide;
    let tall = markdown::typed(ui, id, None, said, room, t::TEXT) + 2.0 * over;
    let tip = Tip::new("Your message", "Return, or a right click, has what can be done with it").beside();
    ui.set_cursor_screen_pos([left, y]);
    let on = touch(ui, &label("Your message", id), [wide, tall], &tip);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::MESSAGE, t::SELECTED_CARD, t::SELECTED_CARD));
    markdown::typed(ui, id, Some([left + side, y + over]), said, room, t::TEXT);
    on.ring(ui, &dl, false);
    place("message", on.min, on.max);
    end_at(ui, [x, y + tall]);
    on
}

/// What works now, in one line. The last steps before it are under it
/// ([`states::live`]).
pub(crate) struct Work<'a> {
    pub id: &'a str,
    pub words: &'a str,
    /// "8 s", at the right.
    pub note: &'a str,
}

impl Work<'_> {
    /// Pressed, its steps are to be folded open or shut.
    pub(crate) fn show(&self, ui: &Ui, line: &mut Swap, width: f32) -> Touch {
        let [x, y] = ui.cursor_screen_pos();
        let on = touch(ui, &label(self.words, self.id), [width, WORK], &Tip::new("At work", "Shows each step"));
        let dl = theme::paint();
        motion::ring(ui, [x, mid(y, WORK, size::ICON)]);
        let note = ui.calc_text_size(self.note)[0].ceil();
        text(ui, &dl, x + width - note, y, WORK, note + 1.0, if on.hovered { t::TEXT } else { t::DIM }, self.note);
        let left = x + AFTER_MARK;
        let room = (width - AFTER_MARK - note - space::WORD).max(1.0);
        line.show(ui, [left, mid(y, WORK, size::BUTTON)], size::BUTTON, room, self.words);
        on.ring(ui, &dl, false);
        place("work", on.min, on.max);
        end_at(ui, [x, y + WORK]);
        on
    }
}

/// One line for what is over: the steps between two answers, or a change
/// that is settled.
pub(crate) struct Gist<'a> {
    pub id: &'a str,
    pub mark: Icon,
    /// The thing it was done to, with its icon. Then the line is as bright as
    /// the text about it.
    pub of: Option<(Icon, &'a str)>,
    pub words: &'a str,
    /// At the right: how long it took, or how it was settled.
    pub note: &'a str,
    pub open: bool,
    pub does: &'a str,
}

impl Gist<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Touch {
        let [x, y] = ui.cursor_screen_pos();
        let name = self.of.map_or(self.words, |(_, name)| name);
        let on = touch(ui, &label(name, self.id), [width, FOLDED], &Tip::new(name, self.does));
        let dl = theme::paint();
        let at = |left: f32| [left, mid(y, FOLDED, size::ICON)];
        icon::draw(ui, self.mark, at(x));
        let ink = if on.hovered { t::TEXT } else { t::DIM };
        let chevron = x + width - size::ICON;
        icon::draw(ui, if self.open { Icon::Unfolded } else { Icon::Fold }, at(chevron));
        let note = ui.calc_text_size(self.note)[0].ceil();
        let right = chevron - space::WORD - note;
        text(ui, &dl, right, y, FOLDED, note + 1.0, ink, self.note);
        let end = if self.note.is_empty() { chevron } else { right } - space::WORD;
        let mut left = x + AFTER_MARK;
        if let Some((icon, name)) = self.of {
            icon::draw(ui, icon, at(left));
            left += AFTER_MARK;
            let _bold = words::push_bold(ui);
            left += text(ui, &dl, left, y, FOLDED, end - left, t::TEXT, name).ceil() + space::WORD;
        }
        text(ui, &dl, left, y, FOLDED, end - left, ink, self.words);
        on.ring(ui, &dl, false);
        place("folded", on.min, on.max);
        end_at(ui, [x, y + FOLDED]);
        on
    }
}

/// The steps of a [`Gist`] or a [`Work`] that is open, one under another
/// with a line beside them. `body` draws each [`step`].
pub(crate) fn steps(ui: &Ui, body: impl FnOnce()) {
    const OVER: f32 = 2.0;
    const RAIL: [f32; 3] = [7.0, 10.0, 14.0];
    let [x, y] = ui.cursor_screen_pos();
    let layers = theme::Layers::split();
    ui.set_cursor_screen_pos([x, y + OVER]);
    body();
    let foot = ui.cursor_screen_pos()[1];
    layers.fills();
    let [left, top, under] = RAIL;
    fill(&theme::paint(), [x + left, y + OVER + top], [x + left + 1.0, foot - under], t::STEP_RAIL);
    drop(layers);
    end_at(ui, [x, foot + space::ICON]);
}

/// One step: what it did, and at the right what came of it. A gold dot is
/// one that did not work.
pub(crate) fn step(ui: &Ui, id: &str, did: &str, came: &str, bad: bool, width: f32) -> Touch {
    let [x, y] = ui.cursor_screen_pos();
    let on = touch(ui, &label(did, id), [width, STEP], &Tip::new(did, "Shows what was asked, and what came back").note(came));
    let dl = theme::paint();
    // The line beside the steps does not go through the dot.
    let top = mid(y, STEP, size::ICON);
    fill(&dl, [x, top], [x + size::ICON, top + size::ICON], t::PANE);
    let dot = [mid(x, size::ICON, DOT), mid(y, STEP, DOT)];
    fill(&dl, dot, dot.map(|v| v + DOT), if bad { t::GOLD } else { t::STEP_DOT });
    let note = ui.calc_text_size(came)[0].ceil().min(width * 0.5);
    let right = x + width - note;
    text(ui, &dl, right, y, STEP, note + 1.0, if bad { t::GOLD } else { t::DIM }, came);
    let left = x + AFTER_MARK;
    let end = if came.is_empty() { x + width } else { right - space::WORD };
    text(ui, &dl, left, y, STEP, end - left, if on.hovered { t::LINK } else { t::TEXT }, did);
    on.ring(ui, &dl, false);
    place("step", on.min, on.max);
    end_at(ui, [x, y + STEP]);
    on
}

/// `said` cut into lines that hold `most` letters.
fn cut(said: &str, most: usize) -> Vec<String> {
    let most = most.max(1);
    let mut out = Vec::new();
    for line in said.trim_end().lines() {
        let letters: Vec<char> = line.replace('\t', "    ").chars().collect();
        if letters.is_empty() {
            out.push(String::new());
        }
        out.extend(letters.chunks(most).map(|part| part.iter().collect::<String>()));
    }
    out
}

/// A request or an answer as it went over the wire, on a ground of
/// its own under its [`step`] or in a card.
/// Pressed, it is to be copied.
pub(crate) fn raw(ui: &Ui, id: &str, name: &str, said: &str, width: f32) -> bool {
    const PAD: [f32; 2] = [8.0, 6.0];
    const UNDER: f32 = 6.0;
    let [x, y] = ui.cursor_screen_pos();
    let _code = words::push_code(ui);
    let _small = ui.push_font_with_size(None, theme::CAPTION_SIZE);
    let letter = ui.calc_text_size("0")[0].max(1.0);
    let all = cut(said, ((width - 2.0 * PAD[0]) / letter) as usize);
    let tall = all.len() as f32 * LINE + 2.0 * PAD[1];
    let on = touch(ui, &label(name, id), [width, tall], &Tip::new(name, "Press to copy it"));
    let dl = theme::paint();
    fill(&dl, on.min, on.max, on.ease(t::DOCUMENT, t::FIELD, t::FIELD_HOVER));
    for (n, line) in all.iter().enumerate() {
        text(ui, &dl, x + PAD[0], y + PAD[1] + n as f32 * LINE, LINE, width, t::STEP_ASKED, line);
    }
    on.ring(ui, &dl, false);
    place("raw", on.min, on.max);
    end_at(ui, [x, y + tall + UNDER]);
    on.clicked
}

/// What a card stands on: a ground, and its edge along the top in the colour
/// of its state. `body` draws from its top left corner.
fn sheet(ui: &Ui, name: &'static str, width: f32, edge: [f32; 4], body: impl FnOnce()) {
    let [x, y] = ui.cursor_screen_pos();
    let layers = theme::Layers::split();
    body();
    let foot = ui.cursor_screen_pos()[1];
    layers.fills();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, foot], t::TALK_CARD);
    fill(&dl, [x, y], [x + width, y + EDGE], edge);
    drop(layers);
    place(name, [x, y], [x + width, foot]);
    end_at(ui, [x, foot]);
}

/// A question, or anything else that waits for the owner. `body` has the
/// width inside the card. The cursor is left under it.
pub(crate) fn card(ui: &Ui, width: f32, edge: [f32; 4], body: impl FnOnce(f32)) {
    sheet(ui, "card", width, edge, || {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + CARD_PAD.left, y + CARD_PAD.top]);
        ui.group(|| body((width - CARD_PAD.left - CARD_PAD.right).max(1.0)));
        let foot = ui.item_rect_max()[1] + CARD_PAD.bottom;
        end_at(ui, [x, foot]);
    });
}

/// A change: a [`head`], what `body` draws at the whole width, and a
/// [`foot`].
pub(crate) fn change_card(ui: &Ui, width: f32, edge: [f32; 4], body: impl FnOnce()) {
    sheet(ui, "change", width, edge, || {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, y + EDGE]);
        body();
    });
}

/// The head of a [`change_card`]: what was changed, and at the right how.
pub(crate) fn head(ui: &Ui, id: &str, icon: Icon, name: &str, note: &str, width: f32) -> Touch {
    let [x, y] = ui.cursor_screen_pos();
    let on = touch(ui, &label(name, id), [width, HEAD], &Tip::new(name, "Shows the request and what came back").note(note));
    let dl = theme::paint();
    if on.hovered {
        fill(&dl, on.min, on.max, t::FIELD_HOVER);
    }
    icon::draw(ui, icon, [x + SIDE, mid(y, HEAD, size::ICON)]);
    let left = x + SIDE + AFTER_MARK;
    let end = x + width - SIDE;
    let wide = {
        let _bold = words::push_bold(ui);
        text(ui, &dl, left, y, HEAD, end - left, t::TEXT, name).ceil()
    };
    let note_w = ui.calc_text_size(note)[0].ceil().min(end - left - wide - space::WORD);
    if note_w > 0.0 {
        text(ui, &dl, end - note_w, y, HEAD, note_w + 1.0, t::DIM, note);
    }
    on.ring(ui, &dl, false);
    place("head", on.min, on.max);
    end_at(ui, [x, y + HEAD]);
    on
}

/// The foot of a [`change_card`]: `body` has a row as tall as a button.
pub(crate) fn foot(ui: &Ui, width: f32, body: impl FnOnce(Area)) {
    let whole = Area::here(ui, [width, FOOT]);
    let (min, max) = whole.corners();
    let row = whole.pad(Pad::sides(SIDE, 0.0));
    row.stick(Stick::Centre, [row.width(), size::BUTTON]).draw(ui, body);
    place("foot", min, max);
    end_at(ui, [min[0], max[1]]);
}

/// Words in lines of the page, in `ink`, wrapped to `width`.
pub(crate) fn says(ui: &Ui, said: &str, ink: [f32; 4], width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let all = words::wrap_lines(ui, &crate::plain::shown(said), width);
    for (n, line) in all.iter().enumerate() {
        text(ui, &dl, x, y + n as f32 * LINE, LINE, width + 1.0, ink, line);
    }
    end_at(ui, [x, y + all.len() as f32 * LINE]);
}

/// Words on the middle line of `cell`, cut where it ends.
pub(crate) fn one_line(ui: &Ui, said: &str, ink: [f32; 4], cell: Area) {
    cell.draw(ui, |at| {
        let ([x, y], _) = at.corners();
        text(ui, &theme::paint(), x, y, at.height(), at.width() + 1.0, ink, said);
    });
}

/// [`says`] in the bold font: the question itself.
pub(crate) fn asks(ui: &Ui, said: &str, width: f32) {
    let _bold = words::push_bold(ui);
    says(ui, said, t::TEXT, width);
}

/// The line between before and after, which the page keeps for each card.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wipe {
    /// Where it stands, 0 to 1. After is at its left.
    at: f32,
    /// Seconds since the card came, while it sweeps by itself.
    since: Option<f32>,
    /// Where the pointer went down, and whether it moved from there.
    down: f32,
    moved: bool,
}

/// Where the line rests when nobody moved it.
const RESTS: f32 = 0.58;
/// The one sweep of a card that comes: it waits, goes all the way across,
/// and comes back to where it rests. In seconds.
const SWEEP: [f32; 4] = [0.7, 1.3, 2.2, 0.8];

fn swept(since: f32) -> f32 {
    let [waits, over, from, back] = SWEEP;
    if since < from { ease((since - waits) / over) } else { 1.0 - (1.0 - RESTS) * ease((since - from) / back) }
}

impl Default for Wipe {
    /// A card that was here before.
    fn default() -> Self {
        Self { at: RESTS, since: None, down: 0.0, moved: false }
    }
}

impl Wipe {
    /// A card that comes now: it sweeps once.
    pub(crate) fn comes() -> Self {
        Self { at: 0.0, since: Some(0.0), ..Self::default() }
    }

    fn goes(&mut self, dt: f32, still: bool) {
        let Some(since) = self.since else { return };
        let since = since + dt;
        let over = still || since >= SWEEP[2] + SWEEP[3];
        self.at = if over { RESTS } else { swept(since) };
        self.since = (!over).then_some(since);
    }

    fn put(&mut self, at: f32) {
        (self.at, self.since) = (at.clamp(0.0, 1.0), None);
    }
}

/// Before and after in one picture, after at the left of a line that is
/// dragged or moved by the arrows. Pressed without a drag, or with Return,
/// the side that was pressed is to be shown large: 0 is before, 1 after.
pub(crate) fn pair(ui: &Ui, id: &str, [before, after]: [Shown; 2], wipe: &mut Wipe, width: f32) -> Option<usize> {
    /// How far the pointer goes before a press is a drag.
    const DRAG: f32 = 3.0;
    const STEP: f32 = 0.02;
    let [x, y] = ui.cursor_screen_pos();
    let tall = (width * PAIR).round();
    let tip = Tip::new("Before and after", "Drag the line, or move it with Left and Right. Press a side to see it large").key(Bound::Focused("Left, Right"));
    let on = touch(ui, &label("Before and after", id), [width, tall], &tip);
    if ui.is_item_visible() {
        wipe.goes(ui.io().delta_time().clamp(0.0, MAX_STEP), reduced());
        if wipe.since.is_some() {
            crate::perf::keep_drawing("assistant");
        }
    }
    let pointer = ui.io().mouse_pos()[0];
    if on.pressed {
        (wipe.down, wipe.moved) = (pointer, false);
    }
    if on.held && ui.is_mouse_down(MouseButton::Left) {
        wipe.moved |= (pointer - wipe.down).abs() > DRAG;
        if wipe.moved {
            wipe.put((pointer - x) / width);
        }
    }
    let step = i32::from(on.key(ui, Key::RightArrow)) - i32::from(on.key(ui, Key::LeftArrow));
    if step != 0 {
        wipe.put(wipe.at + step as f32 * STEP);
    }
    if on.hovered || on.held {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
    }
    let max = [x + width, y + tall];
    let split = x + (width * wipe.at).round();
    let half = |shown: Shown, a: f32, b: f32| {
        let (from, to) = cover_uv(shown.1, [width, tall], [0.5; 2]);
        let u = |v: f32| from[0] + (to[0] - from[0]) * (v - x) / width;
        if b > a {
            icon::part(ui, shown.0, [a, y], [b, max[1]], [u(a), from[1]], [u(b), to[1]]);
        }
    };
    half(after, x, split);
    half(before, split, max[0]);
    let dl = theme::paint();
    caption(ui, &dl, "After", [x, y], width, false, wipe.at > NAMED[0]);
    caption(ui, &dl, "Before", [x, y], width, true, wipe.at < NAMED[1]);
    {
        let _clip = dl.clip([x, y], max);
        fill(&dl, [split - 1.0, y], [split + 1.0, max[1]], t::MARK);
        let knob = [split - KNOB * 0.5, mid(y, tall, KNOB)];
        fill(&dl, knob, knob.map(|v| v + KNOB), t::MARK);
        let middle = knob.map(|v| v + KNOB * 0.5);
        // In a view of 16 drawn 14 wide.
        let by = 14.0 / 16.0;
        for side in [-1.0, 1.0] {
            let near = middle[0] + side * 2.0 * by;
            dl.add_poly(&[[middle[0] + side * 6.0 * by, middle[1]], [near, middle[1] - 4.0 * by], [near, middle[1] + 4.0 * by]], theme::ink(t::MARK_EDGE));
        }
    }
    on.ring(ui, &dl, false);
    place("pair", on.min, on.max);
    place("line", [split - 1.0, y], [split + 1.0, max[1]]);
    end_at(ui, [x, max[1]]);
    // By the keyboard it is what the change made.
    let by_pointer = on.hovered && ui.is_mouse_released(MouseButton::Left);
    if !on.clicked || by_pointer && wipe.moved {
        return None;
    }
    Some(usize::from(!by_pointer || pointer < split))
}

/// The room of a [`pair`] whose pictures are still being read.
pub(crate) fn pair_room(ui: &Ui, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let tall = (width * PAIR).round();
    fill(&theme::paint(), [x, y], [x + width, y + tall], t::WELL);
    end_at(ui, [x, y + tall]);
}

/// A row of buttons: what may be done at the left, after a mark and its
/// words where something is `said`, and the quiet ones at the right. They
/// go on under each other where there is no room. The number of the one
/// pressed, `left` before `right`.
pub(crate) fn actions(ui: &Ui, width: f32, said: Option<(Icon, &str)>, left: &[Button<'_>], right: &[Button<'_>]) -> Option<usize> {
    let gap = space::WORD;
    let all = || left.iter().chain(right).enumerate();
    let sizes: Vec<[f32; 2]> = all().map(|(_, b)| [b.natural(ui).min(width), size::BUTTON]).collect();
    let words = said.map_or(0.0, |(_, words)| AFTER_MARK + ui.calc_text_size(words)[0].ceil() + gap);
    let wants = words + sizes.iter().map(|s| s[0]).sum::<f32>() + gap * sizes.len().saturating_sub(1) as f32;
    let mut hit = None;
    if wants > width {
        if let Some((mark, words)) = said {
            says_marked(ui, mark, words, width);
        }
        flow(ui, width, [gap, space::ICON], &sizes, |n, cell| {
            if all().nth(n).is_some_and(|(_, b)| b.width(cell.width()).show(ui)) {
                hit = Some(n);
            }
        });
        return hit;
    }
    let mut cells: Vec<Len> = sizes.iter().map(|s| Len::Is(s[0])).collect();
    cells.insert(left.len(), Len::REST);
    across(ui, [width, size::BUTTON], &cells, gap, |n, cell| {
        if n == left.len() {
            if let Some((mark, words)) = said {
                says_marked(ui, mark, words, cell.width());
            }
            return;
        }
        let of = n - usize::from(n > left.len());
        if all().nth(of).is_some_and(|(_, b)| b.width(cell.width()).show(ui)) {
            hit = Some(of);
        }
    });
    hit
}

/// A mark and one line of words, as tall as a button.
fn says_marked(ui: &Ui, mark: Icon, said: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    icon::draw(ui, mark, [x, mid(y, size::BUTTON, size::ICON)]);
    text(ui, &theme::paint(), x + AFTER_MARK, y, size::BUTTON, width - AFTER_MARK, t::TEXT, said);
    end_at(ui, [x, y + size::BUTTON]);
}

/// The name of one side over its picture.
fn caption(ui: &Ui, dl: &theme::Paint, name: &str, [x, y]: [f32; 2], width: f32, right: bool, shows: bool) {
    const AT: f32 = 8.0;
    const PAD: [f32; 2] = [6.0, 2.0];
    const TALL: f32 = 14.0;
    if !shows {
        return;
    }
    let _small = words::push_caption(ui);
    let wide = ui.calc_text_size(name)[0].ceil() + 2.0 * PAD[0];
    let left = if right { x + width - AT - wide } else { x + AT };
    let a = [left, y + AT];
    fill(dl, a, [left + wide, a[1] + TALL + 2.0 * PAD[1]], t::CAPTION_SHADE);
    text(ui, dl, left + PAD[0], a[1] + PAD[1], TALL, wide, t::MARK, name);
    super::audit::record(super::audit::Kind::Readout, name);
}

/// Words in the middle of `width`, wrapped, in lines of `tall`.
fn centred(ui: &Ui, said: &str, width: f32, tall: f32, ink: [f32; 4]) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let all = words::wrap_lines(ui, said, width);
    for (n, line) in all.iter().enumerate() {
        let wide = ui.calc_text_size(line)[0];
        text(ui, &dl, x + ((width - wide) * 0.5).max(0.0), y + n as f32 * tall, tall, width + 1.0, ink, line);
    }
    end_at(ui, [x, y + all.len() as f32 * tall]);
}

/// The two lines over the first things to ask, `seen` of the way there.
pub(crate) fn welcome(ui: &Ui, title: &str, said: &str, seen: f32, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    {
        let _large = words::push_hero_at(ui, TITLE[0]);
        centred(ui, title, width, TITLE[1], theme::faded(t::TEXT, seen));
    }
    let foot = ui.cursor_screen_pos()[1];
    place("title", [x, y], [x + width, foot]);
    if said.is_empty() {
        return;
    }
    ui.set_cursor_screen_pos([x, foot + space::ICON]);
    centred(ui, said, width, LINE, theme::faded(t::DIM, seen));
    place("under title", [x, foot + space::ICON], [x + width, ui.cursor_screen_pos()[1]]);
}

/// A question over a list of answers, from its left edge.
pub(crate) fn heading(ui: &Ui, title: &str, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let _large = words::push_hero_at(ui, TITLE[0]);
    text(ui, &theme::paint(), x, y, TITLE[1], width, t::TEXT, title);
    end_at(ui, [x, y + TITLE[1]]);
    place("title", [x, y], [x + width, y + TITLE[1]]);
}

/// Where Guilty Spark hovers over the words, for the test of the layout.
pub(crate) fn his_place(at: Area) {
    let (min, max) = at.corners();
    place("his place", min, max);
}

/// Something to ask first. Pressed, its words go into the box. `seen` is how
/// far it has come.
pub(crate) fn suggestion(ui: &Ui, id: &str, said: &str, seen: f32, width: f32) -> bool {
    const RISES: f32 = 8.0;
    const ARROW: f32 = 14.0;
    let [x, y] = ui.cursor_screen_pos();
    let on = touch(ui, &label(said, id), [width, SUGGESTION], &Tip::new(said, "Puts it in the box, to change or send"));
    let dl = theme::paint();
    let top = y + RISES * (1.0 - seen);
    fill(&dl, [x, top], [x + width, top + SUGGESTION], theme::faded(on.ease(t::TALK_CARD, t::FIELD_HOVER, t::BUTTON_PRESS), seen));
    let right = x + width - SIDE - ARROW;
    icon::draw_at(ui, Icon::Onward, [right, mid(top, SUGGESTION, ARROW)], ARROW, seen);
    text(ui, &dl, x + SIDE, top, SUGGESTION, right - SIDE - x - SIDE, theme::faded(t::TEXT, seen), said);
    on.ring(ui, &dl, false);
    place("suggestion", on.min, on.max);
    end_at(ui, [x, y + SUGGESTION]);
    on.clicked
}

/// How many rows of a change stand on two sides: where each is, what it was
/// and what it is now.
pub(crate) fn change(ui: &Ui, place: &str, was: &str, now: &str, refused: Option<&str>, width: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    text(ui, &dl, x, y, size::ROW, width, t::LABEL, place);
    let y = y + size::ROW;
    if let Some(why) = refused {
        let tall = markdown::typed(ui, "", Some([x + space::WORD, y]), why, width - space::WORD, t::WARN);
        return end_at(ui, [x, y + tall]);
    }
    let left = x + space::WORD;
    let half = ((x + width - left - size::ICON - 2.0 * space::ICON) * 0.5).max(1.0);
    let before = text(ui, &dl, left, y, size::ROW, half, t::DIM, if was.is_empty() { "Nothing" } else { was });
    let arrow = left + before + space::ICON;
    icon::draw(ui, Icon::Forward, [arrow, mid(y, size::ROW, size::ICON)]);
    let after = arrow + size::ICON + space::ICON;
    text(ui, &dl, after, y, size::ROW, x + width - after, t::TEXT, if now.is_empty() { "Nothing" } else { now });
    end_at(ui, [x, y + size::ROW]);
}

/// How big a picture of `of` pixels is in `width`.
fn fitted(of: [u32; 2], width: f32, tall: f32) -> [f32; 2] {
    let [w, h] = of.map(|v| v.max(1) as f32);
    let by = (width / w).min(tall / h).min(1.0);
    [(w * by).round().max(1.0), (h * by).round().max(1.0)]
}

/// A picture among the words, never stretched or made larger. Pressed, it
/// is to be shown large.
pub(crate) fn picture(ui: &Ui, id: &str, shown: Option<Shown>, width: f32) -> bool {
    let tip = Tip::new("Picture", "Shows it large");
    let [w, h] = shown.map_or([width.min(120.0), 60.0], |(_, of)| fitted(of, width, PICTURE));
    let on = touch(ui, &label("Picture", id), [w, h.max(size::BUTTON)], &tip);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, t::WELL);
    match shown {
        Some(shown) => cover(ui, shown, on.min, on.max, [0.5; 2]),
        None => icon::draw(ui, Icon::Picture, [mid(on.min[0], w, size::ICON), mid(on.min[1], h, size::ICON)]),
    }
    line(&dl, on.min, on.max, if on.hovered { t::LINK } else { t::LINE });
    on.ring(ui, &dl, false);
    on.clicked
}

/// A picture as large as `room` lets it be.
pub(crate) fn large(ui: &Ui, shown: Shown, room: [f32; 2]) {
    let [x, y] = ui.cursor_screen_pos();
    let [w, h] = fitted(shown.1, room[0], room[1]);
    let left = mid(x, room[0], w);
    cover(ui, shown, [left, y], [left + w, y + h], [0.5; 2]);
    end_at(ui, [x, y + h]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn composer_grows_from_the_drawn_minimum_to_ten_lines() {
        assert_eq!(composer_height(12.0, 12.0), 64.0);
        assert_eq!(composer_height(12.0, 60.0), 76.0);
        assert_eq!(composer_height(12.0, 180.0), 136.0);
    }

    #[test]
    fn a_card_that_comes_sweeps_once_and_rests() {
        let mut wipe = Wipe::comes();
        wipe.goes(0.5, false);
        assert_eq!(wipe.at, 0.0, "it waits");
        wipe.goes(1.55, false);
        assert_eq!(wipe.at, 1.0, "all the way across");
        wipe.goes(2.0, false);
        assert_eq!((wipe.at, wipe.since), (RESTS, None));
        wipe.goes(9.0, false);
        assert_eq!(wipe.at, RESTS, "and never again");
        assert_eq!(Wipe::default().at, RESTS, "one that was here does not sweep");
    }

    #[test]
    fn a_hand_on_the_line_ends_the_sweep_and_no_movement_has_none() {
        let mut wipe = Wipe::comes();
        wipe.goes(1.0, false);
        wipe.put(1.4);
        wipe.goes(0.3, false);
        assert_eq!((wipe.at, wipe.since), (1.0, None));
        let mut still = Wipe::comes();
        still.goes(0.0, true);
        assert_eq!((still.at, still.since), (RESTS, None));
    }

    #[test]
    fn a_long_line_of_a_request_goes_on_under_itself() {
        assert_eq!(cut("abcdef\n\ngh\n", 4), ["abcd", "ef", "", "gh"]);
        assert_eq!(cut("\tx", 9), ["    x"]);
    }

    #[test]
    fn a_picture_is_never_stretched_or_made_larger() {
        assert_eq!(fitted([1920, 1080], 288.0, 180.0), [288.0, 162.0]);
        assert_eq!(fitted([512, 1024], 288.0, 180.0), [90.0, 180.0]);
        assert_eq!(fitted([64, 64], 288.0, 180.0), [64.0, 64.0]);
        assert_eq!(fitted([0, 0], 288.0, 180.0), [1.0, 1.0]);
    }
}
