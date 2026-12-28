//! Tag lists pick an entry in their title. The HUD's Pieces pane keeps
//! its rows on the page. Both use the same selection, drag and commands.
mod title;
pub(crate) use title::Title;

use std::cell::RefCell;
use std::collections::BTreeSet;

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, PopupQueryFlags, Ui};

use super::button::{Button, Tone, Tool};
use super::drag::{self, Cargo, Carried};
use super::field::TextField;
use super::form::{self, Head};
use super::icon::Icon;
use super::menu::{self, MenuRow};
use super::pane::Splitter;
use super::row::{row_fill, row_lit};
use super::selection::{self, Bounds, Drag, Follow};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, label, line, mid, scroll, text, tight, touch};
use crate::theme;
use crate::ui::interact::list_step;

/// The rows a long list shows at first, and in full before it scrolls.
const FEW: usize = 6;
const FULL: f32 = 20.0;
/// The room a row's grip and its number take.
const GRIP_W: f32 = 5.0;
const GRIP_H: f32 = 12.0;
const NUMBER_W: f32 = 20.0;
const FRAME: f32 = 1.0;
const FOOT_H: f32 = 28.0;
const GRIP_INK: [f32; 4] = t::GRIP_INK;

/// What a list has picked and shows, kept by the page that shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Picked {
    /// The entry whose fields show.
    pub on: usize,
    pub all: BTreeSet<usize>,
    /// Where a Shift press extends from.
    from: usize,
    /// The last frame this list held the keys.
    keys: Option<usize>,
    /// Every entry shows, in a frame this tall (0 for its usual height).
    full: bool,
    height: f32,
    find: String,
    number: String,
    /// An entry to bring into sight.
    go: Option<usize>,
    side: title::Side,
    search: title::Matches,
    preview: Option<usize>,
    menu_origin: Option<usize>,
    sweep: Option<Drag<(usize, usize, BTreeSet<usize>)>>,
}

impl Picked {
    pub(crate) fn one(on: usize) -> Self {
        Self { on, all: BTreeSet::from([on]), from: on, ..Self::default() }
    }

    /// Press entry `n`: alone, with Command (`toggle`), or with Shift
    /// (`extend`).
    fn press(&mut self, n: usize, toggle: bool, extend: bool, found: Option<&[usize]>) {
        if !toggle {
            self.all.clear();
        }
        if extend {
            if let Some(found) = found {
                let at = position(Some(found), n).expect("a picked row is in the list");
                let from = position(Some(found), self.from).or_else(|| position(Some(found), self.on)).unwrap_or(at);
                self.from = found[from];
                self.all.extend(found[from.min(at)..=from.max(at)].iter().copied());
            } else {
                self.all.extend(self.from.min(n)..=self.from.max(n));
            }
            self.on = n;
        } else {
            if !self.all.remove(&n) || self.all.is_empty() {
                self.all.insert(n);
                self.on = n;
            } else {
                self.on = self.all.range(..n).next_back().or_else(|| self.all.first()).copied().unwrap_or(n);
            }
            self.from = self.on;
        }
    }

    /// Follow a page that keeps the entry shown and the picked itself.
    pub(crate) fn follow(&mut self, on: usize, all: impl IntoIterator<Item = usize>) {
        if on != self.on {
            self.full |= on >= FEW;
            self.go = Some(on);
            self.from = on;
        }
        self.on = on;
        self.all = all.into_iter().collect();
        if self.all.is_empty() {
            self.all.insert(on);
        }
    }

    /// Keep to a list of `count` entries.
    fn fit(&mut self, count: usize) {
        self.all.retain(|n| *n < count);
        self.on = self.on.min(count.saturating_sub(1));
        self.from = self.from.min(count.saturating_sub(1));
        if self.all.is_empty() && count > 0 {
            self.all.insert(self.on);
        }
    }

    fn swept(&mut self, mode: selection::Mode, before: &BTreeSet<usize>, hits: impl IntoIterator<Item = usize>, end: Option<usize>) -> bool {
        let mut all = mode.apply(before, hits);
        // A block shows the fields of one entry whenever it has any.
        // Keep that entry when a toggle would leave nothing to show.
        if all.is_empty() {
            all.insert(self.on);
        }
        let on = end.filter(|n| all.contains(n)).or_else(|| all.first().copied()).unwrap_or(self.on);
        let changed = self.on != on || self.all != all;
        (self.on, self.from, self.all) = (on, on, all);
        changed
    }

    /// Show entry `n`, picked alone, wherever it is in the list.
    fn go_to(&mut self, n: usize) {
        self.press(n, false, false, None);
        self.full |= n >= FEW;
        self.go = Some(n);
    }

    fn select_all(&mut self, count: usize, found: Option<&[usize]>) {
        self.all = match found {
            Some(found) => found.iter().copied().collect(),
            None => (0..count).collect(),
        };
        if !self.all.contains(&self.on) && let Some(n) = self.all.first().copied() {
            self.on = n;
            self.go = Some(n);
        }
        self.from = self.on;
    }

    fn focus(&mut self, frame: usize, focused: bool, clicked: bool, leave: bool) {
        self.keys = self.keys.filter(|seen| focused && !clicked && !leave && frame.saturating_sub(*seen) <= 1)
            .map(|_| frame);
    }
}

/// A row's position in the filtered order, or its entry number in the full list.
fn position(found: Option<&[usize]>, n: usize) -> Option<usize> {
    found.map_or(Some(n), |f| f.iter().position(|&entry| entry == n))
}

/// What was asked of the list. What is done to entries is done to all of
/// [`Picked::all`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ListHit {
    /// Another entry's fields show, or more are picked.
    Picked,
    /// A new entry at the end.
    Add,
    Copy,
    /// Paste what was copied before entry `.0`.
    Paste(usize),
    /// A new entry before entry `.0`.
    Insert(usize),
    Duplicate,
    Delete,
    /// The picked go before entry `.0`, copied when `.1`.
    Move(usize, bool),
}

/// The commands of a list: its name, what it does, its icon and its keys.
const COMMANDS: [(&str, &str, Icon, &str, Key); 8] = [
    ("Add", "Puts a new entry at the end", Icon::Add, "", Key::None),
    ("Insert above", "Puts a new entry before this one", Icon::New, "Shift+Insert", Key::Insert),
    ("Insert below", "Puts a new entry after this one", Icon::Insert, "Insert", Key::Insert),
    ("Copy", "Copies the picked entries", Icon::Copy, "Cmd+C", Key::C),
    ("Paste", "Pastes the copied entries after this one", Icon::Paste, "Cmd+V", Key::V),
    ("Duplicate", "Copies the picked entries in place", Icon::Duplicate, "Cmd+D", Key::D),
    ("Delete", "Takes the picked entries away", Icon::Close, "Delete", Key::Delete),
    ("Select all", "Selects all matching entries", Icon::Done, "Cmd+A", Key::A),
];
const ADD: usize = 0;
const ABOVE: usize = 1;
const BELOW: usize = 2;
const COPY: usize = 3;
const PASTE: usize = 4;
const DUPLICATE: usize = 5;
const DELETE: usize = 6;
const ALL: usize = 7;

fn answer(command: usize, picked: &mut Picked, count: usize, found: Option<&[usize]>) -> ListHit {
    let after = (picked.on + 1).min(count);
    match command {
        ADD => ListHit::Add,
        ABOVE => ListHit::Insert(picked.on),
        BELOW => ListHit::Insert(after),
        COPY => ListHit::Copy,
        PASTE => ListHit::Paste(after),
        DUPLICATE => ListHit::Duplicate,
        DELETE => ListHit::Delete,
        _ => {
            picked.select_all(count, found);
            ListHit::Picked
        }
    }
}

/// An entry's row: its name, and the facts that tell it from its
/// neighbours.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub facts: String,
}

thread_local! {
    /// The entries the search of an open list finds, for the words typed.
    static FOUND: RefCell<Option<(String, String, (usize, u64), Vec<usize>)>> = const { RefCell::new(None) };
}

/// A block of a tag.
#[derive(Clone, Copy)]
pub(crate) struct BlockList<'a> {
    pub id: &'a str,
    pub words: &'a str,
    pub count: usize,
    /// Entry height for layout, scrolling, hit testing and keyboard navigation.
    pub pitch: f32,
    /// Entry `n`'s row, asked for only when it is in sight or searched.
    pub entry: &'a dyn Fn(usize) -> Entry,
    /// Goes up when an entry's name or facts may have changed.
    pub rev: u64,
    /// Why nothing can be pasted, why it can take no more, and why nothing
    /// can be changed.
    pub paste_off: Option<&'a str>,
    pub grow_off: Option<&'a str>,
    pub off: Option<&'a str>,
    /// Words after its name, in place of how many entries it has.
    pub note: &'a str,
    /// The page's own row cursor is on its header, and on its entries.
    pub here: [bool; 2],
    /// The page answers the keys itself.
    pub keyed: bool,
    /// The tag form gives the list focus when `keyed` is false and handles
    /// clipboard, duplicate and Backspace itself.
    pub form_keys: bool,
    /// The page records the source of a drag for other compatible lists.
    pub carry: Option<&'a dyn Fn(usize)>,
    /// Runs with the header's part the last item: its menu, a drop.
    pub head: Option<&'a dyn Fn(&Touch)>,
    /// More commands for an entry and the one shown before its menu opened.
    pub menu: Option<&'a dyn Fn(usize, usize)>,
}

impl<'a> BlockList<'a> {
    pub(crate) fn new(id: &'a str, words: &'a str, count: usize, entry: &'a dyn Fn(usize) -> Entry) -> Self {
        Self { id, words, count, pitch: size::form_row(), entry, rev: 0, paste_off: None, grow_off: None, off: None, note: "", here: [false; 2], keyed: false, form_keys: false, carry: None, head: None, menu: None }
    }

    /// A page whose main content is the rows themselves.
    pub(crate) fn show_rows(&self, ui: &Ui, picked: &mut Picked, open: &mut bool, body: impl FnOnce()) -> Option<ListHit> {
        picked.fit(self.count);
        let some = picked.all.len();
        let words = if some > 1 { format!("{some} picked") } else { String::new() };
        let words_w = if some > 1 { ui.calc_text_size(&words)[0] + space::edge() } else { 0.0 };
        let tools_w = 6.0 * size::TOOL + words_w + space::icon();
        let state = RefCell::new((picked, None));
        let count = crate::ui::kit::words::thousands(self.count);
        let note = if self.note.is_empty() { count.as_str() } else { self.note };
        let head = Head { id: self.id, words: self.words, note, ink: None, here: self.here[0], tools_w };
        head.show(
            ui,
            open,
            |on| {
                if let Some(head) = self.head {
                    head(on);
                }
            },
            || {
                let (picked, hit) = &mut *state.borrow_mut();
                *hit = self.tools(ui, picked);
                let [x, y] = ui.cursor_screen_pos();
                text(ui, &theme::paint(), x + space::icon(), y, size::TOOL, words_w + 1.0, t::DIM, &words);
            },
            || {
                let (picked, hit) = &mut *state.borrow_mut();
                let rows = BlockList { pitch: size::row(), ..*self };
                *hit = rows.rows(ui, picked).or(*hit);
                if self.count > 0 {
                    body();
                }
            },
        );
        if !*open {
            state.borrow_mut().0.keys = None;
            state.borrow_mut().0.sweep = None;
        }
        state.into_inner().1
    }

    fn why(&self, command: usize, found: Option<&[usize]>) -> Option<&str> {
        let empty = (self.count == 0).then_some("The block has no entries");
        match command {
            COPY => empty,
            ALL => empty.or(found.is_some_and(<[usize]>::is_empty).then_some("No entries match the search")),
            PASTE => self.off.or(self.grow_off).or(self.paste_off),
            ADD | ABOVE | BELOW => self.off.or(self.grow_off),
            DUPLICATE => self.off.or(empty).or(self.grow_off),
            _ => self.off.or(empty),
        }
    }

    fn tools(&self, ui: &Ui, picked: &mut Picked) -> Option<ListHit> {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, mid(y, size::field(), size::TOOL)]);
        let mut hit = None;
        for n in [ADD, BELOW, COPY, PASTE, DUPLICATE, DELETE] {
            let (words, does, icon, keys, _) = COMMANDS[n];
            let id = format!("{}-tool-{n}", self.id);
            let tool = Tool::new(&id, icon, words, does).key(Bound::Focused(keys)).off(self.why(n, None));
            if tool.show(ui) {
                hit = Some(answer(n, picked, self.count, None));
            }
            ui.same_line_with_spacing(0.0, 0.0);
        }
        hit
    }

    fn rows(&self, ui: &Ui, picked: &mut Picked) -> Option<ListHit> {
        let [x, y] = ui.cursor_screen_pos();
        let w = form::section_width(ui);
        let dl = theme::paint();
        if self.count == 0 {
            picked.keys = None;
            picked.sweep = None;
            let b = [x + w, y + self.pitch + 2.0 * FRAME];
            fill(&dl, [x, y], b, t::LIST);
            line(&dl, [x, y], b, t::FIELD_LINE);
            text(ui, &dl, x + FRAME + space::edge(), y + FRAME, self.pitch, w - 2.0 * (FRAME + space::edge()), t::DIM, "No entries");
            end_at(ui, [x, b[1] + space::icon()]);
            return None;
        }
        let found = self.found(picked);
        let long = self.count > FEW;
        let total = found.as_ref().map_or(self.count, Vec::len);
        let shown = if picked.full { total } else { total.min(FEW) };
        let most = shown as f32 * self.pitch;
        let usual = most.min(FULL * self.pitch);
        let h = if picked.full && picked.height > 0.0 { picked.height.min(most) } else { usual }.max(self.pitch);
        let rows_at = [x + FRAME, y + FRAME];
        let rows_end = [x + w - FRAME, rows_at[1] + h];
        let b = [x + w, rows_end[1] + FRAME + if long { FOOT_H } else { 0.0 }];
        fill(&dl, [x, y], b, t::LIST);
        let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        let mut hit = None;
        ui.set_cursor_screen_pos(rows_at);
        scroll(ui, &format!("##{}-rows", self.id), [w - 2.0 * FRAME, h], || {
            let popup = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
            let clicked = [MouseButton::Left, MouseButton::Right, MouseButton::Middle]
                .into_iter().any(|button| ui.is_mouse_clicked(button));
            let frame = ui.frame_count();
            let window = ui.is_window_focused() && !popup;
            let leave = ui.is_key_pressed(Key::Tab) || ui.is_key_pressed(Key::Escape);
            picked.focus(frame, window, clicked, leave);
            hit = self.in_sight(ui, picked, found.as_deref(), shown, h, focused);
            if !self.keyed && hit.is_none() && !popup && (window && picked.keys == Some(frame) || self.form_keys && focused)
                && !ui.io().want_text_input() && !ui.is_any_item_active() && !drag::carrying()
                && crate::ui::kit::touch::posed().is_none()
            {
                hit = self.keyed(ui, picked, found.as_deref(), h);
            }
        });
        if long {
            ui.set_cursor_screen_pos([rows_at[0], rows_end[1]]);
            hit = self.foot(ui, picked, w - 2.0 * FRAME, true, false).or(hit);
        }
        line(&dl, [x, y], b, t::FIELD_LINE);
        if self.here[1] {
            finish(ui, &dl, rows_at, rows_end, true, false);
        }
        end_at(ui, [x, b[1]]);
        if picked.full && most > FEW as f32 * self.pitch {
            let mut tall = h;
            let id = format!("{}-height", self.id);
            let edge = Splitter { id: &id, upright: false, length: w, after: false, usual: &[usual], ends: [self.pitch * 3.0, most] };
            if edge.show(ui, &mut tall) {
                picked.height = tall;
            }
        }
        end_at(ui, [x, ui.cursor_screen_pos()[1] + space::icon()]);
        hit
    }

    /// The entries the search finds, or `None` with nothing typed.
    fn found(&self, picked: &Picked) -> Option<Vec<usize>> {
        let typed = picked.find.trim();
        if typed.is_empty() {
            return None;
        }
        FOUND.with(|f| {
            let mut f = f.borrow_mut();
            let fresh = f.as_ref().is_some_and(|(id, words, count, _)| id == self.id && words == typed && *count == (self.count, self.rev));
            if !fresh {
                let all = (0..self.count)
                    .filter(|n| {
                        let e = (self.entry)(*n);
                        super::find::fits(&format!("{n} {} {}", e.name, e.facts), typed).is_some()
                    })
                    .collect();
                *f = Some((self.id.to_owned(), typed.to_owned(), (self.count, self.rev), all));
            }
            f.as_ref().map(|(.., all)| all.clone())
        })
    }

    /// The rows the frame shows, and no others.
    fn in_sight(&self, ui: &Ui, picked: &mut Picked, found: Option<&[usize]>, shown: usize, h: f32, focused: bool) -> Option<ListHit> {
        let [x, y] = ui.cursor_screen_pos();
        let row = |n: usize| found.map_or(n, |f| f[n]);
        if let Some(to) = picked.go.take() {
            let at = position(found, to);
            if let Some(at) = at {
                ui.set_scroll_y((at as f32 * self.pitch - (h - self.pitch) * 0.5).max(0.0));
                crate::perf::keep_drawing("entry list scroll");
            }
        }
        let w = ui.content_region_avail()[0];
        let [a, b] = selection::window(ui);
        let view = [[x, a[1]], [x + w, b[1]]];
        let grip = if self.off.is_none() && found.is_none() { size::ICON } else { 0.0 };
        let can_start = if ui.io().mouse_pos()[1] < y + shown as f32 * self.pitch { x + grip } else { x };
        if !drag::carrying() && crate::ui::kit::touch::posed().is_none() && selection::pressed(ui, [[can_start, a[1]], view[1]]) {
            let p = ui.io().mouse_pos();
            picked.sweep = Some(Drag::new(ui, [p[0] - x, p[1] - y], (picked.on, picked.from, picked.all.clone())));
            picked.keys = Some(ui.frame_count());
        }
        let (swept, paint, mut hit) = self.sweep(ui, picked, view, [x, y], shown, &row);
        for at in in_sight(ui.scroll_y(), h, shown, self.pitch) {
            ui.set_cursor_screen_pos([x, y + at as f32 * self.pitch]);
            hit = self.row(ui, picked, row(at), w, found, focused, swept).or(hit);
        }
        // Reordering is by place, so only the whole list, as it is, takes it.
        if found.is_none() && self.off.is_none() {
            let b = [x + w, y + shown as f32 * self.pitch];
            let copies = drag::copies(ui);
            let dropped = drag::land_between(ui, [x, y], b, self.pitch, |c| match &c.what {
                Cargo::Entry { of, key } if of == self.id && key.parse::<usize>().is_ok_and(|n| n < self.count) => {
                    Some(if copies {
                        self.grow_off.map_or_else(|| Ok("Copy here".into()), |why| Err(why.into()))
                    } else {
                        Ok("Move here".into())
                    })
                }
                _ => None,
            });
            if let Some((slot, carried)) = dropped
                && let Cargo::Entry { key, .. } = carried.what
                && let Ok(n) = key.parse()
            {
                if !picked.all.contains(&n) {
                    picked.press(n, false, false, None);
                }
                hit = Some(ListHit::Move(slot, copies));
            }
        }
        if let Some(bounds) = paint {
            selection::paint(view, bounds);
        }
        drag::scroll_near_edge(ui);
        end_at(ui, [x, y + shown as f32 * self.pitch]);
        hit
    }

    fn sweep(&self, ui: &Ui, picked: &mut Picked, view: Bounds, [x, y]: [f32; 2], shown: usize, row: impl Fn(usize) -> usize) -> (bool, Option<Bounds>, Option<ListHit>) {
        let Some(mut sweep) = picked.sweep.take() else { return (false, None, None) };
        match sweep.follow(ui) {
            Follow::Click => (false, None, None),
            Follow::Waiting => {
                picked.sweep = Some(sweep);
                (false, None, None)
            }
            Follow::Cancelled => {
                (picked.on, picked.from, picked.all) = sweep.before;
                picked.fit(self.count);
                (true, None, Some(ListHit::Picked))
            }
            Follow::Box { point, done } => {
                if !done {
                    selection::scroll(ui, point, view);
                }
                let to = selection::clamp(point, view)[1] - y;
                let hits = selection::rows(sweep.from[1], to, self.pitch, shown).map(&row);
                let end = selection::rows(to, to, self.pitch, shown).next().map(&row);
                let hit = picked.swept(sweep.mode, &sweep.before.2, hits, end).then_some(ListHit::Picked);
                let drawn = selection::bounds([x + sweep.from[0], y + sweep.from[1]], selection::clamp(point, view));
                if !done {
                    picked.sweep = Some(sweep);
                }
                (true, (!done).then_some(drawn), hit)
            }
        }
    }

    fn row(&self, ui: &Ui, picked: &mut Picked, n: usize, w: f32, found: Option<&[usize]>, focused: bool, swept: bool) -> Option<ListHit> {
        let entry = (self.entry)(n);
        let id = format!("{}-{n}", self.id);
        let name = if entry.name.is_empty() { "Unnamed" } else { &entry.name };
        let [x, y] = ui.cursor_screen_pos();
        let does = if found.is_none() { "Drag to select entries. Drag a grip to move them." } else { "Drag to select matching entries." };
        let tip = Tip::new(name, self.off.unwrap_or(does)).note(&entry.facts).row();
        let on = tight(ui, || touch(ui, &label(name, &id), [w, self.pitch], &tip));
        let is = picked.preview.map_or_else(|| picked.all.contains(&n), |at| at == n || (picked.all.len() > 1 && picked.all.contains(&n)));
        let lit = row_lit(&on, is, focused);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, row_fill(&on, is, focused));
        if picked.side.visible && n == picked.on {
            fill(&dl, on.min, [x + 3.0, on.max[1]], if lit { t::ON_SELECTED } else { t::ACCENT });
        }
        let mut grid = super::row::RowGrid::new(ui, x, w, 0, 0.0);
        let grip = mid(grid.icon, size::ICON, GRIP_W);
        let top = mid(y, self.pitch, GRIP_H);
        let grip_ink = if lit { t::ON_SELECTED } else if self.off.is_some() { theme::faded(GRIP_INK, super::row::DISABLED_ICON) } else { GRIP_INK };
        if !picked.side.visible || on.hovered || on.held {
            super::pane::grip(&dl, [grip, top], [grip + GRIP_W, top + GRIP_H], grip_ink);
        }
        let number = grid.name;
        let column = NUMBER_W.max(ui.calc_text_size(self.count.saturating_sub(1).to_string())[0]);
        let number_words = n.to_string();
        let number_w = ui.calc_text_size(&number_words)[0];
        let number_ink = if lit { t::ON_SELECTED } else { t::DIM };
        text(ui, &dl, number + column - number_w, y, self.pitch, number_w + 1.0, number_ink, &number_words);
        grid.name = number + column + space::word();
        super::audit::row(ui, &id, grid, y, self.pitch);
        let fit = grid.fit(ui, name, &entry.facts);
        let note_ink = if lit { t::ON_SELECTED_NOTE } else { t::DIM };
        let name_ink = if lit { t::ON_SELECTED } else if entry.name.is_empty() { t::DIM } else { t::TEXT };
        {
            let _bold = (picked.side.visible && n == picked.on).then(|| super::words::push_bold(ui));
            text(ui, &dl, grid.name, y, self.pitch, fit.room, name_ink, name);
        }
        text(ui, &dl, fit.x, y, self.pitch, fit.width, note_ink, fit.value);
        on.ring(ui, &dl, lit);
        self.pressed(ui, picked, n, &on, name, found, swept)
    }

    fn pressed(&self, ui: &Ui, picked: &mut Picked, n: usize, on: &Touch, name: &str, found: Option<&[usize]>, swept: bool) -> Option<ListHit> {
        let io = ui.io();
        let mut hit = None;
        let menu = on.asks_menu(ui);
        if crate::ui::kit::touch::posed().is_none() && (on.pressed || on.focused || menu) {
            picked.keys = Some(ui.frame_count());
        }
        if on.clicked && !swept && !drag::carrying() {
            picked.press(n, io.key_super() || io.key_ctrl(), io.key_shift(), found);
            hit = Some(ListHit::Picked);
        } else if menu {
            picked.menu_origin = Some(picked.on);
            if picked.all.contains(&n) {
                picked.on = n;
            } else {
                picked.press(n, false, false, found);
            }
            hit = Some(ListHit::Picked);
        }
        if self.off.is_none() && found.is_none() && picked.sweep.is_none() && !swept {
            drag::carry(ui, on, || {
                if let Some(carry) = self.carry {
                    carry(n);
                }
                Carried {
                    what: Cargo::Entry { of: self.id.to_owned(), key: n.to_string() },
                    name: name.to_owned(),
                    icon: Icon::Copy,
                    picture: None,
                    count: if picked.all.contains(&n) { picked.all.len() } else { 1 },
                }
            });
        }
        if let Some(_menu) = menu::context(ui, &format!("{}-{n}", self.id), on) {
            let from = picked.menu_origin.unwrap_or(n);
            hit = self.menu_at(ui, picked, found, n, from).or(hit);
        }
        hit
    }

    fn menu_at(&self, ui: &Ui, picked: &mut Picked, found: Option<&[usize]>, n: usize, from: usize) -> Option<ListHit> {
        let hit = self.commands(ui, picked, found);
        if let Some(more) = self.menu {
            menu::rule(ui);
            more(n, from);
        }
        hit
    }

    fn commands(&self, ui: &Ui, picked: &mut Picked, found: Option<&[usize]>) -> Option<ListHit> {
        let mut hit = None;
        for (n, (words, does, icon, keys, _)) in COMMANDS.iter().enumerate() {
            if n == COPY || n == DELETE {
                menu::rule(ui);
            }
            let keys = if self.form_keys && n == ADD { "+" } else { *keys };
            let row = MenuRow::new(words, words).does(does).icon(*icon).key(Bound::Own(keys)).off(self.why(n, found));
            if (if n == DELETE { row.danger() } else { row }).show(ui) {
                hit = Some(answer(n, picked, self.count, found));
            }
        }
        hit
    }

    fn keyed(&self, ui: &Ui, picked: &mut Picked, found: Option<&[usize]>, h: f32) -> Option<ListHit> {
        let io = ui.io();
        let (command, shift) = (io.key_super() || io.key_ctrl(), io.key_shift());
        let once = |key| ui.is_key_pressed_with_repeat(key, false);
        if !io.key_alt() {
            for (n, (.., key)) in COMMANDS.iter().enumerate().skip(1) {
                if self.form_keys && matches!(n, COPY | PASTE | DUPLICATE) {
                    continue;
                }
                let with = match n {
                    ABOVE => !command && shift,
                    BELOW | DELETE => !command && !shift,
                    _ => command && !shift,
                };
                let pressed = once(*key) || (n == DELETE && !self.form_keys && once(Key::Backspace));
                if with && pressed && self.why(n, found).is_none() {
                    return Some(answer(n, picked, self.count, found));
                }
            }
        }
        if io.key_alt() && !self.form_keys && found.is_none() && !command && !shift {
            let (first, last) = (*picked.all.first()?, *picked.all.last()?);
            let to = if once(Key::DownArrow) {
                (last + 1 < self.count).then_some(last + 2)
            } else if once(Key::UpArrow) {
                first.checked_sub(1)
            } else {
                None
            };
            return to.filter(|_| self.off.is_none()).map(|to| ListHit::Move(to, false));
        }
        let count = found.map_or(self.count, <[usize]>::len);
        let at = list_step(ui, position(found, picked.on), count, (h / self.pitch).floor().max(1.0) as usize)?;
        let to = found.map_or(at, |f| f[at]);
        picked.press(to, false, shift, found);
        picked.full |= at >= FEW;
        picked.go = Some(to);
        crate::perf::keep_drawing("entry list navigation");
        Some(ListHit::Picked)
    }

    /// Under a long list: all of it or a few, a search, and a number to go
    /// to.
    fn foot(&self, ui: &Ui, picked: &mut Picked, w: f32, expand: bool, focus_find: bool) -> Option<ListHit> {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, y + FOOT_H], t::WINDOW);
        fill(&dl, [x, y], [x + w, y + FRAME], t::FIELD_LINE);
        let all = format!("Show all {}", crate::ui::kit::words::thousands(self.count));
        let id = format!("{}-all", self.id);
        let (words, does) = if picked.full { ("Show fewer", "Shows only the first entries") } else { (all.as_str(), "Shows every entry in a frame that scrolls") };
        let button = Button::new(&id, words, does).tone(Tone::Link).beside_field();
        let link = if expand { button.natural(ui) } else { 0.0 };
        let [link, find, number] = foot_widths(w, link);
        let top = mid(y, FOOT_H, size::field());
        let right = x + w - space::icon();
        ui.set_cursor_screen_pos([x + space::icon() + space::WORD, top]);
        if expand && button.width(link).show(ui) {
            picked.full = !picked.full;
        }
        ui.set_cursor_screen_pos([right - number - space::icon() - find, top]);
        if focus_find {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find in list", "Shows only the entries with these words");
        if TextField::new(&format!("{}-find", self.id), tip, "Find in list", find).show(ui, &mut picked.find) {
            picked.full |= !picked.find.trim().is_empty();
        }
        ui.set_cursor_screen_pos([right - number, top]);
        let tip = Tip::new("Go to a number", "Picks the entry with this number and shows it").key(Bound::Focused("Return"));
        TextField::new(&format!("{}-number", self.id), tip, "Go to", number).show(ui, &mut picked.number);
        let mut hit = None;
        if super::field::returned(ui) {
            if let Some(n) = picked.number.trim().parse::<usize>().ok().filter(|n| *n < self.count) {
                picked.find.clear();
                picked.go_to(n);
                hit = Some(ListHit::Picked);
                picked.number.clear();
            } else {
                crate::ui::toast::stay(format!("Enter an entry number from 0 to {}", self.count.saturating_sub(1)));
            }
        }
        hit
    }
}

/// Keep the drawn widths when there is room, and share the space between
/// the three controls in a narrow pane.
fn foot_widths(w: f32, link: f32) -> [f32; 3] {
    let room = w - space::WORD - 4.0 * space::icon();
    let link = link.min(room * 0.5);
    let fields = room - link;
    let number = 64.0_f32.min(fields * 0.5);
    [link, 140.0_f32.min(fields - number), number]
}

/// The rows of `count` that a frame `h` tall scrolled to `top` shows.
fn in_sight(top: f32, h: f32, count: usize, pitch: f32) -> std::ops::Range<usize> {
    let first = (top / pitch).floor().max(0.0) as usize;
    let last = ((top + h) / pitch).ceil().max(0.0) as usize;
    first.min(count)..last.min(count)
}

/// Where each of `count` entries ends up when `picked` move before `to`:
/// the entries in their new order.
pub(crate) fn moved(count: usize, picked: &BTreeSet<usize>, to: usize) -> Vec<usize> {
    let stay = |range: std::ops::Range<usize>| range.filter(|n| !picked.contains(n)).collect::<Vec<_>>();
    let to = to.min(count);
    let mut order = stay(0..to);
    order.extend(picked.iter().copied().filter(|n| *n < count));
    order.extend(stay(to..count));
    order
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_pick_as_a_list_does() {
        let mut p = Picked::one(1);
        p.press(3, false, true, None);
        assert_eq!(p.all, BTreeSet::from([1, 2, 3]));
        p.press(0, false, true, None);
        assert_eq!(p.all, BTreeSet::from([0, 1]), "Shift extends from where it began");
        p.press(4, true, false, None);
        assert_eq!(p.all, BTreeSet::from([0, 1, 4]));
        p.press(1, true, false, None);
        assert_eq!(p.all, BTreeSet::from([0, 4]));
        assert_eq!(p.on, 0, "the current entry stays selected");
        p.fit(3);
        assert_eq!((p.all.clone(), p.on), (BTreeSet::from([0]), 0));
        p.press(0, true, false, None);
        assert_eq!(p.all, BTreeSet::from([0]), "one stays picked");
    }

    #[test]
    fn ranges_follow_the_filtered_order() {
        let found = Some(&[3, 10, 2, 8][..]);
        let mut p = Picked::one(3);
        p.press(2, false, true, found);
        assert_eq!(p.all, BTreeSet::from([2, 3, 10]));
        p.press(10, false, true, found);
        assert_eq!(p.all, BTreeSet::from([3, 10]));
        p.press(8, true, false, found);
        p.press(2, true, true, found);
        assert_eq!(p.all, BTreeSet::from([2, 3, 8, 10]));
    }

    #[test]
    fn a_box_combines_the_filtered_rows_with_the_starting_selection() {
        let mut picked = Picked::one(1);
        let before = BTreeSet::from([1, 4]);
        let filtered = [3, 4, 8, 12];
        let hits = selection::rows(2.0, size::ROW * 2.5, size::ROW, filtered.len());
        assert!(picked.swept(selection::Mode::Add, &before, filtered[hits.clone()].iter().copied(), Some(8)));
        assert_eq!((picked.on, &picked.all), (8, &BTreeSet::from([1, 3, 4, 8])));
        assert!(picked.swept(selection::Mode::Toggle, &before, filtered[hits].iter().copied(), Some(8)));
        assert_eq!((picked.on, &picked.all), (8, &BTreeSet::from([1, 3, 8])));
    }

    #[test]
    fn a_hidden_anchor_follows_the_current_match_or_starts_a_new_range() {
        let mut p = Picked::one(1);
        p.press(3, false, true, None);
        p.press(7, false, true, Some(&[3, 5, 7]));
        assert_eq!(p.all, BTreeSet::from([3, 5, 7]));
        p.press(9, false, true, Some(&[8, 9]));
        assert_eq!((p.on, p.from, p.all), (9, 9, BTreeSet::from([9])));
    }

    #[test]
    fn select_all_includes_every_match() {
        let mut p = Picked::one(0);
        p.select_all(10, Some(&[2, 5, 9]));
        assert_eq!((p.on, p.go, &p.all), (2, Some(2), &BTreeSet::from([2, 5, 9])));
        p.select_all(10, None);
        assert_eq!((p.on, p.all.len()), (2, 10));
        assert_eq!(position(Some(&[2, 5, 9]), 9), Some(2));
        assert_eq!(position(Some(&[2, 5, 9]), 4), None);
    }

    #[test]
    fn focus_ends_on_a_click_a_tab_or_an_absence() {
        let mut p = Picked::one(0);
        p.keys = Some(5);
        p.focus(6, true, false, false);
        assert_eq!(p.keys, Some(6));
        for (frame, focused, clicked, tab) in [
            (7, false, false, false),
            (7, true, true, false),
            (7, true, false, true),
            (8, true, false, false),
        ] {
            p.keys = Some(6);
            p.focus(frame, focused, clicked, tab);
            assert_eq!(p.keys, None);
        }
    }

    #[test]
    fn entries_move_together() {
        assert_eq!(moved(5, &BTreeSet::from([1, 3]), 5), [0, 2, 4, 1, 3]);
        assert_eq!(moved(5, &BTreeSet::from([3]), 0), [3, 0, 1, 2, 4]);
        assert_eq!(moved(3, &BTreeSet::from([1]), 1), [0, 1, 2]);
    }

    #[test]
    fn only_the_rows_in_sight_are_drawn() {
        for pitch in [size::row(), size::form_row()] {
            assert_eq!(in_sight(0.0, 20.0 * pitch, 312, pitch), 0..20);
            assert_eq!(in_sight(0.5 * pitch, 2.0 * pitch, 312, pitch), 0..3);
            assert_eq!(in_sight(310.0 * pitch, 2.0 * pitch, 312, pitch), 310..312);
            assert_eq!(in_sight(0.0, 20.0 * pitch, 3, pitch), 0..3);
        }
    }

    #[test]
    fn the_list_footer_fits_between_its_edges() {
        assert_eq!(foot_widths(320.0, 72.0), [72.0, 140.0, 64.0]);
        assert_eq!(foot_widths(120.0, 72.0), [48.0, 24.0, 24.0]);
    }

    #[test]
    fn going_to_a_number_opens_the_list() {
        let mut p = Picked::one(0);
        p.go_to(4);
        assert!(!p.full);
        p.go_to(200);
        assert!(p.full);
        assert_eq!((p.on, p.go), (200, Some(200)));
    }
}
