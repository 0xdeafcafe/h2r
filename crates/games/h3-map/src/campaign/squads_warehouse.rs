//! The first Warehouse room. The next reinforcements wait for a source
//! objective task population, which is distinct from a live squad count.
use super::*;
use crate::campaign::transition::Warehouse;
use Condition::{Always, HeroicOrHigher};

/// The first placement thread through its first task-dependent wait.
#[derive(Debug)]
pub struct WarehouseRoom {
    /// Resolved Room A squads and their source group hierarchy.
    pub actors: Allies,
    /// Pauses between the initial placements, in ticks and source order.
    pub pauses: [i16; 3],
}

const NAMES: [&str; 9] = [
    "sq_wh_init_mar01",
    "sq_wh_init_mar02",
    "sq_wh_init_flood01",
    "sq_wh_init_mar_doomed",
    "sq_wh_init_inf02",
    "sq_wh_init_inf01",
    "sq_wh_init_inf03",
    "sq_wh_init_flood02",
    "sq_wh_init_flood03",
];

fn pause(e: &Expr) -> Result<i16> {
    if builtin(e, "sleep", "void", 1)
        && let Some(ticks) = e.args[0].short()
        && ticks > 0
    {
        return Ok(ticks);
    }
    Err(invalid("invalid Warehouse placement pause"))
}

fn dialogue(e: &Expr) -> bool {
    builtin(e, "if", "void", 2)
        && e.args[0].named("dialogue")
        && builtin(&e.args[1], "print", "void", 1)
}

fn line(e: &Expr, name: &str) -> bool {
    builtin(e, "ai_play_line_on_object", "void", 2)
        && e.args[0].named(name)
        && e.args[1].named("050ma_090")
}

/// Resolve the Room A wake against the continuous Warehouse encounter.
/// Keep the squad operands and times in their authored order.
pub fn read_warehouse_room<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
    plan: &Warehouse,
) -> Result<WarehouseRoom> {
    let room = "sc_wh_ai_placement_room_a";
    let script = program.script(room, "dormant")?;
    let encounter = dormant(program, "enc_warehouse")?;
    let bad = || invalid("unexpected Warehouse Room A placement sequence");
    if map.header().name != "050_floodvoi"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || program.script("enc_warehouse", "dormant")? != plan.encounter
        || mission.zone_members(plan.switch.to)? != plan.switch.members
        || encounter
            .iter()
            .take_while(|e| !e.builtin("sleep_until"))
            .filter(|e| e.wakes(script))
            .count()
            != 1
        || encounter.iter().filter(|e| e.wakes(script)).count() != 1
    {
        return Err(bad());
    }
    let body = dormant(program, room)?;
    let [
        _,
        _,
        first,
        _,
        debug1,
        line1,
        second,
        _,
        _,
        high,
        third,
        _,
        _,
        debug2,
        line2,
        line3,
        stop,
        ..,
    ] = body
    else {
        return Err(bad());
    };
    if !dialogue(debug1)
        || !dialogue(debug2)
        || !line(line1, NAMES[2])
        || !line(line2, NAMES[7])
        || !line(line3, NAMES[8])
        || !builtin(high, "if", "void", 2)
        || !builtin(&high.args[1], "begin", "void", 2)
        || !builtin(stop, "sleep_until", "void", 2)
        || !builtin(&stop.args[0], "<=", "boolean", 2)
        || !builtin(&stop.args[0].args[0], "ai_task_count", "short", 1)
        || !stop.args[0].args[0].args[0].named("obj_wh_flood/room_a_gate")
        || stop.args[0].args[1].short() != Some(8)
        || stop.args[1].short() != Some(5)
    {
        return Err(bad());
    }
    let difficulty = &high.args[0];
    if !builtin(difficulty, ">=", "boolean", 2)
        || !builtin(
            &difficulty.args[0],
            "game_difficulty_get",
            "game_difficulty",
            0,
        )
        || difficulty.args[1].ty != "game_difficulty"
        || !difficulty.args[1].named("heroic")
        || difficulty.args[1].kind != Kind::Literal(0x0002_ffff)
    {
        return Err(bad());
    }
    let pauses = [pause(first)?, pause(second)?, pause(third)?];
    let mut calls = Vec::new();
    for (i, stmt) in body[..2]
        .iter()
        .chain(&body[3..4])
        .chain(&body[7..9])
        .chain(&high.args[1].args)
        .chain(&body[11..13])
        .enumerate()
    {
        let [mut call]: [(usize, Condition, TagId); 1] =
            checked_placements(std::slice::from_ref(stmt), &[(NAMES[i], Always)])?
                .try_into()
                .map_err(|_| bad())?;
        if matches!(i, 5 | 6) {
            call.1 = HeroicOrHigher;
        }
        calls.push(call);
    }
    let actors = read_zone_calls(map, mission, &plan.switch.members, calls, true)?;
    for (i, s) in actors.squads.iter().enumerate() {
        let marine = matches!(i, 0 | 1 | 3);
        let swarm_count = if matches!(i, 4..=6) { 3 } else { 0 };
        let bsp = if i == 5 { -1 } else { 1 };
        let command = match i {
            3 => Some("cs_wh_marine_infect"),
            4 => Some("cs_wh_infection_swarm02"),
            5 => Some("cs_wh_infection_swarm"),
            6 => Some("cs_wh_infection_swarm03"),
            _ => None,
        };
        if s.name != NAMES[i]
            || s.trigger != -1
            || s.task != -1
            || (s.team, s.objective) != if marine { (0, 3) } else { (4, 2) }
        {
            return Err(invalid(format!(
                "invalid Warehouse binding for {}",
                NAMES[i]
            )));
        }
        for ft in &s.fireteams {
            let actual = program
                .scripts
                .get(ft.script as usize)
                .map(|s| s.name.as_str());
            if actual != command
                || ft
                    .starts
                    .iter()
                    .any(|p| p.script != -1 || p.bsp != bsp || p.swarm_count != swarm_count)
            {
                return Err(invalid(format!("invalid Warehouse starts in {}", s.name)));
            }
        }
    }
    Ok(WarehouseRoom { actors, pauses })
}
