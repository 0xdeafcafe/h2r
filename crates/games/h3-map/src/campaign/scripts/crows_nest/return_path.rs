//! The two independent return gates after Hangar A. The outgoing zone
//! triggers start disabled. The mission also needs a player in the
//! return box and the completion flag written by the Phantom battle.
use super::*;
use crate::campaign::Struct;
use crate::campaign::scripts::{MissionRoute, ZoneAction};

const ATTACK: &str = "020_04_covenant_phantom_attack";
const RETURN: &str = "020_05_loop01_return";

/// Source bindings through the first return checkpoint. These do not
/// authorize an automatic switch or imply that the battle has finished.
#[derive(Debug)]
pub struct ReturnPath {
    /// The automatic switch into `020_00_01_return`, its triggers enabled by the Phantom battle.
    pub switch: Switch,
    /// Index of the `hangar_a_done` boolean in the script globals.
    pub done_global: usize,
    /// The mission's wait on `loop01_return_start_trig` once `hangar_a_done` is set.
    pub start: Wait,
    /// Value `020_05_loop01_return` assigns to `base_obj_control`.
    pub control: i16,
    /// The wait on `cortana_exit_run_trig`.
    pub exit: Wait,
    /// Ticks the return sleeps after the exit wait.
    pub delay: i16,
    /// The wait on `cave_a_hwy_marines00_trig` before the return checkpoint.
    pub marines: Wait,
}

fn boolean(e: &Expr, value: bool) -> bool {
    e.ty == "boolean" && matches!(e.kind, Kind::Literal(v) if v >> 24 == u32::from(value))
}

fn assignment(p: &Program, e: &Expr, name: &str) -> Result<usize> {
    if e.builtin("set")
        && let [target, value] = e.args.as_slice()
        && let Kind::Global(i) = target.kind
        && target.named(name)
        && target.ty == "boolean"
        && boolean(value, true)
        && p.globals
            .get(i)
            .is_some_and(|g| g.name == name && boolean(&g.root, false))
        && p.scripts
            .iter()
            .flat_map(|s| s.root.walk())
            .filter(|n| n.builtin("set") && n.args.first().is_some_and(|a| a.kind == target.kind))
            .map(|n| n.id)
            .eq([e.id])
    {
        return Ok(i);
    }
    Err(invalid(format!("expected one Crow's Nest writer of {name}")))
}

fn fewer(e: &Expr, name: &str, group: u32, limit: i16) -> bool {
    e.builtin("<")
        && matches!(e.args.as_slice(), [count, n] if n.short() == Some(limit) && count.builtin("ai_living_count")
            && matches!(count.args.as_slice(), [ai] if ai.ty == "ai" && ai.named(name)
                && ai.kind == Kind::Literal(0x4000_0000 | group)))
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    route: &MissionRoute<'_>,
    volumes: &[Struct],
    global: usize,
    door: usize,
) -> Result<ReturnPath> {
    let bad = || invalid("unexpected Crow's Nest Hangar A return");
    let switch = route.automatic_switch(mission, 2, 3)?;
    let ([prepare], [commit]) = (switch.prepare.as_slice(), switch.commit.as_slice()) else {
        return Err(bad());
    };
    let attack = p.script(ATTACK, "dormant")?;
    let management = p.script("object_management", "dormant")?;
    let battle = &p.scripts[attack].root.args;
    let setup = &p.scripts[management].root.args;
    let startup = &p.scripts[p.script(MISSION, "startup")?].root.args;
    let hangar = &p.scripts[p.script(HANGAR, "dormant")?].root.args;
    if mission.zones[3].name != "020_00_01_return"
        || (switch.from_mask, switch.to_mask, prepare.volume, commit.volume) != (0x106, 0x103, 195, 196)
        || prepare.teleport_vehicles
        || commit.teleport_vehicles
        || !startup.get(30).is_some_and(|e| e.wakes(management))
        || !hangar.get(27).is_some_and(|e| e.wakes(attack))
        || battle.len() < 47
        || setup.len() < 8
    {
        return Err(bad());
    }
    for (volume, off, on) in [(prepare, 7, 43), (commit, 6, 44)] {
        let only_enable = route.zones.iter().filter_map(|(site, action)| {
            matches!(action, ZoneAction::Enable {name_id, enabled: true} if *name_id == volume.name_id)
                .then_some((site.script, site.call.id))
        });
        if !only_enable.eq([(attack, battle[on].id)])
            || !setup[off].builtin("zone_set_trigger_volume_enable")
            || !matches!(setup[off].args.as_slice(), [id, value] if id.kind == Kind::Literal(volume.name_id)
                && boolean(value, false))
        {
            return Err(bad());
        }
    }

    // A zero count in an empty export cannot complete the encounter. Only
    // the second Phantom's command script writes covenant_losing.
    let path = p.script("020_04_phantom02path", "command_script")?;
    let flight = &p.scripts[path].root.args;
    let losing = assignment(p, flight.get(18).ok_or_else(bad)?, "covenant_losing")?;
    let done_global = assignment(p, &battle[45], "hangar_a_done")?;
    let third = p.script("020_04_phantom03path", "command_script")?;
    let ready = battle[19].arg(0)?;
    let Kind::Global(ready_index) = ready.kind else {
        return Err(bad());
    };
    let signal = |e: &Expr, value| {
        e.builtin("set")
            && matches!(e.args.as_slice(), [g, n]
        if g.kind == ready.kind && boolean(n, value))
    };
    let ready_wait = |e: &Expr| e.builtin("sleep_until") && matches!(e.args.as_slice(), [g] if g.kind == ready.kind);
    let departure = |e: &Expr| {
        e.builtin("cs_fly_to_and_face")
            && matches!(e.args.as_slice(), [to, face] if to.named("hangar_a_phantom_path_b/p0")
            && face.named("hangar_a_phantom_path_b/p3"))
    };
    if !ready.named("phantom_ready")
        || !p.globals.get(ready_index).is_some_and(|g| boolean(&g.root, false))
        || !ready_wait(&battle[19])
        || !signal(&battle[20], false)
        || !battle[22].builtin("sleep_until")
        || !matches!(battle[22].args.as_slice(), [either, poll] if either.builtin("or") && poll.short() == Some(5)
            && matches!(either.args.as_slice(), [assault, pos] if fewer(assault, "hangar_a_cov_assaulting", 0, 1)
                && pos.builtin(">") && matches!(pos.args.as_slice(), [var, n] if var.named(POSITION) && n.short() == Some(1))))
        || !ready_wait(&battle[29])
        || !signal(&battle[33], false)
        || !departure(&flight[16])
        || !signal(&flight[17], true)
    {
        return Err(bad());
    }
    let extra = battle[40].arg(1)?;
    let last = &p.scripts[third].root.args;
    if !extra.builtin("begin")
        || extra.args.len() != 6
        || !signal(&extra.args[0], false)
        || !extra.args[1].builtin("ai_place")
        || !extra.args[1].arg(0)?.named("hangar_a_cov_phantom03")
        || !extra.args[3].builtin("cs_run_command_script")
        || !matches!(extra.args[3].args.as_slice(), [pilot, script] if pilot.named("hangar_a_cov_phantom03/pilot")
            && script.kind == Kind::Script(third))
        || !ready_wait(&extra.args[5])
        || last.len() < 23
        || !departure(&last[21])
        || !signal(&last[22], true)
    {
        return Err(bad());
    }
    if !battle[34].builtin("sleep_until")
        || !matches!(battle[34].args.as_slice(), [test, poll] if fewer(test, "hangar_a_cov_reinforcements", 4, 6)
            && poll.short() == Some(5))
        || !battle[35].builtin("cs_run_command_script")
        || !matches!(battle[35].args.as_slice(), [pilot, script] if pilot.named("hangar_a_cov_phantom02/pilot")
            && script.kind == Kind::Script(path))
        || !battle[37].builtin("sleep_until")
        || !matches!(battle[37].args.as_slice(), [both] if both.builtin("and")
            && matches!(both.args.as_slice(), [count, flag] if fewer(count, "hangar_a_cov", 2, 4)
                && flag.kind == Kind::Global(losing)))
        || !save(&battle[38])
        || !battle[39].builtin("set")
        || !matches!(battle[39].args.as_slice(), [var, n] if var.named(POSITION) && n.short() == Some(4))
        || !battle[40].builtin("if")
        || !matches!(battle[40].args.as_slice(), [hard, _] if hard.builtin(">=")
            && matches!(hard.args.as_slice(), [get, difficulty] if get.builtin("game_difficulty_get_real")
                && difficulty.named("heroic") && matches!(difficulty.kind, Kind::Literal(n) if n >> 16 == 2)))
        || !battle[41].builtin("sleep_until")
        || !matches!(battle[41].args.as_slice(), [count] if fewer(count, "hangar_a_cov", 2, 1))
        || !battle[46].builtin("device_set_position")
        || !matches!(battle[46].args.as_slice(), [target, n] if target.named(HALL_DOOR)
            && matches!(target.kind, Kind::Literal(raw) if (raw >> 16) as usize == door)
            && n.ty == "real" && n.kind == Kind::Literal(1.0f32.to_bits()))
    {
        return Err(bad());
    }

    let script = p.script(RETURN, "dormant")?;
    let [gate, wake] = startup.get(40..42).ok_or_else(bad)? else {
        return Err(bad());
    };
    let either = gate.arg(0)?;
    let both = either.arg(0)?;
    let done = both.arg(1)?;
    let compare = |e: &Expr, op: &str| {
        e.builtin(op) && matches!(e.args.as_slice(), [var, n] if var.named(INSERTION_INDEX) && n.short() == Some(5))
    };
    if !either.builtin("or")
        || either.args.len() != 2
        || !compare(either.arg(1)?, ">=")
        || !both.builtin("and")
        || both.args.len() != 2
        || !done.builtin("=")
        || !matches!(done.args.as_slice(), [var, val] if var.kind == Kind::Global(done_global) && boolean(val, true))
        || !wake.builtin("if")
        || !matches!(wake.args.as_slice(), [guard, action] if compare(guard, "<=") && action.wakes(script))
    {
        return Err(bad());
    }
    let start = player_wait(map, volumes, gate, both.arg(0)?, "loop01_return_start_trig")?;
    let body = &p.scripts[script].root.args;
    if body.len() < 12 || !body[0].builtin("data_mine_set_mission_segment") || !save(&body[11]) {
        return Err(bad());
    }
    let control = control(&body[1], global)?;
    let exit = wait(map, volumes, &body[5], "cortana_exit_run_trig")?;
    let delay = sleep(&body[8])?;
    let marines = wait(map, volumes, &body[10], "cave_a_hwy_marines00_trig")?;
    if (start.interval, control, exit.interval, delay, marines.interval) != (1, 50, 5, 1, 5) {
        return Err(bad());
    }
    Ok(ReturnPath {
        switch,
        done_global,
        start,
        control,
        exit,
        delay,
        marines,
    })
}
