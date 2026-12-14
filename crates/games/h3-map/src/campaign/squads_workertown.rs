//! Floodgate's opening actor branch and the first distance scene.
//! The distance reinforcement uses a verified pair of isolated tasks.
use super::*;
use crate::FourCc;
use crate::campaign::scripts::Program;
#[path = "squads_distance.rs"]
pub(super) mod distance;
pub use distance::Distance;
#[path = "squads_waves.rs"]
mod waves;
pub use waves::{Wave, WorkertownWaves};
#[path = "squads_warehouse.rs"]
mod warehouse;
#[path = "squads_floodgate.rs"]
mod floodgate;
pub use floodgate::{
    CombatWaves, FloodWave, PureStep, PureWaves, WorkertownExit, read_floodgate_combat,
    read_floodgate_wave, read_lakebed_pure, read_workertown_exit,
};
pub use warehouse::{WarehouseRoom, read_warehouse_room};

/// The actor placements reachable from the direct Workertown insertion.
#[derive(Debug)]
pub struct Workertown {
    /// The same verified source script table for the encounter linker.
    pub program: Program,
    /// Arbiter, Marines and Flood, in initial placement order.
    pub actors: Allies,
    /// Authored pause between the two distance-scene squads in ticks.
    pub delay: i16,
    /// One-shot counted repeat of the existing distance Flood squad.
    pub distance: Distance,
    /// Authored statements after the solo branch, in script order.
    pub waves: Vec<Wave>,
}

fn dormant<'a>(program: &'a Program, name: &str) -> Result<&'a [Expr]> {
    let mut scripts = program.scripts.iter().filter(|s| s.name == name);
    if let (Some(s), None) = (scripts.next(), scripts.next())
        && s.schedule == Some("dormant")
        && s.parameters.is_empty()
        && builtin(&s.root, "begin", "void", s.root.args.len())
    {
        return Ok(&s.root.args);
    }
    Err(invalid(format!("expected a dormant {name}")))
}

fn placements_before_tasks(program: &Program) -> Result<(Vec<(usize, Condition, TagId)>, i16)> {
    let placement = dormant(program, "sc_wt_ai_placement")?;
    let distance = dormant(program, "sc_wt_distance")?;
    let [_, gate, ..] = placement else {
        return Err(invalid("truncated Workertown placement branch"));
    };
    let [first, pause, second, ..] = distance else {
        return Err(invalid("truncated Workertown distance branch"));
    };
    if !builtin(gate, "sleep_until", "void", 2)
        || !builtin(first, "ai_place", "void", 1)
        || !builtin(pause, "sleep", "void", 1)
        || !builtin(second, "ai_place", "void", 1)
    {
        return Err(invalid("unexpected Workertown placement sequence"));
    }
    let delay = match pause.args[0].kind {
        Kind::Literal(value) if pause.args[0].ty == "short" && (value >> 16) as i16 > 0 => {
            (value >> 16) as i16
        }
        _ => return Err(invalid("expected a positive Workertown distance delay")),
    };
    let mut calls = checked_placements(&placement[..1], &[("sq_wt_arbiter", Condition::Solo)])?;
    calls.extend(checked_placements(
        &distance[..3],
        &[
            ("sq_wt_distance_mar", Condition::Always),
            ("sq_wt_distance_flood", Condition::Always),
        ],
    )?);
    Ok((calls, delay))
}

/// Bind the direct placement operands to this map's own squad rows and
/// verify the command references. Command indices are source-only.
pub fn read_workertown<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
) -> Result<Workertown> {
    read_workertown_waves(map, mission, opening, WorkertownWaves::Base)
}

/// Resolve the selected branch and its dependencies without spawning actors.
pub fn read_workertown_waves<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    selection: WorkertownWaves,
) -> Result<Workertown> {
    if map.header().name != "050_floodvoi"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || fields(&mission.scenario.root).int("map_id")? != 3050
        || mission
            .zones
            .get(opening.zone_index)
            .is_none_or(|zone| zone.name != "set_workertown")
        || mission.zone_members(opening.zone_index)? != opening.members
    {
        return Err(invalid("expected Floodgate's Workertown insertion"));
    }
    let program = Program::read(&mission.scenario.root)?;
    let (mut calls, delay) = placements_before_tasks(&program)?;
    let waves = waves::continuation(&program, selection, &mut calls)?;
    let rows = fields(&mission.scenario.root).block("squads")?;
    let mut operands = std::collections::BTreeMap::new();
    for e in dormant(&program, "sc_wt_ai_placement")?
        .iter()
        .flat_map(Expr::walk)
    {
        if builtin(e, "ai_place", "void", 1) {
            operands.insert(e.id, e.args[0].name.as_deref());
        }
    }
    for &(index, _, expr) in &calls[3..] {
        let row = rows.get(index).and_then(|r| r.text("name"));
        if row.is_none() || operands.get(&expr).copied().flatten() != row.as_deref() {
            return Err(invalid(format!(
                "Workertown squad operand {index} does not match its row"
            )));
        }
    }
    let actors = read_calls(map, mission, opening, calls)?;
    for (s, (name, team, count)) in actors.squads.iter().zip([
        ("sq_wt_arbiter", 0, 1),
        ("sq_wt_distance_mar", 0, 2),
        ("sq_wt_distance_flood", 4, 6),
    ]) {
        let [ft] = s.fireteams.as_slice() else {
            return Err(invalid(format!("expected one fireteam in {name}")));
        };
        if s.name != name
            || s.team != team
            || s.trigger != -1
            || s.task != -1
            || ft.count != count
            || ft.starts.len() != count as usize
        {
            return Err(invalid(format!("unexpected Workertown squad {name}")));
        }
        for start in &ft.starts {
            let expected = match (name, start.index) {
                ("sq_wt_distance_mar", _) => Some("cs_wt_distance_mar"),
                ("sq_wt_distance_flood", 0) => Some("cs_wt_distance_01"),
                _ => None,
            };
            let command = program
                .scripts
                .get(start.script as usize)
                .map(|s| s.name.as_str());
            if command != expected {
                return Err(invalid(format!("unexpected {name} placement command")));
            }
        }
    }
    for s in &actors.squads[3..] {
        let infection = s.name.starts_with("sq_wt_init_inf");
        let flood = infection || s.name.contains("flood");
        if s.team != if flood { 4 } else { 0 } || s.trigger != -1 || s.task != -1 {
            return Err(invalid(format!(
                "unexpected team or trigger for {}",
                s.name
            )));
        }
        for ft in &s.fireteams {
            if ft
                .starts
                .iter()
                .any(|start| (start.swarm_count > 0) != infection)
            {
                return Err(invalid(format!("unexpected swarm count in {}", s.name)));
            }
        }
    }
    let distance = distance::read(map, &mission.scenario.root, &program)?;
    Ok(Workertown {
        distance,
        waves,
        program,
        actors,
        delay,
    })
}
