//! What a conversation is made of beside its text ([`super::markdown`]):
//! the box that is typed in, the labels over it, a message in its box, a
//! change as a card, and a picture that is pressed to see it large
//! (docs/apps/studio/component-kit.md, "What a conversation is made of").

use dear_imgui_rs::{InputTextCallback, InputTextMultilineFlags, Key, Ui};

use super::card::{Shown, cover};
use super::field::{CaretEnd, bare, item_focused};
use super::icon::{self, Icon};
use super::markdown;
use super::tips::{self, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, label, line, mid, over, text, touch};
use crate::theme;

/// The least and the most lines the box shows at once.
const LINES: (f32, f32) = (3.0, 10.0);
/// Inside a message's box and a card.
const PAD: f32 = space::EDGE;
const COMPOSER_MIN: f32 = 56.0;
const COMPARISON_CAPTION: f32 = size::BAND;
/// The tallest a picture is among the words.
const PICTURE: f32 = 180.0;

fn composer_height(line: f32, text: f32) -> f32 {
    (text.clamp(LINES.0 * line, LINES.1 * line).ceil() + 2.0 * PAD).max(COMPOSER_MIN)
}

/// The box a message is typed in. Return sends it and Shift and Return
/// begins a line; it grows with what is in it.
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
        let room = (self.width - 2.0 * PAD - size::MARKER).max(1.0);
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
        let dl = theme::paint();
        fill(&dl, [x, y], max, if over(ui, [x, y], max) { t::FIELD_HOVER } else { t::FIELD });
        if self.take {
            ui.set_keyboard_focus_here();
        }
        let was = value.clone();
        theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [PAD, PAD]);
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
        let (focused, typing) = (item_focused(ui), ui.is_item_active());
        // Escape leaves the box. Dear ImGui would put back what was there
        // before it was typed in, and the message is lost.
        if ui.is_item_deactivated() && ui.is_key_pressed(Key::Escape) {
            *value = was;
        }
        if ui.is_item_visible() {
            crate::paint_probe::text_run(&dl, [x + PAD, y + PAD, max[0] - PAD, max[1] - PAD], value, theme::u32_colour(theme::ink(t::TEXT)));
        }
        tips::offer(ui, &self.tip, [x, y], max);
        if value.is_empty() {
            text(ui, &dl, x + PAD, y + PAD, ui.text_line_height(), self.width - 2.0 * PAD, t::DIM, self.hint);
        }
        line(&dl, [x, y], max, t::FIELD_LINE);
        finish(ui, &dl, [x, y], max, focused, false);
        end_at(ui, [x, y + tall]);
        SayHit { sent: entered, typing }
    }
}

/// A label over the box: what goes along with a message.
pub(crate) struct Label<'a> {
    pub id: &'a str,
    pub icon: Icon,
    pub words: &'a str,
    /// Its kind and what the program is told.
    pub tip: Tip<'a>,
}

/// The labels in rows across `width`, each with a cross. The one pressed.
pub(crate) fn labels(ui: &Ui, all: &[Label<'_>], width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let (mut left, mut top) = (x, y);
    let mut hit = None;
    let _small = crate::ui::kit::words::push_caption(ui);
    for (n, one) in all.iter().enumerate() {
        let sides = size::ICON * 2.0 + space::ICON * 3.0;
        let w = (ui.calc_text_size(one.words)[0].ceil() + sides).min(width).min(180.0);
        if left > x && left + w > x + width {
            (left, top) = (x, top + size::BUTTON + space::ICON);
        }
        ui.set_cursor_screen_pos([left, top]);
        let on = touch(ui, &label(one.words, one.id), [w, size::BUTTON], &one.tip);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(t::BUTTON, t::BUTTON_HOVER, t::BUTTON_PRESS));
        line(&dl, on.min, on.max, t::BUTTON_LINE);
        icon::draw(ui, one.icon, [left + space::ICON, mid(top, size::BUTTON, size::ICON)]);
        let at = left + size::ICON + 2.0 * space::ICON;
        text(ui, &dl, at, top, size::BUTTON, w - sides + 1.0, t::LABEL, one.words);
        icon::draw(ui, Icon::Close, [on.max[0] - size::ICON - space::ICON * 0.5, mid(top, size::BUTTON, size::ICON)]);
        on.ring(ui, &dl, false);
        if on.clicked {
            hit = Some(n);
        }
        left += w + space::ICON;
    }
    end_at(ui, [x, if all.is_empty() { y } else { top + size::BUTTON }]);
    hit
}

/// What the owner said, in a box of its own.
pub(crate) fn yours(ui: &Ui, id: &str, said: &str, width: f32) -> Touch {
    let [x, y] = ui.cursor_screen_pos();
    let room = (width - 2.0 * PAD).max(1.0);
    let tall = markdown::typed(ui, id, None, said, room, t::TEXT) + 2.0 * PAD;
    let tip = Tip::new("Your message", "Return, or a right click, has what can be done with it").beside();
    let on = touch(ui, &label("Your message", id), [width, tall], &tip);
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + tall], on.ease(t::FIELD, t::FIELD_HOVER, t::BUTTON_PRESS));
    line(&dl, [x, y], [x + width, y + tall], t::LINE);
    markdown::typed(ui, id, Some([x + PAD, y + PAD]), said, room, t::TEXT);
    on.ring(ui, &dl, false);
    end_at(ui, [x, y + tall]);
    on
}

/// A change or question on its own surface, its edge in the colour of its
/// state.
/// `body` has the width inside the card. The cursor is left under it.
pub(crate) fn card(ui: &Ui, width: f32, edge: [f32; 4], body: impl FnOnce(f32)) {
    let [x, y] = ui.cursor_screen_pos();
    let layers = theme::Layers::split();
    ui.set_cursor_screen_pos([x + PAD, y + PAD]);
    ui.group(|| body((width - 2.0 * PAD).max(1.0)));
    let foot = ui.item_rect_max()[1] + PAD;
    layers.fills();
    let dl = theme::paint();
    let end = [x + width, foot];
    fill(&dl, [x, y], end, t::DOCUMENT);
    line(&dl, [x, y], end, if edge == t::ACCENT { t::LINE } else { edge });
    drop(layers);
    end_at(ui, [x, foot]);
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

/// A matched pair. Each caption starts on the same line above the
/// corresponding photograph and both controls open the full image.
pub(crate) fn comparison(ui: &Ui, id: &str, images: [Shown; 2], width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let w = ((width - space::WORD) * 0.5).floor().max(1.0);
    let mut bottom = y;
    let mut picked = None;
    for (n, name) in ["Before", "After"].iter().enumerate() {
        let left = x + n as f32 * (w + space::WORD);
        text(ui, &theme::paint(), left, y, COMPARISON_CAPTION, w, t::TEXT, name);
        super::audit::record(super::audit::Kind::Readout, name);
        ui.set_cursor_screen_pos([left, y + COMPARISON_CAPTION]);
        if picture(ui, &format!("assistant-pair-{id}-{n}"), Some(images[n]), w) {
            picked = Some(n);
        }
        bottom = bottom.max(ui.item_rect_max()[1]);
    }
    end_at(ui, [x, bottom + space::WORD]);
    picked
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
        assert_eq!(composer_height(12.0, 12.0), 56.0);
        assert_eq!(composer_height(12.0, 60.0), 76.0);
        assert_eq!(composer_height(12.0, 180.0), 136.0);
    }

    #[test]
    fn a_picture_is_never_stretched_or_made_larger() {
        assert_eq!(fitted([1920, 1080], 288.0, 180.0), [288.0, 162.0]);
        assert_eq!(fitted([512, 1024], 288.0, 180.0), [90.0, 180.0]);
        assert_eq!(fitted([64, 64], 288.0, 180.0), [64.0, 64.0]);
        assert_eq!(fitted([0, 0], 288.0, 180.0), [1.0, 1.0]);
    }
}
