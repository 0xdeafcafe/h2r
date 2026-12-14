//! The direct infantry orders in bowl_2. Phantom crews and transported
//! squads are separate placements in the pilot command scripts.
use super::super::scripts::{
    Program,
    ark::{SECOND_PROGRESS, SECOND_THREADS},
};
use super::*;

/// One source squad with independent Grunt and Captain quotas.
pub const BOWL_PACK: &str = "cov_b2_pack";
/// The Jackals' awareness thread runs alongside the encounter.
pub const BOWL_BLINDNESS: &str = "b2_manage_blindness";
/// Set only when the pack enters combat, dies or the player reaches the ramp.
pub const BOWL_COMBAT: &str = "b_b2_combat_started";
/// Object name index preserved through the scenery-to-crate conversion.
pub const BOWL_STAND: (&str, usize) = ("b2_bfg", 29);
const ORDERS: [&str; 5] = [
    "cov_b2_snipers",
    "cov_b2_phantom",
    "cov_b2_phantom_bfg",
    BOWL_PACK,
    "cov_b2_jackals",
];

fn bad() -> Error {
    invalid("unexpected Ark Bowl 2 infantry or awareness gate")
}

fn operand(e: &Expr, name: &str, id: usize) -> bool {
    e.named(name) && e.kind == Kind::Literal(0x2000_0000 | id as u32)
}

fn progress(e: &Expr, index: usize, value: i16) -> bool {
    e.builtin(">=")
        && matches!(e.args.as_slice(), [lhs,rhs] if lhs.kind == Kind::Global(index) && rhs.short() == Some(value))
}

fn awareness(p: &Program, id: usize, combat: usize, control: usize) -> Result<()> {
    let [a, b, c, reset, wait, d, e, f] = p.scripts[id].root.args.as_slice() else {
        return Err(bad());
    };
    for (on, off, name, squad) in [
        (a, d, "cov_b2_grunts_0", 223),
        (b, e, "cov_b2_brutes_0", 224),
        (c, f, ORDERS[4], 211),
    ] {
        for (call, value) in [(on, 0x01ff_ffff), (off, 0x00ff_ffff)] {
            if !builtin(call, "ai_set_blind", "void", 2)
                || !operand(call.arg(0)?, name, squad)
                || call.arg(1)?.kind != Kind::Literal(value)
            {
                return Err(bad());
            }
        }
    }
    let either = wait.arg(0)?;
    if !builtin(reset, "player_action_test_reset", "void", 0)
        || !builtin(wait, "sleep_until", "void", 2)
        || wait.arg(1)?.short() != Some(1)
        || !builtin(either, "or", "boolean", 4)
        || either.arg(0)?.kind != Kind::Global(combat)
        || !progress(either.arg(1)?, control, 26)
        || !builtin(
            either.arg(2)?,
            "player_action_test_primary_trigger",
            "boolean",
            0,
        )
        || !builtin(
            either.arg(3)?,
            "player_action_test_grenade_trigger",
            "boolean",
            0,
        )
    {
        return Err(bad());
    }
    Ok(())
}

fn combat_gate(p: &Program, body: &[Expr]) -> Result<()> {
    let blind = p.script(BOWL_BLINDNESS, "dormant")?;
    let global = |name: &str| {
        p.globals
            .iter()
            .position(|g| g.name == name)
            .ok_or_else(bad)
    };
    let control = global(SECOND_PROGRESS)?;
    let combat = global(BOWL_COMBAT)?;
    // No intervening wait between the Jackals and the one-tick pause
    // before the command and awareness wakes.
    let [
        t0,
        t1,
        b0,
        b1,
        m0,
        m1,
        sleep,
        protect,
        dialogue,
        foothold,
        reinf,
        start,
        wait,
        set,
    ] = body
    else {
        return Err(bad());
    };
    if !t0.builtin("cs_run_command_script")
        || !t1.builtin("cs_run_command_script")
        || !b0.builtin("ai_set_blind")
        || !b1.builtin("ai_set_blind")
        || !m0.builtin("ai_migrate")
        || !m1.builtin("ai_migrate")
        || !builtin(sleep, "sleep", "void", 1)
        || sleep.arg(0)?.short() != Some(1)
        || !builtin(protect, "object_cannot_die", "void", 2)
        || !protect.arg(0)?.named(BOWL_STAND.0)
        || protect.arg(0)?.kind != Kind::Literal(((BOWL_STAND.1 as u32) << 16) | 0xffff)
        || protect.arg(1)?.kind != Kind::Literal(0x01ff_ffff)
        || !dialogue.builtin("wake")
        || !foothold.builtin("wake")
        || !reinf.builtin("wake")
        || !start.wakes(blind)
        || !builtin(wait, "sleep_until", "void", 1)
        || !set.builtin("set")
        || set.args.len() != 2
        || set.arg(0)?.kind != Kind::Global(combat)
        || set.arg(1)?.kind != Kind::Literal(0x01ff_ffff)
        || p.globals[combat].root.kind != Kind::Literal(0x00ff_ffff)
    {
        return Err(bad());
    }
    let any = wait.arg(0)?;
    let active = any.arg(0)?;
    let empty = any.arg(1)?;
    let pack =
        |e: &Expr, op: &str| builtin(e, op, "short", 1) && operand(&e.args[0], BOWL_PACK, 104);
    if !builtin(any, "or", "boolean", 3)
        || !builtin(active, ">=", "boolean", 2)
        || !pack(active.arg(0)?, "ai_combat_status")
        || !active.arg(1)?.named("ai_combat_status_active")
        || !matches!(active.arg(1)?.kind, Kind::External(_))
        || !builtin(empty, "<=", "boolean", 2)
        || !pack(empty.arg(0)?, "ai_living_count")
        || empty.arg(1)?.short() != Some(0)
        || !progress(any.arg(2)?, control, 40)
    {
        return Err(bad());
    }
    awareness(p, blind, combat, control)
}

/// Bind the three on-foot squads after the mission's separately verified
/// second cave dispatch. Keep the two aircraft calls in the timing check.
pub fn read_ark_second<R: Read + Seek>(
    map: &H3Map<R>,
    m: &Mission,
    o: &Opening,
    p: &Program,
) -> Result<Allies> {
    let scenario = fields(&m.scenario.root);
    let target = scenario
        .block("object_names")?
        .get(BOWL_STAND.1)
        .ok_or_else(bad)?;
    let stand = scenario.block("scenery")?.get(521).ok_or_else(bad)?;
    if target.text("name").as_deref() != Some(BOWL_STAND.0)
        || target.int("placement_index") != Some(521)
        || target.int("type") != Some(6)
        || stand.int("name_index") != Some(BOWL_STAND.1 as i64)
        || stand.int("placement_flags") != Some(0)
    {
        return Err(bad());
    }
    let body = &p.scripts[p.script(SECOND_THREADS[0], "dormant")?].root.args;
    let opening = body.get(3..32).ok_or_else(bad)?;
    if !opening[..5].iter().all(|e| e.builtin("wake"))
        || !opening[5].builtin("data_mine_set_mission_segment")
        || !opening[6..15]
            .iter()
            .skip(1)
            .step_by(2)
            .all(|e| builtin(e, "sleep", "void", 1) && e.args[0].short() == Some(1))
    {
        return Err(bad());
    }
    combat_gate(p, &opening[15..])?;
    let calls = checked_placements(
        &opening[6..15],
        &ORDERS.map(|name| (name, Condition::Always)),
    )?;
    if !calls.iter().map(|i| i.0).eq([245, 222, 257, 104, 211]) {
        return Err(bad());
    }
    let selected = vec![calls[0], calls[3], calls[4]];
    let actors = read_zone_calls(map, m, &o.members, selected, true)?;
    let objective = fields(&m.scenario.root)
        .block("ai_objectives")?
        .get(3)
        .ok_or_else(bad)?;
    if map.string_id(fields(objective).u32("name")?) != Some("obj_b2_cov") {
        return Err(bad());
    }
    for (i, name, parent) in [
        (16, "gr_cov_b2", 3),
        (17, "gr_cov_b2_initial", 16),
        (19, "gr_cov_f2_infantry_sniper", 17),
    ] {
        if !actors
            .groups
            .iter()
            .any(|g| g.index == i && g.name == name && g.parent == parent && g.objective == -1)
        {
            return Err(bad());
        }
    }
    let specs: &[&[(i16, usize, usize)]] =
        &[&[(3, 3, 16)], &[(4, 9, 9), (1, 1, 13)], &[(2, 2, 11)]];
    for ((s, &spec), k) in actors.squads.iter().zip(specs).zip([0, 3, 4]) {
        if s.name != ORDERS[k]
            || s.parent != if k == 0 { 19 } else { 17 }
            || s.flags != 0
            || s.team != 0
            || s.zone != -1
            || s.trigger != -1
            || s.objective != 3
            || s.task != -1
            || s.fireteams.len() != spec.len()
        {
            return Err(bad());
        }
        for (t, &(count, starts, character)) in s.fireteams.iter().zip(spec) {
            if t.count != count
                || t.starts.len() != starts
                || t.place_on != 0
                || t.script != -1
                || t.major_upgrade != 0
                || t.loadout.character.as_ref().map(|c| c.index) != Some(character)
                || t.loadout.primary.is_none()
                || t.starts.iter().any(|x| {
                    x.bsp != if k == 0 { -1 } else { 0 }
                        || x.place_on != 0
                        || x.flags != 0
                        || x.seat != 0
                        || x.script != -1
                        || x.loadout.character.is_some()
                        || x.loadout.primary.is_some()
                        || !x.actor_variant.is_empty()
                })
            {
                return Err(bad());
            }
        }
    }
    Ok(actors)
}
