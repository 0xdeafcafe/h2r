//! Halo's ascent, summit and the two guarded doors. Keep source indices
//! until the converter knows the destination geometry and name bindings.
use super::super::insertion::sleep;
use super::*;
use crate::campaign::transition::Switch;

/// Mission threads and control variables in dispatch order.
pub const SCRIPTS: [&str; 6] = [
    "120_04_ziggurat",
    "120_04_ziggurat_encounters",
    "120_05_ziggurat_top",
    "120vb_door_opens",
    "120_06_control_room",
    "object_management",
];
/// The combat script alone supplies the completion value.
pub const WAVE: &str = "wave_num";
/// Spark's dialogue competes with other allied speakers.
pub const SPEAKING: &str = "good_guys_talking";
/// Upper Ziggurat entrance and control room, respectively.
pub const DOORS: [&str; 2] = ["120_halo_large_door01", "control_room_door"];

/// One sleep_until. Entering any of the named volumes satisfies it.
#[derive(Debug)]
pub struct Gate {
    /// Names and source trigger rows in predicate order.
    pub volumes: Vec<(&'static str, usize)>,
    /// Source polling interval in ticks.
    pub interval: i16,
}

/// The part of the route controlled by players, dialogue and zone changes.
#[derive(Debug)]
pub struct Ascent {
    /// Ziggurat, summit and control room entry gates, on the mission thread.
    pub dispatch: [Gate; 3],
    /// Ascent gates and the checkpoint following each.
    pub climb: Vec<(Gate, bool)>,
    /// Encounter control values in source order.
    pub control: [i16; 3],
    /// Fixed waits in Spark's dialogue. Voice clip durations are separate.
    pub spark: Vec<i16>,
    /// Allied-speaker poll and timeout.
    pub speaker: (i16, u32),
    /// Source geometry switches at the summit and control room.
    pub switches: [Switch; 2],
    /// Polls for the destination zone and for retiring the entrance.
    pub polls: [i16; 2],
    /// Original machine name indices, independent of the H2 name limit.
    pub doors: [usize; 2],
    /// Player volume for the door vignette.
    pub final_gate: Gate,
    /// Direct sleeps before the door command.
    pub door_waits: Vec<i16>,
}

fn door(e: &Expr, op: &str, name: &str, pos: f32) -> Result<usize> {
    if e.builtin(op)
        && let [d, v] = e.args.as_slice()
        && d.ty == "device"
        && d.opcode == 76
        && d.named(name)
        && let Kind::Literal(raw) = d.kind
        && v.ty == "real"
        && v.kind == Kind::Literal(pos.to_bits())
    {
        return Ok((raw >> 16) as usize);
    }
    Err(invalid(format!("unexpected Ziggurat command for {name}")))
}

fn zone(e: &Expr, op: &str, expected: u32) -> Result<i16> {
    let test = e.arg(0)?;
    if !test.builtin(">=")
        || !test.arg(0)?.builtin(op)
        || test.arg(1)?.kind != Kind::Literal(expected)
    {
        return Err(invalid("unexpected Ziggurat zone predicate"));
    }
    poll(e)
}

/// Check the direct script graph, including the completion guard. The
/// diagnostic test_top script is not part of the player route.
pub fn ascent<R: Read + Seek>(map: &H3Map<R>, mission: &Mission, p: &Program) -> Result<Ascent> {
    let bad = || invalid("unexpected Ziggurat script sequence");
    let volumes = mission
        .scenario
        .root
        .block("trigger_volumes")
        .ok_or_else(bad)?;
    let gate = |e: &Expr, names: &[&'static str], insertion: Option<i16>| -> Result<Gate> {
        let condition = e.arg(0)?;
        let tests = if condition.builtin("or") {
            condition.args.as_slice()
        } else {
            std::slice::from_ref(condition)
        };
        let tests = if let Some(n) = insertion {
            let (skip, rest) = tests.split_last().ok_or_else(bad)?;
            if !skip.builtin(">=")
                || !skip.arg(0)?.named(GLOBALS[0])
                || skip.arg(1)?.short() != Some(n)
            {
                return Err(bad());
            }
            rest
        } else {
            tests
        };
        if tests.len() != names.len() {
            return Err(bad());
        }
        let mut resolved = Vec::new();
        for (test, &name) in tests.iter().zip(names) {
            resolved.push((name, player_wait(map, volumes, e, test, name)?.volume));
        }
        Ok(Gate {
            volumes: resolved,
            interval: poll(e)?,
        })
    };
    let body = |i: usize| p.scripts[i].root.args.as_slice();
    let dormant = |name: &str| p.script(name, "dormant");
    let [base, path, peak, open, room, management] = SCRIPTS;
    let plan = body(p.script(THREADS[0], "startup")?);
    let intro = p.script("ins_crash_site", "static")?;
    let [_, _, _, _, _, prev, a, wa, b, wb, c, wc, ..] = start(p, plan, intro)? else {
        return Err(bad());
    };
    if !prev.arg(1)?.wakes(dormant(THREADS[6])?) {
        return Err(bad());
    }
    for (e, n, name) in [(wa, 4, base), (wb, 5, peak), (wc, 6, room)] {
        let cond = e.arg(0)?;
        if !e.builtin("if")
            || !cond.builtin("<=")
            || !cond.arg(0)?.named(GLOBALS[0])
            || cond.arg(1)?.short() != Some(n)
            || !e.arg(1)?.wakes(dormant(name)?)
        {
            return Err(bad());
        }
    }
    let dispatch = [
        gate(
            a,
            &["120_04_ziggurat_start", "120_04_ziggurat_start02"],
            Some(4),
        )?,
        gate(b, &["120_05_ziggurat_top_trig"], Some(5))?,
        gate(c, &["control_room_trig"], Some(6))?,
    ];
    let slot = p
        .globals
        .iter()
        .position(|g| g.name == GLOBALS[1] && g.root.short() == Some(0))
        .ok_or_else(bad)?;
    let path = dormant(path)?;
    let base = body(dormant(base)?);
    let [_, _, _, _, _, entry, forty, _, _, _, _, _, launch, ..] = base else {
        return Err(bad());
    };
    if !save(entry) || !launch.wakes(path) {
        return Err(bad());
    }
    let steps = route(body(path));
    let mut rows = steps.into_iter();
    let mut climb = Vec::new();
    for (names, checkpoint) in [
        (&["third_right_trig", "ziggurat_start_trig"][..], false),
        (&["third_right_pure_trig"][..], true),
        (&["third_center_trig"][..], false),
        (&["third_corner_trig"][..], false),
        (&["second_left_pure_trig"][..], true),
        (&["second_center_trig"][..], false),
    ] {
        climb.push((gate(rows.next().ok_or_else(bad)?, names, None)?, checkpoint));
        if checkpoint && !rows.next().is_some_and(save) {
            return Err(bad());
        }
    }
    if rows.next().is_some() {
        return Err(bad());
    }
    let top = body(dormant(peak)?);
    let [
        _,
        fifty,
        _,
        _,
        _,
        _,
        stop,
        _,
        _,
        _,
        say,
        _,
        combat,
        _,
        _,
        _,
        _,
        finish,
        _,
        _,
        switch,
        active,
        wake,
        request,
        ..,
    ] = top
    else {
        return Err(bad());
    };
    let speech = p.script("md_06_spark_door", "static")?;
    let finale = dormant("ziggurat_top_encounter")?;
    let condition = finish.arg(0)?;
    if !stop.builtin("sleep_forever")
        || stop.arg(0)?.kind != Kind::Script(path)
        || say.kind != Kind::Call(speech)
        || !combat.wakes(finale)
        || !finish.builtin("sleep_until")
        || finish.args.len() != 1
        || !condition.builtin("=")
        || !condition.arg(0)?.named(WAVE)
        || condition.arg(1)?.short() != Some(7)
        || !switch.builtin("switch_zone_set")
        || !switch.arg(0)?.named("120_01_02_03")
        || switch.arg(0)?.kind != Kind::Literal(0x1ffff)
        || !wake.wakes(dormant(open)?)
        || !save(request)
    {
        return Err(bad());
    }
    let wave = body(finale).first().ok_or_else(bad)?.global_set(WAVE)?;
    let [.., wait, cleanup, done] = body(finale) else {
        return Err(bad());
    };
    let clear = wait.arg(0)?;
    if p.globals[wave].root.short() != Some(0)
        || condition.arg(0)?.kind != Kind::Global(wave)
        || !wait.builtin("sleep_until")
        || wait.arg(1)?.short() != Some(30)
        || wait.arg(2)?.kind != Kind::Literal(1800)
        || !clear.builtin("and")
        || clear.args.len() != 4
        || !cleanup.builtin("ai_kill_silent")
        || !cleanup.arg(0)?.named("all")
        || control(done, wave)? != 7
    {
        return Err(bad());
    }
    for (test, (count, group)) in clear.args.iter().zip([
        ("ai_nonswarm_count", "ziggurat_finale_left"),
        ("ai_nonswarm_count", "ziggurat_finale_center"),
        ("ai_nonswarm_count", "ziggurat_finale_right"),
        ("ai_living_count", "ziggurat_pureforms"),
    ]) {
        if !test.builtin("<")
            || !test.arg(0)?.builtin(count)
            || !test.arg(0)?.arg(0)?.named(group)
            || test.arg(1)?.short() != Some(1)
        {
            return Err(bad());
        }
    }
    let speech = body(speech);
    let [_, _, lead, talk, ..] = speech else {
        return Err(bad());
    };
    let test = talk.arg(0)?;
    if !talk.builtin("sleep_until")
        || !test.builtin("=")
        || !test.arg(0)?.named(SPEAKING)
        || test.arg(1)?.kind != Kind::Literal(0x1ffffff)
        || !speech.last().is_some_and(save)
    {
        return Err(bad());
    }
    let Kind::Literal(timeout) = talk.arg(2)?.kind else {
        return Err(bad());
    };
    if talk.arg(2)?.ty != "long" || timeout == 0 || timeout > i32::MAX as u32 {
        return Err(bad());
    }
    let speaker = (talk.arg(1)?.short().ok_or_else(bad)?, timeout);
    let mut spark = vec![sleep(lead)?];
    spark.extend(
        speech[4..]
            .iter()
            .filter(|e| e.builtin("sleep") && e.args.first().is_some_and(|v| v.short().is_some()))
            .map(sleep)
            .collect::<Result<Vec<_>>>()?,
    );
    let door_body = body(dormant(open)?);
    let [_, arrive, ..] = door_body else {
        return Err(bad());
    };
    let final_gate = gate(arrive, &["ziggurat_final_trig"], None)?;
    let i = door_body
        .iter()
        .position(|e| e.builtin("device_set_position"))
        .ok_or_else(bad)?;
    let door_waits = door_body[..i]
        .iter()
        .filter(|e| e.builtin("sleep"))
        .map(sleep)
        .collect::<Result<Vec<_>>>()?;
    let [enter, sixty, _, _, door2, ..] = body(dormant(room)?) else {
        return Err(bad());
    };
    if !save(enter) {
        return Err(bad());
    }
    let doors = [
        door(&door_body[i], "device_set_position", DOORS[0], 1.)?,
        door(door2, "device_set_position", DOORS[1], 1.)?,
    ];
    let manager = dormant(management)?;
    let retirement = body(manager)
        .windows(2)
        .find(|w| {
            w[1].builtin("device_set_position_immediate")
                && w[1].args.first().is_some_and(|e| e.named(DOORS[0]))
        })
        .ok_or_else(bad)?;
    if !plan.iter().any(|e| e.wakes(manager))
        || door(
            &retirement[1],
            "device_set_position_immediate",
            DOORS[0],
            0.,
        )? != doors[0]
    {
        return Err(bad());
    }
    let route = p.mission_route(map, mission)?;
    let switches = [
        route.automatic_switch(mission, 0, 1)?,
        route.automatic_switch(mission, 1, 2)?,
    ];
    for (step, name, mask) in [
        (&switches[0], "120_01_02_03", 0xe),
        (&switches[1], "120_03_05", 0x28),
    ] {
        if mission.zones[step.to].name != name
            || step.to_mask != mask
            || step.commit.len() != 1
            || step.commit[0].teleport_vehicles
        {
            return Err(bad());
        }
    }
    Ok(Ascent {
        dispatch,
        climb,
        control: [
            control(forty, slot)?,
            control(fifty, slot)?,
            control(sixty, slot)?,
        ],
        spark,
        speaker,
        switches,
        polls: [
            zone(active, "current_zone_set_fully_active", 1)?,
            zone(&retirement[0], "current_zone_set", 2)?,
        ],
        doors,
        final_gate,
        door_waits,
    })
}
