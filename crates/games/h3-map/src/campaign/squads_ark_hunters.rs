//! The Ark. All three pilots follow the same departure, including checking
//! the players in the outbound volume before erasing only their own squad.
use super::*;

/// The first set in the converted scenario belongs to the insertion.
pub const SET: &str = "pts_b2_phantom";
/// Source order, preserving the point indices used by the commands.
pub const POINTS: [&str; 11] = [
    "p0", "face_at", "p1", "p2", "p3", "p4", "p5", "p6", "p7", "p8", "p9",
];
/// The trigger volume table retains the source order.
pub const EXIT: (&str, usize) = ("vol_b2_kill_players", 287);
/// Transport, then the two squads passed to the loading helper.
pub const HUNTERS: [&str; 3] = [
    "cov_b2_hunter_phantom",
    "cov_b2_hunter_0",
    "cov_b2_hunter_1",
];
/// Command attached to the pilot's starting location.
pub const DROP: &str = "cs_b2_phantom_drop_hunters";
/// Set at the hover point, before the first Hunter spawns.
pub const PLACED: &str = "b_b2_hunters_placed";
/// Set when the second wait has seen no living Hunters.
pub const DEAD: &str = "b_b2_hunters_dead";
/// All four cargo seats, then each individual release.
pub const CARGO: [(&str, u32); 5] = [
    ("phantom_pc", 240),
    ("phantom_pc_1", 16),
    ("phantom_pc_2", 32),
    ("phantom_pc_3", 64),
    ("phantom_pc_4", 128),
];

fn bad() -> Error {
    invalid("unexpected Ark Phantom route, cargo, Hunters or checkpoint gates")
}
pub(super) fn point(e: &Expr, i: usize) -> bool {
    atom(e, &format!("{SET}/{}", POINTS[i]), 0x80000 | i as u32)
}
fn fly(e: &Expr, i: usize) -> bool {
    builtin(e, "cs_fly_to", "void", 1) && point(&e.args[0], i)
}
fn pause(e: &Expr, t: i16) -> bool {
    builtin(e, "sleep", "void", 1) && e.args[0].short() == Some(t)
}
pub(super) fn toggle(e: &Expr, name: &str, on: bool) -> bool {
    builtin(e, name, "void", 1)
        && e.args[0].kind == Kind::Literal(if on { 0x01ff_ffff } else { 0x00ff_ffff })
}
pub(super) fn flag(p: &Program, e: &Expr, name: &str) -> bool {
    e.builtin("set")
        && matches!(e.args.as_slice(),[a,b] if global(p,a,name)&&b.kind==Kind::Literal(0x01ff_ffff))
        && p.globals
            .iter()
            .any(|g| g.name == name && g.root.kind == Kind::Literal(0x00ff_ffff))
}

pub(super) fn exit(p: &Program, cmd: &[Expr]) -> Result<()> {
    let [first, cleanup, next, last, erase] = cmd else {
        return Err(bad());
    };
    let helper = p.script("kill_players_in_volume", "static")?;
    let target = erase.arg(0)?;
    if !fly(first, 2)
        || !fly(next, 3)
        || !fly(last, 4)
        || cleanup.kind != Kind::Call(helper)
        || !atom(cleanup.arg(0)?, EXIT.0, ((EXIT.1 as u32) << 16) | 0xffff)
        || !builtin(erase, "ai_erase", "void", 1)
        || !builtin(target, "ai_get_squad", "ai", 1)
        || !target.arg(0)?.named("ai_current_actor")
        || !matches!(target.arg(0)?.kind, Kind::External(_))
    {
        return Err(bad());
    }
    let tests = &p.scripts[helper].root.args;
    if tests.len() != 4 {
        return Err(bad());
    }
    for (i, t) in tests.iter().enumerate() {
        let check = t.arg(0)?;
        let action = t.arg(1)?;
        let slot = p.script(&format!("player{i}"), "static")?;
        let unit = p.scripts[slot].root.arg(0)?;
        let get = unit.arg(0)?;
        if !builtin(t, "if", "void", 2)
            || !builtin(check, "volume_test_object", "boolean", 2)
            || check.arg(0)?.kind != Kind::Parameter(0)
            || check.arg(1)?.kind != Kind::Call(slot)
            || !builtin(action, "unit_kill", "void", 1)
            || action.arg(0)?.kind != Kind::Call(slot)
            || !unit.builtin("unit")
            || !get.builtin("list_get")
            || !get.arg(0)?.builtin("players")
            || get.arg(1)?.short() != Some(i as i16)
        {
            return Err(bad());
        }
    }
    Ok(())
}

/// Resolve the common set from actual scenario points, retaining position
/// and orientation. The pilot commands reference world-space points in BSP 0.
pub fn route<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
) -> Result<Vec<CommandPoint>> {
    let command = &p.scripts[p.script(COMMAND, "command_script")?].root.args;
    exit(p, command.get(18..).ok_or_else(bad)?)?;
    let sc = fields(&m.scenario.root);
    let trigger = sc.block("trigger_volumes")?.get(EXIT.1).ok_or_else(bad)?;
    if map.string_id(fields(trigger).u32("name")?) != Some(EXIT.0)
        || trigger.int("object_name_index") != Some(-1)
    {
        return Err(bad());
    }
    let [data] = sc.block("scripting_data")? else {
        return Err(bad());
    };
    let set = fields(data).block("point_sets")?.get(8).ok_or_else(bad)?;
    let pts = fields(set).block("points")?;
    if name(set, "name")? != SET
        || set.int("bsp_index") != Some(0)
        || set.int("manual_reference_frame_index") != Some(-1)
        || set.int("flags") != Some(0)
        || pts.len() != POINTS.len()
    {
        return Err(bad());
    }
    pts.iter()
        .zip(POINTS)
        .map(|(row, label)| {
            if name(row, "name")? != label
                || row.int("reference_frame_index") != Some(-1)
                || row.int("bsp_index") != Some(0)
            {
                return Err(bad());
            }
            Ok(CommandPoint {
                name: label.into(),
                position: finite(row, "position")?,
                facing: finite(row, "facing_direction")?,
            })
        })
        .collect()
}

pub(in crate::campaign::squads) fn trickle(m: &Mission, cmd: &[Expr], vehicle: TagId) -> Result<()> {
    let masks = fields(&m.scenario.root).block("unit_seats_mapping")?;
    if cmd.len() != 13
        || !builtin(&cmd[0], "ai_place", "void", 1)
        || cmd[0].arg(0)?.kind != Kind::Parameter(1)
        || !builtin(&cmd[1], "vehicle_load_magic", "void", 3)
        || !builtin(cmd[1].arg(2)?, "ai_actors", "object_list", 1)
        || cmd[1].arg(2)?.arg(0)?.kind != Kind::Parameter(1)
    {
        return Err(bad());
    }
    for (i, t) in [(2, 1), (5, 15), (7, 15), (9, 60), (11, 60)] {
        if !pause(&cmd[i], t) {
            return Err(bad());
        }
    }
    for i in [1, 3, 4, 6, 8, 10, 12] {
        let ship = cmd[i].arg(0)?;
        if !builtin(ship, "ai_vehicle_get_from_starting_location", "object", 1)
            || ship.arg(0)?.kind != Kind::Parameter(0)
        {
            return Err(bad());
        }
    }
    for (i, v) in [(3, 0x01ff_ffff), (12, 0x00ff_ffff)] {
        if !builtin(&cmd[i], "object_set_phantom_power", "void", 2)
            || cmd[i].arg(1)?.kind != Kind::Literal(v)
        {
            return Err(bad());
        }
    }
    for ((label, mask), i) in CARGO.into_iter().zip([1, 4, 6, 8, 10]) {
        let seat = cmd[i].arg(1)?;
        let Kind::Literal(raw) = seat.kind else {
            return Err(bad());
        };
        let row = fields(masks.get((raw & 65535) as usize).ok_or_else(bad)?);
        if i != 1 && !builtin(&cmd[i], "vehicle_unload", "void", 2)
            || !seat.named(label)
            || raw >> 16 != 1
            || TagId(row.u32("unit")?) != vehicle
            || row.u32("seats")? != mask
            || row.u32("seats_2")? != 0
        {
            return Err(bad());
        }
    }
    Ok(())
}

fn gates(p: &Program, body: &[Expr]) -> Result<()> {
    let b = body.get(..58).ok_or_else(bad)?;
    let pilot = |e: &Expr| atom(e, "cov_b2_hunter_phantom/pilot", 0x80e2_0000);
    let vehicle = b[41].arg(0)?;
    let either = b[44].arg(0)?;
    if !pause(&b[39], 1)
        || !builtin(&b[40], "ai_cannot_die", "void", 2)
        || !pilot(b[40].arg(0)?)
        || b[40].arg(1)?.kind != Kind::Literal(0x01ff_ffff)
        || !builtin(&b[41], "object_cannot_take_damage", "void", 1)
        || !builtin(vehicle, "ai_vehicle_get", "object_list", 1)
        || !pilot(vehicle.arg(0)?)
        || !builtin(&b[44], "sleep_until", "void", 1)
        || !builtin(either, "or", "boolean", 2)
        || !global(p, either.arg(0)?, PLACED)
        || !living(either.arg(1)?, HUNTERS[0], 0x2000_00e2, 0)
        || !pause(&b[49], 300)
        || !builtin(&b[50], "sleep_until", "void", 2)
        || b[50].arg(1)?.short() != Some(10)
        || !living(b[50].arg(0)?, "gr_cov_b2_hunters", 0x4000_0014, 1)
        || !builtin(&b[52], "sleep_until", "void", 1)
        || !living(b[52].arg(0)?, "gr_cov_b2_hunters", 0x4000_0014, 0)
        || !flag(p, &b[53], DEAD)
        || !b[46].builtin("if")
        || !b[47].builtin("sound_looping_set_alternate")
        || [45, 48, 51, 54, 55].iter().any(|&i| !b[i].builtin("set"))
    {
        return Err(bad());
    }
    for (i, timeout) in [(42, 450), (56, 150)] {
        let wait = &b[i];
        if !builtin(wait, "sleep_until", "void", 3)
            || !builtin(wait.arg(0)?, "game_safe_to_save", "boolean", 0)
            || wait.arg(1)?.short() != Some(30)
            || wait.arg(2)?.kind != Kind::Literal(timeout)
            || !builtin(&b[i + 1], "game_save", "void", 0)
        {
            return Err(bad());
        }
    }
    Ok(())
}

/// Link the protected transport, two AI arguments passed into its static
/// helper, and the exact Hunter-only group used by the post-drop waits.
pub fn read<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    o: &Opening,
    p: &Program,
) -> Result<Allies> {
    let body = &p.scripts[p.script(SECOND_THREADS[0], "dormant")?].root.args;
    gates(p, body)?;
    let script = p.script(DROP, "command_script")?;
    let c = &p.scripts[script].root.args;
    let helper = p.script("ai_trickle_via_phantom", "static")?;
    exit(p, c.get(12..).ok_or_else(bad)?)?;
    let hover = &c[5];
    if !toggle(&c[0], "cs_enable_pathfinding_failsafe", true)
        || !fly(&c[1], 5)
        || !toggle(&c[2], "cs_vehicle_boost", true)
        || !fly(&c[3], 6)
        || !toggle(&c[4], "cs_vehicle_boost", false)
        || !builtin(hover, "cs_fly_to_and_face", "void", 3)
        || !point(hover.arg(0)?, 0)
        || !point(hover.arg(1)?, 1)
        || hover.arg(2)?.kind != Kind::Literal(1f32.to_bits())
        || !flag(p, &c[6], PLACED)
        || !pause(&c[7], 30)
        || !pause(&c[10], 45)
        || !fly(&c[11], 10)
    {
        return Err(bad());
    }
    let mut calls = checked_placements(&body[38..39], &[(HUNTERS[0], Condition::Always)])?;
    for (index, id) in [(1, 196), (2, 219)] {
        let drop = &c[7 + index];
        if drop.kind != Kind::Call(helper)
            || !atom(drop.arg(0)?, "cov_b2_hunter_phantom/pilot", 0x80e2_0000)
            || !atom(drop.arg(1)?, HUNTERS[index], 0x2000_0000 | id as u32)
        {
            return Err(bad());
        }
        calls.push((id, Condition::Always, drop.id));
    }
    let a = read_zone_calls(map, m, &o.members, calls, false)?;
    let sc = fields(&m.scenario.root);
    if !sc
        .block("squads")?
        .iter()
        .enumerate()
        .filter(|(_, s)| s.int("parent_squad_group_index") == Some(20))
        .map(|(i, _)| i)
        .eq([196, 219])
        || sc
            .block("squad_groups")?
            .iter()
            .any(|s| s.int("parent_index") == Some(20))
        || !a.groups.iter().any(|g| {
            g.index == 20 && g.name == "gr_cov_b2_hunters" && g.parent == 16 && g.objective == -1
        })
    {
        return Err(bad());
    }
    for (i, s) in a.squads.iter().enumerate() {
        let pilot = i == 0;
        let [team] = s.fireteams.as_slice() else {
            return Err(bad());
        };
        let [start] = team.starts.as_slice() else {
            return Err(bad());
        };
        if s.index != [226, 196, 219][i]
            || s.name != HUNTERS[i]
            || s.parent != if pilot { 16 } else { 20 }
            || s.team != 0
            || s.flags != 0
            || s.zone != 2
            || s.objective != 3
            || s.task != -1
            || s.trigger != -1
            || team.count != 1
            || team.place_on != 0
            || team.major_upgrade != 0
            || team.script != if pilot { 680 } else { -1 }
            || team.loadout.character.as_ref().map(|v| v.index) != Some(if pilot { 25 } else { 7 })
            || team.loadout.primary.as_ref().map(|v| v.index) != pilot.then_some(1)
            || start.bsp != 0
            || start.flags != 0
            || start.place_on != 0
            || start.seat != 0
            || start.script != if pilot { script as i16 } else { -1 }
            || start.loadout.character.is_some()
            || start.loadout.primary.is_some()
            || start.loadout.vehicle.is_some()
            || (pilot && start.name != "pilot")
            || team.loadout.vehicle.is_some() != pilot
        {
            return Err(bad());
        }
        if let Some(v) = &team.loadout.vehicle {
            if v.path != UNIT {
                return Err(bad());
            }
            trickle(m, &p.scripts[helper].root.args, v.id)?;
        }
    }
    Ok(a)
}
