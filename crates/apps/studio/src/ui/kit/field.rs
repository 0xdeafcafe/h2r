//! Values: a combo, a text box, a search box, a number, a vector, a
//! colour, a slider, a reference to a tag and a string id. Each is
//! [`size::FIELD`] tall and fills the width it is given.

use std::cell::Cell;

use dear_imgui_rs::{InputTextCallback, InputTextCallbackHandler, Key, MouseCursor, StyleColor, TextCallbackData, Ui};

use super::button::{Button, Tool};
use super::drag::{self, Cargo, Carried};
use super::icon::{self, Icon};
use super::menu::{self, MenuRow};
use super::tips::{self, Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, label, left_out, line, mid, over, scroll, text, touch};
use crate::theme::{self, Pose};
use crate::ui::controls;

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

/// A field's fill and its edge.
fn well(on: &Touch, change: Change) -> ([f32; 4], [f32; 4]) {
    (on.ease(t::FIELD, t::FIELD_HOVER, t::FIELD), change.edge())
}

/// Dear ImGui's own frame drawn clear: the box under it is the kit's.
fn bare<T>(draw: impl FnOnce() -> T) -> T {
    let _boxed = theme::boxed();
    const FRAME: [StyleColor; 4] = [StyleColor::FrameBg, StyleColor::FrameBgHovered, StyleColor::FrameBgActive, StyleColor::Border];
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
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::FIELD];
        let dl = theme::paint();
        fill(&dl, [x, y], max, if over(ui, [x, y], max) { t::FIELD_HOVER } else { t::FIELD });
        if let Some(along) = self.along {
            let end = x + self.width * along.clamp(0.0, 1.0);
            fill(&dl, [x, y], [end, max[1]], t::VALUE);
            fill(&dl, [end - 1.0, y], [end, max[1]], t::ACCENT);
        }
        let mut lead = 0.0;
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x + space::FIELD, mid(y, size::FIELD, 14.0)], 14.0, 1.0);
            lead = 14.0 + space::ICON;
        }
        if lead > 0.0 {
            ui.set_cursor_screen_pos([x + lead, y]);
        }
        let out = bare(|| draw((self.width - lead).max(1.0)));
        tips::offer(ui, &self.tip, [x, y], max);
        if let Some(ink) = self.axis {
            fill(&dl, [x, y], [x + theme::AXIS_EDGE, max[1]], ink);
        }
        line(&dl, [x, y], max, self.change.edge());
        finish(ui, &dl, [x, y], max, item_focused(ui), false);
        out
    }
}

/// The text of a [`Boxed`], `width` wide. Whether Return stored it: the
/// page reads the item for every other way out.
pub(crate) fn typed(ui: &Ui, id: &str, value: &mut String, hint: &str, width: f32) -> bool {
    theme::push_colour(StyleColor::TextDisabled, t::DIM);
    theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [space::FIELD, ((size::FIELD - theme::FONT_SIZE) * 0.5).max(0.0)]);
    ui.set_next_item_width(width);
    let entered = ui.input_text(id, value).auto_select_all(true).hint(hint).enter_returns_true(true).build();
    theme::pop_vars(1);
    theme::pop_colours(1);
    entered
}

/// Whether the item just drawn has the keyboard: typed in, or ringed.
fn item_focused(ui: &Ui) -> bool {
    match theme::posed() {
        Some(p) => p == Pose::Focused,
        None => ui.is_item_active() || theme::keyboard_focus(ui),
    }
}

/// A value picked from a list.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Combo<'a> {
    id: &'a str,
    tip: Tip<'a>,
    shown: &'a str,
    icon: Option<Icon>,
    width: f32,
    bar: bool,
    cell: bool,
    change: Change,
    open: bool,
    ink: [f32; 4],
    off: Option<&'a str>,
}

/// A list longer than this has a search at its top.
const LONG: usize = 14;

impl<'a> Combo<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, shown: &'a str, width: f32) -> Self {
        Self { id, tip, shown, width, bar: false, cell: false, icon: None, change: Change::None, open: false, ink: t::TEXT, off: None }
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

    pub(crate) fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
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

    fn face(&self, ui: &Ui) -> Touch {
        let _off = theme::off(ui, self.off);
        let h = if self.cell { size::ROW } else { size::FIELD };
        let part = || touch(ui, &label(self.shown, self.id), [self.width, h], &self.tip);
        let on = if self.bar { super::bar::centred(ui, h, part) } else { part() };
        let dl = theme::paint();
        if self.cell {
            fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        } else {
            let (face, edge) = well(&on, self.change);
            fill(&dl, on.min, on.max, face);
            line(&dl, on.min, on.max, edge);
        }
        let mut x = on.min[0] + space::FIELD;
        let side = 14.0;
        let y = mid(on.min[1], h, side);
        if let Some(icon) = self.icon {
            icon::draw_at(ui, icon, [x, y], side, 1.0);
            x += side + space::ICON;
        }
        let arrow = on.max[0] - 16.0;
        text(ui, &dl, x, on.min[1], h, arrow - x, self.ink, self.shown);
        icon::draw_at(ui, Icon::Down, [arrow, y], side, 1.0);
        on.ring(ui, &dl, false);
        on
    }

    /// Its list drawn by the caller, as [`MenuRow`]s: groups, rules and
    /// menus of their own.
    pub(crate) fn list(&self, ui: &Ui, rows: impl FnOnce()) {
        let at = self.face(ui);
        let list = format!("##{}-list", self.id);
        let asked = at.pressed || self.open || (at.clicked && at.focused) || at.key(ui, Key::DownArrow);
        if self.off.is_none() && asked && !ui.is_popup_open(&list) {
            menu::open_below(ui, &list, at.pressed);
        }
        if let Some(_list) = menu::popup(ui, &list) {
            rows();
        }
    }

    /// Pick one of `options`. The list opens with the choice in effect
    /// under the pointer, a press dragged into it picks where it is let
    /// go, the arrows step the choice, and letters jump to a name. A long
    /// list opens under the field with a search. `on` past the end is no
    /// choice in effect.
    pub(crate) fn choose(&self, ui: &Ui, options: &[&str], on: usize) -> Option<usize> {
        let at = self.face(ui);
        let list = format!("##{}-list", self.id);
        let field = controls::popup_anchor::Rect { min: at.min, max: at.max };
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
        let mut picked = (step != 0 && stepped != on).then_some(stepped);
        if at.focused && theme::posed().is_none() && !ui.is_popup_open(&list) {
            picked = picked.or_else(|| super::keys::jump(ui, options.iter().copied(), Some(on)));
        }
        if long {
            return self.found(ui, &list, options, on).or(picked).filter(|_| self.off.is_none());
        }
        if let Some(_list) = menu::popup_over(ui, &list, field, on, options.len()) {
            for (n, words) in options.iter().enumerate() {
                if MenuRow::new(&format!("{}-{n}", self.id), words).radio(n == on).show(ui) {
                    picked = Some(n);
                }
            }
        }
        picked.filter(|_| self.off.is_none())
    }

    /// The open list of many choices, those with the words typed. Return
    /// picks the first.
    fn found(&self, ui: &Ui, list: &str, options: &[&str], on: usize) -> Option<usize> {
        let _list = menu::popup(ui, list)?;
        let w = self.width.max(200.0);
        let (mut typed, _) = TYPED.take().unwrap_or_default();
        let opening = ui.is_window_appearing();
        if opening {
            ui.set_keyboard_focus_here();
        }
        search(ui, &format!("{}-find", self.id), Tip::new("Find a choice", "Shows only the choices with these words"), "Find a choice", &mut typed, w);
        let enter = !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let hits: Vec<usize> =
            (0..options.len()).filter(|n| typed.trim().is_empty() || super::find::fits(options[*n], typed.trim()).is_some()).collect();
        let mut picked = None;
        let h = hits.len().clamp(1, 16) as f32 * size::MENU_ROW;
        scroll(ui, &format!("##{}-found", self.id), [w, h], || {
            if hits.is_empty() {
                note(ui, "None by that name");
            }
            for (at, n) in hits.iter().enumerate() {
                let row = MenuRow::new(&format!("{}-{n}", self.id), options[*n]).radio(*n == on).show(ui);
                if opening && *n == on {
                    ui.set_scroll_here_y(0.5);
                }
                if row || (enter && at == 0 && !typed.trim().is_empty()) {
                    picked = Some(*n);
                }
            }
        });
        if picked.is_some() {
            ui.close_current_popup();
        }
        TYPED.set(Some((typed, false)));
        picked
    }
}

/// A line of text.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TextField<'a> {
    id: &'a str,
    tip: Tip<'a>,
    hint: &'a str,
    width: f32,
    secret: bool,
    change: Change,
    off: Option<&'a str>,
}

impl<'a> TextField<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, hint: &'a str, width: f32) -> Self {
        Self { id, tip, hint, width, secret: false, change: Change::None, off: None }
    }

    /// What is typed shows as dots.
    pub(crate) fn secret(mut self) -> Self {
        self.secret = true;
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

    /// Whether the text changed.
    pub(crate) fn show(&self, ui: &Ui, value: &mut String) -> bool {
        let _off = theme::off(ui, self.off);
        let look = Input { id: self.id, tip: self.tip, hint: self.hint, width: self.width, height: size::FIELD, trail: 0.0, secret: self.secret, change: self.change };
        input(ui, &look, value)
    }
}

/// The text box every field that is typed in shares. `trail` is kept
/// clear at its right.
struct Input<'a> {
    id: &'a str,
    tip: Tip<'a>,
    hint: &'a str,
    width: f32,
    height: f32,
    trail: f32,
    secret: bool,
    change: Change,
}

fn input(ui: &Ui, look: &Input<'_>, value: &mut String) -> bool {
    if left_out(ui, [look.width, look.height]).is_some() {
        return false;
    }
    let [x, y] = ui.cursor_screen_pos();
    let max = [x + look.width, y + look.height];
    let dl = theme::paint();
    fill(&dl, [x, y], max, if over(ui, [x, y], max) { t::FIELD_HOVER } else { t::FIELD });
    let pad = ((look.height - theme::FONT_SIZE) * 0.5).max(0.0);
    theme::push_colour(StyleColor::TextDisabled, t::DIM);
    theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [space::FIELD, pad]);
    ui.set_next_item_width((look.width - look.trail).max(1.0));
    let typed = bare(|| ui.input_text(format!("##{}", look.id), value).hint(look.hint).password(look.secret).build());
    theme::pop_vars(1);
    theme::pop_colours(1);
    tips::offer(ui, &look.tip, [x, y], max);
    line(&dl, [x, y], max, look.change.edge());
    finish(ui, &dl, [x, y], max, item_focused(ui), false);
    typed
}

/// A box for more than one line of text. Whether the text changed.
pub(crate) fn area(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut String, size: [f32; 2]) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let max = [x + size[0], y + size[1]];
    let dl = theme::paint();
    fill(&dl, [x, y], max, if over(ui, [x, y], max) { t::FIELD_HOVER } else { t::FIELD });
    theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [space::FIELD, space::FIELD]);
    let typed = bare(|| ui.input_text_multiline(format!("##{id}"), value, size).build());
    theme::pop_vars(1);
    tips::offer(ui, &tip, [x, y], max);
    line(&dl, [x, y], max, t::FIELD_LINE);
    finish(ui, &dl, [x, y], max, item_focused(ui), false);
    typed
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
    }
}

/// Text typed straight onto a bar, with no box of its own: the command
/// pane's search. `caret` puts the caret at the end, once, when it is next
/// typed in. Whether it changed, and whether it is typed in.
pub(super) fn line_edit(ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, value: &mut String, caret: &mut bool, [w, h]: [f32; 2]) -> (bool, bool) {
    let [x, y] = ui.cursor_screen_pos();
    theme::push_colour(StyleColor::TextDisabled, t::DIM);
    theme::push_padding(dear_imgui_rs::sys::ImGuiStyleVar_FramePadding, [0.0, ((h - theme::FONT_SIZE) * 0.5).max(0.0)]);
    ui.set_next_item_width(w.max(1.0));
    let typed = bare(|| {
        ui.input_text(format!("##{id}"), value).hint(hint).callback(CaretEnd(caret)).callback_flags(InputTextCallback::ALWAYS).build()
    });
    theme::pop_vars(1);
    theme::pop_colours(1);
    let typing = ui.is_item_active();
    tips::offer(ui, &tip, [x, y], [x + w, y + h]);
    (typed, typing)
}

/// A search box: its glass at the right, a cross in its place once it
/// holds something. Escape clears it.
pub(crate) fn search(ui: &Ui, id: &str, tip: Tip<'_>, hint: &str, value: &mut String, width: f32) -> bool {
    let at = ui.cursor_screen_pos();
    let look = Input { id, tip, hint, width, height: size::SEARCH, trail: size::SEARCH, secret: false, change: Change::None };
    let mut changed = input(ui, &look, value);
    // Escape lets go of the box in the frame it is pressed, with the words
    // that were there when it was gone into.
    if (ui.is_item_active() || ui.is_item_deactivated()) && ui.is_key_pressed(Key::Escape) && !value.is_empty() {
        value.clear();
        changed = true;
    }
    let button = [mid(at[0] + width - size::SEARCH, size::SEARCH, size::FIELD), mid(at[1], size::SEARCH, size::FIELD)];
    if value.is_empty() {
        icon::draw_at(ui, Icon::Search, button.map(|v| mid(v, size::FIELD, 14.0)), 14.0, 1.0);
    } else {
        ui.set_cursor_screen_pos(button);
        if Tool::new(&format!("{id}-clear"), Icon::Close, "Clear", "Empties the search").key(Bound::Own("Esc")).side(size::FIELD).show(ui) {
            value.clear();
            changed = true;
        }
    }
    ui.set_cursor_screen_pos(at);
    ui.dummy([width, size::SEARCH]);
    changed
}

/// What a field says that stands for several things with values of their own.
pub(crate) const DIFFER: &str = "differ";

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
    unit: &'a str,
    ends: Option<[f32; 2]>,
    differs: bool,
    change: Change,
    off: Option<&'a str>,
}

impl<'a> Number<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, width: f32) -> Self {
        Self { id, tip, width, speed: 0.05, decimals: 2, unit: "", ends: None, differs: false, change: Change::None, off: None }
    }

    /// What a point of drag adds, and the places it shows.
    pub(crate) fn step(mut self, speed: f32, decimals: usize) -> Self {
        (self.speed, self.decimals) = (speed, decimals);
        self
    }

    /// Its unit in words: `world units`, `° a second`.
    pub(crate) fn unit(mut self, unit: &'a str) -> Self {
        self.unit = unit;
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

    pub(crate) fn show(&self, ui: &Ui, value: &mut f32) -> bool {
        if left_out(ui, [self.width, size::FIELD]).is_some() {
            return false;
        }
        let _off = theme::off(ui, self.off);
        let _size = theme::density(ui, theme::Density::Compact);
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::FIELD];
        let dl = theme::paint();
        fill(&dl, [x, y], max, if over(ui, [x, y], max) { t::FIELD_HOVER } else { t::FIELD });
        if let Some([lo, hi]) = self.ends.filter(|_| !self.differs) {
            let end = x + self.width * theme::bar_fraction(*value, lo, hi);
            fill(&dl, [x, y], [end, max[1]], t::VALUE);
            fill(&dl, [end - 1.0, y], [end, max[1]], t::ACCENT);
        }
        // A hair off the first one's own, so that typing that very number is
        // a change too: it is one for the others.
        let mut now = if self.differs { value.next_up() } else { *value };
        let says = self.differs.then_some(DIFFER);
        let mut moved = bare(|| theme::number_f32_shown(ui, &format!("##{}", self.id), &mut now, self.width, self.speed, self.decimals, says));
        if moved {
            *value = now;
        }
        if let Some([lo, hi]) = self.ends.filter(|_| moved) {
            *value = value.clamp(lo, hi);
            moved = true;
        }
        tips::offer(ui, &self.tip, [x, y], max);
        let focused = item_focused(ui);
        let unit_w = ui.calc_text_size(self.unit)[0];
        if !focused && self.width > unit_w + 48.0 {
            text(ui, &dl, max[0] - unit_w - space::FIELD, y, size::FIELD, unit_w + 1.0, t::DIM, self.unit);
        }
        line(&dl, [x, y], max, self.change.edge());
        finish(ui, &dl, [x, y], max, focused, false);
        moved
    }
}

/// What was done to a [`Vector`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct VectorHit {
    pub changed: bool,
    /// Steer was pressed: the 3D view takes the pointer and turns it,
    /// Return keeps it and Escape puts it back ([`super::bar::steer_note`]).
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
        const GAP: f32 = 4.0;
        const AXIS: [&str; 4] = ["X", "Y", "Z", "W"];
        let id = format!("{}-steer", self.id);
        let steer = Button::new(&id, "Steer in 3D", "Takes over the 3D view to turn it there: Return keeps it, Escape goes back")
            .icon(Icon::Steer)
            .beside_field()
            .off(self.off);
        let steer_w = if self.steers { steer.natural(ui) + GAP } else { 0.0 };
        let n = value.len().max(1) as f32;
        let each = ((self.width - steer_w - GAP * (n - 1.0)) / n).max(1.0);
        let mut hit = VectorHit::default();
        for (i, v) in value.iter_mut().enumerate() {
            if i > 0 {
                ui.same_line_with_spacing(0.0, GAP);
            }
            let axis = AXIS[i.min(3)];
            let name = format!("{} {axis}", self.tip.name);
            let tip = Tip { name: &name, ..self.tip };
            let at = ui.cursor_screen_pos();
            hit.changed |= Number::new(&format!("{}-{i}", self.id), tip, each)
                .step(self.speed, self.decimals)
                .unit(self.unit)
                .change(self.change)
                .off(self.off)
                .show(ui, v);
            fill(&theme::paint(), at, [at[0] + theme::AXIS_EDGE, at[1] + size::FIELD], theme::AXES[i.min(3)]);
        }
        if self.steers {
            ui.same_line_with_spacing(0.0, GAP);
            hit.steer = steer.show(ui);
        }
        hit
    }

    /// A drag along the vector's label moves every axis alike.
    pub(crate) fn drag_all(&self, ui: &Ui, on: &Touch, value: &mut [f32]) -> bool {
        if !on.held || self.off.is_some() || theme::posed().is_some() {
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

/// A colour: a swatch that opens the picker beside it, and its hex to
/// type. A swatch dragged onto another copies its colour.
pub(crate) fn colour(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut [f32; 3], width: f32, change: Change, off: Option<&str>) -> bool {
    let _off = theme::off(ui, off);
    let mut moved = false;
    let on = touch(ui, &format!("##{id}-swatch"), [size::FIELD * 1.6, size::FIELD], &tip);
    let dl = theme::paint();
    let [r, g, b] = *value;
    fill(&dl, on.min, on.max, [r, g, b, 1.0]);
    line(&dl, on.min, on.max, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
    on.ring(ui, &dl, false);
    let bytes = value.map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8);
    let mut hex = format!("#{:02X}{:02X}{:02X}", bytes[0], bytes[1], bytes[2]);
    drag::carry(ui, &on, || Carried { what: Cargo::Colour(*value), name: hex.clone(), icon: Icon::Colour, picture: None, count: 1 });
    let list = format!("##{id}-picker");
    if on.clicked && off.is_none() {
        menu::open_below(ui, &list, false);
    }
    if let Some(_picker) = menu::popup(ui, &list) {
        moved |= ui.color_picker3("##picker", value);
    }
    if off.is_none()
        && let Some(Carried { what: Cargo::Colour(c), .. }) =
            drag::land(ui, on.min, on.max, |c| matches!(c.what, Cargo::Colour(_)).then(|| Ok("Copy the colour here".into())))
    {
        *value = c;
        moved = true;
    }
    ui.same_line_with_spacing(0.0, space::ICON);
    let hex_id = format!("{id}-hex");
    let name = format!("{} as hex", tip.name);
    let hex_tip = Tip::new(&name, "Type it as #RRGGBB");
    let w = (width - size::FIELD * 1.6 - space::ICON).max(1.0);
    let look = Input { id: &hex_id, tip: hex_tip, hint: "#RRGGBB", width: w, height: size::FIELD, trail: 0.0, secret: false, change };
    if input(ui, &look, &mut hex) && let Some(typed) = parse_hex(&hex) {
        *value = typed;
        moved = true;
    }
    moved
}

/// `#RRGGBB`, with or without its mark.
fn parse_hex(words: &str) -> Option<[f32; 3]> {
    let digits = words.trim().trim_start_matches('#');
    if digits.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(digits, 16).ok()?;
    Some([16, 8, 0].map(|shift| ((n >> shift) & 0xff) as f32 / 255.0))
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

impl Slider<'_> {
    pub(crate) fn show(&self, ui: &Ui, value: &mut f32) -> bool {
        let [lo, hi] = self.ends;
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &format!("##{}", self.id), [self.width, size::FIELD], &self.tip);
        let was = *value;
        let words = |v: f32| format!("{v:.*}{}", self.decimals, self.unit);
        let number_w = ui.calc_text_size(words(lo))[0].max(ui.calc_text_size(words(hi))[0]).ceil() + space::FIELD;
        let (left, right) = (on.min[0] + 5.0, on.max[0] - number_w - 7.0);
        if theme::posed().is_none() && self.off.is_none() {
            if on.held {
                let along = ((ui.io().mouse_pos()[0] - left) / (right - left).max(1.0)).clamp(0.0, 1.0);
                *value = lo + (hi - lo) * along;
            }
            if on.hovered && ui.is_mouse_double_clicked(dear_imgui_rs::MouseButton::Left) {
                *value = self.usual;
            }
            let step = (hi - lo) / 100.0 * if ui.io().key_shift() { 10.0 } else { 1.0 };
            for (key, by) in [(Key::RightArrow, step), (Key::LeftArrow, -step), (Key::Home, lo - hi), (Key::End, hi - lo)] {
                if on.key(ui, key) {
                    *value = (*value + by).clamp(lo.min(hi), hi.max(lo));
                }
            }
        }
        let dl = theme::paint();
        let mid = on.min[1] + size::FIELD * 0.5;
        let at = left + (right - left) * theme::bar_fraction(*value, lo, hi);
        fill(&dl, [left, mid - 1.0], [right, mid + 1.0], t::BUTTON_LINE);
        fill(&dl, [left, mid - 1.0], [at, mid + 1.0], t::ACCENT);
        fill(&dl, [at - 3.0, mid - 7.0], [at + 3.0, mid + 7.0], on.ease(t::LABEL, t::ACCENT_HOVER, t::ACCENT));
        text(ui, &dl, on.max[0] - number_w, on.min[1], size::FIELD, number_w, t::LABEL, &words(*value));
        on.ring(ui, &dl, false);
        *value != was
    }
}

/// What was done to a [`TagField`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TagHit {
    /// Its name, its arrow or Return: open the picker beside it.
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
/// tooltip.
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

impl TagField<'_> {
    pub(crate) fn show(&self, ui: &Ui) -> Option<TagHit> {
        const TOOLS: f32 = 3.0 * size::FIELD;
        let off = theme::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let max = [x + self.width, y + size::FIELD];
        let dl = theme::paint();
        fill(&dl, [x, y], max, if over(ui, [x, y], max) { t::FIELD_HOVER } else { t::FIELD });
        let none = self.path.is_empty();
        let shown = if none { "None" } else { self.path };
        let on = touch(ui, &label(shown, self.id), [(self.width - TOOLS).max(1.0), size::FIELD], &self.tip);
        let mut left = x + space::FIELD;
        if !none {
            icon::draw_at(ui, self.icon, [left, mid(y, size::FIELD, 14.0)], 14.0, 1.0);
            left += 14.0 + space::ICON;
            let name = self.path.rsplit('\\').next().unwrap_or(self.path);
            drag::carry(ui, &on, || Carried {
                what: Cargo::Tag { path: self.path.to_owned(), class: self.class.to_owned() },
                name: name.to_owned(),
                icon: self.icon,
                picture: self.tip.picture,
                count: 1,
            });
        }
        // A long path keeps its end, the tag's own name.
        let room = max[0] - TOOLS - left - 2.0;
        let path = theme::fit_middle(ui, shown, room);
        let ink = if self.missing { t::ERROR } else if none { t::DIM } else { t::TEXT };
        text(ui, &dl, left, y, size::FIELD, room + 1.0, ink, &path);
        drop(off);
        let command = ui.io().key_super() || ui.io().key_ctrl();
        let mut hit = on.clicked.then_some(if command && on.focused { TagHit::Open } else { TagHit::Pick });
        if !none && self.off.is_none() && (on.key(ui, Key::Delete) || on.key(ui, Key::Backspace)) {
            hit = Some(TagHit::Clear);
        }
        let nothing = none.then_some("It refers to no tag");
        let gone = nothing.or(self.missing.then_some("The level has no such tag"));
        for (icon, part, name, does, key, why, answer) in [
            (Icon::FolderOpen, "open", "Open", "Opens the tag in a tab", "Cmd+Return", gone, TagHit::Open),
            (Icon::Down, "pick", "Pick", "Finds another tag for it", "Return", self.off, TagHit::Pick),
            (Icon::Close, "clear", "Clear", "Leaves it with no tag", "Delete", self.off.or(nothing), TagHit::Clear),
        ] {
            ui.same_line_with_spacing(0.0, 0.0);
            if Tool::new(&format!("{}-{part}", self.id), icon, name, does).key(Bound::Own(key)).side(size::FIELD).off(why).show(ui) {
                hit = Some(answer);
            }
        }
        line(&dl, [x, y], max, if self.missing { t::ERROR } else { self.change.edge() });
        finish(ui, &dl, [x, y], max, on.focused, false);
        if self.off.is_none()
            && let Some(Carried { what: Cargo::Tag { path, .. }, .. }) = drag::land(ui, [x, y], max, |c| self.judge(c))
        {
            hit = Some(TagHit::Drop(path));
        }
        hit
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

/// What was asked of a [`string_id`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum StringHit {
    /// Use this string.
    Set(String),
    /// Make this string, and use it.
    New(String),
    /// Rename the one in use, wherever it is used.
    Rename(String),
    /// Show what uses it.
    UsedBy,
}

/// A string the level knows, and how many places use it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Known {
    pub name: String,
    pub used: usize,
}

thread_local! {
    /// What is typed in the open string id's list, and whether it renames.
    static TYPED: Cell<Option<(String, bool)>> = const { Cell::new(None) };
}

/// A string id: the string, and a list that finds another, makes one,
/// renames it or shows what uses it. `find` answers the strings that fit
/// what is typed, best first.
#[allow(clippy::too_many_arguments)]
pub(crate) fn string_id(
    ui: &Ui,
    id: &str,
    tip: Tip<'_>,
    value: &str,
    used: usize,
    width: f32,
    change: Change,
    off: Option<&str>,
    find: impl Fn(&str) -> Vec<Known>,
) -> Option<StringHit> {
    let shown = if value.is_empty() { "None" } else { value };
    let mut opened = false;
    let on = {
        let on = Combo::new(id, tip, shown, width - size::FIELD).icon(Icon::Label).change(change).off(off).face(ui);
        let words = format!("used by {used}");
        let w = ui.calc_text_size(&words)[0];
        if !value.is_empty() && width > w + 150.0 {
            text(ui, &theme::paint(), on.max[0] - 20.0 - w, on.min[1], size::FIELD, w + 1.0, t::DIM, &words);
        }
        controls::popup_anchor::keep_last_item(|| {
            ui.same_line_with_spacing(0.0, 0.0);
            let why = off.or(value.is_empty().then_some("The field has no string"));
            opened = Tool::new(&format!("{id}-open"), Icon::FolderOpen, "Open", "Shows the string and everything that uses it").side(size::FIELD).off(why).show(ui);
        });
        on
    };
    if opened {
        return Some(StringHit::UsedBy);
    }
    let list = format!("##{id}-strings");
    if on.clicked && off.is_none() {
        TYPED.set(Some((String::new(), false)));
        menu::open_below(ui, &list, false);
    }
    let _list = menu::popup(ui, &list)?;
    const W: f32 = 280.0;
    let (mut typed, mut renames) = TYPED.take().unwrap_or_default();
    if ui.is_window_appearing() {
        ui.set_keyboard_focus_here();
    }
    let (hint, does) = if renames { ("The new name", "Type the string's new name") } else { ("Find or make a string", "Type to find a string") };
    search(ui, &format!("{id}-find"), Tip::new(hint, does), hint, &mut typed, W);
    let name = typed.trim().to_lowercase().replace(' ', "_");
    let enter = ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter);
    let mut hit = None;
    if renames {
        let empty = name.is_empty().then_some("Type the new name first");
        let words = format!("Rename in {used} places");
        if MenuRow::new("string-rename-go", &words).does("Renames the string wherever it is used").icon(Icon::Done).off(empty).show(ui)
            || (enter && empty.is_none())
        {
            hit = Some(StringHit::Rename(name));
        }
    } else {
        let found = find(&name);
        for (n, known) in found.iter().take(10).enumerate() {
            let does = format!("Used in {} places", known.used);
            let row = MenuRow::new(&known.name, &known.name).does(&does).radio(known.name == value).show(ui);
            if row || (enter && n == 0 && !name.is_empty()) {
                hit = Some(StringHit::Set(known.name.clone()));
            }
        }
        menu::rule(ui);
        let exists = found.iter().any(|k| k.name == name);
        let why = if name.is_empty() { Some("Type its name first") } else { exists.then_some("There is one by that name") };
        let words = if name.is_empty() { "New string".to_owned() } else { format!("New string {name}") };
        if MenuRow::new("string-new", &words).does("Makes the string and uses it").icon(Icon::New).off(why).show(ui) {
            hit = Some(StringHit::New(name));
        }
        let none = value.is_empty().then_some("The field has no string");
        if MenuRow::new("string-rename", "Rename").does("Renames the string wherever it is used").check(false).off(none).show(ui) {
            (typed, renames) = (value.to_owned(), true);
        }
        let words = format!("Used by {used}");
        if MenuRow::new("string-used", &words).does("Shows what uses the string").icon(Icon::Link).off(none).show(ui) {
            hit = Some(StringHit::UsedBy);
        }
    }
    if hit.is_some() {
        ui.close_current_popup();
    } else {
        TYPED.set(Some((typed, renames)));
    }
    hit
}

/// A value that is only shown, or that opens what holds it: raw bytes, a
/// curve, a block of data. It has a field's face and is pressed whole.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Shown<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub words: &'a str,
    pub width: f32,
    pub change: Change,
    pub ink: [f32; 4],
    /// Room kept clear at its left for a picture the page draws.
    pub lead: f32,
    pub off: Option<&'a str>,
}

impl<'a> Shown<'a> {
    pub(crate) fn new(id: &'a str, tip: Tip<'a>, words: &'a str, width: f32) -> Self {
        Self { id, tip, words, width, change: Change::None, ink: t::TEXT, lead: 0.0, off: None }
    }

    pub(crate) fn show(&self, ui: &Ui) -> Touch {
        let _off = theme::off(ui, self.off);
        let on = touch(ui, &label(self.words, self.id), [self.width, size::FIELD], &self.tip);
        let dl = theme::paint();
        let (face, edge) = well(&on, self.change);
        fill(&dl, on.min, on.max, face);
        line(&dl, on.min, on.max, edge);
        let x = on.min[0] + self.lead + space::FIELD;
        text(ui, &dl, x, on.min[1], size::FIELD, on.max[0] - space::FIELD - x, self.ink, self.words);
        on.ring(ui, &dl, false);
        on
    }
}

/// Words after a field, dim: a note, what it was.
pub(crate) fn note(ui: &Ui, words: &str) {
    let [x, y] = ui.cursor_screen_pos();
    let w = text(ui, &theme::paint(), x, y, size::FIELD, f32::MAX, t::DIM, words);
    end_at(ui, [x + w, y]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_typed_as_hex() {
        assert_eq!(parse_hex("#FF0000"), Some([1.0, 0.0, 0.0]));
        assert_eq!(parse_hex(" 00ff00 "), Some([0.0, 1.0, 0.0]));
        assert_eq!(parse_hex("#FFF"), None);
        assert_eq!(parse_hex("#GG0000"), None);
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
        let colour = Carried { what: Cargo::Colour([0.0; 3]), ..tag("hlmt") };
        assert_eq!(field.judge(&colour), None);
    }
}
