//! The two placement runs inside Sierra 117's Path A encounter.
use super::*;
use crate::{FourCc, campaign::scripts::Program};

/// Source execution order. The last three squads follow the third save volume.
pub const PATH_A: [&str; 8] = [
    "sq_pa_cov_01",
    "sq_pa_grunt_01",
    "sq_pa_jackal_01",
    "sq_pa_jackal_02",
    "sq_pa_vs_marines",
    "sq_pa_cov_02",
    "sq_pa_jackal_03",
    "sq_pa_grunt_02",
];

fn bad() -> Error {
    invalid("unsupported Path A placement or squad")
}

pub(super) fn calls(p: &Program) -> Result<Vec<(usize, Condition, TagId)>> {
    use Condition::{Always, HeroicOrHigher};
    let root = &p.scripts[p.script("enc_path_a", "dormant")?].root;
    let body = &root.args;
    if body.len() != 59 || root.walk().filter(|e| e.builtin("ai_place")).count() != PATH_A.len() {
        return Err(bad());
    }
    let pair = &body[16];
    let ignore = &body[18];
    let control = &body[31];
    if !builtin(&body[2], "game_save", "void", 0)
        || !builtin(pair, "if", "void", 2)
        || !heroic(&pair.args[0])
        || !builtin(&pair.args[1], "begin", "void", 2)
        || !builtin(ignore, "ai_disregard", "void", 2)
        || !ignore.args[0].builtin("ai_actors")
        || ignore.args[0].args.len() != 1
        || ignore.args[0].args[0].kind != body[17].arg(0)?.kind
        || ignore.args[1].kind != Kind::Literal(0x01ff_ffff)
        || !builtin(&body[19], "sleep", "void", 1)
        || body[19].args[0].short() != Some(1)
        || !builtin(&body[30], "sleep_until", "void", 1)
        || !builtin(&body[30].args[0], "volume_test_players", "boolean", 1)
        || !body[30].args[0].args[0].named("tv_pa_03")
        || !builtin(control, "set", "void", 2)
        || control.args[0].kind != Kind::Global(114)
        || !control.args[0].named("g_pa_obj_control")
        || control.args[1].short() != Some(3)
        || !builtin(&body[33], "game_save", "void", 0)
        || body[..19]
            .iter()
            .chain(&body[31..38])
            .flat_map(Expr::walk)
            .any(|e| e.builtin("sleep") || e.builtin("sleep_until"))
    {
        return Err(bad());
    }
    let mut calls = checked_placements(
        &body[14..16],
        &[(PATH_A[0], Always), (PATH_A[1], HeroicOrHigher)],
    )?;
    // Both snipers are inside *one* conditional begin.
    let snipers = checked_placements(
        &pair.args[1].args,
        &[(PATH_A[2], Always), (PATH_A[3], Always)],
    )?;
    calls.extend(
        snipers
            .into_iter()
            .map(|(i, _, id)| (i, HeroicOrHigher, id)),
    );
    calls.extend(checked_placements(&body[17..18], &[(PATH_A[4], Always)])?);
    calls.extend(checked_placements(
        &body[35..38],
        &[
            (PATH_A[5], Always),
            (PATH_A[6], Always),
            (PATH_A[7], HeroicOrHigher),
        ],
    )?);
    Ok(calls)
}

/// Resolve both Path A waves in the active zone and retain the authored
/// objective and task indices for an eventual tactical order conversion.
pub fn read_path_a<R: Read + Seek>(map: &H3Map<R>, mission: &Mission) -> Result<Allies> {
    if map.header().name != "010_jungle"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission
            .zones
            .get(5)
            .is_none_or(|z| z.name != "set_path_a" || z.mask != 0x1038)
    {
        return Err(bad());
    }
    let root = &mission.scenario.root;
    let source = fields(root);
    for (i, label) in [(9, "obj_pa_allies"), (10, "obj_pa_covenant")] {
        let objective = source.block("ai_objectives")?.get(i).ok_or_else(bad)?;
        if map.string_id(fields(objective).u32("name")?) != Some(label) {
            return Err(bad());
        }
    }
    let out = read_zone_calls(
        map,
        mission,
        &mission.zone_members(5)?,
        calls(&Program::read(root)?)?,
        false,
    )?;
    if !out
        .groups
        .iter()
        .map(|g| (g.index, g.name.as_str(), g.parent, g.objective))
        .eq([
            (0, "gr_all", -1, -1),
            (1, "gr_allies", 0, -1),
            (5, "gr_marines", 1, -1),
            (6, "gr_covenant", 0, -1),
            (22, "gr_pa_marines", 5, -1),
            (23, "gr_pa_covenant", 6, -1),
            (24, "gr_pa_cov_infantry", 23, -1),
            (25, "gr_pa_jackals", 23, -1),
        ])
    {
        return Err(bad());
    }
    for (i, s) in out.squads.iter().enumerate() {
        let parent = [24, 24, 25, 25, 22, 24, 25, 24][i];
        let objective = if i == 4 { 9 } else { 10 };
        let task = [0, -1, 2, 3, -1, -1, 3, -1][i];
        let split = matches!(i, 0 | 5);
        let bsp = if i == 0 { 3 } else { 4 };
        if s.name != PATH_A[i]
            || (
                s.flags,
                s.team,
                s.parent,
                s.zone,
                s.trigger,
                s.objective,
                s.task,
            ) != (0, 0, parent, -1, 0, objective, task)
            || s.fireteams.len() != if split { 2 } else { 1 }
        {
            return Err(bad());
        }
        for t in &s.fireteams {
            let captain = split && t.index == 0;
            if t.script != -1
                || t.place_on != 0
                || t.major_upgrade != 0
                || (captain && (t.count != 1 || t.starts.len() != 2))
                || t.starts.iter().enumerate().any(|(j, start)| {
                    start.bsp != bsp
                        || start.seat != 0
                        || start.script != -1
                        || start.place_on != if captain { [3, 12][j] } else { 0 }
                })
            {
                return Err(bad());
            }
        }
    }
    Ok(out)
}
