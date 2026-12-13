//! The initial seven direct orders after Bowl 1's first save.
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
    Ok(actors)
}
