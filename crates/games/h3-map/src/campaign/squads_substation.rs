//! Substation ground placements, including the sniper placed at Path B's entrance.
use super::*;
use crate::{FourCc, campaign::scripts::Program, tag::Value};

/// Dock, initial Covenant, first ground reinforcements and the ridge sniper.
pub const SUBSTATION: [&str; 13] = [
    "sq_ss_dock_marines",
    "sq_ss_cov_01",
    "sq_ss_cov_02",
    "sq_ss_cov_03",
    "sq_ss_jackals_01",
    "sq_ss_jackals_02",
    "sq_ss_jackals_03",
    "sq_ss_jackals_04",
    "sq_ss_jackals_05",
    "sq_ss_back_jackal_01",
    "sq_ss_cov_04",
    "sq_ss_cov_05",
    "sq_pb_jackal_01",
];

fn bad() -> Error {
    invalid("unsupported Substation ground wave or task")
}

fn delay(e: &Expr, t: i16) -> bool {
    builtin(e, "sleep", "void", 1) && e.args[0].short() == Some(t)
}

fn operand(e: &Expr, name: &str, word: u32) -> bool {
    e.ty == "ai" && e.named(name) && e.kind == Kind::Literal(word)
}

fn protection(e: &Expr, row: usize, enable: bool) -> bool {
    let index = [55, 70, 71, 72, 63, 64, 65, 66, 67][row];
    builtin(e, "ai_cannot_die", "void", 2)
        && operand(&e.args[0], SUBSTATION[row], 0x2000_0000 | index)
        && e.args[1].kind == Kind::Literal(if enable { 0x01ff_ffff } else { 0x00ff_ffff })
}

// The outer Heroic branch rules out the inner zero-count case. Keep
// checking that case as well as the explicit Heroic and Legendary counts.
fn sniper_count(mut test: &Expr) -> Result<&Expr> {
    let mut first = None;
    for (op, mode, name, amount) in [
        ("<=", 1, "normal", 0),
        ("=", 2, "heroic", 1),
        ("=", 3, "legendary", 2),
    ] {
        if !test.builtin("if")
            || test.args.len() != 3
            || !builtin(&test.args[0], op, "boolean", 2)
            || !builtin(
                &test.args[0].args[0],
                "game_difficulty_get",
                "game_difficulty",
                0,
            )
            || !test.args[0].args[1].named(name)
            || test.args[0].args[1].kind != Kind::Literal((mode << 16) | 0xffff)
            || !test.args[1].builtin("begin")
            || test.args[1].args.len() != 1
        {
            return Err(bad());
        }
        let call = &test.args[1].args[0];
        if !builtin(call, "ai_place", "void", 2)
            || !operand(&call.args[0], SUBSTATION[4], 0x2000_003f)
            || call.args[1].short() != Some(amount)
        {
            return Err(bad());
        }
        if amount == 1 {
            first = Some(call);
        }
        test = &test.args[2];
    }
    if test.kind != Kind::Literal(0) {
        return Err(bad());
    }
    first.ok_or_else(bad)
}

fn reinforcements(body: &[Expr]) -> Result<&[Expr]> {
    let [start, wait, _, a, b, c, pause, ..] = body else {
        return Err(bad());
    };
    let at = |e: &Expr, value| {
        builtin(e, ">=", "boolean", 2)
            && e.args[0].kind == Kind::Global(115)
            && e.args[0].named("g_ss_obj_control")
            && e.args[1].short() == Some(value)
    };
    let or = wait.arg(0)?;
    let count = or.arg(1)?;
    if !builtin(start, "sleep_until", "void", 1)
        || !at(&start.args[0], 2)
        || !builtin(wait, "sleep_until", "void", 2)
        || wait.args[1].short() != Some(5)
        || !builtin(or, "or", "boolean", 2)
        || !at(&or.args[0], 4)
        || !builtin(count, "<=", "boolean", 2)
        || count.args[1].short() != Some(6)
        || !builtin(&count.args[0], "ai_task_count", "short", 1)
        || !operand(
            &count.args[0].args[0],
            "obj_ss_covenant/infantry_gate",
            0xa01b_000c,
        )
        || ![a, b, c].iter().all(|e| builtin(e, "ai_place", "void", 1))
        || !delay(pause, 1)
    {
        return Err(bad());
    }
    Ok(&body[3..6])
}

pub(super) fn calls(p: &Program) -> Result<Vec<(usize, Condition, TagId)>> {
    let entry = p.script("enc_substation", "dormant")?;
    let initial = p.script("ai_ss_initial_cov", "dormant")?;
    let rein = p.script("ai_ss_cov_reins", "dormant")?;
    let body = &p.scripts[entry].root.args;
    let wave = &p.scripts[initial].root.args;
    if body.len() != 81
        || wave.len() != 19
        || !body[7].wakes(initial)
        || !body[8].wakes(rein)
        || !builtin(&body[2], "game_save", "void", 0)
        || !delay(&body[20], 1)
        || !body[18].arg(0)?.named("sq_ss_pelican_01")
        || !body[19].arg(0)?.named("sq_ss_pelican_02")
        || ![0, 3, 7].iter().all(|&i| delay(&wave[i], 5))
        || !delay(&wave[10], 1)
        || !builtin(&wave[9], "if", "void", 2)
        || !heroic(&wave[9].args[0])
        || !builtin(&wave[9].args[1], "begin", "void", 7)
        || ![4, 5, 8, 14, 15, 16, 17, 18]
            .iter()
            .enumerate()
            .all(|(k, &i)| {
                protection(&wave[i], k + 1, true) && protection(&body[26 + k], k + 1, false)
            })
        || !builtin(&body[71], "game_save", "void", 0)
    {
        return Err(bad());
    }
    let high = &wave[9].args[1].args;
    let kill = &wave[11];
    let count = kill.arg(0)?;
    if !delay(&high[1], 1)
        || !delay(&high[4], 1)
        || !builtin(kill, "if", "void", 2)
        || !builtin(count, ">=", "boolean", 2)
        || !builtin(&count.args[0], "ai_living_count", "short", 1)
        || !operand(&count.args[0].args[0], "gr_marines", 0x4000_0005)
        || count.args[1].short() != Some(5)
        || !builtin(&kill.args[1], "ai_kill", "void", 1)
        || !operand(&kill.args[1].args[0], SUBSTATION[0], 0x2000_0037)
    {
        return Err(bad());
    }
    let mut placements = vec![
        &body[17],
        &wave[1],
        &wave[2],
        &wave[6],
        sniper_count(&high[0])?,
        &high[2],
        &high[3],
        &high[5],
        &high[6],
    ];
    placements.extend(reinforcements(&p.scripts[rein].root.args)?);
    let (cond, ridge) = placement(&body[72])?;
    if cond != Condition::HeroicOrHigher {
        return Err(bad());
    }
    placements.push(ridge);
    let ids = [55, 70, 71, 72, 63, 64, 65, 66, 67, 68, 73, 74, 93];
    placements
        .into_iter()
        .enumerate()
        .map(|(i, e)| {
            let index = ids[i];
            if !builtin(e, "ai_place", "void", if i == 4 { 2 } else { 1 })
                || !operand(&e.args[0], SUBSTATION[i], 0x2000_0000 | index)
            {
                return Err(bad());
            }
            let condition = if matches!(i, 4..=8 | 12) {
                Condition::HeroicOrHigher
            } else {
                Condition::Always
            };
            Ok((index as usize, condition, e.id))
        })
        .collect()
}

// Before Path B transfers the survivors, the objective has just two
// roots. The first is Phantom-only. The unrestricted second root owns
// all installed Covenant infantry, including the nested Jackals.
fn infantry<R: Read + Seek>(map: &H3Map<R>, obj: &Struct) -> Result<()> {
    let tasks = fields(obj).block("tasks")?;
    let a = tasks.get(14).ok_or_else(bad)?;
    let b = tasks.get(27).ok_or_else(bad)?;
    if map.string_id(fields(obj).u32("name")?) != Some("obj_ss_covenant")
        || obj.int("first_task_index") != Some(14)
        || !tasks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.int("parent_index") == Some(-1))
            .map(|(i, _)| i)
            .eq([14, 27])
        || a.int("next_sibling_index") != Some(27)
        || a.enum_name("filter") != Some("phantom")
        || a.int("filter_flags") != Some(1)
        || map.string_id(fields(b).u32("name")?) != Some("infantry_gate")
        || b.int("next_sibling_index") != Some(-1)
        || b.int("flags") != Some(4)
        || b.enum_name("filter") != Some("none")
        || b.int("filter_flags") != Some(0)
        || b.float("minimum_strength") != Some(0.0)
        || !matches!(b.get("capacity"),Some(Value::Ints(v)) if v.as_slice()==[0,0])
        || !fields(b).block("activation_script")?.is_empty()
        || [
            "inhibit_groups",
            "inhibit_on_difficulty",
            "lifetime_count",
            "maximum_body_count",
        ]
        .iter()
        .any(|key| b.int(key) != Some(0))
        || [
            "script_index",
            "entry_script_index",
            "command_script_index",
            "exhaustion_script_index",
            "squad_group_filter_index",
        ]
        .iter()
        .any(|key| b.int(key) != Some(-1))
    {
        return Err(bad());
    }
    Ok(())
}

pub(super) fn patrol(t: &Struct) -> Result<bool> {
    if t.int("character_type_index") != Some(10)
        || t.int("point_set_index") != Some(11)
        || t.int("activity") != Some(0)
    {
        return Ok(false);
    }
    let points = fields(t).block("points")?;
    let indices = points
        .iter()
        .map(|p| number(p, "point_index"))
        .collect::<Result<Vec<_>>>()?;
    Ok(matches!(indices.as_slice(), [] | [8, 9] | [11, 10])
        && points
            .iter()
            .all(|p| p.int("command_script_index") == Some(-1)))
}

/// Read the dock and ridge and the two ground runs before the airlift gate.
pub fn read_substation<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    if map.header().name != "010_jungle"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission
            .zones
            .get(6)
            .is_none_or(|z| z.name != "set_substation" || z.mask != 0x1470)
    {
        return Err(bad());
    }
    let root = &mission.scenario.root;
    let obj = fields(root).block("ai_objectives")?;
    infantry(map, obj.get(12).ok_or_else(bad)?)?;
    for (i, label) in [(11, "obj_ss_allies"), (14, "obj_pb_covenant")] {
        if map.string_id(fields(obj.get(i).ok_or_else(bad)?).u32("name")?) != Some(label) {
            return Err(bad());
        }
    }
    let actors = read_zone_calls(
        map,
        mission,
        &mission.zone_members(6)?,
        calls(&Program::read(root)?)?,
        true,
    )?;
    for (index, label, parent) in [
        (5, "gr_marines", 1),
        (27, "gr_ss_marines", 5),
        (28, "gr_ss_dock_marines", 27),
        (30, "gr_ss_covenant", 6),
        (33, "gr_ss_jackals", 30),
        (37, "gr_pb_covenant", 6),
        (38, "gr_pb_jackals", 37),
    ] {
        if !actors
            .groups
            .iter()
            .any(|g| g.index == index && g.name == label && g.parent == parent && g.objective == -1)
        {
            return Err(bad());
        }
    }
    for (i, s) in actors.squads.iter().enumerate() {
        let (parent, zone, objective, bsp) = match i {
            0 => (28, 5, 11, 5),
            1..=3 | 10 | 11 => (30, -1, 12, 5),
            4..=8 => (33, -1, 12, 5),
            9 => (33, -1, 12, -1),
            _ => (38, 6, 14, 6),
        };
        if s.name != SUBSTATION[i]
            || (
                s.flags,
                s.team,
                s.parent,
                s.zone,
                s.trigger,
                s.objective,
                s.task,
            ) != (0, 0, parent, zone, 0, objective, -1)
            || s.fireteams.len()
                != match i {
                    0 => 3,
                    1..=3 | 10 | 11 => 2,
                    _ => 1,
                }
        {
            return Err(bad());
        }
        for t in &s.fireteams {
            let captain = s.fireteams.len() == 2 && t.index == 0;
            let dock = i == 0 && t.index == 2;
            if t.place_on != 0
                || t.major_upgrade != 0
                || t.script != -1
                || (captain && (t.count != 1 || t.starts.len() != 2))
                || (dock && (t.count != 2 || t.starts.len() != 3))
                || (i == 4 && t.starts.len() < 2)
            {
                return Err(bad());
            }
            for (j, start) in t.starts.iter().enumerate() {
                let mask = if captain {
                    [3, 12][j]
                } else if dock && j == 0 {
                    12
                } else {
                    0
                };
                let vehicle = if dock && j == 0 { Some(3) } else { None };
                if start.bsp != bsp
                    || start.script != -1
                    || start.seat != 0
                    || start.place_on != mask
                    || start.loadout.vehicle.as_ref().map(|v| v.index) != vehicle
                {
                    return Err(bad());
                }
            }
        }
    }
    Ok(actors)
}
