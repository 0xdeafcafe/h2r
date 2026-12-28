//! How a squad arrives, or when a trigger fires. Only the event edits the timing.

use ::rules::events::{Action, Event, Ticks, Trigger, Who};
use dear_imgui_rs::Ui;

use crate::app::events::words;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::field::Shown;
use crate::ui::kit::form::Property;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Len, Pad, Stick};
use crate::ui::kit::row::Row;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::screens::parts::inset;

fn timing(trigger: &Trigger) -> (String, Option<&str>) {
    match trigger {
        Trigger::Enters { area, who: Who::Players } => ("Any player enters".into(), Some(area)),
        Trigger::Leaves { area, who: Who::Players } => ("Any player leaves".into(), Some(area)),
        Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } => {
            let when = words::when(trigger);
            (when.strip_suffix(area.as_str()).unwrap_or(&when).trim_end().to_owned(), Some(area))
        }
        _ => (words::when(trigger), None),
    }
}

fn delay(ticks: Ticks) -> String {
    let time = words::time(ticks);
    if ticks == Ticks::seconds(1) { "1 second".into() } else { format!("{} seconds", time.trim_end_matches(" s")) }
}

fn fact(ui: &Ui, id: &str, tip: Tip<'_>, value: &str, icon: Option<Icon>) {
    let line = Property { id, tip, fixed: true, ..Property::default() };
    line.show(ui, |w, _| {
        let cells: &[Len] = if icon.is_some() { &[Len::Is(size::ICON), Len::REST] } else { &[Len::REST] };
        layout::across(ui, [w, size::FIELD], cells, space::ICON, |n, cell| {
            if let Some(icon) = icon.filter(|_| n == 0) {
                icon::draw(ui, icon, cell.stick(Stick::Centre, [size::ICON; 2]).corners().0);
            } else {
                let shown = Shown::new(id, tip.note(value), value, cell.width());
                Shown { ink: t::TEXT, ..shown }.show(ui);
            }
        });
    });
}

fn when(ui: &Ui, prefix: &str, event: &Event, here: Option<&str>) {
    let (when, area) = timing(&event.when);
    fact(ui, &format!("{prefix}-when"), Tip::new("When", "The event's trigger"), &when, None);
    if let Some(area) = area.filter(|name| Some(*name) != here) {
        fact(ui, &format!("{prefix}-area"), Tip::new("Area", "The trigger volume"), area, Some(Icon::Volume));
    }
    fact(ui, &format!("{prefix}-after"), Tip::new("After", "The event's delay"), &delay(event.delay), None);
}

/// A squad’s caller. Each link opens the matching spawn action.
pub(in crate::ui::screens::world) fn link(ui: &Ui, id: &str, e: &Event, detail: &str, only: bool) -> bool {
    let timing = format!("{}, after {}", words::when(&e.when), words::time(e.delay));
    let tip = format!("Open {}. {}. {}. {}", e.name, timing, words::repeat(e.repeat), detail);
    if !only {
        let hit = Row::new(id, &e.name).list().icon(Icon::Event).note(words::repeat(e.repeat)).does(&tip).show(ui);
        super::super::parts::lines(ui, Icon::Clock, t::LABEL, &timing);
        return hit.clicked || hit.opened;
    }
    let mut clicked = false;
    let event = Property { id, tip: Tip::new("Event", &tip), fixed: true, ..Property::default() };
    event.show(ui, |w, _| {
        let link = Button::new(id, &e.name, &tip).tone(Tone::Link);
        clicked = link.width(link.natural(ui).min(w)).show(ui);
    });
    when(ui, id, e, None);
    open(ui, "squad-event-open") || clicked
}

pub(in crate::ui::screens::world) fn volume(ui: &Ui, event: &Event, here: Option<&str>, show_calls: bool) -> bool {
    when(ui, "volume-event", event, here);
    if show_calls && !event.actions.is_empty() {
        let squads = event.actions.iter().all(|a| matches!(a, Action::SpawnSquad { .. } | Action::Spawn { .. }));
        let calls = event.actions.iter().map(|action| match action {
            Action::SpawnSquad { squad, .. } if squads => squad.clone(),
            Action::Spawn { squads: entries } if squads => entries.iter().map(|s| s.squad.as_str()).collect::<Vec<_>>().join(", "),
            _ => words::action(action),
        }).collect::<Vec<_>>().join(", ");
        fact(ui, "volume-event-calls", Tip::new("Calls", "The event's actions"), &calls, squads.then_some(Icon::Squad));
    }
    open(ui, "volume-event-open")
}

fn open(ui: &Ui, id: &str) -> bool {
    let button = Button::new(id, "Open event", "Shows the event and its actions").icon(Icon::Event);
    let pad = Pad { top: space::GROUP, bottom: space::EDGE, ..Pad::sides(space::EDGE + space::ICON, 0.0) };
    inset(ui, pad, |width| {
        let row = Area::here(ui, [width, size::BUTTON]);
        row.stick(Stick::Right, [button.natural(ui), size::BUTTON])
            .draw(ui, |cell| button.width(cell.width()).show(ui)).unwrap_or(false)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trigger_and_the_area_read_as_separate_properties() {
        let trigger = Trigger::Enters { area: "great_hall_floor".into(), who: Who::Players };
        assert_eq!(timing(&trigger), ("Any player enters".into(), Some("great_hall_floor")));
        assert_eq!(delay(Ticks::seconds(1)), "1 second");
        assert_eq!(delay(Ticks::seconds(2)), "2 seconds");
    }
}
