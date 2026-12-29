//! What holds the fields: a property's row in an inspector, a row of a
//! tag's form, a category's band, and a form's sections with the ways it
//! says what you are inside: the crumbs over it, the header that stays at
//! its top, and a coloured rail down the left of each level.

pub(crate) mod header;
mod dialog;
pub(crate) use dialog::{dialog_row, picker, source_card};
pub(super) use dialog::{dialog_row_with_label, source_height};
pub(crate) mod layout;
pub(crate) mod sheet;

use std::cell::RefCell;

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::button::Tool;
use super::drag::{self, Cargo, Carried};
use super::field::{self, Change};
use super::icon::{self, Icon};
use super::menu;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, RAILS, size, space};
use super::touch::{Touch, cut_to, end_at, fill, finish, label, line, mid, scroll, text, row_drawn, row_light, tight, touch};
use crate::theme::{self, Paint};
use crate::ui::kit::popup_anchor::Rect;

/// What was done to a property's row, beside its field.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct RowHit {
    /// Its name was pressed.
    pub selected: bool,
    /// Return or double click on its name: edit it.
    pub edit: bool,
    /// Its mark, or what it was, was pressed: put it back.
    pub reset: bool,
    /// Another property's mark was dropped on it: take this value.
    pub copied: Option<String>,
}

/// A row that holds a property.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Property<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub change: Change,
    /// What it is shipped as, or everywhere else: shown after a tag's
    /// field, and what a press on it puts back.
    pub was: &'a str,
    /// A note after the field when it is not changed: `low, high`.
    pub note: &'a str,
    /// The value as text, as the mark carries it to another row.
    pub value: &'a str,
    pub selected: bool,
    /// It says something nothing changes, a length or an offset: in an
    /// inspector it has no mark and takes no value. A row whose field is
    /// drawn plain ([`super::field::Shown`]) is so by itself.
    pub fixed: bool,
    pub off: Option<&'a str>,
}

impl Property<'_> {
    /// The name is already in the first column. It and the bare tick in
    /// the second column operate the same switch, including from the keyboard.
    pub(crate) fn tick(&self, ui: &Ui, on: &mut bool) -> bool {
        self.flip(ui, on, |on| super::button::tick(ui, self.id, &self.tip, on, self.off))
    }

    /// As [`Self::tick`], with what it says of the name after the tick:
    /// `Left hand` [x] `stays on the barrel`.
    pub(crate) fn tick_says(&self, ui: &Ui, on: &mut bool, words: &str) -> bool {
        let tip = Tip { name: words, ..self.tip };
        self.flip(ui, on, |on| super::button::check(ui, self.id, &tip, on, false, self.off))
    }

    /// The name, the tick and the mark of a change each flip it.
    fn flip(&self, ui: &Ui, on: &mut bool, tick: impl FnOnce(&mut bool) -> bool) -> bool {
        let before = *on;
        let hit = self.show(ui, |_, _| {
            tick(on);
        });
        if self.off.is_none() && (hit.selected || hit.edit || hit.reset) {
            *on = !before;
        }
        before != *on
    }

    /// The mark of a changed value: a bar at the row's far left, `h` tall.
    fn bar(&self, x: f32, y: f32, h: f32) {
        let ink = match self.change {
            Change::None => return,
            Change::Everywhere => t::INFO,
            Change::Level => t::GOLD,
        };
        fill(&theme::paint(), [x, y + 2.0], [x + BAR_W, y + h - 2.0], ink);
    }

    /// The start of a form's row, for a page that lays its rows out itself:
    /// the mark's bar and the name, `w` wide with the bar's room, at the
    /// cursor. The mark is dragged by the name.
    pub(crate) fn lead(&self, ui: &Ui, w: f32, hit: &mut RowHit) -> Touch {
        let [x, y] = ui.cursor_screen_pos();
        self.bar(x, y, row_height());
        ui.set_cursor_screen_pos([x + LEAD, y]);
        let on = self.name(ui, x + LEAD, (w - LEAD).max(1.0), size::form_row(), false, hit);
        if self.change != Change::None {
            self.carry_value(ui, &on);
        }
        on
    }

    /// What a changed value was, the whole words and the longest of them
    /// that `room` shows, and what a press on it does.
    fn was_words(&self, ui: &Ui, room: f32) -> Option<(String, String, &'static str)> {
        if self.was.is_empty() {
            return None;
        }
        match self.change {
            Change::None => None,
            Change::Everywhere => {
                let words = format!("was {}", self.was);
                Some((words.clone(), words, "Puts it back"))
            }
            Change::Level => {
                let whole = format!("{} everywhere else", self.was);
                let fits = ui.calc_text_size(&whole)[0] <= room;
                let shown = if fits { whole.clone() } else { format!("{} elsewhere", self.was) };
                Some((whole, shown, "Takes this level's own value away"))
            }
        }
    }

    /// Whether [`Self::trail`] is read whole in `room`. A row whose is not
    /// gives it a line of its own under the field.
    pub(crate) fn trail_fits(&self, ui: &Ui, room: f32) -> bool {
        match self.was_words(ui, room) {
            Some((_, shown, _)) => room > TRAIL_LEAST && ui.calc_text_size(&shown)[0] <= room,
            None => self.note.is_empty() || ui.calc_text_size(self.note)[0] <= room,
        }
    }

    /// What [`Self::trail`] says, at the cursor under the field and as many
    /// lines as a note takes in `room`. Answers how tall it is.
    fn trail_under(&self, ui: &Ui, room: f32, hit: &mut RowHit) -> f32 {
        if self.was_words(ui, room).is_some() {
            self.trail(ui, room, hit);
            return size::field();
        }
        let [x, y] = ui.cursor_screen_pos();
        let lines = crate::ui::kit::words::wrap_lines(ui, self.note, room);
        for (n, line) in lines.iter().enumerate() {
            text(ui, &theme::paint(), x, y + n as f32 * size::BODY_LINE, size::BODY_LINE, room, t::DIM, line);
        }
        lines.len() as f32 * size::BODY_LINE + space::WORD
    }

    /// The end of a form's row: what the value was, at the cursor in
    /// `room` points, and a press on it puts it back; the note when it is
    /// not changed.
    pub(crate) fn trail(&self, ui: &Ui, room: f32, hit: &mut RowHit) {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        match self.was_words(ui, room) {
            Some((words, shown, does)) if room > TRAIL_LEAST => {
                let shown = crate::ui::kit::words::fit(ui, &shown, room);
                let w = ui.calc_text_size(&shown)[0].ceil();
                let off = crate::ui::kit::touch::disabled::off(ui, self.off);
                let on = touch(ui, &label(&words, &format!("{}-was", self.id)), [w, size::field()], &Tip::new(&words, does));
                text(ui, &dl, x, y, size::field(), w + 1.0, on.ease(t::DIM, t::LINK, t::ACCENT_PRESS), &shown);
                on.ring(ui, &dl, false);
                drop(off);
                hit.reset = on.clicked;
            }
            _ => {
                text(ui, &dl, x, y, size::field(), room, t::DIM, self.note);
            }
        }
    }

    /// The end of a row of a page of numbers: what a changed one was,
    /// `words` whole (`disc 2.25`), at the right of `room` points. A press
    /// on it puts it back.
    pub(crate) fn was_at_end(&self, ui: &Ui, room: f32, words: &str, hit: &mut RowHit) {
        if self.change == Change::None || words.is_empty() {
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        let does = match self.change {
            Change::Level => "Takes this level's own value away",
            _ => "Puts it back",
        };
        let shown = crate::ui::kit::words::fit(ui, words, room);
        let w = ui.calc_text_size(&shown)[0].ceil();
        let left = x + (room - w).max(0.0);
        ui.set_cursor_screen_pos([left, y]);
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &label(words, &format!("{}-was", self.id)), [w, size::field()], &Tip::new(words, does));
        let dl = theme::paint();
        let ink = if self.change == Change::Level { t::GOLD } else { t::INFO };
        text(ui, &dl, left, y, size::field(), w + 1.0, on.ease(ink, t::LINK, t::ACCENT_PRESS), &shown);
        on.ring(ui, &dl, false);
        drop(off);
        hit.reset |= on.clicked;
    }

    /// The name's part: pressed to select the row, dragged on a vector.
    /// With no name there is nothing to press, and no stop for Tab: the
    /// row's part says its own.
    fn name(&self, ui: &Ui, x: f32, w: f32, h: f32, right: bool, hit: &mut RowHit) -> Touch {
        if self.tip.name.is_empty() {
            let min = ui.cursor_screen_pos();
            tight(ui, || ui.dummy([w, h]));
            return Touch { min, max: [min[0] + w, min[1] + h], ..Touch::default() };
        }
        let on = tight(ui, || touch(ui, &label(self.tip.name, &format!("{}-name", self.id)), [w, h], &self.tip.names()));
        let dl = theme::paint();
        if self.selected {
            fill(&dl, on.min, on.max, t::SELECTED_IDLE);
        }
        let room = if right { (w - space::tab()).max(0.0) } else { w };
        let shown = crate::ui::kit::words::fit(ui, self.tip.name, room);
        cut_to(self.tip.name, &shown);
        let at = if right { x + room - ui.calc_text_size(&shown)[0] } else { x };
        let ink = if self.off.is_some() { t::DISABLED } else { t::LABEL };
        {
            let _paint = crate::paint_probe::role("form-label");
            text(ui, &dl, at.round(), on.min[1], h, room, ink, &shown);
        }
        on.ring(ui, &dl, false);
        hit.selected = on.clicked;
        let double = crate::ui::kit::touch::posed().is_none() && on.hovered && ui.is_mouse_double_clicked(MouseButton::Left);
        hit.edit = self.off.is_none() && (on.key(ui, Key::Enter) || on.key(ui, Key::KeypadEnter) || double);
        on
    }

    fn carry_value(&self, ui: &Ui, on: &Touch) {
        drag::carry(ui, on, || Carried {
            what: Cargo::Value { field: self.id.to_owned(), text: self.value.to_owned() },
            name: format!("{}: {}", self.tip.name, self.value),
            icon: Icon::Copy,
            picture: None,
            count: 1,
        });
    }

    /// Another row's value dropped on `a`..`b`, for a page that lays its
    /// rows out itself.
    pub(crate) fn take_value(&self, ui: &Ui, a: [f32; 2], b: [f32; 2], hit: &mut RowHit) {
        if self.off.is_some() {
            return;
        }
        let dropped = drag::land(ui, a, b, |c| match &c.what {
            Cargo::Value { field, text } if field != self.id => Some(Ok(format!("Copy {text} here"))),
            _ => None,
        });
        if let Some(Carried { what: Cargo::Value { text, .. }, .. }) = dropped {
            hit.copied = Some(text);
        }
    }

    /// Draw it as an inspector does: the name right-aligned, the field,
    /// and at the right the mark that says it was changed, which a value
    /// that nothing changes has not. `field` draws the field in the width it
    /// is given, with the name's part.
    pub(crate) fn show(&self, ui: &Ui, field: impl FnOnce(f32, &Touch)) -> RowHit {
        group_head(ui);
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0];
        let mut hit = RowHit::default();
        // The name's part has the space before the field in it.
        let label_w = property_label(room, NAMES.get());
        let field_h = size::field();
        let height = size::PROPERTY.max(field_h);
        let name = self.name(ui, x, label_w, height, true, &mut hit);
        let trail = PROPERTY_TRAIL;
        let top = mid(y, height, field_h);
        ui.set_cursor_screen_pos([x + label_w, top]);
        field::plain();
        ui.group(|| field((room - label_w - trail).max(1.0), &name));
        let foot = (ui.item_rect_max()[1] + top - y).max(y + height);
        let _ = crate::paint_probe::pose::anchor(self.id, self.tip.name, [y, foot], None);
        audit_form_row(ui, self.tip.name, [x, y, x + room, foot], label_w - space::tab());
        let plain = field::plain() && self.change == Change::None;
        if !self.fixed && !plain {
            self.mark(ui, x + room, y, height, &mut hit);
            self.take_value(ui, [x, y], [x + room, foot], &mut hit);
        }
        end_at(ui, [x, foot]);
        hit
    }

    /// The square that says it was changed, its right at `right`: pressed it
    /// puts the value back, dragged it carries it.
    fn mark(&self, ui: &Ui, right: f32, y: f32, height: f32, hit: &mut RowHit) {
        let side = size::MARKER + 2.0 * MARK_HIT_PAD;
        let x = right - space::FIELD - size::MARKER - MARK_HIT_PAD;
        ui.set_cursor_screen_pos([x, mid(y, height, side)]);
        let changed = self.change != Change::None;
        let as_was = format!("It was {}", self.was);
        let tip = match self.change {
            Change::None => Tip::new("Not changed", "Marks a value that is not as it was").only_says(),
            _ => Tip::new("Changed", "Press to put it back, or drag it to another row to copy the value")
                .note(if self.was.is_empty() { "" } else { &as_was }),
        };
        let off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let on = touch(ui, &format!("##{}-mark", self.id), [side, side], &tip);
        let dl = theme::paint();
        let (a, b) = (on.min.map(|v| v + MARK_HIT_PAD), on.max.map(|v| v - MARK_HIT_PAD));
        let ink = if self.change == Change::Level { t::GOLD } else { t::TEXT };
        if changed {
            fill(&dl, a, b, ink);
        }
        line(&dl, a, b, if changed { ink } else { on.ease(theme::CONTROL_BORDER_HOVER, t::LINK, t::ACCENT) });
        on.ring(ui, &dl, false);
        drop(off);
        hit.reset = on.clicked && changed;
        if changed {
            self.carry_value(ui, &on);
        }
    }

    /// Draw it as a tag's form does: a bar in the change's colour, the
    /// name, the field in the one value column, then what it was. The
    /// column keeps its place at every depth.
    pub(crate) fn form(&self, ui: &Ui, field: impl FnOnce(f32, &Touch)) -> RowHit {
        let [x, y] = ui.cursor_screen_pos();
        let mut hit = RowHit::default();
        let avail = ui.content_region_avail()[0];
        let (label_w, w) = form_columns(avail, depth());
        let row = ui.get_id(self.id).raw();
        row_light(ui, row, [x, y], x + avail);
        let name = if on_page() {
            self.bar(x, y, row_height());
            let on = self.name(ui, x, label_w, row_height(), true, &mut hit);
            if self.change != Change::None {
                self.carry_value(ui, &on);
            }
            on
        } else {
            self.lead(ui, label_w - space::icon(), &mut hit)
        };
        let inset = (row_height() - size::field()) * 0.5;
        ui.set_cursor_screen_pos([x + label_w, y + inset]);
        let room = avail - label_w;
        ui.group(|| field(w, &name));
        let foot = (ui.item_rect_max()[1] + inset).max(y + row_height());
        let _ = crate::paint_probe::pose::anchor(self.id, self.tip.name, [y, foot], None);
        audit_form_row(ui, self.tip.name, [x, y, x + avail, foot], label_w - space::icon());
        let note_room = room - w - space::WORD;
        let tall = if self.trail_fits(ui, note_room) {
            if note_room > 0.0 {
                ui.set_cursor_screen_pos([x + label_w + w + space::WORD, y + inset]);
                self.trail(ui, note_room, &mut hit);
            }
            0.0
        } else {
            ui.set_cursor_screen_pos([x + label_w, foot]);
            self.trail_under(ui, room, &mut hit)
        };
        self.take_value(ui, [x, y], [x + label_w + w, foot], &mut hit);
        row_drawn(ui, row, [x, y], [x + avail, foot + tall]);
        end_at(ui, [x, foot + tall]);
        hit
    }
}

fn audit_form_row(ui: &Ui, label: &str, area: [f32; 4], label_width: f32) {
    if crate::paint_probe::active() {
        let [left, top] = ui.item_rect_min();
        let [right, bottom] = ui.item_rect_max();
        crate::paint_probe::form_row(label, area, label_width, [left, top, right, bottom]);
    }
}

const PROPERTY_TRAIL: f32 = size::MARKER + 2.0 * space::FIELD;
const MARK_HIT_PAD: f32 = 2.0;
/// Less room than this after a field says nothing of what it was.
const TRAIL_LEAST: f32 = 24.0;

/// A page's rows stand a little further apart than a tag's, which are many.
fn row_height() -> f32 {
    if on_page() { PAGE_ROW } else { size::form_row() }
}

thread_local! {
    /// How wide the names of the rows being drawn are ([`names_whole`]).
    static NAMES: std::cell::Cell<f32> = const { std::cell::Cell::new(0.0) };
}

/// Draws [`Property`] rows called `names` in one name column that is wide
/// enough for all of them, as far as the pane leaves the fields room.
pub(crate) fn names_whole<'a, T>(ui: &Ui, names: impl IntoIterator<Item = &'a str>, draw: impl FnOnce() -> T) -> T {
    struct Restore(f32);
    impl Drop for Restore {
        fn drop(&mut self) {
            NAMES.set(self.0);
        }
    }
    let widest = names.into_iter().map(|name| ui.calc_text_size(name)[0]).fold(0.0_f32, f32::max);
    let _restore = Restore(NAMES.replace(widest.ceil()));
    draw()
}

/// A property row's name column in `room`, with the space before the field,
/// when the widest of its names is `names`.
fn property_label(room: f32, names: f32) -> f32 {
    (size::LABEL_W.max(names) + space::tab()).min(name_room(room - PROPERTY_TRAIL))
}

/// The most a name takes of `room`: a pane too narrow for both cuts the
/// name and leaves the field a place.
fn name_room(room: f32) -> f32 {
    (room * 0.6).max(1.0)
}

fn form_columns(avail: f32, depth: usize) -> (f32, f32) {
    if on_page() {
        let label = PAGE_FIELD.min(name_room(avail));
        return (label, (avail - label).clamp(1.0, size::FORM_W));
    }
    let rails = depth as f32 * RAIL;
    let label = (size::form_label_w().min(name_room(avail + rails)) - rails).max(LEAD + space::icon());
    let value = (avail - label).clamp(1.0, size::FORM_W);
    (label, value)
}

/// A pane's settings, in one name column and one field column.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Settings {
    left: f32,
    right: f32,
    name_width: f32,
    tools: bool,
}

impl Settings {
    /// Measure the names shown together at the pane's content edge.
    pub(crate) fn new(ui: &Ui, names: &[&str]) -> Self {
        let x = ui.cursor_screen_pos()[0];
        let width = ui.content_region_avail()[0];
        let inset = space::icon().min(width * 0.25);
        let name_width = names.iter().map(|name| ui.calc_text_size(name)[0]).fold(0.0, f32::max).ceil();
        Self { left: (x + inset).ceil(), right: (x + width - inset).floor(), name_width, tools: false }
    }

    /// Keep a tool's place beside each field, so the fields still line up.
    pub(crate) fn with_tools(mut self) -> Self {
        self.tools = true;
        self
    }

    pub(crate) fn height(rows: usize) -> f32 {
        rows as f32 * size::form_row()
    }

    /// A name and a field. Give the field the whole width it receives.
    pub(crate) fn show<T>(&self, ui: &Ui, name: &str, field: impl FnOnce(f32) -> T) -> T {
        self.show_with(ui, name, field, || {})
    }

    /// The same row with a kit tool beside the field. Reserve its room with
    /// [`Self::with_tools`] for the whole group.
    pub(crate) fn show_with<T>(&self, ui: &Ui, name: &str, field: impl FnOnce(f32) -> T, tool: impl FnOnce()) -> T {
        let [x, y] = ui.cursor_screen_pos();
        let row = size::form_row();
        let tab = space::tab();
        let tool_width = if self.tools { space::FIELD + size::TOOL } else { 0.0 };
        let field_right = self.right - tool_width;
        let name_width = self.name_width.min((field_right - self.left - tab - size::TOOL).max(0.0));
        let field_left = self.left + name_width + tab;
        let field_width = (field_right - field_left).max(1.0);
        let shown = crate::ui::kit::words::fit(ui, name, name_width);
        ui.set_cursor_screen_pos([self.left, mid(y, row, ui.text_line_height())]);
        {
            let _paint = crate::paint_probe::role("form-label");
            crate::ui::kit::words::coloured(ui, t::LABEL, shown);
        }
        let field_top = y + (row - size::field()) * 0.5;
        ui.set_cursor_screen_pos([field_left, field_top]);
        let out = field(field_width);
        audit_form_row(ui, name, [self.left, y, self.right, y + row], name_width);
        if self.tools {
            ui.set_cursor_screen_pos([self.right - size::TOOL, mid(y, row, size::TOOL)]);
            tool();
        }
        end_at(ui, [x, y + row]);
        out
    }

    /// A bar tool that opens a pane of settings below it.
    pub(crate) fn popup(ui: &Ui, id: &str, draw: impl FnOnce()) {
        popup_under(ui, id, &Tool::new(id, Icon::Settings, "Preview settings", "Changes how the preview is shown").more(), draw);
    }
}

/// The same under any tool: a press on it opens the pane.
pub(crate) fn popup_under(ui: &Ui, id: &str, tool: &Tool<'_>, draw: impl FnOnce()) {
    let popup = format!("##{id}-settings");
    if tool.answer(ui).is_some() {
        menu::open_below(ui, &popup, false);
    }
    if ui.is_popup_open(&popup) {
        let width = 260.0_f32.min((ui.io().display_size()[0] - 2.0 * space::edge()).max(size::TOOL));
        crate::ui::kit::popup_anchor::next_popup_size([width, 0.0], [width, f32::MAX]);
    }
    if let Some(_popup) = menu::popup(ui, &popup) {
        draw();
    }
}

fn section_face(dl: &Paint, a: [f32; 2], b: [f32; 2], on: &Touch) {
    let _paint = crate::paint_probe::role("band");
    super::touch::band(dl, a, b, on.ease(t::BAND, t::SECTION_HOVER, t::SECTION_HOVER));
}

/// A category of an inspector: a band that folds what is under it.
/// `note` follows the title. Left and Right fold and open it.
pub(crate) fn band(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool) -> bool {
    band_with(ui, id, words, note, open, 0.0, || {})
}

/// A folding heading with its count beside the title and any tools in
/// the action column. Lists with actions also keep this space on plain bands.
pub(crate) fn band_with(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool, tools_w: f32, tools: impl FnOnce()) -> bool {
    band_as(ui, id, words, (note, note), open, tools_w, tools)
}

/// [`band`] whose tooltip says `more`, a line for each thing, which has no
/// room on the heading.
pub(crate) fn band_told(ui: &Ui, id: &str, words: &str, more: &str, open: &mut bool) -> bool {
    band_as(ui, id, words, ("", more), open, 0.0, || {})
}

fn band_as(ui: &Ui, id: &str, words: &str, (note, more): (&str, &str), open: &mut bool, tools_w: f32, tools: impl FnOnce()) -> bool {
    let rows = super::row::Rows::here(ui);
    if rows.is_none() {
        group_foot(ui);
    }
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let before = *open;
    if let Some(want) = crate::paint_probe::pose::anchor(id, words, [y, y + size::BAND], Some(before)) {
        *open = want;
    }
    let actions = tools_w.max(rows.unwrap_or_default().action_width());
    let grid = super::row::RowGrid::new(ui, x, w, 0, actions);
    let tip = Tip::new(words, "Folds and opens the category").note(more).key(Bound::Focused("Space"));
    let body = if tools_w > 0.0 { grid.action - x } else { w };
    let on = tight(ui, || touch(ui, &label(words, id), [body, size::BAND], &tip));
    let dl = theme::paint();
    section_face(&dl, [x, y], [x + w, y + size::BAND], &on);
    crate::paint_probe::structure("band", words, [x, y, x + w, y + size::BAND], &[]);
    if rows.is_some() {
        super::audit::row(ui, id, grid, y, size::BAND);
    }
    {
        let _paint = crate::paint_probe::role("band");
        let after = fold_head(ui, &dl, on.min, grid.value, size::BAND, words, *open) + space::icon();
        text(ui, &dl, after, y, size::BAND, grid.value - after, t::DIM, note);
    }
    on.ring(ui, &dl, false);
    let flipped = folded(ui, &on, open) || before != *open;
    if tools_w > 0.0 {
        ui.set_cursor_screen_pos([grid.action, mid(y, size::BAND, size::TOOL)]);
        tools();
        end_at(ui, [x, y + size::BAND]);
    }
    if rows.is_none() {
        if *open {
            end_at(ui, [x, y + size::BAND + space::GROUP]);
        }
        LAST_BAND.set((window_id(), ui.cursor_pos()[1]));
    }
    flipped
}

thread_local! {
    /// The window of the band drawn last, and where in it what follows starts.
    static LAST_BAND: std::cell::Cell<(u32, f32)> = const { std::cell::Cell::new((0, 0.0)) };
}

pub(super) fn window_id() -> u32 {
    // SAFETY: the current frame owns this window. Only copy its ID.
    unsafe { (*dear_imgui_rs::sys::igGetCurrentWindow()).ID }
}

/// Leave the foot clear only after a populated group.
fn group_foot(ui: &Ui) {
    let y = ui.cursor_pos()[1];
    if LAST_BAND.get() != (window_id(), y) && y > ui.cursor_start_pos()[1] {
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::edge()]);
    }
}

/// The room over a pane's first property, which no band leads.
fn group_head(ui: &Ui) {
    if ui.cursor_pos()[1] <= ui.cursor_start_pos()[1] {
        let [x, y] = ui.cursor_screen_pos();
        end_at(ui, [x, y + space::GROUP]);
    }
}

/// The arrow and the name of the head that was just touched. Answers where
/// the name ends.
fn fold_head(ui: &Ui, dl: &Paint, [x, y]: [f32; 2], right: f32, h: f32, words: &str, open: bool) -> f32 {
    let at = x + size::ICON + 2.0 * space::icon();
    let _font = crate::ui::kit::words::push_bold(ui);
    // Its whole name is in its tip.
    cut_to(words, &crate::ui::kit::words::fit(ui, words, right - at));
    let arrow = if open { Icon::Opened } else { Icon::Closed };
    icon::draw(ui, arrow, [x + space::icon(), mid(y, h, size::ICON)]);
    at + text(ui, dl, at, y, h, right - at, t::TEXT, words)
}

fn folded(ui: &Ui, on: &Touch, open: &mut bool) -> bool {
    let was = *open;
    let (right, left) = (on.key(ui, Key::RightArrow), on.key(ui, Key::LeftArrow));
    if on.clicked || drag::sprung(ui, on) && !was {
        *open = !was;
    } else if right || left {
        *open = right;
    }
    *open != was
}

/// How far a level of a form is set in, and its rail's width.
pub(crate) const RAIL: f32 = 8.0;
const RAIL_W: f32 = 3.0;
/// The room before a row's name, and the bar in it that marks a change.
pub(crate) const LEAD: f32 = 8.0;
const BAR_W: f32 = 2.0;

/// The colour of the `n`th of a form's outermost sections, where it has
/// several side by side: Object, then Unit, then Vehicle.
pub(crate) fn top_rail(n: usize) -> [f32; 4] {
    RAILS[n % RAILS.len()]
}

/// The colour of a level inside one of colour `outer`.
pub(crate) fn rail_in(outer: Option<[f32; 4]>) -> [f32; 4] {
    let next = outer.and_then(|o| RAILS.iter().position(|r| *r == o)).map_or(0, |n| n + 1);
    RAILS[next % RAILS.len()]
}

/// A section of the form being drawn, and where it lies on the screen.
#[derive(Clone, Debug, PartialEq)]
struct Section {
    words: String,
    depth: usize,
    ink: [f32; 4],
    top: f32,
    foot: f32,
    /// How far down the form it begins.
    at: f32,
}

#[derive(Default)]
struct Forms {
    /// It is a page's own form and not a tag's ([`page`]).
    page: bool,
    /// How deep the row being drawn is.
    depth: usize,
    /// The sections drawn so far, in order.
    sections: Vec<Section>,
    /// Each form's sections at its top, as it was drawn last.
    inside: Vec<(String, Vec<Section>)>,
    /// A form asked to scroll, and to where.
    go: Option<(String, f32)>,
}

thread_local! {
    static FORMS: RefCell<Forms> = RefCell::default();
}

fn on_page() -> bool {
    FORMS.with(|f| f.borrow().page)
}

pub(super) fn depth() -> usize {
    FORMS.with(|f| f.borrow().depth)
}

/// The sections, outer first, that the line `y` is in.
fn inside(sections: &[Section], y: f32) -> Vec<Section> {
    let mut chain: Vec<Section> = Vec::new();
    for s in sections.iter().filter(|s| s.top <= y && s.foot > y) {
        chain.truncate(s.depth);
        chain.push(s.clone());
    }
    chain
}

/// The form `id` goes back up to its first row the next time it is drawn.
pub(crate) fn to_top(id: &str) {
    FORMS.with(|f| f.borrow_mut().go = Some((id.to_owned(), 0.0)));
}

/// A tag's form in what is left of the window ([`framed`]), which scrolls.
pub(crate) fn form(ui: &Ui, id: &str, body: impl FnOnce()) {
    scroll(ui, &format!("##{id}"), [0.0, 0.0], || framed(ui, id, body));
}

/// A page's own settings in what is left of the window, which scrolls: bands
/// across it, with the names right-aligned beside one field column. A tag's
/// form ([`form`]) has rails and names at the left.
pub(crate) fn page(ui: &Ui, id: &str, body: impl FnOnce()) {
    let was = FORMS.with(|f| std::mem::replace(&mut f.borrow_mut().page, true));
    form(ui, id, body);
    FORMS.with(|f| f.borrow_mut().page = was);
}

/// Where a page's fields start, from the left of its rows: the name's room
/// and the space after it.
pub(crate) const PAGE_FIELD: f32 = 160.0;
const PAGE_ROW: f32 = 24.0;
/// The room over and under the rows of a page's section.
const PAGE_GROUP: f32 = 6.0;
/// The room beside a page's bands.
const PAGE_BAND: f32 = 4.0;

/// A tag's form in the window being drawn, which scrolls it: `body` draws
/// its sections and rows. Once a section's own header has scrolled off, it
/// stays at the form's top, and a press on it goes back up to it. The
/// rows stop short of the scrollbar.
pub(crate) fn framed(ui: &Ui, id: &str, body: impl FnOnce()) {
    FORMS.with(|f| {
        let mut f = f.borrow_mut();
        f.depth = 0;
        f.sections.clear();
    });
    if let Some((_, to)) = FORMS.with(|f| f.borrow_mut().go.take_if(|(of, _)| of == id)) {
        ui.set_scroll_y(to);
    }
    let right = {
        let _clear = super::pane::window::RightRoom::new(ui, space::edge());
        let right = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
        body();
        right
    };
    let end = ui.cursor_screen_pos();
    let [x, top] = ui.window_pos();
    let w = (right - x).max(1.0);
    let sections = FORMS.with(|f| std::mem::take(&mut f.borrow_mut().sections));
    let chain = inside(&sections, top + size::BLOCK);
    if let Some(last) = chain.last().filter(|s| s.top < top) {
        let words = chain.iter().map(|s| s.words.as_str()).collect::<Vec<_>>().join("  \u{203a}  ");
        let to = last.at;
        let ink = last.ink;
        ui.set_cursor_screen_pos([x, top]);
        let mut up = false;
        scroll(ui, &format!("##{id}-top"), [w, size::BLOCK], || {
            ui.set_cursor_screen_pos([x, top]);
            let tip = Tip::new(&last.words, "Goes back up to where the section begins");
            let on = tight(ui, || touch(ui, &label(&words, &format!("{id}-sticky")), [w, size::BLOCK], &tip));
            let dl = theme::paint();
            section_face(&dl, on.min, on.max, &on);
            fill(&dl, [on.min[0], on.max[1] - 1.0], on.max, t::LINE);
            fill(&dl, on.min, [on.min[0] + RAIL_W + 1.0, on.max[1]], ink);
            text(ui, &dl, on.min[0] + 12.0, on.min[1], size::BLOCK, w - 24.0, t::TEXT, &words);
            on.ring(ui, &dl, false);
            up = on.clicked;
        });
        end_at(ui, end);
        if up {
            ui.set_scroll_y(to.max(0.0));
        }
    }
    FORMS.with(|f| {
        let mut f = f.borrow_mut();
        f.inside.retain(|(of, _)| of != id);
        f.inside.push((id.to_owned(), chain));
    });
    drag::scroll_near_edge(ui);
}

/// Where form `id` is at its top, as crumbs after the tag's own name:
/// Warthog, Vehicle, Seats, warthog_d, each in its rail's colour. A press
/// scrolls the form back to it.
pub(crate) fn crumbs(ui: &Ui, id: &str, tag: &str, width: f32) {
    let chain = FORMS.with(|f| f.borrow().inside.iter().find(|(of, _)| of == id).map(|(_, c)| c.clone()).unwrap_or_default());
    let words: Vec<(&str, [f32; 4])> =
        std::iter::once((tag, t::TEXT)).chain(chain.iter().map(|s| (s.words.as_str(), s.ink))).collect();
    if let Some(hit) = crumb_row(ui, id, &words, None, width) {
        let to = hit.step.checked_sub(1).and_then(|n| chain.get(n)).map_or(0.0, |s| s.at);
        FORMS.with(|f| f.borrow_mut().go = Some((id.to_owned(), to)));
    }
}

/// What was done to a step of a [`crumb_row`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CrumbHit {
    pub step: usize,
    /// Where the step is, for a list that opens under it.
    pub at: Rect,
    /// Its menu was asked for, not the step itself.
    pub menu: bool,
}

/// Words that lead one into the next, the last being here, and what was
/// done to one. `menu` says what a right click on a step does, for its
/// tooltip; the menu key and Shift+F10 do it too. With `None` a step has
/// no menu.
pub(crate) fn crumb_row(ui: &Ui, id: &str, words: &[(&str, [f32; 4])], menu: Option<&str>, width: f32) -> Option<CrumbHit> {
    let [x, y] = ui.cursor_screen_pos();
    let dl = theme::paint();
    let mut at = x;
    let mut hit = None;
    let note = menu.map(|does| format!("Right click, the menu key or Shift+F10: {does}")).unwrap_or_default();
    let mut widths: Vec<f32> = words.iter().map(|(w, _)| (ui.calc_text_size(w)[0] + 2.0 * space::icon()).ceil()).collect();
    let gone = left_out(&widths, width);
    if let Some(first) = first_width(&widths, &gone, width) {
        widths[0] = first;
    }
    for (n, (word, ink)) in words.iter().enumerate() {
        let w = widths[n];
        if gone.contains(&n) {
            // One mark for them all: it goes to the last level left out.
            if n + 1 == gone.end {
                ui.set_cursor_screen_pos([at, y]);
                let all = words[gone.clone()].iter().map(|(w, _)| *w).collect::<Vec<_>>().join("  \u{203a}  ");
                let tip = Tip::new(&all, "The levels there is no room for; a press goes to the last of them");
                let on = tight(ui, || touch(ui, &label("\u{2026}", &format!("{id}-crumb-more")), [MORE_W - NEXT_W, size::BUTTON], &tip));
                fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
                text(ui, &dl, at + space::icon(), y, size::BUTTON, MORE_W, t::DIM, "\u{2026}");
                on.ring(ui, &dl, false);
                if on.clicked {
                    hit = Some(CrumbHit { step: n, at: Rect { min: on.min, max: on.max }, menu: false });
                }
                at += MORE_W - NEXT_W;
                icon::draw_at(ui, Icon::Closed, [at - 1.0, mid(y, size::BUTTON, 14.0)], 14.0, 0.7);
                at += NEXT_W;
            }
            continue;
        }
        let w = w.min((x + width - at).max(1.0));
        let here = n + 1 == words.len();
        ui.set_cursor_screen_pos([at, y]);
        let does = if here { "You are here" } else { "Goes to this level" };
        let on = tight(ui, || touch(ui, &label(word, &format!("{id}-crumb-{n}")), [w, size::BUTTON], &Tip::new(word, does).note(&note)));
        fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::LINE, t::BUTTON_PRESS));
        text(ui, &dl, at + space::icon(), y, size::BUTTON, w, if here { t::TEXT } else { *ink }, word);
        on.ring(ui, &dl, false);
        let asked = menu.is_some() && on.asks_menu(ui);
        if on.clicked || asked {
            hit = Some(CrumbHit { step: n, at: Rect { min: on.min, max: on.max }, menu: asked });
        }
        at += w;
        if !here {
            icon::draw_at(ui, Icon::Closed, [at - 1.0, mid(y, size::BUTTON, 14.0)], 14.0, 0.7);
            at += NEXT_W;
        }
    }
    end_at(ui, [x, y + size::BUTTON]);
    hit
}

/// The arrow between two crumbs, and the mark for those with no room.
const NEXT_W: f32 = 12.0;
const MORE_W: f32 = 32.0;

/// The crumbs of `widths` left out of `room`: from the second on, as few as
/// let the first and the last ones stand.
fn left_out(widths: &[f32], room: f32) -> std::ops::Range<usize> {
    let whole: f32 = widths.iter().sum::<f32>() + NEXT_W * widths.len().saturating_sub(1) as f32;
    if whole <= room || widths.len() < 3 {
        return 0..0;
    }
    let mut left = whole + MORE_W;
    let mut to = 1;
    while to + 1 < widths.len() && left > room {
        left -= widths[to] + NEXT_W;
        to += 1;
    }
    1..to
}

/// The least the first crumb is cut to.
const LEAST_W: f32 = 28.0;

/// How wide the first crumb is where the rest of them, with `gone` left
/// out, do not fit `room` beside it: it gives way to the last one, which
/// says where this is. `None` when it stays as it is.
fn first_width(widths: &[f32], gone: &std::ops::Range<usize>, room: f32) -> Option<f32> {
    let standing = widths.len() - gone.len();
    if standing < 2 {
        return None;
    }
    let words: f32 = widths.iter().enumerate().filter(|(n, _)| !gone.contains(n)).map(|(_, w)| w).sum();
    let between = NEXT_W * (standing - 1) as f32 + if gone.is_empty() { 0.0 } else { MORE_W };
    let over = words + between - room;
    (over > 0.0 && widths[0] > LEAST_W).then(|| (widths[0] - over).max(LEAST_W))
}

/// A section of a form: its header folds it, Left and Right too, and
/// `body` draws what is in it beside its rail. `note` is a count after its
/// name.
pub(crate) fn section(ui: &Ui, id: &str, words: &str, note: &str, open: &mut bool, body: impl FnOnce()) {
    Head { id, words, note, ..Head::default() }.show(ui, open, |_| (), || (), body);
}

/// How wide a section is in the form being drawn: up to the form's right
/// edge, however deep in it.
pub(super) fn section_width(ui: &Ui) -> f32 {
    ui.content_region_avail()[0].max(120.0)
}

/// A section's header.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Head<'a> {
    pub id: &'a str,
    pub words: &'a str,
    /// A count after its name.
    pub note: &'a str,
    /// Its rail's colour; the next after the one it is inside when `None`.
    pub ink: Option<[f32; 4]>,
    /// The page's own row cursor is on it.
    pub here: bool,
    /// The room its tools take at its right.
    pub tools_w: f32,
}

impl Head<'_> {
    /// Draw the section: `on` runs with the header's part the last item (a
    /// menu, a drop), `tools` in the last [`Head::tools_w`] points of the
    /// header, `body` under it while it is open.
    pub(crate) fn show(&self, ui: &Ui, open: &mut bool, on_head: impl FnOnce(&Touch), tools: impl FnOnce(), body: impl FnOnce()) {
        section_with(ui, self, None, open, on_head, tools, body);
    }

    /// The entry belongs to the same section. Its name stays in the path
    /// without adding a second fold or another level of indentation.
    pub(super) fn list(&self, ui: &Ui, entry: &str, open: &mut bool, on_head: impl FnOnce(&Touch), tools: impl FnOnce(), body: impl FnOnce()) {
        section_with(ui, self, Some(entry), open, on_head, tools, body);
    }
}

#[allow(clippy::too_many_arguments)]
fn section_with(
    ui: &Ui,
    head: &Head<'_>,
    entry: Option<&str>,
    open: &mut bool,
    on_head: impl FnOnce(&Touch),
    tools: impl FnOnce(),
    body: impl FnOnce(),
) {
    let [left, y] = ui.cursor_screen_pos();
    let page = on_page() && entry.is_none();
    let beside = if page { PAGE_BAND } else { 0.0 };
    let x = left + beside;
    let Head { id, words, note, tools_w, .. } = *head;
    let empty = entry == Some("");
    let state = (!empty).then_some(*open);
    if let Some(want) = crate::paint_probe::pose::anchor(id, words, [y, y + size::BLOCK], state) {
        *open = want;
    }
    let deep = depth();
    let w = if entry.is_some() { ui.content_region_avail()[0].max(1.0) } else { (section_width(ui) - 2.0 * beside).max(1.0) };
    let outer = || FORMS.with(|f| f.borrow().sections.iter().rev().find(|s| s.depth < deep).map(|s| s.ink));
    let ink = head.ink.unwrap_or_else(|| rail_in(outer()));
    let dl = theme::paint();
    let tip = if empty {
        Tip::new(words, "This list has no entries").only_says()
    } else {
        Tip::new(words, "Folds and opens the section").key(Bound::Focused("Space")).note(note)
    };
    if page {
        ui.set_cursor_screen_pos([x, y]);
    }
    let on = tight(ui, || touch(ui, &label(words, id), [(w - tools_w).max(1.0), size::BLOCK], &tip));
    section_face(&dl, [x, y], [x + w, y + size::BLOCK], &on);
    crate::paint_probe::structure("band", words, [x, y, x + w, y + size::BLOCK], &[]);
    let railed = !on_page() || entry.is_some();
    if railed {
        fill(&dl, [x, y], [x + RAIL_W + 1.0, y + size::BLOCK], ink);
    }
    {
        let _paint = crate::paint_probe::role("band");
        if empty {
            let _font = super::words::push_bold(ui);
            text(ui, &dl, x + LEAD, y, size::BLOCK, on.max[0] - x - LEAD, t::TEXT, words);
        } else {
            let after = fold_head(ui, &dl, on.min, on.max[0], size::BLOCK, words, *open) + space::icon();
            if entry.is_none() {
                text(ui, &dl, after, y, size::BLOCK, on.max[0] - after, t::DIM, note);
            }
        }
    }
    finish(ui, &dl, [x, y], [x + w, y + size::BLOCK], on.focused || head.here, false);
    if empty {
        *open = false;
    } else {
        folded(ui, &on, open);
    }
    on_head(&on);
    if tools_w > 0.0 {
        ui.set_cursor_screen_pos([x + w - tools_w, mid(y, size::BLOCK, size::field())]);
        tools();
    }
    let over = if page { PAGE_GROUP } else { space::GROUP };
    end_at(ui, [left, y + size::BLOCK + if *open { over } else { 0.0 }]);
    let at = FORMS.with(|f| {
        let mut f = f.borrow_mut();
        let words = match entry {
            Some(name) if !name.is_empty() => format!("{words}  ›  {name}"),
            _ => words.to_owned(),
        };
        f.sections.push(Section { words, depth: deep, ink, top: y, foot: y + size::BLOCK, at: y - ui.window_pos()[1] + ui.scroll_y() });
        f.sections.len() - 1
    });
    if *open {
        FORMS.with(|f| f.borrow_mut().depth += 1);
        // Told to indent by nothing, ImGui indents by its own step.
        if railed {
            ui.indent_by(RAIL);
        }
        body();
        if railed {
            ui.unindent_by(RAIL);
        }
        FORMS.with(|f| f.borrow_mut().depth = deep);
        let foot = ui.cursor_screen_pos()[1];
        if railed {
            fill(&dl, [x, y + size::BLOCK], [x + RAIL_W, foot], ink);
        }
        if entry.is_some() {
            super::touch::line(&dl, [x, y], [x + w, foot], t::FIELD_LINE);
        }
        FORMS.with(|f| {
            if let Some(s) = f.borrow_mut().sections.get_mut(at) {
                s.foot = foot;
            }
        });
        end_at(ui, [left, foot + if page { PAGE_GROUP } else { space::edge() }]);
        crate::paint_probe::form_group(words, [x, y, x + w, foot], y + size::BLOCK, ui.cursor_screen_pos()[1]);
    } else if !railed {
        end_at(ui, [left, y + size::BLOCK]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_columns_keep_the_same_value_edge_at_each_depth() {
        assert_eq!(size::LABEL_W + space::tab(), 108.0);
        assert_eq!(PROPERTY_TRAIL, 16.0);
        assert_eq!((size::form_row(), size::form_field(), BAR_W), (22.0, 1.0, 2.0));
        for n in 0..4 {
            let inset = n as f32 * RAIL;
            let (label, value) = form_columns(648.0 - inset, n);
            assert_eq!(label + inset, 208.0);
            assert_eq!(value, 440.0);
        }
        assert_eq!(form_columns(500.0, 0), (208.0, 292.0));
    }

    #[test]
    fn a_property_s_name_column_grows_for_long_names_and_leaves_the_field_a_place() {
        assert_eq!(property_label(304.0, 0.0), 108.0);
        assert_eq!(property_label(304.0, 60.0), 108.0, "short ones stand as everywhere");
        assert_eq!(property_label(304.0, 140.0), 148.0);
        assert_eq!(property_label(304.0, 900.0), name_room(288.0));
    }

    #[test]
    fn a_line_is_inside_each_section_around_it() {
        let s = |words: &str, depth, top, foot| Section { words: words.into(), depth, ink: top_rail(depth), top, foot, at: top };
        let all = [
            s("Object", 0, 0.0, 100.0),
            s("Vehicle", 0, 100.0, 400.0),
            s("Seats", 1, 150.0, 300.0),
            s("Driver", 2, 180.0, 250.0),
            s("Suspension", 1, 300.0, 390.0),
        ];
        let at = |y| inside(&all, y).into_iter().map(|s| s.words).collect::<Vec<_>>();
        assert_eq!(at(50.0), ["Object"]);
        assert_eq!(at(200.0), ["Vehicle", "Seats", "Driver"]);
        assert_eq!(at(320.0), ["Vehicle", "Suspension"]);
        assert!(at(500.0).is_empty());
    }

    #[test]
    fn a_rail_never_matches_the_one_it_is_in() {
        for n in 0..RAILS.len() {
            assert_ne!(rail_in(Some(top_rail(n))), top_rail(n));
        }
    }

    #[test]
    fn crumbs_leave_out_the_middle() {
        let widths = [60.0, 60.0, 60.0, 60.0];
        assert!(left_out(&widths, 280.0).is_empty());
        assert_eq!(left_out(&widths, 250.0), 1..2);
        assert_eq!(left_out(&widths, 10.0), 1..3, "where it is stays");
        assert!(left_out(&widths[..2], 10.0).is_empty());
    }

    #[test]
    fn the_first_crumb_gives_way_to_the_last() {
        let widths = [90.0, 60.0, 60.0];
        assert_eq!(first_width(&widths, &(0..0), 234.0), None, "all of it fits");
        let gone = left_out(&widths, 180.0);
        assert_eq!(gone, 1..2);
        assert_eq!(first_width(&widths, &gone, 180.0), Some(76.0));
        assert_eq!(first_width(&widths, &gone, 40.0), Some(LEAST_W));
        assert_eq!(first_width(&[90.0], &(0..0), 40.0), None, "alone, it is where this is");
    }
}

#[cfg(all(test, feature = "native"))]
mod trail_tests {
    use dear_imgui_rs::Condition;

    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};

    /// How tall a row with these words after its field is, in a form `wide`.
    fn tall(h: &mut Headless, wide: f32, row: Property<'_>) -> f32 {
        let mut tall = 0.0;
        h.draw(|ui| {
            ui.window("##form-trail").size([wide, 300.0], Condition::Always).build(|| {
                let top = ui.cursor_screen_pos()[1];
                row.form(ui, |w, _| ui.dummy([w, size::field()]));
                tall = ui.cursor_screen_pos()[1] - top;
            });
        }).unwrap();
        tall
    }

    #[test]
    fn words_after_a_field_go_under_it_where_they_do_not_fit() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([1600.0, 800.0], 1.0) else { return };
        let plain = Property { id: "trail", tip: Tip::new("Scope", "Where edits go"), ..Property::default() };
        let note = Property { note: "Edits go into the open draft. Nothing is saved until you save it yourself.", ..plain };
        let was = Property { change: Change::Level, was: "7.65", ..plain };
        let one = tall(&mut h, 1500.0, plain);
        assert_eq!(tall(&mut h, 1500.0, note), one, "beside the field where there is room");
        assert_eq!(tall(&mut h, 1500.0, was), one);
        assert!(tall(&mut h, 560.0, note) > one, "whole, under the field, where there is not");
        assert!(tall(&mut h, 460.0, was) > one);
    }

    #[test]
    fn what_a_value_is_everywhere_else_is_said_shorter_before_it_is_cut() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        h.draw(|ui| {
            let row = Property { change: Change::Level, was: "7.65", ..Property::default() };
            let shorter = ui.calc_text_size("7.65 elsewhere")[0].ceil();
            assert_eq!(row.was_words(ui, 500.0).unwrap().1, "7.65 everywhere else");
            assert_eq!(row.was_words(ui, shorter).unwrap().1, "7.65 elsewhere");
            assert!(row.trail_fits(ui, shorter) && !row.trail_fits(ui, shorter - 4.0));
        }).unwrap();
    }
}
