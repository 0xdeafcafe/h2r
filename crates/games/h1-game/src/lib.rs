//! Halo 1's manifest: its answer to every engine capability, as today's
//! code behaves ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//! An `owed` reply is the design; its note says what runs instead.

use game_registry::{Capability, Game, Health, Hud, Reply, SensorCentre, Store};

/// Halo 1's campaign levels, as a converted map's header names them.
pub const CAMPAIGN_LEVELS: [&str; 10] = ["a10", "a30", "a50", "b30", "b40", "c10", "c20", "c40", "d20", "d40"];

/// Whether the map `name` (a header's, any case) is one of Halo 1's
/// campaign levels.
pub fn is_campaign_level(name: &str) -> bool {
    CAMPAIGN_LEVELS.iter().any(|l| l.eq_ignore_ascii_case(name.trim()))
}

/// Halo: Combat Evolved, model word `halo1`.
pub struct Halo1;

/// The one instance [`register`] hands the registry.
pub static GAME: Halo1 = Halo1;

/// Adds Halo 1 to the process's game registry.
pub fn register() {
    game_registry::register(&GAME);
}

impl Game for Halo1 {
    fn key(&self) -> &'static str {
        "halo1"
    }

    fn name(&self) -> &'static str {
        "Halo: Combat Evolved"
    }

    fn label(&self) -> &'static str {
        "Halo 1"
    }

    fn level_word(&self) -> &'static str {
        "h1"
    }

    fn words(&self) -> &'static [&'static str] {
        &["ce", "halo 1", "halo ce"]
    }

    /// `<store>/halo1/`, its tags under `halo1\`, its maps `halo1_<stem>`.
    fn store(&self) -> Option<Store> {
        Some(Store { dir: "halo1", key_prefix: "halo1\\", map_prefix: "halo1_", format: "halo1" })
    }

    fn campaign_levels(&self) -> &'static [&'static str] {
        &CAMPAIGN_LEVELS
    }

    /// The body does not heal; health packs refill it.
    fn health(&self) -> Option<Health> {
        Some(Health { body_heals: false })
    }

    /// The sensor at the centre the converter measured (`hud_sensor`).
    fn hud(&self) -> Option<Hud> {
        Some(Hud {
            sensor: SensorCentre::Map,
            energy_huds: &[
                r"halo1\weapons\plasma rifle\plasma rifle_h1_weapon_hud",
                r"halo1\weapons\plasma pistol\plasma pistol_h1_weapon_hud",
            ],
        })
    }

    #[deny(clippy::wildcard_enum_match_arm)]
    fn answer(&self, capability: Capability) -> Reply {
        match capability {
            Capability::UnitMovement => Reply::own(
                "h1-sim's biped step runs no live biped: Halo 2's update after a named gap (docs/games/h1/physics.md, \"What's left\")",
            )
            .owed(),
            Capability::UnitAnimation => Reply::host("antr converted to jmad (h1-assets models/jmad.rs); Halo 2 plays it"),
            Capability::UnitDualWield => Reply::derive(
                "converted graphs have no dual classes; under a dual-wield weapon set the build retargets the Weapons axis player's by node role (workspace sandbox_source dual_wield)",
            ),
            Capability::UnitHealth => {
                Reply::own("the body does not heal; health packs refill it (its health model: game_core::health holds the regeneration back)")
            }
            Capability::UnitHitAftermath => Reply::off("nothing after Halo 2's damage"),
            Capability::Gravity => Reply::own("h1-sim Halo1Gravity scales the world's gravity"),
            Capability::Floating => Reply::own("h1-sim Halo1Floats"),
            Capability::Grenades => Reply::host("slots and counts in Halo 2's globals fields"),
            Capability::GrenadeLaunch => Reply::own("h1-sim Halo1Launch: placement and velocity at release"),
            Capability::Equipment => Reply::off("no deployable equipment; health packs are pickups"),
            Capability::WeaponFire => Reply::host(
                "triggers and barrels in Halo 2's fields (h1-objects arsenal.rs); a release cancels a repeat (weapon_steps)",
            ),
            Capability::WeaponDualWield => Reply::off(
                "the set has no dual weapons: arsenal.rs keeps the low 16 flag bits, so bits 22 and 23 never set",
            ),
            Capability::Projectiles => Reply::host("Halo 2's projectile update on converted fields"),
            Capability::VehicleDrive => Reply::own(
                "h1-sim steps the h1mv record; drive_facets reads it into Halo 2's form and makes it from Halo 2's form",
            ),
            Capability::VehicleBehaviour => Reply::off("no rules beyond the drive"),
            Capability::VehicleContacts => {
                Reply::own("h1-sim Halo1Vehicles refuses structure and vehicle pairs (contact_filter.rs)")
            }
            Capability::VehicleDetach => Reply::off("no detachable turrets"),
            Capability::Machines => Reply::host("Halo 2's device update on converted fields"),
            Capability::Hud => Reply::own("converted HUD, swapped in at game start (game_core::hud_swap)"),
            Capability::HudDualWield => Reply::own("draws both reticles (h1-objects h1hud/weapon.rs)"),
            Capability::HudHealth => Reply::own("its health meter beside the shield meter (h1-convert health_hud)"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_keep_the_rules() {
        assert_eq!(GAME.problems(), []);
    }
}
