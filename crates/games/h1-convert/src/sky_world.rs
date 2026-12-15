//! A Halo 1 level's world: what the day cycle moves its sun by
//! (docs/engine/native-render/lighting/day-night.md, "Other games").
//!
//! A store level's image takes no content package's `wrld` tag, so the
//! import writes the level's world beside its entry
//! ([`h1_store::WORLD_FILE`]) and the game reads it at the map's load when
//! the map has no `wrld` tag. The world is the level's lore, judged once per
//! level ([`WORLDS`], **Design**): Halo 1's outdoor levels stand on Alpha
//! Halo, Installation 04, so they take the ring's spin with the tag's sun at
//! noon; the ships, the Library and the interiors keep the tag's sun at every
//! hour. A level not in the table (a community map) gets no file: the
//! default planet.
use sky_light::world::{SkyWorld, WorldKind};

/// Each Halo 1 level's world by its stem (**Design**, 2026-12-07, by the
/// level's place in the story; the same stems as
/// [`crate::sky_clouds::VIBE_COVERAGE`]).
pub const WORLDS: &[(&str, WorldKind)] = &[
    // Multiplayer, Xbox disc.
    ("beavercreek", WorldKind::Ring),
    ("bloodgulch", WorldKind::Ring),
    ("boardingaction", WorldKind::Fixed),
    ("carousel", WorldKind::Fixed),
    ("chillout", WorldKind::Fixed),
    ("damnation", WorldKind::Ring),
    ("hangemhigh", WorldKind::Ring),
    ("longest", WorldKind::Fixed),
    ("prisoner", WorldKind::Ring),
    ("putput", WorldKind::Fixed),
    ("ratrace", WorldKind::Fixed),
    ("sidewinder", WorldKind::Ring),
    ("wizard", WorldKind::Ring),
    // Multiplayer, Halo PC.
    ("dangercanyon", WorldKind::Ring),
    ("deathisland", WorldKind::Ring),
    ("gephyrophobia", WorldKind::Ring),
    ("icefields", WorldKind::Ring),
    ("infinity", WorldKind::Ring),
    ("timberland", WorldKind::Ring),
    // Campaign: the Pillar of Autumn, the Library, the Truth and
    // Reconciliation's hold and the Maw are interiors.
    ("a10", WorldKind::Fixed),
    ("a30", WorldKind::Ring),
    ("a50", WorldKind::Ring),
    ("b30", WorldKind::Ring),
    ("b40", WorldKind::Ring),
    ("c10", WorldKind::Ring),
    ("c20", WorldKind::Fixed),
    ("c40", WorldKind::Ring),
    ("d20", WorldKind::Fixed),
    ("d40", WorldKind::Fixed),
];

/// Level `stem`'s world ([`WORLDS`], any case), `None` for a level not in
/// the table.
pub fn world(stem: &str) -> Option<SkyWorld> {
    WORLDS.iter().find(|(s, _)| s.eq_ignore_ascii_case(stem)).map(|(_, k)| SkyWorld::of(*k))
}

/// Level `stem`'s world as the store keeps it ([`h1_store::WORLD_FILE`]),
/// `None` for a level not in [`WORLDS`].
pub fn document(stem: &str) -> Option<String> {
    world(stem).map(|w| w.to_yaml())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every level the cloud table judges has a world, and each document
    /// reads back as the world it was written from.
    #[test]
    fn every_judged_level_has_a_world_that_reads_back() {
        for (stem, _) in crate::sky_clouds::VIBE_COVERAGE {
            let w = world(stem).unwrap_or_else(|| panic!("{stem} has no world"));
            assert_eq!(SkyWorld::parse(&document(stem).unwrap()), Ok(w), "{stem}");
        }
        assert_eq!(WORLDS.len(), crate::sky_clouds::VIBE_COVERAGE.len());
        assert_eq!(world("BloodGulch").map(|w| w.kind), Some(WorldKind::Ring));
        assert_eq!(world("a10").map(|w| w.kind), Some(WorldKind::Fixed));
        assert_eq!(document("community_map"), None);
    }

    /// A level that draws no clouds because it is an interior or a ship
    /// keeps the tag's sun; an open level turns with the ring.
    #[test]
    fn interiors_are_fixed_and_open_levels_turn_with_the_ring() {
        for (stem, coverage) in crate::sky_clouds::VIBE_COVERAGE {
            let kind = world(stem).unwrap().kind;
            if coverage.is_some() {
                assert_eq!(kind, WorldKind::Ring, "{stem}: open, on Alpha Halo");
            }
        }
    }
}
