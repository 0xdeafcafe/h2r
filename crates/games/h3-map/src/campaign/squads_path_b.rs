//! Path B has two independently shuffled Jackal draws. The ridge Jackal
//! (01) belongs to Substation and is never in either of these draws.
use super::*;
use crate::{FourCc, campaign::scripts::Program};

/// Source order inside the two begin_random groups, split after 09.
pub const PATH_B: [&str; 15] = [
    "sq_pb_jackal_02",
    "sq_pb_jackal_03",
    "sq_pb_jackal_04",
    "sq_pb_jackal_05",
    "sq_pb_jackal_06",
    "sq_pb_jackal_07",
    "sq_pb_jackal_08",
    "sq_pb_jackal_09",
    "sq_pb_jackal_10",
    "sq_pb_jackal_11",
    "sq_pb_jackal_12",
    "sq_pb_jackal_13",
    "sq_pb_jackal_14",
    "sq_pb_jackal_15",
    "sq_pb_jackal_16",
];

fn bad() -> Error {
    invalid("unexpected Path B Jackal draw or start")
}

pub(super) fn limits(mut test: &Expr, slot: usize, global: &str, amounts: [i16; 3]) -> Result<()> {
    for ((op, value, label), amount) in [
        ("<=", 1, "normal"),
        ("=", 2, "heroic"),
        ("=", 3, "legendary"),
    ]
    .into_iter()
    .zip(amounts)
    {
        if !test.builtin("if")
            || test.args.len() != 3
            || !grunt::difficulty(&test.args[0], op, value, label)
            || !test.args[1].builtin("begin")
            || test.args[1].args.len() != 1
        {
            return Err(bad());
        }
        let set = &test.args[1].args[0];
        if !set.builtin("set")
            || set.args.len() != 2
            || !grunt::global(&set.args[0], slot, global)
            || set.args[1].short() != Some(amount)
        {
            return Err(bad());
        }
        test = &test.args[2];
    }
    if test.kind != Kind::Literal(0) {
        return Err(bad());
    }
    Ok(())
}

pub(super) fn calls(p: &Program) -> Result<Vec<(usize, Condition, TagId)>> {
    let entry = p.script("enc_path_b", "dormant")?;
    let spawn = p.script("ai_pb_jackal_spawn", "dormant")?;
    let helper = grunt::jackal_helper(p, "pb", 133)?;
    for (i, label, value) in [
        (133, "g_pb_jackal_spawn", 0x01ff_ffff),
        (134, "g_pb_jackal_limit", 0xffff),
        (135, "g_pb_jackal_count", 0xffff),
    ] {
        let g = p.globals.get(i).ok_or_else(bad)?;
        if g.name != label || g.root.kind != Kind::Literal(value) {
            return Err(bad());
        }
    }
    let body = &p.scripts[entry].root.args;
    let [first, a, near, b, enable, reset, second, c, far] = p.scripts[spawn].root.args.as_slice()
    else {
        return Err(bad());
    };
    if body.len() != 44
        || !builtin(&body[2], "game_save", "void", 0)
        || !body[10].wakes(spawn)
        || ![&body[11], a, b, c]
            .into_iter()
            .all(|e| builtin(e, "sleep", "void", 1) && e.args[0].short() == Some(1))
        || !builtin(near, "begin_random", "void", 8)
        || !builtin(far, "begin_random", "void", 7)
        || !builtin(enable, "set", "void", 2)
        || !grunt::global(&enable.args[0], 133, "g_pb_jackal_spawn")
        || enable.args[1].kind != Kind::Literal(0x01ff_ffff)
        || !builtin(reset, "set", "void", 2)
        || !grunt::global(&reset.args[0], 135, "g_pb_jackal_count")
        || reset.args[1].short() != Some(0)
    {
        return Err(bad());
    }
    limits(first, 134, "g_pb_jackal_limit", [1, 3, 5])?;
    limits(second, 134, "g_pb_jackal_limit", [4, 5, 6])?;
    let enabled = |e: &Expr| grunt::global(e, 133, "g_pb_jackal_spawn");
    near.args
        .iter()
        .chain(&far.args)
        .enumerate()
        .map(|(i, branch)| {
            if !builtin(branch, "if", "void", 2) {
                return Err(bad());
            }
            let test = &branch.args[0];
            let condition = if i < 3 {
                if !builtin(test, "and", "boolean", 2)
                    || !enabled(&test.args[0])
                    || !heroic(&test.args[1])
                {
                    return Err(bad());
                }
                Condition::HeroicOrHigher
            } else {
                if !enabled(test) {
                    return Err(bad());
                }
                Condition::Always
            };
            let call = &branch.args[1];
            let index = 94 + i;
            if call.kind != Kind::Call(helper)
                || call.args.len() != 1
                || call.args[0].ty != "ai"
                || !call.args[0].named(PATH_B[i])
                || call.args[0].kind != Kind::Literal(0x2000_0000 | index as u32)
            {
                return Err(bad());
            }
            Ok((index, condition, call.id))
        })
        .collect()
}

/// Resolve the two Jackal pools, retaining the difference between a script
/// gate and a difficulty mask on a starting location.
pub fn read_path_b<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    if map.header().name != "010_jungle"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission
            .zones
            .get(7)
            .is_none_or(|z| z.name != "set_path_b" || z.mask != 0x5e0)
    {
        return Err(bad());
    }
    let root = &mission.scenario.root;
    let objective = fields(root)
        .block("ai_objectives")?
        .get(14)
        .ok_or_else(bad)?;
    if map.string_id(fields(objective).u32("name")?) != Some("obj_pb_covenant") {
        return Err(bad());
    }
    let actors = read_zone_calls(
        map,
        mission,
        &mission.zone_members(7)?,
        calls(&Program::read(root)?)?,
        false,
    )?;
    for (index, name, parent) in [(37, "gr_pb_covenant", 6), (38, "gr_pb_jackals", 37)] {
        if !actors
            .groups
            .iter()
            .any(|g| g.index == index && g.name == name && g.parent == parent && g.objective == -1)
        {
            return Err(bad());
        }
    }
    for (i, squad) in actors.squads.iter().enumerate() {
        let [team] = squad.fireteams.as_slice() else {
            return Err(bad());
        };
        if squad.name != PATH_B[i]
            || (
                squad.flags,
                squad.team,
                squad.parent,
                squad.zone,
                squad.trigger,
                squad.objective,
                squad.task,
            ) != (0, 0, 38, 6, 0, 14, -1)
            || (team.count, team.place_on, team.major_upgrade, team.script) != (1, 0, 0, -1)
            || team.loadout.character.as_ref().map(|p| p.index) != Some(14)
            || team.loadout.primary.as_ref().map(|p| p.index) != Some(6)
            || team.loadout.vehicle.is_some()
        {
            return Err(bad());
        }
        // 14 is still drawn at lower difficulties. Its only start has
        // the higher-difficulty mask, unlike the three paired squads.
        let masks: &[u16] = match squad.index {
            98 | 99 | 105 => &[3, 12],
            106 => &[12],
            _ => &[0],
        };
        if !team
            .starts
            .iter()
            .map(|s| s.place_on)
            .eq(masks.iter().copied())
        {
            return Err(bad());
        }
        for s in &team.starts {
            if s.bsp != 6
                || s.script != -1
                || s.seat != 0
                || s.loadout.character.is_some()
                || s.loadout.vehicle.is_some()
                || s.loadout.primary.as_ref().map(|p| p.index) != (s.place_on == 12).then_some(8)
            {
                return Err(bad());
            }
        }
    }
    Ok(actors)
}
