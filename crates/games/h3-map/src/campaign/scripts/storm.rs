//! The Storm, insertion zero. The mission dispatches the factory independently
//! of the intro's vehicle and section checkpoints.
use super::insertion::{alliances, dispatch, poll, save, sleep};
use super::{Expr, Kind, Mission, Program, Result, Wait, invalid, wait};
use crate::campaign::transition::Switch;
use crate::{FourCc, H3Map};
use std::io::{Read, Seek};

/// Mission startup script.
pub const MISSION: &str = "mission_voi";
/// Convoy introduction script.
pub const INTRO: &str = "intro";
/// Independent chapter title script.
pub const TITLE: &str = "040_title1";
/// Global that selects the mission insertion.
pub const INDEX: &str = "g_insertion_index";
/// Global that records encounter progress.
pub const WAVE: &str = "wave";
/// First factory encounter script.
pub const FACTORY: &str = "factory_a_start";
/// Player volume that starts the tank room.
pub const ENTRY: &str = "vol_tank_room_a_start";
/// First factory door.
pub const DOOR: &str = "factory_a_entry";

/// Source transition from the convoy to Factory A.
#[derive(Debug)]
pub struct FactoryA {
    /// Directed team allegiances from the insertion script.
    pub alliances: Vec<[u16; 2]>,
    /// Index of the helper that releases the camera and fades in.
    pub handoff: usize,
    /// Delay in ticks before the opening handoff.
    pub insertion_delay: i16,
    /// Title delays in source ticks.
    pub title_waits: Vec<i16>,
    /// First automatic zone change after insertion.
    pub switch: Switch,
    /// These are distinct polls in two scripts.
    pub dispatch_interval: i16,
    /// Polling interval for the separate checkpoint thread.
    pub save_interval: i16,
    /// Player wait for the first factory wave.
    pub enter: Wait,
    /// Index in the scenario object name table.
    pub door: usize,
    /// Ticks between door position checks.
    pub door_interval: i16,
}

fn active(e: &Expr) -> bool {
    e.builtin("=")
        && matches!(e.args.as_slice(),[zone,one] if zone.builtin("current_zone_set_fully_active") && zone.args.is_empty() && one.kind==Kind::Literal(1))
}

// Inline the four source player helpers only for this exact predicate. A
// single-player test would allow a checkpoint while a co-op player is aboard.
fn on_foot(p: &Program, gate: &Expr) -> Result<()> {
    let any = p.script("any_players_in_vehicle", "static")?;
    let condition = gate.arg(0)?;
    if !gate.builtin("sleep_until")
        || gate.args.len() != 1
        || !condition.builtin("not")
        || !matches!(condition.args.as_slice(), [call] if call.kind==Kind::Call(any))
    {
        return Err(invalid("expected the intro vehicle wait"));
    }
    let [or] = p.scripts[any].root.args.as_slice() else {
        return Err(invalid("invalid vehicle helper"));
    };
    if !or.builtin("or") || or.args.len() != 4 {
        return Err(invalid("expected four vehicle checks"));
    }
    for (i, test) in or.args.iter().enumerate() {
        let slot = p.script(&format!("player{i}"), "static")?;
        let cast = test.arg(0)?;
        let [unit] = p.scripts[slot].root.args.as_slice() else {
            return Err(invalid("expected a single Storm player lookup"));
        };
        let get = unit.arg(0)?;
        if !test.builtin("unit_in_vehicle")
            || test.args.len() != 1
            || !cast.builtin("unit")
            || !matches!(cast.args.as_slice(),[call] if call.kind==Kind::Call(slot))
            || !unit.builtin("unit")
            || unit.args.len() != 1
            || !get.builtin("list_get")
            || get.args.len() != 2
            || !get.arg(0)?.builtin("players")
            || !get.arg(0)?.args.is_empty()
            || get.arg(1)?.short() != Some(i as i16)
        {
            return Err(invalid("unexpected Storm player selection"));
        }
    }
    Ok(())
}

/// Read only the direct opening. A late insertion, a disabled switch or a
/// different convoy predicate requires a different conversion.
pub fn factory_a<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<FactoryA> {
    if map.header().name != "040_voi"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || !mission
            .zones
            .first()
            .is_some_and(|z| z.name == INTRO && z.mask == 1)
    {
        return Err(invalid("expected The Storm intro"));
    }
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(|| invalid("missing volumes"))?;
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let startup = body(p.script(MISSION, "startup")?);
    let insertion = p.script("ins_intro", "static")?;
    let intro = p.script(INTRO, "dormant")?;
    let factory = p.script(FACTORY, "dormant")?;
    let title = p.script(TITLE, "dormant")?;
    let handoff = p.script("cinematic_fade_to_title", "static")?;
    let gameplay = p.script("cinematic_title_to_gameplay_loc", "static")?;
    let [_, _, _, zone, delay, set, ..] = body(insertion) else {
        return Err(invalid("truncated Storm insertion"));
    };
    let index = set.global_set(INDEX)?;
    if !zone.builtin("switch_zone_set")
        || !zone.arg(0)?.named(INTRO)
        || !matches!(zone.arg(0)?.kind,Kind::Literal(raw) if raw>>16==0)
        || p.globals[index].root.short() != Some(0)
    {
        return Err(invalid("invalid Storm starting zone or insertion"));
    }
    let (gate, condition) = dispatch(p, startup, insertion, index, intro, factory)?;
    if !active(condition) {
        return Err(invalid("expected Storm active-zone dispatch"));
    }
    let dispatch_interval = poll(gate)?;
    let alliances = alliances(startup)?;
    let switch = p.mission_route(map, mission)?.automatic_switch(mission, 0, 1)?;
    if switch.to_mask != 3
        || mission.zones[1].name != "intro_faa"
        || switch.prepare.len() != 1
        || switch.commit.len() != 1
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
        return Err(invalid("unexpected or scripted Storm entry switch"));
    }
    let opening = body(intro);
    let [.., fade, show, _, vehicle, unload, nav, request, zone, second] = opening else {
        return Err(invalid("truncated Storm intro"));
    };
    let wave = opening[4].global_set(WAVE)?;
    if p.globals[wave].root.short() != Some(1)
        || fade.kind != Kind::Call(handoff)
        || !show.wakes(title)
        || !unload.wakes(p.script("intro_hog_unload", "dormant")?)
        || !nav.wakes(p.script("intro_nav_exit", "dormant")?)
        || !save(request)
        || !active(zone.arg(0)?)
        || !save(second)
    {
        return Err(invalid("unexpected Storm handoff or checkpoint sequence"));
    }
    on_foot(p, vehicle)?;
    let [lead, caption, go, ..] = body(title) else {
        return Err(invalid("truncated Storm title"));
    };
    let play = body(gameplay);
    if !caption.builtin("cinematic_set_title")
        || !caption.arg(0)?.named("title_1")
        || go.kind != Kind::Call(gameplay)
        || !play.last().is_some_and(save)
        || play.iter().filter(|e| save(e)).count() != 1
        || play.iter().any(|e| e.builtin("sleep_until"))
    {
        return Err(invalid("unexpected Storm title checkpoint"));
    }
    let title_waits = std::iter::once(lead)
        .chain(play.iter().filter(|e| e.builtin("sleep")))
        .map(sleep)
        .collect::<Result<Vec<_>>>()?;
    let [gate, quiet, advance, opened, ..] = body(factory) else {
        return Err(invalid("truncated Factory A"));
    };
    let enter = wait(map, volumes, gate, ENTRY)?;
    let test = opened.arg(0)?;
    let position = test.arg(0)?;
    let door = position.arg(0)?;
    if !quiet.wakes(p.script("faa_quiet", "dormant")?)
        || !advance.builtin("set")
        || advance.arg(0)?.kind != Kind::Global(wave)
        || advance.arg(1)?.short() != Some(2)
        || !test.builtin(">")
        || !position.builtin("device_get_position")
        || test.arg(1)?.ty != "real"
        || test.arg(1)?.kind != Kind::Literal(0)
        || !door.named(DOOR)
        || door.ty != "device"
        || door.opcode != 76
    {
        return Err(invalid("unexpected factory wave or door gate"));
    }
    let Kind::Literal(raw) = door.kind else {
        return Err(invalid("missing factory door name"));
    };
    Ok(FactoryA {
        alliances,
        handoff,
        insertion_delay: sleep(delay)?,
        title_waits,
        switch,
        dispatch_interval,
        save_interval: poll(zone)?,
        enter,
        door: (raw >> 16) as usize,
        door_interval: poll(opened)?,
    })
}

/// Scripted exit from Factory A into the first lake bed.
#[path = "storm_lake.rs"]
pub mod lake;
