//! The per-function differential cases of sim-ai (docs/engine/sim-ai/ai-port-plan.md,
//! "Rules for every lane" 8 and 9), one file per module. Each file has
//! `cases() -> Vec<Case>`; a case names a function by its guest address.
//!
//! The coordinator's harness runs every case against the lifted function on
//! the IR interpreter. The tests here need no game data: they hold the tables
//! together (every case names a ported function, every port has a case, every
//! entry is a port).

use sim_ai::case::Case;

mod action;
mod actor_helpers;
mod actor_tail;
mod actors;
mod behaviour;
mod clumps;
mod clumps_membership;
mod command_scripts;
mod dialogue;
mod firing_positions;
mod firing_positions_eval;
mod firing_sets;
mod flocks;
mod friendly;
mod lifecycle;
mod oracle;
mod notices;
mod obj_origin;
mod orders;
mod props;
mod pair_timers;
mod path;
mod perception;
mod script_commands;
mod seed;
mod spawn;
mod squads;
mod store;
mod swarms;
mod top_tail;
mod top;
mod targeting;
mod targeting_selection;
mod targeting_refresh;
mod targeting_scoring;
mod update;

/// Every module's cases, by module name (the names `sim_ai::all_ports` uses).
pub fn all_cases() -> Vec<(&'static str, Vec<Case>)> {
    vec![
        ("store", store::cases()),
        ("update", update::cases()),
        ("notices", notices::cases()),
        ("top_tail", top_tail::cases()),
        ("actor_tail", actor_tail::cases()),
        ("lifecycle", lifecycle::cases()),
        ("pair_timers", pair_timers::cases()),
        ("spawn", spawn::cases()),
        ("actors", actors::cases()),
        ("actor_helpers", actor_helpers::cases()),
        ("swarms", swarms::cases()),
        ("flocks", flocks::cases()),
        ("friendly", friendly::cases()),
        ("top", top::cases()),
        ("perception", perception::cases()),
        ("targeting", targeting::cases()),
        ("targeting::selection", targeting_selection::cases()),
        ("targeting::refresh", targeting_refresh::cases()),
        ("targeting::scoring", targeting_scoring::cases()),
        ("targeting::upkeep", targeting_scoring::upkeep_cases()),
        ("clumps", clumps::cases()),
        ("clumps::queries", clumps::queries::cases()),
        ("clumps::membership", clumps_membership::cases()),
        ("clumps::upkeep", clumps::upkeep::cases()),
        ("firing_positions", firing_positions::cases()),
        ("firing_positions::eval", firing_positions_eval::cases()),
        ("firing_positions::sets", firing_sets::cases()),
        ("props::second", props::second::cases()),
        ("props::third", props::third::cases()),
        ("path::refs", path::refs::cases()),
        ("path::build", path::build::cases()),
        ("path::build2", path::build2::cases()),
        ("path::search", path::search::cases()),
        ("action::movement", action::movement::cases()),
        ("action::aim", action::aim::cases()),
        ("action::fire", action::fire::cases()),
        ("dialogue", dialogue::cases()),
        ("squads", squads::cases()),
        ("orders", orders::cases()),
        ("command_scripts", command_scripts::cases()),
        ("script_commands", script_commands::cases()),
        ("behaviour::table", behaviour::table::cases()),
        ("behaviour::joint", behaviour::joint::cases()),
        ("props::first", props::first::cases()),
        ("behaviour::action", behaviour::action::cases()),
    ]
}

#[test]
fn every_case_names_a_ported_function() {
    let ports = sim_ai::all_ports();
    for (module, cases) in all_cases() {
        let rows = ports.iter().find(|(m, _)| *m == module).map(|(_, p)| *p).unwrap_or(&[]);
        for c in &cases {
            assert!(
                rows.iter().any(|(a, _)| *a == c.addr),
                "{module}: case {:?} names {:#x}, which is not in its PORTS",
                c.name,
                c.addr
            );
        }
    }
}

#[test]
fn every_port_has_a_case() {
    let cases = all_cases();
    let mut missing = Vec::new();
    for (module, rows) in sim_ai::all_ports() {
        let have = cases.iter().find(|(m, _)| *m == module).map(|(_, c)| c.as_slice()).unwrap_or(&[]);
        for (addr, path) in rows {
            if !have.iter().any(|c| c.addr == *addr) {
                missing.push(format!("{module}: {addr:#x} {path}"));
            }
        }
    }
    assert!(missing.is_empty(), "ports without a case:\n{}", missing.join("\n"));
}

#[test]
fn every_entry_is_a_port() {
    let ports = sim_ai::all_ports();
    for (module, entries) in sim_ai::all_entries() {
        let rows = ports.iter().find(|(m, _)| *m == module).map(|(_, p)| *p).unwrap_or(&[]);
        for e in entries {
            assert!(
                rows.iter().any(|(a, _)| *a == e.addr),
                "{module}: entry {:#x} has no PORTS row",
                e.addr
            );
        }
    }
}

#[test]
fn no_address_is_ported_twice() {
    let mut seen = std::collections::BTreeMap::new();
    for (module, rows) in sim_ai::all_ports() {
        for (addr, _) in rows {
            if let Some(first) = seen.insert(*addr, module) {
                panic!("{addr:#x} is ported in {first} and in {module}");
            }
        }
    }
}
