//! Initial orders and the combat gates after Bowl 1's first save.
use super::super::scripts::{
    Program,
    ark::{BOWL_THREADS, landing},
};
use super::*;

/// One source squad with a second, high-difficulty fireteam.
pub const BOWL_SNIPERS: &str = "cov_b1_ini_jackals_2";
const ORDER: [&str; 7] = [
    "cov_b1_ini",
    "cov_b1_ini_grunts_0",
    "cov_b1_ini_brutes_0",
    "cov_b1_ini_jackals_0",
    "cov_b1_ini_jackals_1",
    BOWL_SNIPERS,
    "cov_b1_watchtower",
];
fn bad() -> Error {
    invalid("unexpected Ark Bowl 1 initial placements")
}

// Accept only the known patrol records. Point 20 on the captain's route
// calls cs_b1_chieftain_point. A route with a different command needs its own handling.
pub(super) fn patrol(row: &Struct) -> Result<bool> {
    if row.int("point_set_index") != Some(5) || row.int("activity") != Some(0) {
        return Ok(false);
    }
    let points = fields(row)
        .block("points")?
        .iter()
        .map(|p| {
            Ok((
                number(p, "point_index")?,
                number(p, "command_script_index")?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(matches!(
        points.as_slice(),
        [(1, -1), (2, -1), (3, -1), (4, -1), (0, -1)]
            | [(21, -1), (22, -1), (20, 588), (23, -1)]
            | [(24, -1), (9, -1), (10, -1), (11, -1)]
            | [(17, -1), (24, -1), (15, -1), (12, -1), (10, -1)]
    ))
}

/// Bind calls to source rows. Keep the command references for loss reporting.
/// The landing reader verifies the two control waits and the exact save site.
pub fn read_ark_bowl<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    o: &Opening,
    p: &Program,
) -> Result<Allies> {
    landing(map, m, p)?;
    let body = &p.scripts[p.script(BOWL_THREADS[0], "dormant")?].root.args;
    let run = body.get(12..25).ok_or_else(bad)?;
    if !run
        .iter()
        .skip(1)
        .step_by(2)
        .all(|e| builtin(e, "sleep", "void", 1) && e.args[0].short() == Some(1))
        || !body
            .get(25)
            .is_some_and(|e| e.builtin("data_mine_set_mission_segment"))
    {
        return Err(bad());
    }
    let calls = checked_placements(run, &ORDER.map(|name| (name, Condition::Always)))?;
    let actors = read_calls(map, m, o, calls)?;
    let objectives = fields(&m.scenario.root).block("ai_objectives")?;
    if map.string_id(fields(objectives.get(1).ok_or_else(bad)?).u32("name")?) != Some("obj_b1_cov")
    {
        return Err(bad());
    }
    for (id, name, parent) in [
        (2, "gr_npc", -1),
        (3, "gr_covenants", 2),
        (12, "gr_cov_b1", 3),
        (13, "gr_cov_b1_snipers", 12),
        (15, "gr_cov_b1_watchtower", 12),
    ] {
        if !actors
            .groups
            .iter()
            .any(|g| g.index == id && g.name == name && g.parent == parent && g.objective == -1)
        {
            return Err(bad());
        }
    }
    let cmd = |name: &str| {
        p.script(name, "command_script")
            .and_then(|i| i16::try_from(i).map_err(|_| bad()))
    };
    let wait = cmd("cs_b1_wait_and_wake")?;
    let reinf = cmd("cs_b1_reinf")?;
    let turret = [cmd("cs_b1_get_in_turret_0")?, cmd("cs_b1_get_in_turret_1")?];
    if cmd("cs_b1_chieftain_point")? != 588 {
        return Err(bad());
    }
    // Counts are per fireteam. The Grunt pool has more starts than its quota.
    let teams: &[&[(i16, usize, u16, i16)]] = &[
        &[(4, 4, 0, wait), (1, 1, 0, -1)],
        &[(3, 5, 0, -1)],
        &[(2, 2, 0, wait)],
        &[(2, 2, 0, -1)],
        &[(2, 2, 0, reinf)],
        &[(1, 1, 0, reinf), (1, 1, 12, reinf)],
        &[(2, 2, 0, -1)],
    ];
    for ((s, name), spec) in actors.squads.iter().zip(ORDER).zip(teams) {
        let tower = name == "cov_b1_watchtower";
        let parent = if tower {
            15
        } else if name == BOWL_SNIPERS {
            13
        } else {
            12
        };
        if s.name != name
            || s.parent != parent
            || s.flags != 0
            || s.team != 0
            || s.trigger != -1
            || s.zone != -1
            || s.objective != 1
            || s.task != -1
            || s.fireteams.len() != spec.len()
        {
            return Err(bad());
        }
        for (t, &expected) in s.fireteams.iter().zip(*spec) {
            if (t.count, t.starts.len(), t.place_on, t.script) != expected
                || t.major_upgrade != 0
                || t.loadout.character.is_none()
                || t.loadout.primary.is_none()
            {
                return Err(bad());
            }
            for x in &t.starts {
                let command = if tower { turret[x.index] } else { -1 };
                if x.bsp != 0
                    || x.place_on != 0
                    || x.flags != 0
                    || x.seat != 0
                    || x.script != command
                    || x.loadout.character.is_some()
                    || x.loadout.primary.is_some()
                {
                    return Err(bad());
                }
            }
        }
    }
    verify_combat(p, body, &actors.squads)?;
    Ok(actors)
}

// The combat thread has a front-task arm and a separate rear-control
// arm. The latter expressly excludes the pre-rear reinforcement placement.
fn verify_combat(p: &Program, body: &[Expr], squads: &[Squad]) -> Result<()> {
    let bad = || invalid("unexpected Ark Bowl 1 combat or living-count waits");
    let [
        migrate,
        tower0,
        tower1,
        pause,
        combat,
        allies,
        pelican,
        turrets,
        start,
        front,
        wave,
        one,
        none,
        finish,
    ] = &body[26..]
    else {
        return Err(bad());
    };
    let global = |e: &Expr, name: &str| matches!(e.kind, Kind::Global(i) if p.globals.get(i).is_some_and(|g| g.name == name));
    let short = |e: &Expr, op: &str, name: &str, v| {
        e.builtin(op)
            && matches!(e.args.as_slice(),[var,num] if global(var,name)&&num.short()==Some(v))
    };
    let set = |e: &Expr, name: &str| {
        let [var, v] = e.args.as_slice() else {
            return false;
        };
        let Kind::Global(i) = var.kind else {
            return false;
        };
        e.builtin("set")
            && global(var, name)
            && p.globals[i].root.kind == Kind::Literal(0x00ff_ffff)
            && v.kind == Kind::Literal(0x01ff_ffff)
    };
    let operand = |e: &Expr, op: &str, name: &str, word| {
        builtin(e, op, "short", 1) && e.args[0].named(name) && e.args[0].kind == Kind::Literal(word)
    };
    let count = |e: &Expr, op: &str, name: &str, word, limit| {
        e.builtin("<=")
            && matches!(e.args.as_slice(),[query,rhs] if operand(query,op,name,word)&&rhs.short()==Some(limit))
    };
    let query = |s: &Squad| 0x2000_0000 | s.index as u32;
    let active = combat.arg(0)?;
    if !migrate.builtin("ai_migrate")
        || !tower0.wakes(p.script("b1_stay_in_turret_0", "dormant")?)
        || !tower1.wakes(p.script("b1_stay_in_turret_1", "dormant")?)
        || !builtin(pause, "sleep", "void", 1)
        || pause.arg(0)?.short() != Some(30)
        || !builtin(combat, "sleep_until", "void", 3)
        || combat.arg(1)?.short() != Some(15)
        || combat.arg(2)?.kind != Kind::Literal(3600)
        || !active.builtin("or")
        || active.args.len() != 9
    {
        return Err(bad());
    }
    for (test, i) in active.args.iter().zip([0, 3, 4, 5, 2, 1, 6]) {
        let s = &squads[i];
        let [status, level] = test.args.as_slice() else {
            return Err(bad());
        };
        if !test.builtin(">=")
            || !operand(status, "ai_combat_status", &s.name, query(s))
            || !level.named("ai_combat_status_active")
            || !matches!(level.kind, Kind::External(_))
        {
            return Err(bad());
        }
    }
    let progress = super::super::scripts::ark::PROGRESS;
    let either = front.arg(0)?;
    if !count(
        active.arg(7)?,
        "ai_living_count",
        ORDER[0],
        query(&squads[0]),
        0,
    ) || !short(active.arg(8)?, ">", progress, 30)
        || !allies.builtin("ai_disregard")
        || !pelican.builtin("ai_disregard")
        || !turrets.builtin("ai_enter_squad_vehicles")
        || !set(start, "b_b1_combat_started")
        || !builtin(front, "sleep_until", "void", 2)
        || front.arg(1)?.short() != Some(10)
        || !either.builtin("or")
        || either.args.len() != 2
        || !count(
            either.arg(0)?,
            "ai_task_count",
            "obj_b1_cov/front",
            0xa005_0001,
            0,
        )
        || !short(either.arg(1)?, ">=", progress, 40)
        || !wave.builtin("if")
        || wave.args.len() != 2
        || !short(wave.arg(0)?, "<", progress, 40)
        || !builtin(wave.arg(1)?, "ai_place", "void", 1)
        || !wave.arg(1)?.arg(0)?.named("cov_b1_wave_1")
        || wave.arg(1)?.arg(0)?.kind != Kind::Literal(0x2000_0064)
        || !builtin(one, "sleep_until", "void", 1)
        || !count(one.arg(0)?, "ai_living_count", "gr_cov_b1", 0x4000_000c, 1)
        || !builtin(none, "sleep_until", "void", 3)
        || !count(none.arg(0)?, "ai_living_count", "gr_cov_b1", 0x4000_000c, 0)
        || none.arg(1)?.short() != Some(30)
        || none.arg(2)?.kind != Kind::Literal(1800)
        || !set(finish, "b_b1_finished")
    {
        return Err(bad());
    }
    Ok(())
}
