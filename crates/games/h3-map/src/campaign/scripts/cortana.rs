//! Insertion zero and the outbound mission through the Inner Sanctum.
mod outbound;
pub mod rescue;
pub(crate) use outbound::ZONES;
pub use outbound::{CONTROLS, Encounter, Gate, outbound};
use super::insertion::{alliances, dispatch, first_objective, save, title};
use super::opening::assignment;
use super::{
    Expr, Kind, Mission, Objective, Program, Result, Wait, invalid, objectives, player_wait,
};
use crate::campaign::transition::Switch;
use crate::{FourCc, H3Map};
use std::io::{Read, Seek};

/// The mission, insertion, title, objective and two encounter scripts.
pub const THREADS: [&str; 6] = [
    "mission_highcharity",
    "ins_intro_halls",
    "110_title1",
    "objective_1_set",
    "enc_intro_halls",
    "enc_pelican_hill",
];
/// Source insertion index followed by the two encounter counters.
pub const GLOBALS: [&str; 3] = ["g_insertion_index", "g_ih_obj_control", "g_ph_obj_control"];
/// Player volume on the mission thread, separate from the zone switch.
pub const ENTRY: &str = "tv_enc_pelican_hill";

/// Authored actions running after the opening cinematic.
#[derive(Debug)]
pub struct IntroHalls {
    /// Directed team pairs before the insertion.
    pub alliances: Vec<[u16; 2]>,
    /// Directly called camera handoff script.
    pub handoff: usize,
    /// Title waits before and after movement release.
    pub title_waits: [Vec<i16>; 2],
    /// Delay before revealing the first objective.
    pub objective_delay: i16,
    /// Geometry change that supplies the Pelican Hill encounter.
    pub switch: Switch,
    /// Player-driven dispatch on the mission thread.
    pub enter: Wait,
    /// Intro Halls objective gates after its entry checkpoint.
    pub halls: Vec<Objective>,
    /// Pelican Hill objective gates after its own entry checkpoint.
    pub hill: Vec<Objective>,
}

fn encounter<'a>(p: &'a Program, script: usize, control: &str) -> Result<(&'a [Expr], usize)> {
    let body = &p.scripts[script].root.args;
    let [segment, diag, request, tail @ ..] = body.as_slice() else {
        return Err(invalid("truncated Cortana encounter"));
    };
    if !segment.builtin("data_mine_set_mission_segment") || !diag.builtin("if") || !save(request) {
        return Err(invalid("missing Cortana entry checkpoint"));
    }
    let start = tail
        .iter()
        .position(|e| e.builtin("sleep_until"))
        .ok_or_else(|| invalid("missing Cortana gates"))?;
    if tail[..start].iter().any(|e| save(e) || e.builtin("set")) {
        return Err(invalid("unexpected Cortana encounter prelude"));
    }
    let gates = &tail[start..];
    let global = gates
        .get(2)
        .ok_or_else(|| invalid("missing first objective"))?
        .global_set(control)?;
    if p.globals[global].root.short() != Some(0) {
        return Err(invalid("expected zero initial objective"));
    }
    Ok((gates, global))
}

/// Resolve insertion zero through both encounters. The caller decides whether
/// it has installed the geometry required by the second thread.
pub fn intro_halls<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
) -> Result<IntroHalls> {
    if map.header().name != "110_hc"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || !mission
            .zones
            .first()
            .is_some_and(|z| z.name == "set_intro_halls" && z.mask == 0xa1)
    {
        return Err(invalid("expected Cortana intro halls"));
    }
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing Cortana volumes"))?;
    let [main, insert, caption, offer, first, second] = THREADS;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let startup = body(p.script(main, "startup")?);
    let insertion = p.script(insert, "static")?;
    let display = p.script(caption, "dormant")?;
    let objective = p.script(offer, "dormant")?;
    let intro = p.script(first, "dormant")?;
    let pelican = p.script(second, "dormant")?;
    let handoff = p.script("cinematic_fade_to_title", "static")?;
    let gameplay = p.script("cinematic_title_to_gameplay", "static")?;
    let [.., set, fade, show, wake] = body(insertion) else {
        return Err(invalid("truncated Cortana insertion"));
    };
    let index = set.global_set(GLOBALS[0])?;
    if p.globals[index].root.short() != Some(0)
        || !body(insertion)
            .iter()
            .any(|e| e.builtin("objectives_clear") && e.args.is_empty())
        || fade.kind != Kind::Call(handoff)
        || !show.wakes(display)
        || !wake.wakes(objective)
        || !matches!(body(display),[label,go] if label.builtin("cinematic_set_title") && go.kind==Kind::Call(gameplay))
    {
        return Err(invalid("invalid Cortana insertion wake order"));
    }
    let (gate, test) = dispatch(p, startup, insertion, index, intro, pelican)?;
    let enter = player_wait(map, volumes, gate, test, ENTRY)?;
    let switch = p
        .mission_route(map, mission)?
        .automatic_switch(mission, 0, 1)?;
    if mission.zones[1].name != "set_pelican_hill"
        || switch.to_mask != 0x23
        || switch.prepare.is_empty()
        || switch.prepare.iter().chain(&switch.commit).any(|v| {
            v.teleport_vehicles
                || startup.iter().any(|e| {
                    e.builtin("zone_set_trigger_volume_enable")
                        && e.args
                            .first()
                            .is_some_and(|arg| arg.kind == Kind::Literal(v.name_id))
                })
        })
    {
        return Err(invalid("unexpected or scripted Pelican Hill entry"));
    }
    let (rows, control) = encounter(p, intro, GLOBALS[1])?;
    let halls = objectives(map, volumes, rows, "ih", 1..=5, control)?;
    if !halls
        .iter()
        .map(|step| step.save)
        .eq([false, true, false, false, true])
        || halls[0].alternative.is_none()
    {
        return Err(invalid("unexpected Intro Halls checkpoint order"));
    }
    let (rows, control) = encounter(p, pelican, GLOBALS[2])?;
    // Gate 1 accepts either numbered volume, then the source tests 02
    // again. The standard pair naming convention (01a/01b) does not apply.
    let first = &rows[0];
    let test = first.arg(0)?;
    let [left, right] = test.args.as_slice() else {
        return Err(invalid("missing alternate Pelican Hill gate"));
    };
    if !test.builtin("or") || !assignment(rows, "tv_ph_01", control, 1)? {
        return Err(invalid("missing first Pelican Hill checkpoint"));
    }
    let mut hill = vec![Objective {
        name: "tv_ph_01".to_owned(),
        gate: player_wait(map, volumes, first, left, "tv_ph_01")?,
        alternative: Some((
            "tv_ph_02".to_owned(),
            player_wait(map, volumes, first, right, "tv_ph_02")?,
        )),
        value: 1,
        save: true,
    }];
    hill.extend(objectives(map, volumes, &rows[4..], "ph", 2..=9, control)?);
    if hill.iter().any(|step| !step.save) {
        return Err(invalid("missing Pelican Hill checkpoint"));
    }
    Ok(IntroHalls {
        alliances: alliances(startup)?,
        handoff,
        title_waits: title(body(gameplay))?,
        objective_delay: first_objective(body(objective))?,
        switch,
        enter,
        halls,
        hill,
    })
}
