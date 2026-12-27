//! Built-in starter map sources shared by the map builder and Director.
//! Reading shader names needs no geometry compiler or map installation.
use std::collections::BTreeMap;

use serde::Deserialize;

/// The template shipped with the repository: the courtyard, walls, a ramp
/// and a platform as structure and cover as crates.
pub const SOURCE: &str = include_str!("../../../../content/new-map/courtyard.yaml");

/// Open ground: grass and hills to shape under a clear day, and the spawns
/// and flags of every mode. What a new map is when nothing else is chosen.
pub const GROUND: &str = include_str!("../../../../content/new-map/ground.yaml");

/// The empty template: a floor plate under the sky, and the spawns and
/// flags of every mode.
pub const EMPTY: &str = include_str!("../../../../content/new-map/empty.yaml");

/// The weapon range: a lane with a bench of weapons two units ahead of the
/// spawn and targets at 10, 25 and 45 units (`h2 vr --range`).
pub const RANGE: &str = include_str!("../../../../content/new-map/range.yaml");

/// Incursion's scenario: a start pad under the sky and a play volume of
/// 42 x 14 lattice cells of 32 units for live terrain patches, with the
/// vehicles, the ground shaders and the sky the mode draws on kept from
/// the base (docs/apps/studio/notes/2026-12-14-incursion-scenario.md).
pub const INCURSION: &str = include_str!("../../../../content/new-map/incursion.yaml");

/// The template a new map is made from when none is named.
pub const FIRST: &str = "ground";

/// The templates `map.new {template}` names, by name, [`FIRST`] first.
pub const TEMPLATES: [(&str, &str); 5] =
    [(FIRST, GROUND), ("empty", EMPTY), ("courtyard", SOURCE), ("range", RANGE), ("incursion", INCURSION)];

/// Only the multiplayer shader paths are needed to plan a destination.
/// Studio tests compare this projection with every full starter template.
pub fn roles(name: &str) -> Option<BTreeMap<String, String>> {
    #[derive(Deserialize)]
    struct Template {
        multiplayer: Multiplayer,
    }

    #[derive(Deserialize)]
    struct Multiplayer {
        #[serde(default)]
        roles: BTreeMap<String, String>,
    }

    let (_, yaml) = TEMPLATES
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case(name.trim()))?;
    let template: Template = serde_yaml_ng::from_str(yaml).expect("valid built-in map template");
    Some(template.multiplayer.roles)
}
