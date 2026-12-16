//! Waterfront residency is automatic. The mission's separate flight thread
//! needs the *driver* of one of four specific Hornets and a player volume.
//! Keep these bindings distinct from a player's current collision slot.
use super::*;
use crate::campaign::{
    reference,
    squads::{self, Allies, CommandPoint, Condition, tower::FLAG},
};

fn bad() -> Error {
    invalid("unexpected Covenant Hornet flight binding")
}

fn active(expr: &Expr, zone: usize) -> bool {
    expr.builtin("=")
        && matches!(expr.args.as_slice(), [get, id]
            if get.builtin("current_zone_set_fully_active") && get.args.is_empty()
                && id.kind == Kind::Literal(zone as u32))
}

fn point(m: &Mission, arg: &Expr, name: &str, bsp: i64) -> Result<CommandPoint> {
    let Some((set, point)) = name.split_once('/') else {
        return Err(bad());
    };
    let Kind::Literal(v) = arg.kind else {
        return Err(bad());
    };
    let [data] = fields(&m.scenario.root).block("scripting_data")? else {
        return Err(bad());
    };
    let section = fields(data)
        .block("point_sets")?
        .get((v >> 16) as usize)
        .ok_or_else(bad)?;
    let row = fields(section)
        .block("points")?
        .get(v as u16 as usize)
        .ok_or_else(bad)?;
    if arg.ty != "point_reference"
        || !arg.named(name)
        || section.text("name").as_deref() != Some(set)
        || row.text("name").as_deref() != Some(point)
        || row.int("bsp_index") != Some(bsp)
        || row.int("reference_frame_index") != Some(-1)
        || !row
            .floats("position")
            .is_some_and(|v| v.len() == 3 && v.iter().all(|n| n.is_finite()))
    {
        return Err(bad());
    }
    let facing: [f32; 2] = row
        .floats("facing_direction")
        .and_then(|v| v.try_into().ok())
        .ok_or_else(bad)?;
    if !facing.iter().all(|x| x.is_finite()) {
        return Err(bad());
    }
    Ok(CommandPoint {
        name: point.into(),
        position: row
            .floats("position")
            .and_then(|v| v.try_into().ok())
            .ok_or_else(bad)?,
        facing,
    })
}

fn driver_check<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    test: &Expr,
    place: &Expr,
    name: &str,
    piloted: bool,
) -> Result<(u32, TagId)> {
    let [vehicle, label, players] = test.args.as_slice() else {
        return Err(bad());
    };
    let who = vehicle.arg(0)?;
    let Kind::Literal(raw) = who.kind else {
        return Err(bad());
    };
    let index = (raw >> 16) & 0x7fff;
    let sc = fields(&m.scenario.root);
    let squad = sc.block("squads")?.get(index as usize).ok_or_else(bad)?;
    let [team] = fields(squad).block("fire_teams")? else {
        return Err(bad());
    };
    let [start] = fields(team).block("starting_locations")? else {
        return Err(bad());
    };
    let palette = fields(team).int("vehicle_type_index")? as usize;
    let unit = reference(
        map,
        sc.block("vehicle_palette")?.get(palette).ok_or_else(bad)?,
        "vehicle",
        "vehi",
    )?;
    let Kind::Literal(seat) = label.kind else {
        return Err(bad());
    };
    if !test.builtin("vehicle_test_seat_list")
        || !vehicle.builtin("ai_vehicle_get_from_starting_location")
        || vehicle.args.len() != 1
        || who.ty != "ai"
        || !who.named(&format!("{name}/driver01"))
        || raw != (0x8000_0000 | index << 16)
        || !label.named("hornet_d")
        || label.ty != "string_id"
        || map.string_id(seat) != Some("hornet_d")
        || !players.builtin("players")
        || !players.args.is_empty()
        || !place.builtin("ai_place")
        || !matches!(place.args.as_slice(), [s] if s.named(name) && s.kind == Kind::Literal(0x2000_0000 | index))
        || squad.text("name").as_deref() != Some(name)
        || squad.int("flags") != Some(0)
        || team.int("normal_difficulty_count") != Some(1)
        || map.string_id(fields(start).u32("name")?) != Some("driver01")
        || start.int("bsp_index") != Some(0)
        || start.int("reference_frame_index") != Some(-1)
        || start.int("vehicle_type_index") != Some(-1)
        || start.enum_name("seat_type") != Some(if piloted { "driver" } else { "no_driver" })
        || map.tag_name(unit) != Some(r"objects\vehicles\hornet\hornet")
    {
        return Err(bad());
    }
    Ok((raw, unit))
}

fn reserve(m: &Mission, action: &Expr, unit: TagId) -> Result<()> {
    let [_, seat, on] = action.args.as_slice() else {
        return Err(bad());
    };
    let Kind::Literal(v) = seat.kind else {
        return Err(bad());
    };
    let masks = fields(&m.scenario.root).block("unit_seats_mapping")?;
    let mask = fields(masks.get(v as u16 as usize).ok_or_else(bad)?);
    if !action.builtin("ai_vehicle_reserve_seat")
        || !seat.named("hornet_d")
        || seat.ty != "unit_seat_mapping"
        || v >> 16 != 1
        || mask.u32("unit")? != unit.0
        || mask.u32("seats")? != 1
        || mask.u32("seats_2")? != 0
        || !matches!(on.kind,Kind::Literal(n) if n>>24==1)
    {
        return Err(bad());
    }
    Ok(())
}

fn validate_pickup<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    spawn: &Expr,
    gate: &Expr,
) -> Result<[Vec<CommandPoint>; 2]> {
    let mut points = [Vec::new(), Vec::new()];
    let sc = fields(&m.scenario.root);
    let volumes = sc.block("trigger_volumes")?;
    let seats = gate.arg(0)?;
    if !gate.builtin("sleep_until")
        || gate.args.len() != 1
        || !seats.builtin("or")
        || seats.args.len() != 4
    {
        return Err(bad());
    }
    for (i, name) in AIRCRAFT.into_iter().take(4).enumerate() {
        if i >= 2 {
            let branch = spawn.arg(33 + i)?;
            let cond = branch.arg(0)?;
            let actions = branch.arg(1)?;
            let res = actions.arg(1)?;
            let (raw, unit) = driver_check(map, m, seats.arg(i)?, actions.arg(0)?, name, false)?;
            if !branch.builtin("if")
                || branch.args.len() != 2
                || !cond.builtin(if i == 2 { ">=" } else { "=" })
                || !cond.arg(0)?.builtin("game_coop_player_count")
                || cond.arg(1)?.kind != Kind::Literal((i + 1) as u32)
                || !actions.builtin("begin")
                || actions.args.len() != 2
                || !res.arg(0)?.builtin("ai_vehicle_get_from_starting_location")
                || res.arg(0)?.arg(0)?.kind != Kind::Literal(raw)
            {
                return Err(bad());
            }
            reserve(m, res, unit)?;
            continue;
        }
        let (raw, unit) = driver_check(map, m, seats.arg(i)?, spawn.arg(i)?, name, true)?;
        let run = spawn.arg(2 + i)?;
        let suffix = ["a", "b"][i];
        let cmd = p.script(
            &format!("cell_b_hornet01{suffix}_init_cs"),
            "command_script",
        )?;
        let body = &p.scripts[cmd].root;
        let wait = body.arg(1)?;
        let either = wait.arg(0)?;
        let alt = either.arg(1)?;
        let by = body.arg(2)?;
        let face = body.arg(3)?;
        let land = body.arg(4)?;
        let unload = body.arg(7)?;
        let own = |e: &Expr| {
            e.builtin("ai_vehicle_get")
                && matches!(e.args.as_slice(),[actor] if actor.named("ai_current_actor") && matches!(actor.kind,Kind::External(_)))
        };
        if !run.builtin("cs_run_command_script")
            || run.arg(0)?.kind != Kind::Literal(raw)
            || run.arg(1)?.kind != Kind::Script(cmd)
            || !either.builtin("or")
            || either.args.len() != 2
            || !alt.builtin("=")
            || !alt.arg(0)?.builtin("game_insertion_point_get")
            || alt.arg(1)?.short() != Some(1)
            || player_wait(map, volumes, wait, either.arg(0)?, "vol_cell_b_start")?.interval != 5
            || !by.builtin("cs_fly_by")
            || by.arg(1)?.kind != Kind::Literal(4f32.to_bits())
            || !face.builtin("cs_face")
            || !matches!(face.arg(0)?.kind,Kind::Literal(n) if n>>24==1)
            || !land.builtin("cs_fly_to")
            || land.arg(1)?.kind != Kind::Literal(1f32.to_bits())
            || !body.arg(5)?.builtin("sleep")
            || body.arg(5)?.arg(0)?.short() != Some(30)
            || !own(body.arg(6)?.arg(0)?)
            || !unload.builtin("vehicle_unload")
            || !own(unload.arg(0)?)
            || unload.arg(1)?.kind != Kind::Literal(u32::MAX)
        {
            return Err(bad());
        }
        reserve(m, body.arg(6)?, unit)?;
        points[0].push(point(
            m,
            by.arg(0)?,
            &format!("beach_pts/hornet01{suffix}b"),
            0,
        )?);
        let target = point(m, face.arg(1)?, "cell_b_pts/pelican01", 1)?;
        if i == 0 {
            points[1].push(target);
        }
        points[0].push(point(
            m,
            land.arg(0)?,
            &format!("beach_pts/hornet01{suffix}a"),
            0,
        )?);
    }
    Ok(points)
}

/// The beach is reactivated by locka02_start. The subsequent change comes
/// from that *same* zone, never from the top of the tower.
pub(super) fn waterfront<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    route: &MissionRoute<'_>,
    flag: usize,
) -> Result<Switch> {
    let flight = route.automatic_switch(m, zone(m, "set_beach")?, zone(m, "set_waterfront")?)?;
    let ([prepare], [commit]) = (flight.prepare.as_slice(), flight.commit.as_slice()) else {
        return Err(bad());
    };
    let rows = fields(&m.scenario.root).block("zone_set_switch_trigger_volumes")?;
    for (entry, name, vehicle) in [
        (prepare, "begin_zone_set:set_waterfront:*", true),
        (commit, "zone_set:set_waterfront", false),
    ] {
        if map.string_id(entry.name_id) != Some(name)
            || entry.teleport_vehicles != vehicle
            || fields(rows.get(entry.row).ok_or_else(bad)?).int("flags")? != i64::from(vehicle)
            || route
                .zones
                .iter()
                .any(|(_, a)| matches!(a,ZoneAction::Enable{name_id,..} if *name_id==entry.name_id))
        {
            return Err(invalid("unexpected waterfront trigger or vehicle flag"));
        }
    }
    let main = &p.scripts[p.script("mission_citadel", "startup")?].root.args;
    let index = control(p, "g_insertion_index")?;
    let tower = p.script("locka_start", "dormant")?;
    let b = p.script("cellb_start", "dormant")?;
    let c = p.script("cellc_start", "dormant")?;
    let (wake, generator) = dispatch(main, index, tower, b, 6)?;
    let (next, arrival) = dispatch(main, index, b, c, 7)?;
    let upper = &p.scripts[p.script("locka02_start", "dormant")?].root;
    let air = p.script("spawn_air_forces", "dormant")?;
    let body = &p.scripts[b].root;
    let volumes = fields(&m.scenario.root).block("trigger_volumes")?;
    let wait = body.arg(20)?;
    let enter = body.arg(30)?;
    if (
        flight.from,
        flight.to,
        flight.retained(),
        flight.added(),
        flight.removed(),
    ) != (2, 5, 3, 32, 4)
        || wake.arg(1)?.short() != Some(1)
        || !generator.named(FLAG)
        || generator.kind != Kind::Global(flag)
        || next.arg(1)?.short() != Some(1)
        || !active(arrival, flight.to)
        || !active(upper.arg(62)?.arg(0)?, flight.from)
        || !upper.arg(67)?.builtin("sleep")
        || upper.arg(67)?.arg(0)?.short() != Some(1)
        || !upper.arg(68)?.wakes(air)
        || player_wait(map, volumes, wait, wait.arg(0)?, "vol_cell_b_objectives")?.interval != 5
        || !enter.builtin("sleep_until")
        || enter.args.len() != 2
        || enter.arg(1)?.short() != Some(1)
        || !active(enter.arg(0)?, flight.to)
    {
        return Err(bad());
    }
    validate_pickup(map, m, p, &p.scripts[air].root, body.arg(0)?)?;
    Ok(flight)
}

/// Driver-predicate order followed by the solo-only escort. The escort
/// never satisfies the player's seat predicate.
pub const AIRCRAFT: [&str; 5] = [
    "cell_b_hornets01a",
    "cell_b_hornets01b",
    "cell_b_hornets_3player",
    "cell_b_hornets_4player",
    "cell_b_hornets02",
];

/// Each command is bound by script index and by name.
pub const COMMANDS: [&str; 4] = [
    "cell_b_hornet01a_init_cs",
    "cell_b_hornet01b_init_cs",
    "cell_b_hornet_init_cs",
    "abort",
];

/// Only the beach pickup and its return-to-seat orders. No generic squad
/// placement pass may start these aircraft outside their original branches.
pub struct Hornets<'a> {
    /// Two piloted craft, two driverless co-op starts and the solo escort.
    pub actors: Allies,
    /// In command order. The second set contains the shared facing target.
    pub points: [Vec<CommandPoint>; 2],
    /// The validated source statement lists for the three dormant scripts.
    pub spawn: &'a Expr,
    /// Validated source statement list for the aircraft flight script.
    pub flight: &'a Expr,
    /// Validated source statement list for the return-to-seat script.
    pub load: &'a Expr,
    /// Pilot approaches, escort hold and its release.
    pub commands: [&'a Expr; 4],
}

fn cooperative(e: &Expr, expected: bool) -> bool {
    e.builtin("if")
        && matches!(e.args.as_slice(), [cond,_]
        if cond.builtin("=") && matches!(cond.args.as_slice(), [coop,value]
            if coop.builtin("game_is_cooperative") && coop.args.is_empty()
            && matches!(value.kind,Kind::Literal(v) if v>>24==u32::from(expected))))
}

/// Validate the source start graph, command scripts and release conditions
/// before exposing any bindings to the scenario writer.
pub fn read_hornets<'a, R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &'a Program,
) -> Result<Hornets<'a>> {
    if map.header().name != "100_citadel" {
        return Err(bad());
    }
    let dormant =
        |name: &str| -> Result<&'a Expr> { Ok(&p.scripts[p.script(name, "dormant")?].root) };
    let spawn = dormant("spawn_air_forces")?;
    let flight = dormant("cellb_start")?;
    let load = dormant("cell_b_hornet_loadup")?;
    let points = validate_pickup(map, m, p, spawn, flight.arg(0)?)?;
    let commands = COMMANDS
        .map(|name| p.script(name, "command_script"))
        .into_iter()
        .collect::<Result<Vec<_>>>()?;
    let solo = spawn.arg(4)?;
    let escort = solo.arg(1)?;
    let release = flight.arg(29)?;
    let coop = load.arg(5)?;
    let shared = coop.arg(1)?;
    let volume = shared.arg(0)?;
    let body = load.arg(1)?.arg(1)?;
    let sleep = |e: &Expr, ticks: i16| {
        e.builtin("sleep") && matches!(e.args.as_slice(),[t] if t.short()==Some(ticks))
    };
    if !cooperative(solo, false)
        || !escort.builtin("begin")
        || !escort.arg(2)?.builtin("cs_run_command_script")
        || escort.arg(2)?.arg(1)?.kind != Kind::Script(commands[2])
        || !flight
            .arg(10)?
            .wakes(p.script("cell_b_hornet_loadup", "dormant")?)
        || !release.builtin("cs_run_command_script")
        || release.arg(1)?.kind != Kind::Script(commands[3])
        || !cooperative(flight.arg(38)?, false)
        || !flight.arg(38)?.arg(1)?.builtin("game_save")
        || !cooperative(flight.arg(39)?, true)
        || !sleep(load.arg(0)?, 90)
        || !cooperative(load.arg(1)?, false)
        || !body.builtin("begin")
        || body.args.len() != 7
        || load.args.len() != 12
        || !sleep(body.arg(3)?, 1)
        || !sleep(load.arg(2)?, 1)
        || !sleep(load.arg(4)?, 1)
        || !cooperative(coop, true)
        || !shared.builtin("sleep_until")
        || shared.arg(1)?.short() != Some(5)
        || !volume.builtin("volume_test_players_all")
        || volume.arg(0)?.kind != flight.arg(20)?.arg(0)?.arg(0)?.kind
        || !sleep(load.arg(9)?, 1)
    {
        return Err(invalid("unexpected Hornet pickup or pilot release"));
    }
    for i in [5, 10, 21, 26] {
        if !sleep(spawn.arg(i)?, 1) {
            return Err(bad());
        }
    }
    let mut calls = Vec::new();
    for (i, place) in [
        spawn.arg(0)?,
        spawn.arg(1)?,
        spawn.arg(35)?.arg(1)?.arg(0)?,
        spawn.arg(36)?.arg(1)?.arg(0)?,
        escort.arg(0)?,
    ]
    .into_iter()
    .enumerate()
    {
        let operand = place.arg(0)?;
        let Kind::Literal(raw) = operand.kind else {
            return Err(bad());
        };
        if !place.builtin("ai_place") || raw >> 16 != 0x2000 || !operand.named(AIRCRAFT[i]) {
            return Err(bad());
        }
        // The enclosing player-count branches are lowered as trees, so
        // each selected ai_place is unconditional within its own begin.
        calls.push((raw as u16 as usize, Condition::Always, place.id));
    }
    let actors = squads::read_zone_calls(map, m, &m.zone_members(2)?, calls, false)?;
    for (i, s) in actors.squads.iter().enumerate() {
        let [team] = s.fireteams.as_slice() else {
            return Err(bad());
        };
        let [driver] = team.starts.as_slice() else {
            return Err(bad());
        };
        let character = if i == 4 {
            r"objects\characters\marine\ai\marine"
        } else {
            r"objects\characters\marine\ai\marine_pilot"
        };
        if s.name != AIRCRAFT[i]
            || s.team != 0
            || s.flags != 0
            || s.task != -1
            || s.objective != 0
            || team.count != 1
            || team.loadout.vehicle.as_ref().map(|v| v.path.as_str())
                != Some(r"objects\vehicles\hornet\hornet")
            || team.loadout.character.as_ref().map(|v| v.path.as_str()) != Some(character)
            || driver.loadout.character.as_ref().map(|x| x.path.as_str())
                != (i == 4).then_some(r"objects\characters\marine\ai\marine_pilot")
            || driver.loadout.vehicle.is_some()
            || driver.name != "driver01"
            || driver.bsp != 0
            || driver.seat != [3, 3, 6, 6, 0][i]
        {
            return Err(invalid(format!("unexpected Hornet crew for {}", s.name)));
        }
        let start = Kind::Literal(0x8000_0000 | (s.index as u32) << 16);
        if i == 4 {
            if escort.arg(2)?.arg(0)?.kind != start
                || release.arg(0)?.kind != Kind::Literal(0x2000_0000 | s.index as u32)
            {
                return Err(bad());
            }
        } else if i < 2 {
            let cmd = &p.scripts[commands[i]].root;
            let taken = cmd.arg(8)?;
            let tests = taken.arg(0)?;
            if !cmd.arg(0)?.builtin("cs_enable_pathfinding_failsafe")
                || !taken.builtin("sleep_until")
                || !tests.builtin("or")
                || tests.args.len() != 2
                || !sleep(cmd.arg(9)?, [30, 60][i])
            {
                return Err(bad());
            }
            for j in 0..2 {
                driver_check(map, m, tests.arg(j)?, spawn.arg(j)?, AIRCRAFT[j], true)?;
            }
            for order in [body.arg(i + 4)?, load.arg(i + 10)?] {
                if !order.builtin("ai_vehicle_enter")
                    || order.arg(0)?.kind != start
                    || order.arg(1)?.arg(0)?.kind != start
                    || !order.arg(2)?.named("hornet_d")
                    || order.arg(2)?.kind != cmd.arg(6)?.arg(1)?.kind
                {
                    return Err(invalid("unexpected Hornet reboarding order"));
                }
            }
        }
    }
    Ok(Hornets {
        actors,
        points,
        spawn,
        flight,
        load,
        commands: std::array::from_fn(|i| &p.scripts[commands[i]].root),
    })
}
