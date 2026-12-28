//! A grid of cells: a heading for each column, rows of cells, and a box of
//! them picked. Arrows go by cell, Shift grows the box, typing or Return
//! opens the cell, and one answer covers the whole box ([`GridHit`]). The
//! grid keeps where its cursor is ([`Cells`]) and changes nothing itself
//! (docs/apps/studio/component-kit.md, "The grid").

use std::collections::BTreeSet;

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, Ui, sys};

use super::button::Tool;
use super::field::{self, Boxed};
use super::find;
use super::icon::{self, Icon};
use super::keys;
use super::menu::{self, MenuRow};
use super::row::{CELL_LINE, DISABLED_ICON, row_fill, row_lit, table_rule};
use super::selection::{self, Bounds, Drag, Follow, Mode};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, aside, end_at, exact, fill, label, line, mid, scroll, text, tight, touch};
use crate::theme;
use crate::ui::kit::popup_anchor::{self, Rect};

/// How far a press moves before it is a drag.
const SLOP: f32 = 3.0;
/// The room at a heading's right edge that sizes its column.
const EDGE_W: f32 = 5.0;
/// The bar under the rows that goes along the columns.
const BAR: f32 = 8.0;
/// The icon at a cell's right, and the room it keeps.
const MARK: f32 = 14.0;
/// The rows an open list shows before it scrolls.
const LIST_ROWS: usize = 12;
/// A number dragged goes from end to end over this many points.
const SLIDE: f32 = 200.0;

/// A cell, by its row and its column.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spot {
    pub row: usize,
    pub col: usize,
}

/// A cell or a column's heading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Cell(Spot),
    Head(usize),
}

/// What a click on a picked cell opens, and Return.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Takes {
    /// Nothing: the cell is only read.
    #[default]
    Nothing,
    /// A box to type in, with the cell's words.
    Words,
    /// The list of [`Grid::choices`].
    Choice,
}

/// A number a drag changes.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Slide {
    pub value: f32,
    pub ends: [f32; 2],
    pub step: f32,
    /// The words it is shown in while it is dragged.
    pub words: fn(f32) -> String,
}

/// One cell, as it is now.
#[derive(Clone, Debug, Default)]
pub(crate) struct Cell {
    pub words: String,
    /// At its right, dim: how much, when.
    pub note: String,
    pub icon: Option<Icon>,
    /// At its right edge: something more happens here.
    pub mark: Option<Icon>,
    /// The same as what it is compared with, or nothing to say.
    pub dim: bool,
    /// It is what the picture shows.
    pub lit: bool,
    /// What is wrong with it: a gold edge at its left, and these words.
    pub warn: Option<String>,
    /// What it means, in one sentence.
    pub does: String,
    pub takes: Takes,
    /// Its number, which is its note, or its words when it has no note.
    pub slides: Option<Slide>,
    /// It can be dragged by its words onto another cell of its row that has
    /// this too ([`GridHit::Carried`]).
    pub carries: bool,
    /// It has no number yet and takes one: typing it is answered as in a
    /// cell with one.
    pub numbers: bool,
    /// Why it can't be changed.
    pub off: Option<String>,
}

impl Cell {
    fn counts(&self) -> bool {
        self.slides.is_some() || self.numbers
    }
}

/// A column's heading.
#[derive(Clone, Debug, Default)]
pub(crate) struct Heading {
    pub words: String,
    pub does: String,
    pub icon: Option<Icon>,
    pub width: f32,
    /// How narrow and how wide a drag makes it; the same twice holds it.
    pub ends: [f32; 2],
    /// The picture wears this column.
    pub on: bool,
    /// It takes a name.
    pub renames: bool,
    /// Room is kept at its cells' right for their marks.
    pub marks: bool,
}

/// What was asked of the grid. An answer about a cell is for every cell
/// of [`Cells::picked`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum GridHit {
    /// Another box is picked.
    Moved,
    Typed(String),
    /// The choice at this place of [`Grid::choices`].
    Chose(usize),
    /// A number was dragged to this, and let go.
    Slid(f32),
    /// The cursor's cell was dragged onto this one of its row.
    Carried(Spot),
    /// A heading was pressed.
    Head(usize),
    Renamed(usize, String),
    Width(usize, f32),
    /// The plus after the last heading.
    Add,
    Copy,
    Paste,
    Clear,
}

/// The press under way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Press {
    spot: Spot,
    /// Letting go where it went down opens the cell.
    opens: bool,
    /// It took hold of the cell's number.
    slides: Option<([f32; 2], f32, f32)>,
    /// It took hold of a cell that goes to another.
    carries: bool,
    moved: bool,
}

/// Words being typed: into a cell, a heading or a list's search.
#[derive(Clone, Debug, Default, PartialEq)]
struct Typing {
    text: String,
    was: String,
    /// They were begun by typing, so what follows goes after them.
    begun: bool,
    drawn: bool,
    problem: Option<String>,
}

impl Typing {
    fn new(was: &str, begun: Option<String>) -> Self {
        Self {
            begun: begun.is_some(),
            text: begun.unwrap_or_else(|| was.to_owned()),
            was: was.to_owned(),
            drawn: false,
            problem: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct GridPick {
    at: Spot,
    from: Spot,
    head: bool,
    mixed: Option<BTreeSet<Spot>>,
}

/// Where a grid's cursor is and what is open in it, kept by the page that
/// shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Cells {
    at: Spot,
    /// The other corner of the box picked.
    from: Spot,
    /// Picks from a drag with a modifier can have gaps.
    mixed: Option<BTreeSet<Spot>>,
    /// The cursor is on the headings.
    head: bool,
    /// It was pressed last, so the keys are its.
    keys: bool,
    across: f32,
    room: f32,
    /// Bring the cursor into sight.
    go: bool,
    press: Option<Press>,
    sweep: Option<Drag<GridPick>>,
    /// The cell a dragged one would go to.
    lands: Option<Spot>,
    /// The number of the drag under way.
    now: Option<f32>,
    typing: Option<Typing>,
    list: Option<Typing>,
    /// The choice of the open list under the pointer.
    over: Option<usize>,
    /// The bounds of the cell or heading that asks for its menu.
    menu: Option<Rect>,
    /// Give the cursor's cell the ring back.
    refocus: bool,
    /// Where the box typed in is.
    boxed: [[f32; 2]; 2],
    /// A press this frame ended the typing: what it was on is picked in
    /// the next one, after the page has stored the words.
    parked: bool,
    after: Option<(Spot, bool)>,
}

impl Cells {
    /// The cursor.
    pub(crate) fn at(&self) -> Spot {
        self.at
    }

    /// The heading the cursor is on.
    pub(crate) fn heading(&self) -> Option<usize> {
        self.head.then_some(self.at.col)
    }

    pub(crate) fn rows(&self) -> std::ops::RangeInclusive<usize> {
        if let Some(picks) = &self.mixed
            && let (Some(first), Some(last)) = (picks.first(), picks.last())
        {
            return first.row..=last.row;
        }
        self.at.row.min(self.from.row)..=self.at.row.max(self.from.row)
    }

    pub(crate) fn cols(&self) -> std::ops::RangeInclusive<usize> {
        if let Some(picks) = &self.mixed
            && let (Some(first), Some(last)) = (picks.iter().map(|p| p.col).min(), picks.iter().map(|p| p.col).max())
        {
            return first..=last;
        }
        self.at.col.min(self.from.col)..=self.at.col.max(self.from.col)
    }

    /// The picked cells, in row order, including disjoint picks.
    pub(crate) fn picked(&self) -> impl Iterator<Item = Spot> + use<> {
        let rect = self.mixed.is_none().then(|| between(self.from, self.at));
        self.mixed.clone().into_iter().flatten().chain(rect.into_iter().flatten())
    }

    pub(crate) fn holds(&self, spot: Spot) -> bool {
        self.mixed.as_ref().map_or_else(
            || self.rows().contains(&spot.row) && self.cols().contains(&spot.col),
            |picks| picks.contains(&spot),
        )
    }

    /// Pick `spot` alone and bring it into sight.
    pub(crate) fn go_to(&mut self, spot: Spot) {
        self.put(spot, false);
        self.go = true;
    }

    /// Name column `col`, as when it was just made.
    pub(crate) fn name(&mut self, col: usize, words: &str) {
        self.go_to(Spot {
            row: self.at.row,
            col,
        });
        self.head = true;
        self.typing = Some(Typing::new(words, None));
    }

    /// Keep a refused heading name open with the words the user typed.
    pub(crate) fn reject_name(&mut self, col: usize, before: &str, typed: &str, why: String) {
        self.name(col, before);
        let typing = self.typing.as_mut().expect("heading editor just opened");
        typing.text = typed.to_owned();
        typing.problem = Some(why);
        self.refocus = false;
        crate::perf::keep_drawing("heading name refusal");
    }

    /// The choice under the pointer in the open list, and the cell's own.
    pub(crate) fn over(&self) -> Option<usize> {
        self.over
    }

    /// Whether keys typed now are the grid's: the page leaves them alone.
    pub(crate) fn has_keys(&self) -> bool {
        (self.keys && !keys::steering()) || self.typing.is_some() || self.list.is_some()
    }

    /// Move the cursor to `spot`, the box with it or after it (`grow`).
    fn put(&mut self, spot: Spot, grow: bool) {
        self.at = spot;
        self.head = false;
        self.mixed = None;
        if !grow {
            self.from = spot;
        }
    }

    fn snapshot(&self) -> GridPick {
        GridPick { at: self.at, from: self.from, head: self.head, mixed: self.mixed.clone() }
    }

    fn restore(&mut self, was: GridPick) {
        (self.at, self.from, self.head, self.mixed) = (was.at, was.from, was.head, was.mixed);
    }

    fn swept(&mut self, mode: Mode, was: &GridPick, from: Spot, to: Spot) -> bool {
        let mixed = (mode != Mode::Replace).then(|| {
            let base = was.mixed.clone().unwrap_or_else(|| {
                if was.head { BTreeSet::new() } else { between(was.from, was.at).collect() }
            });
            mode.apply(&base, between(from, to))
        });
        let at = mixed.as_ref().and_then(|picks| {
            if picks.contains(&to) { Some(to) } else { picks.first().copied() }
        }).unwrap_or(to);
        let changed = self.at != at || self.from != from || self.head || self.mixed != mixed;
        (self.at, self.from, self.head, self.mixed) = (at, from, false, mixed);
        changed
    }

    /// Step the cursor by `rows` and `cols` in a grid this big. Up from
    /// the first row goes to the headings.
    fn step(&mut self, [rows, cols]: [isize; 2], grow: bool, [count, across]: [usize; 2]) {
        let col = self
            .at
            .col
            .saturating_add_signed(cols)
            .min(across.saturating_sub(1));
        if self.head {
            self.at.col = col;
            self.from = self.at;
            self.mixed = None;
            self.head = rows <= 0 || count == 0;
        } else if rows < 0 && self.at.row == 0 && !grow {
            self.head = true;
            self.from = self.at;
            self.mixed = None;
        } else {
            let row = self
                .at
                .row
                .saturating_add_signed(rows)
                .min(count.saturating_sub(1));
            self.put(Spot { row, col }, grow);
        }
        self.go = true;
    }

    /// Keep to a grid of `rows` by `cols`.
    fn fit(&mut self, rows: usize, cols: usize) {
        for s in [&mut self.at, &mut self.from] {
            s.row = s.row.min(rows.saturating_sub(1));
            s.col = s.col.min(cols.saturating_sub(1));
        }
        if let Some(picks) = &mut self.mixed {
            picks.retain(|p| p.row < rows && p.col < cols);
        }
        self.head |= rows == 0;
    }

    fn alone(&self) -> bool {
        self.mixed.as_ref().map_or(self.at == self.from, |picks| picks.len() == 1)
    }
}

fn between(a: Spot, b: Spot) -> impl Iterator<Item = Spot> {
    (a.row.min(b.row)..=a.row.max(b.row)).flat_map(move |row| {
        (a.col.min(b.col)..=a.col.max(b.col)).map(move |col| Spot { row, col })
    })
}

/// Grid coordinates keep the first columns still while the others scroll.
fn grid_point([x, y]: [f32; 2], origin: [f32; 2], held: f32, across: f32) -> [f32; 2] {
    let x = x - origin[0];
    [x + if x >= held { across } else { 0.0 }, y - origin[1]]
}

/// Where the number of a drag `by` points long from `from` is.
fn slid(from: f32, by: f32, ends: [f32; 2], step: f32) -> f32 {
    let to = from + by / SLIDE * (ends[1] - ends[0]);
    let to = if step > 0.0 {
        (to / step).round() * step
    } else {
        to
    };
    to.clamp(ends[0], ends[1])
}

/// How far along the columns to be, so that a column from `left`, `wide`
/// wide, is in sight in `room` with `held` of it kept for the first ones.
fn in_sight(across: f32, left: f32, wide: f32, held: f32, room: f32) -> f32 {
    let most = left - held;
    let least = left + wide - room;
    if across > most || wide > room - held {
        most
    } else {
        across.max(least)
    }
    .max(0.0)
}

/// The text typed this frame, without control characters.
pub(super) fn typed_now() -> String {
    // SAFETY: copies the queue of the UI thread's context before any other
    // call can change it.
    let queue = unsafe { &(*sys::igGetIO_Nil()).InputQueueCharacters };
    if queue.Size == 0 {
        return String::new();
    }
    // SAFETY: Dear ImGui keeps `Size` characters at `Data`.
    let chars = unsafe { std::slice::from_raw_parts(queue.Data, queue.Size as usize) };
    chars
        .iter()
        .filter_map(|&n| char::from_u32(n))
        .filter(|c| !c.is_control())
        .collect()
}

pub(super) fn popup_open(ui: &Ui) -> bool {
    ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
}

/// How typing ended.
#[derive(Clone, Copy, PartialEq)]
enum Ended {
    /// Return, or a press elsewhere.
    Kept,
    /// Escape.
    Dropped,
}

/// A box with the keyboard from its first frame. What was typed to open it
/// stays, and typing goes on after it.
fn type_in(
    ui: &Ui,
    id: &str,
    tip: Tip<'_>,
    hint: &str,
    typing: &mut Typing,
    width: f32,
    keeps_on_leave: bool,
) -> Option<Ended> {
    let first = !std::mem::replace(&mut typing.drawn, true);
    if first {
        ui.set_keyboard_focus_here();
    }
    let before = typing.text.clone();
    let boxed = Boxed {
        tip,
        width,
        ..Boxed::default()
    };
    let entered = boxed.show(ui, |w| field::typed(ui, id, &mut typing.text, hint, w));
    if typing.begun {
        // Dear ImGui picks all of a field it gives the keyboard, so the
        // next letter would take the place of the first.
        if ui.is_item_activated() {
            typing.text = before + &typed_now();
            typing.begun = false;
            // SAFETY: the text state of the field just made active, on the
            // UI thread's context; it reads the text again next frame.
            unsafe {
                sys::ImGuiInputTextState_ReloadUserBufAndMoveToEnd(
                    &raw mut (*sys::igGetCurrentContext()).InputTextState,
                )
            };
        } else if !ui.is_item_active() {
            typing.text.push_str(&typed_now());
        }
    }
    if ui.is_key_pressed_with_repeat(Key::Escape, false) {
        crate::ui::interact::consume_escape();
        return Some(Ended::Dropped);
    }
    if entered {
        Some(Ended::Kept)
    } else if !first && ui.is_item_deactivated() {
        Some(if keeps_on_leave { Ended::Kept } else { Ended::Dropped })
    } else {
        None
    }
}

/// A grid of `rows` by the columns of `heads`.
#[derive(Clone, Copy)]
pub(crate) struct Grid<'a> {
    pub id: &'a str,
    pub rows: usize,
    pub heads: &'a [Heading],
    /// A cell, asked for when it is in sight, opened or copied.
    pub cell: &'a dyn Fn(Spot) -> Cell,
    /// What a cell can be, asked for while its list is open.
    pub choices: &'a dyn Fn(Spot) -> Vec<String>,
    /// The first columns that stay when the rest go along.
    pub held: usize,
    /// The rows of the right-click menu.
    pub menu: Option<&'a dyn Fn(Place)>,
    /// A plus after the last heading: its name, what it does, and why it
    /// can't.
    pub add: Option<(&'a str, &'a str, Option<&'a str>)>,
}

impl Grid<'_> {
    /// Draw it in `room`.
    pub(crate) fn show(&self, ui: &Ui, state: &mut Cells, [w, h]: [f32; 2]) -> Option<GridHit> {
        state.fit(self.rows, self.heads.len());
        if self.heads.is_empty() {
            return None;
        }
        let clicked =
            ui.is_mouse_clicked(MouseButton::Left) || ui.is_mouse_clicked(MouseButton::Right);
        let mut first = state.after.take().map(|(spot, grow)| {
            state.put(spot, grow);
            GridHit::Moved
        });
        let away = clicked && !ui.is_mouse_hovering_rect(state.boxed[0], state.boxed[1]);
        if away && let Some(typing) = state.typing.take_if(|t| t.drawn) {
            let ended = if state.heading().is_some() { Ended::Dropped } else { Ended::Kept };
            first = self.ended(state, &typing, ended);
        }
        state.parked = first.is_some();

        let [x, y] = ui.cursor_screen_pos();
        let lefts = self.lefts();
        let cols = lefts[self.heads.len()];
        let all = cols
            + if self.add.is_some() {
                size::BAND + space::edge()
            } else {
                0.0
            };
        let bar = if all > w { BAR } else { 0.0 };
        let body = (h - size::BAND - bar).max(size::row());
        let room = if state.room > 0.0 {
            state.room.min(w)
        } else {
            w
        };
        self.along(ui, state, &lefts, all, room, [[x, y], [x + w, y + h]]);

        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, y + size::BAND], t::WINDOW);
        let mut on = None;
        let mut hit = self.headings(ui, state, &lefts, [x, y], room, &mut on);
        fill(
            &dl,
            [x, y + size::BAND - 1.0],
            [x + w, y + size::BAND],
            t::LINE,
        );

        ui.set_cursor_screen_pos([x, y + size::BAND]);
        let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        scroll(ui, &format!("##{}-rows", self.id), [w, body], || {
            hit = self
                .body(ui, state, &lefts, body, focused, &mut on)
                .or(hit.take());
        });
        if bar > 0.0 {
            ui.set_cursor_screen_pos([x, y + h - bar]);
            self.bar(ui, state, w, room, all);
        }
        hit = self.pressing(ui, state).or(hit);
        if clicked && !popup_open(ui) {
            state.keys = ui.is_mouse_hovering_rect([x, y], [x + w, y + h]);
        }
        // A list opened by a key draws from the next frame: the key is
        // not its search's too.
        let listed = state.list.is_some();
        if let Some(on) = on {
            hit = self.keyed(ui, state, &on, body).or(hit);
        }
        self.menus(ui, state);
        if let (true, Some(on)) = (listed, on) {
            hit = self.choosing(ui, state, &on).or(hit);
        }
        end_at(ui, [x, y + h]);
        first.or(hit)
    }

    /// What typing that ended asks for, of the cells picked or the heading.
    fn ended(&self, state: &mut Cells, typing: &Typing, ended: Ended) -> Option<GridHit> {
        state.refocus = true;
        if ended == Ended::Dropped {
            return None;
        }
        if let Some(n) = state.heading() {
            let name = typing.text.trim();
            if name.is_empty() {
                state.reject_name(n, &typing.was, &typing.text, "Enter a name".into());
                return None;
            }
            return (name != typing.was).then(|| GridHit::Renamed(n, typing.text.clone()));
        }
        if (self.cell)(state.at).off.is_some() {
            return None;
        }
        (typing.text != typing.was || !state.alone()).then(|| GridHit::Typed(typing.text.clone()))
    }

    /// Each column's left, and where the last one ends.
    fn lefts(&self) -> Vec<f32> {
        let mut x = 0.0;
        std::iter::once(0.0)
            .chain(self.heads.iter().map(|c| {
                x += c.width;
                x
            }))
            .collect()
    }

    /// Go along the columns: the wheel, and to the cursor.
    fn along(
        &self,
        ui: &Ui,
        state: &mut Cells,
        lefts: &[f32],
        all: f32,
        room: f32,
        [a, b]: [[f32; 2]; 2],
    ) {
        let held = lefts[self.held.min(self.heads.len())];
        if state.go && state.at.col >= self.held {
            let col = state.at.col;
            state.across = in_sight(state.across, lefts[col], self.heads[col].width, held, room);
        }
        if ui.is_mouse_hovering_rect(a, b)
            && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS)
        {
            let turns = if ui.io().mouse_wheel_h() == 0.0 && ui.io().key_shift() {
                ui.io().mouse_wheel()
            } else {
                ui.io().mouse_wheel_h()
            };
            state.across -= turns * 40.0;
        }
        state.across = state.across.clamp(0.0, (all - room).max(0.0)).round();
    }

    /// Draw the columns of one row with `each`, those that go along cut
    /// where the held ones end.
    #[allow(clippy::too_many_arguments)]
    fn columns(
        &self,
        ui: &Ui,
        across: f32,
        lefts: &[f32],
        [x, y]: [f32; 2],
        room: f32,
        h: f32,
        each: &mut dyn FnMut(usize, [f32; 2], f32),
    ) {
        let held = self.held.min(self.heads.len());
        ui.with_clip_rect([x + lefts[held], y], [x + room, y + h], true, || {
            for n in held..self.heads.len() {
                each(n, [x + lefts[n] - across, y], self.heads[n].width);
            }
        });
        for n in 0..held {
            each(n, [x + lefts[n], y], self.heads[n].width);
        }
    }

    fn headings(
        &self,
        ui: &Ui,
        state: &mut Cells,
        lefts: &[f32],
        [x, y]: [f32; 2],
        room: f32,
        on: &mut Option<Touch>,
    ) -> Option<GridHit> {
        let mut hit = None;
        let (cursor, across) = (state.heading(), state.across);
        self.columns(
            ui,
            across,
            lefts,
            [x, y],
            room,
            size::BAND,
            &mut |n, at, w| {
                hit = self
                    .heading(ui, state, n, cursor == Some(n), at, w, on)
                    .or(hit.take());
            },
        );
        if let Some((words, does, off)) = self.add {
            let held = lefts[self.held.min(self.heads.len())];
            ui.with_clip_rect([x + held, y], [x + room, y + size::BAND], true, || {
                ui.set_cursor_screen_pos([
                    x + lefts[self.heads.len()] - across + space::icon(),
                    mid(y, size::BAND, size::field()),
                ]);
                let id = format!("{}-add", self.id);
                if aside(ui, || {
                    Tool::new(&id, Icon::Add, words, does)
                        .side(size::field())
                        .off(off)
                        .show(ui)
                }) {
                    hit = Some(GridHit::Add);
                }
            });
        }
        hit
    }

    #[allow(clippy::too_many_arguments)]
    fn heading(
        &self,
        ui: &Ui,
        state: &mut Cells,
        n: usize,
        cursor: bool,
        [x, y]: [f32; 2],
        w: f32,
        on: &mut Option<Touch>,
    ) -> Option<GridHit> {
        let head = &self.heads[n];
        ui.set_cursor_screen_pos([x, mid(y, size::BAND, size::field())]);
        if cursor && let Some(mut typing) = state.typing.take() {
            let tip = Tip::new("Name", "Type a name and press Return");
            return self.type_here(ui, state, tip, "Its name", &mut typing, w);
        }
        ui.set_cursor_screen_pos([x, y]);
        let sizes = head.ends[1] > head.ends[0];
        let tip = Tip::new(&head.words, &head.does).key(if head.renames {
            Bound::Own("F2")
        } else {
            Bound::None
        });
        let part = self.stop(
            ui,
            state,
            cursor,
            &head.words,
            &format!("head-{n}"),
            [w - if sizes { EDGE_W } else { 0.0 }, size::BAND],
            &tip,
        );
        let right = !state.parked && ui.is_item_clicked_with_button(MouseButton::Right);
        let dl = theme::paint();
        let rest = if head.on {
            t::SELECTED_CARD
        } else {
            theme::FLAT_BUTTON
        };
        fill(&dl, [x, y], [x + w, y + size::BAND], rest);
        fill(
            &dl,
            [x, y],
            [x + w, y + size::BAND],
            row_fill(&part, false, false),
        );
        let mut at = x + space::edge();
        if let Some(icon) = head.icon {
            icon::draw(ui, icon, [at, mid(y, size::BAND, size::ICON)]);
            at += size::ICON + space::icon();
        }
        text(
            ui,
            &dl,
            at,
            y,
            size::BAND,
            x + w - space::edge() - at,
            if part.held {
                t::ON_SELECTED
            } else if head.on {
                t::TEXT
            } else {
                t::LABEL
            },
            &head.words,
        );
        if n + 1 < self.heads.len() || self.add.is_some() {
            table_rule(&dl, [x, y], w, size::BAND, t::LINE);
        }
        part.ring(ui, &dl, false);
        let mut hit = None;
        if part.clicked || right {
            state.at.col = n;
            state.from = state.at;
            state.head = true;
            state.mixed = None;
            hit = Some(if right {
                GridHit::Moved
            } else {
                GridHit::Head(n)
            });
        }
        if right {
            state.menu = Some(part.rect());
        }
        if part.hovered && head.renames && ui.is_mouse_double_clicked(MouseButton::Left) {
            state.typing = Some(Typing::new(&head.words, None));
        }
        if cursor {
            *on = Some(part);
        }
        if sizes {
            ui.set_cursor_screen_pos([x + w - EDGE_W, y]);
            let id = format!("##{}-wide-{n}", self.id);
            let edge = aside(ui, || {
                exact(touch(
                    ui,
                    &id,
                    [EDGE_W, size::BAND],
                    &Tip::new("Width", "Drag it to make the column wider or narrower"),
                ))
            });
            if edge.hovered || edge.held {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::ResizeEW));
                fill(&dl, [x + w - 2.0, y], [x + w, y + size::BAND], t::ACCENT);
            }
            // The edge goes where the pointer is.
            let to = (w + ui.io().mouse_pos()[0] - (x + w - EDGE_W * 0.5))
                .round()
                .clamp(head.ends[0], head.ends[1]);
            if edge.held && !edge.pressed && crate::ui::kit::touch::posed().is_none() && (to - w).abs() >= 1.0 {
                hit = Some(GridHit::Width(n, to));
            }
        }
        hit
    }

    /// The box over the cell or the heading under the cursor.
    fn type_here(
        &self,
        ui: &Ui,
        state: &mut Cells,
        tip: Tip<'_>,
        hint: &str,
        typing: &mut Typing,
        w: f32,
    ) -> Option<GridHit> {
        let [x, y] = ui.cursor_screen_pos();
        state.boxed = [[x, y], [x + w, y + size::field()]];
        let reserve = typing.problem.as_ref().map_or(0.0, |why| {
            (ui.calc_text_size(why)[0] + space::WORD).min(w * 0.6)
        });
        let ended = type_in(
            ui,
            &format!("##{}-typing", self.id),
            tip,
            hint,
            typing,
            w - reserve - 1.0,
            state.heading().is_none(),
        );
        if let Some(why) = &typing.problem {
            let from = x + w - reserve + space::WORD;
            super::rename::reason(ui, [from, y], x + w - from, why);
        }
        match ended {
            Some(ended) => self.ended(state, typing, ended),
            None => {
                state.typing = Some(std::mem::take(typing));
                None
            }
        }
    }

    /// A part of the grid. The one under the cursor is the grid's only
    /// Tab stop and keeps one id wherever it is, so the ring goes with it.
    #[allow(clippy::too_many_arguments)]
    fn stop(
        &self,
        ui: &Ui,
        state: &mut Cells,
        cursor: bool,
        words: &str,
        id: &str,
        size: [f32; 2],
        tip: &Tip<'_>,
    ) -> Touch {
        if cursor {
            if std::mem::take(&mut state.refocus) && keys::steering() {
                ui.set_keyboard_focus_here();
            }
            tight(ui, || {
                touch(ui, &label(words, &format!("{}-at", self.id)), size, tip)
            })
        } else {
            aside(ui, || {
                tight(ui, || {
                    touch(ui, &label(words, &format!("{}-{id}", self.id)), size, tip)
                })
            })
        }
    }

    /// The rows in sight, and the cursor's wherever it is.
    fn body(
        &self,
        ui: &Ui,
        state: &mut Cells,
        lefts: &[f32],
        h: f32,
        focused: bool,
        on: &mut Option<Touch>,
    ) -> Option<GridHit> {
        let [x, y] = ui.cursor_screen_pos();
        let room = ui.content_region_avail()[0];
        let row_h = size::row();
        state.room = room;
        if std::mem::take(&mut state.go) && !state.head {
            let top = state.at.row as f32 * row_h;
            let now = ui.scroll_y();
            let to = now.min(top).max(top + row_h - h);
            if to != now {
                ui.set_scroll_y(to.max(0.0));
            }
        }
        let first = (ui.scroll_y() / row_h).floor().max(0.0) as usize;
        let last = (first + (h / row_h).ceil() as usize + 1).min(self.rows);
        let [a, b] = selection::window(ui);
        let view = [[x, a[1]], [x + room, b[1]]];
        let held = lefts[self.held.min(self.heads.len())];
        let before = (self.rows > 0 && !state.parked && state.typing.is_none() && state.list.is_none()
            && !super::drag::carrying() && crate::ui::kit::touch::posed().is_none() && selection::pressed(ui, view))
            .then(|| state.snapshot());
        let (paint, mut hit) = self.sweep(ui, state, view, [x, y], lefts, held);
        let (cursor, across) = ((!state.head).then_some(state.at), state.across);
        let far = cursor.map(|c| c.row).filter(|r| !(first..last).contains(r));
        state.lands = None;
        let dl = theme::paint();
        for row in (first..last).chain(far) {
            let at = [x, y + row as f32 * row_h];
            if cursor.is_some_and(|c| c.row == row) {
                fill(&dl, at, [x + room, at[1] + row_h], t::SELECTED_IDLE);
            }
            self.columns(ui, across, lefts, at, room, row_h, &mut |col, at, w| {
                let spot = Spot { row, col };
                hit = self
                    .cell(ui, state, spot, cursor, at, w, focused, on)
                    .or(hit.take());
            });
        }
        if let Some(before) = before && !state.press.is_some_and(|p| p.slides.is_some() || p.carries) && state.sweep.is_none() {
            let point = grid_point(ui.io().mouse_pos(), [x, y], held, across);
            state.sweep = Some(Drag::new(ui, point, before));
        }
        if let Some(bounds) = paint {
            selection::paint(view, bounds);
        }
        end_at(ui, [x, y + self.rows as f32 * row_h]);
        hit
    }

    fn sweep(&self, ui: &Ui, state: &mut Cells, view: Bounds, origin: [f32; 2], lefts: &[f32], held: f32) -> (Option<Bounds>, Option<GridHit>) {
        let Some(mut sweep) = state.sweep.take() else { return (None, None) };
        match sweep.follow(ui) {
            Follow::Click => (None, None),
            Follow::Waiting => {
                state.sweep = Some(sweep);
                (None, None)
            }
            Follow::Cancelled => {
                state.press = None;
                state.restore(sweep.before);
                state.fit(self.rows, self.heads.len());
                (None, Some(GridHit::Moved))
            }
            Follow::Box { point, done } => {
                state.press = None;
                if self.rows == 0 {
                    return (None, None);
                }
                if !done {
                    selection::scroll(ui, point, view);
                    let by = selection::edge_speed(point[0], view[0][0] + held, view[1][0]);
                    let max = (lefts[self.heads.len()] - state.room).max(0.0);
                    state.across = (state.across + by).clamp(0.0, max);
                }
                let end = selection::clamp(point, view);
                let to = grid_point(end, origin, held, state.across);
                let spot = |[x, y]: [f32; 2]| Spot {
                    row: (y / size::row()).floor().max(0.0) as usize,
                    col: lefts.partition_point(|edge| *edge <= x).saturating_sub(1),
                };
                let clamp = |p: Spot| Spot { row: p.row.min(self.rows - 1), col: p.col.min(self.heads.len() - 1) };
                let from = spot(sweep.from);
                let to = spot(to);
                let changed = if from.row.min(to.row) < self.rows && from.col.min(to.col) < self.heads.len() {
                    state.swept(sweep.mode, &sweep.before, clamp(from), clamp(to))
                } else {
                    let changed = state.snapshot() != sweep.before;
                    state.restore(sweep.before.clone());
                    changed
                };
                let [x, y] = sweep.from;
                let start = [origin[0] + if x >= held { (x - state.across).max(held) } else { x }, origin[1] + y];
                let paint = selection::bounds(start, end);
                if !done {
                    state.sweep = Some(sweep);
                }
                ((!done).then_some(paint), changed.then_some(GridHit::Moved))
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cell(
        &self,
        ui: &Ui,
        state: &mut Cells,
        spot: Spot,
        cursor: Option<Spot>,
        [x, y]: [f32; 2],
        w: f32,
        focused: bool,
        on: &mut Option<Touch>,
    ) -> Option<GridHit> {
        let is = cursor == Some(spot);
        ui.set_cursor_screen_pos([x, y]);
        let mut cell = (self.cell)(spot);
        let disabled = cell.off.is_some();
        if is && let Some(mut typing) = state.typing.take() {
            if disabled {
                state.refocus = true;
            } else {
                let tip = Tip::new(&self.heads[spot.col].words, "Type a value and press Return");
                return self.type_here(ui, state, tip, "", &mut typing, w);
            }
        }
        if let (Some(now), Some(slide), true) = (state.now, &cell.slides, is && !disabled) {
            let words = (slide.words)(now);
            if cell.note.is_empty() {
                cell.words = words
            } else {
                cell.note = words
            }
        }
        let name = if cell.words.is_empty() {
            &self.heads[spot.col].words
        } else {
            &cell.words
        };
        let more = cell
            .off
            .as_deref()
            .or(cell.warn.as_deref())
            .unwrap_or(&cell.note);
        let opens = cell.takes != Takes::Nothing && !disabled;
        let tip = Tip::new(name, &cell.does).note(more).key(if opens {
            Bound::Focused("Return")
        } else {
            Bound::None
        });
        let part = self.stop(
            ui,
            state,
            is,
            name,
            &format!("{}-{}", spot.row, spot.col),
            [w, size::row()],
            &tip,
        );
        let right = ui.is_item_clicked_with_button(MouseButton::Right);

        let dl = theme::paint();
        let box_picked = cursor.is_some() && state.holds(spot);
        let rest = if cell.lit {
            t::ON_NOW
        } else if self.heads[spot.col].on {
            theme::faded(t::SELECTED_CARD, 0.5)
        } else {
            theme::FLAT_BUTTON
        };
        let b = [x + w, y + size::row()];
        if !box_picked {
            fill(&dl, [x, y], b, rest);
        }
        if disabled {
            if box_picked {
                fill(&dl, [x, y], b, t::SELECTED_IDLE);
            }
        } else {
            fill(&dl, [x, y], b, row_fill(&part, box_picked, focused));
        }
        if spot.col + 1 < self.heads.len() {
            table_rule(&dl, [x, y], w, size::row(), CELL_LINE);
        }
        if cell.warn.is_some() {
            fill(&dl, [x, y], [x + 2.0, b[1]], t::GOLD);
        }
        let arrow = opens
            && cell.takes == Takes::Choice
            && (is || part.hovered)
            && !self.heads[spot.col].marks;
        let lit = !disabled && row_lit(&part, box_picked, focused);
        let number = self.contents(ui, &dl, &cell, [x, y], w, spot.col, arrow, lit);
        if is || (box_picked && focused) {
            line(
                &dl,
                [x, y],
                b,
                if is {
                    t::LINK
                } else {
                    theme::faded(t::LINK, 0.4)
                },
            );
        }
        part.ring(ui, &dl, lit);

        if let Some(press) = state.press.filter(|p| p.carries && p.moved && p.spot.row == spot.row && !disabled) {
            let [mx, my] = ui.io().mouse_pos();
            if press.spot == spot {
                ui.set_mouse_cursor(Some(dear_imgui_rs::MouseCursor::Hand));
            } else if cell.carries && (x..b[0]).contains(&mx) && (y..b[1]).contains(&my) {
                fill(&dl, [x, y], b, theme::faded(t::LINK, 0.4));
                line(&dl, [x, y], b, t::GOLD);
                state.lands = Some(spot);
            }
        }

        if is {
            *on = Some(part);
        }
        if state.parked && (part.pressed || right) {
            state.after = Some((spot, part.pressed && ui.io().key_shift()));
            return None;
        }
        if part.pressed {
            let from = ui.io().mouse_pos()[0];
            let mode = Mode::at_press(ui);
            let grow = mode == Mode::Add;
            let slides = cell
                .slides
                .filter(|_| !disabled && from >= number[0] && from <= number[1]);
            state.press = Some(Press {
                spot,
                opens: mode == Mode::Replace
                    && opens
                    && state.list.is_none()
                    && ((is && state.alone()) || (arrow && from >= b[0] - space::edge() - MARK)),
                slides: slides.map(|s| (s.ends, s.value, s.step)),
                carries: slides.is_none() && cell.carries && !disabled && mode == Mode::Replace,
                moved: false,
            });
            if mode == Mode::Toggle && state.press.is_some_and(|p| p.slides.is_none()) {
                state.swept(mode, &state.snapshot(), spot, spot);
            } else {
                state.put(spot, grow);
            }
            return Some(GridHit::Moved);
        }
        if right {
            state.menu = Some(part.rect());
            if !box_picked {
                state.put(spot, false);
                return Some(GridHit::Moved);
            }
        }
        None
    }

    /// A cell's icon and words, then from its right edge the arrow or the
    /// mark and the note. Answers where its number is, across.
    #[allow(clippy::too_many_arguments)]
    fn contents(
        &self,
        ui: &Ui,
        dl: &theme::Paint,
        cell: &Cell,
        [x, y]: [f32; 2],
        w: f32,
        col: usize,
        arrow: bool,
        lit: bool,
    ) -> [f32; 2] {
        let mut left = x + space::edge();
        let mut right = x + w - space::edge();
        let [ink, note_ink] = cell_inks(cell, lit);
        let icon_alpha = if cell.off.is_some() {
            DISABLED_ICON
        } else if cell.dim && !lit {
            0.5
        } else {
            1.0
        };
        if let Some(icon) = cell.icon {
            icon::on_face(
                ui,
                icon,
                [left, mid(y, size::row(), size::ICON)],
                size::ICON,
                icon_alpha, lit,
            );
            left += size::ICON + space::icon();
        }
        if self.heads[col].marks {
            if let Some(icon) = cell.mark {
                icon::on_face(
                    ui,
                    icon,
                    [right - MARK, mid(y, size::row(), MARK)],
                    MARK,
                    icon_alpha, lit,
                );
            }
            right -= MARK + space::icon();
        } else if arrow {
            icon::on_face(
                ui,
                Icon::Down,
                [right - MARK, mid(y, size::row(), MARK)],
                MARK,
                1.0, lit,
            );
            right -= MARK + space::icon();
        }
        // The words keep at least half of the cell.
        let note = crate::ui::kit::words::fit(ui, &cell.note, ((right - left) * 0.5).max(0.0));
        let note_w = if note.is_empty() {
            0.0
        } else {
            ui.calc_text_size(&note)[0]
        };
        text(
            ui,
            dl,
            right - note_w,
            y,
            size::row(),
            note_w + 1.0,
            note_ink,
            &note,
        );
        text(
            ui,
            dl,
            left,
            y,
            size::row(),
            right
                - left
                - if note.is_empty() {
                    0.0
                } else {
                    note_w + space::icon()
                },
            ink,
            &cell.words,
        );
        if cell.note.is_empty() {
            [x, x + w]
        } else {
            [right - note_w - space::icon(), right + 1.0]
        }
    }

    /// The bar under the rows: where the columns are, dragged.
    fn bar(&self, ui: &Ui, state: &mut Cells, w: f32, room: f32, all: f32) {
        let tip = Tip::new("Along", "Drag it to see the other columns");
        let on = aside(ui, || {
            touch(ui, &format!("##{}-bar", self.id), [w, BAR], &tip)
        });
        let wide = (room / all * w).clamp(24.0, w);
        let most = (all - room).max(1.0);
        if on.held && crate::ui::kit::touch::posed().is_none() {
            let to = (ui.io().mouse_pos()[0] - on.min[0] - wide * 0.5) / (w - wide).max(1.0);
            state.across = (to * most).clamp(0.0, most).round();
        }
        let dl = theme::paint();
        fill(&dl, on.min, on.max, t::WINDOW);
        let at = on.min[0] + state.across / most * (w - wide);
        fill(
            &dl,
            [at, on.min[1] + 1.0],
            [at + wide, on.max[1] - 1.0],
            on.ease(t::GRIP, t::BUTTON_HOVER, t::BUTTON_PRESS),
        );
    }

    /// The press under way, wherever the pointer has gone.
    fn pressing(&self, ui: &Ui, state: &mut Cells) -> Option<GridHit> {
        let mut press = state.press?;
        if ui.is_key_pressed(Key::Escape) {
            (state.press, state.now) = (None, None);
            return None;
        }
        let [dx, dy] = ui.mouse_drag_delta_with_threshold(MouseButton::Left, 0.0);
        press.moved |= dx.hypot(dy) > SLOP;
        if let Some((ends, from, step)) = press.slides.filter(|_| press.moved) {
            // Shift goes a tenth as fast.
            state.now = Some(slid(
                from,
                if ui.io().key_shift() { dx * 0.1 } else { dx },
                ends,
                step,
            ));
        }
        state.press = Some(press);
        if ui.is_mouse_down(MouseButton::Left) {
            return None;
        }
        state.press = None;
        if let Some(now) = state.now.take() {
            if (self.cell)(press.spot).off.is_some() {
                return None;
            }
            return press
                .slides
                .filter(|(_, from, _)| *from != now)
                .map(|_| GridHit::Slid(now));
        }
        if press.carries && press.moved {
            return state.lands.take().map(GridHit::Carried);
        }
        if press.opens && !press.moved && state.at == press.spot {
            self.open(state, None);
        }
        None
    }

    /// Open the cell or the heading under the cursor, with what was typed.
    fn open(&self, state: &mut Cells, typed: Option<String>) {
        if state.head {
            let head = &self.heads[state.at.col];
            if head.renames {
                state.typing = Some(Typing::new(&head.words, typed));
            }
            return;
        }
        let cell = (self.cell)(state.at);
        if cell.off.is_some() {
            return;
        }
        let number = typed
            .as_ref()
            .is_some_and(|w| w.starts_with(|c: char| c.is_ascii_digit() || c == '.' || c == '-'));
        let number = number && cell.counts();
        match cell.takes {
            Takes::Nothing if !number => {}
            Takes::Choice if !number => state.list = Some(Typing::new("", typed)),
            _ => state.typing = Some(Typing::new(&cell.words, typed)),
        }
    }

    fn keyed(&self, ui: &Ui, state: &mut Cells, on: &Touch, height: f32) -> Option<GridHit> {
        if !ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::CHILD_WINDOWS) {
            state.keys = false;
            return None;
        }
        let mine = on.focused || (state.keys && !keys::steering());
        let busy = state.typing.is_some()
            || state.list.is_some()
            || crate::ui::interact::text_active(ui)
            || crate::ui::kit::touch::posed().is_some();
        if !mine || busy || popup_open(ui) {
            return None;
        }
        let key = |k: Key| {
            if on.focused {
                on.key(ui, k)
            } else {
                ui.is_key_pressed(k)
            }
        };
        let io = ui.io();
        let (command, shift) = (io.key_super() || io.key_ctrl(), io.key_shift());
        if command {
            if key(Key::C) && !state.head {
                let cols = state.cols();
                crate::ui::interact::copy_table(state.rows().map(|row| {
                    cols.clone().map(|col| {
                        let spot = Spot { row, col };
                        if !state.holds(spot) {
                            return String::new();
                        }
                        let cell = (self.cell)(spot);
                        match (cell.words.is_empty(), cell.note.is_empty()) {
                            (true, _) => cell.note,
                            (_, true) => cell.words,
                            _ => format!("{} {}", cell.words, cell.note),
                        }
                    }).collect()
                }));
                return Some(GridHit::Copy);
            }
            if key(Key::V) {
                return Some(GridHit::Paste);
            }
            if key(Key::A) && !state.head {
                state.mixed = None;
                state.from = Spot::default();
                state.at = Spot {
                    row: self.rows - 1,
                    col: self.heads.len() - 1,
                };
                return Some(GridHit::Moved);
            }
            return None;
        }
        if (Touch { focused: mine, ..*on }).menu_key(ui) {
            state.menu = Some(on.rect());
            keys::take();
            return None;
        }
        let page = (self.heads.len() as isize, (height / size::row()).floor().max(1.0) as isize);
        let steps = [
            (Key::UpArrow, [-1, 0]),
            (Key::DownArrow, [1, 0]),
            (Key::LeftArrow, [0, -1]),
            (Key::RightArrow, [0, 1]),
            (Key::Home, [0, -page.0]),
            (Key::End, [0, page.0]),
            (Key::PageUp, [-page.1, 0]),
            (Key::PageDown, [page.1, 0]),
        ];
        if let Some((_, by)) = steps.into_iter().find(|(k, _)| key(*k)) {
            if !io.key_alt() {
                state.step(by, shift, [self.rows, self.heads.len()]);
                return Some(GridHit::Moved);
            }
        }
        // Return and Space while it has the ring are the part's own press.
        let entered = if on.focused {
            on.clicked && !ui.is_mouse_released(MouseButton::Left)
        } else {
            ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter)
        };
        if entered {
            if let Some(n) = state.heading() {
                return if on.focused {
                    None
                } else {
                    Some(GridHit::Head(n))
                };
            }
            self.open_by_key(state, None);
            return None;
        }
        if super::rename::pressed(ui) {
            self.open_by_key(state, None);
            return None;
        }
        if !state.head && (key(Key::Delete) || key(Key::Backspace)) {
            return Some(GridHit::Clear);
        }
        let typed = typed_now();
        if !state.head && typed.starts_with(|c: char| c.is_alphanumeric() || c == '.' || c == '-') {
            self.open_by_key(state, Some(typed));
        }
        None
    }

    /// Open it, the arrows and Return going to its list.
    fn open_by_key(&self, state: &mut Cells, typed: Option<String>) {
        self.open(state, typed);
        if state.list.is_some() {
            keys::take();
        }
    }

    /// The page's menu, beside the cell or heading that opened it.
    fn menus(&self, ui: &Ui, state: &mut Cells) {
        let Some(rows) = self.menu else { return };
        let menu = format!("##{}-menu", self.id);
        if let Some(rect) = state.menu.take() {
            menu::open_at(ui, &menu, Some(rect));
        }
        if let Some(_open) = menu::popup(ui, &menu) {
            rows(state.heading().map_or(Place::Cell(state.at), Place::Head));
        }
    }

    /// The open list, under the cell.
    fn choosing(&self, ui: &Ui, state: &mut Cells, on: &Touch) -> Option<GridHit> {
        state.over = None;
        let list = format!("##{}-list", self.id);
        let mut find = state.list.take()?;
        if !find.drawn {
            popup_anchor::open_popup_from(
                ui,
                &list,
                Rect {
                    min: on.min,
                    max: on.max,
                },
            );
        }
        let Some(_list) = menu::popup(ui, &list) else {
            state.refocus = true;
            return None;
        };
        let cell = (self.cell)(state.at);
        if cell.off.is_some() {
            ui.close_current_popup();
            state.refocus = true;
            return None;
        }
        let Some(picked) = self.list(
            ui,
            state,
            &mut find,
            (on.max[0] - on.min[0]).max(180.0),
            cell,
        ) else {
            state.list = Some(find);
            return None;
        };
        ui.close_current_popup();
        state.refocus = true;
        picked
    }

    /// The open list: a search, and the choices with its words. Return
    /// picks the first, or in a cell with a number stores the number
    /// typed. Answers when it is over, with what was asked.
    fn list(
        &self,
        ui: &Ui,
        state: &mut Cells,
        find: &mut Typing,
        w: f32,
        cell: Cell,
    ) -> Option<Option<GridHit>> {
        let opening = !find.drawn;
        let numbers = cell.counts();
        let on = cell.words;
        let tip = Tip::new("Find a choice", "Shows only the choices with these words");
        let enter =
            !opening && (ui.is_key_pressed(Key::Enter) || ui.is_key_pressed(Key::KeypadEnter));
        let ended = type_in(
            ui,
            &format!("##{}-find", self.id),
            tip,
            "Find a choice",
            find,
            w,
            true,
        );
        let words = find.text.trim();
        if numbers && is_number(words) {
            field::note(ui, "Return sets the number");
            if enter {
                return Some(Some(GridHit::Typed(words.to_owned())));
            }
            return (ended == Some(Ended::Dropped)).then_some(None);
        }
        let choices = (self.choices)(state.at);
        let hits: Vec<usize> = (0..choices.len())
            .filter(|n| words.is_empty() || find::fits(&choices[*n], words).is_some())
            .collect();
        let mut picked = None;
        let h = hits.len().clamp(1, LIST_ROWS) as f32 * size::dialog_row();
        scroll(ui, &format!("##{}-found", self.id), [w, h], || {
            if hits.is_empty() {
                field::note(ui, "None by that name");
            }
            for (at, n) in hits.iter().enumerate() {
                let id = format!("{}-choice-{n}", self.id);
                let row = MenuRow::new(&id, &choices[*n])
                    .radio(choices[*n] == on)
                    .show(ui);
                if ui.is_item_hovered() {
                    state.over = Some(*n);
                }
                if opening && choices[*n] == on {
                    ui.set_scroll_here_y(0.5);
                }
                if row || (enter && at == 0 && !words.is_empty()) {
                    picked = Some(*n);
                }
            }
        });
        let over = ended == Some(Ended::Dropped) || (ended.is_some() && enter);
        (picked.is_some() || over).then_some(picked.map(GridHit::Chose))
    }
}

fn cell_inks(cell: &Cell, lit: bool) -> [[f32; 4]; 2] {
    if cell.off.is_some() {
        [t::DISABLED; 2]
    } else if lit {
        [t::ON_SELECTED, t::ON_SELECTED_NOTE]
    } else if cell.lit {
        [t::TEXT, t::LABEL]
    } else {
        [if cell.dim { t::DIM } else { t::TEXT }, t::DIM]
    }
}

/// `25`, `25%`, `.5`.
fn is_number(words: &str) -> bool {
    let words = words.trim_end_matches('%').trim();
    words.starts_with(|c: char| c.is_ascii_digit() || c == '.') && words.parse::<f32>().is_ok()
}

#[cfg(test)]
#[path = "grid_tests.rs"]
mod tests;
