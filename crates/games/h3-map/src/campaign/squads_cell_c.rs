//! The Covenant's shore batteries and lower third tower. The main thread
//! dispatches these independently of the Hornet boarding thread.
use super::*;
use crate::campaign::scripts::Program;

/// Direct placement order, followed by the two live landing predicates.
pub const NAMES: [&str; 15] = [
    "cell_c_aa",
    "cell_c_aa_right",
    "cell_c_aa_left",
    "cell_c_shades_mid",
    "cell_c_cov_brutes01",
    "cell_c_cov_brutes02",
    "cell_c_cov_brutes03",
    "lock_c_hunters",
    "lock_c_buggers01",
    "lock_c_buggers02",
    "lock_c_buggers03",
    "lock_c_brutes01",
    "lock_c_brutes02",
    "cell_c_elites_left",
    "cell_c_elites",
];
/// Waterfront and lower-tower volume operands in script order.
pub const VOLUMES: [&str; 8] = [
    "vol_cell_c_init",
    "vol_cell_c_brute_spawn02",
    "vol_lock_c01_start",
    "vol_lock_c01_objs",
    "vol_lock_c_start",
    "vol_lock_c01b_start",
    "vol_lock_c01b_bypass",
    "vol_lock_c01_saves",
];
/// Only the direct placements and landing references reached before the task gates.
pub struct CellC {
    /// The waterfront and lower-tower squads the encounter places.
    pub actors: Allies,
    /// Trigger volume rows of [VOLUMES], in the same order.
    pub volumes: [usize; 8],
}

fn bad() -> Error {
    invalid("unexpected Covenant waterfront or third tower encounter")
}

/// Accept only the explicit vehicle and inherited variant on each battery.
pub fn battery(name: &str, team: &Fireteam) -> bool {
    let Some(v) = &team.loadout.vehicle else {
        return false;
    };
    let (unit, variant) = match name {
        "cell_c_aa" => (r"objects\vehicles\wraith\wraith", ""),
        "cell_c_aa_right" | "cell_c_aa_left" => (r"objects\vehicles\wraith\wraith", "anti_air"),
        "cell_c_shades_mid" => (r"objects\vehicles\shade\shade", ""),
        _ => return false,
    };
    v.path == unit && team.loadout.vehicle_variant == variant
}

fn sleep(e: &Expr, ticks: i16) -> bool {
    e.builtin("sleep") && matches!(e.args.as_slice(), [v] if v.short()==Some(ticks))
}
/// Follow the three-way reinforcement test back to the two Phantom
/// scripts. Reading a squad for ai_living_count does not place that squad.
pub fn read<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<CellC> {
    let beach = &p.scripts[p.script("cellc_start", "dormant")?].root;
    let tower = &p.scripts[p.script("lockc_start", "dormant")?].root;
    let solo = beach.arg(2)?;
    let coop = solo.arg(0)?;
    let reinforcement = beach.arg(15)?;
    let either = reinforcement.arg(0)?;
    let bypass = tower.arg(30)?.arg(0)?;
    if map.header().name != "100_citadel"
        || !solo.builtin("if")
        || solo.args.len() != 2
        || !coop.builtin("=")
        || !coop.arg(0)?.builtin("game_is_cooperative")
        || !matches!(coop.arg(1)?.kind, Kind::Literal(v) if v>>24==0)
        || !solo.arg(1)?.builtin("game_save")
        || !sleep(beach.arg(4)?, 1)
        || !sleep(beach.arg(11)?, 60)
        || !beach.arg(23)?.builtin("game_save")
        || !reinforcement.builtin("sleep_until")
        || reinforcement.args.len() != 2
        || reinforcement.arg(1)?.short() != Some(5)
        || !either.builtin("or")
        || either.args.len() != 3
        || !bypass.builtin("or")
        || bypass.args.len() != 2
        || !tower.arg(13)?.wakes(p.script("lock_c01_saves", "dormant")?)
        || !tower.arg(33)?.wakes(p.script("lockc02_start", "dormant")?)
    {
        return Err(bad());
    }
    for j in [19, 21, 23, 25] {
        if !sleep(tower.arg(j)?, 1) {
            return Err(bad());
        }
    }
    for wait in [
        beach.arg(9)?,
        tower.arg(0)?,
        tower.arg(10)?,
        tower.arg(17)?,
        tower.arg(30)?,
    ] {
        if !wait.builtin("sleep_until") || wait.args.len() != 1 {
            return Err(bad());
        }
    }
    let repeat = p.scripts[p.script("lock_c01_saves", "dormant")?]
        .root
        .arg(0)?;
    let body = repeat.arg(0)?;
    let wait = body.arg(0)?;
    let both = wait.arg(0)?;
    let period = body.arg(2)?.arg(0)?;
    if !repeat.builtin("sleep_until")
        || repeat.args.len() != 1
        || !body.builtin("begin")
        || body.args.len() != 4
        || !wait.builtin("sleep_until")
        || wait.arg(1)?.short() != Some(5)
        || !both.builtin("and")
        || both.args.len() != 2
        || !both.arg(1)?.builtin("game_safe_to_save")
        || !body.arg(1)?.builtin("game_save")
        || !body.arg(2)?.builtin("sleep")
        || !period.builtin("*")
        || period.arg(0)?.kind != Kind::Literal(30f32.to_bits())
        || period.arg(1)?.kind != Kind::Literal(90f32.to_bits())
        || !matches!(body.arg(3)?.kind, Kind::Literal(v) if v>>24==0)
    {
        return Err(bad());
    }
    let source = fields(&mission.scenario.root).block("trigger_volumes")?;
    let mut volumes = [0; 8];
    for (i, q) in [
        beach.arg(9)?.arg(0)?,
        either.arg(0)?,
        tower.arg(0)?.arg(0)?,
        tower.arg(10)?.arg(0)?,
        tower.arg(17)?.arg(0)?,
        bypass.arg(0)?,
        bypass.arg(1)?,
        both.arg(0)?,
    ]
    .into_iter()
    .enumerate()
    {
        let [v] = q.args.as_slice() else {
            return Err(bad());
        };
        let Kind::Literal(raw) = v.kind else {
            return Err(bad());
        };
        let row = (raw >> 16) as usize;
        if !q.builtin("volume_test_players")
            || !v.named(VOLUMES[i])
            || v.ty != "trigger_volume"
            || map.string_id(fields(source.get(row).ok_or_else(bad)?).u32("name")?)
                != Some(VOLUMES[i])
        {
            return Err(bad());
        }
        volumes[i] = row;
    }
    let mut calls = Vec::new();
    for (i, (body, j)) in [5, 6, 7, 8, 10, 16, 17]
        .map(|j| (beach, j))
        .into_iter()
        .chain([20, 22, 24, 26, 31, 32].map(|j| (tower, j)))
        .enumerate()
    {
        let call = body.arg(j)?;
        if !call.builtin("ai_place") {
            return Err(bad());
        }
        calls.extend(checked_placements(
            std::slice::from_ref(call),
            &[(NAMES[i], Condition::Always)],
        )?);
    }
    let unload = p.script("ai_trickle_via_phantom", "static")?;
    let place = p.scripts[unload].root.arg(0)?;
    if !place.builtin("ai_place") || place.arg(0)?.kind != Kind::Parameter(1) {
        return Err(bad());
    }
    for (j, (cmd, index)) in [
        ("cell_c_elite_phantoml_cs", 9),
        ("cell_c_elite_phantomr_cs", 7),
    ]
    .into_iter()
    .enumerate()
    {
        let condition = either.arg(j + 1)?;
        let live = condition.arg(0)?;
        let unit = live.arg(0)?;
        let drop = p.scripts[p.script(cmd, "command_script")?]
            .root
            .arg(index)?;
        let Kind::Literal(raw) = unit.kind else {
            return Err(bad());
        };
        if !condition.builtin(">=")
            || condition.arg(1)?.short() != Some(1)
            || !live.builtin("ai_living_count")
            || !unit.named(NAMES[13 + j])
            || raw >> 16 != 0x2000
            || drop.kind != Kind::Call(unload)
            || drop.arg(1)?.kind != unit.kind
            || drop.arg(1)?.name != unit.name
        {
            return Err(bad());
        }
        calls.push((raw as u16 as usize, Condition::Always, drop.id));
    }
    let actors = read_zone_calls(map, mission, &mission.zone_members(6)?, calls, false)?;
    for (i, s) in actors.squads.iter().enumerate() {
        let (bsp, objective) = match i {
            0..=6 => (5, 11),
            8..=10 => (7, 13),
            7 | 11 | 12 => (6, 13),
            _ => (5, 10),
        };
        if s.name != NAMES[i]
            || s.flags != if matches!(i, 1 | 2) { 32 } else { 0 }
            || s.team != 0
            || s.objective != objective
            || s.fireteams.iter().map(|t| t.count).sum::<i16>()
                != [2, 2, 2, 2, 4, 4, 5, 2, 4, 6, 8, 3, 2, 2, 3][i]
        {
            return Err(bad());
        }
        for team in &s.fireteams {
            if (i < 4 && !battery(&s.name, team)) || (i >= 4 && team.loadout.vehicle.is_some()) {
                return Err(bad());
            }
            for (j, start) in team.starts.iter().enumerate() {
                if start.bsp != bsp
                    || start.seat != if i < 3 { if j == 0 { 3 } else { 2 } } else { 0 }
                    || start.movement_mode != if bsp == 7 { 2 } else { 0 }
                    || start.loadout.vehicle.is_some()
                    || start.script != -1
                    || !start.loadout.vehicle_variant.is_empty()
                {
                    return Err(bad());
                }
            }
        }
    }
    Ok(CellC { actors, volumes })
}
