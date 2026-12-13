//! Waterfront residency is automatic. The mission's separate flight thread
//! needs the *driver* of one of four specific Hornets and a player volume.
//! Keep these bindings distinct from a player's current collision slot.
use super::*;
use crate::campaign::{reference, squads::tower::FLAG};

fn bad() -> Error {
    invalid("unexpected Covenant Hornet flight binding")
}

fn active(expr: &Expr, zone: usize) -> bool {
    expr.builtin("=")
        && matches!(expr.args.as_slice(), [get, id]
            if get.builtin("current_zone_set_fully_active") && get.args.is_empty()
                && id.kind == Kind::Literal(zone as u32))
}

fn point(m: &Mission, arg: &Expr, name: &str, bsp: i64) -> Result<()> {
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
    Ok(())
}

fn driver<R: Read + Seek>(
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
) -> Result<()> {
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
    for (i, name) in [
        "cell_b_hornets01a",
        "cell_b_hornets01b",
        "cell_b_hornets_3player",
        "cell_b_hornets_4player",
    ]
    .into_iter()
    .enumerate()
    {
        if i >= 2 {
            let branch = spawn.arg(33 + i)?;
            let cond = branch.arg(0)?;
            let actions = branch.arg(1)?;
            let res = actions.arg(1)?;
            let (raw, unit) = driver(map, m, seats.arg(i)?, actions.arg(0)?, name, false)?;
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
        let (raw, unit) = driver(map, m, seats.arg(i)?, spawn.arg(i)?, name, true)?;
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
        point(m, by.arg(0)?, &format!("beach_pts/hornet01{suffix}b"), 0)?;
        point(m, face.arg(1)?, "cell_b_pts/pelican01", 1)?;
        point(m, land.arg(0)?, &format!("beach_pts/hornet01{suffix}a"), 0)?;
    }
    Ok(())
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
