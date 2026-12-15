//! Halo: Campaign Evolved's manifest: its answer to every engine capability,
//! as today's code behaves ([game-capabilities.md](../../../../docs/dev/game-capabilities.md)).
//!
//! The game's objects are Halo CE's tags under CE's paths, and none is
//! converted in its own right. The import places the Halo 1 object a
//! placement's path resolves to, a named Halo 1 stand-in, or nothing
//! ([import.md](../../../../docs/games/campaign-evolved/import.md)), and the level's
//! player is Halo 2's. So every capability an object crosses is borrowed from
//! the game whose object runs, every answer but the world's own is owed, and
//! the note says what runs instead.

use game_registry::{Capability, Game, Health, Hud, Reply, Store};

/// Halo: Campaign Evolved, key `campaign-evolved`: the store's folder and
/// prefix. `evolved` alone would read as Combat Evolved.
pub struct CampaignEvolved;

/// The one instance [`register`] hands the registry.
pub static GAME: CampaignEvolved = CampaignEvolved;

/// What stands in for every object capability: the import's placements.
const PLACED: &str = "no object of this game's own is converted: a placement takes the Halo 1 object its path resolves to, a named stand-in, or nothing (docs/games/campaign-evolved/import.md)";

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
            Capability::UnitMovement => Reply::borrow(PLACED).owed(),
            Capability::UnitAnimation => Reply::borrow(PLACED).owed(),
            Capability::UnitDualWield => {
                Reply::borrow("the level runs under the halo2 sandbox; a placed object answers by its own game").owed()
            }
            Capability::UnitHealth => {
                Reply::borrow("the sandbox's health model on the placed object; none of its bipeds is converted").owed()
            }
            Capability::UnitHitAftermath => Reply::borrow(PLACED).owed(),
            Capability::Gravity => Reply::host("the world's gravity; no scale registered"),
            Capability::Floating => Reply::host("none of its floaters is converted; Halo 2's"),
            Capability::Grenades => Reply::borrow(PLACED).owed(),
            Capability::GrenadeLaunch => Reply::host("Halo 2's release"),
            Capability::Equipment => {
                Reply::borrow("its equipment placements resolve to Halo 1's (docs/games/campaign-evolved/import.md)").owed()
            }
            Capability::WeaponFire => Reply::borrow(
                "its weapon placements resolve to Halo 1's weapons or a named stand-in; its own weapon tags are not converted (docs/games/campaign-evolved/import.md)",
            )
            .owed(),
            Capability::WeaponDualWield => {
                Reply::borrow("as the placed weapon's game answers; none of its own dual weapons is converted").owed()
            }
            Capability::Projectiles => Reply::borrow(PLACED).owed(),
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
                Reply::host("Halo 2's campaign HUD; its chud tags are not converted (docs/games/campaign-evolved/import.md)").owed()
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
    }
}
