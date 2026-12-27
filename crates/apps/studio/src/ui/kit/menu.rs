//! Menus and what floats: a menu's rows, the menu bar and its mnemonics,
//! a right-click menu, a dialog's foot, and a popup's face.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, StyleColor, StyleVar, Ui};

use super::button::{Button, Tone};
use super::icon::{self, Icon};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{fill, label, line, mid, text, tight, touch};
use crate::theme;
use crate::ui::controls;
use crate::ui::controls::popup_anchor::{self, AnchoredPopup, Rect};

/// The popup's one point border and two points of vertical inset.
const POPUP_INSET: [f32; 2] = [1.0, 3.0];
const ICON_COLUMN: f32 = 20.0;
const LABEL_X: f32 = 4.0 + ICON_COLUMN + 8.0;
const RULE_X: f32 = 28.0;
const RULE_COLOUR: [f32; 4] = [58.0 / 255.0, 58.0 / 255.0, 62.0 / 255.0, 1.0];
const TRAIL_GAP: f32 = 8.0 + 24.0;
const MORE_SIZE: f32 = 12.0;
const HEAD_H: f32 = 20.0;
const HEAD_TRACKING: f32 = 0.01 * theme::FONT_SIZE;
const LEAST_W: f32 = 160.0;

/// Words with their mnemonic marked: `&File` is File, opened by F.
/// Answers the words, the letter's place in them and the letter.
fn mnemonic(words: &str) -> (String, Option<(usize, char)>) {
    let Some(at) = words.find('&') else { return (words.to_owned(), None) };
    let plain = format!("{}{}", &words[..at], &words[at + 1..]);
    let letter = plain[at..].chars().next().map(|c| (at, c.to_ascii_lowercase()));
    (plain, letter)
}

/// Draw `words` with the letter at `under` underlined.
fn words_at(ui: &Ui, dl: &theme::Paint, [x, y]: [f32; 2], h: f32, ink: [f32; 4], words: &str, under: Option<usize>) {
    text(ui, dl, x, y, h, f32::MAX, ink, words);
    let Some(at) = under else { return };
    let Some(letter) = words[at..].chars().next() else { return };
    let from = x + ui.calc_text_size(&words[..at])[0];
    let to = from + ui.calc_text_size(&words[at..at + letter.len_utf8()])[0];
    let foot = theme::text_top(ui, y, h) + theme::FONT_SIZE + 1.0;
    fill(dl, [from.round(), foot.round()], [to.round(), foot.round() + 1.0], ink);
}

thread_local! {
    /// When and where the press that opened a list went down, while the
    /// button is still held: letting go over a row picks it.
    static PRESS: Cell<Option<(f64, [f32; 2])>> = const { Cell::new(None) };
    /// A row was picked this frame: every menu over it closes too.
    static PICKED: Cell<bool> = const { Cell::new(false) };
    /// Left and Right belong to a [`sub`] this frame, and did last frame:
    /// they do not step the menu bar.
    static INSIDE: Cell<[bool; 2]> = const { Cell::new([false; 2]) };
}

/// Open the list `id` under the last item; `held` when the press that
/// opened it is still down.
pub(crate) fn open_below(ui: &Ui, id: &str, held: bool) {
    controls::open_popup_below(ui, id);
    if held {
        PRESS.set(Some((ui.time(), ui.io().mouse_pos())));
    }
}

/// The press ends with the frame its button is let go in.
pub(super) fn end(ui: &Ui) {
    PICKED.set(false);
    let [now, _] = INSIDE.get();
    INSIDE.set([false, now]);
    if !ui.is_mouse_down(MouseButton::Left) {
        PRESS.set(None);
    }
}

/// A release that ends a drag into a list, not the click that opened it.
fn let_go(ui: &Ui) -> bool {
    let Some((since, from)) = PRESS.get() else { return false };
    let [x, y] = ui.io().mouse_pos();
    ui.is_mouse_released(MouseButton::Left) && (ui.time() - since > 0.3 || (x - from[0]).hypot(y - from[1]) > 3.0)
}

/// The list `id`, while it is open, under the part that opened it.
pub(crate) fn popup<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    popup_anchor::place_next_popup(ui, id);
    begin_popup(ui, id)
}

fn begin_popup<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    let _face = ui.push_style_color(StyleColor::PopupBg, t::POPUP);
    let _edge = ui.push_style_color(StyleColor::Border, t::LINE);
    let _padding = ui.push_style_var(StyleVar::WindowPadding(POPUP_INSET));
    let _square = ui.push_style_var(StyleVar::PopupRounding(0.0));
    let _border = ui.push_style_var(StyleVar::PopupBorderSize(1.0));
    popup_anchor::begin_placed(ui, id)
}

/// The list `id`, while it is open, laid so that row `on` of `rows` is
/// over the field at `field` that opened it.
pub(super) fn popup_over<'ui>(ui: &'ui Ui, id: &str, field: Rect, on: usize, rows: usize) -> Option<AnchoredPopup<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let pad = POPUP_INSET[1];
    let tall = rows as f32 * size::MENU_ROW + 2.0 * pad;
    let screen = ui.io().display_size()[1];
    let mid = field.min[1] + (field.max[1] - field.min[1] - size::MENU_ROW) * 0.5;
    let y = (mid - pad - on as f32 * size::MENU_ROW).min(screen - tall).max(0.0).round();
    controls::next_popup_size([field.max[0] - field.min[0], 0.0], [f32::MAX, (screen - y).max(size::MENU_ROW)]);
    controls::next_popup_at([field.min[0], y], ui);
    begin_popup(ui, id)
}

/// The menu `id` at the pointer, for a part that says itself what was
/// pressed: open it with [`open_here`] in the frame of the press, and call
/// this every frame after. Its rows are [`MenuRow`]s.
pub(crate) fn here<'ui>(ui: &'ui Ui, id: &str) -> Option<AnchoredPopup<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    begin_popup(ui, id)
}

pub(crate) fn open_here(ui: &Ui, id: &str) {
    ui.open_popup(id);
}

/// What floats over a place of the page while it is open ([`open_here`]): at
/// `at`, `width` wide. A field over the words it changes.
pub(crate) fn over<'ui>(ui: &'ui Ui, id: &str, at: [f32; 2], width: f32) -> Option<AnchoredPopup<'ui>> {
    if !ui.is_popup_open(id) {
        return None;
    }
    let screen = ui.io().display_size();
    controls::next_popup_size([width, 0.0], [width, screen[1]]);
    controls::next_popup_at([at[0].min(screen[0] - width).max(0.0), at[1].max(0.0)], ui);
    begin_popup(ui, id)
}

/// The right-click menu of the part just drawn (the menu key and Shift+F10
/// open it while the part has the ring). Its rows are [`MenuRow`]s.
pub(crate) fn context<'ui>(ui: &'ui Ui, id: &str, on: &super::touch::Touch) -> Option<AnchoredPopup<'ui>> {
    let list = format!("##{id}-context");
    if ui.is_item_clicked_with_button(MouseButton::Right) || on.key(ui, Key::Menu) || (ui.io().key_shift() && on.key(ui, Key::F10)) {
        controls::open_popup_below(ui, &list);
    }
    popup(ui, &list)
}

/// One command in a menu.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct MenuRow<'a> {
    id: &'a str,
    words: &'a str,
    does: &'a str,
    icon: Option<Icon>,
    key: Bound,
    note: &'a str,
    checked: bool,
    picked: bool,
    lit: bool,
    danger: bool,
    more: bool,
    stay: bool,
    off: Option<&'a str>,
}

impl<'a> MenuRow<'a> {
    /// `words` may mark a mnemonic: `&Open`.
    pub(crate) fn new(id: &'a str, words: &'a str) -> Self {
        Self { id, words, ..Self::default() }
    }

    /// What it does, in one sentence.
    pub(crate) fn does(mut self, does: &'a str) -> Self {
        self.does = does;
        self
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub(crate) fn key(mut self, key: Bound) -> Self {
        self.key = key;
        self
    }

    /// A few words at its end, where one with a key has that.
    pub(crate) fn note(mut self, note: &'a str) -> Self {
        self.note = note;
        self
    }

    /// A switch that is on: the menu stays open when it is pressed.
    pub(crate) fn check(mut self, on: bool) -> Self {
        (self.checked, self.stay) = (on, true);
        self
    }

    /// A command that is on: the menu closes when it is picked.
    pub(crate) fn mark(mut self, on: bool) -> Self {
        self.checked = on;
        self
    }

    /// The choice in effect, of a list of them.
    pub(crate) fn radio(mut self, on: bool) -> Self {
        self.picked = on;
        self
    }

    pub(crate) fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    /// It opens a menu of its own.
    pub(crate) fn more(mut self) -> Self {
        (self.more, self.stay) = (true, true);
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Whether it was picked. A pick closes the menu.
    pub(crate) fn show(&self, ui: &Ui) -> bool {
        let (words, letter) = mnemonic(self.words);
        let chord = if self.note.is_empty() { self.key.chord() } else { self.note.into() };
        let chord_w = ui.calc_text_size(&chord)[0];
        let more = if self.more { MORE_SIZE } else { 0.0 };
        let natural = LABEL_X + ui.calc_text_size(&words)[0] + TRAIL_GAP + chord_w + more + space::WORD;
        let w = natural.max(ui.content_region_avail()[0]).max(LEAST_W).ceil();
        let off = theme::off(ui, self.off);
        let disabled = theme::off_now().is_some();
        let tip = Tip::new(&words, self.does).key(self.key);
        let on = tight(ui, || touch(ui, &label(&words, &format!("menu-{}", self.id)), [w, size::MENU_ROW], &tip));
        drop(off);
        let over = on.hovered || (PRESS.get().is_some() && ui.is_mouse_hovering_rect(on.min, on.max));
        let dl = theme::paint();
        let lit = !disabled && (on.held || self.picked);
        let hover = !disabled && (over || self.lit || on.focused);
        if hover || lit {
            fill(&dl, on.min, on.max, if lit { t::ACCENT } else { t::POPUP_HOVER });
        }
        let y = on.min[1];
        let icon_alpha = if disabled { 0.35 } else { 1.0 };
        if let Some(icon) = self.icon.or(self.checked.then_some(Icon::Done)) {
            let at = [on.min[0] + 4.0 + (ICON_COLUMN - size::ICON) * 0.5, mid(y, size::MENU_ROW, size::ICON)];
            if self.checked && self.icon.is_some() {
                let mut edge = t::LINK;
                edge[3] = icon_alpha;
                line(&dl, [at[0] - 2.0, at[1] - 2.0], [at[0] + 18.0, at[1] + 18.0], edge);
            }
            icon::draw_at(ui, icon, at, size::ICON, icon_alpha);
        }
        let ink = if disabled {
            t::DISABLED
        } else if lit {
            [1.0; 4]
        } else if self.danger {
            t::ERROR
        } else {
            t::TEXT
        };
        let underline = (ui.io().key_alt() || on.focused || (ui.is_window_focused() && super::keys::steering())).then(|| letter.map(|(at, _)| at)).flatten();
        words_at(ui, &dl, [on.min[0] + LABEL_X, y], size::MENU_ROW, ink, &words, underline);
        let right = on.max[0] - space::WORD - more;
        text(ui, &dl, right - chord_w, y, size::MENU_ROW, chord_w + 1.0, if lit { [1.0; 4] } else { t::DIM }, &chord);
        if self.more {
            icon::draw_at(ui, Icon::Closed, [right, mid(y, size::MENU_ROW, more)], more, icon_alpha);
        }
        on.ring(ui, &dl, lit);
        let typed = letter.is_some_and(|(_, c)| ui.is_window_focused() && super::keys::letter(ui) == Some(c));
        let picked = !disabled && theme::posed().is_none() && (on.clicked || typed || (over && let_go(ui)));
        if picked && !self.stay {
            PICKED.set(true);
            ui.close_current_popup();
        }
        picked
    }
}

/// Whether `at` is in `a`..`b`.
fn within(at: [f32; 2], a: [f32; 2], b: [f32; 2]) -> bool {
    at[0] >= a[0] && at[0] < b[0] && at[1] >= a[1] && at[1] < b[1]
}

/// A row with a menu of its own beside it, drawn by `rows`. The pointer
/// over it, a press, or Right while it has the ring opens it. Left, or
/// the pointer over another row, closes it, and a pick in it closes every
/// menu it came from.
pub(crate) fn sub(ui: &Ui, id: &str, words: &str, does: &str, off: Option<&str>, rows: impl FnOnce()) {
    sub_with_icon(ui, id, words, does, off, None, rows);
}

/// A submenu row with a command icon in the same column as regular rows.
pub(crate) fn sub_with_icon(ui: &Ui, id: &str, words: &str, does: &str, off: Option<&str>, icon: Option<Icon>, rows: impl FnOnce()) {
    let list = format!("##{id}-sub");
    let open = off.is_none() && ui.is_popup_open(&list);
    let hit = MenuRow { lit: open, icon, ..MenuRow::new(id, words).does(does).off(off).more() }.show(ui);
    let row = popup_anchor::last_item_rect(ui);
    let focused = theme::keyboard_focus(ui);
    let parent = (ui.window_pos(), ui.window_size());
    let pointer = !super::keys::steering();
    let pointed = pointer && ui.is_window_hovered() && ui.is_mouse_hovering_rect(row.min, row.max);
    if focused || open {
        INSIDE.set([true, INSIDE.get()[1]]);
    }
    if off.is_none() && theme::posed().is_none() && !open && (hit || pointed || (focused && ui.is_key_pressed(Key::RightArrow))) {
        ui.open_popup(&list);
    }
    if !ui.is_popup_open(&list) {
        return;
    }
    let screen = ui.io().display_size();
    let top = row.min[1] - POPUP_INSET[1];
    controls::next_popup_size([0.0, 0.0], [f32::MAX, (screen[1] - top).max(6.0 * size::MENU_ROW)]);
    if row.max[0] + 1.5 * LEAST_W > screen[0] {
        controls::next_popup_under_right([row.min[0] + 2.0, top]);
    } else {
        popup_anchor::next_at([row.max[0] - 2.0, top]);
    }
    if let Some(_menu) = begin_popup(ui, &list) {
        rows();
        let at = ui.io().mouse_pos();
        let ([x, y], [w, h]) = parent;
        let away = pointer && !ui.is_window_hovered() && within(at, [x, y], [x + w, y + h]) && !within(at, row.min, row.max);
        if away || (ui.is_window_focused() && open && ui.is_key_pressed(Key::LeftArrow)) {
            ui.close_current_popup();
        }
    }
    if PICKED.get() {
        ui.close_current_popup();
    }
}

/// A line between groups of rows.
pub(crate) fn rule(ui: &Ui) {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(LEAST_W);
    fill(&theme::paint(), [x + RULE_X, y + 3.0], [x + w, y + 4.0], RULE_COLOUR);
    tight(ui, || ui.dummy([1.0, 7.0]));
}

/// A group's name over its rows.
pub(crate) fn group(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = text(ui, &theme::paint(), x + space::WORD, y, size::MENU_ROW, f32::MAX, t::DIM, words);
    tight(ui, || ui.dummy([w + 2.0 * space::WORD, size::MENU_ROW]));
}

/// The menu bar: `heads` with their mnemonics marked (`&File`), drawn in
/// capitals. Option and the letter, or F10 and the arrows, open one;
/// while one is open, pointing at another opens that. `ask` opens one
/// from outside. `rows` draws the open menu's rows.
pub(crate) fn bar(ui: &Ui, id: &str, heads: &[&str], ask: Option<usize>, mut rows: impl FnMut(&Ui, usize)) {
    let list = |n: usize| format!("##{id}-{n}");
    let open = (0..heads.len()).find(|n| ui.is_popup_open(list(*n)));
    let first = open.is_none() && ui.is_key_pressed(Key::F10) && !ui.io().key_shift();
    let by_letter = || {
        let c = super::keys::option_letter(ui)?;
        heads.iter().position(|head| mnemonic(head).1.is_some_and(|(_, l)| l == c))
    };
    let mut want = if first { Some(0) } else { ask.or_else(by_letter) };
    if let Some(on) = open.filter(|_| !INSIDE.get()[1]) {
        let step = i32::from(ui.is_key_pressed(Key::RightArrow)) - i32::from(ui.is_key_pressed(Key::LeftArrow));
        if step != 0 {
            want = Some((on as i32 + step).rem_euclid(heads.len() as i32) as usize);
        }
    }
    for (n, head) in heads.iter().enumerate() {
        let (words, letter) = mnemonic(&head.to_uppercase());
        if n > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let w = ui.calc_text_size(&words)[0] + words.chars().count() as f32 * HEAD_TRACKING + 2.0 * space::WORD;
        let on = touch(ui, &label(&words, &format!("{id}-head-{n}")), [w, size::MENU_BAR], &Tip::new(&words, "Opens its menu"));
        let anchor = popup_anchor::last_item_rect(ui);
        let dl = theme::paint();
        let up = open == Some(n);
        let inset = (size::MENU_BAR - HEAD_H) * 0.5;
        let a = [on.min[0], on.min[1] + inset];
        let b = [on.max[0], on.max[1] - inset];
        if up {
            fill(&dl, a, b, t::POPUP);
            line(&dl, [a[0] - 1.0, a[1] - 1.0], [b[0] + 1.0, b[1] + 1.0], t::LINE);
        }
        let underline = (ui.io().key_alt() || on.focused || (open.is_some() && super::keys::steering())).then(|| letter.map(|(at, _)| at)).flatten();
        for (n, (byte, ch)) in words.char_indices().enumerate() {
            let x = a[0] + space::WORD + ui.calc_text_size(&words[..byte])[0] + n as f32 * HEAD_TRACKING;
            let glyph = &words[byte..byte + ch.len_utf8()];
            words_at(ui, &dl, [x, a[1]], HEAD_H, t::TEXT, glyph, (underline == Some(byte)).then_some(0));
        }
        super::touch::finish(ui, &dl, a, b, on.focused, false);
        // An open menu takes the pointer from the bar: the heads are read
        // by their rectangles. A pointer that rests on one leaves the menu
        // the arrows opened alone.
        let moved = ui.io().mouse_delta() != [0.0, 0.0];
        let swept = moved && open.is_some_and(|o| o != n) && ui.is_mouse_hovering_rect(on.min, on.max);
        if (on.pressed && !up) || (on.clicked && on.focused) || swept || want == Some(n) {
            popup_anchor::open_popup_from(ui, &list(n), anchor);
            if on.pressed {
                PRESS.set(Some((ui.time(), ui.io().mouse_pos())));
            }
        }
        if let Some(_menu) = popup(ui, &list(n)) {
            rows(ui, n);
        }
    }
}

/// A popup's face drawn in place around `body`, for the kit's page.
pub(crate) fn popup_face(ui: &Ui, body: impl FnOnce()) {
    let [x, y] = ui.cursor_screen_pos();
    let pad = [9.0, 7.0];
    let layers = theme::Layers::split();
    layers.labels();
    ui.set_cursor_screen_pos([x + pad[0], y + pad[1]]);
    ui.group(body);
    let end = ui.item_rect_max();
    let b = [end[0] + pad[0], end[1] + pad[1]];
    layers.fills();
    let dl = theme::paint();
    fill(&dl, [x, y], b, t::POPUP);
    line(&dl, [x, y], b, t::BUTTON_LINE);
    drop(layers);
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([b[0] - x, b[1] - y]);
}

/// A dialog's foot: the action that Return runs, and Cancel, at the right.
/// `Some(true)` to go ahead, `Some(false)` to leave.
pub(crate) fn dialog_foot(ui: &Ui, id: &str, does: &str, danger: bool, off: Option<&str>) -> Option<bool> {
    dialog_foot_after(ui, id, does, danger, off, None).filter(|hit| *hit != Foot::Other).map(|hit| hit == Foot::Does)
}

/// [`dialog_foot`] under a field that is typed in: `returned` is Return
/// pressed there (`field::returned`), which runs the action too.
pub(crate) fn dialog_foot_typed(ui: &Ui, id: &str, does: &str, off: Option<&str>, returned: bool) -> Option<bool> {
    dialog_foot(ui, id, does, false, off).or((returned && off.is_none()).then_some(true))
}

/// What the foot of a dialog with a third answer was asked
/// ([`dialog_foot_after`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Foot {
    Does,
    Leaves,
    Other,
}

/// [`dialog_foot`] with one more button before the two: what puts the
/// dialog back as it opened.
pub(crate) fn dialog_foot_after(ui: &Ui, id: &str, does: &str, danger: bool, off: Option<&str>, other: Option<&Button<'_>>) -> Option<Foot> {
    let ok = format!("{id}-ok");
    let cancel = format!("{id}-cancel");
    let tone = if danger { Tone::Danger } else { Tone::Primary };
    let go = Button::new(&ok, does, does).tone(tone).key(Bound::Own("Return")).off(off);
    let leave = Button::new(&cancel, "Cancel", "Closes it and changes nothing").key(Bound::Own("Escape"));
    let (go, leave) = (go.dialog(ui), leave.dialog(ui));
    let [w, lw] = [go, leave].map(|b| b.natural(ui).max(size::DIALOG_BUTTON[0]));
    let [x, y] = ui.cursor_screen_pos();
    let room = ui.content_region_avail()[0];
    let from = x + (room - w - lw - space::EDGE).max(0.0);
    let mut hit = None;
    if let Some(other) = other {
        ui.set_cursor_screen_pos([from - other.natural(ui) - space::EDGE, y]);
        hit = other.show(ui).then_some(Foot::Other);
    }
    ui.set_cursor_screen_pos([from, y]);
    if go.show(ui) {
        hit = Some(Foot::Does);
    }
    ui.same_line_with_spacing(0.0, space::EDGE);
    if leave.show(ui) {
        hit = Some(Foot::Leaves);
    }
    if hit.is_none() && theme::posed().is_none() && off.is_none() && controls::enter_pressed(ui) {
        hit = Some(Foot::Does);
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::mnemonic;

    #[test]
    fn an_ampersand_marks_the_mnemonic() {
        assert_eq!(mnemonic("&File"), ("File".into(), Some((0, 'f'))));
        assert_eq!(mnemonic("Save &As..."), ("Save As...".into(), Some((5, 'a'))));
        assert_eq!(mnemonic("Plain"), ("Plain".into(), None));
    }
}
