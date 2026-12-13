//! Factory A's second pair of zone triggers is disabled in mission startup.
//! Only the closer can arm them, in two distinct phases.
use super::*;
use crate::campaign::fields;

/// Factory exit thread and its independent switch watcher.
pub const CLOSER: &str = "faa_entry_door_closer";
/// The two middle switches also operate the second entry gate.
pub const MIDDLE: &str = "factory_a_door_middle";
/// First lakebed encounter.
pub const LAKE: &str = "lakebed_a_start";
/// Source trigger names, shared with the H2 writer.
pub const ROOM: &str = "vol_faa";
/// The player must have cleared the doorway.
pub const EXIT: &str = "vol_tank_room_a_exit";
/// Only players inside this volume get brought forward.
pub const BACKUP: &str = "vol_faa_coop_teleport";
/// Lake A's kill volume is off from startup.
pub const KILL: &str = "kill_all_lakebed_a";
/// First lake encounter volume.
pub const ARRIVAL: &str = "vol_lakebed_a_start";
/// Start loading the lake.
pub const PREPARE: &str = "begin_zone_set:faa_lakea";
/// Finish crossing into the lake.
pub const COMMIT: &str = "zone_set:faa_lakea";

/// Values bound to the source scripts, prior to any H2 slot assignment.
#[derive(Debug)]
pub struct LakeEntry {
    /// Resident members and the two gated volumes.
    pub switch: Switch,
    /// Entry door group datum, with its source salt.
    pub group: u32,
    /// Delay from entering the factory.
    pub grace: i16,
    /// Interval for polling the closed door.
    pub closed_poll: i16,
    /// Interval for detecting the start of preparation.
    pub prepare_poll: i16,
    /// Time between preparing and arming the commit volume.
    pub loading: i16,
    /// Mission dispatch rate.
    pub dispatch_poll: i16,
    /// Lake A's first encounter trigger.
    pub arrival: Wait,
    /// Interval for the live lake door check.
    pub lake_poll: i16,
}

fn real(e: &Expr, value: f32) -> bool {
    e.ty == "real" && e.kind == Kind::Literal(value.to_bits())
}

fn duration(e: &Expr) -> Result<i16> {
    if e.builtin("sleep")
        && let [product] = e.args.as_slice()
        && product.builtin("*")
        && let [rate, seconds] = product.args.as_slice()
        && real(rate, 30.0)
        && seconds.ty == "real"
        && let Kind::Literal(raw) = seconds.kind
    {
        let ticks = f32::from_bits(raw) * 30.0;
        if ticks > 0.0 && ticks == f32::from(ticks as i16) {
            return Ok(ticks as i16);
        }
    }
    Err(invalid("invalid Factory A timer"))
}

fn device(e: &Expr, name: &str, index: usize) -> bool {
    e.opcode == 76
        && e.ty == "device"
        && e.named(name)
        && matches!(e.kind, Kind::Literal(raw) if (raw>>16) as usize==index)
}

fn position(e: &Expr, op: &str, name: &str, index: usize) -> bool {
    e.builtin(op)
        && matches!(e.args.as_slice(), [get,zero] if get.builtin("device_get_position")
        && matches!(get.args.as_slice(), [arg] if device(arg,name,index)) && real(zero,0.0))
}

fn writes(e: &Expr, op: &str, name: &str, index: usize, value: f32) -> bool {
    e.builtin(op) && matches!(e.args.as_slice(), [arg,v] if device(arg,name,index) && real(v,value))
}

fn toggle(e: &Expr, id: u32, enabled: bool) -> bool {
    e.builtin("zone_set_trigger_volume_enable")
        && matches!(e.args.as_slice(), [name,on] if name.kind==Kind::Literal(id)
            && on.ty=="boolean" && matches!(on.kind,Kind::Literal(raw) if raw>>24==u32::from(enabled)))
}

fn volume(e: &Expr, name: &str, index: usize) -> bool {
    e.ty == "trigger_volume"
        && e.named(name)
        && matches!(e.kind, Kind::Literal(raw) if (raw>>16) as usize==index)
}

fn waits(e: &Expr) -> bool {
    e.builtin("sleep_until") && e.args.len() == 1
}

fn players(e: &Expr, name: &str, index: usize) -> bool {
    e.builtin("volume_test_players") && matches!(e.args.as_slice(),[v] if volume(v,name,index))
}

fn factory(p: &Program) -> Result<()> {
    let body = &p.scripts[p.script(FACTORY, "dormant")?].root.args;
    let Some([gate, saves, closer, middle, button, entered, ..]) = body.get(15..) else {
        return Err(invalid("short factory entry script"));
    };
    let test = gate.arg(0)?;
    let seat = test.arg(1)?;
    if !waits(gate)
        || !test.builtin("or")
        || test.args.len() != 2
        || !players(test.arg(0)?, ROOM, 7)
        || !seat.builtin("vehicle_test_seat_list")
        || !matches!(seat.args.as_slice(),[vehicle,gunner,list] if vehicle.builtin("ai_vehicle_get_from_starting_location")
            && matches!(vehicle.args.as_slice(),[driver] if driver.named("intro_hog/driver"))
            && gunner.named("warthog_g") && list.builtin("players") && list.args.is_empty())
        || !saves.wakes(p.script("faa_saves", "dormant")?)
        || !closer.wakes(p.script(CLOSER, "dormant")?)
        || !middle.wakes(p.script(MIDDLE, "dormant")?)
        || !button.wakes(p.script("button_pusher01", "dormant")?)
        || !waits(entered)
        || !players(entered.arg(0)?, ROOM, 7)
    {
        return Err(invalid("different Factory A on-foot wake sequence"));
    }
    let [press, set, _, _] = p.scripts[p.script(MIDDLE, "dormant")?].root.args.as_slice() else {
        return Err(invalid("short Factory A middle script"));
    };
    let either = press.arg(0)?;
    if !waits(press)
        || !either.builtin("or")
        || either.args.len() != 2
        || !position(either.arg(0)?, ">", "factory_a_middle_switch", 69)
        || !position(either.arg(1)?, ">", "factory_a_middle_switch02", 58)
        || !writes(
            set,
            "device_set_position",
            "factory_a_entry02_switch",
            70,
            1.0,
        )
    {
        return Err(invalid("unexpected Factory A middle controls"));
    }
    Ok(())
}

fn teleport<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    call: &Expr,
) -> Result<()> {
    let index = p.script("faa_coop_teleport", "static")?;
    let flags = mission
        .scenario
        .root
        .block("cutscene_flags")
        .ok_or_else(|| invalid("missing Storm flags"))?;
    let body = &p.scripts[index].root.args;
    if call.kind != Kind::Call(index) || body.len() != 5 || !body[0].builtin("print") {
        return Err(invalid("unexpected Factory A teleport helper"));
    }
    for (i, branch) in body[1..].iter().enumerate() {
        let player = Kind::Call(p.script(&format!("player{i}"), "static")?);
        let name = format!("faa_coop_teleport_player{i}");
        let test = branch.arg(0)?;
        let action = branch.arg(1)?;
        let flag = flags
            .get(80 + i)
            .ok_or_else(|| invalid("missing Factory A co-op flag"))?;
        if !branch.builtin("if")
            || branch.args.len() != 2
            || !test.builtin("volume_test_object")
            || !matches!(test.args.as_slice(),[v,who] if volume(v,BACKUP,151) && who.kind==player)
            || !action.builtin("object_teleport")
            || !matches!(action.args.as_slice(),[who,target] if who.kind==player && target.named(&name)
                && matches!(target.kind,Kind::Literal(raw) if (raw>>16) as usize==80+i))
            || map.string_id(fields(flag).u32("name")?) != Some(name.as_str())
        {
            return Err(invalid("unexpected Factory A backup player or destination"));
        }
    }
    Ok(())
}

/// Read the entrance gates of Lake A for the direct insertion.
pub fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    opening: &FactoryA,
) -> Result<LakeEntry> {
    let switch = p
        .mission_route(map, mission)?
        .automatic_switch(mission, 1, 2)?;
    let startup = &p.scripts[p.script(MISSION, "startup")?].root.args;
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing Storm volumes"))?;
    if mission.zones[2].name != "faa_lakea"
        || switch.from_mask != 3
        || switch.to_mask != 6
        || switch.prepare.len() != 1
        || switch.commit.len() != 1
    {
        return Err(invalid("unexpected Factory A lake switch"));
    }
    let begin = &switch.prepare[0];
    let commit = &switch.commit[0];
    for (index, name) in [
        (7, ROOM),
        (12, EXIT),
        (151, BACKUP),
        (144, KILL),
        (begin.volume, PREPARE),
        (commit.volume, COMMIT),
    ] {
        if volumes
            .get(index)
            .and_then(|row| row.int("name"))
            .and_then(|id| map.string_id(id as u32))
            != Some(name)
        {
            return Err(invalid(format!("missing Factory A volume {name}")));
        }
    }
    for v in [begin, commit] {
        let mut settings = startup.iter().filter(|e| {
            e.builtin("zone_set_trigger_volume_enable")
                && e.args
                    .first()
                    .is_some_and(|a| a.kind == Kind::Literal(v.name_id))
        });
        if v.teleport_vehicles
            || !settings.next().is_some_and(|e| toggle(e, v.name_id, false))
            || settings.next().is_some()
        {
            return Err(invalid("Factory A trigger must start disabled"));
        }
    }
    if !startup.iter().any(|e| {
        e.builtin("kill_volume_disable") && matches!(e.args.as_slice(),[v] if volume(v,KILL,144))
    }) {
        return Err(invalid("missing lake kill-volume disable"));
    }
    factory(p)?;
    let [
        lead,
        _,
        exit,
        unlock,
        close,
        shut,
        enable,
        backup,
        pending,
        timer,
        arm,
        power,
        _,
    ] = p.scripts[p.script(CLOSER, "dormant")?].root.args.as_slice()
    else {
        return Err(invalid("unexpected Factory A closer"));
    };
    let Kind::Literal(group) = unlock.arg(0)?.kind else {
        return Err(invalid("missing Factory A group"));
    };
    let state = pending.arg(0)?;
    if !waits(exit)
        || !players(exit.arg(0)?, EXIT, 12)
        || !unlock.builtin("device_group_change_only_once_more_set")
        || !unlock.arg(0)?.named("faa_entry_buttons")
        || group as u16 != 4
        || !matches!(unlock.args.as_slice(),[_,off] if off.ty=="boolean" && matches!(off.kind,Kind::Literal(raw) if raw>>24==0))
        || !writes(close, "device_set_position", DOOR, opening.door, 0.0)
        || !position(shut.arg(0)?, "<=", DOOR, opening.door)
        || !toggle(enable, begin.name_id, true)
        || !state.builtin("=")
        || !matches!(state.args.as_slice(),[zone,value] if zone.builtin("current_zone_set_fully_active") && zone.args.is_empty() && value.kind==Kind::Literal(u32::MAX))
        || !toggle(arm, commit.name_id, true)
        || !writes(power, "device_set_power", "lakebed_a_entry_switch", 53, 1.0)
    {
        return Err(invalid("different Factory A closure or loading gates"));
    }
    teleport(map, mission, p, backup)?;
    let lake = p.script(LAKE, "dormant")?;
    let i = startup
        .iter()
        .position(|e| e.builtin("if") && e.args.get(1).is_some_and(|w| w.wakes(lake)))
        .ok_or_else(|| invalid("no lake dispatch"))?;
    let gate = &startup[i
        .checked_sub(1)
        .ok_or_else(|| invalid("missing lake wait"))?];
    let ready = gate.arg(0)?;
    let zone = ready.arg(0)?;
    let index = ready.arg(1)?;
    let check = startup[i].arg(0)?;
    if !ready.builtin("or")
        || ready.args.len() != 2
        || !zone.builtin("=")
        || !zone.arg(0)?.builtin("current_zone_set_fully_active")
        || zone.arg(1)?.kind != Kind::Literal(2)
        || !index.builtin(">=")
        || !index.arg(0)?.named(INDEX)
        || index.arg(1)?.short() != Some(3)
        || !check.builtin("<=")
        || check.arg(0)?.kind != index.arg(0)?.kind
        || check.arg(1)?.short() != Some(3)
    {
        return Err(invalid("unexpected lake insertion dispatch"));
    }
    let body = &p.scripts[lake].root.args;
    let Some([enter, _, cleanup, _, _, _, door, _, disable, stop, ..]) = body.get(6..) else {
        return Err(invalid("short lake entry"));
    };
    if !cleanup.wakes(p.script("factory_a_cleanup", "dormant")?)
        || !position(door.arg(0)?, ">", "lakebed_a_entry_door", 50)
        || !toggle(disable, begin.name_id, false)
        || !toggle(stop, commit.name_id, false)
    {
        return Err(invalid("unexpected lake gate"));
    }
    Ok(LakeEntry {
        group,
        grace: duration(lead)?,
        closed_poll: poll(shut)?,
        prepare_poll: poll(pending)?,
        loading: duration(timer)?,
        dispatch_poll: poll(gate)?,
        arrival: wait(map, volumes, enter, ARRIVAL)?,
        lake_poll: poll(door)?,
        switch,
    })
}
