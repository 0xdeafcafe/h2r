//! The Event pane: the picked event as a sentence. When, only if, do, then
//! the one thing under **Only if** or **Do** that is picked
//! (docs/apps/studio/events.md, "The tool").

use dear_imgui_rs::{Key, MouseButton, Ui};
use ::rules::events::{Action as Does, Audience, Condition, Decimal, Door, Event, Part, Placing, Repeat, Ticks, Trigger, Who};

use super::sheet::{Kinds, Num, Picked, Sheet, Typed, kind_rows};
use super::list::rename_event;
use super::no_list;
use crate::app::events::make::{self, Take};
use crate::app::events::{EventAction, EventsNow, EventsView, Reading, words};
use crate::app::{Action, props::TEAM_NAMES};
use crate::ui::kit::button::{Button, Tool};
use crate::ui::kit::drag::{self, Cargo, Carried};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::field::{Change, TextField};
use crate::ui::kit::form::Property;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::rename::Draft;
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::{feedback, form};
use crate::ui::screens::world::parts::lines;
use crate::ui::shell::Cx;

/// The rows under **Do**, as a drag carries them.
const DO_ROWS: &str = "event-do";

pub(super) struct Form {
    when: bool,
    only_if: bool,
    does: bool,
    part: bool,
    in_a_match: bool,
    /// The condition picked. One thing under Only if and Do is picked at a
    /// time: the row of Do is the app's.
    condition: Option<usize>,
    /// The event that is of.
    of: Option<usize>,
    typed: Typed,
    name: Option<Draft<(usize, String)>>,
    /// A number is being dragged: one step until it is let go.
    dragging: bool,
}

impl Default for Form {
    fn default() -> Self {
        Self { when: true, only_if: true, does: true, part: true, in_a_match: true, condition: None, of: None, typed: None, name: None, dragging: false }
    }
}

impl Form {
    fn name(&mut self, cx: &mut Cx<'_, '_>, i: usize, event: &Event, was: Option<&Event>) -> bool {
        let ui = cx.ui;
        let draft = &mut self.name;
        if draft.as_ref().is_none_or(|draft| draft.of.0 != i || draft.of.1 != event.name) {
            *draft = Some(Draft::new((i, event.name.clone()), &event.name).unfocused());
        }
        let tip = Tip::new("Name", "What the list, the script and other events call it");
        let was = was.map(|e| e.name.as_str()).filter(|name| *name != event.name);
        let change = if was.is_some() { Change::Everywhere } else { Change::None };
        let row = Property { id: "event-name", tip, change, was: was.unwrap_or_default(), value: &event.name, ..Property::default() };
        let mut finished = None;
        let hit = row.show(ui, |w, _| {
            if let Some(draft) = draft.as_mut() {
                let field = TextField::new("event-name", tip, "", w).change(change);
                finished = draft.show_checked(ui, field, |name| rename_event(cx.app, i, event, name));
            }
        });
        if let Some(finished) = finished {
            *draft = None;
            if finished.is_some() {
                return true;
            }
        }
        if let Some(name) = hit.copied.as_deref().or(was.filter(|_| hit.reset)) {
            match rename_event(cx.app, i, event, name) {
                Ok(()) => return true,
                Err(why) => {
                    let draft = draft.get_or_insert_with(|| Draft::new((i, event.name.clone()), &event.name));
                    draft.refuse(why);
                }
            }
        }
        false
    }

    pub(super) fn show(&mut self, cx: &mut Cx<'_, '_>, now: &EventsNow) {
        if now.reading != Reading::Ready {
            let room = cx.room;
            return no_list(cx, now, "event-none", room);
        }
        let Some(i) = cx.app.events.selected else {
            let (words, hint) = if now.list.events.is_empty() {
                ("No events yet", "An event says: when this happens, do that")
            } else {
                ("No event is picked", "Pick one in Events, or press an area")
            };
            let act = Some(("Add an event", "Adds one that says its name when a round starts, for you to change"));
            if feedback::empty(cx.ui, "event-first", Icon::Event, words, hint, act, cx.room) {
                cx.actions.push(Action::Event(EventAction::Add { name: None, event: None }));
            }
            return;
        };
        if self.of != Some(i) {
            (self.of, self.condition) = (Some(i), None);
        }
        let ui = cx.ui;
        let _id = ui.push_id(i);
        let was = cx.app.event_saved(now, i);
        let mut event = now.list.events[i].clone();
        // The picked row of Do puts the condition's away.
        if cx.app.events.action.is_some() {
            self.condition = None;
        }
        self.condition = self.condition.filter(|n| *n < event.conditions.len());

        refused(ui, cx.app.events.refused.as_deref());
        if self.name(cx, i, &event, was.as_ref()) {
            return;
        }
        let mut sheet = Sheet { ui, now, event: i, typed: &mut self.typed, moved: false };
        form::band(ui, "event-when", "When", "", &mut self.when);
        if self.when {
            when(&mut sheet, &mut event, was.as_ref());
        }
        let moved = sheet.moved;

        // Each list says what was pressed in it, once it is drawn.
        let mut pick = None;
        let mut condition = self.condition;
        only_if(cx, now, i, &mut event, &mut self.only_if, &mut condition);
        if condition.is_some() && condition != self.condition {
            pick = Some(None);
        }
        self.condition = condition;
        if let Some(row) = do_rows(cx, now, i, &mut event, &mut self.does) {
            pick = Some(row);
        }

        let mut sheet = Sheet { ui, now, event: i, typed: &mut self.typed, moved };
        if let Some(n) = self.condition.filter(|n| *n < event.conditions.len()) {
            form::band(ui, "event-part", &words::condition(&event.conditions[n]), "", &mut self.part);
            if self.part {
                let was = was.as_ref().and_then(|w| w.conditions.get(n));
                condition_rows(&mut sheet, &mut event.conditions[n], was);
            }
        } else if let Some(n) = cx.app.events.action.filter(|n| *n < event.actions.len()) {
            form::band(ui, "event-part", &words::action(&event.actions[n]), "", &mut self.part);
            if self.part {
                let was = was.as_ref().and_then(|w| w.actions.get(n));
                let player = gives_player(&event.when);
                if action_rows(&mut sheet, &mut event.actions[n], was, player) {
                    cx.actions.push(Action::Event(EventAction::View(EventsView::Script)));
                }
            }
        }
        let moved = sheet.moved;
        in_a_match(ui, now, i, &event, &mut self.in_a_match);

        // One edit a frame: what was changed above is one event.
        if event != now.list.events[i] {
            let to = Box::new(event);
            cx.actions.push(Action::Event(if moved { EventAction::Gesture { event: i, to } } else { EventAction::Set { event: i, to } }));
        }
        if let Some(row) = pick {
            cx.actions.push(Action::Event(EventAction::Pick(row)));
        }
        self.dragging |= moved;
        if self.dragging && !ui.is_mouse_down(MouseButton::Left) {
            self.leave(cx);
        }
    }

    /// A drag of a number ends with the tool.
    pub(super) fn leave(&mut self, cx: &mut Cx<'_, '_>) {
        if std::mem::take(&mut self.dragging) {
            cx.actions.push(Action::Event(EventAction::EndGesture));
        }
    }
}

/// Why the last edit was not taken.
fn refused(ui: &Ui, why: Option<&str>) {
    if let Some(why) = why {
        lines(ui, Icon::Error, t::ERROR, why);
    }
}

/// What is wrong with it, and what a match makes of it.
fn in_a_match(ui: &Ui, now: &EventsNow, i: usize, event: &Event, open: &mut bool) {
    let mut notes = words::in_a_match(event);
    let starts = |a: &Does| matches!(a, Does::Start { event: name, .. } if *name == event.name);
    if event.when == Trigger::Started && !now.list.events.iter().flat_map(|e| &e.actions).any(starts) {
        notes.push("No event starts it yet. Give another one Start another event under Do");
    }
    let wrong: Vec<String> = now.problems(i).map(ToString::to_string).collect();
    if notes.is_empty() && wrong.is_empty() {
        return;
    }
    form::band(ui, "event-match", "In a match", "", open);
    if *open {
        wrong.iter().for_each(|w| lines(ui, Icon::Error, t::ERROR, w));
        notes.iter().for_each(|n| lines(ui, Icon::Warning, t::TEXT, n));
    }
}

const REPEATS: [Repeat; 3] = [Repeat::Once, Repeat::OnceARound, Repeat::Always];
const NEVER: &str = "There is nothing to choose";

/// Whether an event of `when` knows the player who set it off.
const fn gives_player(when: &Trigger) -> bool {
    matches!(
        when,
        Trigger::Enters { who: Who::Players | Who::Team(_), .. } | Trigger::Leaves { who: Who::Players | Who::Team(_), .. } | Trigger::Pressed { .. }
    )
}

fn cap(words: &str) -> String {
    let mut letters = words.chars();
    letters.next().map_or_else(String::new, |c| c.to_uppercase().chain(letters).collect())
}

fn who(w: &Who) -> String {
    match w {
        Who::Players => "Any player".into(),
        Who::Team(n) => format!("{} players", cap(&words::team(*n))),
        Who::Anything => "Anything that moves".into(),
        Who::Object(name) => name.clone(),
    }
}

/// `none`, then every team.
fn teams(none: &str) -> Vec<(Option<u8>, String)> {
    let one = (0..TEAM_NAMES.len() as u8).map(|n| (Some(n), team(Some(n))));
    std::iter::once((None, none.to_owned())).chain(one).collect()
}

fn team(n: Option<u8>) -> String {
    n.map_or_else(|| "Every team".into(), |n| cap(&words::team(n)))
}

fn when(s: &mut Sheet<'_>, event: &mut Event, was: Option<&Event>) {
    let names = make::TRIGGERS.map(|words| ("", words));
    let kinds = Kinds {
        says: ("event-happens", "Happens", "What sets the event off"),
        names: &names,
        on: make::trigger_kind(&event.when),
        was: was.map(|w| make::trigger_kind(&w.when)),
    };
    let now = s.now;
    let picked = s.kind(&kinds, |n| make::trigger(n, &event.when, now));
    let old = was.map(|w| &w.when);
    take(picked, &mut event.when, old);
    let at = &mut event.when;
    s.named((&mut *at, old), ("event-area", "Area", "Where it happens. Press an area in the picture, or draw one"), Take::Area, |w| match w {
        Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } => Some(area),
        _ => None,
    });
    let mut anyone: Vec<(Who, String)> = vec![(Who::Players, who(&Who::Players))];
    anyone.extend((0..TEAM_NAMES.len() as u8).map(|n| (Who::Team(n), who(&Who::Team(n)))));
    anyone.push((Who::Anything, who(&Who::Anything)));
    anyone.extend(now.names(Take::Object).into_iter().map(|n| (Who::Object(n.clone()), n)));
    s.choice((&mut *at, old), ("event-who", "Who", "Who or what sets it off"), None, &anyone, NEVER, who, |w| match w {
        Trigger::Enters { who, .. } | Trigger::Leaves { who, .. } => Some(who),
        _ => None,
    });
    s.named((&mut *at, old), ("event-when-squad", "Squad", "The squad that sets it off"), Take::Squad, |w| match w {
        Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => Some(squad),
        _ => None,
    });
    count(s, (&mut *at, old), ("event-when-count", "Fewer than", "It happens when the squad has fewer left than this"), |w| match w {
        Trigger::SquadBelow { count, .. } => Some(count),
        _ => None,
    });
    s.named((&mut *at, old), ("event-switch", "Switch", "The switch a player presses"), Take::Object, |w| match w {
        Trigger::Pressed { switch, .. } => Some(switch),
        _ => None,
    });
    s.choice((&mut *at, old), ("event-press-team", "Who", "Whose press sets it off"), None, &teams("Any player"), NEVER, |n| team(*n), |w| match w {
        Trigger::Pressed { team, .. } => Some(team),
        _ => None,
    });
    s.named((&mut *at, old), ("event-destroyed", "Object", "It happens when this has no health left, or is gone"), Take::Object, |w| match w {
        Trigger::Destroyed { object } => Some(object),
        _ => None,
    });
    seconds(s, (&mut *at, old), ("event-timer", "At", "How long into the round. An event that happens each time comes round as often again"), |w| match w {
        Trigger::Timer { after } => Some(after),
        _ => None,
    });
    let set = make::objectives(&now.list);
    s.listed((&mut *at, old), ("event-objective", "Objective", "It happens when another event sets this"), Icon::Flag, &set, "No event sets an objective yet", |w| match w {
        Trigger::ObjectiveSet { text } => Some(text),
        _ => None,
    });
    seconds(s, (&mut *event, was), ("event-after", "After", "How long it waits once it is set off"), |e| Some(&mut e.delay));
    let repeats = REPEATS.map(|r| (r, words::repeat(r).to_owned()));
    let says = ("event-often", "How often", "Once in the match, once in each round, or each time it is set off");
    s.choice((event, was), says, None, &repeats, NEVER, |r| words::repeat(*r).into(), |e| Some(&mut e.repeat));
}

/// What was picked for a kind goes in the place of `at`.
fn take<K: Clone>(picked: Option<Picked<K>>, at: &mut K, was: Option<&K>) {
    match (picked, was) {
        (Some(Picked::New(new)), _) => *at = new,
        (Some(Picked::Saved), Some(was)) => at.clone_from(was),
        _ => {}
    }
}

fn seconds<T: Clone>(s: &mut Sheet<'_>, at: (&mut T, Option<&T>), says: (&'static str, &'static str, &'static str), get: impl Fn(&mut T) -> Option<&mut Ticks>) {
    s.number(at, says, Num::SECONDS, |v| words::seconds(*v), words::ticks, get);
}

fn count<T: Clone>(s: &mut Sheet<'_>, at: (&mut T, Option<&T>), says: (&'static str, &'static str, &'static str), get: impl Fn(&mut T) -> Option<&mut u32>) {
    s.number(at, says, Num::COUNT, |v| *v as f32, |x| x.round() as u32, get);
}

fn percent<T: Clone>(
    s: &mut Sheet<'_>,
    at: (&mut T, Option<&T>),
    says: (&'static str, &'static str, &'static str),
    least: f32,
    get: impl Fn(&mut T) -> Option<&mut u8>,
) {
    s.number(at, says, Num::PERCENT.from(least), |v| f32::from(*v), |x| x.round() as u8, get);
}

/// The band of the conditions, which must all hold. The one picked goes to
/// `picked`.
fn only_if(cx: &mut Cx<'_, '_>, now: &EventsNow, i: usize, event: &mut Event, open: &mut bool, picked: &mut Option<usize>) {
    let ui = cx.ui;
    let note = if event.conditions.is_empty() { "always".to_owned() } else { format!("all {}", event.conditions.len()) };
    let mut add = None;
    form::band_with(ui, "event-if", "Only if", &note, open, size::TOOL + space::ICON, || {
        if Tool::new("event-if-add", Icon::Add, "Add a condition", "Adds something that must hold for the event to happen").show(ui) {
            menu::open_below(ui, "##event-if-kinds", false);
        }
        if let Some(_list) = menu::popup(ui, "##event-if-kinds") {
            add = kind_rows(ui, &make::CONDITIONS.map(|words| ("", words)), None, |n| make::condition(n, i, now));
        }
    });
    if let Some(new) = add {
        event.conditions.push(new);
        *picked = Some(event.conditions.len() - 1);
        *open = true;
        return;
    }
    if !*open {
        return;
    }
    let mut gone = None;
    for (n, c) in event.conditions.iter().enumerate() {
        let id = format!("event-if-{n}");
        let words = words::condition(c);
        let bad = now.problems(i).any(|f| f.part == Part::Condition(n));
        let row = Row::new(&id, &words).list().icon(if bad { Icon::Warning } else { condition_icon(c) }).selected(*picked == Some(n), cx.focused);
        let hit = row.does("Must hold for the event to happen").trail_on_hover(Icon::Close, "Remove", "Takes the condition out").show(ui);
        if hit.clicked {
            *picked = Some(n);
        }
        if hit.trail || hit.at.key(ui, Key::Delete) || hit.at.key(ui, Key::Backspace) {
            gone = Some(n);
        }
    }
    if let Some(n) = gone {
        event.conditions.remove(n);
        *picked = None;
    }
}

/// The band of what it does. Answers the row to pick, when that changes.
fn do_rows(cx: &mut Cx<'_, '_>, now: &EventsNow, i: usize, event: &mut Event, open: &mut bool) -> Option<Option<usize>> {
    let ui = cx.ui;
    let picked = cx.app.events.action;
    let mut add = None;
    form::band_with(ui, "event-do", "Do", &event.actions.len().to_string(), open, size::TOOL + space::ICON, || {
        if Tool::new("event-do-add", Icon::Add, "Add something it does", "Adds a door, a squad, a message, a sound").show(ui) {
            menu::open_below(ui, "##event-do-kinds", false);
        }
        if let Some(_list) = menu::popup(ui, "##event-do-kinds") {
            add = kind_rows(ui, &make::ACTIONS, None, |n| make::action(n, i, now));
        }
    });
    if let Some(new) = add {
        event.actions.push(new);
        *open = true;
        return Some(Some(event.actions.len() - 1));
    }
    if !*open {
        return None;
    }
    let count = event.actions.len();
    let [x, top] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let mut pick = None;
    let mut edit = None;
    for (n, a) in event.actions.iter().enumerate() {
        let id = format!("event-do-{n}");
        let (words, lasts) = (words::action(a), words::lasts(a));
        let bad = now.problems(i).any(|f| f.part == Part::Action(n));
        let icon = if bad { Icon::Warning } else { action_icon(a) };
        let row = Row::new(&id, &words).list().icon(icon).note(&lasts).selected(picked == Some(n), cx.focused);
        let hit = row.does("Drag it to change the order").trail_on_hover(Icon::Close, "Remove", "The event does not do this any more").show(ui);
        if hit.clicked {
            pick = Some(Some(n));
        }
        drag::carry(ui, &hit.at, || Carried {
            what: Cargo::Entry { of: DO_ROWS.into(), key: n.to_string() },
            name: words.clone(),
            icon,
            picture: None,
            count: 1,
        });
        if hit.trail {
            edit = Some(Edit::Remove(n));
        }
        edit = edit.or(row_keys(ui, &hit.at, n, count));
        if let Some(_menu) = menu::context(ui, &id, &hit.at) {
            edit = edit.or(row_menu(ui, n, count));
        }
    }
    let foot = ui.cursor_screen_pos()[1];
    let dropped = drag::land_between(ui, [x, top], [x + w, foot], size::ROW, |c| match &c.what {
        Cargo::Entry { of, .. } if of == DO_ROWS => Some(Ok("Do it here in the order".into())),
        _ => None,
    });
    if let Some((slot, Carried { what: Cargo::Entry { key, .. }, .. })) = dropped
        && let Ok(from) = key.parse::<usize>()
    {
        // The row leaves its own place first.
        edit = Some(Edit::Move(from, if slot > from { slot - 1 } else { slot }));
    }
    drag::scroll_near_edge(ui);
    edit.map_or(pick, |edit| edit.apply(&mut event.actions, picked))
}

/// What is done to the rows of Do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Edit {
    Remove(usize),
    Copy(usize),
    Move(usize, usize),
}

impl Edit {
    /// The row to pick after it, when that is another than `picked`.
    fn apply(self, rows: &mut Vec<Does>, picked: Option<usize>) -> Option<Option<usize>> {
        match self {
            Edit::Remove(n) if n < rows.len() => {
                rows.remove(n);
                let left = match picked {
                    Some(p) if p == n => None,
                    Some(p) if p > n => Some(p - 1),
                    same => same,
                };
                (left != picked).then_some(left)
            }
            Edit::Copy(n) if n < rows.len() => {
                let copy = rows[n].clone();
                rows.insert(n + 1, copy);
                Some(Some(n + 1))
            }
            Edit::Move(from, to) if from != to && from.max(to) < rows.len() => {
                let row = rows.remove(from);
                rows.insert(to, row);
                Some(Some(to))
            }
            _ => None,
        }
    }
}

fn row_keys(ui: &Ui, on: &crate::ui::kit::touch::Touch, n: usize, count: usize) -> Option<Edit> {
    if on.key(ui, Key::Delete) || on.key(ui, Key::Backspace) {
        return Some(Edit::Remove(n));
    }
    if !ui.io().key_alt() {
        return None;
    }
    if n > 0 && on.key(ui, Key::UpArrow) {
        return Some(Edit::Move(n, n - 1));
    }
    (n + 1 < count && on.key(ui, Key::DownArrow)).then_some(Edit::Move(n, n + 1))
}

fn row_menu(ui: &Ui, n: usize, count: usize) -> Option<Edit> {
    let mut edit = None;
    if MenuRow::new("do-copy", "Duplicate").does("Does it twice").icon(Icon::Duplicate).show(ui) {
        edit = Some(Edit::Copy(n));
    }
    let (first, last) = ((n == 0).then_some("It is the first"), (n + 1 == count).then_some("It is the last"));
    if MenuRow::new("do-up", "Move up").does("Does it before the one over it").key(Bound::Own("Alt+Up")).off(first).show(ui) {
        edit = Some(Edit::Move(n, n.saturating_sub(1)));
    }
    if MenuRow::new("do-down", "Move down").does("Does it after the one under it").key(Bound::Own("Alt+Down")).off(last).show(ui) {
        edit = Some(Edit::Move(n, n + 1));
    }
    menu::rule(ui);
    if MenuRow::new("do-remove", "Remove").does("The event does not do this any more").key(Bound::Own("Delete")).danger().show(ui) {
        edit = Some(Edit::Remove(n));
    }
    edit
}

const fn condition_icon(c: &Condition) -> Icon {
    match c {
        Condition::SquadBelow { .. } | Condition::SquadAtLeast { .. } => Icon::Squad,
        Condition::PlayersIn { .. } => Icon::Volume,
        Condition::Standing { .. } => Icon::Crate,
        Condition::Happened { .. } | Condition::NotHappened { .. } => Icon::Event,
        Condition::Chance { .. } => Icon::Rules,
        Condition::Script { .. } => Icon::Script,
    }
}

const fn action_icon(a: &Does) -> Icon {
    match a {
        Does::Door { .. } | Does::GoTo { .. } => Icon::Door,
        Does::Move { .. } => Icon::Move,
        Does::Spawn { .. } | Does::SpawnSquad { .. } => Icon::Squad,
        Does::Order { .. } => Icon::Target,
        Does::DropShip { .. } => Icon::Vehicle,
        Does::PlayMusic { .. } | Does::StopMusic | Does::PlaySound { .. } => Icon::Sound,
        Does::Message { .. } | Does::Title { .. } => Icon::Text,
        Does::Objective { .. } | Does::Checkpoint => Icon::Flag,
        Does::Damage { .. } => Icon::Collide,
        Does::Remove { .. } => Icon::Remove,
        Does::Cinematic { .. } => Icon::Film,
        Does::TimeOfDay { .. } | Does::ResetTimeOfDay => Icon::Sun,
        Does::Start { .. } => Icon::Event,
        Does::Wait { .. } => Icon::Clock,
        Does::Script { .. } => Icon::Script,
    }
}

fn condition_rows(s: &mut Sheet<'_>, at: &mut Condition, was: Option<&Condition>) {
    s.named((&mut *at, was), ("if-squad", "Squad", "The squad that is counted"), Take::Squad, |c| match c {
        Condition::SquadBelow { squad, .. } | Condition::SquadAtLeast { squad, .. } => Some(squad),
        _ => None,
    });
    count(s, (&mut *at, was), ("if-below", "Fewer than", "The squad has fewer left than this"), |c| match c {
        Condition::SquadBelow { count, .. } => Some(count),
        _ => None,
    });
    count(s, (&mut *at, was), ("if-least", "At least", "The squad has this many left, or more"), |c| match c {
        Condition::SquadAtLeast { count, .. } => Some(count),
        _ => None,
    });
    s.named((&mut *at, was), ("if-area", "Area", "Where the players are counted"), Take::Area, |c| match c {
        Condition::PlayersIn { area, .. } => Some(area),
        _ => None,
    });
    count(s, (&mut *at, was), ("if-players", "At least", "This many players are in it, or more"), |c| match c {
        Condition::PlayersIn { at_least, .. } => Some(at_least),
        _ => None,
    });
    s.named((&mut *at, was), ("if-object", "Object", "It has health left"), Take::Object, |c| match c {
        Condition::Standing { object } => Some(object),
        _ => None,
    });
    let others: Vec<String> = s.now.list.events.iter().enumerate().filter(|(n, _)| *n != s.event).map(|(_, e)| e.name.clone()).collect();
    s.listed((&mut *at, was), ("if-event", "Event", "The other event that is asked about"), Icon::Event, &others, "There is no other event", |c| match c {
        Condition::Happened { event } | Condition::NotHappened { event } => Some(event),
        _ => None,
    });
    let hundred = Num { ends: [1.0, 99.0], ..Num::PERCENT };
    let says = ("if-chance", "Chance", "How many times in a hundred it happens");
    s.number((&mut *at, was), says, hundred, |v: &u8| f32::from(*v), |x| x.round() as u8, |c| match c {
        Condition::Chance { percent } => Some(percent),
        _ => None,
    });
    s.text((at, was), ("if-test", "Test", "A test in the rules language, on one line"), "count(players) > 1", |c| match c {
        Condition::Script { test } => Some(test),
        _ => None,
    });
}

/// Squad `k` of a spawn or of a drop ship.
fn placing(a: &mut Does, k: usize) -> Option<&mut Placing> {
    match a {
        Does::Spawn { squads } => squads.get_mut(k),
        Does::DropShip { squad } if k == 0 => Some(squad),
        _ => None,
    }
}

/// The rows of a thing it does. Whether its script is asked for: more than
/// a line is written there.
fn action_rows(s: &mut Sheet<'_>, at: &mut Does, was: Option<&Does>, player: bool) -> bool {
    let kinds = Kinds {
        says: ("do-kind", "Does", "What happens"),
        names: &make::ACTIONS,
        on: make::action_kind(at),
        was: was.map(make::action_kind),
    };
    let (now, event) = (s.now, s.event);
    take(s.kind(&kinds, |n| make::action(n, event, now)), at, was);
    match at {
        Does::Door { .. } | Does::GoTo { .. } | Does::Move { .. } | Does::Damage { .. } | Does::Remove { .. } => object_rows(s, at, was),
        Does::Spawn { .. } | Does::SpawnSquad { .. } | Does::DropShip { .. } => squad_rows(s, at, was),
        Does::Order { .. } => {
            s.named((&mut *at, was), ("do-order-squad", "Squad", "The squad that is told"), Take::Squad, |a| match a {
                Does::Order { squad, .. } => Some(squad),
                _ => None,
            });
            let now = s.now;
            let says = ("do-order", "Order", "The level's order it goes by from here");
            s.listed((at, was), says, Icon::Target, now.level.names.orders(), make::NO_ORDER, |a| match a {
                Does::Order { order, .. } => Some(order),
                _ => None,
            });
        }
        Does::Message { .. } | Does::Title { .. } | Does::Objective { .. } => line_rows(s, at, was, player),
        Does::PlayMusic { .. } | Does::PlaySound { .. } | Does::Cinematic { .. } | Does::TimeOfDay { .. } => show_rows(s, at, was),
        Does::Script { lines } if lines.trim().contains('\n') => {
            let button = Button::new("do-script", "Show the script", "Shows its lines, in the Events pane").icon(Icon::Script);
            let ui = s.ui;
            let [x, y] = ui.cursor_screen_pos();
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            let hit = button.show(ui);
            end_at(ui, [x, y + size::BUTTON + 2.0 * space::ICON]);
            return hit;
        }
        Does::Script { .. } => s.text((at, was), ("do-line", "Line", "What it does, in the rules language"), "", |a| match a {
            Does::Script { lines } => Some(lines),
            _ => None,
        }),
        Does::StopMusic => lines(s.ui, Icon::Info, t::DIM, "The music an event plays stops"),
        Does::Checkpoint => lines(s.ui, Icon::Info, t::DIM, "Players spawn near where they stand, until the next one"),
        Does::ResetTimeOfDay => lines(s.ui, Icon::Info, t::DIM, "The game type's hour again, or the level's own light"),
        Does::Start { .. } => {
            let others = make::startable(&s.now.list);
            s.listed((&mut *at, was), ("do-start", "Event", "The event that happens next"), Icon::Event, &others, make::NONE_STARTS, |a| match a {
                Does::Start { event, .. } => Some(event),
                _ => None,
            });
            seconds(s, (at, was), ("do-start-after", "Waits", "How long from here until it happens. 0 is at once"), |a| match a {
                Does::Start { after, .. } => Some(after),
                _ => None,
            });
        }
        Does::Wait { .. } => {
            let time = Num { ends: [0.1, Num::SECONDS.ends[1]], ..Num::SECONDS };
            s.number((at, was), ("do-wait", "Waits", "What is under it in Do happens this much later"), time, |v| words::seconds(*v), words::ticks, |a| match a {
                Does::Wait { time } => Some(time),
                _ => None,
            });
        }
    }
    false
}

/// Doors, lifts and other objects.
fn object_rows(s: &mut Sheet<'_>, at: &mut Does, was: Option<&Does>) {
    s.named((&mut *at, was), ("do-door", "Door", "The door it works. Take Door in the bar and press one"), Take::Object, |a| match a {
        Does::Door { door, .. } => Some(door),
        _ => None,
    });
    let doors = [(Door::Open, "Opens"), (Door::Close, "Closes"), (Door::Lock, "Closes and locks"), (Door::Unlock, "Unlocks")].map(|(d, w)| (d, w.to_owned()));
    let says = ("do-door-to", "Then it", "A locked door stays closed until an event unlocks it, or the round starts again");
    s.choice((&mut *at, was), says, None, &doors, NEVER, |_| String::new(), |a| match a {
        Does::Door { to, .. } => Some(to),
        _ => None,
    });
    s.named((&mut *at, was), ("do-machine", "Goes", "The door or the lift that is sent"), Take::Machine, |a| match a {
        Does::GoTo { machine, .. } => Some(machine),
        _ => None,
    });
    percent(s, (&mut *at, was), ("do-way", "To", "How far along its way: 0 is its start and 100 its end"), 0.0, |a| match a {
        Does::GoTo { percent, .. } => Some(percent),
        _ => None,
    });
    s.named((&mut *at, was), ("do-move", "Object", "What is moved"), Take::Movable, |a| match a {
        Does::Move { object, .. } => Some(object),
        _ => None,
    });
    s.named((&mut *at, was), ("do-move-to", "To", "Where it goes. Take Place in the bar and press one"), Take::Spot, |a| match a {
        Does::Move { to, .. } => Some(to),
        _ => None,
    });
    seconds(s, (&mut *at, was), ("do-over", "Over", "How long it takes. 0 puts it there at once"), |a| match a {
        Does::Move { over, .. } => Some(over),
        _ => None,
    });
    s.named((&mut *at, was), ("do-damage", "Object", "What is damaged"), Take::Object, |a| match a {
        Does::Damage { object, .. } => Some(object),
        _ => None,
    });
    percent(s, (&mut *at, was), ("do-damage-by", "Takes", "How much of a full body it loses"), 1.0, |a| match a {
        Does::Damage { percent, .. } => Some(percent),
        _ => None,
    });
    s.named((at, was), ("do-remove", "What", "An object, or every member of a squad"), Take::Gone, |a| match a {
        Does::Remove { what } => Some(what),
        _ => None,
    });
}

const ARRIVES: [(&str, &str); 2] = [("", "Already there"), ("", "By drop ship")];

fn squad_rows(s: &mut Sheet<'_>, at: &mut Does, was: Option<&Does>) {
    let kinds = Kinds {
        says: ("do-arrives", "Arrives by", "Stands there at once, or a drop ship of its kind brings it"),
        names: &ARRIVES,
        on: usize::from(matches!(at, Does::DropShip { .. })),
        was: was.and_then(|w| match w {
            Does::Spawn { .. } | Does::SpawnSquad { .. } => Some(0),
            Does::DropShip { .. } => Some(1),
            _ => None,
        }),
    };
    let picked = s.kind(&kinds, |n| match (n, &*at) {
        (0, Does::DropShip { squad }) => Ok(Does::Spawn { squads: vec![squad.clone()] }),
        (1, Does::Spawn { squads }) => match &squads[..] {
            [squad] => Ok(Does::DropShip { squad: squad.clone() }),
            _ => Err("A drop ship brings one squad, and this spawns several".into()),
        },
        (1, Does::SpawnSquad { .. }) => Err("A drop ship brings a squad of the Firefight kit, and this is one of the level's own".into()),
        (_, same) => Ok(same.clone()),
    });
    take(picked, at, was);
    if let Does::SpawnSquad { .. } = at {
        return own_squad_rows(s, at, was);
    }
    let count_of = |a: &Does| if let Does::Spawn { squads } = a { squads.len() } else { 1 };
    let squads = count_of(&*at);
    let classes: Vec<(String, String)> = make::classes().into_iter().map(|c| (c.to_owned(), cap(&c.replace('_', " ")))).collect();
    let ui = s.ui;
    let mut gone = None;
    for k in 0..squads {
        let _id = ui.push_id(k);
        if squads > 1
            && let Some(p) = placing(at, k)
        {
            let note = format!("{} {}", p.count, p.class.replace('_', " "));
            let row = Row::new("do-squad-head", &p.squad).list().icon(Icon::Squad).note(&note);
            if row.does("One of the squads it spawns at once").trail(Icon::Close, "Remove", "Does not spawn this squad").show(ui).trail {
                gone = Some(k);
            }
        }
        // One squad at once may be the level's own in its place.
        let of = if matches!(at, Does::Spawn { .. }) && squads == 1 { Take::Squad } else { Take::Slot };
        s.named((&mut *at, was), ("do-squad", "Squad", "Which squad it is, for other events to ask about"), of, |a| spawned(a, k));
        if of == Take::Squad {
            make::settle(at, s.event, s.now);
            if let Does::SpawnSquad { .. } = at {
                return;
            }
        }
        s.choice((&mut *at, was), ("do-class", "Who", "What its members are"), None, &classes, NEVER, String::clone, |a| placing(a, k).map(|p| &mut p.class));
        count(s, (&mut *at, was), ("do-count", "How many", "How many members it has"), |a| placing(a, k).map(|p| &mut p.count));
        s.named((&mut *at, was), ("do-at", "Where", "Where it stands. Take Place in the bar and press one"), Take::Place, |a| placing(a, k).map(|p| &mut p.at));
    }
    if let Does::Spawn { squads } = at {
        if let Some(k) = gone {
            squads.remove(k);
        }
        let made = make::placing(s.event, s.now);
        let [x, y] = ui.cursor_screen_pos();
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
        let off = made.as_ref().err().map(String::as_str);
        if Button::new("do-squad-add", "Another squad", "Spawns one more at the same time").icon(Icon::Add).off(off).show(ui) {
            squads.extend(made.clone().ok());
        }
        end_at(ui, [x, y + size::BUTTON + 2.0 * space::ICON]);
    }
}

/// The squad of a spawn, or of its place `k`, whichever kind it is of.
fn spawned(a: &mut Does, k: usize) -> Option<&mut String> {
    match a {
        Does::SpawnSquad { squad, .. } => Some(squad),
        a => placing(a, k).map(|p| &mut p.squad),
    }
}

/// A squad of the level's own, which says itself who comes and where.
fn own_squad_rows(s: &mut Sheet<'_>, at: &mut Does, was: Option<&Does>) {
    let now = s.now;
    s.named((&mut *at, was), ("do-squad", "Squad", "Which squad it is, for other events to ask about"), Take::Squad, |a| spawned(a, 0));
    make::settle(at, s.event, now);
    let mut orders = vec![(None, "As the squad has it".to_owned())];
    orders.extend(now.level.names.orders().iter().map(|o| (Some(o.clone()), o.clone())));
    let says = ("do-then", "Then", "The level's order it goes by. The Squad tool makes them");
    s.choice((&mut *at, was), says, None, &orders, NEVER, |o| o.clone().unwrap_or_default(), |a| match a {
        Does::SpawnSquad { order, .. } => Some(order),
        _ => None,
    });
    if let Does::SpawnSquad { .. } = at {
        lines(s.ui, Icon::Info, t::DIM, "Who it is, how many there are and where they stand are the squad's own. The Squad tool has them");
    }
}

/// Lines a player reads.
fn line_rows(s: &mut Sheet<'_>, at: &mut Does, was: Option<&Does>, player: bool) {
    let says = |to: &Audience| match to {
        Audience::All => "Everyone".to_owned(),
        Audience::Team(n) => team(Some(*n)),
        Audience::Player => "The player who set it off".into(),
        Audience::TheirTeam => "That player's team".into(),
    };
    let mut to = vec![Audience::All];
    // Only what a player sets off has one to speak to.
    if player {
        to.extend([Audience::Player, Audience::TheirTeam]);
    }
    to.extend((0..TEAM_NAMES.len() as u8).map(Audience::Team));
    let to: Vec<(Audience, String)> = to.into_iter().map(|a| (a, says(&a))).collect();
    s.choice((&mut *at, was), ("do-to", "To", "Who reads it"), None, &to, NEVER, says, |a| match a {
        Does::Message { to, .. } => Some(to),
        _ => None,
    });
    s.choice((&mut *at, was), ("do-objective-team", "For", "Whose objective it is"), None, &teams("Every team"), NEVER, |n| team(*n), |a| match a {
        Does::Objective { team, .. } => Some(team),
        _ => None,
    });
    s.text((at, was), ("do-text", "Text", "What it says"), "", |a| match a {
        Does::Message { text, .. } | Does::Title { text } | Does::Objective { text, .. } => Some(text),
        _ => None,
    });
}

/// Music, sounds, cinematics and the hour.
fn show_rows(s: &mut Sheet<'_>, at: &mut Does, was: Option<&Does>) {
    let now = s.now;
    let level = &now.level;
    s.listed((&mut *at, was), ("do-music", "Music", "The level's music that plays"), Icon::Sound, &level.music, "The level has no music", |a| match a {
        Does::PlayMusic { track } => Some(track),
        _ => None,
    });
    s.listed((&mut *at, was), ("do-sound", "Sound", "The level's sound that plays"), Icon::Sound, &level.sounds, "The level has no sound", |a| match a {
        Does::PlaySound { sound, .. } => Some(sound),
        _ => None,
    });
    let everywhere = |at: &Option<String>| at.clone().unwrap_or_else(|| "Everywhere".into());
    let mut spots = vec![(None, everywhere(&None))];
    spots.extend(now.names(Take::Spot).into_iter().map(|n| (Some(n.clone()), n)));
    let says = ("do-sound-at", "Where", "Where it is heard from. Take Place in the bar and press one");
    s.choice((&mut *at, was), says, None, &spots, NEVER, everywhere, |a| match a {
        Does::PlaySound { at, .. } => Some(at),
        _ => None,
    });
    let none = crate::app::events::NO_CINEMATIC;
    s.listed((&mut *at, was), ("do-film", "Cinematic", "The level's cinematic that plays"), Icon::Film, &level.cinematics, none, |a| match a {
        Does::Cinematic { name } => Some(name),
        _ => None,
    });
    let hours = Num { unit: "hours", ends: [0.0, 24.0], step: 0.05, decimals: 2, fills: true };
    let to = |v: &Decimal| f64::from(*v) as f32;
    let from = |x: f32| Decimal::from(f64::from(x));
    s.number((&mut *at, was), ("do-hour", "Time", "The hour the sun is put at, from 0 to 24"), hours, to, from, |a| match a {
        Does::TimeOfDay { hour, .. } => Some(hour),
        _ => None,
    });
    let pace = Num { unit: "hours a minute", ends: [0.0, 24.0], fills: false, ..hours };
    s.number((at, was), ("do-pace", "Then runs", "How fast the day goes on from there. 0 stands still"), pace, to, from, |a| match a {
        Does::TimeOfDay { pace, .. } => Some(pace),
        _ => None,
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picked_row_stays_picked_through_an_edit_of_the_others() {
        let rows = || vec![Does::Checkpoint, Does::StopMusic, Does::ResetTimeOfDay];
        let after = |edit: Edit, picked: Option<usize>| {
            let mut rows = rows();
            let pick = edit.apply(&mut rows, picked);
            (rows, pick)
        };
        assert_eq!(after(Edit::Remove(0), Some(2)), (vec![Does::StopMusic, Does::ResetTimeOfDay], Some(Some(1))));
        assert_eq!(after(Edit::Remove(2), Some(0)), (vec![Does::Checkpoint, Does::StopMusic], None));
        assert_eq!(after(Edit::Remove(1), Some(1)).1, Some(None));
        assert_eq!(after(Edit::Move(2, 0), Some(1)), (vec![Does::ResetTimeOfDay, Does::Checkpoint, Does::StopMusic], Some(Some(0))));
        assert_eq!(after(Edit::Move(1, 3), None), (rows(), None));
        assert_eq!(after(Edit::Copy(1), None).0.len(), 4);
    }
}
