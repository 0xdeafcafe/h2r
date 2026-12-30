//! Values: a combo, a text box, a search box, a number, a vector, a
//! colour, a slider and a reference to a tag. Each is [`size::FIELD`] tall
//! and fills the width it is given.

pub(crate) mod launcher;
pub(crate) mod state;

use std::cell::Cell;

use dear_imgui_rs::{InputTextCallback, InputTextCallbackHandler, InputTextMultilineFlags, Key, MouseButton, MouseCursor, StyleColor, StyleVar, TextCallbackData, Ui};

use super::button::Button;
use super::colour::{ColourField, Kept};
use super::drag::{self, Cargo, Carried};
use super::icon::{self, Icon};
use super::menu::{self, MenuRow};
use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, cut_to, end_at, fill, finish, label, left_out, line, mid, over, text, touch};
use crate::{theme::{self, Paint}, ui::kit::touch::Pose};

/// How a value stands against what the game shipped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Change {
    #[default]
    None,
    /// Changed in every level.
    Everywhere,
    /// Set for the open level alone.
    Level,
}

impl Change {
    /// The colour that marks it, if it is marked.
    pub(crate) fn colour(self) -> Option<[f32; 4]> {
        match self {
            Change::None => None,
            Change::Everywhere => Some(t::LINK),
            Change::Level => Some(t::GOLD),
        }
    }

    pub(super) fn edge(self) -> [f32; 4] {
        self.colour().unwrap_or(t::FIELD_LINE)
    }
}

thread_local! {
    /// The value drawn last has no box, as nothing changes it here.
    static PLAIN: Cell<bool> = const { Cell::new(false) };
}

/// Whether a value nothing changes was drawn since the last call: its row
/// has no mark either ([`super::form::Property::show`]).
pub(super) fn plain() -> bool {
    PLAIN.take()
}

const BORDER: f32 = 1.0;
const VALUE_PAD: f32 = BORDER + space::FIELD;
#[inline(always)]
fn search_pad() -> f32 {
    BORDER + space::edge()
}
const TRAIL_ICON: f32 = 14.0;
const HOVER_EDGE: [f32; 4] = t::HOVER_EDGE;

/// Fields name their disabled colours, including the fill and border.
pub(super) fn field_off<'ui>(ui: &'ui Ui, why: Option<&str>) -> crate::ui::kit::touch::disabled::Off<'ui> {
    let _alpha = ui.push_style_var(StyleVar::DisabledAlpha(1.0));
    crate::ui::kit::touch::disabled::off(ui, why)
}

#[derive(Clone, Copy)]
struct Well {
    hover: bool,
    disabled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldBorder {
    Value(Change),
    Search,
    Invalid,
}

impl Well {
    fn at(ui: &Ui, a: [f32; 2], b: [f32; 2]) -> Self {
        Self { hover: over(ui, a, b), disabled: crate::ui::kit::touch::disabled::off_now().is_some() }
    }

    fn face(self) -> [f32; 4] {
        if self.disabled { t::WINDOW } else if self.hover { t::FIELD_HOVER } else { t::FIELD }
    }

    fn edge(self, border: FieldBorder, focused: bool) -> [f32; 4] {
        if self.disabled {
            return t::LINE;
        }
        match border {
            FieldBorder::Invalid => t::ERROR,
            _ if focused => t::LINK,
            FieldBorder::Search => t::LINE,
            FieldBorder::Value(Change::None) if self.hover => HOVER_EDGE,
            FieldBorder::Value(change) => change.edge(),
        }
    }

    fn input_ink(self) -> [f32; 4] {
        if self.disabled { t::DISABLED } else { t::TEXT }
    }

    fn finish(self, ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], border: FieldBorder, focused: bool) {
        let focused = focused && !self.disabled;
        {
            let _paint = crate::paint_probe::role("field");
            line(dl, a, b, self.edge(border, focused));
        }
        crate::paint_probe::structure("field", "", [a[0], a[1], b[0], b[1]], &[]);
        if focused && border != FieldBorder::Search {
            line(dl, a.map(|v| v - BORDER), b.map(|v| v + BORDER), t::LINK);
        }
        finish(ui, dl, a, b, false, false);
    }
}

/// A range's fill, over the share of it `span` names, reaches the border and
/// has no tick at its end.
fn range_fill(dl: &Paint, a: [f32; 2], b: [f32; 2], span: [f32; 2]) {
    let left = a[0] + BORDER;
    let width = (b[0] - a[0] - 2.0 * BORDER).max(0.0);
    let [from, to] = span.map(|share| left + width * share.clamp(0.0, 1.0));
    if to > from {
        fill(dl, [from, a[1] + BORDER], [to, b[1] - BORDER], t::VALUE);
    }
}

/// A 14 point icon and its four point gap to the adjacent item.
#[inline(always)]
pub(super) fn action_pitch() -> f32 {
    TRAIL_ICON + space::icon()
}
/// Room beyond the last action box when the glyph has the field's padding.
#[inline(always)]
pub(super) fn action_end() -> f32 {
    VALUE_PAD - space::icon() * 0.5
}

/// Actual hit rectangles for keyboard focus rings. Hidden actions have no box.
#[derive(Clone, Copy, Default)]
pub(crate) struct ActionBounds {
    pub open: Option<super::layout::Area>,
    pub pick: Option<super::layout::Area>,
    pub clear: Option<super::layout::Area>,
    pub link: Option<super::layout::Area>,
    pub play: Option<super::layout::Area>,
    pub well: Option<super::layout::Area>,
}

impl ActionBounds {
    pub(super) fn area(hit: &Touch) -> super::layout::Area {
        super::layout::Area::new(hit.min, [hit.max[0] - hit.min[0], hit.max[1] - hit.min[1]])
    }
}

/// An action inside a field, measured by its glyph and the gap around it.
pub(super) fn field_action(ui: &Ui, id: &str, icon: Icon, tip: Tip<'_>, height: f32, why: Option<&str>) -> Touch {
    let _off = field_off(ui, why);
    let at = touch(ui, &format!("##{id}"), [action_pitch(), height], &tip);
    let dl = theme::paint();
    let disabled = crate::ui::kit::touch::disabled::off_now().is_some();
    if !disabled && (at.hovered || at.held) {
        fill(&dl, [at.min[0], at.min[1] + BORDER], [at.max[0], at.max[1] - BORDER], if at.held { t::ACCENT_PRESS } else { t::FIELD_HOVER });
    }
    let p = [mid(at.min[0], action_pitch(), TRAIL_ICON), mid(at.min[1], height, TRAIL_ICON)];
    icon::on_face(ui, icon, p, TRAIL_ICON, if disabled { 0.35 } else { 1.0 }, at.held);
    if at.focused && !disabled {
        line(&dl, at.min, at.max, t::LINK);
    }
    at
}

/// The three values a checkbox can show.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tick {
    Off,
    On,
    Mixed,
}

const TICK_EDGE: [f32; 4] = t::TICK_EDGE;
const MIXED_SIDE: f32 = 6.0;

fn tick_colours(state: Tick, hovered: bool, disabled: bool) -> ([f32; 4], [f32; 4]) {
    let face = if disabled { t::WINDOW } else if state == Tick::On { t::TICK_FILL } else { t::FIELD };
    let edge = if disabled { t::BUTTON_LINE } else if hovered { t::LINK } else if state == Tick::On { t::TICK_LINE } else { TICK_EDGE };
    (face, edge)
}

/// The tick alone, in a square of [`size::CHECK`] at `a`: in a box, and beside
/// a menu's row that is on.
pub(super) fn tick_mark(dl: &Paint, a: [f32; 2], ink: [f32; 4]) {
    let at = |x: f32, y: f32| [a[0] + BORDER + x, a[1] + BORDER + y];
    let points = vec![at(2.5, 6.0), at(5.0, 8.5), at(9.5, 3.5)];
    dl.add_polyline(points, theme::ink(ink)).thickness(1.8).build();
}

/// Paint a 14 point tick box. Its caller owns the row hit area and focus.
pub(crate) fn tick_face(dl: &Paint, a: [f32; 2], state: Tick, hovered: bool, disabled: bool) {
    let b = a.map(|v| v + size::CHECK);
    let (face, edge) = tick_colours(state, hovered, disabled);
    fill(dl, a, b, face);
    line(dl, a, b, edge);
    let ink = if disabled { t::DISABLED } else { t::TEXT };
    match state {
        Tick::Off => {}
        Tick::On => tick_mark(dl, a, if disabled { ink } else { t::ON_SELECTED }),
        Tick::Mixed => {
            let at = a.map(|v| mid(v, size::CHECK, MIXED_SIDE));
            fill(dl, at, at.map(|v| v + MIXED_SIDE), ink);
        }
    }
}

/// Dear ImGui's own frame and focus ring drawn clear: the box under it is the
/// kit's, whose border says that it has the keyboard.
pub(super) fn bare<T>(draw: impl FnOnce() -> T) -> T {
    let _boxed = crate::ui::kit::field::state::boxed();
    const FRAME: [StyleColor; 5] = [StyleColor::FrameBg, StyleColor::FrameBgHovered, StyleColor::FrameBgActive, StyleColor::Border, StyleColor::NavCursor];
    for c in FRAME {
        theme::push_colour(c, theme::FLAT_BUTTON);
    }
    let out = draw();
    theme::pop_colours(FRAME.len() as i32);
    out
}

/// The kit's box round a part of Dear ImGui's that the page drives itself:
/// a number it checks before it is stored, text it stores on Return.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Boxed<'a> {
    pub tip: Tip<'a>,
    pub width: f32,
    pub icon: Option<Icon>,
    /// How far its value is between its known ends, 0 to 1.
    pub along: Option<f32>,
    /// The colour of the axis it holds, at its left.
    pub axis: Option<[f32; 4]>,
    pub change: Change,
}

impl Boxed<'_> {
    /// `draw` draws the part, in the width it is given. The part stays the
    /// last item.
    pub(crate) fn show<T>(&self, ui: &Ui, draw: impl FnOnce(f32) -> T) -> T {
        super::bar::stand(ui, size::field(), || self.draw(ui, draw))
    }

    /// The box round words that nothing here changes.
    pub(crate) fn says(&self, ui: &Ui, id: &str, words: &str) {
        self.show(ui, |room| Shown { lead: VALUE_PAD, ..Shown::new(id, self.tip, words, room) }.show(ui));
    }

    fn draw<T>(&self, ui: &Ui, draw: impl FnOnce(f32) -> T) -> T {
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::field()];
        let dl = theme::paint();
        let well = Well::at(ui, [x, y], max);
        fill(&dl, [x, y], max, well.face());
        if let Some(along) = self.along.filter(|_| !well.disabled) {
            range_fill(&dl, [x, y], max, [0.0, along]);
        }
        let mut lead = 0.0;
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x + VALUE_PAD, mid(y, size::field(), TRAIL_ICON)], TRAIL_ICON, if well.disabled { 0.35 } else { 1.0 });
            lead = TRAIL_ICON + space::icon();
        }
        if lead > 0.0 {
            ui.set_cursor_screen_pos([x + lead, y]);
        }
        let out = bare(|| draw((self.width - lead).max(1.0)));
        tips::offer(ui, &self.tip, [x, y], max);
        let focused = item_focused(ui);
        well.finish(ui, &dl, [x, y], max, FieldBorder::Value(self.change), focused);
        if let Some(ink) = self.axis.filter(|_| !well.disabled && !focused) {
            fill(&dl, [x, y], [x + theme::AXIS_EDGE, max[1]], ink);
        }
        out
    }
}

/// The text of a [`Boxed`], `width` wide. Whether Return stored it: the
/// page reads the item for every other way out.
pub(crate) fn typed(ui: &Ui, id: &str, value: &mut String, hint: &str, width: f32) -> bool {
    typed_at_end(ui, id, value, hint, width, &mut false)
}

/// The boxed text field, with a pending request to move the caret to the end.
pub(super) fn typed_at_end(ui: &Ui, id: &str, value: &mut String, hint: &str, width: f32, end: &mut bool) -> bool {
    let disabled = crate::ui::kit::touch::disabled::off_now().is_some();
    let _text = ui.push_style_color(StyleColor::Text, theme::look_colour(if disabled { t::DISABLED } else { t::TEXT }));
    let _hint = ui.push_style_color(StyleColor::TextDisabled, theme::look_colour(if disabled { t::DISABLED } else { t::DIM }));
    let _pad = ui.push_style_var(StyleVar::FramePadding([VALUE_PAD, frame_pad(ui, size::field())]));
    ui.set_next_item_width(width);
    ui.input_text(id, value).auto_select_all(!*end).hint(hint).enter_returns_true(true)
        .callback(CaretEnd(end)).callback_flags(InputTextCallback::ALWAYS).build()
}

fn frame_pad(ui: &Ui, height: f32) -> f32 {
    ((height - ui.text_line_height()) * 0.5).max(0.0)
}

/// Whether the item just drawn has the keyboard: typed in, or ringed.
pub(super) fn item_focused(ui: &Ui) -> bool {
    match crate::ui::kit::touch::posed() {
        Some(p) => p == Pose::Focused,
        None => ui.is_item_active() || crate::ui::kit::focus::keyboard_focus(ui),
    }
}

/// A value picked from a list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Combo<'a> {
    id: &'a str,
    label: Option<&'a str>,
    tip: Tip<'a>,
    shown: &'a str,
    icon: Option<Icon>,
    mark: Option<super::weapon_mark::Mark>,
    width: f32,
    bar: bool,
    cell: bool,
    change: Change,
    open: bool,
    ink: [f32; 4],
    off: Option<&'a str>,
    along: Option<f32>,
    quiet: bool,
}

/// An editable choice with the caller's own popup contents and a full ID.
pub fn combo<'ui>(ui: &'ui Ui, id: &str, preview: &str, width: f32) -> Option<crate::ui::kit::popup_anchor::AnchoredPopup<'ui>> {
    let label = theme::hidden(id);
    let name = id.trim_start_matches('#').split("##").next().filter(|name| !name.is_empty()).unwrap_or("Choice");
    Combo::from_label(&label, Tip::new(name, "Opens the available choices"), preview, width.max(size::COMBO_MIN)).begin_list(ui, false)
}

/// A choice without a box: the room at its sides, its icon and its arrow.
const QUIET_PAD: f32 = 6.0;
const QUIET_ICON: f32 = 14.0;
const QUIET_ARROW: f32 = 12.0;

/// A list longer than this has a search at its top.
const LONG: usize = 12;
/// What a long list shows of itself before it scrolls.
const SHOWN: usize = 16;

thread_local! {
    /// What is typed in the open list's search.
    static TYPED: Cell<Option<String>> = const { Cell::new(None) };
    /// The row of the open list the arrows are on.
    static CURSOR: Cell<usize> = const { Cell::new(0) };
}

impl<'a> Combo<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, shown: &'a str, width: f32) -> Self {
        Self { id, label: None, tip, shown, width, bar: false, cell: false, icon: None, mark: None, change: Change::None, open: false, ink: t::TEXT, off: None, along: None, quiet: false }
    }

    /// Keep a full Dear ImGui label, including its original ID separators.
    pub(crate) fn from_label(label: &'a str, tip: Tip<'a>, shown: &'a str, width: f32) -> Self {
        Self { label: Some(label), ..Self::new(label, tip, shown, width) }
    }

    /// It is a cell of a table's row ([`super::row::choice_row`]): as tall as
    /// the row, with no box until the pointer is on it.
    pub(crate) fn cell(mut self) -> Self {
        self.cell = true;
        self
    }

    /// It stands among the tools of a bar, in the middle of their height.
    pub(crate) fn bar(mut self) -> Self {
        self.bar = true;
        self
    }

    /// It has no box, and is as wide as its words ([`Self::natural`]): one of
    /// the few choices in the row under what is typed.
    pub(crate) fn quiet(mut self, ui: &Ui) -> Self {
        self.quiet = true;
        self.width = self.width.min(self.natural(ui)).max(1.0);
        self
    }

    /// How wide it is with all of its words, drawn [`Self::quiet`].
    pub(crate) fn natural(&self, ui: &Ui) -> f32 {
        2.0 * QUIET_PAD + self.lead() + ui.calc_text_size(self.shown)[0].ceil() + space::ICON + QUIET_ARROW
    }

    /// The room of its icon, drawn [`Self::quiet`].
    fn lead(&self) -> f32 {
        if self.icon.is_some() { QUIET_ICON + space::ICON } else { 0.0 }
    }

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    /// The picture of the weapon it names, in the place of its icon.
    pub(crate) fn mark(mut self, mark: Option<super::weapon_mark::Mark>) -> Self {
        self.mark = mark;
        self
    }

    pub(crate) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    /// Open its list this frame: a key of the page's own asked for it.
    pub(crate) fn open(mut self, now: bool) -> Self {
        self.open = now;
        self
    }

    /// The colour of a value that is not one of the choices.
    pub(crate) fn ink(mut self, ink: [f32; 4]) -> Self {
        self.ink = ink;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// How far what it names is, from 0 to 1, as a number's box fills.
    pub(crate) fn along(mut self, share: Option<f32>) -> Self {
        self.along = share;
        self
    }

    /// Whether all of its value shows.
    pub(crate) fn fits(&self, ui: &Ui) -> bool {
        ui.calc_text_size(self.shown)[0] <= self.room(super::dialog::field_height(size::field()))
    }

    /// The room its value has in a box `h` high.
    fn room(&self, h: f32) -> f32 {
        let icon = if self.mark.is_some() { super::weapon_mark::slot(self.width)[0] } else { size::ICON };
        let lead = VALUE_PAD + if self.icon.is_some() { icon + space::icon() } else { 0.0 };
        self.width - lead - h - space::icon()
    }

    pub(super) fn item_label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }

    fn face(&self, ui: &Ui) -> Touch {
        self.face_with(ui, "")
    }

    /// A secondary fact yields to the current choice when space runs out.
    pub(super) fn face_with(&self, ui: &Ui, fact: &str) -> Touch {
        if self.quiet {
            return self.quiet_face(ui);
        }
        let _off = field_off(ui, self.off);
        let h = if self.cell { size::row() } else { super::dialog::field_height(size::field()) };
        super::dialog::first_field(ui, !self.cell && !self.bar && super::touch::disabled::off_now().is_none());
        let default_label = label(self.shown, self.id);
        // A value too long for it is all in its tip.
        let fits = crate::ui::kit::words::fit(ui, self.shown, self.room(h).max(0.0));
        let mut note = String::new();
        let tip = if fits == self.shown { self.tip } else { self.tip.telling(self.shown, &mut note) };
        let part = || {
            let on = touch(ui, self.label.unwrap_or(&default_label), [self.width, h], &tip);
            if on.id != 0 {
                cut_to(self.shown, &fits);
            }
            on
        };
        let on = if self.bar { super::bar::centred(ui, h, part) } else { super::bar::stand(ui, h, part) };
        let dl = theme::paint();
        let well = Well { hover: on.hovered, disabled: crate::ui::kit::touch::disabled::off_now().is_some() };
        let open = ui.is_popup_open(&format!("##{}-list", self.id));
        if self.cell {
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        } else {
            fill(&dl, on.min, on.max, well.face());
        }
        if let Some(along) = self.along {
            range_fill(&dl, on.min, on.max, [0.0, along]);
        }
        let mut x = on.min[0] + VALUE_PAD;
        let alpha = if well.disabled { 0.35 } else { 1.0 };
        if let (Some(icon), Some(mark)) = (self.icon, self.mark) {
            let slot = super::weapon_mark::slot(self.width);
            super::weapon_mark::draw(ui, mark, icon, [x, mid(on.min[1], h, slot[1])], slot, alpha, false);
            x += slot[0] + space::icon();
        } else if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x, mid(on.min[1], h, size::ICON)], size::ICON, alpha);
            x += size::ICON + space::icon();
        }
        // The arrow has a square of its own at the right.
        let square = on.max[0] - h;
        let ink = if well.disabled { t::DISABLED } else { self.ink };
        let mut right = square - space::icon();
        if !fact.is_empty() {
            let width = ui.calc_text_size(fact)[0];
            if x + ui.calc_text_size(self.shown)[0] + space::edge() + width <= right {
                text(ui, &dl, right - width, on.min[1], h, width + 1.0, t::DIM, fact);
                right -= width + space::edge();
            }
        }
        text(ui, &dl, x, on.min[1], h, right - x, ink, self.shown);
        if self.width >= h {
            if self.width > 2.0 * h && (!self.cell || on.hovered || open) {
                fill(&dl, [square, on.min[1] + BORDER], [square + BORDER, on.max[1] - BORDER], t::LINE);
            }
            icon::draw_at(ui, Icon::Down, [mid(square, h + BORDER, TRAIL_ICON), mid(on.min[1], h, TRAIL_ICON)], TRAIL_ICON, alpha);
        }
        if self.cell {
            on.ring(ui, &dl, false);
        } else {
            let border = if self.ink == t::ERROR { FieldBorder::Invalid } else { FieldBorder::Value(self.change) };
            well.finish(ui, &dl, on.min, on.max, border, on.focused || on.held || open);
        }
        on
    }

    fn quiet_face(&self, ui: &Ui) -> Touch {
        let _off = field_off(ui, self.off);
        let h = size::QUIET_CHOICE;
        let default_label = label(self.shown, self.id);
        let room = self.width - 2.0 * QUIET_PAD - self.lead() - space::ICON - QUIET_ARROW;
        let fits = crate::ui::kit::words::fit(ui, self.shown, room.max(0.0));
        let mut note = String::new();
        let tip = if fits == self.shown { self.tip } else { self.tip.telling(self.shown, &mut note) };
        let on = touch(ui, self.label.unwrap_or(&default_label), [self.width, h], &tip);
        if on.id != 0 {
            cut_to(self.shown, &fits);
        }
        let dl = theme::paint();
        let open = ui.is_popup_open(&format!("##{}-list", self.id));
        if (on.hovered || open) && self.off.is_none() {
            fill(&dl, on.min, on.max, t::FIELD_HOVER);
        }
        let mut x = on.min[0] + QUIET_PAD;
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x, mid(on.min[1], h, QUIET_ICON)], QUIET_ICON, 1.0);
            x += self.lead();
        }
        text(ui, &dl, x, on.min[1], h, room, self.ink, self.shown);
        let arrow = on.max[0] - QUIET_PAD - QUIET_ARROW;
        icon::draw_at(ui, Icon::Down, [arrow, mid(on.min[1], h, QUIET_ARROW)], QUIET_ARROW, 0.75);
        on.ring(ui, &dl, false);
        on
    }

    /// Its list drawn by the caller, as [`MenuRow`]s: groups, rules and
    /// menus of their own.
    pub(crate) fn list(&self, ui: &Ui, rows: impl FnOnce()) {
        if let Some(_list) = self.begin_list(ui, false) {
            rows();
        }
    }

    /// [`Self::list`] under a field that is already drawn as `at`.
    fn list_at(&self, ui: &Ui, at: Touch, rows: impl FnOnce()) {
        if self.open {
            super::keys::take();
        }
        if let Some(_list) = self.begin_list_at(ui, at, false) {
            rows();
        }
    }

    /// A menu audited at its opener, before the popup draws any rows.
    pub(super) fn list_as_menu(&self, ui: &Ui, rows: impl FnOnce()) {
        if let Some(_list) = self.begin_list(ui, true) {
            rows();
        }
    }

    fn begin_list<'ui>(&self, ui: &'ui Ui, audit_menu: bool) -> Option<crate::ui::kit::popup_anchor::AnchoredPopup<'ui>> {
        let at = self.face(ui);
        if audit_menu && at.id != 0 {
            let default_label = label(self.shown, self.id);
            super::audit::record_menu_of_told(self.label.unwrap_or(&default_label),
                &format!("{} {}", self.shown, super::audit::CHEVRON));
        }
        self.begin_list_at(ui, at, audit_menu)
    }

    fn begin_list_at<'ui>(&self, ui: &'ui Ui, at: Touch, audit_menu: bool) -> Option<crate::ui::kit::popup_anchor::AnchoredPopup<'ui>> {
        let list = format!("##{}-list", self.id);
        let asked = at.pressed || self.open || (at.clicked && at.focused) || at.key(ui, Key::DownArrow);
        if self.off.is_none() && asked && !ui.is_popup_open(&list) {
            menu::open_below(ui, &list, at.pressed);
        }
        if !audit_menu {
            menu::is_list(ui, &list);
        }
        menu::popup(ui, &list)
    }

    /// Pick one of `options`. The list opens under the field, at least as
    /// wide, with the choice in effect marked and in sight. A press dragged
    /// into it picks where it is let go, the arrows step the choice, and
    /// letters jump to a name, with the list open too. A long list has a
    /// search. `on` past the end is no choice in effect.
    pub(crate) fn choose(&self, ui: &Ui, options: &[&str], on: usize) -> Option<usize> {
        self.choose_impl(ui, options, on, None::<fn(f32)>)
    }

    /// The same choices, with a related control under the list.
    pub(crate) fn choose_with_footer(&self, ui: &Ui, options: &[&str], on: usize, footer: impl FnOnce(f32)) -> Option<usize> {
        self.choose_impl(ui, options, on, Some(footer))
    }

    fn choose_impl(&self, ui: &Ui, options: &[&str], on: usize, footer: Option<impl FnOnce(f32)>) -> Option<usize> {
        self.choose_at(ui, self.face(ui), options, on, footer)
    }

    fn choose_at(&self, ui: &Ui, at: Touch, options: &[&str], on: usize, footer: Option<impl FnOnce(f32)>) -> Option<usize> {
        let list = format!("##{}-list", self.id);
        let long = options.len() > LONG;
        if self.off.is_none() && (at.pressed || self.open || (at.clicked && at.focused)) {
            if self.open && !at.pressed {
                super::keys::take();
            }
            if long {
                TYPED.set(None);
            }
            menu::open_below(ui, &list, at.pressed && !long);
        }
        let step = i32::from(at.key(ui, Key::DownArrow)) - i32::from(at.key(ui, Key::UpArrow));
        let stepped = on.saturating_add_signed(step as isize).min(options.len().saturating_sub(1));
        let mut picked = (step != 0 && stepped != on && stepped < options.len()).then_some(stepped);
        if at.focused && crate::ui::kit::touch::posed().is_none() && !ui.is_popup_open(&list) {
            picked = picked.or_else(|| super::keys::jump(ui, options.iter().copied(), Some(on)));
        }
        menu::is_list(ui, &list);
        if long {
            return self.found(ui, &list, options, on, footer).or(picked).filter(|_| self.off.is_none());
        }
        if footer.is_some() && ui.is_popup_open(&list) {
            crate::ui::kit::popup_anchor::next_popup_size([self.width.max(180.0), 0.0], ui.io().display_size());
        }
        if let Some(_list) = menu::popup(ui, &list) {
            for (n, words) in options.iter().enumerate() {
                if MenuRow::new(&format!("{}-{n}", self.id), words).radio(n == on).show(ui) {
                    picked = Some(n);
                }
            }
            if let Some(footer) = footer {
                footer(ui.content_region_avail()[0]);
            }
        }
        picked.filter(|_| self.off.is_none())
    }

    /// The open list of many choices, those with the words typed. The arrows
    /// go through them while the words are typed, and Return picks the one
    /// they are on.
    fn found(&self, ui: &Ui, list: &str, options: &[&str], on: usize, footer: Option<impl FnOnce(f32)>) -> Option<usize> {
        // From border to border, as wide as the field at least.
        let w = self.width.max(160.0) - 2.0 * BORDER;
        if !ui.is_popup_open(list) {
            super::popup_anchor::forget(ui, list);
            return None;
        }
        let mut typed = TYPED.take().unwrap_or_default();
        let before = typed.clone();
        let tip = Tip::new("Find a choice", "Shows only the choices with these words");
        let _list = search_popup(ui, list, self.id, tip, &mut typed, w)?;
        let opening = ui.is_window_appearing();
        let enter = !opening && (footer.is_none() || ui.is_item_active())
            && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let hits: Vec<usize> =
            (0..options.len()).filter(|n| typed.trim().is_empty() || super::find::fits(options[*n], typed.trim()).is_some()).collect();
        super::keys::own(false, true);
        let mut at_hit = if opening {
            hits.iter().position(|n| *n == on).unwrap_or(0)
        } else if typed != before {
            0
        } else {
            CURSOR.get().min(hits.len().saturating_sub(1))
        };
        let step = if opening || hits.is_empty() { None } else { crate::ui::interact::result_step(ui, Some(at_hit), hits.len(), SHOWN) };
        at_hit = step.unwrap_or(at_hit);
        CURSOR.set(at_hit);
        let mut picked = None;
        let h = hits.len().clamp(1, SHOWN) as f32 * size::PICK_ROW;
        menu::scroll_rows(ui, &format!("##{}-found", self.id), [w, h], footer.is_none(), || {
            if hits.is_empty() {
                note(ui, "None by that name");
            }
            // The pointer moves the lit row too, so one row is lit.
            let steered = ui.is_window_hovered() && ui.io().mouse_delta() != [0.0; 2];
            for (at, n) in hits.iter().enumerate() {
                let row = MenuRow::new(&format!("{}-{n}", self.id), options[*n]).radio(*n == on).pointed(at == at_hit && !steered).show(ui);
                if steered && ui.is_item_hovered() {
                    CURSOR.set(at);
                }
                if (opening && *n == on) || (step.is_some() && at == at_hit) {
                    ui.set_scroll_here_y(0.5);
                }
                if row || (enter && at == at_hit) {
                    picked = Some(*n);
                }
            }
        });
        if let Some(footer) = footer {
            footer(w);
        }
        if picked.is_some() {
            ui.close_current_popup();
        }
        TYPED.set(Some(typed));
        picked
    }
}

/// The same anchored, focused search above ordinary choices and virtual rows.
pub(super) fn search_popup<'ui>(
    ui: &'ui Ui, list: &str, id: &str, tip: Tip<'_>, typed: &mut String, width: f32,
) -> Option<super::popup_anchor::AnchoredPopup<'ui>> {
    let popup = menu::popup(ui, list)?;
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    // It stands clear of the border by the same on every side, and the rows
    // under it go from border to border.
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::ICON, y]);
    search(ui, &format!("{id}-find"), tip, tip.name, typed, width - 2.0 * space::ICON);
    // The room under it is an item: a list with no rows ends there.
    let foot = ui.item_rect_max()[1];
    ui.set_cursor_screen_pos([x, foot]);
    ui.dummy([width, space::ICON]);
    ui.set_cursor_screen_pos([x, foot + space::ICON]);
    Some(popup)
}

/// A line of text.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextField<'a> {
    id: &'a str,
    tip: Tip<'a>,
    hint: &'a str,
    width: f32,
    secret: bool,
    enter: bool,
    select_all: bool,
    change: Change,
    off: Option<&'a str>,
}

impl<'a> TextField<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, hint: &'a str, width: f32) -> Self {
        Self { id, tip, hint, width, secret: false, enter: false, select_all: false, change: Change::None, off: None }
    }

    /// What is typed shows as dots.
    pub(crate) fn secret(mut self) -> Self {
        self.secret = true;
        self
    }

    /// Select the old name when the field takes the keyboard.
    pub(crate) fn select_all(mut self) -> Self {
        self.select_all = true;
        self
    }

    pub(crate) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// Report Return instead of reporting each edit.
    pub(crate) fn on_return(mut self) -> Self {
        self.enter = true;
        self
    }

    pub(super) fn width(&self) -> f32 {
        self.width
    }

    pub(super) fn id(&self) -> &str {
        self.id
    }

    pub(super) fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Whether the text changed, or Return was pressed with `on_return`.
    pub(crate) fn show(&self, ui: &Ui, value: &mut String) -> bool {
        self.show_at_end(ui, value, &mut false)
    }

    /// The same with the names in use behind an arrow at its right: one is
    /// picked, and any other is typed. A name that is not in use yet is as
    /// good as one that is, so what is typed is never held to the list.
    pub(crate) fn show_with_names(&self, ui: &Ui, value: &mut String, names: &[String]) -> bool {
        let arrow = size::field();
        let mut changed = false;
        ui.group(|| {
            let field = Self { width: (self.width - arrow - super::bar::NEXT).max(1.0), ..*self };
            changed = field.show(ui, value);
            ui.same_line_with_spacing(0.0, super::bar::NEXT);
            let id = format!("{}-names", self.id);
            let tip = Tip::new("Names in use", "Picks one of the names that are there already");
            let off = self.off.or(names.is_empty().then_some("No names are in use yet"));
            let words: Vec<&str> = names.iter().map(String::as_str).collect();
            let on = names.iter().position(|name| name == value).unwrap_or(names.len());
            if let Some(n) = Combo::new(&id, tip, "", arrow).off(off).choose(ui, &words, on) {
                names[n].clone_into(value);
                changed = true;
            }
        });
        changed
    }

    /// Move the caret to the end once when the caller requests it.
    pub(crate) fn show_at_end(&self, ui: &Ui, value: &mut String, end: &mut bool) -> bool {
        self.with_callback(ui, value, CaretEnd(end), InputTextCallback::ALWAYS)
    }

    /// Keep completion, history and caret edits in the active input buffer.
    pub(crate) fn with_callback(&self, ui: &Ui, value: &mut String, handler: impl InputTextCallbackHandler, flags: InputTextCallback) -> bool {
        let height = super::dialog::field_height(size::field());
        super::bar::stand(ui, height, || self.draw(ui, height, value, handler, flags))
    }

    fn draw(&self, ui: &Ui, height: f32, value: &mut String, handler: impl InputTextCallbackHandler, flags: InputTextCallback) -> bool {
        super::dialog::first_field(ui, self.off.is_none());
        let _off = field_off(ui, self.off);
        if left_out(ui, [self.width, height]).is_some() {
            return false;
        }
        let a = ui.cursor_screen_pos();
        let b = [a[0] + self.width, a[1] + height];
        let dl = theme::paint();
        let well = Well::at(ui, a, b);
        fill(&dl, a, b, well.face());
        let _words = ui.push_style_color(StyleColor::Text, theme::look_colour(well.input_ink()));
        let _hint = ui.push_style_color(StyleColor::TextDisabled, theme::look_colour(if well.disabled { t::DISABLED } else { t::DIM }));
        let _pad = ui.push_style_var(StyleVar::FramePadding([VALUE_PAD, frame_pad(ui, height)]));
        ui.set_next_item_width(self.width.max(1.0));
        let changed = bare(|| ui.input_text(format!("##{}", self.id), value)
            .hint(self.hint).password(self.secret).enter_returns_true(self.enter).auto_select_all(self.select_all)
            .callback(handler).callback_flags(flags).build());
        if !self.secret {
            paint_idle_input(ui, &dl, a, b[0], height, VALUE_PAD, value, self.hint);
        }
        tips::offer(ui, &self.tip, a, b);
        well.finish(ui, &dl, a, b, FieldBorder::Value(self.change), item_focused(ui));
        changed
    }
}

/// ImGui paints the hint or value in its inset text area. During editing
/// the value can be horizontally scrolled, so only measure its resting face.
#[allow(clippy::too_many_arguments)]
fn paint_idle_input(ui: &Ui, dl: &Paint, a: [f32; 2], right: f32, height: f32, pad: f32, value: &str, hint: &str) {
    if !crate::paint_probe::active() || ui.is_item_active() || !ui.is_item_visible() {
        return;
    }
    let (words, style) = if value.is_empty() { (hint, StyleColor::TextDisabled) } else { (value, StyleColor::Text) };
    let _paint = crate::paint_probe::role("field");
    let [width, height_text] = ui.calc_text_size(words);
    let left = a[0] + pad;
    let top = a[1] + frame_pad(ui, height);
    let rgba = theme::u32_colour(theme::value_ink(ui.style_color(style)));
    crate::paint_probe::text_run(dl, [left, top, (left + width).min(right), top + height_text], words, rgba);
}

/// A number that is typed directly. Keep the whole label for its value ID.
pub(crate) fn input_f32(ui: &Ui, label: &str, tip: Tip<'_>, value: &mut f32, width: f32) -> bool {
    Boxed { tip, width, ..Default::default() }.show(ui, |w| {
        ui.set_next_item_width(w);
        ui.input_float(label, value)
    })
}

/// A whole number with the native step buttons and keyboard editing.
pub(crate) fn input_i32(ui: &Ui, label: &str, tip: Tip<'_>, value: &mut i32, width: f32) -> bool {
    Boxed { tip, width, ..Default::default() }.show(ui, |w| {
        ui.set_next_item_width(w);
        ui.input_int(label, value)
    })
}

/// Whether Return was pressed in the one-line field just drawn, which lets
/// go of the keys with it: a dialog's foot takes it as its own
/// (the dialog's main action).
pub(crate) fn returned(ui: &Ui) -> bool {
    ui.is_item_deactivated() && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter))
}

/// A box for more than one line of text. Whether the text changed.
pub(crate) fn area(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut String, size: [f32; 2]) -> bool {
    area_at(ui, id, tip, value, size, &mut 0)
}

/// Keep the example out of the editable value, the clipboard and Undo.
pub(crate) fn area_hint(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut String, room: [f32; 2], hint: &str) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let changed = area(ui, id, tip, value, room);
    if value.is_empty() && !ui.is_item_active() && ui.is_item_visible() {
        let width = room[0] - 2.0 * VALUE_PAD;
        let h = ui.text_line_height();
        let dl = theme::paint();
        for (i, line) in super::words::wrap_lines(ui, hint, width).iter().enumerate() {
            let top = VALUE_PAD + i as f32 * h;
            if top + h > room[1] { break }
            text(ui, &dl, x + VALUE_PAD, y + top, h, width, t::DIM, line);
        }
    }
    changed
}

/// [`area`] that keeps where its caret is, in bytes from the start, for a
/// page that puts something in there.
pub(crate) fn area_at(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut String, size: [f32; 2], caret: &mut usize) -> bool {
    area_input(ui, id, tip, value, size, InputTextMultilineFlags::empty(), caret)
}

/// A multiline field with editing options, such as a read-only copy or literal Tab.
pub(crate) fn area_flags(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut String, size: [f32; 2], flags: InputTextMultilineFlags) -> bool {
    area_input(ui, id, tip, value, size, flags, &mut 0)
}

fn area_input(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut String, size: [f32; 2], flags: InputTextMultilineFlags, caret: &mut usize) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let width = if size[0] < 0.0 { (ui.content_region_avail()[0] + size[0]).max(1.0) } else { size[0] };
    let max = [x + width, y + size[1]];
    let dl = theme::paint();
    let well = Well::at(ui, [x, y], max);
    fill(&dl, [x, y], max, well.face());
    let look = theme::Around::default()
        .colour(StyleColor::Text, well.input_ink())
        .pair(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [VALUE_PAD, VALUE_PAD]);
    let typed = bare(|| ui.input_text_multiline(format!("##{id}"), value, [width, size[1]]).flags(flags)
        .callback(InputTextCallback::ALWAYS, CaretAt(caret)).build());
    drop(look);
    tips::offer(ui, &tip, [x, y], max);
    well.finish(ui, &dl, [x, y], max, FieldBorder::Value(Change::None), item_focused(ui));
    typed
}

struct CaretAt<'a>(&'a mut usize);

/// Keep Dear ImGui's word selection on the second click. On the third,
/// select the full UTF-8 buffer, including lines outside the viewport.
pub(super) fn triple_click(data: &mut TextCallbackData<'_>) {
    // SAFETY: this callback runs on the UI thread in the active text item.
    if unsafe { (*dear_imgui_rs::sys::igGetIO_Nil()).MouseClickedCount[0] } == 3 {
        let end = data.str().len();
        data.set_selection_start(0);
        data.set_selection_end(end);
        data.set_cursor_pos(end);
    }
}

impl InputTextCallbackHandler for CaretAt<'_> {
    fn on_always(&mut self, mut data: TextCallbackData<'_>) {
        triple_click(&mut data);
        *self.0 = data.cursor_pos();
    }
}

/// Puts the caret at the end, unselected, the first frame a field is typed
/// in after the keyboard was sent to it: that selects all, so the next
/// letter would replace what is there.
pub(crate) struct CaretEnd<'a>(pub &'a mut bool);

impl InputTextCallbackHandler for CaretEnd<'_> {
    fn on_always(&mut self, mut data: TextCallbackData<'_>) {
        if std::mem::take(self.0) {
            let end = data.str().len();
            data.set_cursor_pos(end);
            data.set_selection_start(end);
            data.set_selection_end(end);
        }
        triple_click(&mut data);
    }
}

thread_local! {
    /// The next search box drawn takes the keyboard ([`seeking`]).
    static SEEK: Cell<bool> = const { Cell::new(false) };
    static PANE_SEARCH: Cell<bool> = const { Cell::new(false) };
}

/// Draw something whose first search box takes the keyboard. Whether it
/// had one.
pub(crate) fn seeking(draw: impl FnOnce()) -> bool {
    SEEK.set(true);
    draw();
    !SEEK.replace(false)
}

pub(super) fn in_pane_search<T>(draw: impl FnOnce() -> T) -> T {
    struct Restore(bool);
    impl Drop for Restore {
        fn drop(&mut self) {
            PANE_SEARCH.set(self.0);
        }
    }
    let _restore = Restore(PANE_SEARCH.replace(true));
    draw()
}

/// A search box: its glass at the right, a cross in its place once it
/// holds something. Escape clears it.
pub(crate) fn search(ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, value: &mut String, width: f32) -> bool {
    Search { id, tip, hint, width, count: "" }.show(ui, value, &mut false).0
}

/// Command search opens its editor in a pane. Use the same well and icon
/// as inline search, with a shortcut in place of the result count.
pub(super) fn search_button(ui: &Ui, id: &str, hint: &str, tip: &Tip<'_>, width: f32, open: bool) -> Touch {
    use super::keys::cap;
    const HEIGHT: f32 = 22.0;
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x, mid(y, size::SEARCH, HEIGHT)]);
    let on = touch(ui, &label(hint, id), [width, HEIGHT], tip);
    let dl = theme::paint();
    let well = Well::at(ui, on.min, on.max);
    let focused = open || on.focused;
    fill(&dl, on.min, on.max, well.face());
    let glass = on.max[0] - VALUE_PAD - TRAIL_ICON;
    icon::draw_on(ui, &dl, Icon::Search, [glass, mid(on.min[1], HEIGHT, TRAIL_ICON)], TRAIL_ICON, 1.0);
    let chord = tip.key.chord();
    let left = on.min[0] + search_pad();
    let mut end = glass - space::icon();
    let w = cap::width(ui, &chord);
    if w > 0.0 && end - left >= w + space::icon() + 64.0 {
        let top = mid(on.min[1], HEIGHT, cap::HEIGHT);
        cap::draw(ui, &dl, [[end - w, top], [end, top + cap::HEIGHT]], &chord);
        super::keys::wrote(&chord);
        end -= w + space::icon();
    }
    let ink = if well.disabled { t::DISABLED } else if focused { t::TEXT } else { t::DIM };
    text(ui, &dl, left, on.min[1], HEIGHT, end - left, ink, hint);
    well.finish(ui, &dl, on.min, on.max, FieldBorder::Search, focused);
    on
}

/// The same search well with room to show a match count.
pub(crate) struct Search<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub hint: &'a str,
    pub width: f32,
    pub count: &'a str,
}

impl<'a> Search<'a> {
    /// A search named by its hint, with the kit's standard explanation.
    pub(crate) fn new(id: &'a str, hint: &'a str, width: f32) -> Self {
        let name = hint.split("##").next().unwrap_or(hint);
        let tip = Tip::new(name, "Lists only what has these words in it");
        Self { id, tip, hint, width, count: "" }
    }

    /// Whether the text changed and whether the search has the keyboard.
    pub(crate) fn show(&self, ui: &Ui, value: &mut String, caret: &mut bool) -> (bool, bool) {
        self.input(ui, value, caret, false, dear_imgui_rs::InputTextFlags::empty())
    }

    pub(crate) fn input(&self, ui: &Ui, value: &mut String, caret: &mut bool, focus: bool, flags: dear_imgui_rs::InputTextFlags) -> (bool, bool) {
        let pane = PANE_SEARCH.get() || super::bar::pane_commands();
        let height = super::dialog::field_height(if pane { size::PANE_FIELD } else { size::SEARCH });
        super::bar::stand(ui, height, || self.draw(ui, height, value, caret, focus, flags))
    }

    fn draw(&self, ui: &Ui, height: f32, value: &mut String, caret: &mut bool, focus: bool, flags: dear_imgui_rs::InputTextFlags) -> (bool, bool) {
        let width = self.width.max(1.0);
        if left_out(ui, [width, height]).is_some() {
            return (false, false);
        }
        let a = ui.cursor_screen_pos();
        let b = [a[0] + width, a[1] + height];
        let dl = theme::paint();
        let well = Well::at(ui, a, b);
        fill(&dl, a, b, well.face());
        let icon_x = b[0] - VALUE_PAD - TRAIL_ICON;
        let action_x = icon_x - space::icon() * 0.5;
        let count_w = ui.calc_text_size(self.count)[0].ceil();
        let count_x = icon_x - space::icon() - count_w;
        let count = !self.count.is_empty() && count_x - a[0] >= 64.0;
        // The text box has its own right padding. The clear target starts
        // two points before the glyph and leaves the outer border free.
        let input_w = if count { count_x - a[0] } else { action_x - a[0] };
        let first = super::dialog::first_field(ui, !well.disabled);
        let requested = (SEEK.replace(false) || focus || first) && !well.disabled;
        if requested && !first {
            ui.set_keyboard_focus_here();
        }
        let id = theme::hidden(self.id).into_owned();
        let typing = requested || crate::ui::kit::field::state::editing_input(ui, &id) || crate::ui::kit::touch::posed() == Some(Pose::Focused);
        let ink = if well.disabled { t::DISABLED } else if typing { t::TEXT } else { t::DIM };
        let mut changed = {
            let _text = ui.push_style_color(StyleColor::Text, theme::look_colour(ink));
            let _hint = ui.push_style_color(StyleColor::TextDisabled, theme::look_colour(if well.disabled { t::DISABLED } else { t::DIM }));
            let _pad = ui.push_style_var(StyleVar::FramePadding([search_pad(), frame_pad(ui, height)]));
            ui.set_next_item_width(input_w.max(1.0));
            // The ring goes round the whole box ([`Well::finish`]): Dear
            // ImGui's own would go round the words and leave the glass out.
            let _ring = ui.push_style_color(StyleColor::NavCursor, theme::FLAT_BUTTON);
            let changed = bare(|| ui.input_text(&id, value).hint(self.hint).flags(flags)
                .callback(CaretEnd(caret)).callback_flags(InputTextCallback::ALWAYS).build());
            paint_idle_input(ui, &dl, a, a[0] + input_w, height, search_pad(), value, self.hint);
            changed
        };
        let active = ui.is_item_active();
        let focused = item_focused(ui);
        // Escape releases the input and can restore the text it started with.
        if !well.disabled && (active || ui.is_item_deactivated()) && ui.is_key_pressed(Key::Escape) && !value.is_empty() {
            value.clear();
            changed = true;
        }
        tips::offer(ui, &self.tip, a, b);
        if count {
            text(ui, &dl, count_x, a[1], height, count_w + 1.0, t::DIM, self.count);
        }
        let mut action_focus = false;
        crate::ui::kit::popup_anchor::keep_last_item(|| {
            if icon_x >= a[0] {
                if value.is_empty() || well.disabled {
                    icon::draw_at(ui, if value.is_empty() { Icon::Search } else { Icon::Close },
                        [icon_x, mid(a[1], height, TRAIL_ICON)], TRAIL_ICON, if well.disabled { 0.35 } else { 1.0 });
                } else {
                    ui.set_cursor_screen_pos([action_x, a[1]]);
                    let clear = Tip::new("Clear", "Empties the search").key(Bound::Focused("Esc"));
                    let on = field_action(ui, &format!("{}-clear", self.id), Icon::Close, clear, height, None);
                    action_focus = on.focused;
                    if on.clicked {
                        value.clear();
                        changed = true;
                    }
                }
            }
            ui.set_cursor_screen_pos(a);
            ui.dummy([width, height]);
        });
        let border = if PANE_SEARCH.get() || super::bar::pane_commands() { FieldBorder::Value(Change::None) } else { FieldBorder::Search };
        well.finish(ui, &dl, a, b, border, focused || action_focus);
        (changed, active)
    }
}

/// What a field says that stands for several things with values of their own.
pub(crate) const DIFFER: &str = "differ";

/// A field and its associated button, together filling the form column.
pub(crate) fn with_button<T>(ui: &Ui, width: f32, button: Button<'_>, field: impl FnOnce(f32) -> T) -> (T, bool) {
    let button_width = button.measured_width(ui);
    let field_width = (width - button_width - super::bar::NEXT).max(1.0);
    ui.group(|| {
        let value = field(field_width);
        ui.same_line_with_spacing(0.0, super::bar::NEXT);
        (value, button.show(ui))
    })
}

/// A number. A press dragged sideways scrubs it (Shift a tenth, Option
/// ten times), a click types it or a sum, Up and Down step it. Its unit
/// stands inside the box, and one with ends is filled as far as it goes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Number<'a> {
    id: &'a str,
    tip: Tip<'a>,
    width: f32,
    speed: f32,
    decimals: usize,
    usual: Option<f32>,
    unit: &'a str,
    axis: Option<[f32; 4]>,
    ends: Option<[f32; 2]>,
    differs: bool,
    unset: Option<&'a str>,
    change: Change,
    off: Option<&'a str>,
}

impl<'a> Number<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, width: f32) -> Self {
        Self { id, tip, width, speed: 0.05, decimals: 2, usual: None, unit: "", axis: None, ends: None, differs: false, unset: None, change: Change::None, off: None }
    }

    /// What a point of drag adds, and the places it shows.
    pub(crate) fn step(mut self, speed: f32, decimals: usize) -> Self {
        (self.speed, self.decimals) = (speed, decimals);
        self
    }

    /// One click types, a drag scrubs and a double click restores this value.
    pub(crate) fn usual(mut self, value: f32) -> Self {
        self.usual = Some(value);
        self
    }

    /// Its unit in words: `world units`, `° a second`.
    pub(crate) fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
        self
    }

    fn axis(mut self, ink: [f32; 4]) -> Self {
        self.axis = Some(ink);
        self
    }

    /// The least and the most it can be. Scrubbing crosses it in the
    /// box's own width.
    pub(crate) fn ends(mut self, ends: [f32; 2]) -> Self {
        self.ends = Some(ends);
        self.speed = (ends[1] - ends[0]).abs() / self.width.max(1.0);
        self
    }

    pub(crate) fn change(mut self, change: Change) -> Self {
        self.change = change;
        self
    }

    pub(crate) fn off(mut self, why: Option<&'a str>) -> Self {
        self.off = why;
        self
    }

    /// It stands for several things that do not have the same number: it
    /// says so until one is typed or dragged, which is then for them all.
    pub(crate) fn differs(mut self, on: bool) -> Self {
        self.differs = on;
        self
    }

    /// There is no number: it says so in `words` until one is typed or
    /// dragged, from the one given.
    pub(crate) fn unset(mut self, words: &'a str) -> Self {
        self.unset = Some(words);
        self
    }

    pub(crate) fn show(&self, ui: &Ui, value: &mut f32) -> bool {
        self.show_meter(ui, value, self.ends)
    }

    /// Scale the fill independently of the allowed values. For example, a
    /// magazine's capacity can change while its loaded count stays editable.
    pub(crate) fn show_meter(&self, ui: &Ui, value: &mut f32, scale: Option<[f32; 2]>) -> bool {
        super::bar::stand(ui, size::field(), || self.draw(ui, value, scale))
    }

    fn draw(&self, ui: &Ui, value: &mut f32, scale: Option<[f32; 2]>) -> bool {
        if left_out(ui, [self.width, size::field()]).is_some() {
            return false;
        }
        let _off = field_off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::field()];
        let dl = theme::paint();
        let well = Well::at(ui, [x, y], max);
        fill(&dl, [x, y], max, well.face());
        let says = self.unset.or(self.differs.then_some(DIFFER));
        if let Some([lo, hi]) = scale.filter(|_| !well.disabled && says.is_none()) {
            range_fill(&dl, [x, y], max, crate::ui::kit::number::bar_span(*value, lo, hi));
        }
        // A hair off the first one's own, so that typing that very number is
        // a change too: it is one for the others.
        let mut now = if says.is_some() { value.next_up() } else { *value };
        let pad = VALUE_PAD + if self.axis.is_some() && !well.disabled { 1.0 } else { 0.0 };
        let words = says.map_or_else(|| crate::ui::kit::number::fixed(*value, self.decimals), str::to_owned);
        let width = ui.calc_text_size(&words)[0].ceil();
        let unit_w = ui.calc_text_size(self.unit)[0].ceil();
        let right = max[0] - VALUE_PAD;
        let unit_x = number_unit(self.unit, x + pad, right, width, unit_w).filter(|_| self.unset.is_none());
        let suffix = inline_unit(self.unit);
        let (moved, invalid) = {
            let _size = crate::ui::kit::tokens::density::density(ui, crate::ui::kit::tokens::density::Density::Compact);
            let inner = crate::ui::kit::tokens::density::control_h();
            ui.set_cursor_screen_pos([x, mid(y, size::field(), inner)]);
            let _padding = ui.push_style_var(StyleVar::FramePadding([pad, frame_pad(ui, inner)]));
            let _words = ui.push_style_color(StyleColor::Text, theme::look_colour(well.input_ink()));
            // Only the drawing is clipped. The whole box still scrubs.
            let clip_right = unit_x.filter(|_| !suffix).map_or(max[0], |at| at - space::icon());
            let _clip = dl.clip([x + BORDER, y + 2.0], [(clip_right - BORDER).max(x + BORDER), max[1] - 2.0]);
            bare(|| crate::ui::kit::number::number_f32_with_unit(ui, &format!("##{}", self.id), &mut now, self.width, self.speed, self.decimals, says, self.unit, self.usual.filter(|_| !well.disabled)))
        };
        if moved {
            *value = if let Some([lo, hi]) = self.ends { now.clamp(lo.min(hi), lo.max(hi)) } else { now };
        }
        let reason = invalid.then(|| match self.unit.trim() {
            "" => "Enter a finite number or sum, or press Escape to restore the value".to_owned(),
            unit => format!("Enter a finite number or sum, with \"{unit}\" if needed. Press Escape to restore the value"),
        });
        let tip = Tip { does: reason.as_deref().unwrap_or(self.tip.does), ..self.tip };
        tips::offer(ui, &tip, [x, y], max);
        let focused = item_focused(ui);
        if let Some(at) = unit_x.filter(|_| !invalid && (!suffix || !ui.is_item_active())) {
            let ink = if well.disabled { t::DISABLED } else if suffix { t::TEXT } else { t::DIM };
            text(ui, &dl, at, y, size::field(), unit_w + 1.0, ink, self.unit);
        }
        let border = if invalid { FieldBorder::Invalid } else { FieldBorder::Value(self.change) };
        well.finish(ui, &dl, [x, y], max, border, focused);
        if let Some(ink) = self.axis.filter(|_| !well.disabled && !focused) {
            fill(&dl, [x, y], [x + theme::AXIS_EDGE, max[1]], ink);
        }
        crate::ui::kit::popup_anchor::keep_last_item(|| {
            ui.set_cursor_screen_pos([x, y]);
            ui.dummy([self.width, size::field()]);
        });
        moved
    }
}

fn inline_unit(unit: &str) -> bool {
    matches!(unit, "°" | "%" | "×")
}

fn number_unit(unit: &str, left: f32, right: f32, value_w: f32, unit_w: f32) -> Option<f32> {
    if unit.is_empty() {
        return None;
    }
    let gap = if inline_unit(unit) { 1.0 } else { space::icon() };
    let at = if inline_unit(unit) { left + value_w + gap } else { right - unit_w };
    (at >= left + value_w + gap && at + unit_w <= right).then_some(at)
}

/// The button that opens **Steer in 3D** ([`super::steer`]), at the right of
/// a position's numbers or a marker's name.
pub(crate) fn steer_button<'a>(id: &'a str, off: Option<&'a str>) -> Button<'a> {
    Button::new(id, "Steer in 3D", "Places it and turns it over the model: Return keeps it, Escape goes back").icon(Icon::Steer).beside_field().off(off)
}

/// What was done to a [`Vector`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct VectorHit {
    pub changed: bool,
    /// **Steer in 3D** was pressed ([`super::steer`]).
    pub steer: bool,
}

/// A vector: a number to an axis, each with its axis's colour at its left.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Vector<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub width: f32,
    pub speed: f32,
    pub decimals: usize,
    pub unit: &'a str,
    /// It can be turned or placed in the 3D view.
    pub steers: bool,
    pub change: Change,
    pub off: Option<&'a str>,
}

impl Vector<'_> {
    pub(crate) fn show(&self, ui: &Ui, value: &mut [f32]) -> VectorHit {
        super::bar::stand(ui, size::field(), || self.draw(ui, value, Some(["X", "Y", "Z", "W"])))
    }

    /// The least and the most of one number: two boxes with no axis.
    pub(crate) fn ends(&self, ui: &Ui, value: &mut [f32]) -> VectorHit {
        super::bar::stand(ui, size::field(), || self.draw(ui, value, None))
    }

    /// `axes` names its boxes and colours them; without, they are two ends.
    fn draw(&self, ui: &Ui, value: &mut [f32], axes: Option<[&str; 4]>) -> VectorHit {
        const GAP: f32 = 4.0;
        let id = format!("{}-steer", self.id);
        let steer = steer_button(&id, self.off);
        let steer_w = if self.steers { steer.natural(ui) + GAP } else { 0.0 };
        let n = value.len().max(1) as f32;
        let each = ((self.width - steer_w - GAP * (n - 1.0)) / n).max(1.0);
        let mut hit = VectorHit::default();
        for (i, v) in value.iter_mut().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, GAP);
            }
            let part = axes.map_or(["at least", "at most"][i.min(1)], |axes| axes[i.min(3)]);
            let name = format!("{} {part}", self.tip.name);
            let tip = Tip { name: &name, ..self.tip };
            let id = format!("{}-{i}", self.id);
            let mut number = Number::new(&id, tip, each).step(self.speed, self.decimals).unit(self.unit).change(self.change).off(self.off);
            if axes.is_some() {
                number = number.axis(theme::AXES[i.min(3)]);
            }
            hit.changed |= number.show(ui, v);
        }
        if self.steers {
            ui.same_line_with_spacing(0.0, GAP);
            hit.steer = steer.show(ui);
        }
        hit
    }

    /// A drag along the vector's label moves every axis alike.
    pub(crate) fn drag_all(&self, ui: &Ui, on: &Touch, value: &mut [f32]) -> bool {
        if !on.held || self.off.is_some() || crate::ui::kit::touch::posed().is_some() {
            return false;
        }
        ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        let io = ui.io();
        let rate = if io.key_shift() { 0.1 } else if io.key_alt() { 10.0 } else { 1.0 };
        let by = io.mouse_delta()[0] * rate * self.speed;
        value.iter_mut().for_each(|v| *v += by);
        by != 0.0
    }
}

/// A colour as the display shows it, in a field.
pub(crate) fn colour(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 3], width: f32, change: Change, off: Option<&str>) -> bool {
    ColourField::new(id, tip, width, Kept::Screen).change(change).off(off).show(ui, value).changed
}

/// A slider between two ends: a press jumps there and a drag follows, a
/// double click goes back to `usual`, the arrows step it (Shift by ten),
/// Home and End go to its ends.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slider<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub width: f32,
    pub ends: [f32; 2],
    pub decimals: usize,
    pub unit: &'a str,
    pub usual: f32,
    pub off: Option<&'a str>,
}

thread_local! {
    /// A double click resets this slider. The rest of that press does not drag it.
    static SLIDER_RESET: Cell<Option<u32>> = const { Cell::new(None) };
}

impl Slider<'_> {
    /// A slider that also accepts an exact value. Uses the full label so
    /// the item keeps its identity and the caller can track the edit.
    pub(crate) fn typed(
        ui: &Ui, label: &str, tip: Tip<'_>, value: &mut f32, width: f32,
        [lo, hi]: [f32; 2], format: dear_imgui_rs::NumericFormat<'_, f32>, flags: dear_imgui_rs::SliderFlags,
    ) -> bool {
        Boxed { tip, width, along: Some(crate::ui::kit::number::bar_fraction(*value, lo, hi)), ..Default::default() }.show(ui, |w| {
            ui.set_next_item_width(w);
            ui.slider_config(label, lo, hi).display_format(format).flags(flags).build(value)
        })
    }

    pub(crate) fn show(&self, ui: &Ui, value: &mut f32) -> bool {
        super::bar::stand(ui, size::field(), || self.draw(ui, value))
    }

    fn draw(&self, ui: &Ui, value: &mut f32) -> bool {
        let [lo, hi] = self.ends;
        let _off = field_off(ui, self.off);
        let on = touch(ui, &format!("##{}", self.id), [self.width, size::field()], &self.tip);
        let well = Well { hover: on.hovered, disabled: crate::ui::kit::touch::disabled::off_now().is_some() };
        let was = *value;
        let words = |v: f32| format!("{}{}", crate::ui::kit::number::fixed(v, self.decimals), self.unit);
        let number_w = ui.calc_text_size(words(lo))[0].max(ui.calc_text_size(words(hi))[0]).ceil() + VALUE_PAD;
        let left = on.min[0] + VALUE_PAD;
        let right = (on.max[0] - number_w - 7.0).max(left);
        if crate::ui::kit::touch::posed().is_none() && !well.disabled {
            if on.pressed {
                let double = on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
                SLIDER_RESET.set(double.then_some(on.id));
                if double {
                    *value = self.usual;
                }
            }
            if on.held && SLIDER_RESET.get() != Some(on.id) {
                let along = ((ui.io().mouse_pos()[0] - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
                *value = lo + (hi - lo) * along;
            }
            let step = (hi - lo) / 100.0 * if ui.io().key_shift() { 10.0 } else { 1.0 };
            for (key, by) in [(Key::RightArrow, step), (Key::LeftArrow, -step), (Key::Home, lo - hi), (Key::End, hi - lo)] {
                if on.key(ui, key) {
                    *value = (*value + by).clamp(lo.min(hi), hi.max(lo));
                }
            }
        }
        let dl = theme::paint();
        let mid = on.min[1] + size::field() * 0.5;
        let at = left + (right - left) * crate::ui::kit::number::bar_fraction(*value, lo, hi);
        fill(&dl, on.min, on.max, well.face());
        fill(&dl, [left, mid - 1.0], [right, mid + 1.0], t::BUTTON_LINE);
        let active = if well.disabled { t::DISABLED } else { t::ACCENT };
        fill(&dl, [left, mid - 1.0], [at, mid + 1.0], active);
        let handle = if well.disabled { t::DISABLED } else { on.ease(t::LABEL, t::ACCENT_HOVER, t::ACCENT) };
        fill(&dl, [at - 3.0, mid - 7.0], [at + 3.0, mid + 7.0], handle);
        let unit_left = (on.max[0] - number_w).max(left);
        text(ui, &dl, unit_left, on.min[1], size::field(), on.max[0] - VALUE_PAD - unit_left, well.input_ink(), &words(*value));
        well.finish(ui, &dl, on.min, on.max, FieldBorder::Value(Change::None), on.focused || on.held);
        *value != was
    }
}

/// What was done to a [`TagField`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TagHit {
    /// Its name, search icon or Return: open the picker beside it.
    Pick,
    /// Its open icon, or Command Return.
    Open,
    /// Its cross, or Delete.
    Clear,
    /// A tag was dropped on it.
    Drop(String),
}

/// A reference to a tag, on one line like every other field: its class's
/// icon, its path, then open, pick and clear. Its picture is in its
/// tooltip. Opening a referenced tag works even when the value is locked.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TagField<'a> {
    pub id: &'a str,
    /// Its tooltip: the tag's name, its class and who uses it, its picture.
    pub tip: Tip<'a>,
    pub icon: Icon,
    /// Its path; "" for none.
    pub path: &'a str,
    /// Its class, which says where a drag of it may go.
    pub class: &'a str,
    /// The level has no such tag: `path` says what it asks for.
    pub missing: bool,
    /// The classes it takes, as a drop is judged by.
    pub takes: &'a [&'a str],
    pub width: f32,
    pub change: Change,
    /// Why it cannot be changed. The tag it names still opens.
    pub off: Option<&'a str>,
}

/// A palette field can have a value with no tag to open, or several values.
pub(crate) struct PaletteActions<'a> {
    pub open_off: Option<&'a str>,
    pub clear_off: Option<&'a str>,
}

pub(crate) struct LinkActions<'a> {
    pub start: &'a mut dyn FnMut(&Touch),
    pub play: Option<&'a mut dyn FnMut()>,
    pub active: bool,
}

impl TagField<'_> {
    pub(crate) fn show(&self, ui: &Ui) -> Option<TagHit> {
        self.show_named(ui, self.path)
    }

    /// Show a friendly name without changing the path used for drag and drop.
    pub(crate) fn show_named(&self, ui: &Ui, name: &str) -> Option<TagHit> {
        self.show_measured(ui, name, &mut ActionBounds::default())
    }

    pub(crate) fn show_measured(&self, ui: &Ui, name: &str, bounds: &mut ActionBounds) -> Option<TagHit> {
        self.face(ui, name, bounds).0
    }

    /// A tag form field adds a link handle at the end of the well.
    pub(crate) fn show_linked(
        &self, ui: &Ui, name: &str, bounds: &mut ActionBounds, link: LinkActions<'_>,
    ) -> Option<TagHit> {
        super::bar::stand(ui, size::field(), || self.draw(ui, name, bounds, None, Some(link))).0
    }

    /// A tag backed by a palette uses the same searchable list and step
    /// keys as a combo. Return the choice index separately from tag actions.
    pub(crate) fn choose_named(&self, ui: &Ui, name: &str, options: &[&str], on: usize) -> (Option<TagHit>, Option<usize>) {
        let (hit, at) = self.face(ui, name, &mut ActionBounds::default());
        self.tag_choices(ui, name, options, on, hit, at)
    }

    /// Keep Browse, Open and Clear in their places across empty and mixed values.
    pub(crate) fn choose_palette(&self, ui: &Ui, name: &str, options: &[&str], on: usize, actions: PaletteActions<'_>) -> (Option<TagHit>, Option<usize>) {
        let (hit, at) = super::bar::stand(ui, size::field(), || self.draw(ui, name, &mut ActionBounds::default(), Some(actions), None));
        self.tag_choices(ui, name, options, on, hit, at)
    }

    fn tag_choices(&self, ui: &Ui, name: &str, options: &[&str], on: usize, hit: Option<TagHit>, at: Touch) -> (Option<TagHit>, Option<usize>) {
        let combo = Combo::new(self.id, self.tip, name, self.width).off(self.off).open(hit == Some(TagHit::Pick));
        // Let the tag distinguish a drag and Command-Return from a pick.
        let opener = Touch { pressed: false, clicked: false, max: [at.min[0] + self.width, at.max[1]], ..at };
        let choice = combo.choose_at(ui, opener, options, on, None::<fn(f32)>);
        (hit, choice)
    }

    /// As [`Self::choose_named`], with the caller's own rows in the list.
    pub(crate) fn list_named(&self, ui: &Ui, name: &str, rows: impl FnOnce()) -> Option<TagHit> {
        let (hit, at) = self.face(ui, name, &mut ActionBounds::default());
        let combo = Combo::new(self.id, self.tip, name, self.width).off(self.off).open(hit == Some(TagHit::Pick));
        let opener = Touch { pressed: false, clicked: false, max: [at.min[0] + self.width, at.max[1]], ..at };
        combo.list_at(ui, opener, rows);
        hit
    }

    fn face(&self, ui: &Ui, name: &str, bounds: &mut ActionBounds) -> (Option<TagHit>, Touch) {
        super::bar::stand(ui, size::field(), || self.draw(ui, name, bounds, None, None))
    }

    fn draw(
        &self, ui: &Ui, name: &str, bounds: &mut ActionBounds, palette: Option<PaletteActions<'_>>,
        mut link: Option<LinkActions<'_>>,
    ) -> (Option<TagHit>, Touch) {
        *bounds = ActionBounds::default();
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::field()];
        bounds.well = Some(super::layout::Area::new([x, y], [self.width, size::field()]));
        let none = self.path.is_empty();
        let off = field_off(ui, self.off);
        let well = Well::at(ui, [x, y], max);
        let dl = theme::paint();
        fill(&dl, [x, y], max, well.face());
        let whole = if palette.is_none() && link.is_none() && none { "None" } else { name };
        // A tag made for a package has its short name here.
        let shown = content::package::short_path(whole);
        let buttons = if palette.is_none() && (none || well.disabled) { 1 } else { 3 };
        let linked = link.is_some();
        let sourcing = link.as_ref().is_some_and(|link| link.active);
        let play = link.as_mut().and_then(|actions| actions.play.take());
        let buttons = buttons + usize::from(linked) + usize::from(play.is_some());
        let tools = max[0] - BORDER - buttons as f32 * action_pitch();
        let left = x + VALUE_PAD;
        let mark = super::weapon_mark::of(self.class, self.path).filter(|_| self.icon == Icon::Weapon);
        let slot = if mark.is_some() { super::weapon_mark::slot(self.width) } else { [size::ICON; 2] };
        let name_x = left + slot[0] + space::icon();
        // A long path keeps its end, the tag's own name, and its tip has
        // all of it.
        let room = tools - name_x - space::icon() * 0.5;
        let path = crate::ui::kit::words::fit_middle(ui, shown, room.max(0.0));
        let mut note = String::new();
        let tip = if path == whole { self.tip } else { self.tip.telling(whole, &mut note) };
        let on = touch(ui, &label(shown, self.id), [(tools - x).max(1.0), size::field()], &tip);
        if on.id != 0 {
            cut_to(shown, &path);
        }
        if name_x <= max[0] {
            let alpha = if well.disabled { 0.35 } else { 1.0 };
            let at = [left, mid(y, size::field(), slot[1])];
            match mark {
                Some(mark) => super::weapon_mark::draw(ui, mark, self.icon, at, slot, alpha, false),
                None => icon::draw_at(ui, self.icon, at, size::ICON, alpha),
            }
        }
        if !none {
            let name = self.path.rsplit('\\').next().unwrap_or(self.path);
            drag::carry(ui, &on, || Carried {
                what: Cargo::Tag { path: self.path.to_owned(), class: self.class.to_owned() },
                name: name.to_owned(),
                icon: self.icon,
                picture: self.tip.picture,
                count: 1,
            });
        }
        let ink = if well.disabled { t::DISABLED } else if sourcing { t::TEXT } else if self.missing { t::ERROR } else if none { t::DIM } else { t::TEXT };
        text(ui, &dl, name_x, y, size::field(), room, ink, &path);
        drop(off);
        let command = ui.io().key_super() || ui.io().key_ctrl();
        let mut hit = on.clicked.then_some(if command && on.focused { TagHit::Open } else { TagHit::Pick });
        let can_clear = palette.as_ref().map_or(!none, |p| p.clear_off.is_none()) && !well.disabled;
        if can_clear && (on.key(ui, Key::Delete) || on.key(ui, Key::Backspace)) {
            hit = Some(TagHit::Clear);
        }
        let gone = if none { Some("It refers to no tag") } else { self.missing.then_some("The level has no such tag") };
        let open_off = palette.as_ref().map_or(gone, |p| p.open_off);
        let clear_off = palette.as_ref().and_then(|p| p.clear_off).or(self.off);
        let browse = if palette.is_some() { "Browse" } else { "Pick" };
        let mut focused = on.focused || on.held;
        crate::ui::kit::popup_anchor::keep_last_item(|| {
            let mut at = tools;
            if let Some(play) = play {
                ui.set_cursor_screen_pos([at, y]);
                let tip = Tip::new("Play", "Plays or pauses this sound").key(Bound::Focused("Space"));
                let tool = field_action(ui, &format!("{}-play", self.id), Icon::Play, tip, size::field(), None);
                bounds.play = Some(ActionBounds::area(&tool));
                if tool.clicked {
                    play();
                }
                focused |= tool.focused;
                at += action_pitch();
            }
            let mut tools = [
                (Icon::Open, "open", Tip::new("Open", "Opens the tag in a tab").key(Bound::Focused("Cmd+Return")), open_off, TagHit::Open),
                (if link.is_some() { Icon::Down } else { Icon::Search }, "pick", Tip::new(browse, "Finds another tag for it").key(Bound::Focused("Return")), self.off, TagHit::Pick),
                (Icon::Close, "clear", Tip::new("Clear", "Leaves it with no tag").key(Bound::Focused("Delete")), clear_off, TagHit::Clear),
            ];
            if link.is_some() {
                tools.swap(1, 2);
            }
            for (icon, part, tip, why, answer) in tools {
                let show = palette.is_some() || match answer {
                    TagHit::Open => !none,
                    TagHit::Pick => none || !well.disabled,
                    TagHit::Clear => !none && !well.disabled,
                    TagHit::Drop(_) => false,
                };
                if !show || at < x {
                    continue;
                }
                ui.set_cursor_screen_pos([at, y]);
                let tool = field_action(ui, &format!("{}-{part}", self.id), icon, tip, size::field(), why);
                let area = Some(ActionBounds::area(&tool));
                match &answer {
                    TagHit::Open => bounds.open = area,
                    TagHit::Pick => bounds.pick = area,
                    TagHit::Clear => bounds.clear = area,
                    TagHit::Drop(_) => {}
                }
                focused |= tool.focused;
                if tool.clicked {
                    hit = Some(answer);
                }
                at += action_pitch();
            }
            if let Some(link) = link {
                ui.set_cursor_screen_pos([max[0] - BORDER - action_pitch(), y]);
                let _off = field_off(ui, self.off);
                let tip = Tip::new("Link", "Drag to a tag, a linked field or a thing in the level. Return opens the picker.");
                let tool = touch(ui, "##link-handle", [action_pitch(), size::field()], &tip);
                bounds.link = Some(ActionBounds::area(&tool));
                let centre = std::array::from_fn(|i| (tool.min[i] + tool.max[i]) * 0.5);
                let ink = if well.disabled { t::DISABLED } else if sourcing || tool.hovered || tool.held { t::GOLD } else { t::DIM };
                dl.add_circle(centre, 4.0, theme::ink(ink)).filled(sourcing || !none).thickness(1.5).build();
                if !well.disabled {
                    (link.start)(&tool);
                    if tool.clicked && !drag::linking() {
                        hit = Some(TagHit::Pick);
                    }
                }
                focused |= tool.focused;
            }
            ui.set_cursor_screen_pos([x, y]);
            ui.dummy([self.width, size::field()]);
        });
        PLAIN.set(well.disabled);
        let border = if self.missing { FieldBorder::Invalid } else { FieldBorder::Value(self.change) };
        well.finish(ui, &dl, [x, y], max, border, focused);
        if sourcing {
            line(&dl, [x, y], max, t::GOLD);
        }
        if !linked && !well.disabled
            && let Some(Carried { what: Cargo::Tag { path, .. }, .. }) = drag::land(ui, [x, y], max, |c| self.judge(c))
        {
            hit = Some(TagHit::Drop(path));
        }
        (hit, on)
    }

    /// Whether what is dragged over it may be dropped here.
    fn judge(&self, c: &Carried) -> Option<Result<String, String>> {
        let Cargo::Tag { class, .. } = &c.what else { return None };
        Some(if self.takes.is_empty() || self.takes.contains(&class.as_str()) {
            Ok(format!("Use as {}", self.tip.name.to_lowercase()))
        } else {
            Err(format!("It takes {}, not {class}", self.takes.join(" or ")))
        })
    }
}

/// A value that is only shown: plain words with no box, for nothing here
/// changes it. One that [`opens`](Shown::opens) what holds it, a curve or a
/// block of data, has a field's face and is pressed whole.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub words: &'a str,
    /// A secondary readout after the value, in muted ink.
    pub suffix: &'a str,
    pub width: f32,
    pub change: Change,
    pub ink: [f32; 4],
    /// Room kept clear at its left for a picture the page draws.
    pub lead: f32,
    pub off: Option<&'a str>,
    /// A press on it opens what holds it.
    pub pressed: bool,
}

impl<'a> Shown<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, words: &'a str, width: f32) -> Self {
        Self { id, tip, words, suffix: "", width, change: Change::None, ink: t::DIM, lead: 0.0, off: None, pressed: false }
    }

    /// One that is pressed to open what holds it.
    pub(crate) fn opens(id: &'a str, tip: Tip<'a>, words: &'a str, width: f32) -> Self {
        Self { ink: t::TEXT, pressed: true, ..Self::new(id, tip, words, width) }
    }

    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        let _off = field_off(ui, self.off);
        let tip = if self.pressed { self.tip } else { self.tip.only_says() };
        let height = super::dialog::field_height(size::field());
        let on = super::bar::stand(ui, height, || touch(ui, &label(self.words, self.id), [self.width, height], &tip));
        let dl = theme::paint();
        let well = Well { hover: on.hovered, disabled: crate::ui::kit::touch::disabled::off_now().is_some() };
        let mut x = on.min[0] + self.lead;
        if self.pressed {
            fill(&dl, on.min, on.max, well.face());
            x += VALUE_PAD;
        }
        PLAIN.set(!self.pressed);
        let ink = if well.disabled { t::DISABLED } else { self.ink };
        // Words with no box round them have nothing to keep clear of.
        let end = if self.pressed { on.max[0] - VALUE_PAD } else { on.max[0] };
        text(ui, &dl, x, on.min[1], height, end - x, ink, self.words);
        if !self.suffix.is_empty() {
            let after = x + ui.calc_text_size(self.words)[0] + space::WORD;
            if after < end {
                text(ui, &dl, after, on.min[1], height, end - after, t::DIM, self.suffix);
            }
        }
        if self.pressed {
            well.finish(ui, &dl, on.min, on.max, FieldBorder::Value(self.change), on.focused || on.held);
        } else {
            on.ring(ui, &dl, false);
        }
        on
    }
}

/// How near a count is to the most there can be: a bar behind the number,
/// and the most at its right. It turns gold at nine in ten and red when it is
/// full. The frame stays visible even when the value is zero.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Limit<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub now: usize,
    pub most: usize,
    pub width: f32,
}

impl Limit<'_> {
    /// The colour of its bar.
    fn ink(&self) -> [f32; 4] {
        if self.now >= self.most {
            t::LIMIT_FULL
        } else if self.now >= self.most - self.most / 10 {
            t::LIMIT_WARN
        } else {
            t::VALUE
        }
    }

    pub(crate) fn show(&self, ui: &Ui) {
        let now = crate::ui::kit::words::thousands(self.now);
        let most = format!("of {}", crate::ui::kit::words::thousands(self.most));
        let along = if self.most == 0 { 1.0 } else { self.now as f32 / self.most as f32 };
        Shown::new(self.id, self.tip, &now, self.width).meter(ui, along, self.ink(), &most);
    }
}

impl Shown<'_> {
    /// A read-only value with its own scale. Health and similar measurements
    /// share a limit's frame without implying that a full bar is an alarm.
    pub(crate) fn meter(&self, ui: &Ui, fraction: f32, ink: [f32; 4], suffix: &str) {
        let on = touch(ui, &label(self.words, self.id), [self.width, size::field()], &self.tip.only_says());
        let dl = theme::paint();
        fill(&dl, on.min, on.max, t::FIELD);
        let along = (self.width * fraction.clamp(0.0, 1.0)).round();
        fill(&dl, on.min, [on.min[0] + along, on.max[1]], ink);
        line(&dl, on.min, on.max, t::FIELD_LINE);
        let w = ui.calc_text_size(suffix)[0].ceil();
        let x = on.min[0] + space::FIELD;
        text(ui, &dl, x, on.min[1], size::field(), on.max[0] - w - 2.0 * space::FIELD - x, t::TEXT, self.words);
        if !suffix.is_empty() {
            text(ui, &dl, on.max[0] - w - space::FIELD, on.min[1], size::field(), w + 1.0, t::DIM, suffix);
        }
        PLAIN.set(true);
        on.ring(ui, &dl, false);
    }
}

/// Words after a field, dim: a note, what it was.
pub(crate) fn note(ui: &Ui, words: &str) {
    note_at(ui, words, f32::MAX, size::field());
}

/// A note in the space left by its row's controls.
pub(crate) fn note_width(ui: &Ui, words: &str, width: f32) {
    note_at(ui, words, width, super::dialog::field_height(size::field()));
}

fn note_at(ui: &Ui, words: &str, width: f32, height: f32) {
    let [x, y] = ui.cursor_screen_pos();
    let w = text(ui, &theme::paint(), x, y, height, width, t::DIM, words);
    end_at(ui, [x + w, y]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_metrics_match_the_ick_boxes() {
        assert_eq!((size::field(), size::SEARCH, size::CHECK), (20.0, 24.0, 14.0));
        assert_eq!((VALUE_PAD, search_pad(), TRAIL_ICON), (5.0, 9.0, 14.0));
        assert_eq!((action_pitch(), action_end(), MIXED_SIDE), (18.0, 3.0, 6.0));
        assert_eq!(LONG, 12);
    }

    #[test]
    fn field_edges_follow_hover_focus_error_and_disable() {
        let rest = Well { hover: false, disabled: false };
        let hot = Well { hover: true, ..rest };
        let off = Well { disabled: true, ..hot };
        let value = FieldBorder::Value(Change::None);
        assert_eq!(rest.edge(value, false), t::FIELD_LINE, "the drawn line at rest");
        assert_eq!(hot.edge(value, false), HOVER_EDGE);
        assert_eq!(hot.edge(FieldBorder::Search, false), t::LINE);
        assert_eq!(hot.edge(FieldBorder::Search, true), t::LINK);
        assert_eq!(hot.edge(FieldBorder::Invalid, true), t::ERROR);
        assert_eq!(off.edge(FieldBorder::Invalid, true), t::LINE);
        assert_eq!(off.face(), t::WINDOW);
        assert_eq!(tick_colours(Tick::On, false, false), (t::TICK_FILL, t::TICK_LINE));
        assert_eq!(tick_colours(Tick::On, true, true), (t::WINDOW, t::BUTTON_LINE));
        assert_eq!(tick_colours(Tick::Mixed, false, false), (t::FIELD, TICK_EDGE));
    }

    #[test]
    fn number_units_leave_room_for_the_value() {
        assert_eq!(number_unit("units", 5.0, 95.0, 24.0, 28.0), Some(67.0));
        assert_eq!(number_unit("units", 5.0, 57.0, 24.0, 28.0), None);
        assert_eq!(number_unit("°", 5.0, 95.0, 24.0, 6.0), Some(30.0));
        assert_eq!(number_unit("°", 5.0, 35.0, 24.0, 6.0), None);
        assert_eq!(number_unit("", 5.0, 95.0, 24.0, 0.0), None);
    }

    #[test]
    fn a_limit_is_gold_at_nine_in_ten_and_red_when_full() {
        let ink = |now, most| Limit { id: "faces", tip: Tip::new("Faces", ""), now, most, width: 100.0 }.ink();
        assert_eq!(ink(61, 100), t::VALUE);
        assert_eq!(ink(89, 100), t::VALUE);
        assert_eq!(ink(90, 100), t::LIMIT_WARN);
        assert_eq!(ink(100, 100), t::LIMIT_FULL);
        assert_eq!(ink(100, 100), ink(120, 100));
    }

    #[test]
    fn a_reference_takes_only_its_classes() {
        let tag = |class: &str| Carried {
            what: Cargo::Tag { path: "objects\\warthog".into(), class: class.into() },
            name: "warthog".into(),
            icon: Icon::Crate,
            picture: None,
            count: 1,
        };
        let field = TagField {
            id: "model",
            tip: Tip::new("Model", ""),
            icon: Icon::Crate,
            path: "",
            class: "",
            missing: false,
            takes: &["hlmt"],
            width: 200.0,
            change: Change::None,
            off: None,
        };
        assert_eq!(field.judge(&tag("hlmt")), Some(Ok("Use as model".into())));
        assert_eq!(field.judge(&tag("snd!")), Some(Err("It takes hlmt, not snd!".into())));
        let colour = Carried { what: Cargo::Colour(super::super::colour::Colour::default()), ..tag("hlmt") };
        assert_eq!(field.judge(&colour), None);
    }
}
