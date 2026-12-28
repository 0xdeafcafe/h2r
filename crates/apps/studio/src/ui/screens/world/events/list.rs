//! The Events pane: every event of the level as a row, or the script they
//! are written in. Both are one text (docs/apps/studio/events.md).

use dear_imgui_rs::{Key, Ui};
use ::rules::events::Event;

use super::super::parts::SEARCH_W;
use super::{ask, scope};
use crate::app::events::{EventAction, EventsNow, EventsView, Reading, make, words};
use crate::app::{Action, App, Doc};
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{self, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::{self, Draft};
use crate::ui::kit::row::{self, Column};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::size;
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::touch::{Touch, disabled};
use crate::ui::kit::{bar, feedback, find, tabs};
use crate::ui::screens::game_type;
use crate::ui::shell::Cx;

const VIEWS: [(&str, &str); 2] = [("List", "Every event as a row"), ("Script", "The same events as text. An edit in either shows in the other")];


/// The same edit as Properties, including renaming references in the script.
pub(super) fn rename_event(app: &mut App, index: usize, event: &Event, name: &str) -> Result<(), String> {
    let mut to = event.clone();
    to.name = name.to_owned();
    app.event_apply(EventAction::Set { event: index, to: Box::new(to) })
        .map(drop)
        .map_err(|why| why.message().to_owned())
}

#[derive(Default)]
pub(super) struct List {
    /// The column sorted by, and whether from the top down. With none the
    /// events are in the script's order, which is the order they run in.
    sorted: Option<(usize, bool)>,
    /// What is typed in the last line.
    typed: String,
    naming: Option<Draft<(usize, String)>>,
}

impl List {
    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, now: &EventsNow) {
        let mut pane = Dock::new(cx.ui, Area::here(cx.ui, cx.room));
        pane.top(size::PANE_TOOLS, |bar| self.tools(cx, now, bar.width()));
        pane.fill(|body| {
            if cx.app.events.view == EventsView::Script && now.reading != Reading::NoScript {
                let fonts = cx.studio.fonts();
                game_type::text_alone(cx.ui, cx.app, &fonts, body.height());
            } else if now.reading == Reading::Ready {
                self.rows(cx, now, body);
            }
        });
        ask(cx);
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>, now: &EventsNow, w: f32) {
        let ui = cx.ui;
        let no_search = if cx.app.events.view == EventsView::Script {
            Some("Press List to search the events")
        } else {
            (now.reading != Reading::Ready).then_some("There are no events to search yet")
        };
        bar::pane_bar(ui, "events-tools", w, SEARCH_W, |end, _| match end {
            bar::End::Left => {
                let why = now.reading.why();
                let picked = cx.app.events.selected;
                let none = why.as_deref().or(picked.is_none().then_some("Pick an event first"));
                let add = Tool::new("events-add", Icon::Add, "Add an event", "Adds an event after the picked one").off(why.as_deref());
                if add.show(ui) {
                    cx.actions.push(Action::Event(EventAction::Add { name: None, event: None }));
                }
                bar::next(ui);
                let copy = Tool::new("events-copy", Icon::Duplicate, "Duplicate", "Adds a copy of the picked event after it").off(none);
                if copy.show(ui) && let Some(i) = picked {
                    cx.actions.push(Action::Event(EventAction::Duplicate(i)));
                }
                bar::next(ui);
                let delete = Tool::new("events-delete", Icon::Delete, "Delete", "Takes the picked event out").key(Bound::Own("Delete")).off(none);
                if delete.show(ui) && let Some(i) = picked {
                    cx.actions.push(Action::Event(EventAction::Remove(i)));
                }
                bar::gap(ui);
                let off = cx.app.event_try_off();
                let play = Tool::new("events-try", Icon::Play, "Try this event", "Restarts the match with this event alone, one second into the round");
                if play.off(none.or(off.as_deref())).show(ui) && let Some(i) = picked {
                    cx.actions.push(Action::Event(EventAction::Try(i)));
                }
                bar::gap(ui);
                let closed = (now.reading == Reading::NoScript).then_some("No game type script is open");
                if Tool::new("events-page", Icon::Script, "Open the script", "Shows the whole script on its own page").off(closed).show(ui) {
                    cx.actions.push(Action::FocusDoc(Doc::Rules));
                }
                bar::next(ui);
                let on = usize::from(cx.app.events.view == EventsView::Script);
                if let Some(n) = tabs::switch(ui, "events-view", &VIEWS, on) {
                    let view = if n == 0 { EventsView::List } else { EventsView::Script };
                    cx.actions.push(Action::Event(EventAction::View(view)));
                }
            }
            bar::End::Right => {
                let _off = disabled::off(ui, no_search);
                let tip = Tip::new("Search events", "Finds an event by its name, what sets it off or what it does");
                field::search(ui, "events-find", tip, "Search events", &mut cx.app.events.search, SEARCH_W);
            }
        });
    }

    fn rows(&mut self, cx: &mut Cx<'_, '_>, now: &EventsNow, body: Area) {
        let ui = cx.ui;
        let mut table = Dock::new(ui, body);
        let columns = [
            ("Name", size::FACT_LABEL[1]),
            ("When", size::LIST_SIDE_MIN),
            ("If", size::FACT_LABEL[1]),
            ("After", size::VALUE_ROW_NUMBER),
            ("How often", size::VALUE_ROW_NUMBER),
            ("Do", 0.0),
        ]
            .map(|(title, width)| Column { title, width, right: false });
        if let Some(by) = table.top(size::BAND, |_| row::table_head(ui, "events", &columns, self.sorted)).flatten() {
            row::sort_by(&mut self.sorted, by);
        }
        let in_view = if cx.app.bsp_only() { scope::here(cx.app, &now.list.events) } else { (0..now.list.events.len()).collect() };
        let all_visible = in_view.len() == now.list.events.len();
        let found = self.found(now, in_view, &cx.app.events.search);
        let searched = !cx.app.events.search.trim().is_empty();
        let rows = table.rest();
        if found.is_empty() && searched {
            let act = Some(("Clear search", "Shows all events in view"));
            if rows.draw(ui, |area| feedback::empty(ui, "events-no-match", Icon::Search, "No events match", "Try a name, an area or a squad", act, area.size())) == Some(true) {
                cx.app.events.search.clear();
            }
            return;
        }
        // Moved by hand only in the order they run in, with every one shown.
        let ordered = self.sorted.is_none() && !searched && all_visible;
        let (picked, focused, try_off) = (cx.app.events.selected, cx.focused, cx.app.event_try_off());
        let mut acts = Vec::new();
        rows.scroll(ui, "##event-rows", |col| col.put(|w| {
            for i in found {
                let event = &now.list.events[i];
                if let Some(draft) = self.naming.as_mut().filter(|draft| draft.of.0 == i && draft.of.1 == event.name) {
                    if draft.row_checked(ui, "event-rename-field", row::TableRow::Dense.height(), |name| rename_event(cx.app, i, event, name)).is_some() {
                        self.naming = None;
                    }
                    continue;
                }
                let cells = cells(now, i);
                let cells: [&str; 6] = std::array::from_fn(|n| cells[n].as_str());
                let icon = if now.problems(i).next().is_some() { Icon::Warning } else { Icon::Event };
                let id = format!("event-{i}");
                let on = row::TableRow::Dense.show_with(ui, &id, Some(icon), &columns, &cells, picked == Some(i), focused, None);
                if on.clicked {
                    acts.push(EventAction::Select(Some(i)));
                }
                acts.extend(keys(ui, &on, i, now.list.events.len(), ordered));
                let mut rename = rename::requested(ui, &on);
                if let Some(_menu) = menu::context(ui, &id, &on) {
                    rename |= MenuRow::new("event-rename", "Rename").does("Changes the event name").key(Bound::Own("F2")).show(ui);
                    acts.extend(menu_rows(ui, i, now.list.events.len(), ordered, try_off.as_deref()));
                }
                if rename {
                    self.naming = Some(Draft::new((i, event.name.clone()), &event.name));
                    crate::perf::keep_drawing("event rename");
                }
            }
            let tip = Tip::new("New event", "Type its name and press Return");
            TextField::new("event-new", tip, "Type here to add an event", w).show(ui, &mut self.typed);
            if ui.is_item_deactivated_after_edit() {
                let name = std::mem::take(&mut self.typed);
                if !name.trim().is_empty() {
                    // At the end, where the line is.
                    acts.push(EventAction::Select(None));
                    acts.push(EventAction::Add { name: Some(make::free_name(name.trim(), &now.list)), event: None });
                }
            }
        }));
        cx.actions.extend(acts.into_iter().map(Action::Event));
    }

    /// The events with every word typed, sorted.
    fn found(&self, now: &EventsNow, in_view: Vec<usize>, typed: &str) -> Vec<usize> {
        let typed = typed.trim();
        let fits = |i: &usize| typed.is_empty() || find::fits(&words::all(&now.list.events[*i]), typed).is_some();
        let mut found: Vec<usize> = in_view.into_iter().filter(fits).collect();
        if let Some((by, down)) = self.sorted {
            if by == 3 {
                found.sort_by_key(|i| now.list.events[*i].delay.0);
            } else {
                found.sort_by_key(|i| cells(now, *i)[by].to_lowercase());
            }
            if !down {
                found.reverse();
            }
        }
        found
    }
}

/// Event `i` in the table's columns.
fn cells(now: &EventsNow, i: usize) -> [String; 6] {
    let e = &now.list.events[i];
    [
        e.name.clone(),
        words::when(&e.when),
        words::only_if(&e.conditions),
        words::time(e.delay),
        words::repeat(e.repeat).to_owned(),
        words::does(e),
    ]
}

/// The keys of a row with the ring.
fn keys(ui: &Ui, on: &Touch, i: usize, count: usize, ordered: bool) -> Option<EventAction> {
    if on.key(ui, Key::Delete) || on.key(ui, Key::Backspace) {
        return Some(EventAction::Remove(i));
    }
    if !ordered || !ui.io().key_alt() {
        return None;
    }
    if i > 0 && on.key(ui, Key::UpArrow) {
        return Some(EventAction::Move { from: i, to: i - 1 });
    }
    (i + 1 < count && on.key(ui, Key::DownArrow)).then_some(EventAction::Move { from: i, to: i + 1 })
}

fn menu_rows(ui: &Ui, i: usize, count: usize, ordered: bool, try_off: Option<&str>) -> Option<EventAction> {
    let sorted = (!ordered).then_some("Show the full list in script order to move an event");
    let up = sorted.or((i == 0).then_some("It is the first"));
    let down = sorted.or((i + 1 == count).then_some("It is the last"));
    let mut act = None;
    if MenuRow::new("event-try", "Try this event").does("Starts the match again with this event alone").icon(Icon::Play).off(try_off).show(ui) {
        act = Some(EventAction::Try(i));
    }
    if MenuRow::new("event-copy", "Duplicate").does("Adds a copy after it").icon(Icon::Duplicate).show(ui) {
        act = Some(EventAction::Duplicate(i));
    }
    menu::rule(ui);
    if MenuRow::new("event-up", "Move up").does("It runs before the one over it").key(Bound::Own("Alt+Up")).off(up).show(ui) {
        act = Some(EventAction::Move { from: i, to: i.saturating_sub(1) });
    }
    if MenuRow::new("event-down", "Move down").does("It runs after the one under it").key(Bound::Own("Alt+Down")).off(down).show(ui) {
        act = Some(EventAction::Move { from: i, to: i + 1 });
    }
    menu::rule(ui);
    if MenuRow::new("event-delete", "Delete").does("Takes the event out").icon(Icon::Delete).key(Bound::Own("Delete")).danger().show(ui) {
        act = Some(EventAction::Remove(i));
    }
    act
}
