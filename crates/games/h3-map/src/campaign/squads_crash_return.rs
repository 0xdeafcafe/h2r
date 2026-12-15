//! The first placement in the respawn script precedes both task waits.
//! The exterior encounter is a different thread, selected by volume 48.
use super::*;

/// The dormant script that keeps placing Flood at the fourth lock.
pub const REINFORCEMENT: &str = "lock_c04_flood_respawn";
/// The exit volume the mission waits on before placing `lock_c04_flood03`.
pub const VOLUME: &str = "vol_lock_c04_exit";

fn gate<R: Read + Seek>(map: &H3Map<R>, m: &Mission, cmp: &Expr, i: usize) -> Result<()> {
    let (index, task, label, limit) = if i == 0 {
        (16usize, 0usize, "lock_c04_flood_obj", 20)
    } else {
        (17, 3, "lock_c_marines_obj", 0)
    };
    let count = cmp.arg(0)?;
    let arg = count.arg(0)?;
    let word = 0xa000_0000u32 | ((task as u32) << 16) | index as u32;
    let objectives = fields(&m.scenario.root).block("ai_objectives")?;
    let objective = fields(objectives.get(index).ok_or_else(bad)?);
    let tasks = objective.block("tasks")?;
    let init = fields(tasks.get(task).ok_or_else(bad)?);
    if !cmp.builtin("<=")
        || cmp.args.len() != 2
        || cmp.arg(1)?.short() != Some(limit)
        || !count.builtin("ai_task_count")
        || count.args.len() != 1
        || !arg.named(&format!("{label}/init"))
        || !literal(arg, word)
        || map.string_id(objective.u32("name")?) != Some(label)
        || map.string_id(init.u32("name")?) != Some("init")
        || (
            tasks.len(),
            objective.int("first_task_index")?,
            init.int("priority")?,
            init.int("flags")?,
        ) != if i == 0 {
            (1, 0, 100, 0)
        } else {
            (13, 2, 95, 16)
        }
    {
        return Err(bad());
    }
    Ok(())
}

pub(super) fn append<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    main: &Expr,
    actors: &mut Allies,
) -> Result<usize> {
    let script = p.script(REINFORCEMENT, "dormant")?;
    let thread = &p.scripts[script].root;
    let delay = thread.arg(0)?;
    let repeat = thread.arg(1)?;
    let body = repeat.arg(0)?;
    let poll = body.arg(2)?;
    let exit = main.arg(68)?;
    let volume = exit.arg(0)?;
    let volumes = fields(&m.scenario.root).block("trigger_volumes")?;
    if !main.arg(67)?.wakes(script)
        || thread.args.len() != 2
        || !delay.builtin("sleep")
        || delay.arg(0)?.short() != Some(120)
        || !repeat.builtin("sleep_until")
        || repeat.args.len() != 1
        || !body.builtin("begin")
        || body.args.len() != 4
        || !body.arg(1)?.builtin("sleep")
        || body.arg(1)?.arg(0)?.short() != Some(220)
        || !poll.builtin("sleep_until")
        || poll.args.len() != 1
        || !exit.builtin("sleep_until")
        || exit.args.len() != 2
        || exit.arg(1)?.short() != Some(5)
        || !volume.builtin("volume_test_players")
        || volume.args.len() != 1
        || !object(volume.arg(0)?, VOLUME, 48)
        || map.string_id(fields(volumes.get(48).ok_or_else(bad)?).u32("name")?) != Some(VOLUME)
    {
        return Err(bad());
    }
    gate(map, m, poll.arg(0)?, 0)?;
    gate(map, m, body.arg(3)?, 1)?;
    let mut calls = Vec::new();
    for (e, name) in [
        (body.arg(0)?, "lock_c04_flood02"),
        (main.arg(69)?, "lock_c04_flood03"),
    ] {
        if !e.builtin("ai_place") || e.args.len() != 1 {
            return Err(bad());
        }
        calls.extend(checked_placements(
            std::slice::from_ref(e),
            &[(name, Condition::Always)],
        )?);
    }
    let empty = Some((calls[0].0, 1));
    let mut more = read_calls_with_empty(map, m, &m.zone_members(8)?, calls, false, empty)?;
    // The three Flood squads all belong to the same source group. Keep
    // the zero-count carrier starts out of the first two-Elite pool.
    let base = &actors.squads[2];
    let expected: &[&[(i16, usize, &str)]] = &[
        &[(2, 2, "floodcombat_elite"), (0, 2, "flood_carrier")],
        &[
            (2, 2, "floodcombat_brute"),
            (3, 4, "flood_combat_human"),
            (2, 2, "flood_carrier"),
        ],
    ];
    for (i, s) in more.squads.iter().enumerate() {
        if s.parent != base.parent
            || s.objective != 16
            || base.objective != 16
            || s.task != -1
            || s.fireteams.len() != expected[i].len()
        {
            return Err(bad());
        }
        for (t, &(quota, pool, role)) in s.fireteams.iter().zip(expected[i]) {
            if t.count != quota
                || t.starts.len() != pool
                || t.loadout
                    .character
                    .as_ref()
                    .and_then(|p| p.path.rsplit('\\').next())
                    != Some(role)
                || t.starts
                    .iter()
                    .any(|a| a.bsp != if i == 0 { 6 } else { 5 } || a.loadout.character.is_some())
            {
                return Err(bad());
            }
        }
    }
    more.squads[0].fireteams.truncate(1);
    actors.squads.extend(more.squads);
    Ok(48)
}
