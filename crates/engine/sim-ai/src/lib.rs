//! The AI of the native simulation (docs/engine/sim-ai/ai-port-plan.md): store kind
//! 8 ([`Ai`]), the ports of the AI's 1,485 functions in six lanes, and the
//! tables that name them.
//!
//! Every ported function is `pub fn name(cx: &mut AiCx, <register arguments>,
//! <stack arguments>) -> R`, opens its doc comment with the guest address and
//! has a row in its module's `PORTS`. A call that leaves the lane's list is
//! `x::<group>::f<addr>(cx, ..)`; a case a port cannot do is `gap!`.
//!
//! Float rules are `sim-core`'s: `clippy.toml` bans `mul_add`.
#![deny(clippy::disallowed_methods)]

pub mod dialogue_queue;
pub mod perception_knowledge;
pub mod immediate_pathfinding;
pub mod individual_control_reset;
pub mod object_actor;
pub mod prop_search_reset;
pub mod behavior_vehicle_flip_control;
pub mod case;
pub mod cx;
pub mod entry;
pub mod fx;
pub mod guest;
pub mod l2;
pub mod limits;
pub mod nav;
pub mod records;
pub(crate) mod seats;
pub mod slots;
pub mod stats;
pub mod store;
pub mod tags;
pub mod tags_l2;
pub mod x;

// Lane 1.
pub mod actor_helpers;
pub mod actors;
pub mod flocks;
pub mod foreign;
pub mod friendly;
pub mod top;
pub mod fp;
pub mod lifecycle;
pub mod notices;
pub mod pair_timers;
pub mod spawn;
pub mod swarms;
pub mod top_tail;
pub mod actor_tail;
#[cfg(test)]
mod tail_tests;
#[cfg(test)]
mod player_slots_tests;
#[cfg(test)]
mod swarm_spawner_tests;
#[cfg(test)]
mod ports_tests;
pub mod update;

// Lane 2.
pub mod clumps;
pub mod firing_positions;
pub mod perception;
pub mod targeting;

// Lane 3, 4 and 6.
pub mod action;
pub mod behaviour;
pub mod path;
pub mod props;


// Lane 4 and 5.
pub mod command_scripts;
pub mod dialogue;
pub mod order_areas;
pub mod orders;
pub mod script_commands;
pub mod squads;

pub use cx::{AiCx, Game, Objects, Players};
pub use entry::{Args, Entry, Port, Reg, Ret, RetKind, Sig};
pub use nav::Nav;
pub use limits::Limits;
pub use store::Ai;
pub use tags::AiTags;

/// Every module's `PORTS`, by module name.
pub fn all_ports() -> Vec<(&'static str, &'static [Port])> {
    vec![
        ("store", store::PORTS),
        ("update", update::PORTS),
        ("notices", notices::PORTS),
        ("top_tail", top_tail::PORTS),
        ("actor_tail", actor_tail::PORTS),
        ("lifecycle", lifecycle::PORTS),
        ("actors", actors::PORTS),
        ("actor_helpers", actor_helpers::PORTS),
        ("pair_timers", pair_timers::PORTS),
        ("spawn", spawn::PORTS),
        ("swarms", swarms::PORTS),
        ("flocks", flocks::PORTS),
        ("friendly", friendly::PORTS),
        ("top", top::PORTS),
        ("perception", perception::PORTS),
        ("targeting", targeting::PORTS),
        ("targeting::selection", targeting::selection::PORTS),
        ("targeting::refresh", targeting::refresh::PORTS),
        ("targeting::scoring", targeting::scoring::PORTS),
        ("targeting::upkeep", targeting::upkeep::PORTS),
        ("clumps", clumps::PORTS),
        ("clumps::queries", clumps::queries::PORTS),
        ("clumps::membership", clumps::membership::PORTS),
        ("clumps::upkeep", clumps::upkeep::PORTS),
        ("firing_positions", firing_positions::PORTS),
        ("firing_positions::eval", firing_positions::eval::PORTS),
        ("firing_positions::sets", firing_positions::sets::PORTS),
        ("props::second", props::second::PORTS),
        ("props::third", props::third::PORTS),
        ("path::refs", path::refs::PORTS),
        ("path::build", path::build::PORTS),
        ("path::build2", path::build2::PORTS),
        ("path::search", path::search::PORTS),
        ("action::movement", action::movement::PORTS),
        ("action::aim", action::aim::PORTS),
        ("action::fire", action::fire::PORTS),
        ("dialogue", dialogue::PORTS),
        ("squads", squads::PORTS),
        ("orders", orders::PORTS),
        ("command_scripts", command_scripts::PORTS),
        ("script_commands", script_commands::PORTS),
        ("behaviour::table", behaviour::table::PORTS),
        ("behaviour::joint", behaviour::joint::PORTS),
        ("props::first", props::first::PORTS),
        ("behaviour::action", behaviour::action::PORTS),
    ]
}

/// Every module's `ENTRIES`, by module name.
pub fn all_entries() -> Vec<(&'static str, &'static [Entry])> {
    vec![
        ("store", store::ENTRIES),
        ("update", update::ENTRIES),
        ("notices", notices::ENTRIES),
        ("top_tail", top_tail::ENTRIES),
        ("actor_tail", actor_tail::ENTRIES),
        ("lifecycle", lifecycle::ENTRIES),
        ("actors", actors::ENTRIES),
        ("actor_helpers", actor_helpers::ENTRIES),
        ("spawn", spawn::ENTRIES),
        ("swarms", swarms::ENTRIES),
        ("flocks", flocks::ENTRIES),
        ("friendly", friendly::ENTRIES),
        ("top", top::ENTRIES),
        ("perception", perception::ENTRIES),
        ("targeting", targeting::ENTRIES),
        ("targeting::selection", targeting::selection::ENTRIES),
        ("targeting::refresh", targeting::refresh::ENTRIES),
        ("targeting::scoring", targeting::scoring::ENTRIES),
        ("targeting::upkeep", targeting::upkeep::ENTRIES),
        ("clumps", clumps::ENTRIES),
        ("clumps::queries", clumps::queries::ENTRIES),
        ("clumps::membership", clumps::membership::ENTRIES),
        ("clumps::upkeep", clumps::upkeep::ENTRIES),
        ("firing_positions", firing_positions::ENTRIES),
        ("firing_positions::eval", firing_positions::eval::ENTRIES),
        ("firing_positions::sets", firing_positions::sets::ENTRIES),
        ("props::second", props::second::ENTRIES),
        ("props::third", props::third::ENTRIES),
        ("path::refs", path::refs::ENTRIES),
        ("path::build", path::build::ENTRIES),
        ("path::build2", path::build2::ENTRIES),
        ("path::search", path::search::ENTRIES),
        ("action::movement", action::movement::ENTRIES),
        ("action::aim", action::aim::ENTRIES),
        ("action::fire", action::fire::ENTRIES),
        ("dialogue", dialogue::ENTRIES),
        ("squads", squads::ENTRIES),
        ("orders", orders::ENTRIES),
        ("command_scripts", command_scripts::ENTRIES),
        ("script_commands", script_commands::ENTRIES),
        ("behaviour::table", behaviour::table::ENTRIES),
        ("behaviour::joint", behaviour::joint::ENTRIES),
        ("props::first", props::first::ENTRIES),
        ("behaviour::action", behaviour::action::ENTRIES),
    ]
}
