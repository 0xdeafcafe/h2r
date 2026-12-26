//! `show_area` and `hide_area` on the host (docs/formats/game-markers/gametype-markers.md,
//! "The boundary in play"): the walls of the areas a script shows in play.
//!
//! The VM keeps the shown areas in its state (`rules::vm::RulesExt::shown`,
//! at most eight: a zone object and a team). [`of`] gives each its wall
//! from the zone's shape (`super::zones::Zones`), and the runtime
//! publishes them after every tick (`Runtime::walls`);
//! the world-line source of Forge's markers draws each alone
//! (`crate::markers_world::draw_walls`), with no pip and no
//! label, whatever the tool is doing.
//!
//! `show_marker` and `hide_marker` are the same for a flag's marker
//! (`RulesExt::markers`, at most sixteen): [`markers`] gives each its play
//! form (docs/formats/game-markers/gametype-marker-forms.md, "When a form
//! shows"), published after every tick beside the walls
//! (`crate::markers_world::publish_script`).

use crate::markers_world::{Entry, Wall, play_entry};

use game_markers::Kind;
use guest_layout::GuestMemory;

use super::zones::{Shape, Zones};
use crate::rules::census::{self, Table};

/// The walls of `shown`, in order: a zone with no shape (the map has no
/// flag for it) has none.
pub fn of(shown: &[(u32, Option<u8>)], zones: &Zones) -> Vec<Wall> {
    shown
        .iter()
        .filter_map(|&(zone, team)| {
            let Shape::Area { at, yaw, area } = &zones.get(zone)?.shape;
            Some(Wall {
                name: format!("zone:{zone:x}"),
                team,
                at: *at,
                yaw: *yaw,
                area: area.clone(),
            })
        })
        .collect()
}

/// The markers of `shown`, in order, each the play form of its flag's kind
/// with the zone's shape for the kinds that have an area. A flag whose label
/// has no marker, or that the map does not have, has none.
pub fn markers(shown: &[(u32, Option<u8>)], zones: &Zones, table: &Table) -> Vec<Entry> {
    shown
        .iter()
        .filter_map(|&(zone, team)| {
            let thing = table.get(zone)?;
            let Shape::Area { at, yaw, area } = &zones.get(zone)?.shape;
            let kind = if thing.text == "hill_corner" {
                Kind::Hill(area.clone())
            } else {
                Kind::of_label(&thing.text)?.with_area(area.clone())
            };
            let id = forge_doc::Endpoint::base(thing.block, thing.index);
            Some(play_entry(id, kind, team, thing.number, *at, *yaw))
        })
        .collect()
}

/// The markers of `shown` on a machine that does not run the script, as
/// [`client`] reads its walls.
pub fn client_markers(m: &dyn GuestMemory, shown: &[(u32, Option<u8>)]) -> Vec<Entry> {
    let Ok(things) = census::things(m) else {
        return Vec::new();
    };
    let table = Table::of_census(&things);
    markers(shown, &Zones::read(m, &table), &table)
}

/// The walls of `shown` on a machine that does not run the script (a
/// client that received a walls cue, `::rules::show::Cue::Walls`): the
/// zones are read from its own copy of the map, which is the one the
/// host's script ran over (the census with the areas the map was saved
/// with), so the same flags give the same shapes.
pub fn client(m: &dyn GuestMemory, shown: &[(u32, Option<u8>)]) -> Vec<Wall> {
    let Ok(things) = census::things(m) else {
        return Vec::new();
    };
    of(shown, &Zones::read(m, &Table::of_census(&things)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The wire's zone base is a netgame flag's handle with no index.
    #[test]
    fn the_cues_zone_base_is_a_netgame_flags_handle() {
        let flag = census::HANDLE | (forge_doc::BlockKind::NetgameFlags as u32) << 16;
        assert_eq!(flag, ::rules::show::ZONE_BASE);
    }

    #[test]
    fn a_zone_the_map_has_no_flag_for_has_no_wall() {
        assert!(of(&[(9, Some(1)), (4, None)], &Zones::default()).is_empty());
    }
}
