//! The final shield generator uses the lift hardware of the first tower,
//! but has its own activation, objective membership and hologram wait.
use super::*;

/// The third tower's lift, switch, hologram and control devices, by object name.
pub const DEVICES: [&str; 6] = [
    "tower3_elevator",
    "tower3_elevator_switch",
    "tower3_holo",
    "tower3_eleswitch_bottom",
    "tower3_eleswitch_top",
    "tower3_switch",
];
/// Expected `device_flags` of each of [DEVICES].
pub const FLAGS: [i64; 6] = [0, 0, 2, 8, 2, 6];
/// The device group the third tower's lift and its switches share.
pub const LIFT: &str = "tower3_lift";
/// The boolean, false at start, that `lockc02_start` sets to true.
pub const FLAG: &str = "g_tower3";
/// The trigger volumes the third tower's scripts test.
pub const TESTS: [&str; 3] = [
    "vol_lock_c02_init",
    "vol_lock_c02_saves",
    "vol_lock_c_elevator_test",
];
/// The Covenant squads `lockc02_start` places.
pub const DEFENDERS: [&str; 3] = ["lock_c02_cov01", "lock_c02_cov02a", "lock_c02_cov02b"];
/// The command script the defenders run.
pub const COMMAND: &str = "lockc02_init_cs";
/// The third shield generator: its defenders, lift devices and control thread.
pub struct Third<'a> {
    /// The defender squads.
    pub actors: Allies,
    /// Indices of [DEVICES] in the scenario's object names.
    pub devices: [usize; 6],
    /// Trigger volume rows of [TESTS], in the same order.
    pub tests: [usize; 3],
    /// The `sleep_until` that `lock_c_elevator_control` runs.
    pub control: &'a Expr,
    /// Index of `g_tower3` in the script globals.
    pub flag: usize,
    /// Index of `tower3_lift` in the scenario's device groups.
    pub lift: usize,
}

fn bad() -> Error {
    invalid("unexpected third shield generator sequence")
}

fn defenders<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    p: &Program,
    upper: &Expr,
    devices: &[usize; 6],
) -> Result<Allies> {
    let command = p.script(COMMAND, "command_script")?;
    let cs = &p.scripts[command].root;
    let wait = cs.arg(1)?;
    let cmp = wait.arg(0)?;
    let random = cs.arg(2)?.arg(0)?;
    let status = cs.arg(3)?.arg(0)?;
    let player = p.script("player0", "static")?;
    let unit = p.scripts[player].root.arg(0)?;
    let list = unit.arg(0)?;
    if cs.args.len() != 5
        || !cs.arg(0)?.builtin("cs_enable_targeting")
        || !matches!(cs.arg(0)?.arg(0)?.kind,Kind::Literal(v) if v>>24==1)
        || !wait.builtin("sleep_until")
        || wait.args.len() != 2
        || wait.arg(1)?.short() != Some(10)
        || !cmp.builtin(">=")
        || !cmp.arg(0)?.builtin("device_get_position")
        || !object(cmp.arg(0)?.arg(0)?, DEVICES[0], devices[0])
        || !literal(cmp.arg(1)?, 0.8f32.to_bits())
        || !cs.arg(2)?.builtin("sleep")
        || !random.builtin("random_range")
        || random.arg(0)?.short() != Some(0)
        || random.arg(1)?.short() != Some(40)
        || !cs.arg(3)?.builtin("cs_force_combat_status")
        || !status.named("ai_combat_status_alert")
        || !matches!(status.kind, Kind::External(_))
        || !cs.arg(4)?.builtin("ai_magically_see_object")
        || cs.arg(4)?.arg(1)?.kind != Kind::Call(player)
        || !unit.builtin("unit")
        || !list.builtin("list_get")
        || !list.arg(0)?.builtin("players")
        || list.arg(1)?.short() != Some(0)
    {
        return Err(bad());
    }
    let wait = upper.arg(11)?;
    let cmp = wait.arg(0)?;
    let count = cmp.arg(0)?;
    let objective = count.arg(0)?;
    let Kind::Literal(raw) = objective.kind else {
        return Err(bad());
    };
    let id = raw as u16 as usize;
    let sc = fields(&m.scenario.root);
    let obj = sc.block("ai_objectives")?.get(id).ok_or_else(bad)?;
    if !wait.builtin("sleep_until")
        || wait.args.len() != 2
        || wait.arg(1)?.short() != Some(5)
        || !cmp.builtin("<=")
        || cmp.arg(1)?.short() != Some(0)
        || !count.builtin("ai_living_count")
        || raw >> 16 != 0xbfff
        || !objective.named("lock_c02_cov_obj")
        || map.string_id(fields(obj).u32("name")?) != Some("lock_c02_cov_obj")
        || cs.arg(4)?.arg(0)?.kind != objective.kind
    {
        return Err(bad());
    }
    for i in 0..3 {
        let place = upper.arg(5 + i)?;
        let run = upper.arg(8 + i)?;
        if !place.builtin("ai_place")
            || !run.builtin("cs_run_command_script")
            || run.arg(0)?.kind != place.arg(0)?.kind
            || run.arg(1)?.kind != Kind::Script(command)
        {
            return Err(bad());
        }
    }
    let calls = checked_placements(
        &upper.args[5..8],
        &DEFENDERS.map(|n| (n, Condition::Always)),
    )?;
    let lead = calls[0].0;
    let actors = read_calls_with_empty(map, m, &m.zone_members(7)?, calls, false, Some((lead, 1)))?;
    // This objective shares its squad group with unrelated defenders.
    // Account for the complete objective, never the whole parent group.
    for (i, row) in sc.block("squads")?.iter().enumerate() {
        if (row.int("initial_objective_index") == Some(id as i64))
            != actors.squads.iter().any(|s| s.index == i)
        {
            return Err(bad());
        }
    }
    for (i, s) in actors.squads.iter().enumerate() {
        let expected: &[(i16, usize, &str)] = if i == 0 {
            &[(1, 1, "brute_chieftain_weapon"), (0, 2, "brute_bodyguard")]
        } else {
            &[(2, 2, "brute_stalker")]
        };
        if s.task != -1 || s.fireteams.len() != expected.len() {
            return Err(bad());
        }
        for (t, &(count, starts, role)) in s.fireteams.iter().zip(expected) {
            if t.count != count
                || t.starts.len() != starts
                || t.loadout.character.as_ref().map(|a| a.path.as_str())
                    != Some(format!(r"objects\characters\brute\ai\{role}").as_str())
                || t.loadout.equipment.as_ref().map(|a| a.path.as_str())
                    != (i > 0)
                        .then_some(r"objects\weapons\grenade\claymore_grenade\claymore_grenade")
                || t.starts.iter().any(|a| {
                    a.bsp != 7 || a.loadout.equipment.is_some() || a.loadout.character.is_some()
                })
            {
                return Err(bad());
            }
        }
    }
    Ok(actors)
}

/// Read both independent lift threads and the hall-triggered encounter.
pub fn read<'a, R: Read + Seek>(map: &H3Map<R>, m: &Mission, p: &'a Program) -> Result<Third<'a>> {
    let sc = fields(&m.scenario.root);
    let groups = sc.block("device_groups")?;
    let lift = groups
        .iter()
        .position(|g| g.text("name").as_deref() == Some(LIFT))
        .ok_or_else(bad)?;
    if map.header().name != "100_citadel"
        || groups[lift].float("initial_value") != Some(0.)
        || groups[lift].int("flags") != Some(1)
    {
        return Err(bad());
    }
    let devices = device_ids(map, m, lift, DEVICES, [6, 6, 7, 6, 7, 7], FLAGS)?;
    let volumes = sc.block("trigger_volumes")?;
    let mut tests = [0; 3];
    for (i, name) in TESTS.into_iter().enumerate() {
        tests[i] = volumes
            .iter()
            .position(|r| r.int("name").and_then(|v| map.string_id(v as u32)) == Some(name))
            .ok_or_else(bad)?;
    }
    let dorm = |name: &str| p.script(name, "dormant");
    let root = |name: &str| -> Result<&'a Expr> { Ok(&p.scripts[dorm(name)?].root) };
    let lower = root("lockc_start")?;
    let setup = root("lock_c_elevator_setup")?;
    let attach = setup.arg(3)?;
    let control = root("lock_c_elevator_control")?.arg(0)?;
    let upper = root("lockc02_start")?;
    let set = upper.arg(24)?;
    let Kind::Global(flag) = set.arg(0)?.kind else {
        return Err(bad());
    };
    let device = |e: &Expr, i: usize| object(e, DEVICES[i], devices[i]);
    if !lower.arg(6)?.wakes(dorm("lock_c_elevator_setup")?)
        || !lower.arg(7)?.wakes(dorm("lock_c_elevator_control")?)
        || !lower.arg(33)?.wakes(dorm("lockc02_start")?)
        || !setup.arg(0)?.builtin("object_create")
        || !device(setup.arg(0)?.arg(0)?, 0)
        || !setup.arg(1)?.builtin("object_create")
        || !device(setup.arg(1)?.arg(0)?, 1)
        || !setup.arg(2)?.builtin("sleep")
        || setup.arg(2)?.arg(0)?.short() != Some(1)
        || !attach.builtin("objects_attach")
        || attach.args.len() != 4
        || !device(attach.arg(0)?, 0)
        || !device(attach.arg(2)?, 1)
        || !matches!(attach.arg(1)?.kind,Kind::Literal(v) if map.string_id(v)==Some(MARKER))
        || !literal(attach.arg(3)?, 0)
        || !control.builtin("sleep_until")
        || !control.arg(0)?.builtin("begin")
        || !set.builtin("set")
        || !set.arg(0)?.named(FLAG)
        || !matches!(set.arg(1)?.kind,Kind::Literal(v) if v>>24==1)
        || !p
            .globals
            .get(flag)
            .is_some_and(|g| g.name == FLAG && zero(&g.root))
    {
        return Err(bad());
    }
    let occupied = control.arg(0)?.arg(5)?;
    if !occupied.builtin("if")
        || !occupied.arg(0)?.builtin("not")
        || !occupied.arg(0)?.arg(0)?.builtin("volume_test_players")
        || !object(occupied.arg(0)?.arg(0)?.arg(0)?, TESTS[2], tests[2])
        || !occupied.arg(2)?.builtin("sleep_until")
        || occupied.arg(2)?.arg(0)?.kind != Kind::Global(flag)
    {
        return Err(bad());
    }
    let saves = root("lock_c02_saves")?;
    let both = saves.arg(0)?.arg(0)?;
    let clear = root("objective_2_clear")?.arg(2)?;
    if !upper.arg(0)?.builtin("sleep_until")
        || upper.arg(0)?.arg(1)?.short() != Some(5)
        || !upper.arg(0)?.arg(0)?.builtin("volume_test_players")
        || !object(upper.arg(0)?.arg(0)?.arg(0)?, TESTS[0], tests[0])
        || !upper.arg(3)?.builtin("sleep_forever")
        || upper.arg(3)?.arg(0)?.kind != Kind::Script(dorm("lock_c01_saves")?)
        || !upper.arg(4)?.wakes(dorm("lock_c02_saves")?)
        || !saves.arg(0)?.builtin("sleep_until")
        || saves.arg(0)?.args.len() != 1
        || !both.builtin("and")
        || both.args.len() != 2
        || !both.arg(0)?.builtin("volume_test_players")
        || !object(both.arg(0)?.arg(0)?, TESTS[1], tests[1])
        || !both.arg(1)?.builtin("game_safe_to_save")
        || !saves.arg(1)?.builtin("game_save")
        || !upper.arg(14)?.builtin("game_save")
        || !upper.arg(18)?.builtin("device_operates_automatically_set")
        || !device(upper.arg(18)?.arg(0)?, 2)
        || !zero(upper.arg(18)?.arg(1)?)
        || !upper.arg(19)?.builtin("device_set_position")
        || !device(upper.arg(19)?.arg(0)?, 2)
        || !literal(upper.arg(19)?.arg(1)?, 0)
        || !upper.arg(23)?.wakes(dorm("objective_2_clear")?)
        || !clear.builtin("objectives_finish_up_to")
        || !literal(clear.arg(0)?, 1)
    {
        return Err(bad());
    }
    for (i, button, gate) in [(5, 15, 17), (2, 16, 21)] {
        let power = upper.arg(button)?;
        let wait = upper.arg(gate)?;
        let cmp = wait.arg(0)?;
        if !power.builtin("device_set_power")
            || !device(power.arg(0)?, i)
            || !literal(power.arg(1)?, 1f32.to_bits())
            || !wait.builtin("sleep_until")
            || wait.args.len() != 2
            || wait.arg(1)?.short() != Some(1)
            || !cmp.builtin(">")
            || !cmp.arg(0)?.builtin("device_get_position")
            || !device(cmp.arg(0)?.arg(0)?, i)
            || !literal(cmp.arg(1)?, 0)
        {
            return Err(bad());
        }
    }
    let actors = defenders(map, m, p, upper, &devices)?;
    Ok(Third {
        actors,
        devices,
        tests,
        control,
        flag,
        lift,
    })
}
