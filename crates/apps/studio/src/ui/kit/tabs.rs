//! Tabs: a document's in the strip over the page, the plain words over a
//! page's parts, the tabs at a pane's foot and along the window's edge,
//! and the switch between workspaces.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::button::Tool;
use super::drag::{self, Cargo, Carried};
use super::icon::{self, Icon};
use super::tokens::{self as t, size, space};
use super::tips::Tip;
use super::touch::{cut_to, end_at, fill, label, mid, over, text, tight, touch, wash};
use crate::theme;

/// What was done to a [`DocTab`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TabHit {
    Show,
    Close,
    Pin,
    /// A double click: the document fills the window, or the panes come back.
    Fill,
    /// A right click, or the menu key: its menu is asked for.
    Menu,
}

/// An open document's tab.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DocTab<'a> {
    pub id: &'a str,
    pub words: &'a str,
    pub icon: Option<Icon>,
    /// In front, and whether the document has the keyboard.
    pub on: bool,
    pub focused: bool,
    /// It holds work that is not saved.
    pub dirty: bool,
    /// Whether it is pinned; `None` for one that cannot be.
    pub pinned: Option<bool>,
    pub closes: bool,
    /// It can be carried by a drag: along the strip, or on to a side.
    pub moves: bool,
    pub tip: &'a str,
}

/// What a tab carried is an entry of. Its key is the tab's `id`.
pub(crate) const TAB: &str = "document-tab";

/// A tab's pin and its cross.
const TAB_TOOL: f32 = 16.0;

impl DocTab<'_> {
    fn shown(&self) -> String {
        if self.dirty { format!("{}*", self.words) } else { self.words.to_owned() }
    }

    fn tools(&self) -> f32 {
        TAB_TOOL * (f32::from(u8::from(self.pinned.is_some())) + f32::from(u8::from(self.closes)))
    }

    /// As wide as its name. Only the one in front has room for its pin and
    /// its cross: under the pointer they lie over the end of another's
    /// name, so no tab moves as the pointer goes along the strip.
    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let icon = if self.icon.is_some() { size::ICON + space::ICON } else { 0.0 };
        let name = ui.calc_text_size(self.shown())[0];
        let rest = if self.on { name + self.tools() } else { name.max(self.tools()) };
        (2.0 * space::TAB + icon + rest).ceil()
    }

    /// Draw it `width` wide. A middle click closes it, and a double click
    /// pins one that is not pinned and fills the window with another.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<TabHit> {
        let [x, y] = ui.cursor_screen_pos();
        let (a, b) = ([x, y], [x + width, y + size::TAB]);
        let hot = over(ui, a, b);
        let tools = if self.on || hot { self.tools() } else { 0.0 };
        let on = tight(ui, || touch(ui, &label(self.words, self.id), [(width - tools).max(1.0), size::TAB], &Tip::new(self.words, self.tip).key(super::tips::Bound::Own("Ctrl+Tab"))));
        let at = x + space::TAB + if self.icon.is_some() { size::ICON + space::ICON } else { 0.0 };
        // Past its name a tab with no tools shown has only its own inset.
        let end = if tools > 0.0 { b[0] - tools - 2.0 } else { b[0] - space::TAB + 1.0 };
        // Its whole name is in its tip.
        let (name, room) = (self.shown(), (end - at).max(0.0));
        cut_to(&name, &theme::fit(ui, &name, room));
        let dl = theme::paint();
        let accent = self.on && self.focused;
        match (self.on, self.focused) {
            (true, true) => wash(&dl, a, b, t::ACCENT),
            (true, false) => fill(&dl, a, b, t::SELECTED_IDLE),
            _ if on.held || hot => fill(&dl, a, b, t::ACCENT_HOVER),
            _ => {}
        }
        let lit = accent || (hot && !self.on);
        if let Some(icon) = self.icon {
            icon::draw(ui, icon, [x + space::TAB, mid(y, size::TAB, size::ICON)]);
        }
        text(ui, &dl, at, y, size::TAB, room, if lit { t::ON_SELECTED } else { t::TEXT }, &name);
        on.ring(ui, &dl, lit);
        let mut hit = on.clicked.then_some(TabHit::Show);
        if self.closes && on.hovered && ui.is_mouse_clicked(MouseButton::Middle) {
            hit = Some(TabHit::Close);
        }
        if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
            hit = Some(if self.pinned == Some(false) { TabHit::Pin } else { TabHit::Fill });
        }
        if on.asks_menu(ui) {
            hit = Some(TabHit::Menu);
        }
        // A thing held over it opens it, so the drop can go inside.
        if !self.on && !drag::carries(TAB) && drag::sprung(ui, &on) {
            hit = Some(TabHit::Show);
        }
        if self.moves {
            drag::carry(ui, &on, || Carried {
                what: Cargo::Entry { of: TAB.into(), key: self.id.to_owned() },
                name: self.words.to_owned(),
                icon: self.icon.unwrap_or(Icon::Document),
                picture: None,
                count: 1,
            });
        }
        // The pin and the cross show on the tab in front and under the pointer.
        if self.on || hot {
            let mut left = b[0] - tools - 2.0;
            let pin = self.pinned.map(|p| (Icon::Pin, if p { "Unpin" } else { "Pin" }, "Keeps it open and first in the strip", TabHit::Pin));
            let close = self.closes.then_some((Icon::Close, "Close", "Closes the tab. A middle click does too", TabHit::Close));
            for (icon, name, says, does) in pin.into_iter().chain(close) {
                ui.set_cursor_screen_pos([left, mid(y, size::TAB, TAB_TOOL)]);
                if Tool::new(&format!("{}-{name}", self.id), icon, name, says).side(TAB_TOOL).over_accent(lit).show(ui) {
                    hit = Some(does);
                }
                left += TAB_TOOL;
            }
        }
        end_at(ui, [b[0], y]);
        hit
    }
}

/// The line under the strip of document tabs, across `width`.
pub(crate) fn doc_line(ui: &Ui, width: f32, focused: bool) {
    let [x, y] = ui.cursor_screen_pos();
    let colour = if focused { t::ACCENT } else { t::SELECTED_IDLE };
    fill(&theme::paint(), [x, y], [x + width, y + size::TAB_LINE], colour);
    end_at(ui, [x, y + size::TAB_LINE]);
}

/// Which tab the arrows step to from the one that has the keyboard.
fn stepped(ui: &Ui, focused: bool, n: usize, count: usize) -> Option<usize> {
    if !focused || theme::posed().is_some() {
        return None;
    }
    if ui.is_key_pressed(Key::RightArrow) {
        (n + 1 < count).then_some(n + 1)
    } else if ui.is_key_pressed(Key::LeftArrow) {
        n.checked_sub(1)
    } else {
        None
    }
}

/// Words over a page's parts: LEVELS, LEARN.
pub(crate) fn word_tabs(ui: &Ui, id: &str, words: &[&str], on: usize) -> Option<usize> {
    let mut hit = None;
    for (n, word) in words.iter().enumerate() {
        if n > 0 {
            ui.same_line_with_spacing(0.0, 2.0 * space::WORD);
        }
        let shown = word.to_uppercase();
        let w = ui.calc_text_size(&shown)[0].ceil();
        let at = touch(ui, &label(&shown, &format!("{id}-{n}")), [w, size::BLOCK], &Tip::new(word, "Shows this part"));
        let dl = theme::paint();
        let ink = if n == on { t::LINK } else { at.ease(t::LABEL, t::ACCENT_HOVER, t::ACCENT_PRESS) };
        text(ui, &dl, at.min[0], at.min[1], size::BLOCK, w + 1.0, ink, &shown);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(stepped(ui, at.focused, n, words.len())).or(hit);
    }
    hit
}

/// How tall [`head_tabs`] are.
pub(crate) const HEAD: f32 = 32.0;

/// A page's parts in larger words at the foot of the picture over it, as
/// each part's name and what it holds: the one shown is white, over a line.
pub(crate) fn head_tabs(ui: &Ui, id: &str, words: &[(&str, &str)], on: usize) -> Option<usize> {
    const LINE: f32 = 3.0;
    let _larger = ui.push_font_with_size(None::<dear_imgui_rs::FontId>, 16.0);
    let mut hit = None;
    for (n, (word, does)) in words.iter().enumerate() {
        if n > 0 {
            ui.same_line_with_spacing(0.0, 3.0 * space::WORD);
        }
        let w = ui.calc_text_size(word)[0].ceil();
        let at = touch(ui, &label(word, &format!("{id}-{n}")), [w, HEAD], &Tip::new(word, does));
        let dl = theme::paint();
        let ink = if n == on { t::ON_SELECTED } else { at.ease(t::LABEL, t::ON_SELECTED, t::LINK) };
        text(ui, &dl, at.min[0], at.min[1], HEAD - LINE, w + 1.0, ink, word);
        if n == on {
            fill(&dl, [at.min[0], at.max[1] - LINE], at.max, t::ACCENT_HOVER);
        }
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(stepped(ui, at.focused, n, words.len())).or(hit);
    }
    hit
}

/// The switch between workspaces, at the toolbar's right.
pub(crate) fn switch(ui: &Ui, id: &str, words: &[(&str, &str)], on: usize) -> Option<usize> {
    let mut hit = None;
    for (n, (word, tip)) in words.iter().enumerate() {
        if n > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let w = (ui.calc_text_size(word)[0] + 2.0 * space::WORD).ceil();
        let at = touch(ui, &label(word, &format!("{id}-{n}")), [w, size::TOOL], &Tip::new(word, tip));
        let dl = theme::paint();
        let face = if n == on { t::SELECTED_IDLE } else { at.ease(theme::FLAT_BUTTON, theme::Surface::Chrome.hover(), t::ACCENT) };
        fill(&dl, at.min, at.max, face);
        text(ui, &dl, at.min[0] + space::WORD, at.min[1], size::TOOL, w, if n == on { t::TEXT } else { t::LABEL }, word);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(stepped(ui, at.focused, n, words.len())).or(hit);
    }
    hit
}

pub(crate) fn switch_width(ui: &Ui, words: &[(&str, &str)]) -> f32 {
    words.iter().map(|(w, _)| (ui.calc_text_size(w)[0] + 2.0 * space::WORD).ceil()).sum()
}

/// The panes that share a place, at its foot. The one shown joins it.
pub(crate) fn foot_tabs(ui: &Ui, id: &str, words: &[&str], on: usize, width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + size::FOOT_TAB], t::WINDOW);
    let mut hit = None;
    let mut left = x;
    for (n, word) in words.iter().enumerate() {
        let room = (x + width - left).max(0.0);
        let w = (ui.calc_text_size(word)[0] + 2.0 * space::TAB).ceil().min(room);
        if w < 2.0 * space::TAB {
            break;
        }
        ui.set_cursor_screen_pos([left, y]);
        let at = tight(ui, || touch(ui, &label(word, &format!("{id}-{n}")), [w, size::FOOT_TAB], &Tip::new(word, "Shows this pane")));
        let shown = n == on;
        let face = if shown { t::PANE } else { at.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS) };
        fill(&dl, at.min, at.max, face);
        let ink = if shown { t::LINK } else { at.ease(t::LABEL, t::ACCENT_HOVER, t::LINK) };
        text(ui, &dl, left + space::TAB, y, size::FOOT_TAB, w - space::TAB, ink, word);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(stepped(ui, at.focused, n, words.len())).or(hit);
        left += w;
    }
    end_at(ui, [x, y + size::FOOT_TAB]);
    hit
}

/// The panes put away along the window's foot (Error List, Output), each
/// over a bar, as its id and its words. Pressing one slides it out; `on`
/// is the one that is.
pub(crate) fn edge_tabs(ui: &Ui, id: &str, words: &[(&str, &str)], on: Option<usize>) -> Option<usize> {
    const BAR: f32 = 4.0;
    let mut hit = None;
    for (n, (key, word)) in words.iter().enumerate() {
        if n > 0 {
            ui.same_line_with_spacing(0.0, 12.0);
        }
        let w = ui.calc_text_size(word)[0].ceil();
        let h = size::BUTTON + BAR;
        let at = tight(ui, || touch(ui, &label(word, &format!("{id}-{key}")), [w, h], &Tip::new(word, "Slides the pane out, and puts it away again")));
        let dl = theme::paint();
        let up = on == Some(n);
        let ink = if up { t::LINK } else { at.ease(t::LABEL, t::ACCENT_HOVER, t::LINK) };
        text(ui, &dl, at.min[0], at.min[1], size::BUTTON, w + 1.0, ink, word);
        let bar = if up { t::ACCENT } else { at.ease(t::LINE, t::ACCENT_HOVER, t::ACCENT) };
        fill(&dl, [at.min[0], at.max[1] - BAR], at.max, bar);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(stepped(ui, at.focused, n, words.len())).or(hit);
    }
    hit
}

/// A strip of words over what they switch: a preview's Drive, Look and
/// Damage. The one in front is filled.
pub(crate) fn strip_tabs(ui: &Ui, id: &str, words: &[(&str, &str)], on: usize) -> Option<usize> {
    let mut hit = None;
    for (n, (word, does)) in words.iter().enumerate() {
        if n > 0 {
            ui.same_line_with_spacing(0.0, 0.0);
        }
        let w = (ui.calc_text_size(word)[0] + 2.0 * 8.0).ceil();
        let at = touch(ui, &label(word, &format!("{id}-{n}")), [w, size::TOOL], &Tip::new(word, does));
        let dl = theme::paint();
        let front = n == on;
        fill(&dl, at.min, at.max, if front { t::ACCENT } else { at.ease(theme::FLAT_BUTTON, t::LINE, t::ACCENT) });
        text(ui, &dl, at.min[0] + 8.0, at.min[1], size::TOOL, w, if front { t::ON_SELECTED } else { t::LABEL }, word);
        at.ring(ui, &dl, front);
        hit = at.clicked.then_some(n).or(stepped(ui, at.focused, n, words.len())).or(hit);
    }
    hit
}

/// How wide [`strip_tabs`] is.
pub(crate) fn strip_width(ui: &Ui, words: &[(&str, &str)]) -> f32 {
    words.iter().map(|(w, _)| (ui.calc_text_size(w)[0] + 2.0 * 8.0).ceil()).sum()
}

/// What a list is narrowed to, in equal parts across `width`: All tags,
/// the open level's own (`gold`), Changed. Each has its words and why it
/// cannot be shown.
pub(crate) fn scope_tabs(ui: &Ui, id: &str, words: &[(&str, Option<&str>)], on: usize, gold: Option<usize>, width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let each = width / words.len().max(1) as f32;
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + size::BLOCK], t::WINDOW);
    let mut hit = None;
    for (n, (word, why)) in words.iter().enumerate() {
        let _off = theme::off(ui, *why);
        ui.set_cursor_screen_pos([x + n as f32 * each, y]);
        let at = tight(ui, || touch(ui, &label(word, &format!("{id}-{n}")), [each, size::BLOCK], &Tip::new(word, "Narrows the list to these")));
        let shown = theme::fit(ui, word, each - 4.0);
        cut_to(word, &shown);
        fill(&dl, at.min, at.max, if n == on { t::LINE } else { at.ease(theme::FLAT_BUTTON, t::BAND, t::BUTTON_PRESS) });
        if n == on {
            let under = if gold == Some(n) { t::GOLD } else { t::ACCENT };
            fill(&dl, [at.min[0], at.max[1] - 2.0], at.max, under);
        }
        let w = ui.calc_text_size(&shown)[0];
        text(ui, &dl, (at.min[0] + (each - w) * 0.5).round(), y, size::BLOCK, each - 4.0, t::TEXT, &shown);
        at.ring(ui, &dl, false);
        let step = stepped(ui, at.focused, n, words.len()).filter(|to| words[*to].1.is_none());
        hit = at.clicked.then_some(n).or(step).or(hit);
    }
    super::touch::line(&dl, [x, y], [x + width, y + size::BLOCK], t::LINE);
    end_at(ui, [x, y + size::BLOCK]);
    hit
}
