//! Mission dispatch shared by direct insertions that wake consecutive
//! encounters. The first arm of the second wait belongs to the mission.
use super::{Expr, Kind, Program, Result, invalid};

pub(super) fn sleep(e: &Expr) -> Result<i16> {
    if e.builtin("sleep")
        && let [arg] = e.args.as_slice()
        && let Some(n) = arg.short()
        && n > 0
    {
        return Ok(n);
    }
    Err(invalid("invalid campaign delay"))
}

pub(super) fn poll(e: &Expr) -> Result<i16> {
    if e.builtin("sleep_until")
        && let [_, arg] = e.args.as_slice()
        && let Some(n) = arg.short()
        && n > 0
    {
        return Ok(n);
    }
    Err(invalid("invalid campaign poll"))
}

pub(super) fn save(e: &Expr) -> bool {
    e.builtin("game_save") && e.args.is_empty()
}

pub(super) fn alliances(startup: &[Expr]) -> Result<Vec<[u16; 2]>> {
    let mut alliances = Vec::new();
    for e in startup.iter().filter(|e| e.builtin("ai_allegiance")) {
        let team = |e: &Expr| match e.kind {
            Kind::Literal(raw) if e.ty == "team" => Ok((raw >> 16) as u16),
            _ => Err(invalid("invalid campaign allegiance")),
        };
        alliances.push([team(e.arg(0)?)?, team(e.arg(1)?)?]);
    }
    Ok(alliances)
}

pub(super) fn dispatch<'a>(
    p: &Program,
    startup: &'a [Expr],
    insertion: usize,
    index: usize,
    intro: usize,
    second: usize,
) -> Result<(&'a Expr, &'a Expr)> {
    let [ready, first, gate, next, ..] = start(p, startup, insertion)? else {
        return Err(invalid("truncated campaign dispatch"));
    };
    let check = |e: &Expr, op: &str, n| {
        e.builtin(op)
            && matches!(e.args.as_slice(),[var,num] if var.kind==Kind::Global(index) && num.short()==Some(n))
    };
    let branch = |e: &Expr, n, slot| {
        e.builtin("if") && matches!(e.args.as_slice(),[c,w] if check(c,"<=",n) && w.wakes(slot))
    };
    if poll(ready)? != 1
        || !check(ready.arg(0)?, ">=", 1)
        || !branch(first, 1, intro)
        || !gate.arg(0)?.builtin("or")
        || !matches!(gate.arg(0)?.args.as_slice(),[_,alt] if check(alt,">=",2))
        || !branch(next, 2, second)
    {
        return Err(invalid("invalid campaign insertion guards"));
    }
    Ok((gate, gate.arg(0)?.arg(0)?))
}

pub(super) fn start<'a>(p: &Program, startup: &'a [Expr], insertion: usize) -> Result<&'a [Expr]> {
    let start = p.script("start", "static")?;
    let [_, branch] = p.scripts[start].root.args.as_slice() else {
        return Err(invalid("unexpected campaign start"));
    };
    let choice = branch.arg(0)?;
    let insert = branch.arg(1)?;
    if !branch.builtin("if")
        || !choice.builtin("=")
        || !choice.arg(0)?.builtin("game_insertion_point_get")
        || choice.arg(1)?.short() != Some(0)
        || !insert.builtin("begin")
        || !matches!(insert.args.as_slice(),[call] if call.kind==Kind::Call(insertion))
    {
        return Err(invalid("missing campaign insertion zero"));
    }
    let player_count = p.script("player_count", "static")?;
    let mut windows = startup.iter().enumerate().filter(|(_, e)| {
        e.builtin("if") && e.args.get(1).is_some_and(|a| a.kind == Kind::Call(start))
    });
    let (Some((i, run)), None) = (windows.next(), windows.next()) else {
        return Err(invalid("missing campaign startup dispatch"));
    };
    let cond = run.arg(0)?;
    let [edit, count] = cond.args.as_slice() else {
        return Err(invalid("missing campaign player check"));
    };
    if !cond.builtin("and")
        || !edit.builtin("not")
        || !edit.arg(0)?.named("editor")
        || !count.builtin(">")
        || count.arg(0)?.kind != Kind::Call(player_count)
        || count.arg(1)?.short() != Some(0)
    {
        return Err(invalid("expected a non-editor player insertion"));
    }
    Ok(&startup[i + 1..])
}

pub(super) fn title(body: &[Expr]) -> Result<[Vec<i16>; 2]> {
    let sequence = body
        .iter()
        .filter(|e| {
            matches!(
                e.name.as_deref(),
                Some(
                    "sleep"
                        | "player_enable_input"
                        | "player_disable_movement"
                        | "game_save"
                        | "sleep_until"
                )
            )
        })
        .collect::<Vec<_>>();
    let [a, b, c, d, input, movement, e, f, request] = sequence.as_slice() else {
        return Err(invalid("unexpected campaign title sequence"));
    };
    if !input.builtin("player_enable_input")
        || input.arg(0)?.kind != Kind::Literal(0x01ff_ffff)
        || !movement.builtin("player_disable_movement")
        || movement.arg(0)?.kind != Kind::Literal(0x00ff_ffff)
        || !save(request)
        || !body.last().is_some_and(save)
    {
        return Err(invalid("unexpected campaign movement or save"));
    }
    Ok([
        vec![sleep(a)?, sleep(b)?, sleep(c)?, sleep(d)?],
        vec![sleep(e)?, sleep(f)?],
    ])
}

pub(super) fn first_objective(body: &[Expr]) -> Result<i16> {
    let [delay, _, _, reveal, hud] = body else {
        return Err(invalid("truncated campaign objective"));
    };
    if !reveal.builtin("objectives_show_up_to")
        || reveal.arg(0)?.ty != "long"
        || reveal.arg(0)?.kind != Kind::Literal(0)
        || !hud.builtin("cinematic_set_chud_objective")
        || !hud.arg(0)?.named("obj_0")
    {
        return Err(invalid("missing first campaign objective"));
    }
    sleep(delay)
}
