//! Individual saves of one package, opened in History.

use std::sync::Arc;

use dear_imgui_rs::{Key as K, MouseButton, PopupQueryFlags};

use super::command::{UNDO, UNDOES};
use super::parts::{Pack, Ring, beside, fact};
use super::table::{Group, Line, Look, Sort, Table, fits, turned};
use crate::app::changes_history::{DiffRow, Entry, author, time_of_day};
use crate::app::changes_view::By;
use crate::app::dates;
use crate::ui::interact;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::field::{Combo, TextField, search};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad};
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::Column;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::Touch;
use crate::ui::shell::Cx;

const COLUMNS: [Column<'static>; 5] = [
    Column { title: "Change", width: 0.0, right: false },
    Column { title: "Made by", width: size::DIALOG_MIN_BUTTON, right: false },
    Column { title: "Time", width: size::DIALOG_FOOT, right: false },
    Column { title: "Rows", width: size::DIALOG_FOOT, right: true },
    Column { title: "Levels", width: size::LIST_SIDE_MIN, right: false },
];
const FITS: [(f32, &[usize]); 3] = [(size::DIALOG_CREATION, &[0, 1, 2, 3, 4]), (size::FORM_W, &[0, 1, 2, 3]), (0.0, &[0, 2])];
/// The Time column's width when it says the day too.
const DATE_W: f32 = size::SCREEN_THUMB[1];

const DID_COLUMNS: [Column<'static>; 5] = [
    Column { title: "Thing", width: 0.0, right: false },
    Column { title: "Field", width: 0.0, right: false },
    Column { title: "Game", width: size::LABEL_W, right: false },
    Column { title: "Before", width: size::FORM_INLINE_MIN, right: false },
    Column { title: "After", width: size::FORM_INLINE_MIN, right: false },
];
const DID_FITS: [(f32, &[usize]); 2] = [(size::DIALOG_CREATION, &[0, 1, 2, 3, 4]), (0.0, &[1, 3, 4])];

/// What the list is made from: the journal, what it is narrowed to, its
/// order and today.
type Of = (Arc<Result<Vec<Entry>, String>>, String, By, Sort, String);

#[derive(Default)]
pub(in crate::ui::screens) struct Saves {
    name: Option<Draft<(String, String)>>,
    refused: Option<(String, String)>,
    package: String,
    table: Table,
    groups: Vec<Group<String>>,
    of: Option<Of>,
    sort: Sort,
    sought: u64,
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

impl Saves {
    pub(in crate::ui::screens) fn show(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let mut open = cx.app.past.page.saves_open;
        crate::ui::kit::dialog::Dialog::new("Saved entries###history-saved-entries").preview()
            .lead("Choose a save to review its changes or edit its name.")
            .show(ui, &mut open, |d| {
                d.panel("##history-saved-body", |room| {
                    let outer = (cx.room, cx.focused);
                    cx.room = room;
                    cx.focused = ui.is_window_focused_with_flags(dear_imgui_rs::FocusedFlags::ROOT_AND_CHILD_WINDOWS);
                    self.inside(cx, d);
                    (cx.room, cx.focused) = outer;
                });
                let close = Button::new("history-saved-close", "Close", "Returns to History");
                d.buttons(&[(crate::ui::kit::dialog::Foot::Leaves, close)]).is_some()
            });
        cx.app.past.page.saves_open = open;
    }

    fn inside(&mut self, cx: &mut Cx<'_, '_>, d: &crate::ui::kit::dialog::Body<'_>) {
        let Some(id) = cx.app.past.page.package_id.clone() else { return };
        if cx.app.changes_show(&id).is_err() {
            return;
        }
        if self.package != id {
            self.package = id.clone();
            self.name = None;
            self.refused = None;
        }
        let pack = Pack::all(cx.app).into_iter().find(|pack| pack.id == id).unwrap_or_default();
        let ui = cx.ui;
        let mut pane = Dock::new(ui, Area::here(ui, cx.room));
        let mut ask = None;
        let mut finding = false;
        pane.top(size::toolbar(), |area| bar::tools(ui, "history-saves-tools", area.width(), size::LEVEL_CARD, |end, _| match end {
            bar::End::Left => {
                let on = By::ALL.iter().position(|by| *by == cx.app.changes_page.by).unwrap_or(0);
                let choices = ["Anyone", "You", "Agents"];
                let tip = Tip::new("Made by", "Whose saves are listed");
                if let Some(n) = Combo::new("changes-by", tip, choices[on], size::LABEL_W).bar().choose(ui, &choices, on) {
                    cx.app.changes_page.by = By::ALL[n];
                }
                bar::gap(ui);
                let entry = cx.app.changes_page.entry.clone();
                let off = pack.why_fixed().or(entry.is_none().then_some("Pick a save first"));
                if Tool::new("changes-undo-it", Icon::Undo, UNDO, UNDOES).off(off).show(ui) {
                    ask = entry;
                }
            }
            bar::End::Right => bar::centred(ui, size::SEARCH, || {
                let tip = Tip::new("Find a save", "Finds a save by name, author, level or changed field");
                search(ui, "history-saves-find", tip, "Find a save", &mut cx.app.changes_page.find, size::LEVEL_CARD);
                finding = ui.is_item_active();
                if (finding || ui.is_item_deactivated()) && ui.is_key_pressed_with_repeat(K::Escape, false) {
                    interact::consume_escape();
                }
            }),
        }));
        self.read(cx);
        let list = pane.gap(space::edge()).cut(Edge::Top, Len::Part { share: 0.39, least: size::LABEL_W, most: f32::INFINITY });
        let (hit, list_focused) = list.draw(ui, |area| self.draw(cx, &pack, area.size())).unwrap_or_default();
        let list_keys = list_focused && !interact::text_active(ui) && !ui.is_any_item_active()
            && !ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP_ID);
        if finding || (list_keys && !crate::ui::kit::keys::steering()) {
            let (down, up) = d.arrows();
            let by = isize::from(down) - isize::from(up);
            if by != 0 && let Some(id) = beside(&self.keys(), cx.app.changes_page.entry.as_ref(), by).cloned() {
                cx.app.changes_page.entry = Some(id);
                self.go();
            }
        }
        if let Some(save) = hit.or(ask) {
            match cx.app.change_revert(&id, &save) {
                Ok(made) => {
                    self.refused = None;
                    cx.app.changes_enter(&made.id);
                }
                Err(why) => {
                    cx.app.error(why.clone());
                    self.refused = Some((save, why));
                }
            }
        }
        let Some(entry) = cx.app.changes_entry() else { return };
        pane.fill(|area| {
            layout::column_wide(ui, area.width(), |column| {
                column.gap(space::icon());
                column.put(|_| self.selected(cx, &id, &entry, list_keys && rename::pressed(ui)));
                column.put(|_| {
                    cx.room = ui.content_region_avail();
                    self.did(cx);
                });
            });
        });
    }

    fn selected(&mut self, cx: &mut Cx<'_, '_>, package: &str, entry: &Entry, rename_from_list: bool) {
        let ui = cx.ui;
        let c = &entry.change;
        if self.name.as_ref().is_none_or(|n| n.of.0 != c.id || n.of.1 != c.name) {
            self.name = Some(Draft::new((c.id.clone(), c.name.clone()), &c.name).unfocused());
        }
        if let Some(name) = &mut self.name {
            if rename_from_list {
                name.focus();
            }
            let tip = Tip::new("Name", "F2 renames the picked save. Return keeps it and Escape cancels");
            let width = size::FORM_W.min(ui.content_region_avail()[0]);
            let field = TextField::new("history-save-name", tip, "Name", width);
            if name.field_checked(ui, field, true, |words| cx.app.change_rename(package, &c.id, words).map(drop)).is_some() {
                self.name = None;
            } else if !ui.is_item_active() && rename::focused(ui) {
                name.focus();
            }
        }
        let facts = format!("{} · {} · {} · {} rows", author(&c.by), dates::date_line(entry.ms), entry.levels, c.rows.len());
        bar::said(ui, &facts);
        for (key, words, other) in [("history-save-from", "Moved from", &c.moved_from), ("history-save-to", "Moved to", &c.moved_to)] {
            if let Some(id) = other {
                fact(ui, key, words, "The other package", &cx.app.changes_name(id));
            }
        }
        let all = cx.app.changes_history();
        for (id, label, related) in [
            ("history-save-undoes", "Undoes", all.iter().flatten().find(|e| c.reverts.as_deref() == Some(e.change.id.as_str()))),
            ("history-save-undone", "Undone by", all.iter().flatten().find(|e| e.change.reverts.as_deref() == Some(c.id.as_str()))),
        ] {
            if let Some(related) = related
                && Button::new(id, &format!("{label} {}", related.change.name), "Shows that save").show(ui)
            {
                cx.app.changes_enter(&related.change.id);
            }
        }
        if let Some((_, why)) = self.refused.as_ref().filter(|(id, _)| id == &c.id) {
            feedback::explain(ui, Level::Error, why, ui.content_region_avail()[0]);
        }
    }

    /// Make the list again when the journal, the search or the day did. The
    /// newest is open until another is.
    pub(super) fn read(&mut self, cx: &mut Cx<'_, '_>) {
        let all = cx.app.changes_history();
        let now = dates::now_ms();
        let page = &cx.app.changes_page;
        if std::mem::replace(&mut self.sought, page.sought) != page.sought {
            self.go();
        }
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

    pub(super) fn keys(&self) -> Vec<String> {
        self.table.keys(&self.groups)
    }

    pub(super) fn go(&mut self) {
        self.table.go = true;
    }

    fn draw(&mut self, cx: &mut Cx<'_, '_>, pack: &Pack, room: [f32; 2]) -> (Option<String>, bool) {
        if self.groups.is_empty() {
            self.nothing(cx, room);
            return (None, false);
        }
        let cells = fits(&FITS, room[0]);
        let mut columns: Vec<Column<'_>> = cells.iter().map(|c| COLUMNS[*c]).collect();
        if self.sort.is_some() {
            columns.iter_mut().filter(|c| c.title == "Time").for_each(|c| c.width = DATE_W);
        }
        let sorted = self.sort.and_then(|(by, down)| cells.iter().position(|c| *c == by).map(|n| (n, down)));
        let look = Look { actions: false, id: "changes-history", size: room, columns: &columns, cells, sorted };
        let open = cx.app.changes_page.entry.clone();
        let mut undo = None;
        let mut focused = false;
        let hit = self.table.draw(
            cx,
            &look,
            &self.groups,
            open.as_ref(),
            |cx| {
                focused = cx.ui.is_window_focused();
                None
            },
            |app, id| app.changes_page.entry.as_ref() == Some(id),
            |cx, on, line, ring| {
                undo = press(cx, on, line, ring, pack).or(undo.take());
                None
            },
        );
        if let Some(n) = hit.sort {
            self.sort = turned(self.sort, cells[n]);
            self.go();
        }
        (undo, focused)
    }

    /// Why nothing is listed.
    fn nothing(&self, cx: &mut Cx<'_, '_>, room: [f32; 2]) {
        if cx.app.changes_past_reading() {
            return feedback::quiet(cx.ui, "Reading its history\u{2026}", room);
        }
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
fn press(cx: &mut Cx<'_, '_>, on: &Touch, line: &Line<String>, ring: &mut Ring, pack: &Pack) -> Option<String> {
    let ui = cx.ui;
    if ring.came(on, &line.id) || on.asks_menu(ui) {
        cx.app.changes_page.entry = Some(line.key.clone());
    }
    let mut ask = None;
    if let Some(_menu) = menu::context(ui, &line.id, on) {
        if MenuRow::new("changes-did-show", "Show what it did").icon(Icon::List).does("Lists what it changed below the saves").show(ui) {
            cx.app.changes_page.entry = Some(line.key.clone());
        }
        if MenuRow::new("changes-undo", UNDO).icon(Icon::Undo).does(UNDOES).off(pack.why_fixed()).show(ui) {
            ask = Some(line.key.clone());
        }
    }
    if (on.hovered && ui.is_mouse_double_clicked(MouseButton::Left)) || on.key(ui, K::Enter) {
        cx.app.changes_page.entry = Some(line.key.clone());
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
        let text = rows.get(self.row).and_then(|r| r.text.as_ref());
        let mut pane = Dock::new(ui, Area::here(ui, room));
        let text = text.map(|text| {
            let area = pane.gap(size::PANE_GAP).cut(Edge::Right, Len::Part { share: 0.45, least: 0.0, most: f32::INFINITY });
            (text, area)
        });
        let row = self.row;
        let mut to = row;
        pane.fill(|area| {
            let cells = fits(&DID_FITS, area.width());
            let columns: Vec<Column<'_>> = cells.iter().map(|c| DID_COLUMNS[*c]).collect();
            let look = Look { actions: false, id: "changes-rows", size: area.size(), columns: &columns, cells, sorted: None };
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
        });
        if let Some((text, area)) = text {
            area.draw(ui, |area| text_of(cx, text, &mut self.pick, area.size()));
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
            Area::here(ui, room).pad(Pad::all(space::edge())).draw(ui, |area| feedback::explain(ui, Level::Error, why, area.width()));
            return;
        }
    };
    lines::diff(ui, "##changes-text", "changes-text", room, all, pick, |line| {
        match line.chars().next() {
            Some('+') => t::OK,
            Some('-') => t::ERROR,
            _ => t::DIM,
        }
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
