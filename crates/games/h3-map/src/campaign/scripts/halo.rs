//! Halo, insertion zero. These encounters all start in the first zone.
//! The mission tests its own entry volumes independently of the dialogue
//! volumes that advance halo_obj_control in each encounter.
use super::insertion::{alliances, first_objective, poll, save, start, title};
use super::{Expr, Kind, Mission, Objective, Program, Result, Wait, invalid, player_wait, wait};
use crate::{FourCc, H3Map};
pub mod ziggurat;
use std::io::{Read, Seek};

/// Mission, opening, title, objective and encounter script names.
pub const THREADS: [&str; 7] = [
    "mission_halo",
    "cin_halo_intro",
    "120_title1",
    "obj_ziggurat_set",
    "120_01_crash_site",
    "120_02_drop_down",
    "120_03_valley_floor",
];
/// Insertion index followed by the encounter counter shared by all three scripts.
pub const GLOBALS: [&str; 2] = ["g_insertion_index", "halo_obj_control"];
/// Dispatch conditions and the final wait bound in each of the last two encounters.
pub const VOLUMES: [&str; 4] = [
    "120_02_drop_down_start",
    "120_03_valley_floor_start",
    "cor_dialog_trig03",
    "120_03_flood_attack",
];

/// The opening sequence before the Ziggurat.
#[derive(Debug)]
pub struct CrashSite {
    /// All directed team allegiances, including the Sentinels.
    pub alliances: Vec<[u16; 2]>,
    /// Camera handoff script invoked after the title wake.
    pub handoff: usize,
    /// Title waits before and after movement release.
    pub title_waits: [Vec<i16>; 2],
    /// Delay from the title wake to objective slot zero.
    pub objective_delay: i16,
    /// Polling interval on the opening script completion test.
    pub finished_interval: i16,
    /// The Drop Down and Valley Floor entry waits.
    pub dispatch: [Wait; 2],
    /// Initial objective control assignments in encounter order.
    pub initial: [i16; 3],
    /// Subsequent control assignments in Crash Site and Drop Down.
    pub paths: [Vec<Objective>; 2],
    /// Last Drop Down dialogue volume and the Valley Floor checkpoint.
    pub last: [Wait; 2],
}

fn control(e: &Expr, slot: usize) -> Result<i16> {
    if e.builtin("set")
        && let [var, n] = e.args.as_slice()
        && var.kind == Kind::Global(slot)
        && let Some(value) = n.short()
        && value > 0
    {
        return Ok(value);
    }
    Err(invalid("expected Halo objective control assignment"))
}

fn route(body: &[Expr]) -> Vec<&Expr> {
    body.iter()
        .filter(|e| {
            e.builtin("sleep_until")
                || e.builtin("game_save")
                || (e.builtin("set") && e.args.first().is_some_and(|v| v.named(GLOBALS[1])))
        })
        .collect()
}

/// Verify the direct opening, following the script wake before the index
/// change and retaining the independent encounter and title checkpoints.
pub fn crash_site<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
) -> Result<CrashSite> {
    if map.header().name != "120_halo"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || !mission
            .zones
            .first()
            .is_some_and(|z| z.name == "120_00_01_02" && z.mask == 7)
    {
        return Err(invalid("expected the Halo crash site"));
    }
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing Halo volumes"))?;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let [main, intro, caption, offer, first, second, third] = THREADS;
    let startup = body(p.script(main, "startup")?);
    let insertion = p.script("ins_crash_site", "static")?;
    let cinematic = p.script(intro, "dormant")?;
    let display = p.script(caption, "dormant")?;
    let objective = p.script(offer, "dormant")?;
    let crash = p.script(first, "dormant")?;
    let drop_down = p.script(second, "dormant")?;
    let valley = p.script(third, "dormant")?;
    let handoff = p.script("cinematic_fade_to_title", "static")?;
    let gameplay = p.script("cinematic_title_to_gameplay", "static")?;
    let [zone, wake, set] = body(insertion) else {
        return Err(invalid("truncated crash site insertion"));
    };
    let index = set.global_set(GLOBALS[0])?;
    if p.globals[index].root.short()!=Some(0) || !wake.wakes(cinematic) || !zone.builtin("if")
        || !zone.arg(1)?.args.last().is_some_and(|e|e.builtin("switch_zone_set")
            && matches!(e.args.as_slice(),[z] if z.named("120_00_01_02") && z.kind==Kind::Literal(0xffff)))
        || !matches!(body(cinematic),[..,show,_,_,fade] if show.wakes(display) && fade.kind==Kind::Call(handoff))
        || !matches!(body(display),[goal,label,go] if goal.wakes(objective) && label.builtin("cinematic_set_title") && go.kind==Kind::Call(gameplay)){
        return Err(invalid("invalid Halo title handoff"))
    }

    let [ready, a, b_gate, b, c_gate, c, ..] = start(p, startup, insertion)? else {
        return Err(invalid("truncated Halo dispatch"));
    };
    let compare = |e: &Expr, op: &str, n| {
        e.builtin(op)
            && matches!(e.args.as_slice(),[var,value] if var.kind==Kind::Global(index) && value.short()==Some(n))
    };
    let branch = |e: &Expr, op: &str, n, target| {
        e.builtin("if")
            && matches!(e.args.as_slice(),[cond,wake] if compare(cond,op,n) && wake.wakes(target))
    };
    // ins_crash_site writes one synchronously. Its first unperiodised test
    // succeeds immediately, even while the cinematic thread is live.
    if !ready.builtin("sleep_until")
        || !matches!(ready.args.as_slice(),[test] if compare(test,">=",1))
        || !branch(a, "=", 1, crash)
        || !branch(b, "<=", 2, drop_down)
        || !branch(c, "<=", 3, valley)
    {
        return Err(invalid("invalid Halo insertion guards"));
    }
    let entry = |e: &Expr, n, name: &str| {
        let either = e.arg(0)?;
        if !either.builtin("or") || !matches!(either.args.as_slice(),[_,alt] if compare(alt,">=",n))
        {
            return Err(invalid(format!("invalid {name} dispatch")));
        }
        player_wait(map, volumes, e, either.arg(0)?, name)
    };
    let dispatch = [entry(b_gate, 2, VOLUMES[0])?, entry(c_gate, 3, VOLUMES[1])?];
    let slot = p
        .globals
        .iter()
        .position(|g| g.name == GLOBALS[1] && g.root.short() == Some(0))
        .ok_or_else(|| invalid("missing Halo objective control"))?;
    let crash = route(body(crash));
    let drop_down = route(body(drop_down));
    let valley = route(body(valley));
    let (
        [finished, ten, request, crash @ ..],
        [twenty, drop_down @ .., end],
        [thirty, attack, checkpoint],
    ) = (crash.as_slice(), drop_down.as_slice(), valley.as_slice())
    else {
        return Err(invalid("truncated Halo objective sequence"));
    };
    let test = finished.arg(0)?;
    if !test.builtin("script_finished")
        || !matches!(test.args.as_slice(),[name] if name.named(intro) && name.ty=="string")
        || !save(request)
        || !save(checkpoint)
    {
        return Err(invalid("invalid Halo opening checkpoint"));
    }
    let path = |rows: &[&Expr], names: &[&str]| -> Result<Vec<Objective>> {
        if rows.len() != 2 * names.len() {
            return Err(invalid("unexpected Halo objective count"));
        }
        rows.chunks_exact(2)
            .zip(names)
            .map(|(pair, &name)| {
                Ok(Objective {
                    name: name.to_owned(),
                    gate: wait(map, volumes, pair[0], name)?,
                    alternative: None,
                    value: control(pair[1], slot)?,
                    save: false,
                })
            })
            .collect()
    };
    let paths = [
        path(
            crash,
            &[
                "cor_dialog_trig01",
                "cor_dialog_trig01a",
                "cor_dialog_trig01b",
                "cor_dialog_trig01c",
            ],
        )?,
        path(
            drop_down,
            &[
                "cor_dialog_trig02",
                "cor_dialog_trig02a",
                "cor_dialog_trig02b",
            ],
        )?,
    ];
    Ok(CrashSite {
        alliances: alliances(startup)?,
        handoff,
        title_waits: title(body(gameplay))?,
        objective_delay: first_objective(body(objective))?,
        finished_interval: poll(finished)?,
        initial: [
            control(ten, slot)?,
            control(twenty, slot)?,
            control(thirty, slot)?,
        ],
        dispatch,
        paths,
        last: [
            wait(map, volumes, end, VOLUMES[2])?,
            wait(map, volumes, attack, VOLUMES[3])?,
        ],
    })
}
