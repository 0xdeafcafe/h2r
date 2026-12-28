//! What each skull is, for whoever lists them: the game's Skulls screen and
//! Studio's (docs/extensions/game/skulls.md). `game_core::skulls` has them
//! as its own `ABOUT`.

use crate::skull_set::{KEYS, RETAIL};

/// What a skull is, for the menu: its name, what it does, where it is
/// found and whether only a Legendary game places it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct About {
    /// The game's own name (shared.map's English strings
    /// `unlocked_extra_1` to `unlocked_extra_14`, the names the pickup's HUD
    /// message shows); index 14 has none there, and Bandana is the
    /// community's name for it.
    pub name: &'static str,
    /// What it does, in our own words.
    pub effect: &'static str,
    /// The campaign level whose script stocks it.
    pub level: &'static str,
    /// Only a Legendary game places it: the level script that creates the
    /// skull (or the one that wakes that script) tests
    /// `(difficulty_legendary)` first. Ours are on any difficulty.
    pub legendary: bool,
    /// Anything else the script asks, for the description.
    pub note: Option<&'static str>,
    /// Gold (harder) or silver (for fun).
    pub tier: SkullTier,
}

/// A skull's kind, as MCC sorts its skulls (docs/extensions/game/skulls.md "Gold and
/// silver"): gold ones make the game harder (MCC scores them above 1.00x),
/// silver ones are for fun (1.00x or below).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SkullTier {
    Gold,
    Silver,
}

impl SkullTier {
    pub fn name(self) -> &'static str {
        match self {
            SkullTier::Gold => "Gold",
            SkullTier::Silver => "Silver",
        }
    }
}

const fn about(
    name: &'static str,
    effect: &'static str,
    level: &'static str,
    legendary: bool,
    tier: SkullTier,
) -> About {
    About {
        name,
        effect,
        level,
        legendary,
        note: None,
        tier,
    }
}

/// Every skull, in the order of [`KEYS`]. Levels and the Legendary test are
/// read from each level's scripts (`h2 hs <map>`, docs/extensions/game/skulls.md "Where each
/// skull is"): every retail skull but Blind is placed on Legendary only.
/// Ours (from [`RETAIL`]) are placed by us on any difficulty; their levels
/// are `game_core::skulls_custom::SPOTS`'.
pub static ABOUT: [About; KEYS.len()] = [
    about(
        "Envy",
        "Your flashlight is swapped for active camouflage.",
        "Delta Halo",
        true,
        SkullTier::Silver,
    ),
    about(
        "Grunt Birthday Party",
        "A headshot on a Grunt bursts into confetti and cheering.",
        "The Arbiter",
        true,
        SkullTier::Silver,
    ),
    about(
        "Assassins",
        "Every enemy wears active camouflage.",
        "Regret",
        true,
        SkullTier::Gold,
    ),
    about(
        "Thunderstorm",
        "Enemies are promoted to their higher ranks.",
        "Cairo Station",
        true,
        SkullTier::Gold,
    ),
    about(
        "Famine",
        "Weapons dropped by enemies hold far less ammo.",
        "The Oracle",
        true,
        SkullTier::Gold,
    ),
    About {
        note: Some("solo; one try in seven"),
        ..about(
            "I Would Have Been Your Daddy",
            "Rare lines play far more often.",
            "Outskirts",
            true,
            SkullTier::Silver,
        )
    },
    about(
        "Blind",
        "Your HUD and first-person weapon are hidden.",
        "Outskirts",
        false,
        SkullTier::Gold,
    ),
    about(
        "Ghost",
        "Enemies no longer flinch when you hit them.",
        "Uprising",
        true,
        SkullTier::Silver,
    ),
    about(
        "Black Eye",
        "Your shields recharge only when you land a melee hit.",
        "The Great Journey",
        true,
        SkullTier::Gold,
    ),
    about(
        "Catch",
        "Enemies throw grenades much more often.",
        "Metropolis",
        true,
        SkullTier::Gold,
    ),
    about(
        "Sputnik",
        "Explosions and melee hits send bodies and objects flying.",
        "Quarantine Zone",
        true,
        SkullTier::Silver,
    ),
    about(
        "Iron",
        "A death sends you back to the last checkpoint.",
        "High Charity",
        true,
        SkullTier::Gold,
    ),
    about(
        "Mythic",
        "Enemies have twice the health.",
        "Sacred Icon",
        true,
        SkullTier::Gold,
    ),
    about(
        "Angry",
        "Enemies fire their weapons faster.",
        "Gravemind",
        true,
        SkullTier::Gold,
    ),
    About {
        note: Some("it appears once you keep Johnson waiting at the lift"),
        ..about(
            "Bandana",
            "Unlimited ammo and grenades.",
            "The Armory",
            true,
            SkullTier::Silver,
        )
    },
    // Ours (game_core::skulls_custom).
    about(
        "Acrophobia",
        "You can fly: in the air, look up to climb and level out to hover; crouch to drop.",
        "Uprising",
        false,
        SkullTier::Silver,
    ),
    about(
        "Low Gravity",
        "Gravity is halved for everything.",
        "Delta Halo",
        false,
        SkullTier::Silver,
    ),
    about(
        "Fall Damage",
        "A hard landing hurts: past a jump's speed, a fall drains your shields, then your health.",
        "Metropolis",
        false,
        SkullTier::Gold,
    ),
    about(
        "Unlimited Ammo",
        "Your spare ammo never runs out, but you still reload; energy weapons never drain.",
        "Outskirts",
        false,
        SkullTier::Silver,
    ),
    about(
        "Unlimited Grenades",
        "Your grenades are topped up as you throw them.",
        "Sacred Icon",
        false,
        SkullTier::Silver,
    ),
    about(
        "Invincible",
        "You take no damage.",
        "The Great Journey",
        false,
        SkullTier::Silver,
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Where each skull is and whether it needs Legendary, as the level
    /// scripts say (docs/extensions/game/skulls.md "Where each skull is").
    #[test]
    fn the_catalogue_follows_the_level_scripts() {
        let names: Vec<_> = ABOUT.iter().map(|a| a.name).collect();
        assert_eq!(
            names,
            [
                "Envy",
                "Grunt Birthday Party",
                "Assassins",
                "Thunderstorm",
                "Famine",
                "I Would Have Been Your Daddy",
                "Blind",
                "Ghost",
                "Black Eye",
                "Catch",
                "Sputnik",
                "Iron",
                "Mythic",
                "Angry",
                "Bandana",
                // Ours.
                "Acrophobia",
                "Low Gravity",
                "Fall Damage",
                "Unlimited Ammo",
                "Unlimited Grenades",
                "Invincible",
            ]
        );
        let anywhere: Vec<_> = ABOUT
            .iter()
            .filter(|a| !a.legendary)
            .map(|a| a.name)
            .collect();
        assert_eq!(
            anywhere[0], "Blind",
            "only Outskirts' Blind skull has no Legendary test"
        );
        assert_eq!(
            anywhere.len(),
            1 + KEYS.len() - RETAIL,
            "ours are found on any difficulty"
        );
        assert_eq!(ABOUT[7].level, "Uprising", "08a_deltacliffs stocks 7");
        assert_eq!(
            ABOUT[11].level, "High Charity",
            "07b_forerunnership stocks 11"
        );
        assert_eq!(ABOUT[3].level, "Cairo Station");
        assert_eq!(ABOUT[14].level, "The Armory");
        assert!(
            ABOUT
                .iter()
                .all(|a| !a.effect.is_empty() && a.effect.ends_with('.'))
        );
    }

    /// Gold and silver as MCC scores them (docs/extensions/game/skulls.md "Gold and
    /// silver"): gold above 1.00x.
    #[test]
    fn gold_skulls_make_it_harder() {
        let gold: Vec<&str> = ABOUT
            .iter()
            .filter(|a| a.tier == SkullTier::Gold)
            .map(|a| a.name)
            .collect();
        assert_eq!(
            gold,
            [
                "Assassins",
                "Thunderstorm",
                "Famine",
                "Blind",
                "Black Eye",
                "Catch",
                "Iron",
                "Mythic",
                "Angry",
                "Fall Damage"
            ]
        );
    }
}
