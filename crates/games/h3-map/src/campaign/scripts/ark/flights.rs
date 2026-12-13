//! The Ark's two landing-zone transports. Follow each squad's fireteam
//! command script and resolve clip IDs from the cache, not the HS spelling.
use super::{
    Arrival, Expr, FourCc, GLOBALS, H3Map, Kind, Mission, Program, Read, Result, Seek, THREADS, boolean,
    invalid,
};
use crate::TagId;
use crate::campaign::{
    Opening, fields, reference,
    squads::{self, Condition, Palette, Squad, Start},
};

/// One pilot's vehicle and the relative animation calls controlling it.
#[derive(Debug)]
pub struct Flight {
    /// Source squad name, also the unique name of its one vehicle.
    pub name: String,
    /// Pilot's authored start.
    pub pilot: Start,
    /// Vehicle selected on the fireteam.
    pub vehicle: Palette,
    /// Scenario name, name index and scenery datum of the origin.
    pub anchor: (String, usize, TagId),
    /// Command script name.
    pub command: String,
    /// Vignette graph shared by the three Relative calls.
    pub graph: TagId,
    /// Intro, looping idle, exit in playback order.
    pub clips: [String; 3],
    /// Timed landing poll before the arrival assignment.
    pub landing: Arrival,
    /// Poll for actual animation completion before idle.
    pub idle_period: i16,
    /// First bounded exit poll, before the final wait.
    pub exit: Arrival,
    /// Delays before cs_run_command_script in the exit dialogue.
    pub delays: Vec<i16>,
}

fn literal(e: &Expr) -> Result<u32> {
    if let Kind::Literal(v) = e.kind {
        Ok(v)
    } else {
        Err(invalid("expected Ark flight literal"))
    }
}

fn gate(e: &Expr, object: usize) -> Result<()> {
    let test = e.arg(0)?;
    let call = test.arg(0)?;
    if !e.builtin("sleep_until")
        || !test.builtin("not")
        || !call.builtin("unit_is_playing_custom_animation")
        || call.arg(0)?.kind != Kind::Global(object)
    {
        return Err(invalid("wrong Ark animation poll"));
    }
    Ok(())
}

fn bounded(e: &Expr, object: usize) -> Result<Arrival> {
    gate(e, object)?;
    let period = e
        .arg(1)?
        .short()
        .filter(|&n| n > 0)
        .ok_or_else(|| invalid("missing flight poll"))?;
    let timeout = literal(e.arg(2)?)?;
    if e.args.len() != 3 || e.arg(2)?.ty != "long" || !(1..=i32::MAX as u32).contains(&timeout) {
        return Err(invalid("invalid flight timeout"));
    }
    Ok(Arrival { period, timeout })
}

fn read_one<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    squad: Squad,
    i: usize,
) -> Result<Flight> {
    let [team] = squad.fireteams.as_slice() else {
        return Err(invalid("expected one pilot team"));
    };
    let [pilot] = team.starts.as_slice() else {
        return Err(invalid("expected one pilot start"));
    };
    let vehicle = team
        .loadout
        .vehicle
        .clone()
        .ok_or_else(|| invalid("missing Pelican vehicle"))?;
    let command = format!("cs_lz_pelican_{i}_landing");
    let landing = p.script(&command, "command_script")?;
    if squad.name != format!("allies_lz_pelican_{i}")
        || squad.flags != 0x20
        || team.script as usize != landing
        || pilot.name != "pilot"
        || pilot.script != -1
        || pilot.seat != 0
        || pilot.loadout.vehicle.is_some()
        || vehicle.path != r"objects\vehicles\pelican\pelican"
        || !team
            .loadout
            .character
            .as_ref()
            .is_some_and(|c| c.path == r"objects\characters\marine\ai\marine_pilot")
    {
        return Err(invalid("unexpected Pelican pilot or vehicle"));
    }
    let body = |slot: usize| p.scripts[slot].root.args.as_slice();
    let [bind, sound @ .., intro, wait, set, finish, idle, park] = body(landing) else {
        return Err(invalid("truncated Pelican landing"));
    };
    let pilot_name = format!("{}/pilot", squad.name);
    let pilot_ref =
        |e: &Expr| e.named(&pilot_name) && e.kind == Kind::Literal(0x8000_0000 | (squad.index as u32) << 16);
    let Kind::Global(obj) = bind.arg(0)?.kind else {
        return Err(invalid("missing flight object"));
    };
    let lookup = bind.arg(1)?;
    if !bind.builtin("set")
        || !bind.arg(0)?.named(&format!("obj_lz_pelican_{i}"))
        || !lookup.builtin("ai_vehicle_get_from_starting_location")
        || !pilot_ref(lookup.arg(0)?)
        || !sound.iter().all(|e| e.builtin("sound_impulse_trigger"))
        || !set.builtin("set")
        || !set.arg(0)?.named(GLOBALS[2 + i])
        || !boolean(set.arg(1)?, true)
        || !park.builtin("sleep_forever")
    {
        return Err(invalid("unexpected Pelican landing sequence"));
    }
    gate(finish, obj)?;
    let idle_period = finish
        .arg(1)?
        .short()
        .filter(|&n| n > 0)
        .ok_or_else(|| invalid("missing idle poll"))?;
    if finish.args.len() != 2 {
        return Err(invalid("bounded idle transition"));
    }
    let depart = p.script(&format!("cs_lz_pelican_{i}_exits"), "command_script")?;
    let [sync, exit, poll, kill, done, cleanup @ ..] = body(depart) else {
        return Err(invalid("truncated Pelican departure"));
    };
    gate(done, obj)?;
    // The passenger cleanup is a static script call in both exit commands.
    let cleanup_script = p.script("kill_players_in_volume", "static")?;
    let volume = kill.arg(0)?;
    let index = (literal(volume)? >> 16) as usize;
    let volumes = fields(&mission.scenario.root).block("trigger_volumes")?;
    let row = volumes
        .get(index)
        .ok_or_else(|| invalid("missing Ark passenger volume"))?;
    if !sync.builtin("sleep")
        || !sync.arg(0)?.builtin("unit_get_custom_animation_time")
        || sync.arg(0)?.arg(0)?.kind != Kind::Global(obj)
        || kill.kind != Kind::Call(cleanup_script)
        || volume.ty != "trigger_volume"
        || !volume.named("vol_lz_kill_players")
        || map.string_id(fields(row).u32("name")?) != Some("vol_lz_kill_players")
        || done.args.len() != 1
        || !cleanup.last().is_some_and(|e| e.builtin("ai_erase"))
    {
        return Err(invalid("unexpected Pelican exit sequence"));
    }
    let dialog = p.script(&format!("md_lz_exit_pelican_{i}"), "dormant")?;
    let statements = body(dialog);
    let launch = statements
        .iter()
        .position(|e| e.builtin("cs_run_command_script"))
        .ok_or_else(|| invalid("no Pelican departure"))?;
    let run = &statements[launch];
    if launch == 0
        || !pilot_ref(run.arg(0)?)
        || run.arg(1)?.kind != Kind::Script(depart)
        || !statements[0].builtin("sleep_until")
        || statements[0].arg(0)?.kind != set.arg(0)?.kind
        || statements[1..launch].iter().any(|e| e.builtin("sleep_until"))
    {
        return Err(invalid("unexpected departure pilot or gate"));
    }
    let delays = statements[1..launch]
        .iter()
        .filter(|e| e.builtin("sleep"))
        .map(|e| {
            e.arg(0)?
                .short()
                .filter(|&n| n > 0)
                .ok_or_else(|| invalid("bad departure delay"))
        })
        .collect::<Result<_>>()?;
    let graph = TagId(literal(intro.arg(1)?)?);
    if Some(map.tag_group(graph)?) != FourCc::new("jmad")
        || map.tag_name(graph) != intro.arg(1)?.name.as_deref()
    {
        return Err(invalid("wrong Pelican vignette graph"));
    }
    let origin = intro.arg(4)?;
    let index = (literal(origin)? >> 16) as usize;
    let s = fields(&mission.scenario.root);
    let name = s
        .block("object_names")?
        .get(index)
        .ok_or_else(|| invalid("missing Pelican anchor"))?;
    let label = name.text("name").ok_or_else(|| invalid("missing anchor name"))?;
    let at = name
        .int("placement_index")
        .ok_or_else(|| invalid("absent anchor placement"))? as usize;
    let row = s
        .block("scenery")?
        .get(at)
        .ok_or_else(|| invalid("absent anchor scenery"))?;
    if !origin.named(&label)
        || name.int("type") != Some(6)
        || row.int("name_index") != Some(index as i64)
        || row.int("placement_flags") != Some(0)
    {
        return Err(invalid("mismatched Pelican anchor"));
    }
    let palette = row
        .int("palette_index")
        .ok_or_else(|| invalid("absent anchor palette"))? as usize;
    let anchor = reference(
        map,
        s.block("scenery_palette")?
            .get(palette)
            .ok_or_else(|| invalid("invalid scenery palette"))?,
        "scenery",
        "scen",
    )?;
    let clip = |e: &Expr, op: &str| -> Result<String> {
        if !e.builtin(op)
            || e.args.len() != 5
            || e.arg(0)?.kind != Kind::Global(obj)
            || e.arg(1)?.kind != Kind::Literal(graph.0)
            || !boolean(e.arg(3)?, false)
            || e.arg(4)?.kind != origin.kind
            || !e.arg(4)?.named(&label)
        {
            return Err(invalid("bad relative Pelican animation"));
        }
        map.string_id(literal(e.arg(2)?)?)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| invalid("missing clip SID"))
    };
    let relative = "custom_animation_relative";
    let clips = [
        clip(intro, relative)?,
        clip(idle, "custom_animation_relative_loop")?,
        clip(exit, relative)?,
    ];
    Ok(Flight {
        name: squad.name,
        pilot: pilot.clone(),
        vehicle,
        anchor: (label, index, anchor),
        command,
        graph,
        clips,
        landing: bounded(wait, obj)?,
        idle_period,
        exit: bounded(poll, obj)?,
        delays,
    })
}

/// Read the two unconditional direct placements in insertion order.
pub fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    p: &Program,
) -> Result<[Flight; 2]> {
    if map.header().name != "070_waste" || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id {
        return Err(invalid("expected Ark insertion"));
    }
    let body = &p.scripts[p.script(THREADS[0], "static")?].root.args;
    let mut calls = Vec::new();
    for e in body.iter().filter(|e| e.builtin("ai_place")) {
        let arg = e.arg(0)?;
        if !arg
            .name
            .as_deref()
            .is_some_and(|s| s.starts_with("allies_lz_pelican_"))
        {
            continue;
        }
        let value = literal(arg)?;
        if e.args.len() != 1
            || value >> 16 != 0x2000
            || !arg.named(&format!("allies_lz_pelican_{}", calls.len()))
        {
            return Err(invalid("invalid pilot placement"));
        }
        calls.push(((value & 65535) as usize, Condition::Always, e.id));
    }
    let [a, b]: [Squad; 2] = squads::read_calls(map, mission, opening, calls)?
        .squads
        .try_into()
        .map_err(|_| invalid("expected two Pelican pilots"))?;
    let flights = [read_one(map, mission, p, a, 0)?, read_one(map, mission, p, b, 1)?];
    if flights[0].graph != flights[1].graph
        || flights[0].vehicle != flights[1].vehicle
        || flights[0].anchor.1 == flights[1].anchor.1
    {
        return Err(invalid("unexpected flight bindings"));
    }
    Ok(flights)
}
