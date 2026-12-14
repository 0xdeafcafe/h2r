//! The two route forks re-test their volumes after waking. If neither
//! test still holds, the first fork chooses 2 and the second chooses 5.
use super::*;

/// Verified source waits, in encounter order.
#[derive(Debug)]
pub struct GruntCamp {
    /// Parallel dispatch from mission_jungle at insertion three.
    pub entrance: Wait,
    /// Initial approach after the sleeper placements.
    pub initial: Wait,
    /// Player arms of each objective, preserving the short-circuit order.
    pub gates: [Vec<(&'static str, Wait)>; 5],
}

fn check_choice<R: Read + Seek>(
    map: &H3Map<R>,
    volumes: &[Struct],
    wait: &Expr,
    mut row: &Expr,
    global: usize,
    names: &[&str],
    values: [i16; 3],
) -> Result<()> {
    for (i, value) in values.into_iter().enumerate() {
        let [condition, body, otherwise] = row.args.as_slice() else {
            return Err(invalid("missing Grunt Camp objective choice"));
        };
        if !row.builtin("if") {
            return Err(invalid("invalid Grunt Camp objective branch"));
        }
        if i < 2 {
            player_wait(map, volumes, wait, condition, names[i])?;
        } else if condition.kind != Kind::Literal(0x01ff_ffff)
            || condition.ty != "boolean"
            || otherwise.ty != "void"
            || otherwise.kind != Kind::Literal(0)
        {
            return Err(invalid("invalid Grunt Camp objective default"));
        }
        let block = body.arg(0)?;
        let set = block.arg(0)?;
        if !body.builtin("begin")
            || body.args.len() != 1
            || !block.builtin("begin")
            || block.args.len() != 2
            || !block.arg(1)?.builtin("if")
            || !block.arg(1)?.arg(0)?.named("debug")
            || !block.arg(1)?.arg(1)?.builtin("print")
            || !set.builtin("set")
            || set.args.len() != 2
            || set.arg(0)?.kind != Kind::Global(global)
            || set.arg(1)?.short() != Some(value)
        {
            return Err(invalid("invalid Grunt Camp objective assignment"));
        }
        row = otherwise;
    }
    Ok(())
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    volumes: &[Struct],
    source: &OpeningScripts,
    main: &Expr,
    wake: usize,
) -> Result<GruntCamp> {
    let program = &source.program;
    let script = program.script("enc_grunt_camp", "dormant")?;
    let entrance = insertion_gate(
        map,
        volumes,
        main,
        source.insertion_global,
        wake,
        script,
        3,
        "tv_enc_grunt_camp",
    )?;
    let body = &program.scripts[script].root.args;
    let g = program
        .globals
        .iter()
        .position(|g| g.name == "g_gc_obj_control" && g.root.short() == Some(0))
        .ok_or_else(|| invalid("missing Grunt Camp control initializer"))?;
    let saves: Vec<_> = body
        .iter()
        .enumerate()
        .filter_map(|(i, e)| (e.builtin("game_save") && e.args.is_empty()).then_some(i))
        .collect();
    let waits: Vec<_> = body
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.builtin("sleep_until").then_some(i))
        .collect();
    if saves != [2, 28, 32, 35, 41, 47]
        || waits != [23, 25, 30, 33, 38, 44]
        || body.len() != 48
        || !body[19].builtin("sleep")
        || body[19].arg(0)?.short() != Some(1)
        || !body[6].wakes(program.script("ai_gc_cov_reinforcements", "dormant")?)
        || !body[7].wakes(program.script("ai_gc_jackal_spawn", "dormant")?)
    {
        return Err(invalid("unexpected Grunt Camp placement or save order"));
    }
    let initial = wait(map, volumes, &body[23], "tv_gc_ini_01")?;
    let mut gates = std::array::from_fn(|_| Vec::new());
    for (i, (at, names)) in [
        (25, &["tv_gc_01"][..]),
        (30, &["tv_gc_02", "tv_gc_03"]),
        (33, &["tv_gc_04", "tv_gc_05"]),
        (38, &["tv_gc_06a", "tv_gc_06b", "tv_gc_06c"]),
        (44, &["tv_gc_07a", "tv_gc_07b"]),
    ]
    .into_iter()
    .enumerate()
    {
        let row = &body[at];
        let or = row.arg(0)?;
        if !or.builtin("or") || or.args.len() != names.len() + usize::from(i == 0) {
            return Err(invalid("invalid Grunt Camp objective condition"));
        }
        for (&name, arm) in names.iter().zip(&or.args) {
            gates[i].push((name, player_wait(map, volumes, row, arm, name)?));
        }
        if i == 0 {
            let compare = or.arg(1)?;
            let status = compare.arg(0)?;
            if !compare.builtin(">=")
                || compare.args.len() != 2
                || compare.arg(1)?.short() != Some(4)
                || !status.builtin("ai_combat_status")
                || status.args.len() != 1
                || !status.arg(0)?.named("obj_gc_covenant")
                || status.arg(0)?.kind != Kind::Literal(0xbfff_0008)
            {
                return Err(invalid("invalid Grunt Camp alert condition"));
            }
        }
        if i == 1 || i == 2 {
            let values = if i == 1 { [2, 3, 2] } else { [4, 5, 5] };
            check_choice(map, volumes, row, &body[at + 1], g, names, values)?;
        } else if !assignment(&body[at..], names[0], g, [1, 0, 0, 6, 7][i])? {
            return Err(invalid("missing Grunt Camp checkpoint"));
        }
    }
    Ok(GruntCamp {
        entrance,
        initial,
        gates,
    })
}
