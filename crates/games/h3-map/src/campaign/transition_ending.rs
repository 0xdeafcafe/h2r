//! Validate the shared fade and retail end_mission branch. Individual
//! missions resolve the interaction that arms this path.
use super::*;

pub(super) fn sleep(e: &Expr) -> Result<i16> {
    if e.builtin("sleep")
        && let [ticks] = e.args.as_slice()
        && let Some(n) = ticks.short()
        && n > 0
    {
        return Ok(n);
    }
    Err(invalid(format!(
        "expected positive cinematic sleep at {:?}",
        e.id
    )))
}

pub(in crate::campaign) fn black(e: &Expr) -> Result<i16> {
    if e.builtin("fade_out")
        && let [r, g, b, ticks] = e.args.as_slice()
        && [r, g, b]
            .iter()
            .all(|x| x.ty == "real" && x.kind == Kind::Literal(0))
        && let Some(ticks) = ticks.short()
    {
        return Ok(ticks);
    }
    Err(invalid("expected cinematic fade to black"))
}

fn flag(e: &Expr, name: &str, expected: bool) -> bool {
    e.builtin(name)
        && matches!(e.args.as_slice(), [x] if x.ty == "boolean"
            && matches!(x.kind, Kind::Literal(v) if v >> 24 == u32::from(expected)))
}

pub(super) fn body<'a>(p: &'a Program, e: &Expr, name: &str) -> Result<&'a [Expr]> {
    let slot = p.script(name, "static")?;
    if e.kind != Kind::Call(slot) || !e.args.is_empty() {
        return Err(invalid(format!("missing direct call to {name}")));
    }
    Ok(&p.scripts[slot].root.args)
}

pub(in crate::campaign) fn exit(program: &Program, end: &Expr) -> Result<()> {
    let bad = || invalid("unexpected retail end_mission");
    let [branch, won] = body(program, end, "end_mission")? else {
        return Err(bad());
    };
    let [playtest, _, retail] = branch.args.as_slice() else {
        return Err(bad());
    };
    let [fade, stop, release] = retail.args.as_slice() else {
        return Err(bad());
    };
    if !branch.builtin("if")
        || !matches!(playtest.kind, Kind::External(_))
        || !playtest.named("global_playtest_mode")
        || !retail.builtin("begin")
        || black(fade)? != 0
        || !stop.builtin("cinematic_stop")
        || !stop.args.is_empty()
        || !flag(release, "camera_control", false)
        || !won.builtin("game_won")
        || !won.args.is_empty()
    {
        return Err(bad());
    }
    Ok(())
}

pub(in crate::campaign) fn fade(program: &Program, fade: &Expr) -> Result<[i16; 4]> {
    let bad = || invalid("invalid mission exit fade");
    let [
        _,
        _,
        _,
        _,
        _,
        _,
        _,
        _,
        lead,
        _,
        _,
        pre,
        black_out,
        hold,
        _,
        _,
        _,
        _,
        start,
        camera,
        input,
        movement,
        settle,
        _,
    ] = body(program, fade, "cinematic_fade_to_black")?
    else {
        return Err(bad());
    };
    let fade_ticks = black(black_out)?;
    if fade_ticks <= 0
        || sleep(hold)? != fade_ticks
        || !start.builtin("cinematic_start")
        || !flag(camera, "camera_control", true)
        || !flag(input, "player_enable_input", false)
        || !flag(movement, "player_disable_movement", false)
    {
        return Err(bad());
    }
    Ok([sleep(lead)?, sleep(pre)?, fade_ticks, sleep(settle)?])
}
