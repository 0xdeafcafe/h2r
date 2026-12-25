//! Halo 3's manifest: its answer to every engine capability, as today's
//! code behaves ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//! An `owed` reply is the design; its note says what runs instead.

use game_registry::{Capability, Game, Health, Hud, Reply, SensorCentre, Store};

pub mod level_water;

/// Halo 3, model word `halo3`.
pub struct Halo3;

/// The one instance [`register`] hands the registry.
pub static GAME: Halo3 = Halo3;

/// Adds Halo 3 to the process's game registry.
pub fn register() {
    game_registry::register(&GAME);
}

impl Game for Halo3 {
    fn key(&self) -> &'static str {
        "halo3"
    }

    fn name(&self) -> &'static str {
        "Halo 3"
    }

    fn label(&self) -> &'static str {
        "Halo 3"
    }

    fn level_word(&self) -> &'static str {
        "h3"
    }

    fn words(&self) -> &'static [&'static str] {
        &["halo 3"]
    }

    /// `<store>/halo3/`, its tags under `halo3\`, its maps `halo3_<stem>`.
    fn store(&self) -> Option<Store> {
        Some(Store { dir: "halo3", key_prefix: "halo3\\", map_prefix: "halo3_", format: "halo3" })
    }

    /// None while its own model is owed (`unit.health`): `halo3.sandbox.yaml`
    /// names `health: halo2`, and a level built under `health: halo3` runs
    /// the host's model with a warning naming the word (`game_core::health`).
    fn health(&self) -> Option<Health> {
        None
    }

    /// The sensor at Halo 3's `sensor_origin` in Halo 2's frame, the `halo3`
    /// HUD layout's (`h3_convert::hud::sensor_centre`).
    fn hud(&self) -> Option<Hud> {
        Some(Hud {
            sensor: SensorCentre::Layout,
            energy_huds: &[r"halo3\ui\chud\sword_h3_hud", r"halo3\ui\chud\plasma_rifle_h3_hud", r"halo3\ui\chud\plasma_pistol_h3_hud"],
        })
    }

    #[deny(clippy::wildcard_enum_match_arm)]
    fn answer(&self, capability: Capability) -> Reply {
        match capability {
            Capability::UnitMovement => Reply::own("h3-sim Halo3Movement"),
            Capability::UnitAnimation => {
                Reply::host("graphs flattened to jmad, losses listed (h3-convert animation.rs); Halo 2 plays them")
            }
            Capability::UnitDualWield => {
                Reply::host("dual modes carried, never played (docs/games/h3/animation.md, \"Not verified\")").owed()
            }
            Capability::UnitHealth => {
                Reply::own("its own model is not ported: the sandbox runs health: halo2 (halo3.sandbox.yaml)").owed()
            }
            Capability::UnitHitAftermath => Reply::own("h3-sim Halo3Hit: the movement stun"),
            Capability::Gravity => Reply::host("the world's gravity; no scale registered"),
            Capability::Floating => Reply::own("h3-sim Halo3Floats"),
            Capability::Grenades => Reply::own("h3-sim Halo3Grenade"),
            Capability::GrenadeLaunch => Reply::host("Halo 2's release"),
            Capability::Equipment => Reply::own("h3-sim Halo3Equipment (docs/games/h3/equipment.md)"),
            Capability::WeaponFire => Reply::own("h3-sim Halo3Weapon"),
            Capability::WeaponDualWield => Reply::host("flag bits 22 to 27 kept (h3-convert arsenal.rs); Halo 2 runs them"),
            Capability::Projectiles => Reply::own("h3-sim Halo3Projectile"),
            Capability::VehicleDrive => Reply::host(
                "converted into Halo 2's drive types (h3-convert vehicles.rs); plane, mantis and guardian types refused",
            ),
            Capability::VehicleBehaviour => Reply::own("h3-sim Halo3Vehicle, after Halo 2's drive"),
            Capability::VehicleContacts => Reply::host("Havok's"),
            Capability::VehicleDetach => Reply::own("h3-sim Halo3Detach"),
            Capability::Machines => Reply::own("h3-sim machine rules"),
            Capability::Hud => Reply::own("planned from its chdt into nhdt (h3-convert hud.rs)"),
            Capability::HudDualWield => Reply::own(
                "its wield gates kept and a single crosshair split at the aim (h3-convert hud.rs wield, plan_weapon)",
            ),
            Capability::HudHealth => {
                Reply::derive("the build's health meter fit under its shield border (workspace::sandbox_health)")
            }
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
