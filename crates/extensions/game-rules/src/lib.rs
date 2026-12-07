//! The rules half of our additions to the game: the rules script runtime, the Firefight host,
//! the actors' net replication and the objective HUD. It sits above `game-core` and below
//! `game`, which re-exports it behind its `rules` feature, and below `game-forge`.
//!
//! The core's modules answer to `crate::x` here through a private glob, so a rules module
//! names them as it did inside `game`.
#![recursion_limit = "256"]

// The tag definitions for this crate's tests (`tags::defs::install`).
#[cfg(test)]
tag_defs_data::install_for_tests!();

use game_core::*;

pub mod actor_net;
pub mod firefight;
pub mod objective_hud;
// Rules scripts on the authoritative machine (docs/formats/rules/rules-engine.md).
#[cfg(feature = "rules")]
pub mod rules;
#[path = "actor_net/link.rs"]
pub mod actor_net_link;

/// Fills the core's Firefight and rules hooks (`game_core::mode_hooks`) with this crate's
/// functions, so the core names none of them. `game::registration::register_mode_hooks`
/// calls it at start, before any mode runs.
pub fn register_mode_hooks() {
    use crate::mode_hooks as mh;
    // Firefight (`crate::firefight::feature::install_with`).
    mh::set_firefight(mh::Firefight {
        set_options: |source| match crate::firefight::feature::AgentSource::installed().0 {
            Some(shared) => {
                shared.lock().set_options(source);
                true
            }
            None => false,
        },
        players: |m| {
            crate::firefight::runtime::read_players(m)
                .unwrap_or_default()
                .into_iter()
                .map(|(p, _)| (p.slot, p.team))
                .collect()
        },
        end_game: firefight_end_game,
    });
    // The rules runtime's census (`crate::rules::census`).
    #[cfg(feature = "rules")]
    mh::set_rules(mh::Rules {
        census_things: crate::rules::census::things,
        installed: crate::rules::feature::installed,
        blocked: crate::rules::feature::blocked,
        local_blob: crate::rules::feature::local_blob,
        enabled: crate::rules::feature::enabled,
        bounces: crate::rules::feature::bounces,
        map_tags: crate::rules::world::map_tags::activate,
        player_score: |m, slot| crate::rules::guest::player_score(m, slot).ok(),
        team_score: |m, team| crate::rules::guest::team_score(m, team).ok(),
    });
}

/// The future of Firefight's game end, as core asks for it
/// (`crate::mode_hooks::Firefight::end_game`).
fn firefight_end_game(cx: &guest_layout::entry::Cx) -> crate::mode_hooks::EndGame<'_> {
    Box::pin(crate::firefight::guest::end_game(cx))
}

/// Hands [`register_mode_hooks`] to `game-core` (`game_core::LEAF_INSTALL`) when this
/// crate's test binary starts, before any test, as `game`'s test binary hands it the whole
/// registration. A start-up entry, as the `ctor` crate makes, without the dependency.
#[cfg(test)]
#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
static INSTALL_HOOKS_FOR_TESTS: extern "C" fn() = {
    extern "C" fn install() {
        let _ = game_core::LEAF_INSTALL.set(register_mode_hooks);
    }
    install
};
