//! The mission dispatches both bowls independently of the combat threads.
use super::super::{Wait, player_wait};
use super::*;

/// The control assigned by the player thread, initially zero.
pub const PROGRESS: &str = "s_b1_progression";
/// Encounter and player thread, both dormant.
pub const BOWL_THREADS: [&str; 2] = ["bowl_1", "b1_player_progression"];
const CAVE: &str = "vol_b1_cave_0";
const REAR: &str = "vol_b1_rear";

/// Mission dispatch, independent player progress and the encounter's first save.
#[derive(Debug)]
pub struct Bowl {
    /// Cave test within the untimed arrival and insertion guard.
    pub dispatch: Wait,
    /// The first gate also accepts restored progress. The next five use only volumes.
    pub steps: Vec<Objective>,
    /// Interval for the landing-zone progress test before the first save.
    pub save_period: i16,
    /// Mission dispatch to the second encounter, independent of combat.
    pub second_dispatch: Wait,
    /// Seven source controls through the top ramp.
    pub second_steps: Vec<Objective>,
}

fn at_least(expr: &Expr, global: usize, value: i16) -> bool {
    expr.builtin(">=")
        && matches!(expr.args.as_slice(),[lhs,rhs] if lhs.kind == Kind::Global(global) && rhs.short()==Some(value))
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    p: &Program,
    volumes: &[super::super::Struct],
    continuation: &[Expr],
    index: usize,
    flags: [usize; 2],
    lz: usize,
) -> Result<Bowl> {
    let encounter = p.script(BOWL_THREADS[0], "dormant")?;
    let player = p.script(BOWL_THREADS[1], "dormant")?;
    let progress = p
        .globals
        .iter()
        .position(|g| g.name == PROGRESS)
        .ok_or_else(|| invalid("missing Ark Bowl 1 progress"))?;
    let bad = || invalid("unexpected Ark Bowl 1 dispatch or checkpoint");
    let [wait, wake, release, ..] = continuation else {
        return Err(bad());
    };
    let either = wait.arg(0)?;
    let physical = either.arg(0)?;
    let arrived = physical.arg(1)?;
    let inserted = |test: &Expr, op: &str| {
        test.builtin(op)
            && matches!(test.args.as_slice(),[a,b] if a.kind==Kind::Global(index)&&long(b,2))
    };
    if p.globals[progress].root.short() != Some(0)
        || !either.builtin("or")
        || either.args.len() != 2
        || !inserted(either.arg(1)?, ">=")
        || !physical.builtin("and")
        || physical.args.len() != 2
        || !arrived.builtin("or")
        || !matches!(arrived.args.as_slice(),[a,b] if a.kind==Kind::Global(flags[0])&&b.kind==Kind::Global(flags[1]))
        || !wake.builtin("if")
        || wake.args.len() != 2
        || !inserted(wake.arg(0)?, "<=")
        || !wake.arg(1)?.wakes(encounter)
        || !control(release, "player_disable_movement", false)
    {
        return Err(bad());
    }
    let dispatch = player_wait(map, volumes, wait, physical.arg(0)?, CAVE)?;
    let [
        debug,
        run,
        allies,
        holo,
        prepare,
        gate,
        voice,
        next,
        ignore,
        ignore_pelican,
        landing,
        save,
        placement,
        ..,
    ] = p.scripts[encounter].root.args.as_slice()
    else {
        return Err(bad());
    };
    let debug_print = |e: &Expr| {
        e.builtin("if")
            && matches!(e.args.as_slice(),[a,b] if a.named("b_debug") && b.builtin("print"))
    };
    if !debug_print(debug)
        || !run.wakes(player)
        || ![allies, holo, prepare, voice, next]
            .iter()
            .all(|e| e.builtin("wake"))
        || !gate.builtin("sleep_until")
        || gate.args.len() != 1
        || !at_least(gate.arg(0)?, progress, 10)
        || !ignore.builtin("ai_disregard")
        || !ignore_pelican.builtin("ai_disregard")
        || !landing.builtin("sleep_until")
        || landing.args.len() != 2
        || !at_least(landing.arg(0)?, lz, 30)
        || !save.builtin("game_save")
        || !save.args.is_empty()
        || !placement.builtin("ai_place")
        || !placement.arg(0)?.named("cov_b1_ini")
    {
        return Err(bad());
    }
    let save_period = landing.arg(1)?.short().filter(|&v| v > 0).ok_or_else(bad)?;

    let gates = [
        (CAVE, 10),
        ("vol_b1_cave_1", 20),
        ("vol_b1_left", 30),
        ("vol_b1_down", 32),
        ("vol_b1_middle", 35),
        (REAR, 40),
    ];
    let body = &p.scripts[player].root.args;
    if body.len() != 3 * gates.len() {
        return Err(invalid("unexpected Ark Bowl 1 route length"));
    }
    let mut steps = Vec::new();
    for (chunk, (name, value)) in body.chunks_exact(3).zip(gates) {
        let gate = &chunk[0];
        let set = &chunk[1];
        if !set.builtin("set")
            || !matches!(set.args.as_slice(),[lhs,rhs] if lhs.kind==Kind::Global(progress)&&rhs.short()==Some(value))
            || !debug_print(&chunk[2])
        {
            return Err(invalid(format!("invalid Ark Bowl 1 assignment at {name}")));
        }
        let test = gate.arg(0)?;
        let (first, alternative) = match value {
            20 | 40 => (test, None),
            _ => {
                if !test.builtin("or") || test.args.len() != 2 {
                    return Err(bad());
                }
                let other = test.arg(1)?;
                let alt = if value == 10 {
                    if !at_least(other, progress, 10) {
                        return Err(bad());
                    }
                    None
                } else {
                    Some((REAR.into(), player_wait(map, volumes, gate, other, REAR)?))
                };
                (test.arg(0)?, alt)
            }
        };
        steps.push(Objective {
            name: name.into(),
            gate: player_wait(map, volumes, gate, first, name)?,
            alternative,
            value,
            save: false,
        });
    }
    let (second_dispatch, second_steps) = second(map, p, volumes, &continuation[3..], index)?;
    Ok(Bowl {
        second_dispatch,
        second_steps,
        dispatch,
        steps,
        save_period,
    })
}

/// Independent mission and route for the second bowl.
pub const SECOND_THREADS: [&str; 2] = ["bowl_2", "b2_player_progression"];
/// Named control for the second bowl's route.
pub const SECOND_PROGRESS: &str = "s_b2_progression";

fn second<R: Read + Seek>(
    map: &H3Map<R>,
    p: &Program,
    volumes: &[super::super::Struct],
    continuation: &[Expr],
    index: usize,
) -> Result<(Wait, Vec<Objective>)> {
    let bad = || invalid("unexpected Ark Bowl 2 dispatch or player progression");
    let [clock, dispatch, wake, ..] = continuation else {
        return Err(bad());
    };
    let encounter = p.script(SECOND_THREADS[0], "dormant")?;
    let player = p.script(SECOND_THREADS[1], "dormant")?;
    let progress = p
        .globals
        .iter()
        .position(|g| g.name == SECOND_PROGRESS)
        .ok_or_else(bad)?;
    let insertion = |e: &Expr, op: &str| {
        e.builtin(op) && matches!(e.args.as_slice(),[a,b] if a.kind==Kind::Global(index)&&long(b,3))
    };
    let either = dispatch.arg(0)?;
    if !control(clock, "campaign_metagame_time_pause", false)
        || !either.builtin("or")
        || either.args.len() != 2
        || !insertion(either.arg(1)?, ">=")
        || !wake.builtin("if")
        || wake.args.len() != 2
        || !insertion(wake.arg(0)?, "<=")
        || !wake.arg(1)?.wakes(encounter)
        || p.globals[progress].root.short() != Some(0)
    {
        return Err(bad());
    }
    let arrival = player_wait(map, volumes, dispatch, either.arg(0)?, "vol_b2_cave_0")?;
    let [debug, save, run, ..] = p.scripts[encounter].root.args.as_slice() else {
        return Err(bad());
    };
    if !debug.builtin("if")
        || !debug.arg(0)?.named("b_debug")
        || !debug.arg(1)?.builtin("print")
        || !save.builtin("game_save")
        || !save.args.is_empty()
        || !run.wakes(player)
    {
        return Err(bad());
    }
    let mut route = p.scripts[player].root.args.as_slice();
    let mut steps = Vec::new();
    for (name, value) in [
        ("vol_b2_cave_0", 10),
        ("vol_b2_cave_1", 20),
        ("vol_b2_cave_2", 25),
        ("vol_b2_middle", 26),
        ("vol_b2_ramp_base", 27),
        ("vol_b2_ramp_0", 30),
        ("vol_b2_ramp_1", 40),
    ] {
        let [gate, set, trace, rest @ ..] = route else {
            return Err(bad());
        };
        if !set.builtin("set")
            || !matches!(set.args.as_slice(),[lhs,rhs] if lhs.kind==Kind::Global(progress)&&rhs.short()==Some(value))
            || !trace.builtin("if")
            || !trace.arg(0)?.named("b_debug")
            || !trace.arg(1)?.builtin("print")
        {
            return Err(bad());
        }
        let test = gate.arg(0)?;
        let (first, alternative) = if matches!(value, 26 | 27) {
            if !test.builtin("or") || test.args.len() != 2 {
                return Err(bad());
            }
            let ramp = "vol_b2_ramp_0";
            (
                test.arg(0)?,
                Some((
                    ramp.to_string(),
                    player_wait(map, volumes, gate, test.arg(1)?, ramp)?,
                )),
            )
        } else {
            (test, None)
        };
        let bound = player_wait(map, volumes, gate, first, name)?;
        if value == 10 && bound.volume != arrival.volume {
            return Err(bad());
        }
        steps.push(Objective {
            name: name.into(),
            gate: bound,
            alternative,
            value,
            save: false,
        });
        route = rest;
        if value == 10 {
            let [music, rest @ ..] = route else {
                return Err(bad());
            };
            if !music.builtin("set")
                || !music.arg(0)?.named("b_070_music_01")
                || !boolean(music.arg(1)?, true)
            {
                return Err(bad());
            }
            route = rest;
        }
    }
    if !route.is_empty() {
        return Err(bad());
    }
    Ok((arrival, steps))
}
