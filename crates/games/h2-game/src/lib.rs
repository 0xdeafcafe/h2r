//! Halo 2's manifest: its answer to every engine capability
//! ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//!
//! Halo 2 is the host, but it registers like any other game: its content
//! crosses its own bridge, and nothing routes around the registry for it.
//! Most of its answers are `own`: the recompiled update and the native
//! ports of it.

use game_registry::{Capability, Game, Health, Hud, Reply, SensorCentre, Store};

/// Halo 2, model word `halo2`.
pub struct Halo2;

/// The one instance [`register`] hands the registry.
pub static GAME: Halo2 = Halo2;

/// Adds Halo 2 to the process's game registry.
pub fn register() {
    game_registry::register(&GAME);
}

impl Game for Halo2 {
    fn key(&self) -> &'static str {
        "halo2"
    }

    fn name(&self) -> &'static str {
        "Halo 2"
    }

    fn label(&self) -> &'static str {
        "Halo 2"
    }

    fn level_word(&self) -> &'static str {
        "h2"
    }

    fn words(&self) -> &'static [&'static str] {
        &["halo 2"]
    }

    /// None: its maps are the disc's.
    fn store(&self) -> Option<Store> {
        None
    }

    fn health(&self) -> Option<Health> {
        Some(Health { body_heals: true })
    }

    fn hud(&self) -> Option<Hud> {
        Some(Hud { sensor: SensorCentre::Host, energy_huds: &[r"ui\hud\plasma_sword", r"ui\hud\pr_hud", r"ui\hud\pp_test"] })
    }

    fn hosts(&self) -> bool {
        true
    }

    #[deny(clippy::wildcard_enum_match_arm)]
    fn answer(&self, capability: Capability) -> Reply {
        match capability {
            Capability::UnitMovement => Reply::own("Halo 2's biped update"),
            Capability::UnitAnimation => Reply::own("jmad, played by sim-anim"),
            Capability::UnitDualWield => Reply::own("its dual modes"),
            Capability::UnitHealth => Reply::own("the body heals after the shield"),
            Capability::UnitHitAftermath => Reply::off("nothing after its damage"),
            Capability::Gravity => Reply::own("the world's gravity"),
            Capability::Floating => Reply::own("sim-objects Halo2Floats (phmo_floats.rs)"),
            Capability::Grenades => Reply::own("its globals' grenade slots"),
            Capability::GrenadeLaunch => Reply::own("its release (sim_grenade::release)"),
            Capability::Equipment => Reply::off("no deployable equipment"),
            Capability::WeaponFire => Reply::own("its weapon update"),
            Capability::WeaponDualWield => Reply::own("flag bits 22 and 23"),
            Capability::Projectiles => Reply::own("its projectile update"),
            Capability::VehicleDrive => Reply::own(
                "its vehicle update, the halo2 vehicle step (sim-objects vehicle::Halo2Step); its form is the hub every game's drive reader and maker meet (tags::facets)",
            ),
            Capability::VehicleBehaviour => Reply::own("its vehicle update"),
            Capability::VehicleContacts => Reply::own("Havok's"),
            Capability::VehicleDetach => Reply::off("no detachable turrets"),
            Capability::Machines => Reply::own("its device update"),
            Capability::Hud => Reply::own("its nhdt HUD"),
            Capability::HudDualWield => Reply::own("both panels and reticles"),
            Capability::HudHealth => Reply::derive(
                "under a model whose body does not heal, the build fits a health meter to the shield plate (workspace::sandbox_health)",
            ),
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
