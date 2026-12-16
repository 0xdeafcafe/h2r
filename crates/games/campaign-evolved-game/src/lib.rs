//! Halo: Campaign Evolved's manifest: its answer to every engine capability,
//! as today's code behaves ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//!
//! The player-weapons import fills compatible source weapon and player
//! numbers, geometry, textures and Blam graphs into canonical host forms.
//! Independent FP weapon mechanics, Unreal effects, damage and HUD retain
//! explicit host/owed routes. It registers no new simulation step.
//! E10's world import still places Halo 1 donors under their own identities
//! ([import.md](../../../../docs/games/campaign-evolved/import.md)).

use game_registry::{Capability, Game, Health, Hud, Reply, Store};

/// Halo: Campaign Evolved, key `campaign-evolved`: the store's folder and
/// prefix. `evolved` alone would read as Combat Evolved.
pub struct CampaignEvolved;

/// The one instance [`register`] hands the registry.
pub static GAME: CampaignEvolved = CampaignEvolved;

/// What stands in for every object capability: the import's placements.
const PLACED: &str = "E10 placements take Halo 1 objects or named stand-ins; source player/weapons retain declared host damage, effects and physical routes (docs/games/campaign-evolved/import.md)";

/// Adds Halo: Campaign Evolved to the process's game registry.
pub fn register() {
    game_registry::register(&GAME);
}

impl Game for CampaignEvolved {
    fn key(&self) -> &'static str {
        "campaign-evolved"
    }

    fn name(&self) -> &'static str {
        "Halo: Campaign Evolved"
    }

    fn label(&self) -> &'static str {
        "Campaign Evolved"
    }

    /// Its key: its levels run under another sandbox, whose game keys their
    /// light and sky.
    fn level_word(&self) -> &'static str {
        "campaign-evolved"
    }

    /// `<store>/campaign-evolved/`, its tags stored as Halo 2's
    /// (`campaign_evolved_import`).
    fn store(&self) -> Option<Store> {
        Some(Store { dir: "campaign-evolved", key_prefix: "campaign-evolved\\", map_prefix: "campaign-evolved_", format: "halo2" })
    }

    /// None: its levels run under another sandbox's.
    fn health(&self) -> Option<Health> {
        None
    }

    /// None: its `chud` tags are not converted.
    fn hud(&self) -> Option<Hud> {
        None
    }

    #[deny(clippy::wildcard_enum_match_arm)]
    fn answer(&self, capability: Capability) -> Reply {
        match capability {
            Capability::UnitMovement => Reply::host("source player jump, landing and slope numbers in canonical bipd; host motor and inline capsule; source sprint and movement curves unconverted").owed(),
            Capability::UnitAnimation => Reply::host("source rigs, markers, hands and Blam graphs use canonical host animation; frozen FP weapon attachment aligns declared marker forwards with quaternion-projected up as a host approximation; independent UE weapon mechanics, IK and overlay routing remain owed").owed(),
            Capability::UnitDualWield => {
                Reply::host("source player graphs provide single-weapon modes; dual-wield mixes require a compatible named-mode retarget, otherwise the sandbox build refuses; the source Weapons set disables dual wield").owed()
            }
            Capability::UnitHealth => {
                Reply::host("source player models retain whitelisted host vitality scalars and use the sandbox's health model; source section-based vitality and indexed hit responses are not converted").owed()
            }
            Capability::UnitHitAftermath => Reply::borrow(PLACED).owed(),
            Capability::Gravity => Reply::host("the world's gravity; no scale registered"),
            Capability::Floating => Reply::host("none of its floaters is converted; Halo 2's"),
            Capability::Grenades => Reply::borrow(PLACED).owed(),
            Capability::GrenadeLaunch => Reply::host("Halo 2's release"),
            Capability::Equipment => {
                Reply::borrow("E10 places Halo 1 equipment; the weapon/player set aliases existing Halo 2 pickups without duplicating payloads; source equipment is not converted (docs/games/campaign-evolved/import.md)").owed()
            }
            Capability::WeaponFire => Reply::host(
                "source assault rifle, magnum, shotgun and sniper fill canonical magazines, triggers and barrels; host firing, damage and effects; source Blam arms animation with independent UE weapon mechanics held in rest pose; source curves and other weapons owed (docs/games/campaign-evolved/import.md)",
            )
            .owed(),
            Capability::WeaponDualWield => {
                Reply::off("the source weapon/player set is single-wield; the sandbox resolver clears dual-wield flags, including borrowed pickups")
            }
            Capability::Projectiles => Reply::host("source weapon projectiles fill canonical velocity, gravity, range and timer fields; source-only flight rules owed, damage and effects borrowed from host donors").owed(),
            Capability::VehicleDrive => {
                Reply::borrow("its vehicle placements resolve to Halo 1's vehicles, driven by their own step (docs/games/campaign-evolved/import.md)").owed()
            }
            Capability::VehicleBehaviour => {
                Reply::borrow("the placed vehicle's behaviour after its own drive; none of its own is converted").owed()
            }
            Capability::VehicleContacts => Reply::host("Havok's"),
            Capability::VehicleDetach => {
                Reply::borrow("the placed vehicle's; none of its own turrets is converted").owed()
            }
            Capability::Machines => {
                Reply::borrow("its machines and controls are placed as named stand-ins; none of its own device rules is converted (docs/games/campaign-evolved/import.md)").owed()
            }
            Capability::Hud => {
                Reply::host("Halo 2's player and weapon HUDs, with scope/label refits; source chud layout is decoded but its Unreal artwork is not converted (docs/games/campaign-evolved/import.md)").owed()
            }
            Capability::HudDualWield => Reply::host("Halo 2's dual panels").owed(),
            Capability::HudHealth => Reply::host("Halo 2's; the level runs without a health model").owed(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_keep_the_rules() {
        assert_eq!(GAME.problems(), []);
        assert_eq!(GAME.answer(Capability::WeaponDualWield).answer, game_registry::Answer::Off);
        assert_eq!(GAME.answer(Capability::UnitDualWield).state, game_registry::State::Owed);
    }
}
