//! A tag block as a list of its entries: a header whose tools work on
//! every picked row, the first six rows, then **Show all 312** with a
//! search and a box that goes to a number. Shown in full it scrolls in its
//! own frame and draws only the rows in sight. Everything done to entries
//! is done alike by the pointer, the keys and the right-click menu
//! (docs/apps/studio/component-kit.md, "Lists of entries").

use std::cell::RefCell;
use std::collections::BTreeSet;

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, Ui};

use super::button::{Button, Tone, Tool};
use super::drag::{self, Cargo, Carried};
use super::field::TextField;
use super::form::{self, Head};
use super::icon::Icon;
use super::menu::{self, MenuRow};
use super::pane::Splitter;
use super::row::{row_fill, row_lit};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, label, line, mid, scroll, text, tight, touch};
use crate::theme;

/// The rows a long list shows at first, and in full before it scrolls.
const FEW: usize = 6;
const FULL: f32 = 20.0;
/// The room a row's grip and its number take.
const GRIP_W: f32 = 5.0;
const GRIP_H: f32 = 12.0;
const NUMBER_W: f32 = 20.0;
const FRAME: f32 = 1.0;
const FOOT_H: f32 = 28.0;
const GRIP_INK: [f32; 4] = [95.0 / 255.0, 95.0 / 255.0, 100.0 / 255.0, 1.0];

/// What a list has picked and shows, kept by the page that shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Picked {
    /// The entry whose fields show.
    pub on: usize,
    pub all: BTreeSet<usize>,
    /// Where a Shift press extends from.
    from: usize,
    /// The list has the keys: it was pressed last.
    keys: bool,
    /// Every entry shows, in a frame this tall (0 for its usual height).
    full: bool,
    height: f32,
    find: String,
    number: String,
    /// An entry to bring into sight.
    go: Option<usize>,
}

impl Picked {
    pub(crate) fn one(on: usize) -> Self {
        Self { on, all: BTreeSet::from([on]), from: on, ..Self::default() }
    }

    /// Press entry `n`: alone, with Command (`toggle`), or with Shift
    /// (`extend`).
    fn press(&mut self, n: usize, toggle: bool, extend: bool) {
        if extend {
            self.all = (self.from.min(n)..=self.from.max(n)).collect();
        } else if toggle {
            if !self.all.remove(&n) || self.all.is_empty() {
                self.all.insert(n);
            }
            self.from = n;
        } else {
            self.all = BTreeSet::from([n]);
            self.from = n;
        }
        self.on = n;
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

    /// Show entry `n`, picked alone, wherever it is in the list.
    fn go_to(&mut self, n: usize) {
        self.press(n, false, false);
        self.full |= n >= FEW;
        self.go = Some(n);
    }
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
    ("Pick all", "Picks every entry", Icon::Done, "Cmd+A", Key::A),
];
const ADD: usize = 0;
const ABOVE: usize = 1;
const BELOW: usize = 2;
const COPY: usize = 3;
const PASTE: usize = 4;
const DUPLICATE: usize = 5;
const DELETE: usize = 6;
const ALL: usize = 7;

fn answer(command: usize, picked: &mut Picked, count: usize) -> ListHit {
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
            picked.all = (0..count).collect();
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
    /// Runs with the header's part the last item: its menu, a drop.
    pub head: Option<&'a dyn Fn(&Touch)>,
    /// More rows in the menu of entry `.0`, after the list's own.
    pub menu: Option<&'a dyn Fn(usize)>,
}

impl<'a> BlockList<'a> {
    pub(crate) fn new(id: &'a str, words: &'a str, count: usize, entry: &'a dyn Fn(usize) -> Entry) -> Self {
        Self { id, words, count, entry, rev: 0, paste_off: None, grow_off: None, off: None, note: "", here: [false; 2], keyed: false, head: None, menu: None }
    }

    /// Draw the block as a section of the form: its header with the tools,
    /// its rows, then `body` with the fields of the entry picked.
    pub(crate) fn show(&self, ui: &Ui, picked: &mut Picked, open: &mut bool, body: impl FnOnce()) -> Option<ListHit> {
        picked.fit(self.count);
        let some = picked.all.len();
        let words = if some > 1 { format!("{some} picked") } else { String::new() };
        let words_w = if some > 1 { ui.calc_text_size(&words)[0] + space::EDGE } else { 0.0 };
        let tools_w = 6.0 * size::TOOL + words_w + space::ICON;
        let state = RefCell::new((picked, None));
        let count = theme::thousands(self.count);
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
                text(ui, &theme::paint(), x + space::ICON, y, size::TOOL, words_w + 1.0, t::DIM, &words);
            },
            || {
                let (picked, hit) = &mut *state.borrow_mut();
                *hit = self.rows(ui, picked).or(*hit);
                if self.count > 0 {
                    body();
                }
            },
        );
        state.into_inner().1
    }

    fn why(&self, command: usize) -> Option<&str> {
        let empty = (self.count == 0).then_some("The block has no entries");
        match command {
            COPY | ALL => empty,
            PASTE => self.off.or(self.grow_off).or(self.paste_off),
            ADD | ABOVE | BELOW => self.off.or(self.grow_off),
            DUPLICATE => self.off.or(empty).or(self.grow_off),
            _ => self.off.or(empty),
        }
    }

    fn tools(&self, ui: &Ui, picked: &mut Picked) -> Option<ListHit> {
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x, mid(y, size::FIELD, size::TOOL)]);
        let mut hit = None;
        for n in [ADD, BELOW, COPY, PASTE, DUPLICATE, DELETE] {
            let (words, does, icon, keys, _) = COMMANDS[n];
            let id = format!("{}-tool-{n}", self.id);
            let tool = Tool::new(&id, icon, words, does).key(Bound::Focused(keys)).off(self.why(n));
            if tool.show(ui) {
                hit = Some(answer(n, picked, self.count));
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
            let b = [x + w, y + size::ROW + 2.0 * FRAME];
            fill(&dl, [x, y], b, t::LIST);
            line(&dl, [x, y], b, t::FIELD_LINE);
            text(ui, &dl, x + FRAME + space::EDGE, y + FRAME, size::ROW, w - 2.0 * (FRAME + space::EDGE), t::DIM, "No entries");
            end_at(ui, [x, b[1] + space::ICON]);
            return None;
        }
        let found = self.found(picked);
        let long = self.count > FEW;
        let total = found.as_ref().map_or(self.count, Vec::len);
        let shown = if picked.full { total } else { total.min(FEW) };
        let most = shown as f32 * size::ROW;
        let usual = most.min(FULL * size::ROW);
        let h = if picked.full && picked.height > 0.0 { picked.height.min(most) } else { usual }.max(size::ROW);
        let rows_at = [x + FRAME, y + FRAME];
        let rows_end = [x + w - FRAME, rows_at[1] + h];
        let b = [x + w, rows_end[1] + FRAME + if long { FOOT_H } else { 0.0 }];
        fill(&dl, [x, y], b, t::LIST);
        let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        let mut hit = None;
        ui.set_cursor_screen_pos(rows_at);
        scroll(ui, &format!("##{}-rows", self.id), [w - 2.0 * FRAME, h], || {
            hit = self.in_sight(ui, picked, found.as_deref(), shown, h, focused);
        });
        if long {
            ui.set_cursor_screen_pos([rows_at[0], rows_end[1]]);
            self.foot(ui, picked, w - 2.0 * FRAME);
        }
        line(&dl, [x, y], b, t::FIELD_LINE);
        if self.here[1] {
            finish(ui, &dl, rows_at, rows_end, true, false);
        }
        if ui.is_mouse_clicked(MouseButton::Left) || ui.is_mouse_clicked(MouseButton::Right) {
            picked.keys = ui.is_mouse_hovering_rect(rows_at, rows_end);
        }
        end_at(ui, [x, b[1]]);
        if picked.full && most > FEW as f32 * size::ROW {
            let mut tall = h;
            let id = format!("{}-height", self.id);
            let edge = Splitter { id: &id, upright: false, length: w, after: false, usual: &[usual], ends: [size::ROW * 3.0, most] };
            if edge.show(ui, &mut tall) {
                picked.height = tall;
            }
        }
        if hit.is_none() && picked.keys && !self.keyed && !ui.io().want_text_input() && theme::posed().is_none() {
            hit = self.keyed(ui, picked);
        }
        end_at(ui, [x, ui.cursor_screen_pos()[1] + space::ICON]);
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
                        super::find::fits(&format!("{} {}", e.name, e.facts), typed).is_some()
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
            let at = found.map_or(Some(to), |f| f.iter().position(|n| *n == to));
            if let Some(at) = at {
                ui.set_scroll_y((at as f32 * size::ROW - (h - size::ROW) * 0.5).max(0.0));
            }
        }
        let w = ui.content_region_avail()[0];
        let mut hit = None;
        for at in in_sight(ui.scroll_y(), h, shown) {
            ui.set_cursor_screen_pos([x, y + at as f32 * size::ROW]);
            hit = self.row(ui, picked, row(at), w, focused).or(hit);
        }
        // Reordering is by place, so only the whole list, as it is, takes it.
        if found.is_none() && self.off.is_none() {
            let b = [x + w, y + shown as f32 * size::ROW];
            let dropped = drag::land_between(ui, [x, y], b, size::ROW, |c| match &c.what {
                Cargo::Entry { of, .. } if of == self.id => Some(Ok(if drag::copies(ui) { "Copy here" } else { "Move here" }.into())),
                _ => None,
            });
            if let Some((slot, _)) = dropped {
                hit = Some(ListHit::Move(slot, drag::copies(ui)));
            }
        }
        drag::scroll_near_edge(ui);
        end_at(ui, [x, y + shown as f32 * size::ROW]);
        hit
    }

    fn row(&self, ui: &Ui, picked: &mut Picked, n: usize, w: f32, focused: bool) -> Option<ListHit> {
        let entry = (self.entry)(n);
        let id = format!("{}-{n}", self.id);
        let name = if entry.name.is_empty() { "Unnamed" } else { &entry.name };
        let [x, y] = ui.cursor_screen_pos();
        let tip = Tip::new(name, self.off.unwrap_or("An entry of the block")).note(&entry.facts);
        let on = tight(ui, || touch(ui, &label(name, &id), [w, size::ROW], &tip));
        let is = picked.all.contains(&n);
        let lit = row_lit(&on, is, focused);
        let dl = theme::paint();
        fill(&dl, on.min, on.max, row_fill(&on, is, focused));
        let grip = x + space::ICON;
        let top = mid(y, size::ROW, GRIP_H);
        let grip_ink = if self.off.is_some() { theme::faded(GRIP_INK, super::row::DISABLED_ICON) } else { GRIP_INK };
        super::pane::grip(&dl, [grip, top], [grip + GRIP_W, top + GRIP_H], grip_ink);
        let number = grip + GRIP_W + space::ICON;
        let number_words = theme::fit(ui, &n.to_string(), NUMBER_W);
        let number_w = ui.calc_text_size(&number_words)[0];
        let number_ink = if lit { t::ON_SELECTED } else { t::DIM };
        text(ui, &dl, number + NUMBER_W - number_w, y, size::ROW, number_w + 1.0, number_ink, &number_words);
        let left = number + NUMBER_W + space::WORD + space::ICON;
        let end = on.max[0] - space::EDGE;
        let facts = theme::fit(ui, &entry.facts, ((end - left) * 0.5).max(0.0));
        let facts_w = ui.calc_text_size(&facts)[0];
        let note_ink = if lit { t::ON_SELECTED_NOTE } else { t::DIM };
        let name_ink = if lit { t::ON_SELECTED } else if entry.name.is_empty() { t::DIM } else { t::TEXT };
        text(ui, &dl, left, y, size::ROW, end - left - facts_w - space::ICON, name_ink, name);
        text(ui, &dl, end - facts_w, y, size::ROW, facts_w + 1.0, note_ink, &facts);
        on.ring(ui, &dl, lit);
        self.pressed(ui, picked, n, &on, name)
    }

    fn pressed(&self, ui: &Ui, picked: &mut Picked, n: usize, on: &Touch, name: &str) -> Option<ListHit> {
        let io = ui.io();
        let mut hit = None;
        let other = ui.is_item_clicked_with_button(MouseButton::Right) && !picked.all.contains(&n);
        if on.clicked || other {
            picked.press(n, on.clicked && (io.key_super() || io.key_ctrl()), on.clicked && io.key_shift());
            hit = Some(ListHit::Picked);
        }
        if self.off.is_none() {
            if on.held && !picked.all.contains(&n) && drag::carrying() {
                picked.press(n, false, false);
            }
            drag::carry(ui, on, || Carried {
                what: Cargo::Entry { of: self.id.to_owned(), key: n.to_string() },
                name: name.to_owned(),
                icon: Icon::Copy,
                picture: None,
                count: if picked.all.contains(&n) { picked.all.len() } else { 1 },
            });
        }
        if let Some(_menu) = menu::context(ui, &format!("{}-{n}", self.id), on) {
            hit = self.commands(ui, picked).or(hit);
            if let Some(more) = self.menu {
                menu::rule(ui);
                more(n);
            }
        }
        hit
    }

    fn commands(&self, ui: &Ui, picked: &mut Picked) -> Option<ListHit> {
        let mut hit = None;
        for (n, (words, does, icon, keys, _)) in COMMANDS.iter().enumerate() {
            if n == COPY || n == DELETE {
                menu::rule(ui);
            }
            let row = MenuRow::new(words, words).does(does).icon(*icon).key(Bound::Own(*keys)).off(self.why(n));
            if (if n == DELETE { row.danger() } else { row }).show(ui) {
                hit = Some(answer(n, picked, self.count));
            }
        }
        hit
    }

    fn keyed(&self, ui: &Ui, picked: &mut Picked) -> Option<ListHit> {
        let io = ui.io();
        let (command, shift) = (io.key_super() || io.key_ctrl(), io.key_shift());
        for (n, (.., key)) in COMMANDS.iter().enumerate().skip(1) {
            let with = match n {
                ABOVE => !command && shift,
                BELOW | DELETE => !command && !shift,
                _ => command && !shift,
            };
            let pressed = ui.is_key_pressed(*key) || (n == DELETE && ui.is_key_pressed(Key::Backspace));
            if with && pressed && self.why(n).is_none() {
                return Some(answer(n, picked, self.count));
            }
        }
        let step = i32::from(ui.is_key_pressed(Key::DownArrow)) - i32::from(ui.is_key_pressed(Key::UpArrow));
        if step == 0 {
            return None;
        }
        if io.key_alt() {
            let (first, last) = (*picked.all.first()?, *picked.all.last()?);
            let to = if step > 0 { (last + 1 < self.count).then_some(last + 2) } else { first.checked_sub(1) };
            return to.filter(|_| self.off.is_none()).map(|to| ListHit::Move(to, false));
        }
        let to = picked.on.saturating_add_signed(step as isize).min(self.count - 1);
        picked.press(to, false, shift);
        picked.full |= to >= FEW;
        picked.go = Some(to);
        Some(ListHit::Picked)
    }

    /// Under a long list: all of it or a few, a search, and a number to go
    /// to.
    fn foot(&self, ui: &Ui, picked: &mut Picked, w: f32) {
        let [x, y] = ui.cursor_screen_pos();
        let dl = theme::paint();
        fill(&dl, [x, y], [x + w, y + FOOT_H], t::WINDOW);
        fill(&dl, [x, y], [x + w, y + FRAME], t::FIELD_LINE);
        let all = format!("Show all {}", theme::thousands(self.count));
        let id = format!("{}-all", self.id);
        let (words, does) = if picked.full { ("Show fewer", "Shows only the first entries") } else { (all.as_str(), "Shows every entry in a frame that scrolls") };
        let button = Button::new(&id, words, does).tone(Tone::Link).beside_field();
        let [link, find, number] = foot_widths(w, button.natural(ui));
        let top = mid(y, FOOT_H, size::FIELD);
        let right = x + w - space::ICON;
        ui.set_cursor_screen_pos([x + space::ICON + space::WORD, top]);
        if button.width(link).show(ui) {
            picked.full = !picked.full;
        }
        ui.set_cursor_screen_pos([right - number - space::ICON - find, top]);
        let tip = Tip::new("Find in list", "Shows only the entries with these words");
        if TextField::new(&format!("{}-find", self.id), tip, "Find in list", find).show(ui, &mut picked.find) {
            picked.full |= !picked.find.trim().is_empty();
        }
        ui.set_cursor_screen_pos([right - number, top]);
        let tip = Tip::new("Go to a number", "Picks the entry with this number and shows it").key(Bound::Focused("Return"));
        TextField::new(&format!("{}-number", self.id), tip, "Go to", number).show(ui, &mut picked.number);
        if ui.is_item_deactivated() && ui.is_key_pressed(Key::Enter) {
            if let Ok(n) = picked.number.trim().parse::<usize>() {
                picked.find.clear();
                picked.go_to(n.min(self.count - 1));
            }
            picked.number.clear();
        }
    }
}

/// Keep the drawn widths when there is room, and share the space between
/// the three controls in a narrow pane.
fn foot_widths(w: f32, link: f32) -> [f32; 3] {
    let room = w - space::WORD - 4.0 * space::ICON;
    let link = link.min(room * 0.5);
    let fields = room - link;
    let number = 64.0_f32.min(fields * 0.5);
    [link, 140.0_f32.min(fields - number), number]
}

/// The rows of `count` that a frame `h` tall scrolled to `top` shows.
fn in_sight(top: f32, h: f32, count: usize) -> std::ops::Range<usize> {
    let first = (top / size::ROW).floor().max(0.0) as usize;
    let last = ((top + h) / size::ROW).ceil().max(0.0) as usize;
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
        p.press(3, false, true);
        assert_eq!(p.all, BTreeSet::from([1, 2, 3]));
        p.press(0, false, true);
        assert_eq!(p.all, BTreeSet::from([0, 1]), "Shift extends from where it began");
        p.press(4, true, false);
        assert_eq!(p.all, BTreeSet::from([0, 1, 4]));
        p.press(1, true, false);
        assert_eq!(p.all, BTreeSet::from([0, 4]));
        p.fit(3);
        assert_eq!((p.all.clone(), p.on), (BTreeSet::from([0]), 1));
        p.press(0, true, false);
        assert_eq!(p.all, BTreeSet::from([0]), "one stays picked");
    }

    #[test]
    fn entries_move_together() {
        assert_eq!(moved(5, &BTreeSet::from([1, 3]), 5), [0, 2, 4, 1, 3]);
        assert_eq!(moved(5, &BTreeSet::from([3]), 0), [3, 0, 1, 2, 4]);
        assert_eq!(moved(3, &BTreeSet::from([1]), 1), [0, 1, 2]);
    }

    #[test]
    fn only_the_rows_in_sight_are_drawn() {
        assert_eq!(in_sight(0.0, 20.0 * size::ROW, 312), 0..20);
        assert_eq!(in_sight(0.5 * size::ROW, 2.0 * size::ROW, 312), 0..3);
        assert_eq!(in_sight(310.0 * size::ROW, 2.0 * size::ROW, 312), 310..312);
        assert_eq!(in_sight(0.0, 20.0 * size::ROW, 3), 0..3);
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
