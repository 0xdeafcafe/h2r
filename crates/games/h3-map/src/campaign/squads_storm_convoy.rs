//! The Storm, insertion zero. Only copy the unit seat masks and point
//! operands reached by the boarding branches and the convoy command scripts.
use super::*;
use crate::campaign::scripts::Program;

/// Vehicle tag paths in the order referenced by the seat table.
pub const UNITS: [&str; 3] = [
    r"objects\vehicles\warthog\warthog",
    r"objects\vehicles\warthog\turrets\troop\troop",
    r"objects\vehicles\warthog\turrets\chaingun\chaingun",
];
/// Source label and corresponding range in the compact H2 mapping table.
pub const SEATS: [(&str, u32); 5] = [
    ("warthog_p", 0x20000),
    ("warthog_g", 0x10002),
    ("warthog_p_b", 0x10003),
    ("warthog_p_r", 0x10004),
    ("warthog_d", 0x10005),
];
/// Unit and mask. The front passenger selection also permits the troop bed.
pub const MASKS: [(usize, u32); 6] = [(1, 7), (0, 2), (2, 1), (1, 4), (1, 2), (0, 1)];
/// Source starting location tokens in convoy order.
pub const VEHICLES: [&str; 3] = [
    "intro_hog/driver",
    "intro_troop_hogs/driver01",
    "intro_troop_hogs02/driver01",
];
/// Named passengers by starting location.
pub const BRASS: [&str; 2] = ["init_allies_brass/sgt", "init_allies_brass/female"];

/// Source of one passenger.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rider {
    /// Index in (players).
    Player(u16),
    /// Named starting location.
    Brass(usize),
    /// Ordinal among the transfers out of the initial Marine pool.
    Marine(u16),
}
/// One instruction, including the one-tick gaps between Marine transfers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Yield one tick.
    Pause,
    /// Vehicle index, seat index and rider.
    Load(usize, usize, Rider),
}
/// A validated world-space command target.
pub struct Point {
    /// Name within its point set.
    pub name: String,
    /// World coordinates.
    pub position: [f32; 3],
    /// Yaw and pitch.
    pub facing: [f32; 2],
}
/// Source data for the tunnel and the first four Factory A driver orders.
pub struct Plan {
    /// One to four players.
    pub loads: [Vec<Step>; 4],
    /// Vehicle-only advance task goal, prior to the two arrival triggers.
    pub goal: Point,
    /// Named points in command order, grouped by structure.
    pub points: [Vec<Point>; 2],
}

/// Command index, speed, and points. Index zero represents the objective
/// approach, shared by the three drivers before their separate arrivals.
pub const COMMANDS: [(&str, f32); 9] = [
    ("hog_speed", 0.7),
    ("gauss_nav_intro_cs", 0.5),
    ("intro_hog_drive_02", 0.7),
    ("intro_hog_drive_03", 0.7),
    ("gauss_nav_intro02_cs", 0.3),
    ("gauss_nav_factorya01", 0.2),
    ("gauss_nav_factorya01b", 0.3),
    ("gauss_nav_factorya01c", 0.2),
    ("gauss_nav_factorya02", 0.2),
];
/// (Destination point set, point name, optional acceptance radius).
pub const ROUTES: [&[(usize, &str, Option<f32>)]; 9] = [
    &[],
    &[(0, "gauss00", None), (0, "gauss01", None)],
    &[(0, "troop01", None)],
    &[(0, "troop02", None)],
    &[(0, "gauss01b", Some(2.))],
    &[
        (0, "gauss02", Some(2.)),
        (1, "gauss01", None),
        (1, "gauss02", None),
    ],
    &[(1, "gauss01b", None)],
    &[(1, "gauss01c", None)],
    &[(1, "gauss03", None)],
];
/// Source set names.
pub const SETS: [&str; 2] = ["intro_pts", "factory_arm_a"];

fn bad() -> Error {
    invalid("different Storm convoy operands or vehicle advance task")
}

fn load(
    map: &impl Fn(TagId) -> Option<usize>,
    masks: &[Struct],
    e: &Expr,
    players: usize,
    next: &mut u16,
) -> Result<Step> {
    if builtin(e, "sleep", "void", 1) && e.arg(0)?.short() == Some(1) {
        return Ok(Step::Pause);
    }
    if !builtin(e, "vehicle_load_magic", "void", 3) {
        return Err(invalid("unexpected Storm convoy boarding instruction"));
    }
    let vehicle = e.arg(0)?;
    let start = vehicle.arg(0)?;
    let i = VEHICLES
        .iter()
        .position(|t| start.named(t))
        .ok_or_else(bad)?;
    if !vehicle.builtin("ai_vehicle_get_from_starting_location")
        || start.kind != Kind::Literal(0x80000000 | ((1 + i as u32) << 16))
    {
        return Err(invalid("unexpected Storm convoy vehicle start"));
    }
    let seat = e.arg(1)?;
    let Kind::Literal(raw) = seat.kind else {
        return Err(invalid("unexpected Storm convoy seat mapping literal"));
    };
    let s = SEATS
        .iter()
        .position(|(t, _)| seat.named(t))
        .ok_or_else(bad)?;
    let first = (raw & 65535) as usize;
    let count = (raw >> 16) as usize;
    let offset = (SEATS[s].1 & 65535) as usize;
    if seat.ty != "unit_seat_mapping" || raw >> 16 != SEATS[s].1 >> 16 {
        return Err(invalid("unexpected Storm convoy seat mapping type or size"));
    }
    for (r, &(unit, mask)) in masks
        .get(first..first + count)
        .ok_or_else(bad)?
        .iter()
        .zip(&MASKS[offset..])
    {
        let f = fields(r);
        if map(TagId(f.u32("unit")?)) != Some(unit)
            || f.u32("seats")? != mask
            || f.u32("seats_2")? != 0
        {
            return Err(invalid("unexpected Storm convoy vehicle seat bit mask"));
        }
    }
    let passenger = e.arg(2)?;
    let who = if let Kind::Call(_) = passenger.kind {
        let index = (0..players)
            .find(|k| passenger.named(&format!("player{k}")))
            .ok_or_else(bad)?;
        Rider::Player(index as u16)
    } else if passenger.builtin("ai_get_object") {
        let a = passenger.arg(0)?;
        let k = BRASS.iter().position(|t| a.named(t)).ok_or_else(bad)?;
        if a.kind != Kind::Literal(0x80570000 | k as u32) {
            return Err(invalid("unexpected Storm convoy named passenger"));
        }
        Rider::Brass(k)
    } else {
        let pool = passenger.arg(0)?;
        if !passenger.builtin("list_get")
            || passenger.arg(1)?.short() != Some(0)
            || !pool.builtin("ai_actors")
            || !pool.arg(0)?.named("init_allies")
            || pool.arg(0)?.kind != Kind::Literal(0x20000000)
        {
            return Err(invalid("unexpected Storm convoy Marine pool"));
        }
        let ordinal = *next;
        *next += 1;
        Rider::Marine(ordinal)
    };
    Ok(Step::Load(i, s, who))
}

fn point(m: &Mission, e: &Expr, set: usize, label: &str, radius: Option<f32>) -> Result<Point> {
    let [data] = fields(&m.scenario.root).block("scripting_data")? else {
        return Err(invalid("unexpected Storm convoy scenario point data"));
    };
    let atom = e.arg(0)?;
    let Kind::Literal(raw) = atom.kind else {
        return Err(invalid("unexpected Storm convoy destination point literal"));
    };
    let ps = fields(data)
        .block("point_sets")?
        .get((raw >> 16) as usize)
        .ok_or_else(bad)?;
    let pt = fields(ps)
        .block("points")?
        .get((raw & 65535) as usize)
        .ok_or_else(bad)?;
    if !atom.named(&format!("{}/{label}", SETS[set]))
        || name(ps, "name")? != SETS[set]
        || name(pt, "name")? != label
        || ps.int("bsp_index") != Some(set as i64)
        || ps.int("manual_reference_frame_index") != Some(-1)
        || ps.int("flags") != Some(0)
        || pt.int("reference_frame_index") != Some(-1)
        || pt.int("bsp_index") != Some(set as i64)
        || e.args.len() != 1 + usize::from(radius.is_some())
        || radius.is_some_and(|r| e.args[1].kind != Kind::Literal(r.to_bits()))
    {
        return Err(invalid(format!("unexpected Storm convoy destination or radius for {label}")));
    }
    Ok(Point {
        name: label.into(),
        position: finite(pt, "position")?,
        facing: finite(pt, "facing_direction")?,
    })
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    actors: &Allies,
) -> Result<Plan> {
    let sc = fields(&m.scenario.root);
    let intro = &p.scripts[p.script("intro", "dormant")?].root;
    let masks = sc.block("unit_seats_mapping")?;
    let unit = |id| {
        if map.tag_group(id).ok()? != crate::FourCc::new("vehi")? {
            return None;
        }
        UNITS.iter().position(|s| Some(*s) == map.tag_name(id))
    };
    let mut loads: [Vec<Step>; 4] = std::array::from_fn(|_| Vec::new());
    for (i, seq) in loads.iter_mut().enumerate() {
        let body = intro.arg(9 - i)?.arg(1)?;
        let mut next = 0;
        for e in body.args.get(5 + usize::from(i != 0)..).ok_or_else(bad)? {
            seq.push(load(&unit, masks, e, i + 1, &mut next).map_err(|why|
                invalid(format!("Storm boarding at {:?}: {why}", e.id)))?);
        }
        if seq.first() != Some(&Step::Pause)
            || next != [6, 5, 4, 4][i]
            || seq.iter().filter(|s| matches!(s, Step::Load(..))).count() != [9, 9, 9, 10][i]
        {
            return Err(invalid(format!("unexpected Storm convoy boarding sequence {i}")));
        }
    }
    // ai_get_driver is a level script, not an executable builtin.
    let get_driver = p.script("ai_get_driver", "static")?;
    let lookup = &p.scripts[get_driver].root;
    if !matches!(lookup.args.as_slice(), [object]
        if object.builtin("object_get_ai")
        && matches!(object.args.as_slice(), [driver] if driver.builtin("vehicle_driver")
            && matches!(driver.args.as_slice(), [vehicle]
                if vehicle.builtin("ai_vehicle_get_from_starting_location")
                && matches!(vehicle.args.as_slice(), [arg] if arg.named("vehicle_starting_location")))))
    {
        return Err(invalid("unexpected Storm driver lookup script"));
    }
    for (i, driver) in VEHICLES.iter().enumerate() {
        let s = &actors.squads[i];
        let [a] = s.fireteams[0].starts.as_slice() else {
            return Err(invalid("unexpected Storm convoy driver start count"));
        };
        let call = intro.arg(10 + i)?;
        if s.index != i + 1
            || a.seat != 6
            || s.objective != 0
            || format!("{}/{}", s.name, a.name) != *driver
            || !call.builtin("cs_run_command_script")
            || call.arg(0)?.kind != Kind::Call(get_driver)
            || !call.arg(0)?.arg(0)?.named(driver)
            || !call.arg(1)?.named(COMMANDS[[0, 2, 3][i]].0)
        {
            return Err(invalid(format!("unexpected Storm convoy objective, driver or command for {driver}")));
        }
    }
    if actors.squads[3].index != 87
        || actors.squads[4].index != 0
        || !actors.squads[3].fireteams[0]
            .starts
            .iter()
            .map(|s| s.name.as_str())
            .eq(["sgt", "female"])
    {
        return Err(invalid("unexpected Storm convoy Marine fireteams"));
    }
    let objective = sc.block("ai_objectives")?.first().ok_or_else(bad)?;
    let advance = fields(objective).block("tasks")?.first().ok_or_else(bad)?;
    let area = fields(advance).block("areas")?.first().ok_or_else(bad)?;
    let zone = sc.block("zones")?.first().ok_or_else(bad)?;
    let goal = fields(zone).block("areas")?.first().ok_or_else(bad)?;
    if map.string_id(fields(objective).u32("name")?) != Some("intro_tunnel_obj")
        || map.string_id(fields(advance).u32("name")?) != Some("advance")
        || advance.enum_name("filter") != Some("vehicle")
        || advance.int("filter_flags") != Some(1)
        || advance.int("script_index") != Some(-1)
        || area.int("flags") != Some(1)
        || area.int("zone_index") != Some(0)
        || area.int("area_index") != Some(0)
        || name(zone, "name")? != "intro"
        || goal.int("area_flags") != Some(1)
        || goal.int("reference_frame_index") != Some(-1)
    {
        return Err(invalid("unexpected Storm convoy vehicle advance objective area"));
    }
    let goal = Point {
        name: name(goal, "name")?,
        position: finite(goal, "relative_mean_point")?,
        facing: [0.; 2],
    };
    let mut points: [Vec<Point>; 2] = std::array::from_fn(|_| Vec::new());
    for (i, &(script, speed)) in COMMANDS.iter().enumerate() {
        let body = &p.scripts[p.script(script, "command_script")?].root.args;
        let go = body
            .iter()
            .filter(|e| e.builtin("cs_go_to"))
            .collect::<Vec<_>>();
        if go.len() != ROUTES[i].len()
            || !body.iter().any(|e| {
                e.builtin("cs_vehicle_speed")
                    && e.args
                        .first()
                        .is_some_and(|a| a.kind == Kind::Literal(speed.to_bits()))
            })
        {
            return Err(invalid(format!("unexpected Storm convoy speed or route in {script}")));
        }
        for (e, &(set, label, radius)) in go.into_iter().zip(ROUTES[i]) {
            points[set].push(point(m, e, set, label, radius)?);
        }
    }
    // The independent cleanup runs only once every player has left a
    // vehicle. It unloads in reverse convoy order and then reserves.
    let cleanup = &p.scripts[p.script("intro_hog_unload", "dormant")?].root;
    let gap = cleanup.arg(2)?.arg(0)?;
    if cleanup.args.len() != 5
        || !cleanup.arg(2)?.builtin("sleep")
        || !gap.builtin("random_range")
        || gap.arg(0)?.short() != Some(10)
        || gap.arg(1)?.short() != Some(40)
    {
        return Err(invalid("unexpected Storm convoy unload thread delay"));
    }
    for (at, slot) in [(0, 2), (3, 1)] {
        let unload = cleanup.arg(at)?;
        let reserve = cleanup.arg(at + 1)?;
        for e in [unload, reserve] {
            let vehicle = e.arg(0)?;
            if !vehicle.builtin("ai_vehicle_get_from_starting_location")
                || !vehicle.arg(0)?.named(VEHICLES[slot])
                || vehicle.arg(0)?.kind != Kind::Literal(0x8000_0000 | ((slot as u32 + 1) << 16))
            {
                return Err(invalid("unexpected Storm convoy cleanup vehicle"));
            }
        }
        if !unload.builtin("vehicle_unload")
            || unload.arg(1)?.kind != Kind::Literal(u32::MAX)
            || !reserve.builtin("ai_vehicle_reserve")
            || !matches!(reserve.arg(1)?.kind,Kind::Literal(raw) if raw>>24==1)
        {
            return Err(invalid("unexpected Storm convoy unload or reservation"));
        }
        let driving = &p.scripts[p.script(COMMANDS[slot + 1].0, "command_script")?].root;
        let arrived = driving.arg(3)?.arg(0)?;
        if !driving.arg(3)?.builtin("sleep_until")
            || !arrived.builtin("volume_test_objects")
            || !arrived.arg(0)?.named("vol_drive_intro_end")
            || arrived.arg(0)?.kind != Kind::Literal(0x2ffff)
            || !arrived
                .arg(1)?
                .builtin("ai_vehicle_get_from_starting_location")
            || !arrived.arg(1)?.arg(0)?.named(VEHICLES[slot])
        {
            return Err(invalid("unexpected Storm convoy vehicle arrival volume"));
        }
    }
    let nav = &p.scripts[p.script("gauss_nav_intro", "dormant")?].root;
    let factory = &p.scripts[p.script("gauss_nav_factory_a", "dormant")?].root;
    for (test, index, label) in [
        (nav.arg(0)?.arg(0)?, 0, "vol_intro_start"),
        (
            nav.arg(2)?.arg(0)?.arg(0)?.arg(0)?,
            5,
            "vol_tank_room_a_start",
        ),
    ] {
        if !test.arg(0)?.named(label) || test.arg(0)?.kind != Kind::Literal((index << 16) | 65535) {
            return Err(invalid(format!("unexpected Storm convoy navigation volume {label}")));
        }
    }
    for (step, command) in [(4, 5), (10, 6), (17, 7), (24, 8)] {
        let call = factory.arg(step + 1)?;
        if !call.builtin("cs_run_command_script")
            || !call.arg(1)?.named(COMMANDS[command].0)
            || factory.arg(step)?.arg(0)?.short() != Some(10)
        {
            return Err(invalid(format!("unexpected Storm convoy factory command order {step}")));
        }
    }
    Ok(Plan {
        loads,
        goal,
        points,
    })
}
