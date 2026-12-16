//! First shield generator. The upper objective is an H3 AI objective,
//! not a squad group. Prove its membership before using H2 group counts.
use super::*;
use crate::campaign::scripts::Program;

/// The first tower's lift, switch, hologram and control devices and the Lock A entry door, by object name.
pub const DEVICES: [&str; 7] = [
    "tower1_elevator",
    "tower1_elevator_switch",
    "tower1_holo",
    "tower1_eleswitch_bottom",
    "tower1_eleswitch_top",
    "tower1_switch",
    "lock_a_entry_door",
];
/// The trigger volumes the first tower's scripts test.
pub const TESTS: [&str; 5] = [
    "vol_lock_a01_start",
    "vol_lock_a02_init",
    "vol_lock_a_elevator_test",
    "vol_lock_a03_start",
    "vol_lock_a03_migrate",
];
/// The boolean, false at start, that `locka02_start` sets to true.
pub const FLAG: &str = "g_tower1";
/// The device group the first tower's lift and its switches share.
pub const LIFT: &str = "tower1_lift";
/// The elevator marker `objects_attach` hangs the elevator switch on.
pub const MARKER: &str = "citadel_elevator_switch";

/// All indices are checked source indices. Only the linked H2 scenario can
/// decide which collision slot owns either side of an actual return.
pub struct Tower<'a> {
    /// The first tower's squads.
    pub actors: Allies,
    /// Index of the squads' parent group in the scenario's squad groups.
    pub group: usize,
    /// Indices of [DEVICES] in the scenario's object names.
    pub devices: [usize; 7],
    /// Trigger volume rows of [TESTS], in the same order.
    pub tests: [usize; 5],
    /// The `sleep_until` that `lock_a_elevator_control` runs.
    pub control: &'a Expr,
    /// Index of `g_tower1` in the script globals.
    pub flag: usize,
    /// Index of `tower1_lift` in the scenario's device groups.
    pub lift: usize,
}

fn bad() -> Error {
    invalid("unexpected first shield generator script or device")
}

#[path = "squads_crash.rs"]
pub mod crash;
#[path = "squads_third.rs"]
pub mod third;

fn device_ids<R: Read + Seek, const N: usize>(
    map: &H3Map<R>,
    mission: &Mission,
    lift: usize,
    names: [&str; N],
    homes: [i64; N],
    flags: [i64; N],
) -> Result<[usize; N]> {
    let sc = fields(&mission.scenario.root);
    let objects = sc.block("object_names")?;
    let mut ids = [0; N];
    for (i, &name) in names.iter().enumerate() {
        let mut matches = objects
            .iter()
            .enumerate()
            .filter(|(_, o)| o.text("name").as_deref() == Some(name));
        let (Some((id, o)), None) = (matches.next(), matches.next()) else {
            return Err(bad());
        };
        let (kind, rows, palette, class) = if (3..=5).contains(&i) {
            ("control", "controls", "control_palette", "ctrl")
        } else {
            ("machine", "machines", "machine_palette", "mach")
        };
        let index = number(o, "placement_index")? as usize;
        let r = fields(sc.block(rows)?.get(index).ok_or_else(bad)?);
        let p = sc
            .block(palette)?
            .get(r.int("palette_index")? as usize)
            .ok_or_else(bad)?;
        let t = reference(map, p, kind, class)?;
        let names = [
            "citadel_elevator_sm",
            "citadel_elevator_switch",
            "holo_switch_floor",
            "invisible_switch_elevator",
            "invisible_switch_elevator",
            "100_citadel_invisible_switch_towers",
            "waste_door_small",
        ];
        let group = if matches!(i, 0 | 3 | 4) {
            lift as i64
        } else {
            -1
        };
        if id >= 0x280
            || o.enum_name("type") != Some(kind)
            || r.int("name_index")? != id as i64
            || r.int("origin_bsp_index")? != homes[i]
            || r.int("position_group_index")? != group
            || r.int("power_group_index")? != -1
            || r.int("device_flags")? != flags[i]
            || map.tag_name(t).and_then(|s| s.rsplit('\\').next()) != Some(names[i])
        {
            return Err(invalid(format!("unbound tower device {name}")));
        }
        ids[i] = id;
    }
    Ok(ids)
}

fn literal(e: &Expr, word: u32) -> bool {
    e.kind == Kind::Literal(word) && e.args.is_empty()
}
fn object(e: &Expr, name: &str, index: usize) -> bool {
    e.named(name) && literal(e, (index as u32) << 16 | 0xffff)
}
fn zero(e: &Expr) -> bool {
    e.ty == "boolean" && matches!(e.kind,Kind::Literal(v) if v>>24==0)
}

/// Reads and checks the first tower's devices, volumes, scripts and squads.
pub fn read<'a, R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &'a Program,
) -> Result<Tower<'a>> {
    let sc = fields(&mission.scenario.root);
    let groups = sc.block("device_groups")?;
    let lift = groups
        .iter()
        .position(|g| g.text("name").as_deref() == Some(LIFT))
        .ok_or_else(bad)?;
    if groups[lift].float("initial_value") != Some(0.) || groups[lift].int("flags") != Some(1) {
        return Err(bad());
    }
    let devices = device_ids(
        map,
        mission,
        lift,
        DEVICES,
        [3, 3, 4, 3, 4, 4, 2],
        [0, 0, 2, 0, 2, 6, 0],
    )?;
    let volumes = sc.block("trigger_volumes")?;
    let mut tests = [0; 5];
    for (i, &name) in TESTS.iter().enumerate() {
        tests[i] = volumes
            .iter()
            .position(|r| r.int("name").and_then(|v| map.string_id(v as u32)) == Some(name))
            .ok_or_else(bad)?;
    }
    let dorm = |s: &str| p.script(s, "dormant");
    let root = |name: &str| -> Result<&'a Expr> { Ok(&p.scripts[dorm(name)?].root) };
    let start = root("locka_start")?;
    let setup = root("lock_a_elevator_setup")?.arg(0)?;
    let create = setup.arg(0)?;
    let active = create.arg(0)?;
    let attach = create.arg(5)?;
    let control = root("lock_a_elevator_control")?.arg(0)?;
    let upper = root("locka02_start")?;
    let intro = root("locka02_brute_intro")?;
    let click = upper.arg(11)?;
    let button = click.arg(0)?;
    let set = upper.arg(15)?;
    let Kind::Global(flag) = set.arg(0)?.kind else {
        return Err(bad());
    };
    let is_volume = |e: &Expr, i: usize| -> bool {
        e.builtin("sleep_until")
            && e.args.first().is_some_and(|v| {
                v.builtin("volume_test_players")
                    && matches!(v.args.as_slice(),[arg] if object(arg,TESTS[i],tests[i]))
            })
    };
    let command = |e: &Expr, op: &str, i: usize, v: u32| {
        e.builtin(op)
            && matches!(e.args.as_slice(),[d,r] if object(d,DEVICES[i],devices[i]) && literal(r,v))
    };
    if map.header().name != "100_citadel"
        || !start.arg(0)?.wakes(dorm("lock_a_elevator_setup")?)
        || !is_volume(start.arg(1)?, 0)
        || !start.arg(4)?.wakes(dorm("lock_a_elevator_control")?)
        || !start.arg(5)?.wakes(dorm("locka02_start")?)
        || !setup.builtin("sleep_until")
        || !create.builtin("begin")
        || !active.builtin("sleep_until")
        || !active.arg(0)?.builtin("=")
        || !active
            .arg(0)?
            .arg(0)?
            .builtin("current_zone_set_fully_active")
        || !literal(active.arg(0)?.arg(1)?, 3)
        || active.arg(1)?.short() != Some(5)
        || !create.arg(4)?.builtin("sleep")
        || create.arg(4)?.arg(0)?.short() != Some(1)
        || !attach.builtin("objects_attach")
        || attach.args.len() != 4
        || !object(attach.arg(0)?, DEVICES[0], devices[0])
        || !object(attach.arg(2)?, DEVICES[1], devices[1])
        || !matches!(attach.arg(1)?.kind,Kind::Literal(v) if map.string_id(v)==Some(MARKER))
        || !literal(attach.arg(3)?, 0)
        || !control.builtin("sleep_until")
        || !control.arg(0)?.builtin("begin")
        || !is_volume(upper.arg(0)?, 1)
        || !upper.arg(4)?.wakes(dorm("locka02_brute_intro")?)
        || !upper.arg(8)?.builtin("game_save")
        || !command(upper.arg(9)?, "device_set_power", 5, 1f32.to_bits())
        || !command(upper.arg(10)?, "device_set_power", 2, 1f32.to_bits())
        || !click.builtin("sleep_until")
        || click.arg(1)?.short() != Some(1)
        || !button.builtin(">")
        || !button.arg(0)?.builtin("device_get_position")
        || !object(button.arg(0)?.arg(0)?, DEVICES[5], devices[5])
        || !literal(button.arg(1)?, 0)
        || !upper.arg(12)?.builtin("device_operates_automatically_set")
        || !object(upper.arg(12)?.arg(0)?, DEVICES[2], devices[2])
        || !zero(upper.arg(12)?.arg(1)?)
        || !command(upper.arg(13)?, "device_set_position", 2, 0)
        || !upper.arg(14)?.wakes(dorm("objective_1_clear")?)
        || !set.builtin("set")
        || !set.arg(0)?.named(FLAG)
        || !matches!(set.arg(1)?.kind,Kind::Literal(v) if v>>24==1)
        || !p
            .globals
            .get(flag)
            .is_some_and(|g| g.name == FLAG && zero(&g.root))
        || !upper.arg(22)?.wakes(dorm("objective_2_set")?)
        || !upper.arg(38)?.builtin("game_save")
        || !is_volume(upper.arg(40)?, 3)
        || !is_volume(upper.arg(54)?, 4)
        || !command(upper.arg(60)?, "device_set_position_immediate", 6, 0)
        || !command(upper.arg(61)?, "device_set_power", 6, 0)
    {
        return Err(bad());
    }
    for i in 0..3 {
        let e = create.arg(i + 1)?;
        if !e.builtin("object_create") || !object(e.arg(0)?, DEVICES[i], devices[i]) {
            return Err(bad());
        }
    }
    let clear = root("objective_1_clear")?.arg(2)?;
    let show = root("objective_2_set")?;
    if !clear.builtin("objectives_finish_up_to")
        || !literal(clear.arg(0)?, 0)
        || !show.arg(0)?.builtin("sleep")
        || show.arg(0)?.arg(0)?.short() != Some(30)
        || !show.arg(3)?.builtin("objectives_show_up_to")
        || !literal(show.arg(3)?.arg(0)?, 1)
    {
        return Err(bad());
    }
    for (i, name) in [
        (57, "current_zone_set"),
        (62, "current_zone_set_fully_active"),
    ] {
        let e = upper.arg(i)?;
        if !e.builtin("sleep_until")
            || !e.arg(0)?.builtin("=")
            || !e.arg(0)?.arg(0)?.builtin(name)
            || !literal(e.arg(0)?.arg(1)?, 2)
        {
            return Err(bad());
        }
    }
    let triggers = sc.block("trigger_volumes")?;
    for (i, volume, on) in [
        (23, 34, true),
        (24, 35, false),
        (25, 213, false),
        (26, 239, false),
        (27, 33, true),
        (58, 0, false),
        (59, 1, false),
    ] {
        let e = upper.arg(i)?;
        let id = fields(triggers.get(volume).ok_or_else(bad)?).u32("name")?;
        if !e.builtin("zone_set_trigger_volume_enable")
            || !literal(e.arg(0)?, id)
            || !matches!(e.arg(1)?.kind,Kind::Literal(v) if v>>24==u32::from(on))
        {
            return Err(bad());
        }
    }
    let check = upper.arg(5)?;
    let cmp = check.arg(0)?;
    let count = cmp.arg(0)?;
    let objective = count.arg(0)?;
    let Kind::Literal(raw) = objective.kind else {
        return Err(bad());
    };
    let objective_id = raw as u16 as usize;
    let obj = sc
        .block("ai_objectives")?
        .get(objective_id)
        .ok_or_else(bad)?;
    if !check.builtin("sleep_until")
        || check.arg(1)?.short() != Some(5)
        || !cmp.builtin("<=")
        || cmp.arg(1)?.short() != Some(0)
        || !count.builtin("ai_living_count")
        || raw >> 16 != 0xbfff
        || !objective.named("lock_a02_cov_obj")
        || map.string_id(fields(obj).u32("name")?) != Some("lock_a02_cov_obj")
        || !intro.arg(0)?.builtin("ai_place")
        || !intro.arg(1)?.builtin("ai_place")
    {
        return Err(bad());
    }
    let calls = checked_placements(
        &intro.args,
        &[
            ("lock_a02_cov_lead", Condition::Always),
            ("lock_a02_cov02", Condition::Always),
        ],
    )?;
    let actors = read_zone_calls(map, mission, &mission.zone_members(4)?, calls, false)?;
    let group = actors.squads[0].parent;
    if group < 0
        || actors.squads.iter().any(|s| {
            s.parent != group
                || s.objective as usize != objective_id
                || s.task != -1
                || s.fireteams
                    .iter()
                    .any(|t| t.starts.iter().any(|a| a.bsp != 4))
        })
    {
        return Err(invalid(
            "tower defenders do not share the upper room objective",
        ));
    }
    let all = sc.block("squads")?;
    for (i, s) in all.iter().enumerate() {
        if (s.int("initial_objective_index") == Some(objective_id as i64)
            || s.int("parent_squad_group_index") == Some(i64::from(group)))
            && !actors.squads.iter().any(|a| a.index == i)
        {
            return Err(invalid("tower objective has additional squads"));
        }
    }
    Ok(Tower {
        actors,
        group: group as usize,
        devices,
        tests,
        control,
        flag,
        lift,
    })
}
