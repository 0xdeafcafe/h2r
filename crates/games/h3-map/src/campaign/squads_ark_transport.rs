//! Ark Bowl 2. Only the first Phantom carries infantry. The BFG carrier
//! belongs to the parent group and does not contribute to either wait.
use super::super::scripts::{
    Program,
    ark::{SECOND_PROGRESS, SECOND_THREADS},
};
use super::*;
#[path = "squads_ark_hunters.rs"]
pub mod hunters;
#[path = "squads_ark_clear.rs"]
pub mod clear;

/// Pilot, front and rear passenger squads.
pub const SQUADS: [&str; 3] = ["cov_b2_phantom", "cov_b2_grunts_0", "cov_b2_brutes_0"];
/// Location command overrides the fireteam's generic order.
pub const COMMAND: &str = "cs_b2_phantom";
/// Source vehicle used by both seat maps.
pub const UNIT: &str = r"objects\vehicles\phantom\phantom";
/// Seat selections in loading and unloading order.
pub const SEATS: [(&str, u32); 2] = [("phantom_p_rb", 0x03c0_0000), ("phantom_p_rf", 0x0003_c000)];
/// Set after the two independent population checks.
pub const CHARGE: &str = "b_b2_elites_charge";

fn bad() -> Error {
    invalid("different Ark passenger order, seats or initial population gates")
}
fn atom(e: &Expr, name: &str, word: u32) -> bool {
    e.named(name) && e.kind == Kind::Literal(word)
}
fn global(p: &Program, e: &Expr, name: &str) -> bool {
    matches!(e.kind,Kind::Global(i) if e.named(name)&&p.globals.get(i).is_some_and(|g|g.name==name))
}
fn control(p: &Program, e: &Expr, at: i16) -> bool {
    builtin(e, ">=", "boolean", 2)
        && global(p, &e.args[0], SECOND_PROGRESS)
        && e.args[1].short() == Some(at)
}
fn living(e: &Expr, name: &str, id: u32, n: i16) -> bool {
    builtin(e, "<=", "boolean", 2)
        && e.args[1].short() == Some(n)
        && builtin(&e.args[0], "ai_living_count", "short", 1)
        && atom(&e.args[0].args[0], name, id)
}
fn population(p: &Program, b: &[Expr]) -> Result<()> {
    let [wake, other, music, first, last, set] = b.get(32..38).ok_or_else(bad)? else {
        return Err(bad());
    };
    for (call, name, id) in [(wake, SQUADS[0], 222), (other, "cov_b2_phantom_bfg", 257)] {
        if !builtin(call, "ai_set_blind", "void", 2)
            || !atom(call.arg(0)?, name, 0x2000_0000 | id)
            || call.arg(1)?.kind != Kind::Literal(0x00ff_ffff)
        {
            return Err(bad());
        }
    }
    let a = first.arg(0)?;
    let z = last.arg(0)?;
    let pair = z.arg(0)?;
    if !music.builtin("set")
        || !global(p, music.arg(0)?, "b_070_music_02")
        || !builtin(first, "sleep_until", "void", 2)
        || first.arg(1)?.short() != Some(10)
        || !builtin(a, "or", "boolean", 2)
        || !living(a.arg(0)?, "gr_cov_b2_initial", 0x4000_0011, 7)
        || !control(p, a.arg(1)?, 27)
        || !builtin(last, "sleep_until", "void", 1)
        || !builtin(z, "or", "boolean", 3)
        || !builtin(pair, "and", "boolean", 2)
        || !living(pair.arg(0)?, "cov_b2_pack/brute", 0x8068_0100, 0)
        || !living(pair.arg(1)?, "cov_b2_grunts_0/brute", 0x80df_0100, 0)
        || !living(z.arg(1)?, "gr_cov_b2_initial", 0x4000_0011, 6)
        || !control(p, z.arg(2)?, 27)
        || !set.builtin("set")
        || !global(p, set.arg(0)?, CHARGE)
        || set.arg(1)?.kind != Kind::Literal(0x01ff_ffff)
        || !p
            .globals
            .iter()
            .any(|g| g.name == CHARGE && g.root.kind == Kind::Literal(0x00ff_ffff))
    {
        return Err(bad());
    }
    Ok(())
}

fn command(p: &Program, cmd: &[Expr], m: &Mission, vehicle: TagId) -> Result<()> {
    let c = cmd.get(..18).ok_or_else(bad)?;
    let source = c[0].arg(1)?;
    if !c[0].builtin("set")
        || !global(p, c[0].arg(0)?, "b2_phantom")
        || !builtin(
            source,
            "ai_vehicle_get_from_starting_location",
            "vehicle",
            1,
        )
        || !atom(source.arg(0)?, "cov_b2_phantom/pilot", 0x80de_0000)
    {
        return Err(bad());
    }
    for (e, name) in c[1..4].iter().zip([
        "cs_enable_moving",
        "cs_enable_looking",
        "cs_enable_targeting",
    ]) {
        if !builtin(e, name, "void", 1) || e.arg(0)?.kind != Kind::Literal(0x00ff_ffff) {
            return Err(bad());
        }
    }
    for (i, n) in [(6, 1), (14, 15), (16, 60)] {
        if !builtin(&c[i], "sleep", "void", 1) || c[i].arg(0)?.short() != Some(n) {
            return Err(bad());
        }
    }
    let gate = c[11].arg(0)?;
    if !builtin(&c[11], "sleep_until", "void", 1)
        || !builtin(gate, "or", "boolean", 3)
        || !control(p, gate.arg(0)?, 20)
    {
        return Err(bad());
    }
    for (k, name) in ["ai_b2_grunts_0", "ai_b2_grunts_1"].into_iter().enumerate() {
        let set = &c[7 + k];
        let cmp = gate.arg(1 + k)?;
        let strength = cmp.arg(0)?;
        if !set.builtin("set")
            || !global(p, set.arg(0)?, name)
            || !atom(set.arg(1)?, SQUADS[1 + k], 0x2000_00df + k as u32)
            || !builtin(cmp, "<", "boolean", 2)
            || !builtin(strength, "ai_strength", "real", 1)
            || !global(p, strength.arg(0)?, name)
            || cmp.arg(1)?.kind != Kind::Literal(1f32.to_bits())
        {
            return Err(bad());
        }
    }
    let masks = fields(&m.scenario.root).block("unit_seats_mapping")?;
    for (i, (name, mask)) in SEATS.into_iter().enumerate() {
        let enter = &c[9 + i];
        let leave = &c[13 + 2 * i];
        let Kind::Literal(word) = enter.arg(2)?.kind else {
            return Err(bad());
        };
        let row = fields(masks.get((word & 65535) as usize).ok_or_else(bad)?);
        if !builtin(enter, "ai_vehicle_enter_immediate", "void", 3)
            || !atom(enter.arg(0)?, SQUADS[2 - i], 0x2000_00e0 - i as u32)
            || !global(p, enter.arg(1)?, "b2_phantom")
            || !enter.arg(2)?.named(name)
            || word >> 16 != 1
            || TagId(row.u32("unit")?) != vehicle
            || row.u32("seats")? != mask
            || row.u32("seats_2")? != 0
            || !builtin(leave, "vehicle_unload", "void", 2)
            || !global(p, leave.arg(0)?, "b2_phantom")
            || !atom(leave.arg(1)?, name, word)
        {
            return Err(bad());
        }
    }
    for i in [12, 17] {
        let wait = &c[i];
        if !builtin(wait, "sleep_until", "void", 3)
            || wait.arg(1)?.short() != Some(30)
            || wait.arg(2)?.kind != Kind::Literal(300)
        {
            return Err(bad());
        }
    }
    let both = c[12].arg(0)?;
    let sight = both.arg(1)?;
    let obj = sight.arg(1)?;
    if !builtin(both, "and", "boolean", 2)
        || !control(p, both.arg(0)?, 25)
        || !builtin(sight, "objects_can_see_object", "boolean", 3)
        || !builtin(sight.arg(0)?, "players", "object_list", 0)
        || !builtin(obj, "ai_get_object", "object", 1)
        || !obj.arg(0)?.named("ai_current_actor")
        || !matches!(obj.arg(0)?.kind, Kind::External(_))
        || sight.arg(2)?.kind != Kind::Literal(30f32.to_bits())
        || !global(p, c[17].arg(0)?, BOWL_COMBAT)
    {
        return Err(bad());
    }
    Ok(())
}

/// Check the location-level dispatch, passenger starts and both release
/// conditions together. No population check is valid with just the pilot.
pub fn read<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    o: &Opening,
    p: &Program,
) -> Result<Allies> {
    let b = &p.scripts[p.script(SECOND_THREADS[0], "dormant")?].root.args;
    population(p, b)?;
    if !builtin(&b[20], "ai_set_blind", "void", 2)
        || !atom(b[20].arg(0)?, SQUADS[0], 0x2000_00de)
        || b[20].arg(1)?.kind != Kind::Literal(0x01ff_ffff)
    {
        return Err(bad());
    }
    // Both casualty polls include the whole subtree. Refuse an unknown
    // child or squad rather than evaluating either against fewer actors.
    let sc = fields(&m.scenario.root);
    let in_initial = |r: &Struct, field: &str| matches!(r.int(field), Some(17..=19));
    if !sc
        .block("squads")?
        .iter()
        .enumerate()
        .filter(|(_, r)| in_initial(r, "parent_squad_group_index"))
        .map(|(i, _)| i)
        .eq([104, 211, 223, 224, 245])
        || !sc
            .block("squad_groups")?
            .iter()
            .enumerate()
            .filter(|(_, r)| in_initial(r, "parent_index"))
            .map(|(i, _)| i)
            .eq([18, 19])
    {
        return Err(bad());
    }
    let id = p.script(COMMAND, "command_script")?;
    let cmd = &p.scripts[id].root.args;
    let mut calls = checked_placements(&b[11..12], &[(SQUADS[0], Condition::Always)])?;
    calls.extend(checked_placements(
        cmd.get(4..6).ok_or_else(bad)?,
        &[
            (SQUADS[1], Condition::Always),
            (SQUADS[2], Condition::Always),
        ],
    )?);
    if !calls.iter().map(|c| c.0).eq([222, 223, 224]) {
        return Err(bad());
    }
    let a = read_zone_calls(map, m, &o.members, calls, false)?;
    if !a.groups.iter().any(|g| {
        g.index == 18 && g.name == "gr_cov_b2_initial_right" && g.parent == 17 && g.objective == -1
    }) {
        return Err(bad());
    }
    let vehicle = a.squads[0].fireteams[0]
        .loadout
        .vehicle
        .as_ref()
        .ok_or_else(bad)?;
    if vehicle.path != UNIT {
        return Err(bad());
    }
    command(p, cmd, m, vehicle.id)?;
    for (i, s) in a.squads.iter().enumerate() {
        let pilot = i == 0;
        if s.name != SQUADS[i]
            || s.parent != if pilot { 16 } else { 18 }
            || s.objective != 3
            || s.task != -1
            || s.flags != 0
            || s.team != 0
            || s.trigger != -1
            || s.zone != if pilot { 2 } else { -1 }
            || s.fireteams.len() != if pilot { 1 } else { 2 }
        {
            return Err(bad());
        }
        for (j, t) in s.fireteams.iter().enumerate() {
            let (count, total, mask, ch, weapon) = match (i, j) {
                (0, 0) => (1, 1, 0, 25, 1),
                (1, 0) => (3, 3, 0, 9, 7),
                (1, 1) => (1, 1, 0, 13, 4),
                (2, 0) => (2, 2, 12, 3, 1),
                (2, 1) => (2, 3, 0, 3, 1),
                _ => return Err(bad()),
            };
            if (t.count, t.starts.len(), t.place_on) != (count, total, mask)
                || t.major_upgrade != 0
                || t.loadout.character.as_ref().map(|c| c.index) != Some(ch)
                || t.loadout.primary.as_ref().map(|c| c.index) != Some(weapon)
                || t.loadout.vehicle.is_some() != pilot
                || t.script != if pilot { 680 } else { -1 }
            {
                return Err(bad());
            }
            for (k, v) in t.starts.iter().enumerate() {
                if v.bsp != 0
                    || v.flags != if pilot { 32 } else { 0 }
                    || v.seat != 0
                    || v.place_on != 0
                    || v.script != if pilot { id as i16 } else { -1 }
                    || (pilot && v.name != "pilot")
                    || (i == 1 && j == 1 && v.name != "brute")
                    || v.loadout.character.is_some()
                    || v.loadout.vehicle.is_some()
                    || v.loadout.primary.as_ref().map(|x| x.index)
                        != ((i, j, k) == (2, 0, 1)).then_some(4)
                {
                    return Err(bad());
                }
            }
        }
    }
    Ok(a)
}
