//! Grunt Camp's initial squads and two independent spawn threads.
use super::*;
use crate::FourCc;
use crate::campaign::scripts::Program;

/// Grunt Camp's squads in the order the scripts place them: initial, reinforcement, then the Jackal spawns.
pub const GRUNT_CAMP: [&str; 13] = [
    "sq_gc_cov_01",
    "sq_gc_grunt_01",
    "sq_gc_grunt_02",
    "sq_gc_grunt_03",
    "sq_gc_cov_03",
    "sq_gc_jackal_01",
    "sq_gc_cov_rein_01",
    "sq_gc_grunt_rein_01",
    "sq_gc_jackal_rein_01",
    "sq_gc_jackal_02",
    "sq_gc_jackal_03",
    "sq_gc_jackal_04",
    "sq_gc_jackal_05",
];

fn bad() -> Error {
    invalid("unsupported Grunt Camp placement or population gate")
}

pub(super) fn global(e: &Expr, slot: usize, label: &str) -> bool {
    e.kind == Kind::Global(slot) && e.named(label)
}

pub(super) fn difficulty(e: &Expr, op: &str, level: u32, label: &str) -> bool {
    e.builtin(op)
        && e.args.len() == 2
        && builtin(&e.args[0], "game_difficulty_get", "game_difficulty", 0)
        && e.args[1].named(label)
        && e.args[1].kind == Kind::Literal((level << 16) | 0xffff)
}

fn count(e: &Expr, name: &str, group: u32, threshold: i16) -> bool {
    builtin(e, "<=", "boolean", 2)
        && builtin(&e.args[0], "ai_living_count", "short", 1)
        && e.args[0].args[0].named(name)
        && e.args[0].args[0].kind == Kind::Literal(0x4000_0000 | group)
        && e.args[1].short() == Some(threshold)
}

fn reinforcement<'a>(p: &'a Program, index: usize) -> Result<[&'a Expr; 3]> {
    let [wait, _, infantry, jackals] = p.scripts[index].root.args.as_slice() else {
        return Err(bad());
    };
    let gate = wait.arg(0)?;
    let progress = |e: &Expr, n| {
        builtin(e, ">=", "boolean", 2)
            && global(&e.args[0], 113, "g_gc_obj_control")
            && e.args[1].short() == Some(n)
    };
    let low = gate.arg(1)?;
    if !builtin(wait, "sleep_until", "void", 1)
        || !builtin(gate, "or", "boolean", 2)
        || !progress(&gate.args[0], 4)
        || !builtin(low, "and", "boolean", 2)
        || !count(&low.args[0], "gr_gc_covenant", 17, 10)
        || !progress(&low.args[1], 1)
        || !builtin(infantry, "if", "void", 3)
        || !count(&infantry.args[0], "gr_gc_cov_infantry", 18, 10)
        || !builtin(jackals, "if", "void", 3)
        || !count(&jackals.args[0], "gr_gc_jackals", 19, 3)
        || !builtin(&infantry.args[1], "begin", "void", 3)
        || !builtin(&jackals.args[1], "begin", "void", 2)
        || p.scripts[index]
            .root
            .walk()
            .filter(|e| e.builtin("ai_place"))
            .count()
            != 3
    {
        return Err(bad());
    }
    Ok([
        &infantry.args[1].args[0],
        &infantry.args[1].args[1],
        &jackals.args[1].args[0],
    ])
}

// Both Grunt Camp and Path B increment even if ai_place cannot
// populate a start. Check the counter and stop condition before inlining.
pub(super) fn jackal_helper(p: &Program, prefix: &str, spawn: usize) -> Result<usize> {
    let helper = p.script(&format!("ai_{prefix}_jackal"), "static")?;
    let def = &p.scripts[helper];
    let [place, increment, stop] = def.root.args.as_slice() else {
        return Err(invalid("unexpected Jackal helper body"));
    };
    let sum = increment.arg(1)?;
    let eq = stop.arg(0)?;
    let count = format!("g_{prefix}_jackal_count");
    let limit = format!("g_{prefix}_jackal_limit");
    let enabled = format!("g_{prefix}_jackal_spawn");
    if !matches!(def.parameters.as_slice(), [(name, "ai")] if name == "spawned_squad")
        || !builtin(place, "ai_place", "void", 1)
        || place.args[0].kind != Kind::Parameter(0)
        || !builtin(increment, "set", "void", 2)
        || !global(increment.arg(0)?, spawn + 2, &count)
        || !builtin(sum, "+", "short", 2)
        || !global(sum.arg(0)?, spawn + 2, &count)
        || sum.arg(1)?.kind != Kind::Literal(1.0f32.to_bits())
        || !builtin(stop, "if", "void", 2)
        || !builtin(eq, "=", "boolean", 2)
        || !global(&eq.args[0], spawn + 1, &limit)
        || !global(&eq.args[1], spawn + 2, &count)
        || !builtin(&stop.args[1], "set", "void", 2)
        || !global(&stop.args[1].args[0], spawn, &enabled)
        || stop.args[1].args[1].kind != Kind::Literal(0x00ff_ffff)
    {
        return Err(invalid(format!("unexpected Jackal helper {}", def.name)));
    }
    Ok(helper)
}

// Inline the single-argument static helper only after checking its counter,
// the four distinct arguments and all difficulty branches, including Easy's
// unchanged zero limit.
fn jackals<'a>(p: &'a Program, index: usize) -> Result<Vec<&'a Expr>> {
    for (i, label, value) in [
        (113, "g_gc_obj_control", 0xffff),
        (123, "g_gc_jackal_spawn", 0x01ff_ffff),
        (124, "g_gc_jackal_limit", 0xffff),
        (125, "g_gc_jackal_count", 0xffff),
    ] {
        let g = p.globals.get(i).ok_or_else(bad)?;
        if g.name != label || g.root.kind != Kind::Literal(value) {
            return Err(bad());
        }
    }
    let [choose, pause, random] = p.scripts[index].root.args.as_slice() else {
        return Err(bad());
    };
    let mut branch = choose;
    let disable = |e: &Expr| {
        e.builtin("set")
            && e.args.len() == 2
            && global(&e.args[0], 123, "g_gc_jackal_spawn")
            && e.args[1].kind == Kind::Literal(0x00ff_ffff)
    };
    for (level, label, limit) in [(1, "normal", 0), (2, "heroic", 2), (3, "legendary", 4)] {
        if !branch.builtin("if")
            || branch.args.len() != 3
            || !difficulty(&branch.args[0], "=", level, label)
            || !branch.args[1].builtin("begin")
            || branch.args[1].args.len() != 1
        {
            return Err(bad());
        }
        let set = &branch.args[1].args[0];
        if !(if limit == 0 {
            disable(set)
        } else {
            set.builtin("set")
                && set.args.len() == 2
                && global(&set.args[0], 124, "g_gc_jackal_limit")
                && set.args[1].short() == Some(limit)
        }) {
            return Err(bad());
        }
        branch = &branch.args[2];
    }
    let helper = jackal_helper(p, "gc", 123)?;
    if branch.kind != Kind::Literal(0)
        || !builtin(pause, "sleep", "void", 1)
        || pause.args[0].short() != Some(1)
        || !builtin(random, "begin_random", "void", 4)
    {
        return Err(bad());
    }
    random
        .args
        .iter()
        .map(|check| {
            if !builtin(check, "if", "void", 2)
                || !global(&check.args[0], 123, "g_gc_jackal_spawn")
                || check.args[1].kind != Kind::Call(helper)
                || check.args[1].args.len() != 1
            {
                return Err(bad());
            }
            Ok(&check.args[1])
        })
        .collect()
}

pub(super) fn calls(p: &Program) -> Result<Vec<(usize, Condition, TagId)>> {
    let entry = p.script("enc_grunt_camp", "dormant")?;
    let rein = p.script("ai_gc_cov_reinforcements", "dormant")?;
    let random = p.script("ai_gc_jackal_spawn", "dormant")?;
    let body = &p.scripts[entry].root.args;
    let [
        _,
        _,
        save,
        _,
        _,
        _,
        a,
        b,
        _,
        _,
        _,
        _,
        _,
        _,
        first,
        g1,
        g2,
        g3,
        bonus,
        sleep,
        ..,
    ] = body.as_slice()
    else {
        return Err(bad());
    };
    if !save.builtin("game_save")
        || !a.wakes(rein)
        || !b.wakes(random)
        || !builtin(bonus, "if", "void", 2)
        || !difficulty(&bonus.args[0], ">=", 2, "heroic")
        || !builtin(&bonus.args[1], "begin", "void", 2)
        || !builtin(sleep, "sleep", "void", 1)
        || sleep.args[0].short() != Some(1)
        || body[..19]
            .iter()
            .flat_map(Expr::walk)
            .any(|e| e.builtin("sleep") || e.builtin("sleep_until"))
        || p.scripts[entry]
            .root
            .walk()
            .filter(|e| e.builtin("ai_place"))
            .count()
            != 6
    {
        return Err(bad());
    }
    let mut statements = vec![first, g1, g2, g3];
    statements.extend(&bonus.args[1].args);
    statements.extend(reinforcement(p, rein)?);
    statements.extend(jackals(p, random)?);
    statements
        .into_iter()
        .enumerate()
        .map(|(i, stmt)| {
            let arg = stmt.arg(0)?;
            let Kind::Literal(v) = arg.kind else {
                return Err(bad());
            };
            if (i < 9 && !builtin(stmt, "ai_place", "void", 1))
                || !arg.named(GRUNT_CAMP[i])
                || arg.ty != "ai"
                || v >> 16 != 0x2000
            {
                return Err(bad());
            }
            let condition = if matches!(i, 4 | 5) {
                Condition::HeroicOrHigher
            } else {
                Condition::Always
            };
            Ok(((v & 0xffff) as usize, condition, stmt.id))
        })
        .collect()
}

// The placement is independent of these post-spawn routes. Retain
// the source actor and report the omitted patrol in the import losses.
pub(super) fn patrol(row: &Struct) -> Result<bool> {
    if row.int("point_set_index") != Some(9) || row.int("activity") != Some(0) {
        return Ok(false);
    }
    let points = fields(row).block("points")?;
    let indices = points
        .iter()
        .map(|r| number(r, "point_index"))
        .collect::<Result<Vec<_>>>()?;
    let supported = match row.int("bsp_index") {
        Some(3) => matches!(
            indices.as_slice(),
            [20, 21] | [-1, 9, 8, 7] | [9, 8, 10] | [16, 15, 14]
        ),
        // One patrol belongs to the whole third Grunt fireteam. The
        // sniper fireteams select the same point set without a route.
        None => matches!(
            (row.int("character_type_index"), indices.as_slice()),
            (Some(3), [22, 14]) | (Some(14), [])
        ),
        _ => false,
    };
    Ok(supported
        && points
            .iter()
            .all(|p| p.int("command_script_index") == Some(-1)))
}

/// Read the thirteen script-selected Covenant squads. The population
/// operands refer to this installed subtree including the nested snipers.
pub fn read_grunt_camp<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    if map.header().name != "010_jungle"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission
            .zones
            .get(4)
            .is_none_or(|z| z.name != "set_grunt_camp")
    {
        return Err(bad());
    }
    let root = &mission.scenario.root;
    let p = Program::read(root)?;
    let source = fields(root);
    let obj = source.block("ai_objectives")?.get(8).ok_or_else(bad)?;
    if map.string_id(fields(obj).u32("name")?) != Some("obj_gc_covenant") {
        return Err(bad());
    }
    let groups = source.block("squad_groups")?;
    for (i, label, parent) in [
        (0, "gr_all", -1),
        (6, "gr_covenant", 0),
        (17, "gr_gc_covenant", 6),
        (18, "gr_gc_cov_infantry", 17),
        (19, "gr_gc_jackals", 17),
        (20, "gr_gc_jackal_snipers", 19),
    ] {
        let g = groups.get(i).ok_or_else(bad)?;
        if name(g, "name")? != label
            || number(g, "parent_index")? != parent
            || number(g, "initial_objective_index")? != -1
        {
            return Err(bad());
        }
    }
    if groups
        .iter()
        .enumerate()
        .any(|(i, g)| matches!(g.int("parent_index"), Some(17..=20)) != matches!(i, 18..=20))
    {
        return Err(bad());
    }
    let out = read_zone_calls(map, mission, &mission.zone_members(4)?, calls(&p)?, false)?;
    for (i, s) in out.squads.iter().enumerate() {
        let parent = match i {
            5 | 8 => 19,
            9.. => 20,
            _ => 18,
        };
        let task = [-1, 17, 4, 6, 5, -1, -1, -1, -1, 9, 8, 9, 9][i];
        let bsp = if matches!(i, 6 | 7) { 4 } else { 3 };
        if s.name != GRUNT_CAMP[i]
            || (
                s.flags,
                s.team,
                s.parent,
                s.zone,
                s.trigger,
                s.objective,
                s.task,
            ) != (0, 0, parent, 3, 0, 8, task)
            || s.fireteams.len() != if matches!(i, 0 | 4 | 6) { 2 } else { 1 }
        {
            return Err(bad());
        }
        for t in &s.fireteams {
            let captain = s.fireteams.len() == 2 && t.index == 0;
            let masks = if !captain {
                &[][..]
            } else if i == 6 {
                &[15, 12][..]
            } else {
                &[3, 12][..]
            };
            if t.script != -1
                || t.place_on != 0
                || t.major_upgrade != 0
                || (captain && t.starts.len() != 2)
                || t.starts.iter().enumerate().any(|(j, start)| {
                    start.bsp != bsp
                        || start.seat != 0
                        || start.script != -1
                        || start.place_on != masks.get(j).copied().unwrap_or(0)
                })
            {
                return Err(bad());
            }
        }
    }
    Ok(out)
}
