//! The New scenario dialog's fields and what it says of a starter, the same
//! wherever the map is built.

use starter_map::{Kind, Template};

/// The New scenario dialog's fields.
#[derive(Clone, Debug)]
pub struct NewMapForm {
    pub title: String,
    pub kind: Kind,
    /// A starter's name (`map.templates`).
    pub template: &'static str,
    /// Build was pressed: the dialog closes when the new map opens.
    pub built: bool,
}

impl Default for NewMapForm {
    fn default() -> Self {
        Self { title: String::new(), kind: Kind::Multiplayer, template: starter_map::FIRST, built: false }
    }
}

/// What a map of `kind` from `t` holds, in one line.
pub(crate) fn holds_line(t: &Template, kind: Kind) -> String {
    match kind {
        Kind::Multiplayer => format!(
            "Holds {} spawns, {} flags, {} equipment spawners; starts {}",
            t.multiplayer.spawns.len(),
            t.multiplayer.flags.len(),
            t.multiplayer.items.len(),
            t.multiplayer.modes.iter().map(|m| m.name()).collect::<Vec<_>>().join(", ")
        ),
        Kind::Campaign => format!(
            "Holds the player's start and a squad of {} with {} firing positions",
            t.campaign.ai.squad.count,
            t.campaign.ai.zone.firing_positions.len()
        ),
    }
}
