//! The Ark. Only the whole-area checks count the cargo pilot and the
//! two squads held until the second set of structures is fully active.
use super::*;
use crate::campaign::transition::opening_switches;
use hunters::{DEAD, exit, flag, point, toggle};

/// Pilot followed by the two orders from the reinforcement manager.
pub const ORDERS: [&str; 3] = ["cov_b2_phantom_bfg", "cov_b2_reinf", "cov_b2_reinf_grunts"];
/// The cargo pilot uses the fireteam command, with no start override.
pub const CARRIER: &str = "cs_b2_phantom_bfg";
/// Dormant thread waiting for zone one.
pub const MANAGER: &str = "b2_manage_reinf";
/// Reinforcement order relative to the executing actor's squad.
pub const HOLD: &str = "cs_b2_reinf";
/// Name and scenario object-name index of the initially absent crate.
pub const NECK: (&str, usize) = ("b2_bfg_neck", 90);
/// Parent and child attachment markers.
pub const MARKERS: [&str; 2] = ["large_cargo", "gun_joint"];
/// Set only after both checks on the entire subtree.
pub const FINISHED: &str = "b_b2_finished";
/// Automatic commit to the zone that contains both sets of starts.
pub const ENTRY: usize = 1;

fn bad() -> Error {
    invalid("unexpected Ark cargo transport, reinforcements or area clearance")
}

fn carrier(p: &Program, script: usize) -> Result<()> {
    let c = &p.scripts[script].root.args;
    exit(p, c.get(13..).ok_or_else(bad)?)?;
    let neck = |e: &Expr| atom(e, NECK.0, ((NECK.1 as u32) << 16) | 0xffff);
    let speed = |e: &Expr, v: f32| {
        builtin(e, "cs_vehicle_speed", "void", 1) && e.args[0].kind == Kind::Literal(v.to_bits())
    };
    let fly = |e: &Expr, i| {
        builtin(e, "cs_fly_to", "void", 2)
            && point(&e.args[0], i)
            && e.args[1].kind == Kind::Literal(1f32.to_bits())
    };
    let cycle = c[8].arg(0)?;
    let both = cycle.arg(2)?;
    if !toggle(&c[0], "cs_enable_pathfinding_failsafe", true)
        || !toggle(&c[1], "cs_enable_moving", false)
        || !toggle(&c[2], "cs_enable_looking", false)
        || !toggle(&c[3], "cs_enable_targeting", false)
        || !builtin(&c[4], "object_create", "void", 1)
        || !neck(c[4].arg(0)?)
        || !builtin(&c[5], "objects_attach", "void", 4)
        || !atom(c[5].arg(1)?, MARKERS[0], 0x1557)
        || !neck(c[5].arg(2)?)
        || !atom(c[5].arg(3)?, MARKERS[1], 0x531a)
        || !speed(&c[7], 0.3)
        || !builtin(&c[8], "sleep_until", "void", 1)
        || !builtin(cycle, "begin", "boolean", 3)
        || !fly(cycle.arg(0)?, 8)
        || !fly(cycle.arg(1)?, 9)
        || !builtin(both, "and", "boolean", 2)
        || !control(p, both.arg(0)?, 20)
        || !global(p, both.arg(1)?, BOWL_COMBAT)
        || !speed(&c[9], 1.)
        || !fly(&c[10], 7)
        || !builtin(&c[11], "objects_detach", "void", 2)
        || !neck(c[11].arg(1)?)
    {
        return Err(bad());
    }
    for i in [5, 6, 11, 12] {
        let ship = c[i].arg(0)?;
        if !builtin(ship, "ai_vehicle_get_from_starting_location", "object", 1)
            || !atom(ship.arg(0)?, "cov_b2_phantom_bfg/pilot", 0x8101_0000)
        {
            return Err(bad());
        }
    }
    for (i, value) in [(6, 0x01ff_ffff), (12, 0x00ff_ffff)] {
        if !builtin(&c[i], "object_set_phantom_power", "void", 2)
            || c[i].arg(1)?.kind != Kind::Literal(value)
        {
            return Err(bad());
        }
    }
    Ok(())
}

fn hold(p: &Program, script: usize) -> Result<()> {
    let [m, l, t, wait] = p.scripts[script].root.args.as_slice() else {
        return Err(bad());
    };
    let any = wait.arg(0)?;
    let lt = any.arg(0)?;
    let strength = lt.arg(0)?;
    let squad = strength.arg(0)?;
    if !toggle(m, "cs_enable_moving", false)
        || !toggle(l, "cs_enable_looking", true)
        || !toggle(t, "cs_enable_targeting", true)
        || !builtin(wait, "sleep_until", "void", 1)
        || !builtin(any, "or", "boolean", 3)
        || !builtin(lt, "<", "boolean", 2)
        || !builtin(strength, "ai_strength", "real", 1)
        || !builtin(squad, "ai_get_squad", "ai", 1)
        || !squad.arg(0)?.named("ai_current_actor")
        || !matches!(squad.arg(0)?.kind, Kind::External(_))
        || lt.arg(1)?.kind != Kind::Literal(1f32.to_bits())
        || !control(p, any.arg(1)?, 27)
        || !global(p, any.arg(2)?, DEAD)
    {
        return Err(bad());
    }
    Ok(())
}

/// Verify the direct children of group 16. The initial and Hunter
/// readers validate the complete subtrees at 17 and 20 respectively.
pub fn read<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    o: &Opening,
    p: &Program,
) -> Result<Allies> {
    let path = opening_switches(map, m, o)?;
    let [step] = path.as_slice() else {
        return Err(bad());
    };
    if (step.from, step.to, step.from_mask, step.to_mask) != (0, 1, 0x1001, 3)
        || !step.commit.iter().map(|e| e.volume).eq([ENTRY])
    {
        return Err(bad());
    }
    let sc = fields(&m.scenario.root);
    let target = sc.block("object_names")?.get(NECK.1).ok_or_else(bad)?;
    let neck = sc.block("crates")?.get(236).ok_or_else(bad)?;
    let asset = sc.block("crates_palette")?.get(53).ok_or_else(bad)?;
    if target.text("name").as_deref() != Some(NECK.0)
        || target.int("type") != Some(10)
        || target.int("placement_index") != Some(236)
        || neck.int("name_index") != Some(NECK.1 as i64)
        || neck.int("placement_flags") != Some(1)
        || neck.int("palette_index") != Some(53)
        || map.tag_name(reference(map, asset, "crate", "bloc")?)
            != Some(r"objects\levels\shared\bfg_neck\bfg_neck")
        || !sc
            .block("squads")?
            .iter()
            .enumerate()
            .filter(|(_, r)| r.int("parent_squad_group_index") == Some(16))
            .map(|(i, _)| i)
            .eq([222, 226, 257, 258, 265])
        || !sc
            .block("squad_groups")?
            .iter()
            .enumerate()
            .filter(|(_, r)| r.int("parent_index") == Some(16))
            .map(|(i, _)| i)
            .eq([17, 20])
    {
        return Err(bad());
    }
    let b = &p.scripts[p.script(SECOND_THREADS[0], "dormant")?].root.args;
    let manager = p.script(MANAGER, "dormant")?;
    let orders = &p.scripts[manager].root.args;
    let wait = orders.first().ok_or_else(bad)?;
    let eq = wait.arg(0)?;
    if b.len() != 61
        || orders.len() != 4
        || !builtin(&b[21], "ai_set_blind", "void", 2)
        || !atom(b[21].arg(0)?, ORDERS[0], 0x2000_0101)
        || b[21].arg(1)?.kind != Kind::Literal(0x01ff_ffff)
        || !b[28].wakes(manager)
        || !builtin(wait, "sleep_until", "void", 2)
        || wait.arg(1)?.short() != Some(10)
        || !builtin(eq, "=", "boolean", 2)
        || !builtin(eq.arg(0)?, "current_zone_set_fully_active", "long", 0)
        || eq.arg(1)?.kind != Kind::Literal(1)
        || !orders[3].builtin("if")
        || orders[3].arg(1)?.kind != Kind::Call(p.script("ee_activate", "static")?)
        || !builtin(&b[58], "sleep_until", "void", 1)
        || !living(b[58].arg(0)?, "gr_cov_b2", 0x4000_0010, 2)
        || !builtin(&b[59], "sleep_until", "void", 3)
        || !living(b[59].arg(0)?, "gr_cov_b2", 0x4000_0010, 0)
        || b[59].arg(1)?.short() != Some(30)
        || b[59].arg(2)?.kind != Kind::Literal(28800)
        || !flag(p, &b[60], FINISHED)
    {
        return Err(bad());
    }
    let pilot = p.script(CARRIER, "command_script")?;
    let guard = p.script(HOLD, "command_script")?;
    carrier(p, pilot)?;
    hold(p, guard)?;
    let mut calls = checked_placements(&b[13..14], &[(ORDERS[0], Condition::Always)])?;
    calls.extend(checked_placements(
        &orders[1..3],
        &[
            (ORDERS[1], Condition::Always),
            (ORDERS[2], Condition::Always),
        ],
    )?);
    let a = read_zone_calls(map, m, &step.members, calls, false)?;
    if !a
        .groups
        .iter()
        .any(|g| g.index == 16 && g.name == "gr_cov_b2" && g.parent == 3 && g.objective == -1)
    {
        return Err(bad());
    }
    for (i, s) in a.squads.iter().enumerate() {
        if s.index != [257, 258, 265][i]
            || s.name != ORDERS[i]
            || s.parent != 16
            || s.team != 0
            || s.flags != 0
            || s.zone != if i == 0 { 2 } else { -1 }
            || s.objective != 3
            || s.task != -1
            || s.trigger != -1
            || s.fireteams.len() != if i == 1 { 2 } else { 1 }
        {
            return Err(bad());
        }
        for (j, t) in s.fireteams.iter().enumerate() {
            let (count, starts, ch, weapon) = match (i, j) {
                (0, 0) => (1, 1, 25, 1),
                (1, 0) => (4, 6, 9, 7),
                (1, 1) => (1, 1, 13, 4),
                _ => (3, 3, 9, 7),
            };
            if t.count != count
                || t.starts.len() != starts
                || t.place_on != 0
                || t.major_upgrade != 0
                || t.script != if i == 0 { pilot as i16 } else { guard as i16 }
                || t.loadout.character.as_ref().map(|v| v.index) != Some(ch)
                || t.loadout.primary.as_ref().map(|v| v.index) != Some(weapon)
                || t.loadout.vehicle.as_ref().map(|v| v.path.as_str()) != (i == 0).then_some(UNIT)
                || t.starts.iter().any(|v| {
                    v.bsp != i16::from(i != 0)
                        || v.flags != 0
                        || v.place_on != 0
                        || v.seat != 0
                        || v.script != -1
                        || v.loadout.character.is_some()
                        || v.loadout.primary.is_some()
                        || v.loadout.vehicle.is_some()
                        || i == 0 && v.name != "pilot"
                        || j == 1 && v.name != "brute"
                })
            {
                return Err(bad());
            }
        }
    }
    Ok(a)
}
