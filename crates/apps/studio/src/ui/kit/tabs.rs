//! Tabs: a document's in the strip over the page, the plain words over a
//! page's parts, the tabs at a pane's foot and along the window's edge,
//! and the switch between workspaces.

pub(crate) mod marked;


use dear_imgui_rs::{MouseButton, Ui};

use super::button::Tool;
use super::drag::{self, Cargo, Carried};
use super::icon::{self, Icon};
use super::menu::MenuRow;
use super::tokens::{self as t, size, space};
use super::tips::Tip;
use super::touch::{cut_to, end_at, fill, finish, label, line, mid, name_of, over, text, tight, touch};
use crate::theme;
use crate::ui::interact::{tab_focus, tab_step};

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
    Rename,
}

/// An open document's tab.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DocTab<'a> {
    pub id: &'a str,
    pub words: &'a str,
    pub icon: Option<Icon>,
    /// How much of its work is done, 0 to 1: a ring that fills, in the
    /// place of the icon.
    pub ring: Option<f32>,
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

/// A ring round `centre` that fills from its top as work is done.
fn ring(dl: &theme::Paint, centre: [f32; 2], done: f32, colour: [f32; 4]) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let ink = theme::ink(colour);
    dl.add_arc(centre, RING, 0.0, TAU, theme::faded(ink, 0.25), RING_LINE);
    let done = done.clamp(0.0, 1.0);
    if done > 0.0 {
        dl.add_arc(centre, RING, -FRAC_PI_2, done * TAU - FRAC_PI_2, ink, RING_LINE);
    }
}

/// What a tab carried is an entry of. Its key is the tab's `id`.
pub(crate) const TAB: &str = "document-tab";

const CHROME_ICON: f32 = 14.0;
const RING: f32 = 5.0;
const RING_LINE: f32 = 2.0;
const TAB_GAP: f32 = 4.0;
const TAB_TOOL: f32 = CHROME_ICON + TAB_GAP;
const TAB_ACTIVE_RIGHT: f32 = 4.0;
// The tab's controls use half the gap on either side of their artwork.
const TOOL_EDGE: f32 = TAB_GAP * 0.5;
const ACTIVE_SPACER: f32 = 2.0;
/// The least of a tab that opens it: its icon and the first of its name.
const PRESS: f32 = 64.0;

impl DocTab<'_> {
    fn shown(&self) -> String {
        if self.dirty { format!("{}*", self.words) } else { self.words.to_owned() }
    }

    fn tools(&self) -> f32 {
        TAB_TOOL * (f32::from(u8::from(self.pinned.is_some())) + f32::from(u8::from(self.closes)))
    }

    fn name_at(&self) -> f32 {
        space::tab() + if self.icon.is_some() { CHROME_ICON + TAB_GAP } else { 0.0 }
    }

    fn after_name(&self, tools: f32) -> f32 {
        if tools > 0.0 { TAB_ACTIVE_RIGHT + tools + TAB_GAP + ACTIVE_SPACER } else { space::tab() }
    }

    /// The controls it shows: both on the tab in front, the cross alone on
    /// another under the pointer, and none where they would leave less than
    /// [`PRESS`] to press. A press on a tab that is not in front opens it and
    /// never pins it.
    fn tools_shown(&self, hot: bool, width: f32) -> (bool, bool) {
        let (pin, close) = (self.on && self.pinned.is_some(), self.closes && (self.on || hot));
        let wide = TAB_TOOL * (f32::from(u8::from(pin)) + f32::from(u8::from(close)));
        if width - self.after_name(wide) >= PRESS { (pin, close) } else { (false, false) }
    }

    /// Every tab has room for its pin and its cross, shown or not: its name
    /// stays whole under the pointer, and no tab moves when another comes to
    /// the front.
    pub(crate) fn width(&self, ui: &Ui) -> f32 {
        let tools = self.tools();
        (self.name_at() + ui.calc_text_size(self.shown())[0] + self.after_name(tools)).ceil().max(size::TAB_LEAST)
    }

    /// Draw it `width` wide. A middle click closes it, and a double click
    /// pins one that is not pinned and fills the window with another.
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<TabHit> {
        self.show_in(ui, width, 0, 1).map(|(_, hit)| hit)
    }

    pub(crate) fn show_in(&self, ui: &Ui, width: f32, index: usize, count: usize) -> Option<(usize, TabHit)> {
        let [x, y] = ui.cursor_screen_pos();
        let (a, b) = ([x, y], [x + width, y + size::TAB]);
        let hot = over(ui, a, b);
        let (pins, closes) = self.tools_shown(hot, width);
        let tools = TAB_TOOL * (f32::from(u8::from(pins)) + f32::from(u8::from(closes)));
        let tool_start = width - tools - (TAB_ACTIVE_RIGHT - TOOL_EDGE);
        let hit_width = if tools > 0.0 { tool_start } else { width };
        let tip = Tip::new(self.words, self.tip).written(true).key(super::tips::Bound::Own("Ctrl+Tab")).taken(self.on);
        tab_focus(ui, TAB, index);
        let on = tight(ui, || touch(ui, &label(self.words, self.id), [hit_width, size::TAB], &tip));
        if ui.is_item_visible() {
            crate::paint_probe::pose::tab(self.id, self.words, self.on, self.dirty);
        }
        super::focus::row(ui);
        let at = x + self.name_at();
        let (name, room) = (self.shown(), (width - self.after_name(tools) - self.name_at()).max(0.0));
        // The mark of a change is not part of the name, and not in the tip.
        let fits = crate::ui::kit::words::fit(ui, &name, room);
        cut_to(if fits == name { &name } else { self.words }, &fits);
        let dl = theme::paint();
        let _paint = crate::paint_probe::role("tab");
        let accent = (self.on && self.focused) || on.held;
        if accent {
            fill(&dl, a, b, strip_face(true));
        } else if self.on {
            fill(&dl, a, b, strip_face(false));
        } else if hot {
            fill(&dl, a, b, t::ACCENT_HOVER);
        }
        let lit = accent || hot && !self.on;
        if let Some(icon) = self.icon.filter(|_| width >= space::tab() + CHROME_ICON) {
            let at = [x + space::tab(), mid(y, size::TAB, CHROME_ICON)];
            match self.ring {
                Some(done) => ring(&dl, at.map(|v| v + CHROME_ICON * 0.5), done, if lit { t::ON_SELECTED } else { t::TEXT }),
                None => icon::on_face(ui, icon, at, CHROME_ICON, 1.0, lit),
            }
        }
        if room > 0.0 {
            let _clip = dl.clip([at, y], [at + room, b[1]]);
            text(ui, &dl, at, y, size::TAB, room, if lit { t::ON_SELECTED } else { t::TEXT }, &name);
        }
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
        } else if super::rename::requested(ui, &on) {
            hit = Some(TabHit::Rename);
        }
        // A thing held over it opens it, so the drop can go inside.
        if !self.on && !drag::carries(TAB) && drag::sprung(ui, &on) {
            hit = Some(TabHit::Show);
        }
        if self.moves {
            drag::carry(ui, &on, || Carried {
                what: Cargo::Entry { of: TAB.into(), key: self.id.to_owned() },
                name: self.words.to_owned(),
                icon: self.icon.unwrap_or(Icon::Text),
                picture: None,
                count: 1,
            });
        }
        if tools > 0.0 {
            let mut left = x + tool_start;
            let pin = self.pinned.filter(|_| pins).map(|p| {
                // One that is not pinned has its pin on its side.
                let (icon, name, says) = if p {
                    (Icon::Pin, "Unpin", "Closes it when another takes its place")
                } else {
                    (Icon::PinSideways, "Pin", "Keeps it open")
                };
                (icon, name, says, TabHit::Pin)
            });
            let close = closes.then_some((Icon::Close, "Close", "Closes the tab. A middle click does too", TabHit::Close));
            for (icon, name, says, does) in pin.into_iter().chain(close) {
                ui.set_cursor_screen_pos([left, mid(y, size::TAB, TAB_TOOL)]);
                if Tool::new(&format!("{}-{name}", self.id), icon, name, says).side(TAB_TOOL).over_accent(lit).show(ui) {
                    hit = Some(does);
                }
                left += TAB_TOOL;
            }
        }
        end_at(ui, [b[0], y]);
        hit.map(|hit| (index, hit)).or_else(|| {
            tab_step(ui, TAB, on.focused, index, count, |_| true).map(|to| (to, TabHit::Show))
        })
    }
}

/// The tab in front and the line under the strip are one flat colour, so
/// the two join: the accent, or grey while a pane has the keyboard.
fn strip_face(focused: bool) -> [f32; 4] {
    if focused { t::ACCENT } else { t::LINE }
}

/// The line under the strip of document tabs, across `width`. It is as tall
/// in either colour, so the page under it stays where it is.
pub(crate) fn doc_line(ui: &Ui, width: f32, focused: bool) {
    let [x, y] = ui.cursor_screen_pos();
    fill(&theme::paint(), [x, y], [x + width, y + size::TAB_LINE], strip_face(focused));
    end_at(ui, [x, y + size::TAB_LINE]);
}

/// Words over a page's parts: LEVELS, LEARN. A word with no room before the
/// page's edge starts another line, where it can be pressed.
pub(crate) fn word_tabs(ui: &Ui, id: &str, words: &[&str], on: usize) -> Option<usize> {
    let mut hit = None;
    let start = ui.cursor_screen_pos()[0];
    let edge = start + ui.content_region_avail()[0];
    let mut end = start;
    for (n, word) in words.iter().enumerate() {
        let shown = word.to_uppercase();
        let w = ui.calc_text_size(&shown)[0].ceil();
        let gap = 2.0 * space::word();
        if n > 0 && end + gap + w <= edge {
            ui.same_line_with_spacing(0.0, gap);
        } else if n > 0 {
            ui.set_cursor_screen_pos([start, ui.cursor_screen_pos()[1]]);
        }
        tab_focus(ui, id, n);
        let at = touch(ui, &label(&shown, &format!("{id}-{n}")), [w, size::BLOCK], &Tip::new(word, "Shows this part").written(true).taken(n == on));
        end = at.max[0];
        let dl = theme::paint();
        let ink = if n == on { t::LINK } else { at.ease(t::LABEL, t::ACCENT_HOVER, t::ACCENT_PRESS) };
        let _paint = crate::paint_probe::role("tab");
        text(ui, &dl, at.min[0], at.min[1], size::BLOCK, w + 1.0, ink, &shown);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(tab_step(ui, id, at.focused, n, words.len(), |_| true)).or(hit);
    }
    hit
}

/// A tool of the map's rail. The glyph is part of the probe label.
#[cfg(feature = "native")]
pub(crate) fn level_tab(ui: &Ui, tab: crate::app::level_tab::LevelTab, selected: bool, tip: &str) -> bool {
    let (glyph, ink) = theme::type_glyph::level_tab(tab);
    let name = tab.label();
    let id = format!("level-tab-{name}");
    let item = label(glyph, &id);
    let does = if tip == name { "Shows this tool" } else { tip };
    let answer = Tool::new(&id, Icon::Label, name, does).on(selected).side(theme::RAIL_ICON)
        .answer_with(ui, &item, |dl, at, side, off| {
            let _font = crate::ui::kit::icon::font_size(ui, side);
            let x = mid(at[0], side, ui.calc_text_size(glyph)[0]);
            let ink = if off { t::DISABLED } else { ink };
            dl.add_text([x, crate::ui::kit::words::text_top(ui, at[1], side)], theme::ink(ink), glyph);
        });
    super::audit::record(super::audit::Kind::Tab, &item);
    answer == Some(super::button::ToolHit::Run)
}

/// A segmented switch. The target and its field share one height.
pub(crate) fn switch(ui: &Ui, id: &str, words: &[(&str, &str)], on: usize) -> Option<usize> {
    switch_with(ui, id, &[], &[], words.len(), on, false, None, |n| (words[n].0, words[n].1, None))
}

/// A choice between views named by their labels.
pub(crate) fn segmented(ui: &Ui, options: &[&str], id: &str, selected: usize) -> Option<usize> {
    segmented_tips(ui, options, &[], id, selected)
}

/// A choice between views with a tip for each. The last tip also describes
/// any options beyond it.
pub(crate) fn segmented_tips(ui: &Ui, options: &[&str], tips: &[&str], id: &str, selected: usize) -> Option<usize> {
    segmented_all(ui, options, tips, &[], id, selected)
}

/// A segmented choice with a reason for each unavailable option.
pub(crate) fn segmented_all(ui: &Ui, options: &[&str], tips: &[&str], off: &[Option<&str>], id: &str, selected: usize) -> Option<usize> {
    if options.len() <= 1 {
        return None;
    }
    switch_with(ui, id, &[], &[], options.len(), selected, true, None, |n| {
        (options[n], choice_tip(tips, n), off.get(n).copied().flatten())
    })
}

fn choice_tip<'a>(tips: &[&'a str], n: usize) -> &'a str {
    tips.get(n).or(tips.last()).copied().unwrap_or("Shows this view")
}

pub(crate) fn named(ui: &Ui, id: &str, ids: &[&str], words: &[(&str, &str)], on: usize) -> Option<usize> {
    named_choices(ui, id, ids, words, &[], on, None)
}

/// Stable item IDs and refusal reasons survive switching between natural
/// and equal-width segments. A width requests the full joined row.
pub(crate) fn named_choices(
    ui: &Ui, id: &str, ids: &[&str], words: &[(&str, &str)], off: &[Option<&str>], on: usize, width: Option<f32>,
) -> Option<usize> {
    switch_with(ui, id, ids, &[], words.len(), on, true, width, |n| (words[n].0, words[n].1, off.get(n).copied().flatten()))
}

/// Joined tool choices with one icon before each name. The whole segment
/// keeps its ID, tooltip and keyboard target.
pub(crate) fn named_icons(
    ui: &Ui, id: &str, ids: &[&str], words: &[(&str, &str)], off: &[Option<&str>], on: usize, icons: &[Icon],
) -> Option<usize> {
    switch_with(ui, id, ids, icons, words.len(), on, true, None, |n| (words[n].0, words[n].1, off.get(n).copied().flatten()))
}

#[allow(clippy::too_many_arguments)]
fn switch_with<'a>(
    ui: &Ui, id: &str, ids: &[&str], icons: &[Icon], count: usize, on: usize, audit: bool,
    width: Option<f32>,
    choice: impl Fn(usize) -> (&'a str, &'a str, Option<&'a str>),
) -> Option<usize> {
    super::bar::stand(ui, size::field(), || switch_here(ui, id, ids, icons, count, on, audit, width, choice))
}

#[allow(clippy::too_many_arguments)]
fn switch_here<'a>(
    ui: &Ui, id: &str, ids: &[&str], icons: &[Icon], count: usize, on: usize, audit: bool,
    width: Option<f32>,
    choice: impl Fn(usize) -> (&'a str, &'a str, Option<&'a str>),
) -> Option<usize> {
    let columns = width.map(|w| super::layout::solve(&vec![super::layout::Len::REST; count], w, 0.0));
    let height = size::field();
    let mut hit = None;
    // On a bar the line began above the switch.
    let top = ui.cursor_screen_pos()[1];
    for n in 0..count {
        let (word, tip, why) = choice(n);
        let first = n == 0;
        let last = n + 1 == count;
        if !first {
            ui.same_line_with_spacing(0.0, 0.0);
            let [x, _] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x, top]);
        }
        let icon = icons.get(n).copied();
        let lead = if icon.is_some() { size::ICON + space::icon() } else { 0.0 };
        let w = columns.as_ref().map_or_else(|| segment_width(ui, word) + lead + if last { 1.0 } else { 0.0 }, |c| c[n].1);
        if w < 1.0 {
            continue;
        }
        let item = if let Some(key) = ids.get(n) { label(word, key) } else { label(word, &format!("{id}-{n}")) };
        let off = crate::ui::kit::touch::disabled::off(ui, why);
        let disabled = crate::ui::kit::touch::disabled::off_now().is_some();
        if !disabled {
            tab_focus(ui, id, n);
        }
        let at = touch(ui, &item, [w, height], &Tip::new(word, tip).written(true).taken(n == on));
        drop(off);
        if audit && at.id != 0 {
            super::audit::record(super::audit::Kind::Tab, &item);
        }
        let dl = theme::paint();
        let top = at.min[1];
        let (a, b) = (at.min, at.max);
        let selected = n == on;
        let face = if selected && theme::is_light() { t::SELECTED_CARD } else if selected { t::PANE } else if disabled { t::FIELD } else { at.ease(t::FIELD, t::FIELD_HOVER, t::ACCENT_PRESS) };
        fill(&dl, a, b, face);
        if selected {
            line(&dl, a, b, if disabled { t::FIELD_LINE } else { t::LINK });
        } else {
            fill(&dl, a, [b[0], top + 1.0], t::FIELD_LINE);
            fill(&dl, [a[0], b[1] - 1.0], b, t::FIELD_LINE);
            if first {
                fill(&dl, a, [a[0] + 1.0, b[1]], t::FIELD_LINE);
            }
            if last || n + 1 != on {
                fill(&dl, [b[0] - 1.0, top], b, t::FIELD_LINE);
            }
        }
        let ink = if disabled { t::DISABLED } else if selected { t::TEXT } else if at.held { t::ON_SELECTED } else { t::LABEL };
        let inset = if columns.is_some() { ((w - ui.calc_text_size(word)[0]) * 0.5).max(space::FIELD) } else { space::word() };
        if let Some(icon) = icon {
            icon::draw_at(ui, icon, [a[0] + inset, mid(top, height, size::ICON)], size::ICON, if disabled { 0.35 } else { 1.0 });
        }
        text(ui, &dl, a[0] + inset + lead, top, height, w - 2.0 * inset - lead, ink, word);
        finish(ui, &dl, a, b, at.focused, false);
        if !disabled {
            let step = tab_step(ui, id, at.focused, n, count, |to| choice(to).2.is_none());
            hit = at.clicked.then_some(n).or(step).or(hit);
        }
    }
    hit
}

fn segment_width(ui: &Ui, word: &str) -> f32 {
    (ui.calc_text_size(word)[0] + 2.0 * space::word()).ceil() + 1.0
}

pub(crate) fn switch_width(ui: &Ui, words: &[(&str, &str)]) -> f32 {
    width_of(ui, words.iter().map(|(word, _)| *word))
}

pub(crate) fn segmented_width(ui: &Ui, words: &[String]) -> f32 {
    width_of(ui, words.iter().map(String::as_str))
}

fn width_of<'a>(ui: &Ui, words: impl ExactSizeIterator<Item = &'a str>) -> f32 {
    let edge = if words.len() == 0 { 0.0 } else { 1.0 };
    words.map(|w| segment_width(ui, w)).sum::<f32>() + edge
}

/// A choice shown as segments when there is room, or a combo when narrow.
/// Both modes identify each option by the same label and stable ID.
pub(crate) fn choice(ui: &Ui, name: &str, options: &[&str], does: &[&str], id: &str, selected: usize, width: f32) -> Option<usize> {
    if options.len() <= 1 {
        return None;
    }
    if width_of(ui, options.iter().copied()) <= width {
        return segmented_tips(ui, options, does, id, selected);
    }
    let current = options.get(selected).copied().unwrap_or("\u{2014}");
    let shown = format!("{name}: {current}");
    let tip = Tip::new(name, "Lists the choices").note(current);
    let combo = super::field::Combo::new(id, tip, &shown, width);
    let mut picked = None;
    combo.list_as_menu(ui, || {
        for (n, word) in options.iter().enumerate() {
            let item = label(word, &format!("{id}-{n}"));
            if super::menu::MenuRow::from_label(&item).does(choice_tip(does, n)).radio(n == selected).show(ui) {
                picked = Some(n);
            }
        }
    });
    picked
}

/// A pane's tab: its name, and what is said beside it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct PaneTab<'a> {
    pub words: &'a str,
    /// A number is a count and has a badge round it. Anything else is said
    /// after the name.
    pub note: Option<&'a str>,
}

impl<'a> PaneTab<'a> {
    pub(crate) fn new(words: &'a str) -> Self {
        Self { words, note: None }
    }

    pub(crate) fn note(mut self, note: Option<&'a str>) -> Self {
        self.note = note;
        self
    }

    fn counts(&self) -> bool {
        self.note.is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
    }

    /// The room its note takes along the tab, with the gap before it.
    fn beside(&self, ui: &Ui) -> f32 {
        match self.note {
            None => 0.0,
            Some(n) if self.counts() => COUNT_GAP + count_width(ui, n),
            Some(n) => space::icon() + ui.calc_text_size(n)[0],
        }
    }

    /// Draw the note from `x`, on the row at `y` that is `h` tall.
    fn draw_note(&self, ui: &Ui, dl: &theme::Paint, x: f32, y: f32, h: f32) {
        let Some(note) = self.note else { return };
        if self.counts() {
            count(ui, dl, [x + COUNT_GAP, y + ((h - COUNT) * 0.5).round()], note);
        } else {
            text(ui, dl, x + space::icon(), y, h, f32::MAX, t::DIM, note);
        }
    }

    fn does(&self, does: &str) -> String {
        if self.counts() { format!("{does}. {} waiting in it", self.note.unwrap_or_default()) } else { does.to_owned() }
    }
}

/// How tall the badge round a count is, and the gap before it.
const COUNT: f32 = 14.0;
const COUNT_GAP: f32 = 6.0;

fn count_width(ui: &Ui, n: &str) -> f32 {
    (crate::ui::kit::words::caption_width(ui, n) + 8.0).ceil().max(COUNT + 2.0)
}

/// A count in its badge, its top left at `at`.
fn count(ui: &Ui, dl: &theme::Paint, at: [f32; 2], n: &str) {
    let w = count_width(ui, n);
    dl.add_rect(at, [at[0] + w, at[1] + COUNT], theme::ink(t::LINE)).filled(true).build();
    let x = at[0] + ((w - crate::ui::kit::words::caption_width(ui, n)) * 0.5).round();
    let y = at[1] + ((COUNT - theme::CAPTION_SIZE) * 0.5).round();
    crate::ui::kit::words::caption_text(ui, dl, [x, y], theme::ink(t::TEXT), n);
}

/// The panes that share a place, at its foot. The one shown joins it.
pub(crate) fn foot_tabs(ui: &Ui, id: &str, words: &[&str], on: usize, width: f32) -> Option<usize> {
    foot_tabs_told(ui, id, words, &[], on, width)
}

pub(crate) fn foot_tabs_told(ui: &Ui, id: &str, words: &[&str], tips: &[&str], on: usize, width: f32) -> Option<usize> {
    let all: Vec<PaneTab<'_>> = words.iter().map(|words| PaneTab::new(words)).collect();
    pane_tabs(ui, id, &all, tips, on, width)
}

/// The sides of a pane's tab where the usual ones leave a tab no room.
const PANE_TAB_TIGHT: f32 = 6.0;

/// The button that lists the panes there is no room for.
const PANE_TAB_MORE: f32 = 24.0;

/// Which of tabs `wide` each stand in `room`, in their order, and which are
/// listed at the end instead. `on` always stands.
fn pane_room(wide: &[f32], on: usize, room: f32) -> (Vec<usize>, Vec<usize>) {
    if wide.iter().sum::<f32>() <= room {
        return ((0..wide.len()).collect(), Vec::new());
    }
    let mut left = room - PANE_TAB_MORE - wide.get(on).copied().unwrap_or(0.0);
    let mut full = false;
    (0..wide.len()).partition(|&n| {
        if n == on {
            return true;
        }
        full |= wide[n] > left;
        if !full {
            left -= wide[n];
        }
        !full
    })
}

/// [`foot_tabs`] of panes with something to say. A name is never cut to
/// make room for another: the panes that do not fit are listed at the end.
pub(crate) fn pane_tabs(ui: &Ui, id: &str, all: &[PaneTab<'_>], tips: &[&str], on: usize, width: f32) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    fill(&dl, [x, y], [x + width, y + size::FOOT_TAB], t::WINDOW);
    let mut hit = None;
    let mut left = x;
    let wide = |n: usize, side: f32| (ui.calc_text_size(all[n].words)[0] + all[n].beside(ui) + 2.0 * side).ceil();
    let every = |side: f32| (0..all.len()).map(|n| wide(n, side)).collect::<Vec<f32>>();
    let side = if every(space::tab()).iter().sum::<f32>() <= width { space::tab() } else { PANE_TAB_TIGHT.min(space::tab()) };
    let (stand, listed) = pane_room(&every(side), on, width);
    let end = x + width - if listed.is_empty() { 0.0 } else { PANE_TAB_MORE };
    for &n in &stand {
        let tab = &all[n];
        let (word, beside) = (tab.words, tab.beside(ui));
        let shown = n == on;
        let inset = side;
        let w = wide(n, side).min((end - left).max(0.0));
        if w < beside + 2.0 * inset {
            break;
        }
        ui.set_cursor_screen_pos([left, y]);
        tab_focus(ui, id, n);
        let does = tips.get(n).copied().unwrap_or("Shows this pane");
        let at = tight(ui, || touch(ui, &label(word, &format!("{id}-{n}")), [w, size::FOOT_TAB], &Tip::new(word, &tab.does(does)).written(true).taken(n == on)));
        let face = if shown { t::PANE } else { at.ease(theme::FLAT_BUTTON, t::SECTION_HOVER, t::BUTTON_PRESS) };
        fill(&dl, at.min, at.max, face);
        let ink = if shown { t::TAB_INK } else { at.ease(t::LABEL, t::LINK, t::ON_SELECTED) };
        name_of(ui, &dl, &at, [left + inset, y], 22.0, w - beside - 2.0 * inset, ink, word);
        tab.draw_note(ui, &dl, left + w - inset - beside, y, 22.0);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(tab_step(ui, id, at.focused, n, all.len(), |_| true)).or(hit);
        left += w;
    }
    if !listed.is_empty() && width >= PANE_TAB_MORE {
        ui.set_cursor_screen_pos([left, y]);
        let list = format!("##{id}-panes");
        if Tool::new(&format!("{id}-more"), Icon::More, "More panes", "Lists the panes there is no room for").side(PANE_TAB_MORE).show(ui) {
            super::menu::open_below(ui, &list, false);
        }
        if let Some(_list) = super::menu::popup(ui, &list) {
            for n in listed {
                let does = all[n].does(tips.get(n).copied().unwrap_or("Shows this pane"));
                if MenuRow::new(&format!("{id}-listed-{n}"), all[n].words).does(&does).show(ui) {
                    hit = Some(n);
                }
            }
        }
        left += PANE_TAB_MORE;
    }
    super::tips::keep_clear([x, y], [left, y + size::FOOT_TAB]);
    end_at(ui, [x, y + size::FOOT_TAB]);
    hit
}

/// The panes put away along the window's foot (Error List, Output), each
/// over a bar, as its id and its tab. Pressing one slides it out; `on`
/// is the one that is.
pub(crate) fn edge_tabs(ui: &Ui, id: &str, all: &[(&str, PaneTab<'_>)], on: Option<usize>) -> Option<usize> {
    let mut hit = None;
    for (n, (key, tab)) in all.iter().enumerate() {
        let word = tab.words;
        if n > 0 {
            ui.same_line_with_spacing(0.0, 12.0);
        }
        let name = ui.calc_text_size(word)[0];
        let w = name + tab.beside(ui);
        let h = size::button() + BAR;
        tab_focus(ui, id, n);
        let does = tab.does("Slides the pane out, and puts it away again");
        let at = tight(ui, || touch(ui, &label(word, &format!("{id}-{key}")), [w, h], &Tip::new(word, &does).written(true)));
        let dl = theme::paint();
        let up = on == Some(n);
        let ink = if up { t::LINK } else { at.ease(t::LABEL, t::ACCENT_HOVER, t::LINK) };
        text(ui, &dl, at.min[0], at.min[1] + 1.0, size::button(), name + 1.0, ink, word);
        tab.draw_note(ui, &dl, at.min[0] + name, at.min[1] + 1.0, size::button());
        let bar = if up { t::ACCENT } else { at.ease(t::LINE, t::ACCENT_HOVER, t::ACCENT) };
        fill(&dl, [at.min[0], at.max[1] - BAR], at.max, bar);
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(tab_step(ui, id, at.focused, n, all.len(), |_| true)).or(hit);
        super::tips::keep_clear(at.min, at.max);
    }
    hit
}

/// The bar along the tab of a pane put away.
const BAR: f32 = 4.0;

/// The panes put away at the window's left, down its edge, `room` tall:
/// each beside a bar, its name reading downwards. They are never out of
/// sight: with too little room the names are cut.
pub(crate) fn side_tabs(ui: &Ui, id: &str, all: &[(&str, PaneTab<'_>)], on: Option<usize>, [wide, room]: [f32; 2]) -> Option<usize> {
    const GAP: f32 = 12.0;
    let [x, mut y] = ui.cursor_screen_pos();
    let most = ((room + GAP) / all.len().max(1) as f32 - GAP).max(0.0);
    let mut hit = None;
    for (n, (key, tab)) in all.iter().enumerate() {
        let below = if tab.counts() { COUNT_GAP + COUNT } else { 0.0 };
        let word = crate::ui::kit::words::fit(ui, tab.words, (most - below).max(0.0));
        let took = ui.calc_text_size(&word);
        let tall = (took[0] + below).ceil().max(1.0);
        ui.set_cursor_screen_pos([x, y]);
        tab_focus(ui, id, n);
        let does = tab.does("Slides the pane out, and puts it away again");
        let at = tight(ui, || touch(ui, &label(tab.words, &format!("{id}-{key}")), [wide, tall], &Tip::new(tab.words, &does).written(true)));
        cut_to(tab.words, &word);
        super::touch::down();
        let dl = theme::paint();
        let up = on == Some(n);
        let bar = if up { t::ACCENT } else { at.ease(t::LINE, t::ACCENT_HOVER, t::ACCENT) };
        fill(&dl, at.min, [at.min[0] + BAR, at.max[1]], bar);
        let ink = if up { t::LINK } else { at.ease(t::LABEL, t::ACCENT_HOVER, t::LINK) };
        let middle = (at.min[0] + BAR + at.max[0]) * 0.5;
        dl.add_text_down([middle, at.min[1] + took[0] * 0.5], took, theme::ink(ink), &word);
        if let Some(note) = tab.note.filter(|_| tab.counts()) {
            count(ui, &dl, [(middle - count_width(ui, note) * 0.5).round(), at.max[1] - COUNT], note);
        }
        at.ring(ui, &dl, false);
        hit = at.clicked.then_some(n).or(tab_step(ui, id, at.focused, n, all.len(), |_| true)).or(hit);
        y += tall + GAP;
    }
    end_at(ui, [x, (y - GAP).max(0.0)]);
    hit
}

/// A segmented switch over what it shows, such as a preview's Drive,
/// Look and Damage.
pub(crate) fn strip_tabs(ui: &Ui, id: &str, words: &[(&str, &str)], on: usize) -> Option<usize> {
    switch(ui, id, words, on)
}

/// The width of the preview switch.
pub(crate) fn strip_width(ui: &Ui, words: &[(&str, &str)]) -> f32 {
    switch_width(ui, words)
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
        let _off = crate::ui::kit::touch::disabled::off(ui, *why);
        ui.set_cursor_screen_pos([x + n as f32 * each, y]);
        tab_focus(ui, id, n);
        let at = tight(ui, || touch(ui, &label(word, &format!("{id}-{n}")), [each, size::BLOCK], &Tip::new(word, "Narrows the list to these").written(true)));
        let shown = crate::ui::kit::words::fit(ui, word, each - 4.0);
        cut_to(word, &shown);
        fill(&dl, at.min, at.max, if n == on { t::LINE } else { at.ease(theme::FLAT_BUTTON, t::SECTION_HOVER, t::BUTTON_PRESS) });
        if n == on {
            let under = if gold == Some(n) { t::GOLD } else { t::ACCENT };
            fill(&dl, [at.min[0], at.max[1] - 2.0], at.max, under);
        }
        let w = ui.calc_text_size(&shown)[0];
        text(ui, &dl, (at.min[0] + (each - w) * 0.5).round(), y, size::BLOCK, each - 4.0, t::TEXT, &shown);
        at.ring(ui, &dl, false);
        let step = tab_step(ui, id, at.focused, n, words.len(), |to| words[to].1.is_none());
        hit = at.clicked.then_some(n).or(step).or(hit);
    }
    super::touch::line(&dl, [x, y], [x + width, y + size::BLOCK], t::LINE);
    end_at(ui, [x, y + size::BLOCK]);
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(on: bool) -> DocTab<'static> {
        DocTab {
            id: "a",
            words: "Settings",
            icon: Some(Icon::Settings),
            ring: None,
            on,
            focused: true,
            dirty: false,
            pinned: Some(true),
            closes: true,
            moves: true,
            tip: "",
        }
    }

    #[test]
    fn a_pane_with_no_room_for_its_tab_is_listed_and_the_one_shown_never_is() {
        let wide = [80.0, 70.0, 60.0, 50.0];
        assert_eq!(pane_room(&wide, 0, 260.0), (vec![0, 1, 2, 3], vec![]));
        assert_eq!(pane_room(&wide, 0, 259.0), (vec![0, 1, 2], vec![3]));
        assert_eq!(pane_room(&wide, 3, 259.0), (vec![0, 1, 3], vec![2]));
        assert_eq!(pane_room(&wide, 2, 100.0), (vec![2], vec![0, 1, 3]));
    }

    #[test]
    fn a_tab_that_is_not_in_front_has_no_pin_to_press_by_mistake() {
        assert_eq!(tab(false).tools_shown(true, 160.0), (false, true));
        assert_eq!(tab(false).tools_shown(false, 160.0), (false, false));
        assert_eq!(tab(true).tools_shown(false, 160.0), (true, true));
        assert_eq!(tab(true).tools_shown(false, size::TAB_LEAST), (true, true), "the least tab still has both");
        assert_eq!(tab(true).tools_shown(true, 80.0), (false, false), "a squeezed tab is all name");
    }
}
