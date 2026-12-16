//! Source-checked continuations of sc_wt_ai_placement.
use super::*;

/// Each selection extends the one above it. The character exporter can
/// keep earlier encounters when an extra unit cannot be converted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WorkertownWaves {
    /// Arbiter and the two squads of the distance scene.
    Base,
    /// Include the roof and alley at objectives six through eight.
    Alley,
    /// Include the two Marine squads at objective nine.
    Marines,
    /// Include the timed swarm and combat waves at objective twelve.
    Infection,
}

/// One translated statement after the opening solo branch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    /// Poll the objective global until it reaches this value.
    Control {
        /// Minimum objective counter value that releases the wait.
        value: i16,
        /// Polling interval, in ticks.
        period: i16,
    },
    /// Poll b_wt_spawn_a, including the authored upper bound.
    Spawn {
        /// Polling interval, in ticks.
        period: i16,
        /// Maximum wait duration, in ticks.
        timeout: i32,
    },
    /// A pause in just this placement thread.
    Sleep(i16),
    /// Index into Workertown.actors.squads. Some(count) means that below
    /// Heroic the source uses the two-argument ai_place overload.
    Place {
        /// Index into `Workertown.actors.squads`.
        slot: usize,
        /// Explicit actor count below Heroic, or the default placement count.
        below_heroic: Option<i16>,
    },
}

fn short(arg: &Expr) -> Result<i16> {
    if let Kind::Literal(v) = arg.kind
        && arg.ty == "short"
        && (v >> 16) as i16 > 0
    {
        return Ok((v >> 16) as i16);
    }
    Err(invalid("expected a positive Workertown short"))
}

fn guard(e: &Expr, goal: i16) -> Result<Wave> {
    if builtin(e, "sleep_until", "void", 2)
        && let [test, interval] = e.args.as_slice()
        && builtin(test, ">=", "boolean", 2)
        && let [control, value] = test.args.as_slice()
        && matches!(control.kind, Kind::Global(_))
        && control.ty == "short"
        && control.name.as_deref() == Some("g_wt_obj_control")
        && short(value)? == goal
    {
        return Ok(Wave::Control {
            value: goal,
            period: short(interval)?,
        });
    }
    Err(invalid(format!(
        "expected Workertown objective wait {goal}"
    )))
}

fn spawn(e: &Expr, program: &Program) -> Result<Wave> {
    if builtin(e, "sleep_until", "void", 3)
        && let [test, interval, limit] = e.args.as_slice()
        && builtin(test, "=", "boolean", 2)
        && let [global, yes] = test.args.as_slice()
        && let Kind::Global(i) = global.kind
        && global.ty == "boolean"
        && global.name.as_deref() == Some("b_wt_spawn_a")
        && matches!(program.globals[i].root.kind, Kind::Literal(v) if v >> 24 == 0)
        && yes.ty == "boolean"
        && matches!(yes.kind, Kind::Literal(v) if v >> 24 == 1)
        && limit.ty == "long"
        && let Kind::Literal(ticks) = limit.kind
        && ticks as i32 > 0
    {
        return Ok(Wave::Spawn {
            period: short(interval)?,
            timeout: ticks as i32,
        });
    }
    Err(invalid("expected the Workertown infection cue and timeout"))
}

fn difficulty(e: &Expr) -> Result<(&Expr, i16)> {
    // The first pair of branches appends dialogue after its placement.
    fn leading(e: &Expr) -> Result<&Expr> {
        if builtin(e, "begin", "void", 3) {
            let [first, debug, line] = e.args.as_slice() else {
                unreachable!()
            };
            if builtin(debug, "if", "void", 2)
                && line.name.as_deref() == Some("ai_play_line_on_object")
                && line.kind == Kind::Builtin
            {
                return Ok(first);
            }
            return Err(invalid("unexpected statements after Workertown ai_place"));
        }
        Ok(e)
    }
    if builtin(e, "if", "void", 3)
        && let [test, high, low] = e.args.as_slice()
        && builtin(test, ">=", "boolean", 2)
        && builtin(&test.args[0], "game_difficulty_get", "game_difficulty", 0)
        && test.args[1].ty == "game_difficulty"
        && test.args[1].name.as_deref() == Some("heroic")
        && test.args[1].kind == Kind::Literal(0x0002_ffff)
    {
        let (high, low) = (leading(high)?, leading(low)?);
        if builtin(high, "ai_place", "void", 1)
            && builtin(low, "ai_place", "void", 2)
            && low.args[0].ty == "ai"
            && low.args[0].kind == high.args[0].kind
            && low.args[0].name == high.args[0].name
        {
            return Ok((high, short(&low.args[1])?));
        }
    }
    Err(invalid("unexpected Workertown difficulty branch"))
}

pub(super) fn continuation(
    program: &Program,
    waves: WorkertownWaves,
    calls: &mut Vec<(usize, Condition, TagId)>,
) -> Result<Vec<Wave>> {
    let mut body = dormant(program, "sc_wt_ai_placement")?[1..].iter();
    let mut next = || {
        body.next()
            .ok_or_else(|| invalid("truncated Workertown waves"))
    };
    let mut out = Vec::new();
    let mut place = |out: &mut Vec<Wave>, e: &Expr, name: &str, conditional: bool| -> Result<()> {
        let (call, below_heroic) = if conditional {
            let (call, count) = difficulty(e)?;
            (call, Some(count))
        } else {
            (e, None)
        };
        let slot = calls.len();
        calls.extend(checked_placements(
            std::slice::from_ref(call),
            &[(name, Condition::Always)],
        )?);
        out.push(Wave::Place { slot, below_heroic });
        Ok(())
    };
    if waves >= WorkertownWaves::Alley {
        for (ordinal, name) in [
            (6, "sq_wt_roof_flood01"),
            (7, "sq_wt_alley_mar"),
            (8, "sq_wt_alley_flood"),
        ] {
            out.push(guard(next()?, ordinal)?);
            place(&mut out, next()?, name, false)?;
        }
    }
    if waves >= WorkertownWaves::Marines {
        out.push(guard(next()?, 9)?);
        place(&mut out, next()?, "sq_wt_doomed_mar", false)?;
        place(&mut out, next()?, "sq_wt_init_mar01", false)?;
    }
    if waves >= WorkertownWaves::Infection {
        out.push(guard(next()?, 12)?);
        out.push(spawn(next()?, program)?);
        let pause = |e: &Expr| -> Result<Wave> {
            if !builtin(e, "sleep", "void", 1) {
                return Err(invalid("missing Workertown swarm pause"));
            }
            Ok(Wave::Sleep(short(&e.args[0])?))
        };
        place(&mut out, next()?, "sq_wt_init_inf01", false)?;
        place(&mut out, next()?, "sq_wt_init_inf03", false)?;
        place(&mut out, next()?, "sq_wt_second_flood02", true)?;
        out.push(pause(next()?)?);
        place(&mut out, next()?, "sq_wt_init_inf02", false)?;
        place(&mut out, next()?, "sq_wt_second_flood03", true)?;
        out.push(pause(next()?)?);
        place(&mut out, next()?, "sq_wt_second_flood01", false)?;
        place(&mut out, next()?, "sq_wt_init_inf04", false)?;
    }
    Ok(out)
}
