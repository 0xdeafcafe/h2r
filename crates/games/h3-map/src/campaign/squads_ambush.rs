//! Independently placeable ground troops in the Brute Ambush. The
//! Johnson vignette and the Phantom have their own command scripts.
use super::*;
use crate::{FourCc, campaign::scripts::Program};

/// Five entry calls, one fixed Jackal, then the eight randomized calls.
pub const AMBUSH: [&str; 14] = [
    "sq_ba_cov_01",
    "sq_ba_cov_03",
    "sq_ba_cov_04",
    "sq_ba_grunt_01",
    "sq_ba_grunt_02",
    "sq_ba_jackal_05",
    "sq_ba_jackal_01",
    "sq_ba_jackal_02",
    "sq_ba_jackal_03",
    "sq_ba_jackal_04",
    "sq_ba_jackal_06",
    "sq_ba_jackal_07",
    "sq_ba_jackal_08",
    "sq_ba_jackal_09",
];
const IDS: [usize; 14] = [
    117, 119, 120, 121, 122, 128, 124, 125, 126, 127, 129, 130, 131, 132,
];

fn bad() -> Error {
    invalid("unexpected Brute Ambush entry or Jackal draw")
}

pub(super) fn calls(p: &Program) -> Result<Vec<(usize, Condition, TagId)>> {
    let entry = p.script("enc_brute_ambush", "dormant")?;
    let spawn = p.script("ai_ba_jackal_spawn", "dormant")?;
    let helper = grunt::jackal_helper(p, "ba", 137)?;
    let body = &p.scripts[entry].root.args;
    let [fixed, limit, sleep, random] = p.scripts[spawn].root.args.as_slice() else {
        return Err(bad());
    };
    for (i, label, value) in [
        (137, "g_ba_jackal_spawn", 0x01ff_ffff),
        (138, "g_ba_jackal_limit", 0xffff),
        (139, "g_ba_jackal_count", 0xffff),
    ] {
        let g = p.globals.get(i).ok_or_else(bad)?;
        if g.name != label || g.root.kind != Kind::Literal(value) {
            return Err(bad());
        }
    }
    if body.len() != 72
        || !body[21].wakes(spawn)
        || !builtin(sleep, "sleep", "void", 1)
        || sleep.args[0].short() != Some(1)
        || !builtin(random, "begin_random", "void", 8)
        || !builtin(&body[18], "if", "void", 2)
        || !grunt::difficulty(&body[18].args[0], "<=", 1, "normal")
        || !builtin(&body[18].args[1], "ai_place", "void", 1)
    {
        return Err(bad());
    }
    path_b::limits(limit, 138, "g_ba_jackal_limit", [2, 4, 6])?;
    let mut rows = vec![
        placement(&body[13])?,
        placement(&body[15])?,
        placement(&body[16])?,
        placement(&body[17])?,
        (Condition::NormalOrLower, &body[18].args[1]),
        placement(fixed)?,
    ];
    for branch in &random.args {
        if !builtin(branch, "if", "void", 2)
            || !grunt::global(&branch.args[0], 137, "g_ba_jackal_spawn")
            || branch.args[1].kind != Kind::Call(helper)
            || branch.args[1].args.len() != 1
        {
            return Err(bad());
        }
        rows.push((Condition::Always, &branch.args[1]));
    }
    rows.into_iter()
        .enumerate()
        .map(|(i, (condition, call))| {
            let arg = call.arg(0)?;
            let expected = match i {
                1 | 2 => Condition::HeroicOrHigher,
                4 => Condition::NormalOrLower,
                _ => Condition::Always,
            };
            if condition != expected
                || !arg.named(AMBUSH[i])
                || arg.ty != "ai"
                || arg.kind != Kind::Literal(0x2000_0000 | IDS[i] as u32)
            {
                return Err(bad());
            }
            Ok((IDS[i], condition, call.id))
        })
        .collect()
}

/// The continuous route uses set_path_c. Zone eight never commits.
pub fn read_ambush<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    if map.header().name != "010_jungle"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission
            .zones
            .get(9)
            .is_none_or(|z| z.name != "set_path_c" || z.mask != 0x7c0)
    {
        return Err(bad());
    }
    let root = &mission.scenario.root;
    let objective = fields(root)
        .block("ai_objectives")?
        .get(16)
        .ok_or_else(bad)?;
    if map.string_id(fields(objective).u32("name")?) != Some("obj_ba_covenant") {
        return Err(bad());
    }
    let actors = read_zone_calls(
        map,
        mission,
        &mission.zone_members(9)?,
        calls(&Program::read(root)?)?,
        false,
    )?;
    for (index, name, parent) in [
        (43, "gr_ba_covenant", 6),
        (44, "gr_ba_cov_infantry", 6),
        (45, "gr_ba_covenant_ini", 44),
        (50, "gr_ba_jackals", 43),
    ] {
        if !actors
            .groups
            .iter()
            .any(|g| g.index == index && g.name == name && g.parent == parent && g.objective == -1)
        {
            return Err(bad());
        }
    }
    for (i, s) in actors.squads.iter().enumerate() {
        let parent = if i < 5 { 45 } else { 50 };
        if s.name != AMBUSH[i]
            || (
                s.flags,
                s.team,
                s.parent,
                s.zone,
                s.trigger,
                s.objective,
                s.task,
            ) != (0, 0, parent, 7, 0, 16, -1)
            || s.fireteams.len() != if i < 3 { 2 } else { 1 }
        {
            return Err(bad());
        }
        for t in &s.fireteams {
            let (character, count, masks): (_, _, &[u16]) = match (i, t.index) {
                (0, 0) => (10, 1, &[0, 12]),
                (1 | 2, 0) => (10, 1, &[3, 12]),
                (0..=2, 1) => (3, 3, &[0; 4]),
                (3 | 4, 0) => (3, 4, &[0; 6]),
                (5, 0) => (14, 1, &[12]),
                (7 | 8, 0) => (14, 1, &[3, 12]),
                _ => (14, 1, &[0]),
            };
            if (t.place_on, t.major_upgrade, t.script, t.count) != (0, 0, -1, count)
                || t.loadout.character.as_ref().map(|p| p.index) != Some(character)
                || !t
                    .starts
                    .iter()
                    .map(|p| p.place_on)
                    .eq(masks.iter().copied())
                || t.starts.iter().any(|p| {
                    p.bsp != (if i == 2 { 6 } else { 7 })
                        || p.script != -1
                        || p.seat != 0
                        || p.loadout.character.is_some()
                })
            {
                return Err(bad());
            }
        }
    }
    Ok(actors)
}
