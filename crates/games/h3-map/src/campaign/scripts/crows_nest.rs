//! Crow's Nest, insertion zero. Bind the player route through the
//! Hangar A entrance save and the first three position gates.
use super::{Expr, Kind, Mission, Program, Result, Wait, invalid, player_wait, wait};
use crate::campaign::transition::Switch;
use crate::{FourCc, H3Map};
use std::io::{Read, Seek};

mod hangar;
mod return_path;
pub use hangar::*;
pub use return_path::ReturnPath;

/// Mission startup script.
pub const MISSION: &str = "mission_base";
/// Dormant cinematic insertion script.
pub const INSERTION: &str = "cin_base_insertion";
/// First command centre encounter.
pub const COMMAND: &str = "020_command_center_start";
/// First cave encounter.
pub const CAVE: &str = "020_01_cave_a";
/// First highway encounter.
pub const HIGHWAY: &str = "020_02_highway_a";
/// Player trigger for the highway encounter.
pub const HIGHWAY_VOLUME: &str = "highway_a_start_trig";
/// Independent chapter title script.
pub const TITLE: &str = "020_title1";
/// Thread that announces the initial objective.
pub const OFFER: &str = "obj_init_set";
/// Global that records encounter progress.
pub const CONTROL: &str = "base_obj_control";
/// Global that selects the mission insertion.
pub const INSERTION_INDEX: &str = "g_insertion_index";
/// Command centre door closed at the end of the cinematic.
pub const DOOR: &str = "command_center_cin_door";
/// Player trigger for the cave encounter.
pub const CAVE_VOLUME: &str = "cave_a_start_trig";
/// Player trigger for the initial objective.
pub const MARINES: &str = "command_center_intro_marines";
/// Player trigger that resumes the cave thread.
pub const RESUME: &str = "cave_a_marine_1";

/// Calls validated in direct script order, including the opposite order
/// of game_save and set in the two encounters.
#[derive(Debug)]
pub struct CommandCenter {
    /// Directed team allegiances from the insertion script.
    pub alliances: Vec<[u16; 2]>,
    /// Index of the helper that releases the camera and fades in.
    pub handoff: usize,
    /// Index in the scenario object name table.
    pub door: usize,
    /// Command centre progress value.
    pub command_control: i16,
    /// Cave A progress value.
    pub cave_control: i16,
    /// Mission wait for Cave A.
    pub cave: Wait,
    /// Cave A player wait after its checkpoint.
    pub resume: Wait,
    /// Mission wait for Highway A.
    pub highway: Wait,
    /// Highway A progress value.
    pub highway_control: i16,
    /// Hangar A starts under a separate zone and entrance guard.
    pub hangar: Hangar,
    /// First automatic zone change after insertion.
    pub switch: Switch,
    /// Title delays in source ticks.
    pub title_waits: Vec<i16>,
    /// The volume branch of obj_init_set. The other branch depends on
    /// Miranda's dialogue finishing, which the direct opening omits.
    pub objective: Wait,
    /// Ticks before the objective is shown.
    pub objective_delay: i16,
    /// Objective slot shown after the delay.
    pub objective_index: u32,
}

fn index(body: &[Expr], name: &str) -> Result<usize> {
    let mut hits = body.iter().enumerate().filter(|(_, e)| e.builtin(name));
    match (hits.next(), hits.next()) {
        (Some((i, _)), None) => Ok(i),
        _ => Err(invalid(format!("expected one direct {name}"))),
    }
}

fn sleep(e: &Expr) -> Result<i16> {
    if e.builtin("sleep")
        && let [ticks] = e.args.as_slice()
        && let Some(n) = ticks.short()
        && n > 0
    {
        return Ok(n);
    }
    Err(invalid("invalid Crow's Nest sleep"))
}

fn close(e: &Expr, name: &str) -> Result<usize> {
    if e.builtin("device_set_position_immediate")
        && let [door, pos] = e.args.as_slice()
        && door.named(name)
        && door.ty == "device"
        && door.opcode == 76
        && let Kind::Literal(raw) = door.kind
        && pos.ty == "real"
        && pos.kind == Kind::Literal(0)
    {
        return Ok((raw >> 16) as usize);
    }
    Err(invalid("expected a named Crow’s Nest door closing"))
}

fn control(e: &Expr, slot: usize) -> Result<i16> {
    if e.builtin("set")
        && let [var, value] = e.args.as_slice()
        && var.kind == Kind::Global(slot)
        && var.named(CONTROL)
        && let Some(value) = value.short()
        && value > 0
    {
        return Ok(value);
    }
    Err(invalid("invalid command center objective control"))
}

fn save(e: &Expr) -> bool {
    e.builtin("game_save") && e.args.is_empty()
}

fn dispatch<'a>(
    body: &'a [Expr],
    insertion: usize,
    command: usize,
    cave: usize,
    highway: usize,
    hangar: usize,
) -> Result<[(&'a Expr, &'a Expr); 3]> {
    let mut groups = body
        .windows(8)
        .filter(|w| w[1].builtin("if") && w[1].args.get(1).is_some_and(|e| e.wakes(command)));
    let (Some([ready, first, gate, next, second, last, third, enter]), None) = (groups.next(), groups.next()) else {
        return Err(invalid("missing command center dispatch"));
    };
    let compare = |e: &Expr, op: &str, n| {
        e.builtin(op)
            && matches!(e.args.as_slice(), [lhs,rhs] if lhs.kind == Kind::Global(insertion) && rhs.short() == Some(n))
    };
    if !ready.builtin("sleep_until")
        || !matches!(ready.args.as_slice(), [c] if compare(c, ">=", 1))
        || !matches!(first.args.as_slice(), [c,_] if compare(c, "=", 1))
    {
        return Err(invalid("unexpected command center insertion guards"));
    }
    let stage = |gate: &'a Expr, branch: &Expr, index, script| {
        if gate.builtin("sleep_until")
            && gate.arg(0)?.builtin("or")
            && let [volume, alt] = gate.arg(0)?.args.as_slice()
            && compare(alt, ">=", index)
            && branch.builtin("if")
            && matches!(branch.args.as_slice(), [c,w] if compare(c, "<=", index) && w.wakes(script))
        {
            return Ok((gate, volume));
        }
        Err(invalid("unexpected Cave A, Highway A or Hangar A dispatch"))
    };
    Ok([stage(gate, next, 2, cave)?, stage(second, last, 3, highway)?, stage(third, enter, 4, hangar)?])
}

fn enabled_switch<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    command: &[Expr],
) -> Result<Switch> {
    let switch = p.mission_route(map, mission)?.automatic_switch(mission, 0, 1)?;
    if switch.to_mask != 0x103
        || mission.zones[1].name != "020_00_01_encounter"
        || switch.commit.len() != 1
        || switch.prepare.len() != 1
    {
        return Err(invalid("unexpected first Crow's Nest zone switch"));
    }
    let mut enabled = command
        .iter()
        .filter(|e| e.builtin("zone_set_trigger_volume_enable"));
    for volume in [&switch.prepare[0], &switch.commit[0]] {
        if volume.teleport_vehicles || !enabled.next().is_some_and(|e| {
            matches!(e.args.as_slice(),[name,on] if name.kind==Kind::Literal(volume.name_id)
                && name.ty=="string_id" && on.ty=="boolean" && matches!(on.kind,Kind::Literal(raw) if raw>>24==1))
        }) {
            return Err(invalid("command center does not enable the first switch"));
        }
    }
    Ok(switch)
}

/// Bind the canonical opening, never a mid-mission insertion.
pub fn command_center<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<CommandCenter> {
    if map.header().name != "020_base"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || !mission
            .zones
            .first()
            .is_some_and(|z| z.name == "020_06_00_cinematic" && z.mask == 0x121)
    {
        return Err(invalid("expected the Crow's Nest opening"));
    }
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing volumes"))?;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let startup = body(p.script(MISSION, "startup")?);
    let start = p.script("start", "static")?;
    let ins = p.script("ins_command_center_start", "static")?;
    let insertion = p.script(INSERTION, "dormant")?;
    let title = p.script(TITLE, "dormant")?;
    let offer = p.script(OFFER, "dormant")?;
    let command = p.script(COMMAND, "dormant")?;
    let cave = p.script(CAVE, "dormant")?;
    let highway = p.script(HIGHWAY, "dormant")?;
    let handoff = p.script("cinematic_fade_to_title", "static")?;
    let gameplay = p.script("cinematic_title_to_gameplay", "static")?;
    let clear = index(startup, "objectives_clear")?;
    if !startup[clear..].iter().any(|e| e.builtin("if")
        && matches!(e.args.as_slice(), [_, run, _] if run.kind == Kind::Call(start)))
        || !body(start).iter().any(|e| e.builtin("if")
            && matches!(e.args.as_slice(), [cond, branch, _] if cond.builtin("=")
                && matches!(cond.args.as_slice(), [get,n] if get.builtin("game_insertion_point_get") && n.short()==Some(0))
                && branch.builtin("begin") && matches!(branch.args.as_slice(), [call] if call.kind == Kind::Call(ins))))
    {
        return Err(invalid("missing insertion zero"));
    }
    let mut alliances = Vec::new();
    for e in startup[..clear].iter().filter(|e| e.builtin("ai_allegiance")) {
        let team = |e: &Expr| match e.kind {
            Kind::Literal(raw) if e.ty == "team" => Ok((raw >> 16) as u16),
            _ => Err(invalid("expected an allegiance team")),
        };
        alliances.push([team(e.arg(0)?)?, team(e.arg(1)?)?]);
    }
    let [.., wake, finished, set] = body(ins) else {
        return Err(invalid("truncated command center insertion"));
    };
    let slot = set.global_set(INSERTION_INDEX)?;
    if !wake.wakes(insertion)
        || !finished.builtin("sleep_until")
        || !finished.arg(0)?.builtin("script_finished")
        || !finished.arg(0)?.arg(0)?.named(INSERTION)
        || finished.arg(1)?.short() != Some(1)
        || p.globals[slot].root.short() != Some(0)
    {
        return Err(invalid("expected the completed command center insertion"));
    }
    let [.., show, init, shut, fade] = body(insertion) else {
        return Err(invalid("missing command handoff"));
    };
    let door = close(shut, DOOR)?;
    if !show.wakes(title)
        || !init.wakes(offer)
        || fade.kind != Kind::Call(handoff)
        || !matches!(body(title), [caption,go] if caption.builtin("cinematic_set_title") && go.kind == Kind::Call(gameplay))
    {
        return Err(invalid("unexpected command center handoff"));
    }
    let play = body(gameplay);
    if index(play, "game_save")? + 1 != play.len() || !play.last().is_some_and(save) {
        return Err(invalid("missing title checkpoint"));
    }
    let title_waits = play
        .iter()
        .filter(|e| e.builtin("sleep"))
        .map(sleep)
        .collect::<Result<Vec<_>>>()?;
    let global = p
        .globals
        .iter()
        .position(|g| g.name == CONTROL && g.root.short() == Some(0))
        .ok_or_else(|| invalid("missing command center control"))?;
    let [segment, closed, set, request, ..] = body(command) else {
        return Err(invalid("truncated command center encounter"));
    };
    if !segment.builtin("data_mine_set_mission_segment") || close(closed, DOOR)? != door || !save(request) {
        return Err(invalid("missing command center checkpoint"));
    }
    let command_control = control(set, global)?;
    let hangar_script = p.script(HANGAR, "dormant")?;
    let [(gate, test), (next, trigger), (begin, player)] =
        dispatch(startup, slot, command, cave, highway, hangar_script)?;
    let start = player_wait(map, volumes, begin, player, HANGAR_START)?;
    if start.interval != 1 {
        return Err(invalid("unexpected Hangar A dispatch interval"));
    }
    let hangar = hangar::read(map, mission, p, volumes, global, start, body(hangar_script))?;
    let switch = enabled_switch(map, mission, p, body(command))?;
    let [marker, save_call, advance, ..] = body(highway) else {
        return Err(invalid("truncated highway encounter"));
    };
    if !marker.builtin("data_mine_set_mission_segment") || !save(save_call) {
        return Err(invalid("missing highway checkpoint"));
    }
    let highway_control = control(advance, global)?;
    let highway = player_wait(map, volumes, next, trigger, HIGHWAY_VOLUME)?;
    let entry = player_wait(map, volumes, gate, test, CAVE_VOLUME)?;
    let [segment, request, set, rest @ ..] = body(cave) else {
        return Err(invalid("truncated cave encounter"));
    };
    if !segment.builtin("data_mine_set_mission_segment") || !save(request) {
        return Err(invalid("missing cave checkpoint"));
    }
    let cave_control = control(set, global)?;
    let resume = rest
        .iter()
        .find(|e| e.builtin("sleep_until"))
        .ok_or_else(|| invalid("missing cave continuation"))?;
    let resume = wait(map, volumes, resume, RESUME)?;
    let objective = body(offer);
    let i = index(objective, "sleep_until")?;
    let [gate, delay, show, ..] = &objective[i..] else {
        return Err(invalid("truncated initial objective"));
    };
    let [dialogue, volume] = gate.arg(0)?.args.as_slice() else {
        return Err(invalid("missing objective alternatives"));
    };
    let Kind::Global(miranda) = dialogue.arg(0)?.kind else {
        return Err(invalid("missing Miranda global"));
    };
    if !gate.arg(0)?.builtin("or")
        || !dialogue.builtin("=")
        || !dialogue.arg(0)?.named("miranda_done")
        || !matches!(dialogue.arg(1)?.kind, Kind::Literal(v) if v >> 24 == 1)
        || !matches!(p.globals[miranda].root.kind, Kind::Literal(v) if v >> 24 == 0)
        || !delay.builtin("if")
        || delay.args.len() != 2
        || !show.builtin("objectives_show_up_to")
        || show.arg(0)?.ty != "long"
    {
        return Err(invalid("unexpected initial objective"));
    }
    let objective = player_wait(map, volumes, gate, volume, MARINES)?;
    player_wait(map, volumes, gate, delay.arg(0)?, MARINES)?;
    let objective_delay = sleep(delay.arg(1)?)?;
    let Kind::Literal(objective_index @ 0..=4) = show.arg(0)?.kind else {
        return Err(invalid("objective outside Halo 2's campaign slots"));
    };
    Ok(CommandCenter {
        alliances,
        handoff,
        door,
        command_control,
        cave_control,
        cave: entry,
        resume,
        highway,
        highway_control,
        hangar,
        switch,
        title_waits,
        objective,
        objective_delay,
        objective_index,
    })
}
