//! The first insertion keeps its outbound zones enabled until the rescue.
//! Mission dispatch and encounter progress are separate threads throughout.
use super::*;
use crate::campaign::scripts::insertion::start;

pub(crate) const ZONES: [&str; 7] = [
    "set_intro_halls",
    "set_pelican_hill",
    "set_bridge",
    "set_prisoner",
    "set_reactor",
    "set_bridge_return",
    "set_pelican_hill_return",
];

/// Source counter names in the order used by the outbound encounters.
pub const CONTROLS: [&str; 7] = [
    "g_hab_obj_control",
    "g_br_obj_control",
    "g_hc_obj_control",
    "g_pr_obj_control",
    "g_hd_obj_control",
    "g_re_obj_control",
    "g_is_obj_control",
];

/// The actual sleep, assignment target and direct checkpoint after it.
#[derive(Debug)]
pub struct Gate {
    /// Index into [CONTROLS], including the cross-thread write in Prisoner.
    pub counter: usize,
    /// The `tv_<prefix>_NN` volume wait, the value it assigns and whether a save follows.
    pub objective: Objective,
}

/// A dormant script woken by the mission, with an unconditional entry save.
#[derive(Debug)]
pub struct Encounter {
    /// The dormant encounter script, such as `enc_halls_a_b`.
    pub name: &'static str,
    /// The `tv_<script>` volume the mission waits on before waking it.
    pub trigger: String,
    /// The mission's player wait on `trigger`.
    pub enter: Wait,
    /// The encounter's volume gates, in script order.
    pub gates: Vec<Gate>,
}

// Script name, objective volume prefix and direct save after each gate.
const STAGES: [(&str, &str, &[bool]); 7] = [
    (
        "enc_halls_a_b",
        "hab",
        &[true, false, false, true, true, true],
    ),
    ("enc_bridge", "br", &[true; 5]),
    ("enc_hall_c", "hc", &[true; 6]),
    ("enc_prisoner", "pr", &[true; 4]),
    ("enc_hall_d", "hd", &[true]),
    ("enc_reactor", "re", &[true; 6]),
    ("enc_inner_sanctum", "is", &[true]),
];

/// Resolve the mission branch for insertion zero only. A caller supplying
/// a prefix gets just the encounters supported by its geometry.
pub fn outbound<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    steps: &[&Switch],
) -> Result<Vec<Encounter>> {
    let count = match steps.len() {
        0 | 1 => return Ok(Vec::new()),
        2 => 2,
        3 => 4,
        4..=6 => 7,
        _ => return Err(invalid("unsupported Cortana return route")),
    };
    let startup = &p.scripts[p.script(THREADS[0], "startup")?].root.args;
    let route = p.mission_route(map, mission)?;
    if steps.len() > 4 {
        rescue::validate_return(map, mission, p, steps)?;
    }
    for (i, step) in steps.iter().take(4).enumerate() {
        let source = route.automatic_switch(mission, i, i + 1)?;
        if step.from != i
            || step.to != i + 1
            || mission.zones[step.to].name != ZONES[step.to]
            || source.members != step.members
            || source.prepare.is_empty()
            || source.prepare != step.prepare
            || source.commit != step.commit
            || step.prepare.iter().chain(&step.commit).any(|v| {
                v.teleport_vehicles
                    || startup.iter().any(|e| {
                        e.builtin("zone_set_trigger_volume_enable")
                            && e.args
                                .first()
                                .is_some_and(|arg| arg.kind == Kind::Literal(v.name_id))
                    })
            })
        {
            return Err(invalid("unexpected Cortana outbound zone switch"));
        }
    }
    let insertion = p.script(THREADS[1], "static")?;
    let startup = start(p, startup, insertion)?;
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing Cortana trigger volumes"))?;
    let global = |name: &str| {
        let mut ids = p.globals.iter().enumerate().filter(|(_, g)| g.name == name);
        match (ids.next(), ids.next()) {
            (Some((i, g)), None) if g.root.short() == Some(0) => Ok(i),
            _ => Err(invalid(format!("expected zero Cortana short {name}"))),
        }
    };
    let index = global(GLOBALS[0])?;
    let mut out = Vec::new();
    for (i, &(name, prefix, saves)) in STAGES.iter().take(count).enumerate() {
        let slot = p.script(name, "dormant")?;
        let guard = |e: &Expr, op: &str| {
            e.builtin(op)
                && matches!(e.args.as_slice(), [var, n] if var.kind == Kind::Global(index)
                    && n.short() == Some(i as i16 + 3))
        };
        let at = 4 + 2 * i;
        let Some([wait, branch]) = startup.get(at..at + 2) else {
            return Err(invalid("truncated Cortana outbound dispatch"));
        };
        let or = wait.arg(0)?;
        if !or.builtin("or")
            || !matches!(or.args.as_slice(), [_, alt] if guard(alt, ">="))
            || !branch.builtin("if")
            || !matches!(branch.args.as_slice(), [check, wake] if guard(check, "<=") && wake.wakes(slot))
        {
            return Err(invalid(format!("invalid Cortana dispatch for {name}")));
        }
        let trigger = format!("tv_{name}");
        let enter = player_wait(map, volumes, wait, or.arg(0)?, &trigger)?;
        let [segment, diag, request, body @ ..] = p.scripts[slot].root.args.as_slice() else {
            return Err(invalid(format!("truncated {name}")));
        };
        if !segment.builtin("data_mine_set_mission_segment")
            || !diag.builtin("if")
            || !save(request)
            || body
                .iter()
                .any(|e| e.builtin("sleep") || e.builtin("sleep_forever"))
            || body.iter().filter(|e| e.builtin("game_save")).count()
                != saves.iter().filter(|&&s| s).count()
        {
            return Err(invalid(format!("unexpected saves or delays in {name}")));
        }
        let mut waits = body
            .iter()
            .enumerate()
            .filter(|(_, e)| e.builtin("sleep_until"));
        let mut gates = Vec::new();
        for (j, &checkpoint) in saves.iter().enumerate() {
            let value = j as i16 + 1;
            let volume = format!("tv_{prefix}_{value:02}");
            let Some((k, row)) = waits.next() else {
                return Err(invalid(format!("missing gate {volume}")));
            };
            // The Prisoner thread actually writes Hall D's variable at
            // 04. Encounters overlap, so preserve the two writers.
            let counter = if (prefix, value) == ("pr", 4) {
                i + 1
            } else {
                i
            };
            if assignment(&body[k..], &volume, global(CONTROLS[counter])?, value)? != checkpoint {
                return Err(invalid(format!("misplaced checkpoint after {volume}")));
            }
            let condition = row.arg(0)?;
            let (test, alternative) = if (prefix, value) == ("re", 3) {
                // 04 satisfies this OR, then the script tests 04 again.
                let [a, b] = condition.args.as_slice() else {
                    return Err(invalid("missing alternate Reactor volume"));
                };
                if !condition.builtin("or") {
                    return Err(invalid("unexpected Reactor volume condition"));
                }
                (
                    a,
                    Some((
                        "tv_re_04".to_owned(),
                        player_wait(map, volumes, row, b, "tv_re_04")?,
                    )),
                )
            } else {
                (condition, None)
            };
            let gate = player_wait(map, volumes, row, test, &volume)?;
            gates.push(Gate {
                counter,
                objective: Objective {
                    name: volume,
                    gate,
                    alternative,
                    value,
                    save: checkpoint,
                },
            });
        }
        if waits.next().is_some() {
            return Err(invalid(format!("unexpected gate in {name}")));
        }
        out.push(Encounter {
            name,
            trigger,
            enter,
            gates,
        });
    }
    Ok(out)
}
