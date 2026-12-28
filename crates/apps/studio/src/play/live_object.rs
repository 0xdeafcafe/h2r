//! What the paired game says of the selected object: the inspector's
//! **In the game** section (docs/apps/studio/click-to-edit.md, "One
//! selection, one inspector"). Read from the sample the viewport draws, so
//! it moves with the picture; nothing here asks the game or writes to it.
//! An agent has the same state from `mirror.objects`.
use agent_proto::live::Object;
use agent_proto::sim::objects::handle;
use live_mirror::Sample;
use map::TagId;
use scenario_edit::geometry::{Vec3, dot};

use super::select;
use crate::app::{App, props};
use crate::viewport::mirror::WorldPoses;

/// One object as the shown sample has it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct LiveObject {
    pub id: u32,
    /// The definition's name; none when the open map has no such tag.
    pub tag: Option<String>,
    /// In the world, a carried object's parents applied.
    pub position: Option<Vec3>,
    /// World units a second.
    pub speed: f32,
    /// Fractions of full.
    pub body: f32,
    pub shield: f32,
    /// The player whose unit it is, and their team.
    pub player: Option<(String, i64)>,
    /// What that player holds.
    pub holds: Option<String>,
    /// The player that holds it, or the object it is attached to.
    pub on: Option<String>,
    /// The stream has stopped: this is the last that came.
    pub stale: bool,
}

/// The streamed object of the selection: the loose one picked in the
/// World, else the one the game made from the one selected placement.
/// None without a paired game on this map.
pub(crate) fn selected(app: &App) -> Option<LiveObject> {
    let sample = app.pairing.shown.as_ref()?;
    let id = match select::selected_object(app).or_else(|| crate::api::tour_state::selected_object(app)) {
        Some(id) => id,
        None => match app.session.selection().as_slice() {
            [entry] => select::object_of(app, *entry)?,
            _ => return None,
        },
    };
    let object = sample.objects.iter().find(|o| o.id == id)?;
    Some(read(sample, object, |tag| app.tags.tag(tag).map(|t| t.name.clone())))
}

/// The player at this machine, as the running game has them.
pub(crate) fn yours(app: &App) -> Option<LiveObject> {
    let (_, object) = app.pairing.player()?;
    let sample = app.pairing.shown.as_ref()?;
    Some(read(sample, object, |tag| app.tags.tag(tag).map(|t| t.name.clone())))
}

fn read(sample: &Sample, object: &Object, name: impl Fn(TagId) -> Option<String>) -> LiveObject {
    // An object by its tag's name, or its handle.
    let called = |id: u32| {
        let object = sample.objects.iter().find(|o| o.id == id);
        object.and_then(|o| name(TagId(o.tag?))).unwrap_or_else(|| handle(id))
    };
    let player = sample.players.iter().find(|p| p.unit == Some(object.id));
    let holder = sample.players.iter().find(|p| p.held == Some(object.id));
    LiveObject {
        id: object.id,
        tag: object.tag.and_then(|t| name(TagId(t))),
        position: WorldPoses::unit_position(sample, object),
        speed: dot(object.velocity, object.velocity).sqrt(),
        body: object.body,
        shield: object.shield,
        player: player.map(|p| (p.name.clone(), i64::from(p.team))),
        holds: player.and_then(|p| p.held).map(called),
        on: holder.map(|p| p.name.clone()).or_else(|| object.parent.map(called)),
        stale: sample.stale,
    }
}

impl LiveObject {
    /// The section's rows: a label, its unit and the value.
    pub(crate) fn rows(&self) -> Vec<(&'static str, &'static str, String)> {
        let percent = |v: f32| format!("{:.0}%", v * 100.0);
        let mut rows = vec![("Object", "", handle(self.id))];
        if let Some(tag) = &self.tag {
            rows.push(("Tag", "", tag.clone()));
        }
        if let Some((name, team)) = &self.player {
            rows.push(("Player", "", name.clone()));
            rows.push(("Team", "", props::team_name(*team)));
        }
        if let Some(on) = &self.on {
            rows.push(("Carried by", "", on.clone()));
        }
        if let Some(held) = &self.holds {
            rows.push(("Holds", "", held.clone()));
        }
        if let Some([x, y, z]) = self.position {
            rows.push(("Position", "wu", format!("{x:.2}, {y:.2}, {z:.2}")));
        }
        rows.push(("Speed", "wu/s", format!("{:.2}", self.speed)));
        rows.push(("Health", "", percent(self.body)));
        rows.push(("Shield", "", percent(self.shield)));
        rows
    }
}

#[cfg(test)]
#[path = "live_object_tests.rs"]
mod tests;
