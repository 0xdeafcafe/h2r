//! The Event tool (docs/apps/studio/events.md, "The tool"): what a press on
//! the picture puts into the picked event, the event itself at the right
//! ([`form`]) and the level's events under the picture ([`list`]).

mod form;
mod list;
mod sheet;

use std::sync::Arc;

use ::rules::events::Action as Does;

use super::hand::Hand;
use crate::app::events::make::Put;
use crate::app::events::{EventAction, EventsNow, EventsView, Reading, words};
use crate::app::world_tool::WorldTool;
use crate::app::{Action, App};
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::{bar, feedback};
use crate::ui::screens::game_type;
use crate::ui::shell::{Cell, Cx, Pane, Place, Status};

/// Follow a use without recreating the event or losing the selected action.
pub(super) fn follow(cx: &mut Cx<'_, '_>, index: usize, action: Option<usize>) {
    if let Err(why) = cx.app.take_world_tool(WorldTool::Event) {
        cx.app.error(why);
        return;
    }
    cx.actions.push(Action::Event(EventAction::View(EventsView::List)));
    cx.actions.push(Action::Event(EventAction::Select(Some(index))));
    cx.actions.push(Action::Event(EventAction::Pick(action)));
}

/// A use of a squad or volume. Keep the timing on the event that owns it.
pub(super) fn link(ui: &dear_imgui_rs::Ui, id: &str, e: &::rules::events::Event, detail: &str) -> bool {
    use crate::ui::kit::{row::Row, tokens};
    let when = format!("{}, after {}", words::when(&e.when), words::time(e.delay));
    let tip = format!("Open {}. {}. {}. {}", e.name, when, words::repeat(e.repeat), detail);
    let hit = Row::new(id, &e.name).list().icon(Icon::Event).note(words::repeat(e.repeat)).does(&tip).show(ui);
    super::parts::lines(ui, Icon::Clock, tokens::LABEL, &when);
    hit.clicked || hit.opened
}

/// The parts of the options bar: what a press puts in.
const PUTS: [(Put, &str, Icon, &str, &str); 4] = [
    (Put::Area, "event-put-area", Icon::Volume, "Area", "The event happens when a player enters the area you press or draw"),
    (Put::Squad, "event-put-squad", Icon::Squad, "Squad", "The squad you press spawns, or one of the Firefight kit does at the area or the thing you press"),
    (Put::Place, "event-put-place", Icon::Target, "Place", "What is picked under Do happens at the area or the thing you press"),
    (Put::Door, "event-put-door", Icon::Door, "Door", "The event opens the door you press"),
];

#[derive(Default)]
pub(super) struct Events {
    form: form::Form,
    list: list::List,
    /// The events as last read, for the lines that take the app as it is.
    now: Arc<EventsNow>,
}

impl Events {
    fn read(&mut self, app: &mut App) -> Arc<EventsNow> {
        self.now = app.events_now();
        self.now.clone()
    }
}

impl Hand for Events {
    fn tool(&self) -> WorldTool {
        WorldTool::Event
    }

    fn icon(&self) -> Icon {
        Icon::Event
    }

    fn name(&self) -> &'static str {
        "Event"
    }

    fn does(&self) -> &'static str {
        "Makes something happen in a match: when a player enters an area, a squad spawns"
    }

    fn options(&mut self, cx: &mut Cx<'_, '_>) {
        let now = self.read(cx.app);
        let ui = cx.ui;
        let start = ui.cursor_screen_pos()[0];
        let off = now.reading.why();
        for (n, (put, id, icon, name, does)) in PUTS.into_iter().enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            if Tool::new(id, icon, name, does).on(cx.app.events.put == put).off(off.as_deref()).show(ui) {
                cx.actions.push(Action::Event(EventAction::Aim(put)));
            }
        }
        bar::gap(ui);
        try_tools(cx, "event");
        let words = tried(cx.app).unwrap_or_else(|| "Try this event".into());
        bar::next(ui);
        if ui.cursor_screen_pos()[0] - start + ui.calc_text_size(&words)[0] < cx.room[0] {
            bar::word(ui, &words);
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("event", "Event", Icon::Event, Place::Right), Pane::new("events", "Events", Icon::Event, Place::Foot)]
    }

    fn pane(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        let now = self.read(cx.app);
        if id == "events" {
            self.list.show(cx, &now);
        } else {
            self.form.show(cx, &now);
        }
    }

    fn facts(&self, app: &App) -> Option<(String, String)> {
        let event = self.now.list.events.get(app.events.selected?)?;
        Some((event.name.clone(), words::when(&event.when)))
    }

    fn status(&self, app: &App) -> Status {
        let count = self.now.list.events.len();
        let mut cells = Vec::new();
        if let Some(words) = tried(app) {
            cells.push(Cell { id: "event-tried", words, does: "The game plays this event alone. Press to put the whole script back", acts: true });
        }
        let wrong = (0..count).filter(|i| self.now.problems(*i).next().is_some()).count();
        if wrong > 0 {
            let words = if wrong == 1 { "1 event has a problem".into() } else { format!("{wrong} events have problems") };
            cells.push(Cell { id: "event-problems", words, does: "Goes to the first event with something wrong", acts: true });
        }
        let words = if count == 1 { "1 event".into() } else { format!("{count} events") };
        cells.push(Cell { id: "event-count", words, does: "How many events the level has", acts: false });
        let mut hint = self.hint(app);
        if !hint.ends_with('.') {
            hint.push('.');
        }
        Status { hint, cells }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        match id {
            "event-tried" => cx.actions.push(Action::Event(EventAction::PutBack)),
            "event-problems" => {
                let now = self.read(cx.app);
                let first = (0..now.list.events.len()).find(|i| now.problems(*i).next().is_some());
                cx.actions.push(Action::Event(EventAction::Select(first)));
                cx.show_pane("event");
            }
            _ => {}
        }
    }

    fn taken(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.disarm();
        cx.show_pane("event");
        cx.show_pane("events");
    }

    fn put_away(&mut self, cx: &mut Cx<'_, '_>) {
        cx.studio.viewport.tools.event.put_away();
        self.form.leave(cx);
    }

    fn frame(&mut self, cx: &mut Cx<'_, '_>) {
        let now = self.read(cx.app);
        let tool = &mut cx.studio.viewport.tools.event;
        // With no events to put it in, a press only selects.
        tool.on = now.reading == Reading::Ready;
        tool.put = cx.app.events.put;
    }
}

impl Events {
    fn hint(&self, app: &App) -> String {
        if let Some(why) = self.now.reading.why() {
            return why;
        }
        let event = app.events.selected.and_then(|i| self.now.list.events.get(i));
        let row = event.zip(app.events.action).and_then(|(e, row)| e.actions.get(row));
        match (app.events.put, row) {
            (Put::Area, _) => "Drag on the ground to draw an area, or press one".into(),
            (Put::Squad, Some(Does::Order { .. })) => "Press the squad the order is for".into(),
            (Put::Squad, _) => "Press a squad to spawn it, or an area or a thing for a Firefight squad".into(),
            (Put::Place, Some(row)) => format!("Press where this happens: {}", words::action(row)),
            (Put::Place, None) => "Pick something under Do first, then press where it happens".into(),
            (Put::Door, _) => "Press a door, and the event opens it".into(),
        }
    }
}

/// What is said of the event the game was sent to try.
fn tried(app: &App) -> Option<String> {
    let tried = app.events_tried()?;
    Some(match &tried.waits {
        Some(waits) => format!("{} waits until {waits}", tried.name),
        None => format!("Trying {}", tried.name),
    })
}

/// Play the picked event alone, and put the script back. `id` tells the
/// bar's from the pane's.
fn try_tools(cx: &mut Cx<'_, '_>, id: &str) {
    let picked = cx.app.events.selected;
    let off = if picked.is_none() { Some("Pick an event first".into()) } else { cx.app.event_try_off() };
    let (play, back) = (format!("{id}-try"), format!("{id}-back"));
    let does = "Starts the match again with this event alone, a second into the round";
    if Tool::new(&play, Icon::Play, "Try this event", does).off(off.as_deref()).show(cx.ui)
        && let Some(i) = picked
    {
        cx.actions.push(Action::Event(EventAction::Try(i)));
    }
    bar::next(cx.ui);
    let off = cx.app.events_tried().is_none().then_some("No event is being tried");
    if Tool::new(&back, Icon::Refresh, "Put the script back", "Starts the match again with every event").off(off).show(cx.ui) {
        cx.actions.push(Action::Event(EventAction::PutBack));
    }
}

/// What stands where the events would, while the open script gives none.
fn no_list(cx: &mut Cx<'_, '_>, now: &EventsNow, id: &str, room: [f32; 2]) {
    let start = Some(("Start a script", "Opens a new script named after the level, for its events"));
    let first = now.findings.first().map(ToString::to_string).unwrap_or_default();
    let (icon, words, hint, act, does) = match &now.reading {
        Reading::Ready => return,
        Reading::NoScript => (Icon::Script, "No game type script is open".to_owned(), "Events are part of one", start, EventAction::Start),
        Reading::BuiltIn(game) => {
            (Icon::Script, format!("The open script plays {game}"), "A built-in game holds no events", start, EventAction::Start)
        }
        Reading::Unread => {
            let show = Some(("Show the script", "Shows the events as text, where the line can be put right"));
            (Icon::Warning, "A line of the events was changed by hand".to_owned(), first.as_str(), show, EventAction::View(EventsView::Script))
        }
    };
    if feedback::empty(cx.ui, id, icon, &words, hint, act, room) {
        if does != EventAction::Start {
            cx.show_pane("events");
        }
        cx.actions.push(Action::Event(does));
    }
}

/// The question about a script with unsaved edits, which a new one would
/// take the place of. The script's own page asks it too.
fn ask(cx: &mut Cx<'_, '_>) {
    if cx.app.front_doc() == Some(crate::app::Doc::Map) {
        game_type::replace_dialog(cx.ui, cx.app);
    }
}

#[cfg(test)]
mod tests;
