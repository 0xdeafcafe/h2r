//! The Covenant, direct beach insertion. Source zone one contains all three
//! BSPs throughout this sequence, including the two Halo 2 collision slots.
use super::{Expr, Kind, Mission, Opening, Program, Result, invalid};
use crate::{FourCc, H3Map};
use std::io::{Read, Seek};

/// The setup, objective, introduction and mission threads.
pub const THREADS: [&str; 4] = [
    "beach_pelican_setup",
    "objective_1_set",
    "intro_start",
    "mission_citadel",
];
/// The short assigned by ins_beach.
pub const INDEX: &str = "g_insertion_index";
/// The three object_create calls in intro_start, in source order.
pub const OBJECTS: [&str; 3] = ["cov_capital_ship", "beach_hog01", "beach_hog02"];

/// Script operations available before the first live Pelican requirement.
#[derive(Debug)]
pub struct Beach {
    /// Directed player, human and Covenant relations.
    pub alliances: Vec<[u16; 2]>,
    /// Named placements, indexed by OBJECTS.
    pub objects: [usize; 3],
    /// The direct call to cinematic_fade_to_gameplay.
    pub handoff: usize,
    /// Objective slot shown before the camera release.
    pub objective: u32,
    /// Delay after revealing the players and before waking the objective.
    pub intro_delay: i16,
    /// Fixed waits preceding the first player exit and the immediate save.
    pub exit_delay: i16,
    /// Exclusive upper bounds, as in the source random_range calls.
    pub unload: Vec<[i16; 2]>,
    /// Last post-unload wait before game_save_immediate.
    pub save_delay: i16,
}

fn delay(e: &Expr) -> Result<i16> {
    if e.builtin("sleep")
        && let [ticks] = e.args.as_slice()
        && let Some(n) = ticks.short()
        && n > 0
    {
        return Ok(n);
    }
    Err(invalid("invalid beach delay"))
}

fn control(e: &Expr, name: &str, value: bool) -> bool {
    e.builtin(name)
        && matches!(e.args.as_slice(),[v] if v.ty=="boolean" && matches!(v.kind,Kind::Literal(n) if n>>24==u32::from(value)))
}

fn object(e: &Expr, name: &str) -> Result<usize> {
    if e.builtin("object_create")
        && let [target] = e.args.as_slice()
        && target.ty == "object_name"
        && target.named(name)
        && let Kind::Literal(v) = target.kind
    {
        return Ok((v >> 16) as usize);
    }
    Err(invalid(format!("expected beach object_create {name}")))
}

fn dispatch(p: &Program, main: usize, intro: usize) -> Result<Vec<[u16; 2]>> {
    let start = p.script("start", "static")?;
    let insert = p.script("ins_beach", "static")?;
    let count = p.script("player_count", "static")?;
    let [_, select] = p.scripts[start].root.args.as_slice() else {
        return Err(invalid("unexpected Covenant start"));
    };
    let condition = select.arg(0)?;
    let branch = select.arg(1)?;
    if !select.builtin("if")
        || !condition.builtin("=")
        || !condition.arg(0)?.builtin("game_insertion_point_get")
        || condition.arg(1)?.short() != Some(0)
        || !branch.builtin("begin")
        || !matches!(branch.args.as_slice(),[call] if call.kind==Kind::Call(insert))
    {
        return Err(invalid("missing Covenant insertion zero"));
    }
    let [.., set] = p.scripts[insert].root.args.as_slice() else {
        return Err(invalid("missing ins_beach assignment"));
    };
    let slot = set.global_set(INDEX)?;
    let startup = &p.scripts[main].root.args;
    let mut runs = startup
        .windows(3)
        .enumerate()
        .filter(|(_, w)| w[0].builtin("if") && w[0].args.get(1).is_some_and(|e| e.kind == Kind::Call(start)));
    let (Some((at, [run, wait, dispatch])), None) = (runs.next(), runs.next()) else {
        return Err(invalid("missing Covenant player dispatch"));
    };
    let guard = run.arg(0)?;
    let player = guard.arg(1)?;
    let compare = |e: &Expr, op: &str| {
        e.builtin(op) && matches!(e.args.as_slice(),[g,n] if g.kind==Kind::Global(slot)&&n.short()==Some(1))
    };
    if p.globals[slot].root.short() != Some(0)
        || !guard.builtin("and")
        || !guard.arg(0)?.builtin("not")
        || !guard.arg(0)?.arg(0)?.named("editor")
        || !player.builtin(">")
        || player.arg(0)?.kind != Kind::Call(count)
        || player.arg(1)?.short() != Some(0)
        || !wait.builtin("sleep_until")
        || !matches!(wait.args.as_slice(),[cond] if compare(cond,">="))
        || !dispatch.builtin("if")
        || !compare(dispatch.arg(0)?, "<=")
        || !dispatch.arg(1)?.wakes(intro)
    {
        return Err(invalid("unexpected Covenant insertion guards"));
    }
    let mut alliances = Vec::new();
    for e in startup[..at].iter().filter(|e| e.builtin("ai_allegiance")) {
        let team = |a: &Expr| match a.kind {
            Kind::Literal(v) if a.ty == "team" => Ok((v >> 16) as u16),
            _ => Err(invalid("invalid Covenant allegiance")),
        };
        let pair = [team(e.arg(0)?)?, team(e.arg(1)?)?];
        if pair.iter().all(|i| (1..=3).contains(i)) {
            alliances.push(pair)
        }
    }
    if alliances != [[3, 1], [1, 3], [2, 1], [1, 2], [3, 2], [2, 3]] {
        return Err(invalid("missing beach alliances"));
    }
    Ok(alliances)
}

/// Validate the original zone, insertion and direct checkpoint order. The
/// looping beach saves have a separate live-squad predicate and stay outside.
pub fn beach<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    p: &Program,
) -> Result<Beach> {
    if map.header().name != "100_citadel"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || opening.zone_index != 1
        || !mission
            .zones
            .get(1)
            .is_some_and(|z| z.name == "set_beach_cin" && z.mask == 7)
        || mission.zone_members(1)? != opening.members
    {
        return Err(invalid("expected the complete Covenant beach insertion"));
    }
    let [setup, offer, intro, main] = THREADS;
    let setup = p.script(setup, "dormant")?;
    let offer = p.script(offer, "dormant")?;
    let intro = p.script(intro, "dormant")?;
    let main = p.script(main, "startup")?;
    let alliances = dispatch(p, main, intro)?;
    let handoff = p.script("cinematic_fade_to_gameplay", "static")?;
    let hud = p.script("objective_1_set_hud", "dormant")?;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let [
        _,
        _,
        zone,
        ..,
        pause,
        _,
        objective,
        transport,
        ship,
        first,
        second,
    ] = body(intro)
    else {
        return Err(invalid("truncated beach introduction"));
    };
    if !zone.builtin("switch_zone_set")
        || !zone.arg(0)?.named("set_beach_cin")
        || !matches!(zone.arg(0)?.kind,Kind::Literal(v) if v>>16==1)
        || !objective.wakes(offer)
        || !transport.wakes(setup)
    {
        return Err(invalid("unexpected beach introduction order"));
    }
    let intro_delay = delay(pause)?;
    let objects = [
        object(ship, OBJECTS[0])?,
        object(first, OBJECTS[1])?,
        object(second, OBJECTS[2])?,
    ];
    let [_, _, show, prompt] = body(offer) else {
        return Err(invalid("truncated first Covenant objective"));
    };
    let value = show.arg(0)?;
    let Kind::Literal(objective) = value.kind else {
        return Err(invalid("missing Covenant objective slot"));
    };
    if !show.builtin("objectives_show_up_to") || value.ty != "long" || objective != 0 || !prompt.wakes(hud) {
        return Err(invalid("unexpected first Covenant objective"));
    }
    let [.., enabled, _, _, _, _, movement, checkpoint] = body(handoff) else {
        return Err(invalid("truncated Covenant handoff"));
    };
    if !control(enabled, "player_enable_input", true)
        || !control(movement, "player_disable_movement", false)
        || !checkpoint.builtin("game_save")
        || !checkpoint.args.is_empty()
    {
        return Err(invalid("missing Covenant controls or gameplay save"));
    }
    let transport = body(setup);
    let mut displays = transport
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == Kind::Call(handoff));
    let (Some((at, _)), None) = (displays.next(), displays.next()) else {
        return Err(invalid("expected one Covenant camera handoff"));
    };
    let [exit, players @ .., last, save, _, _, _, _] = &transport[at + 1..] else {
        return Err(invalid("truncated beach unload"));
    };
    if players.len() != 19 || !save.builtin("game_save_immediate") || !save.args.is_empty() {
        return Err(invalid("unexpected beach save sequence"));
    }
    for (i, start) in opening.starts.iter().enumerate() {
        let player = p.script(&format!("player{i}"), "static")?;
        let teleport = transport
            .get(i)
            .ok_or_else(|| invalid("missing beach teleport"))?;
        let flag = teleport.arg(1)?;
        if start.bsp_index != 0
            || !teleport.builtin("object_teleport")
            || teleport.arg(0)?.kind != Kind::Call(player)
            || !flag.named(&format!("teleport_init_player{i}"))
            || !matches!(flag.kind,Kind::Literal(v) if (v>>16) as usize==start.flag_index)
            || !players[i].builtin("unit_exit_vehicle")
            || players[i].arg(0)?.kind != Kind::Call(player)
        {
            return Err(invalid(format!("invalid Covenant player {i} handoff")));
        }
    }
    let mut unload = Vec::new();
    for pair in players[6..14].chunks_exact(2) {
        let sleep = &pair[1];
        let random = sleep.arg(0)?;
        if !pair[0].builtin("vehicle_unload")
            || !sleep.builtin("sleep")
            || !random.builtin("random_range")
            || random.args.len() != 2
        {
            return Err(invalid("unexpected beach unload delay"));
        }
        let (Some(lo), Some(hi)) = (random.arg(0)?.short(), random.arg(1)?.short()) else {
            return Err(invalid("invalid beach random range"));
        };
        if lo <= 0 || hi <= lo {
            return Err(invalid("empty beach random range"));
        }
        unload.push([lo, hi]);
    }
    if !players[4].wakes(p.script("md_beach_pile_out", "dormant")?)
        || !players[5].builtin("flock_stop")
        || players[14..17].iter().any(|e| !e.builtin("vehicle_unload"))
        || !players[17].builtin("vs_force_combat_status")
        || !players[18].builtin("ai_disregard")
    {
        return Err(invalid("unexpected Covenant unload or save guard"));
    }
    Ok(Beach {
        alliances,
        objects,
        handoff,
        objective,
        intro_delay,
        exit_delay: delay(exit)?,
        unload,
        save_delay: delay(last)?,
    })
}
