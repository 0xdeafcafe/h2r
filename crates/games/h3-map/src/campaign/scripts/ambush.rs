//! The Ambush and Transition B run on a single encounter thread. The
//! mission thread can still dispatch the dam before this thread finishes.
use super::*;

/// The `enc_brute_ambush` encounter: its entrance, five volume gates and
/// the transition to the dam.
#[derive(Debug)]
pub struct Ambush {
    /// Insertion seven in mission_jungle, independent of Path B's control.
    pub entrance: Wait,
    /// Any player volume in a row advances one step. A checkpoint request
    /// precedes each assignment, unlike the Transition B assignments.
    pub gates: [Vec<(&'static str, Wait)>; 5],
    /// Four direct waits leading to the dam, with two trailing saves.
    pub transition: Vec<Objective>,
}

const A: &str = "tv_ba_01";
const AB: &str = "tv_ba_01_02";
const BCD: &str = "tv_ba_02_03_04";
const BCDE: &str = "tv_ba_02_03_04_05";
const C: &str = "tv_ba_03";
const X: &str = "tv_ba_03_04_05a";
const Y: &str = "tv_ba_03_04_05b";
const Z: &str = "tv_ba_03_04_05c";

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    volumes: &[Struct],
    source: &OpeningScripts,
    main: &Expr,
    wake: usize,
) -> Result<Ambush> {
    let p = &source.program;
    let script = p.script("enc_brute_ambush", "dormant")?;
    let entrance = insertion_gate(
        map,
        volumes,
        main,
        source.insertion_global,
        wake,
        script,
        7,
        "tv_enc_brute_ambush",
    )?;
    let global = |name: &str| {
        p.globals
            .iter()
            .position(|g| g.name == name && g.root.short() == Some(0))
            .ok_or_else(|| invalid(format!("missing {name} initializer")))
    };
    let control = global("g_ba_obj_control")?;
    let transition = global("g_tb_obj_control")?;
    let body = &p.scripts[script].root.args;
    let saves = body
        .iter()
        .enumerate()
        .filter_map(|(i, e)| (e.builtin("game_save") && e.args.is_empty()).then_some(i));
    let waits = body
        .iter()
        .enumerate()
        .filter_map(|(i, e)| e.builtin("sleep_until").then_some(i));
    if body.len() != 72
        || !saves.eq([2, 28, 34, 40, 46, 53, 64, 71])
        || !waits.eq([26, 32, 38, 44, 51, 56, 61, 65, 68])
        || !body[21].wakes(p.script("ai_ba_jackal_spawn", "dormant")?)
        || !body[22].builtin("sleep")
        || body[22].arg(0)?.short() != Some(1)
        || !body[37].builtin("set")
        || !body[37].arg(0)?.named("g_ba_johnson_objective")
        || body[37].arg(1)?.kind != Kind::Literal(0x01ff_ffff)
    {
        return Err(invalid("unexpected Brute Ambush entry or checkpoint order"));
    }
    let mut gates = std::array::from_fn(|_| Vec::new());
    for (i, (at, names)) in [
        (26, &[A, AB][..]),
        (32, &[AB, BCD, BCDE]),
        (38, &[C, BCD, BCDE, X, Y, Z]),
        (44, &[BCD, BCDE, X, Y, Z]),
        (51, &[BCDE, X, Y, Z]),
    ]
    .into_iter()
    .enumerate()
    {
        let wait = &body[at];
        let either = wait.arg(0)?;
        let debug = &body[at + 1];
        let set = &body[at + 3];
        if !either.builtin("or")
            || either.args.len() != names.len()
            || !debug.builtin("if")
            || !debug.arg(0)?.named("debug")
            || !debug.arg(1)?.builtin("print")
            || !set.builtin("set")
            || set.args.len() != 2
            || set.arg(0)?.kind != Kind::Global(control)
            || set.arg(1)?.short() != Some(i as i16 + 1)
        {
            return Err(invalid(format!("invalid Brute Ambush gate {}", i + 1)));
        }
        for (test, &name) in either.args.iter().zip(names) {
            let gate = player_wait(map, volumes, wait, test, name)?;
            if gate.interval != 5 {
                return Err(invalid(format!("unexpected poll period for {name}")));
            }
            gates[i].push((name, gate));
        }
    }
    let transition = objectives(map, volumes, &body[56..], "tb", 1..=4, transition)?;
    if entrance.interval != 1
        || transition
            .iter()
            .any(|g| g.alternative.is_some() || g.gate.interval != 1)
    {
        return Err(invalid(
            "unexpected Brute Ambush entrance or Transition B wait",
        ));
    }
    Ok(Ambush {
        entrance,
        gates,
        transition,
    })
}
