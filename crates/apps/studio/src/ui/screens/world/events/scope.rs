//! Which event rows belong with the chosen BSP. The trigger owns the
//! location, so adding an action elsewhere does not move the event.
use ::rules::events::{Event, Trigger};
use scenario_edit::{NameKind, NameRow, Role, encounters::Target, layout};

use crate::app::App;

pub(in crate::ui::screens::world) fn here(app: &App, events: &[Event]) -> Vec<usize> {
    let Some(bsp) = app.bsp_now() else { return (0..events.len()).collect() };
    let Some(level) = app.session.scenario() else { return (0..events.len()).collect() };
    let names = level.script_names();
    in_bsp(events, bsp, |trigger| {
        let find = |kind, name: &str| names.iter().find(|row| row.kind == kind && row.name.eq_ignore_ascii_case(name));
        let position = |row: &NameRow| {
            let (block, index) = row.of?;
            let field = layout::block(block).role(Role::Position)?;
            level.get(block, index, field.name).ok()?.as_vec3()
        };
        match trigger {
            Trigger::Enters { area, .. } | Trigger::Leaves { area, .. } => {
                let row = find(NameKind::Volume, area)?;
                let volume = app.session.volumes()?.triggers.get(row.index).filter(|v| v.in_world())?;
                app.bsp_at(volume.frame.center()?)
            }
            Trigger::SquadDown { squad } | Trigger::SquadBelow { squad, .. } => {
                app.encounter_bsp(Target::Squad(find(NameKind::Squad, squad)?.index))
            }
            Trigger::Pressed { switch, .. } => app.bsp_at(position(find(NameKind::Object, switch)?)?),
            Trigger::Destroyed { object } => app.bsp_at(position(find(NameKind::Object, object)?)?),
            _ => None,
        }
    })
}

/// The trigger volume `event` happens in, while the level has it.
pub(super) fn area(app: &App, event: &Event) -> Option<usize> {
    let (Trigger::Enters { area, .. } | Trigger::Leaves { area, .. }) = &event.when else { return None };
    app.session.volumes()?.triggers.iter()
        .position(|v| v.in_world() && v.name.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(area)))
}

/// Level-wide events and events with an unresolved trigger stay in view.
fn in_bsp(events: &[Event], bsp: u16, locate: impl Fn(&Trigger) -> Option<u16>) -> Vec<usize> {
    events.iter().enumerate().filter(|(_, event)| locate(&event.when).is_none_or(|at| at == bsp)).map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use ::rules::events::Who;

    use super::*;

    #[test]
    fn a_bsp_keeps_its_events_and_events_without_a_located_trigger() {
        let area = |name: &str| Trigger::Enters { area: name.into(), who: Who::Players };
        let events = [
            Event::new("hall", area("hall"), vec![]),
            Event::new("round", Trigger::RoundStart, vec![]),
            Event::new("shore", area("shore"), vec![]),
            Event::new("missing", area("missing"), vec![]),
        ];
        let locate = |trigger: &Trigger| match trigger {
            Trigger::Enters { area, .. } if area == "hall" => Some(1),
            Trigger::Enters { area, .. } if area == "shore" => Some(3),
            _ => None,
        };
        assert_eq!(in_bsp(&events, 1, locate), [0, 1, 3]);
        assert_eq!(in_bsp(&events, 3, locate), [1, 2, 3]);
        assert_eq!(in_bsp(&events, 2, locate), [1, 3]);
    }
}
