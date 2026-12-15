//! The direct placements before each encounter's first task-population
//! predicate. The predicates cannot be inferred from live squad counts.
use super::*;
use crate::campaign::transition::Warehouse;
#[path = "squads_pure.rs"]
mod pure;
#[path = "squads_workertown_exit.rs"]
mod exit;
pub use exit::{WorkertownExit, read_workertown_exit};
#[path = "squads_combat.rs"]
mod combat;
pub use combat::{CombatWaves, read_floodgate_combat};
pub use pure::{PureStep, PureWaves, read_lakebed_pure};

/// One of Floodgate's direct Flood placements, in route order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FloodWave {
    /// Warehouse Room B (`sc_wh_ai_placement_room_b`).
    RoomB,
    /// Transition A, placed inline in the Warehouse thread.
    Transition,
    /// Lakebed B (`ai_lb_combat_spawn`).
    LakeB,
    /// The Factory (`sc_fb_spawn`).
    Factory,
    /// Lakebed A (`sc_la_flood_spawn`).
    LakeA,
}
use FloodWave::*;

impl FloodWave {
    /// Every wave, in route order.
    pub const ALL: [Self; 5] = [RoomB, Transition, LakeB, Factory, LakeA];

    /// First installed section containing this wave's starting locations.
    pub fn section(self, plan: &Warehouse) -> usize {
        self.destination(plan).to
    }

    fn destination(self, plan: &Warehouse) -> &crate::campaign::transition::Switch {
        match self {
            RoomB => &plan.switch,
            Transition => &plan.retirement,
            LakeB => &plan.lakebed.switch,
            Factory => &plan.factory.switch,
            LakeA => &plan.lake_a.switch,
        }
    }

    /// Transition A runs inline in the Warehouse thread.
    pub fn script(self) -> Option<&'static str> {
        match self {
            RoomB => Some("sc_wh_ai_placement_room_b"),
            Transition => None,
            LakeB => Some("ai_lb_combat_spawn"),
            Factory => Some("sc_fb_spawn"),
            LakeA => Some("sc_la_flood_spawn"),
        }
    }

    /// Squad order and indices preceded by a one-tick sleep.
    pub fn sequence(self) -> (&'static [&'static str], &'static [usize]) {
        match self {
            RoomB => (
                &["sq_wh_sec_car02", "sq_wh_sec_doomed", "sq_wh_sec_mar_flame"],
                &[1],
            ),
            Transition => (&["sq_ta_flood01", "sq_ta_flood02"], &[]),
            LakeB => (
                &[
                    "sq_lb_init_flood01",
                    "sq_lb_init_flood02",
                    "sq_lb_init_flood03",
                    "sq_lb_init_inf01",
                ],
                &[2],
            ),
            Factory => (
                &[
                    "sq_fb_flood01",
                    "sq_fb_flood02",
                    "sq_fb_flood02b",
                    "sq_fb_flood03",
                    "sq_fb_flood03b",
                ],
                &[2, 4],
            ),
            LakeA => (
                &[
                    "sq_la_pure01_01",
                    "sq_la_init_pure01",
                    "sq_la_init_pure02",
                    "sq_la_init_pure03",
                    "sq_la_init_pure04",
                    "sq_la_combat_01",
                    "sq_la_combat_02",
                    "sq_la_combat_03",
                ],
                &[1, 3, 5, 7],
            ),
        }
    }
}

fn control(e: &Expr, name: &str, slot: usize, value: i16, set: bool) -> bool {
    e.builtin(if set { "set" } else { ">=" })
        && e.args.len() == 2
        && e.args[0].named(name)
        && e.args[0].kind == Kind::Global(slot)
        && e.args[0].ty == "short"
        && e.args[1].short() == Some(value)
}

fn task(e: &Expr, name: &str, id: u32, limit: i16) -> bool {
    builtin(e, "<=", "boolean", 2)
        && builtin(&e.args[0], "ai_task_count", "short", 1)
        && e.args[0].args[0].named(name)
        && e.args[0].args[0].kind == Kind::Literal(id)
        && e.args[1].short() == Some(limit)
}

fn prefix<'a>(program: &'a Program, plan: &Warehouse, wave: FloodWave) -> Result<&'a [Expr]> {
    let bad = || {
        invalid(format!(
            "unexpected Floodgate {wave:?} dispatch or placement gate"
        ))
    };
    let (name, index) = match wave {
        RoomB | Transition => ("enc_warehouse", plan.encounter),
        LakeB => ("enc_lakebed_b", plan.lakebed.encounter),
        Factory | LakeA => ("enc_factory_arm_b", plan.factory.encounter),
    };
    let parent = dormant(program, name)?;
    if program.script(name, "dormant")? != index {
        return Err(bad());
    }
    let Some(script) = wave.script() else {
        let i = parent
            .iter()
            .position(|e| control(e, "g_ta_obj_control", plan.transition_global, 1, true))
            .ok_or_else(bad)?;
        let [segment, objective, _, _, wake, wait, ..] = &parent[i + 1..] else {
            return Err(bad());
        };
        if !segment.builtin("data_mine_set_mission_segment")
            || !objective.builtin("ai_set_objective")
            || !objective.arg(0)?.named("gr_allies")
            || !objective.arg(1)?.named("obj_ta_allies")
            || !wake.wakes(program.script("cs_ta_abort", "dormant")?)
            || !wait.builtin("sleep_until")
            || wait.id != plan.transition.get(1).ok_or_else(bad)?.gate.expression
        {
            return Err(bad());
        }
        return Ok(&parent[i + 3..i + 5]);
    };
    let target = program.script(script, "dormant")?;
    let at = parent
        .iter()
        .position(|e| e.wakes(target))
        .ok_or_else(bad)?;
    if parent
        .iter()
        .flat_map(Expr::walk)
        .filter(|e| e.wakes(target))
        .count()
        != 1
    {
        return Err(bad());
    }
    if wave == LakeA {
        // This wake belongs to Factory objective seven, before its save.
        if at == 0
            || !control(
                &parent[at - 1],
                "g_fb_obj_control",
                plan.factory.control_global,
                7,
                true,
            )
            || !parent
                .get(at + 1)
                .is_some_and(|e| builtin(e, "game_save", "void", 0))
        {
            return Err(bad());
        }
    } else if parent[..at]
        .iter()
        .any(|e| e.builtin("sleep_until") || e.builtin("sleep") || e.builtin("game_save"))
    {
        return Err(bad());
    }
    if wave == RoomB
        && (at == 0
            || !parent[at - 1].wakes(program.script("sc_wh_ai_placement_room_a", "dormant")?))
    {
        return Err(bad());
    }
    let mut body = dormant(program, script)?;
    if wave == RoomB {
        let [gate, rest @ ..] = body else {
            return Err(bad());
        };
        if !builtin(gate, "sleep_until", "void", 2)
            || !control(
                &gate.args[0],
                "g_wh_obj_control",
                plan.control_global,
                6,
                false,
            )
            || gate.args[1].short() != Some(1)
        {
            return Err(bad());
        }
        body = rest;
    }
    let (names, sleeps) = wave.sequence();
    let n = names.len() + sleeps.len();
    let stop = body.get(n).ok_or_else(bad)?;
    let test = stop.arg(0)?;
    let valid = match wave {
        RoomB => {
            builtin(stop, "if", "void", 2) && task(test, "obj_wh_flood/main_gate", 0xa015_0002, 12)
        }
        LakeB => {
            builtin(stop, "sleep_until", "void", 1)
                && builtin(test, "and", "boolean", 2)
                && control(
                    &test.args[0],
                    "g_lb_obj_control",
                    plan.lakebed.control_global,
                    7,
                    false,
                )
                && task(&test.args[1], "obj_lb_flood/gate_combat", 0xa000_0006, 4)
        }
        Factory => {
            builtin(stop, "sleep_until", "void", 2)
                && stop.args[1].short() == Some(1)
                && builtin(test, "and", "boolean", 2)
                && control(
                    &test.args[0],
                    "g_fb_obj_control",
                    plan.factory.control_global,
                    4,
                    false,
                )
                && task(&test.args[1], "obj_fb_flood/main_gate", 0xa000_0008, 4)
        }
        LakeA => {
            builtin(stop, "sleep_until", "void", 2)
                && stop.args[1].short() == Some(1)
                && control(
                    test,
                    "g_la_obj_control",
                    plan.lake_a.control_global,
                    2,
                    false,
                )
                && body.get(n + 1).is_some_and(|e| {
                    builtin(e, "if", "void", 2)
                        && task(&e.args[0], "obj_la_flood/pure_gate", 0xa000_000a, 6)
                })
        }
        Transition => unreachable!(),
    };
    if !valid {
        return Err(bad());
    }
    Ok(&body[..n])
}

/// Only install complete placement prefixes reached from the verified route.
pub fn read_floodgate_wave<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
    plan: &Warehouse,
    wave: FloodWave,
) -> Result<Allies> {
    let zone = wave.destination(plan);
    if map.header().name != "050_floodvoi"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission.zone_members(zone.to)? != zone.members
    {
        return Err(invalid("wrong Floodgate placement destination"));
    }
    let body = prefix(program, plan, wave)?;
    let (names, sleeps) = wave.sequence();
    let mut steps = body.iter();
    for i in 0..names.len() {
        if sleeps.contains(&i)
            && !steps
                .next()
                .is_some_and(|e| builtin(e, "sleep", "void", 1) && e.args[0].short() == Some(1))
        {
            return Err(invalid("shifted Floodgate placement delay"));
        }
        if !steps
            .next()
            .is_some_and(|e| builtin(e, "ai_place", "void", 1))
        {
            return Err(invalid("unexpected statement in Floodgate wave"));
        }
    }
    let expected: Vec<_> = names.iter().map(|&n| (n, Condition::Always)).collect();
    let calls = checked_placements(body, &expected)?;
    let actors = read_zone_calls(map, mission, &zone.members, calls, wave == LakeA)?;
    for (i, s) in actors.squads.iter().enumerate() {
        let (team, objective, bsp, command) = match (wave, i) {
            (RoomB, 0) => (4, 2, 1, Some("cs_wh_carrier")),
            (RoomB, 1) => (4, 2, 1, None),
            (RoomB, _) => (0, 3, 1, Some("cs_wh_flame_thrower")),
            (Transition, _) => (4, 4, 2, None),
            (LakeB, _) => (0, 6, 3, None),
            (Factory, _) => (4, 8, 4, None),
            (LakeA, 0) => (4, 10, -1, None),
            (LakeA, 1..=3) => (0, 10, 5, None),
            (LakeA, 4) => (0, 10, 5, Some("cs_la_pure_jump_a")),
            (LakeA, 5 | 6) => (0, 10, 5, Some("cs_la_roof_jump")),
            (LakeA, _) => (0, 10, 5, Some("cs_la_combat_floodship")),
        };
        let swarm = if wave == LakeB && i == 3 { 3 } else { 0 };
        if s.name != names[i]
            || (s.team, s.objective, s.task, s.trigger) != (team, objective, -1, -1)
            || s.fireteams.iter().any(|ft| {
                program
                    .scripts
                    .get(ft.script as usize)
                    .map(|s| s.name.as_str())
                    != command
                    || ft
                        .starts
                        .iter()
                        .any(|p| p.script != -1 || p.bsp != bsp || p.swarm_count != swarm)
            })
        {
            return Err(invalid(format!(
                "invalid Floodgate binding for {}",
                names[i]
            )));
        }
    }
    Ok(actors)
}
