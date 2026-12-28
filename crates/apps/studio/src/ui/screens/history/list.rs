//! The list at the left: search and filters, then what waits, what is
//! not saved and the days. Only the rows in sight are drawn, and only their
//! pictures are asked for.

use dear_imgui_rs::Ui;

use super::rows::Rows;
use super::shown::{taken_back, taken_in};
use super::{FIND_KEY, History, hour, icon, keep, opens, undo, upload};
use crate::app::dates::date_line;
use crate::app::frame::plural;
use crate::app::past::rows::Row;
use crate::app::past::{Ask, Entry, Filter, Kind, Stands, Who};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::feedback;
use crate::ui::kit::field::{Combo, search};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::moment::{HEAD, MOMENT, Moment, POINT, SITTING, day_head, head, point, sitting};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, scroll};
use crate::ui::shell::Cx;

/// What the list keeps between frames.
#[derive(Default)]
pub(super) struct List {
    /// The search is to take the keyboard.
    pub(super) find: bool,
    /// The last ask to bring what is picked in sight that was answered.
    sought: u64,
    /// Where each row begins, from the first, and where the last ends.
    tops: Vec<f32>,
}

impl List {
    /// The rows are others by now: finds where each stands.
    pub(super) fn stand(&mut self, rows: &Rows) {
        self.tops.clear();
        self.tops.push(0.0);
        let mut at = 0.0;
        self.tops.extend(rows.visible().map(|row| {
            at += height(row);
            at
        }));
    }

    /// The rows that are in sight from `first` to `last`, measured from the
    /// first row's top, and one more at each end.
    fn sight(&self, [first, last]: [f32; 2]) -> std::ops::Range<usize> {
        let rows = self.tops.len().saturating_sub(1);
        let from = self.tops.partition_point(|top| *top <= first).saturating_sub(2);
        let to = self.tops.partition_point(|top| *top < last) + 1;
        from.min(rows)..to.min(rows)
    }
}

fn height(row: &Row) -> f32 {
    match row {
        Row::Head { .. } => HEAD,
        Row::Sitting(_) => SITTING,
        Row::Entry(_) => MOMENT,
        Row::Point(_) => POINT,
    }
}

/// Who did it, when, and how much, in one line.
fn about(entry: &Entry) -> String {
    let time = if entry.at == 0 { "Time unknown".into() } else { hour(entry.at) };
    let mut words = format!("{}, {time}", entry.who_words());
    if entry.edits > 1 {
        words.push_str(&format!(" · {}", plural(entry.edits, "edit", "edits")));
    }
    if entry.stands == Stands::Undone {
        words.push_str(", undone");
    }
    words
}

impl History {
    pub(super) fn listed(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let width = cx.room[0];
        self.filters(cx, width);
        let top = ui.cursor_screen_pos()[1];
        ui.set_cursor_screen_pos([x, top]);
        let room = [width, (y + cx.room[1] - top).max(1.0)];
        if self.rows.visible().len() == 0 {
            let find = cx.app.past.page.filter.find.clone();
            let words = if find.is_empty() { "Nothing like that was done".to_owned() } else { format!("Nothing has \u{201c}{find}\u{201d} in it") };
            let all = Some(("Show everything", "Empties the search and the filters"));
            if feedback::empty(ui, "history-all", Icon::Search, &words, "Try a thing, a package or a name", all, room) {
                cx.app.past.page.filter = Filter::default();
            }
            return;
        }
        scroll(ui, "history-rows", room, || self.draw_rows(cx));
    }

    /// The search, and what is listed.
    fn filters(&mut self, cx: &mut Cx<'_, '_>, width: f32) {
        let ui = cx.ui;
        let filter = &mut cx.app.past.page.filter;
        if std::mem::take(&mut self.list.find) {
            ui.set_keyboard_focus_here();
        }
        let tip = Tip::new("Find in history", "By what was done, a thing, a package or who did it").key(Bound::Panel(FIND_KEY));
        search(ui, "history-find", tip, "Find in history", &mut filter.find, width);

        const FILTERS: [f32; 3] = [100.0, 88.0, 138.0];
        let scale = ((width - space::icon()) / FILTERS.iter().sum::<f32>()).clamp(0.0, 1.0);
        let [what_w, who_w, package_w] = FILTERS.map(|w| w * scale);
        bar::pane_tools(ui, width, 0.0, |end| {
            if end != End::Left {
                return;
            }
            bar::centred(ui, size::field(), || bar::action_group_spaced(ui, 0.0, |row| {
                let what: Vec<&str> = std::iter::once("Everything").chain(Kind::ALL.iter().map(|k| k.words())).collect();
                let on = filter.what.and_then(|k| Kind::ALL.iter().position(|o| *o == k)).map_or(0, |n| n + 1);
                let tip = Tip::new("What", "Lists only one sort of thing");
                let picked = row.item(what_w, |ui| {
                    Combo::new("history-what", tip, what[on], what_w).choose_with_footer(ui, &what, on, |_room| {
                        #[cfg(feature = "native")]
                        {
                            use crate::app::review::State;
                            menu::rule(ui);
                            let choices: Vec<&str> = ["Every entry", "All proposals"].into_iter().chain(State::ALL.iter().map(|s| s.label())).collect();
                            let on = filter.review.and_then(|state| State::ALL.iter().position(|&s| s == state))
                                .map_or(usize::from(filter.reviews_only), |n| n + 2);
                            let tip = Tip::new("Review state", "Lists proposals with this verdict");
                            if let Some(n) = Combo::new("history-review-state", tip, choices[on], _room).choose(ui, &choices, on) {
                                filter.reviews_only = n > 0;
                                filter.review = n.checked_sub(2).map(|n| State::ALL[n]);
                            }
                        }
                    })
                });
                if let Some(n) = picked {
                    filter.what = n.checked_sub(1).map(|n| Kind::ALL[n]);
                }
                let who: Vec<&str> = std::iter::once("Anyone").chain(Who::ALL.iter().map(|w| w.words())).collect();
                let on = filter.who.and_then(|w| Who::ALL.iter().position(|o| *o == w)).map_or(0, |n| n + 1);
                let tip = Tip::new("Who", "Lists only what one of them did");
                if let Some(n) = row.item(who_w, |ui| Combo::new("history-who", tip, who[on], who_w).choose(ui, &who, on)) {
                    filter.who = n.checked_sub(1).map(|n| Who::ALL[n]);
                }
                let packages: Vec<&str> = std::iter::once("Every package").chain(self.book.packages().iter().map(String::as_str)).collect();
                let on = filter.package.as_ref().and_then(|p| packages.iter().position(|o| o == p)).unwrap_or(0);
                let tip = Tip::new("Package", "Lists only what went into one package");
                if let Some(n) = row.item(package_w, |ui| Combo::new("history-package", tip, packages[on], package_w).choose(ui, &packages, on)) {
                    filter.package = (n > 0).then(|| packages[n].to_owned());
                }
            }));
        });
    }

    fn draw_rows(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let [x, y] = ui.cursor_screen_pos();
        let width = ui.content_region_avail()[0];
        let sight = [ui.window_pos()[1], ui.window_pos()[1] + ui.window_size()[1]];
        let picked = cx.app.past.page.picked.as_deref().and_then(|key| self.book.place(key));
        let sought = cx.app.past.page.sought;
        let to_show = std::mem::replace(&mut self.list.sought, sought) != sought;
        if to_show && picked.is_some_and(|entry| self.rows.reveal(entry)) {
            self.list.stand(&self.rows);
        }
        // Entries later than what is looked at stand faint.
        let then = cx.app.past.page.then.as_ref().and_then(|key| self.book.entry(key)).map(|e| e.at);
        let book = self.book.clone();
        if to_show && let Some(n) = self.rows.visible().position(|row| picked.is_some() && row.entry() == picked) {
            bring(ui, y + self.list.tops[n], height(&self.rows.get(n).0), sight);
        }
        let mut wants = Vec::new();
        let mut toggled = None;
        for n in self.list.sight(sight.map(|at| at - y)) {
            let (row, day) = self.rows.get(n);
            let on = picked.is_some() && row.entry() == picked;
            ui.set_cursor_screen_pos([x, y + self.list.tops[n]]);
            match row {
                Row::Head { words, count } => match day {
                    Some(day) => {
                        if day_head(ui, &day.id(), words, *count, self.rows.is_open(*day), width) {
                            toggled = Some(*day);
                        }
                    }
                    None => {
                        let waits = matches!(&self.rows.get(n + 1).0, Row::Entry(e) if book.entries()[*e].stands == Stands::Waiting);
                        head(ui, words, *count, waits.then_some(t::LINK), width);
                    }
                },
                Row::Sitting(words) => sitting(ui, words, width),
                Row::Entry(e) => {
                    let entry = &book.entries()[*e];
                    let small = cx.app.past.small.get(&entry.key).cloned();
                    if small.is_none() {
                        wants.push(entry.key.clone());
                    }
                    let picture = small.and_then(|art| upload(&mut self.pictures, cx.gpu, &entry.key, &art));
                    let note = about(entry);
                    let full = format!("{note}. {}. {}", entry.package, date_line(entry.at));
                    let moment = Moment {
                        id: &format!("history-{}", entry.key),
                        tip: Tip::new(&entry.words, "Shows what it changed").note(&full),
                        note: &note,
                        picture,
                        icon: icon(entry.kind),
                        selected: on,
                        active: cx.focused,
                        faint: entry.stands == Stands::Undone || then.is_some_and(|then| entry.at > then),
                        dot: match entry.stands {
                            Stands::Waiting => Some(t::LINK),
                            Stands::Unsaved => Some(t::KEYFRAME),
                            _ => None,
                        },
                    };
                    let hit = moment.show(ui, width);
                    answers(ui, entry, &hit, &mut self.asks);
                }
                Row::Point(e) => {
                    let entry = &book.entries()[*e];
                    let by_itself = matches!(entry.stands, Stands::Point { by_itself: true });
                    let made = if by_itself { "Made by itself, before something big" } else { "A save point" };
                    let tip = Tip::new(&entry.words, "Shows what came after it").note(made);
                    let hit = point(ui, &format!("history-{}", entry.key), &tip, &hour(entry.at), on, cx.focused, width);
                    answers(ui, entry, &hit, &mut self.asks);
                }
            }
        }
        cx.app.past_small(&wants);
        end_at(ui, [x, y + self.list.tops.last().copied().unwrap_or(0.0) + space::EDGE]);
        if let Some(day) = toggled {
            // Only rows below the heading change their offsets. Leave the child
            // at its current scroll position, subject to its new extent.
            self.rows.toggle(day);
            self.list.stand(&self.rows);
        }
    }
}

/// Scroll so that the row at `place` is in sight, with its heading.
fn bring(ui: &Ui, place: f32, tall: f32, [first, last]: [f32; 2]) {
    let up = place - HEAD - first;
    let down = place + tall + space::EDGE - last;
    if up < 0.0 {
        ui.set_scroll_y((ui.scroll_y() + up).max(0.0));
    } else if down > 0.0 {
        ui.set_scroll_y(ui.scroll_y() + down);
    }
}

/// A press picks the entry; its menu has what can be done with it.
fn answers(ui: &Ui, entry: &Entry, on: &Touch, asks: &mut Vec<Ask>) {
    if on.clicked {
        asks.push(Ask::Pick(entry.key.clone()));
    }
    let Some(_menu) = menu::context(ui, &format!("history-menu-{}", entry.key), on) else { return };
    if let Some(ask) = keep(entry) {
        let (words, does, icon) = taken_in(entry);
        if MenuRow::new("history-row-keep", words).does(does).icon(icon).show(ui) {
            asks.push(ask);
        }
    }
    if let Some(ask) = undo(entry) {
        let (words, does, icon) = taken_back(entry);
        if MenuRow::new("history-row-undo", words).does(does).icon(icon).show(ui) {
            asks.push(ask);
        }
    }
    if opens(entry) && MenuRow::new("history-row-open", "Open it").does("Brings it to the front, where it is edited").icon(Icon::FolderOpen).show(ui) {
        asks.push(Ask::Open(entry.key.clone()));
    }
    if entry.looks_back() {
        if MenuRow::new("history-row-look", "Look at it then").does("Shows everything as it was after this").icon(Icon::Clock).show(ui) {
            asks.push(Ask::Look(Some(entry.key.clone())));
        }
        if MenuRow::new("history-row-back", "Go back to here").does("Makes everything as it was then, as a new entry").icon(Icon::Back).show(ui) {
            asks.push(Ask::BringBack { key: entry.key.clone(), thing: None });
        }
    }
}

#[cfg(test)]
mod tests;
