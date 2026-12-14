//! The Ark's on-foot landing zone, including the two independent Pelican
//! timeouts and the chapter checkpoint that precedes the first objective.
mod bowl;
pub mod flights;
pub use bowl::{BOWL_THREADS, Bowl, PROGRESS, SECOND_PROGRESS, SECOND_THREADS};
use super::{Expr, Kind, Mission, Objective, Program, Result, invalid, wait};
use crate::{FourCc, H3Map};
use std::io::{Read, Seek};

/// Insertion, landing, first transport exit, route, chapter and startup.
pub const THREADS: [&str; 6] = [
    "ins_landing_zone",
    "landing_zone",
    "md_lz_exit_pelican_0",
    "lz_player_progression",
    "070_chapter_installation",
    "mission_waste",
];
/// Insertion is a long, route progress a short and the arrivals are booleans.
pub const GLOBALS: [&str; 4] = [
    "g_insertion_index",
    "s_lz_progression",
    "b_lz_pelican_0_arrived",
    "b_lz_pelican_1_arrived",
];

/// A timed arrival poll in source game ticks.
#[derive(Debug, PartialEq, Eq)]
pub struct Arrival {
    /// The polling interval (short).
    pub period: i16,
    /// The maximum wait (long).
    pub timeout: u32,
}

/// Statements bound to the canonical 070_000 insertion.
#[derive(Debug)]
pub struct Landing {
    /// Directed pairs among player, human and covenant at the landing site.
    pub alliances: Vec<[u16; 2]>,
    /// The direct call to cinematic_fade_to_title.
    pub handoff: usize,
    /// Either Pelican releases the route.
    pub route: Arrival,
    /// Only the first Pelican releases the chapter.
    pub chapter: Arrival,
    /// Delays on either side of the chapter's input release.
    pub title: [Vec<i16>; 2],
    /// Objectives shown after the title's game_save.
    pub objective: u32,
    /// Ordered player volumes and assignments in lz_player_progression.
    pub steps: Vec<Objective>,
    /// Independent mission dispatch and route controls through the second ramp.
    pub bowl: Bowl,
}

fn boolean(e: &Expr, value: bool) -> bool {
    e.ty == "boolean" && matches!(e.kind,Kind::Literal(v) if v>>24==u32::from(value))
}

fn long(e: &Expr, value: u32) -> bool {
    e.ty == "long" && e.kind == Kind::Literal(value)
}

fn control(e: &Expr, name: &str, value: bool) -> bool {
    e.builtin(name) && matches!(e.args.as_slice(),[arg] if boolean(arg,value))
}

fn arrival(e: &Expr, flags: [usize; 2], either: bool) -> Result<Arrival> {
    let [test, poll, limit] = e.args.as_slice() else {
        return Err(invalid("missing Ark arrival timeout"));
    };
    let first = Kind::Global(flags[0]);
    let ok = if either {
        test.builtin("or")
            && matches!(test.args.as_slice(),[a,b] if a.kind==first && b.kind==Kind::Global(flags[1]))
    } else {
        test.kind == first
    };
    if ok
        && e.builtin("sleep_until")
        && let Some(period) = poll.short()
        && period > 0
        && limit.ty == "long"
        && let Kind::Literal(timeout) = limit.kind
        && (1..=i32::MAX as u32).contains(&timeout)
    {
        return Ok(Arrival { period, timeout });
    }
    Err(invalid("unexpected Ark arrival gate"))
}

fn title(p: &Program, chapter: usize) -> Result<([Vec<i16>; 2], u32)> {
    let start = p.script("chapter_start", "static")?;
    let game = p.script("cinematic_title_to_gameplay", "static")?;
    let objective = p.script("objective_1_set", "static")?;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let [open, caption, play, offer, hud] = body(chapter) else {
        return Err(invalid("truncated Ark chapter"));
    };
    if open.kind != Kind::Call(start)
        || !caption.builtin("cinematic_set_title")
        || !caption.arg(0)?.named("title_1")
        || play.kind != Kind::Call(game)
        || offer.kind != Kind::Call(objective)
        || !hud.builtin("cinematic_set_chud_objective")
        || !hud.arg(0)?.named("obj_0")
    {
        return Err(invalid("unexpected Ark chapter order"));
    }
    let [.., show] = body(objective) else {
        return Err(invalid("missing Ark objective"));
    };
    let index = show.arg(0)?;
    let Kind::Literal(slot) = index.kind else {
        return Err(invalid("missing Ark objective slot"));
    };
    if !show.builtin("objectives_show_up_to") || index.ty != "long" || slot != 0 {
        return Err(invalid("unexpected Ark opening objective"));
    }
    let mut waits = [vec![], vec![]];
    let mut phase = 0;
    let mut enabled = false;
    let [before @ .., save] = body(game) else {
        return Err(invalid("missing Ark title checkpoint"));
    };
    if !save.builtin("game_save") || !save.args.is_empty() {
        return Err(invalid("expected Ark title checkpoint"));
    }
    for e in body(start).iter().chain(before) {
        if e.builtin("sleep") {
            let Some(ticks) = e.arg(0)?.short().filter(|&n| n > 0) else {
                return Err(invalid("invalid Ark title delay"));
            };
            waits[phase].push(ticks);
        } else if e.builtin("player_enable_input") {
            if enabled || !control(e, "player_enable_input", true) {
                return Err(invalid("unexpected Ark input lock"));
            }
            enabled = true;
        } else if e.builtin("player_disable_movement") {
            if !enabled || phase != 0 || !control(e, "player_disable_movement", false) {
                return Err(invalid("unexpected Ark movement lock"));
            }
            phase = 1;
        } else if e.builtin("sleep_until") || e.checkpoint_call().is_some() {
            return Err(invalid("unexpected Ark title wait or save"));
        }
    }
    if waits.iter().any(Vec::is_empty) {
        return Err(invalid("missing Ark input release or delays"));
    }
    Ok((waits, slot))
}

/// Read the player route and the independent chapter thread. Neither
/// timeout sets an arrival flag. Bowl 1 has a separate, untimed predicate.
pub fn landing<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Landing> {
    if map.header().name != "070_waste"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || !mission
            .zones
            .first()
            .is_some_and(|z| z.name == "070_000" && z.mask == 0x1001)
    {
        return Err(invalid("expected The Ark landing zone"));
    }
    let [ins, lz, exit, route, chapter, main] = THREADS;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let startup = body(p.script(main, "startup")?);
    let start = p.script("start", "static")?;
    let count = p.script("player_count", "static")?;
    let insertion = p.script(ins, "static")?;
    let handoff = p.script("cinematic_fade_to_title", "static")?;
    let landing = p.script(lz, "dormant")?;
    let depart = p.script(exit, "dormant")?;
    let chapter = p.script(chapter, "dormant")?;
    let progression = p.script(route, "dormant")?;
    let global = |name: &str| {
        p.globals
            .iter()
            .position(|g| g.name == name)
            .ok_or_else(|| invalid(format!("missing Ark global {name}")))
    };
    let [index, progress, a, b] = GLOBALS;
    let index = global(index)?;
    let progress = global(progress)?;
    let flags = [global(a)?, global(b)?];
    if !long(&p.globals[index].root, 0)
        || p.globals[progress].root.short() != Some(0)
        || flags.iter().any(|&i| !boolean(&p.globals[i].root, false))
    {
        return Err(invalid("unexpected Ark initial state"));
    }
    let [_, branch] = body(start) else {
        return Err(invalid("unexpected Ark start"));
    };
    let choice = branch.arg(0)?;
    let target = branch.arg(1)?;
    if !branch.builtin("if")
        || !choice.builtin("=")
        || !choice.arg(0)?.builtin("game_insertion_point_get")
        || choice.arg(1)?.short() != Some(0)
        || !target.builtin("begin")
        || !matches!(target.args.as_slice(),[call] if call.kind==Kind::Call(insertion))
    {
        return Err(invalid("missing Ark insertion zero"));
    }
    let [_, _, _, _, _, set, .., lock, display] = body(insertion) else {
        return Err(invalid("truncated Ark insertion"));
    };
    if !set.builtin("set")
        || set.arg(0)?.kind != Kind::Global(index)
        || !long(set.arg(1)?, 1)
        || !control(lock, "player_disable_movement", true)
        || display.kind != Kind::Call(handoff)
    {
        return Err(invalid("unexpected Ark handoff"));
    }
    let mut runs = startup
        .windows(3)
        .enumerate()
        .filter(|(_, w)| w[0].builtin("if") && w[0].args.get(1).is_some_and(|e| e.kind == Kind::Call(start)));
    let (Some((at, [run, ready, dispatch])), None) = (runs.next(), runs.next()) else {
        return Err(invalid("missing Ark startup dispatch"));
    };
    let guard = run.arg(0)?;
    let compare = |e: &Expr, op: &str| {
        e.builtin(op) && matches!(e.args.as_slice(),[g,n] if g.kind==Kind::Global(index)&&long(n,1))
    };
    if !guard.builtin(">")
        || guard.arg(0)?.kind != Kind::Call(count)
        || guard.arg(1)?.short() != Some(0)
        || !ready.builtin("sleep_until")
        || !matches!(ready.args.as_slice(),[cond] if compare(cond,">="))
        || !dispatch.builtin("if")
        || !compare(dispatch.arg(0)?, "<=")
        || !dispatch.arg(1)?.wakes(landing)
        || !startup[..at].iter().any(|e| e.builtin("objectives_clear"))
    {
        return Err(invalid("invalid Ark player or insertion guard"));
    }
    // The Xbox list holds eight directed rows. Keep only the six source
    // relations among the three landing-zone factions.
    let mut alliances = Vec::new();
    for e in startup[..at].iter().filter(|e| e.builtin("ai_allegiance")) {
        let team = |arg: &Expr| match arg.kind {
            Kind::Literal(v) if arg.ty == "team" => Ok((v >> 16) as u16),
            _ => Err(invalid("invalid Ark allegiance")),
        };
        let pair = [team(e.arg(0)?)?, team(e.arg(1)?)?];
        if pair.iter().all(|t| (1..=3).contains(t)) {
            alliances.push(pair)
        }
    }
    if alliances != [[1, 2], [2, 1], [1, 3], [3, 1], [2, 3], [3, 2]] {
        return Err(invalid("unexpected Ark landing allegiances"));
    }
    let [_, _, wake, .., gate, advance] = body(landing) else {
        return Err(invalid("truncated Ark landing"));
    };
    let [first, offer, ..] = body(depart) else {
        return Err(invalid("truncated Ark exit"));
    };
    if !wake.wakes(depart) || !advance.wakes(progression) || !offer.wakes(chapter) {
        return Err(invalid("unexpected Ark landing wake order"));
    }
    let route = arrival(gate, flags, true)?;
    let chapter_wait = arrival(first, flags, false)?;
    let (title, objective) = title(p, chapter)?;
    let names = [
        "vol_lz_exit_intro",
        "vol_lz_middle_explore",
        "vol_lz_end",
        "vol_lz_near_cave",
    ];
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing Ark volumes"))?;
    let path = body(progression);
    if path.len() != names.len() * 3 {
        return Err(invalid("unexpected Ark landing route length"));
    }
    let mut steps = Vec::new();
    for (chunk, name) in path.chunks_exact(3).zip(names) {
        let gate = wait(map, volumes, &chunk[0], name)?;
        let set = &chunk[1];
        let debug = &chunk[2];
        if !set.builtin("set")
            || set.arg(0)?.kind != Kind::Global(progress)
            || !debug.builtin("if")
            || debug.args.len() != 2
            || !debug.arg(0)?.named("b_debug")
            || !debug.arg(1)?.builtin("print")
        {
            return Err(invalid(format!("unexpected Ark assignment at {name}")));
        }
        let value = set
            .arg(1)?
            .short()
            .ok_or_else(|| invalid("missing Ark route value"))?;
        steps.push(Objective {
            name: name.into(),
            gate,
            alternative: None,
            value,
            save: false,
        });
    }
    let bowl = bowl::read(map, p, volumes, &startup[at + 3..], index, flags, progress)?;
    Ok(Landing {
        bowl,
        alliances,
        handoff,
        route,
        chapter: chapter_wait,
        title,
        objective,
        steps,
    })
}
