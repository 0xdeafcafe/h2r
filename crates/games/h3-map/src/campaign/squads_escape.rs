//! The post-activation handoff and the first door on the escape path.
use super::*;

const ROOM: (&str, usize) = ("control_room_door", 1319);
const EXIT: (&str, usize) = ("120_halo_large_door03", 1329);
const TRUE: Kind = Kind::Literal(0x01ff_ffff);

fn device(e: &Expr, op: &str, (name, index): (&str, usize), value: f32) -> Result<bool> {
    Ok(e.builtin(op)
        && row(e.arg(0)?, name, index)
        && e.arg(1)?.kind == Kind::Literal(value.to_bits()))
}

fn position(e: &Expr, (name, index): (&str, usize), value: f32) -> Result<bool> {
    let eq = e.arg(0)?;
    let get = eq.arg(0)?;
    Ok(e.builtin("sleep_until")
        && e.args.len() == 2
        && e.arg(1)?.short() == Some(1)
        && eq.builtin("=")
        && eq.arg(1)?.kind == Kind::Literal(value.to_bits())
        && get.builtin("device_get_position")
        && row(get.arg(0)?, name, index))
}

fn sleep(e: &Expr, ticks: i16) -> Result<bool> {
    Ok(e.builtin("sleep") && e.arg(0)?.short() == Some(ticks))
}

fn activation(p: &Program) -> Result<TagId> {
    let bad = || invalid("unexpected Halo Arbiter handoff");
    let a = &p.scripts[p.script("cin_halo_activation", "dormant")?].root;
    let revive = p.script("120vc_arbiter_revives", "dormant")?;
    let r = &p.scripts[revive].root;
    let teams = ["", "player", "human", "covenant"];
    for (base, op) in [(27, "ai_allegiance_remove"), (34, "ai_allegiance")] {
        for (i, (left, right)) in [(3, 1), (1, 3), (2, 1), (1, 2), (3, 2), (2, 3)]
            .into_iter()
            .enumerate()
        {
            let e = a.arg(base + i)?;
            if !e.builtin(op)
                || !row(e.arg(0)?, teams[left], left)
                || !row(e.arg(1)?, teams[right], right)
            {
                return Err(bad());
            }
        }
        if !sleep(a.arg(base + 6)?, 1)? {
            return Err(bad());
        }
    }
    let branch = a.arg(42)?;
    let solo = branch.arg(1)?;
    let place = solo.arg(0)?;
    let actor = |e: &Expr| e.kind == Kind::Literal(0x8060_0001) && e.named("arbiter_trench/actor");
    if !sleep(a.arg(26)?, 1)?
        || !device(a.arg(41)?, "device_set_position_immediate", ROOM, 0.)?
        || !branch.builtin("if")
        || !branch.arg(0)?.builtin("not")
        || !branch.arg(0)?.arg(0)?.builtin("game_is_cooperative")
        || !solo.builtin("begin")
        || !place.builtin("ai_place")
        || !actor(place.arg(0)?)
        || !device(branch.arg(2)?, "device_set_power", EXIT, 1.)?
        || !sleep(a.arg(43)?, 120)?
        || !a.arg(46)?.wakes(revive)
        || !a.arg(47)?.builtin("set")
        || a.arg(47)?.arg(0)?.kind != Kind::Global(45)
        || a.arg(47)?.arg(1)?.kind != TRUE
        || !sleep(r.arg(4)?, 120)?
        || !sleep(r.arg(7)?, 10)?
        || !sleep(r.arg(10)?, 10)?
        || !device(r.arg(11)?, "device_set_power", EXIT, 1.)?
    {
        return Err(bad());
    }
    for (i, op) in [(2, "ai_cannot_die"), (3, "ai_force_active")] {
        let e = solo.arg(i)?;
        if !e.builtin(op) || !actor(e.arg(0)?) || e.arg(1)?.kind != TRUE {
            return Err(bad());
        }
    }
    Ok(place.id)
}

fn dispatch(p: &Program) -> Result<TagId> {
    let bad = || invalid("unexpected Halo escape dispatch");
    let main = &p.scripts[p.script("mission_halo", "startup")?].root;
    let wait = main.arg(44)?;
    let either = wait.arg(0)?;
    let both = either.arg(0)?;
    let dead = both.arg(0)?;
    let lt = both.arg(1)?;
    let count = lt.arg(0)?;
    let branch = main.arg(45)?;
    let path = p.script("120_07_path_to_exit", "dormant")?;
    if !wait.builtin("sleep_until")
        || wait.args.len() != 2
        || wait.arg(1)?.short() != Some(1)
        || !either.builtin("or")
        || either.args.len() != 2
        || !both.builtin("and")
        || both.args.len() != 2
        || !dead.builtin("=")
        || dead.arg(0)?.kind != Kind::Global(45)
        || !dead.arg(0)?.named("cin_johnson_dead")
        || dead.arg(1)?.kind != TRUE
        || !lt.builtin("<")
        || lt.arg(1)?.short() != Some(1)
        || !count.builtin("ai_living_count")
        || !count.arg(0)?.named("343_spark_combat")
        || count.arg(0)?.kind != Kind::Literal(0x2000_00da)
        || !branch.builtin("if")
        || !branch.arg(1)?.wakes(path)
    {
        return Err(bad());
    }
    for (e, op) in [(either.arg(1)?, ">="), (branch.arg(0)?, "<=")] {
        if !e.builtin(op) || e.arg(0)?.kind != Kind::Global(43) || e.arg(1)?.short() != Some(7) {
            return Err(bad());
        }
    }
    let exit = &p.scripts[path].root;
    let lock = p.script("120_halo_large_door03_lock", "dormant")?;
    let l = &p.scripts[lock].root;
    if !exit.arg(1)?.builtin("game_save")
        || !exit.arg(6)?.builtin("set")
        || exit.arg(6)?.arg(0)?.kind != Kind::Global(44)
        || exit.arg(6)?.arg(1)?.short() != Some(70)
        || !position(exit.arg(20)?, ROOM, 0.)?
        || !exit.arg(29)?.wakes(lock)
        || !device(exit.arg(30)?, "device_set_position", EXIT, 1.)?
        || !position(l.arg(0)?, EXIT, 1.)?
        || !device(l.arg(1)?, "device_set_power", EXIT, 0.)?
    {
        return Err(bad());
    }
    for (i, door) in [
        (23, ("120_halo_large_door01", 1320)),
        (25, ("120_halo_large_door02", 1328)),
    ] {
        if !device(exit.arg(i)?, "device_set_position_immediate", door, 1.)?
            || !device(exit.arg(i + 1)?, "device_set_power", door, 0.)?
        {
            return Err(bad());
        }
    }
    for (i, name, op, value) in [
        (27, "obj_halo_clear", "objectives_finish_up_to", 1),
        (28, "obj_exit_set", "objectives_show_up_to", 2),
    ] {
        let id = p.script(name, "dormant")?;
        let root = &p.scripts[id].root;
        if !exit.arg(i)?.wakes(id)
            || !sleep(root.arg(0)?, 30)?
            || !root.arg(3)?.builtin(op)
            || !number(root.arg(3)?.arg(0)?, value)
        {
            return Err(bad());
        }
    }
    Ok(count.id)
}

pub(super) fn append<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    actors: &mut Allies,
) -> Result<()> {
    let bad = || invalid("unexpected Halo escape actors");
    let calls = vec![
        (96, Condition::Solo, activation(p)?),
        (218, Condition::Always, dispatch(p)?),
    ];
    // The same source squad also owns the trench start in the later zone.
    // Check both, then retain only the named actor used by this placement.
    let mut members = mission.zone_members(2)?;
    members.extend(
        mission
            .zone_members(4)?
            .into_iter()
            .filter(|m| m.bsp_index == 7),
    );
    let mut rows = read_zone_calls(map, mission, &members, calls, false)?;
    if !rows.groups.is_empty() {
        return Err(bad());
    }
    for (s, (name, role)) in rows.squads.iter_mut().zip([
        ("arbiter_trench", r"objects\characters\dervish\ai\dervish"),
        (
            "343_spark_combat",
            r"objects\characters\monitor\ai\monitor_combat",
        ),
    ]) {
        let [team] = s.fireteams.as_mut_slice() else {
            return Err(bad());
        };
        if s.name != name
            || s.parent != -1
            || s.team != 0
            || team.count != 1
            || team.script != -1
            || !team
                .loadout
                .character
                .as_ref()
                .is_some_and(|c| c.path == role)
            || team.starts.iter().any(|x| x.script != -1)
        {
            return Err(bad());
        }
        if s.index == 96 {
            let [trench, actor] = team.starts.as_slice() else {
                return Err(bad());
            };
            if trench.bsp != 7
                || trench.name != "trench"
                || actor.name != "actor"
                || actor.index != 1
                || actor.bsp != 3
            {
                return Err(bad());
            }
            team.starts.remove(0);
        } else if !matches!(team.starts.as_slice(),[start] if start.bsp==5) {
            return Err(bad());
        }
    }
    actors.squads.extend(rows.squads);
    Ok(())
}
