//! The History view: every save of the package, day by day, and in the pane
//! at the foot what the one that is open did.

use std::sync::Arc;

use dear_imgui_rs::{Key as K, MouseButton};

use super::command::{Ask, UNDO, UNDOES};
use super::parts::{Pack, Ring};
use super::table::{Group, Line, Look, Sort, Table, fits, turned};
use super::DID;
use crate::app::changes_history::{DiffRow, Entry, author, time_of_day};
use crate::app::changes_view::By;
use crate::app::dates;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::Column;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;

const COLUMNS: [Column<'static>; 5] = [
    Column { title: "Change", width: 0.0, right: false },
    Column { title: "Made by", width: 90.0, right: false },
    Column { title: "Time", width: 56.0, right: false },
    Column { title: "Rows", width: 52.0, right: true },
    Column { title: "Levels", width: 150.0, right: false },
];
const FITS: [(f32, &[usize]); 3] = [(640.0, &[0, 1, 2, 3, 4]), (420.0, &[0, 1, 2, 3]), (0.0, &[0, 2])];
/// The Time column's width when it says the day too.
const DATE_W: f32 = 136.0;

const DID_COLUMNS: [Column<'static>; 5] = [
    Column { title: "Thing", width: 0.0, right: false },
    Column { title: "Field", width: 0.0, right: false },
    Column { title: "Game", width: 100.0, right: false },
    Column { title: "Before", width: 120.0, right: false },
    Column { title: "After", width: 120.0, right: false },
];
const DID_FITS: [(f32, &[usize]); 2] = [(640.0, &[0, 1, 2, 3, 4]), (0.0, &[1, 3, 4])];
/// How much of the foot pane the text of a file has.
const TEXT_W: f32 = 0.45;

/// What the list is made from: the journal, what it is narrowed to, its
/// order and today.
type Of = (Arc<Result<Vec<Entry>, String>>, String, By, Sort, String);

#[derive(Default)]
pub(super) struct History {
    table: Table,
    groups: Vec<Group<String>>,
    of: Option<Of>,
    sort: Sort,
    did: Did,
}

/// The rows of the entry that is open.
#[derive(Default)]
struct Did {
    table: Table,
    rows: Vec<Group<usize>>,
    of: Option<Arc<Vec<DiffRow>>>,
    /// The row picked, and the lines picked of its text.
    row: usize,
    pick: Pick,
}

fn icon(e: &Entry) -> Icon {
    let c = &e.change;
    if c.reverts.is_some() {
        Icon::Undo
    } else if c.moved_from.is_some() || c.moved_to.is_some() {
        Icon::Package
    } else if author(&c.by) == "You" {
        Icon::Save
    } else {
        Icon::Bot
    }
}

/// `entries` a band for each day, or sorted in one list.
fn groups(mut entries: Vec<&Entry>, sort: Sort, now: u64) -> Vec<Group<String>> {
    let line = |e: &Entry| {
        let c = &e.change;
        let time = if sort.is_some() { dates::date_line(e.ms) } else { time_of_day(e.ms) };
        let cells = vec![c.name.clone(), author(&c.by).to_owned(), time, c.rows.len().to_string(), e.levels.clone()];
        Line { key: c.id.clone(), id: format!("changes-entry-{}", c.id), icon: icon(e), cells }
    };
    if let Some((by, down)) = sort {
        entries.sort_by(|a, b| {
            let order = match by {
                1 => author(&a.change.by).cmp(author(&b.change.by)),
                2 => a.ms.cmp(&b.ms),
                3 => a.change.rows.len().cmp(&b.change.rows.len()),
                4 => a.levels.cmp(&b.levels),
                _ => a.change.name.to_lowercase().cmp(&b.change.name.to_lowercase()),
            };
            if down { order } else { order.reverse() }
        });
        return if entries.is_empty() { Vec::new() } else { vec![Group::plain(entries.into_iter().map(line).collect())] };
    }
    let mut out: Vec<Group<String>> = Vec::new();
    for e in entries {
        let day = dates::day_heading(e.ms, now);
        match out.last_mut().filter(|g| g.words == day) {
            Some(group) => group.lines.push(line(e)),
            None => out.push(Group { key: day.clone(), words: day, ..Group::plain(vec![line(e)]) }),
        }
    }
    for group in &mut out {
        group.note = group.lines.len().to_string();
    }
    out
}

impl History {
    /// Make the list again when the journal, the search or the day did. The
    /// newest is open until another is.
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let all = cx.app.changes_history();
        let now = dates::now_ms();
        let page = &cx.app.changes_page;
        let of = (Arc::clone(&all), page.find.clone(), page.by, self.sort, dates::date_line(now).split(',').next().unwrap_or_default().to_owned());
        let same = |was: &Of| Arc::ptr_eq(&was.0, &of.0) && (&was.1, was.2, was.3, &was.4) == (&of.1, of.2, of.3, &of.4);
        if !self.of.as_ref().is_some_and(same) {
            let shown = cx.app.changes_entries();
            let entries: Vec<&Entry> = shown.iter().filter_map(|n| all.as_ref().as_ref().ok()?.get(*n)).collect();
            self.groups = groups(entries, self.sort, now);
            self.of = Some(of);
        }
        if cx.app.changes_page.entry.is_none() {
            cx.app.changes_page.entry = self.table.keys(&self.groups).into_iter().next();
        }
    }

    /// How many are listed.
    pub(super) fn count(&self) -> usize {
        self.groups.iter().map(|g| g.lines.len()).sum()
    }

    pub(super) fn keys(&self) -> Vec<String> {
        self.table.keys(&self.groups)
    }

    pub(super) fn go(&mut self) {
        self.table.go = true;
    }

    pub(super) fn draw(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack, room: [f32; 2]) -> Option<Ask> {
        if self.groups.is_empty() {
            self.nothing(cx, room);
            return None;
        }
        let cells = fits(&FITS, room[0]);
        let mut columns: Vec<Column<'_>> = cells.iter().map(|c| COLUMNS[*c]).collect();
        if self.sort.is_some() {
            columns.iter_mut().filter(|c| c.title == "Time").for_each(|c| c.width = DATE_W);
        }
        let sorted = self.sort.and_then(|(by, down)| cells.iter().position(|c| *c == by).map(|n| (n, down)));
        let look = Look { id: "changes-history", size: room, columns: &columns, cells, sorted };
        let open = cx.app.changes_page.entry.clone();
        let hit = self.table.draw(
            cx,
            &look,
            &self.groups,
            open.as_ref(),
            |_| None,
            |app, id| app.changes_page.entry.as_ref() == Some(id),
            |cx, on, line, ring| press(cx, on, line, ring, pack),
        );
        if let Some(n) = hit.sort {
            self.sort = turned(self.sort, cells[n]);
            self.go();
        }
        hit.ask
    }

    /// Why nothing is listed.
    fn nothing(&self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        let page = &cx.app.changes_page;
        let narrowed = !page.find.trim().is_empty() || page.by != By::Anyone;
        let why = self.of.as_ref().and_then(|of| of.0.as_ref().as_ref().err().cloned());
        let (icon, words, hint) = match &why {
            Some(why) => (Icon::Error, "Its history can't be read", why.as_str()),
            None if narrowed => (Icon::Search, "No change here fits", "Try another word, or everyone's changes"),
            None => (Icon::Clock, "Nothing is saved in it yet", "Every save is listed here, with what it did, and can be undone"),
        };
        let act = (narrowed && why.is_none()).then_some(("Show everything", "Empties the search and lists everyone's changes"));
        if feedback::empty(cx.ui, "changes-everything", icon, words, hint, act, room) {
            cx.app.changes_page.find.clear();
            cx.app.changes_page.by = By::Anyone;
        }
    }

    /// The pane at the foot: what the entry that is open did.
    pub(super) fn did(&mut self, cx: &mut Cx<'_, '_>) {
        let (ui, room) = (cx.ui, cx.room);
        let Some(entry) = cx.app.changes_entry() else {
            feedback::empty(ui, "changes-did-none", Icon::List, "Pick a change to see what it did", "", None, room);
            return;
        };
        let rows = cx.app.changes_diff(&entry.change);
        self.did.draw(cx, &rows, room);
    }
}

/// A press, a menu or a key on an entry.
fn press(cx: &mut Cx<'_, '_>, on: &Touch, line: &Line<String>, ring: &mut Ring, pack: &Pack) -> Option<Ask> {
    let ui = cx.ui;
    if ring.came(on, &line.id) || on.asks_menu(ui) {
        cx.app.changes_page.entry = Some(line.key.clone());
    }
    let mut ask = None;
    if let Some(_menu) = menu::context(ui, &line.id, on) {
        if MenuRow::new("changes-did-show", "Show what it did").icon(Icon::List).does("Lists what it changed, at the foot").show(ui) {
            cx.show_pane(DID);
        }
        if MenuRow::new("changes-undo", UNDO).icon(Icon::Undo).does(UNDOES).off(pack.why_fixed()).show(ui) {
            ask = Some(Ask::Undo(line.key.clone()));
        }
    }
    if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, K::Enter) {
        cx.show_pane(DID);
    }
    ask
}

impl Did {
    fn draw(&mut self, cx: &mut Cx<'_, '_>, rows: &Arc<Vec<DiffRow>>, room: [f32; 2]) {
        let ui = cx.ui;
        if !self.of.as_ref().is_some_and(|of| Arc::ptr_eq(of, rows)) {
            let line = |(n, r): (usize, &DiffRow)| Line {
                key: n,
                id: format!("changes-did-{n}"),
                icon: if r.text.is_some() { Icon::Text } else { Icon::Label },
                cells: [&r.thing, &r.what, &r.game, &r.before, &r.after].map(Clone::clone).to_vec(),
            };
            self.rows = vec![Group::plain(rows.iter().enumerate().map(line).collect())];
            self.of = Some(Arc::clone(rows));
            // The first with a text to read, else the first.
            self.row = rows.iter().position(|r| r.text.is_some()).unwrap_or(0);
            self.pick.clear();
        }
        let [x, y] = ui.cursor_screen_pos();
        let text = rows.get(self.row).and_then(|r| r.text.as_ref());
        let text_w = if text.is_some() { (room[0] * TEXT_W).floor() } else { 0.0 };
        let wide = room[0] - text_w - if text.is_some() { size::PANE_GAP } else { 0.0 };
        let cells = fits(&DID_FITS, wide);
        let columns: Vec<Column<'_>> = cells.iter().map(|c| DID_COLUMNS[*c]).collect();
        let look = Look { id: "changes-rows", size: [wide, room[1]], columns: &columns, cells, sorted: None };
        let row = self.row;
        let mut to = row;
        self.table.draw(
            cx,
            &look,
            &self.rows,
            Some(&row),
            |_| None,
            |_, n| *n == row,
            |_, on, line, ring| {
                if ring.came(on, &line.id) {
                    to = line.key;
                }
                None
            },
        );
        if let Some(text) = text {
            ui.set_cursor_screen_pos([x + room[0] - text_w, y]);
            text_of(cx, text, &mut self.pick, [text_w, room[1]]);
        }
        if to != self.row {
            self.row = to;
            self.pick.clear();
        }
    }
}

/// The lines of a file, those that came and went in their colours.
fn text_of(cx: &Cx<'_, '_>, text: &Result<Vec<String>, String>, pick: &mut Pick, room: [f32; 2]) {
    let ui = cx.ui;
    let all = match text {
        Ok(lines) => lines,
        Err(why) => {
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::EDGE]);
            return feedback::explain(ui, Level::Error, why, room[0] - 2.0 * space::EDGE);
        }
    };
    if pick.keys(ui, cx.focused) {
        let words = pick.of(all).unwrap_or(all).join("\n");
        crate::ui::interact::set_system_text(ui, &words);
        crate::ui::toast::push("Copied");
    }
    let reveal = pick.navigate(ui, cx.focused, all.len());
    lines::list(ui, "##changes-text", room, all.len(), false, reveal, |n| {
        let ink = match all[n].chars().next() {
            Some('+') => t::OK,
            Some('-') => t::ERROR,
            _ => t::DIM,
        };
        lines::line(ui, "changes-text", n, pick, "", &all[n], ink, false);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ::workspace::journal::Change;

    fn entry(id: &str, by: &str, ms: u64) -> Entry {
        let change =
            Change { id: id.into(), name: format!("Name {id}"), at: String::new(), by: by.into(), reverts: None, moved_from: None, moved_to: None, rows: Vec::new() };
        Entry { change, levels: "every level".into(), ms }
    }

    #[test]
    fn a_day_has_its_band_and_sorted_there_is_none() {
        const DAY: u64 = 86_400_000;
        let now = 400 * DAY;
        let all = [entry("c-3", "owner", now), entry("c-2", "agent", now), entry("c-1", "owner", now - 30 * DAY)];
        let days = groups(all.iter().collect(), None, now);
        assert_eq!(days.iter().map(|g| (g.lines.len(), g.note.as_str())).collect::<Vec<_>>(), [(2, "2"), (1, "1")]);
        assert_eq!(days[0].words, "Today");
        assert_eq!((days[0].lines[0].icon, days[0].lines[1].icon), (Icon::Save, Icon::Bot));
        let oldest = groups(all.iter().collect(), Some((2, true)), now);
        assert_eq!(oldest.len(), 1);
        assert_eq!(oldest[0].lines.first().map(|l| l.key.as_str()), Some("c-1"));
        assert!(groups(Vec::new(), Some((2, true)), now).is_empty());
    }
}
