//! Continuous Floodgate progression from Lakebed B through Lakebed A.
use super::*;

/// Factory Arm B requests a save at every objective, including the two
/// assignments followed by a wake before the save.
#[derive(Debug)]
pub struct Factory {
    /// The automatic switch into `set_factory_arm_b`.
    pub switch: Switch,
    /// Index of the `enc_factory_arm_b` script.
    pub encounter: usize,
    /// The mission's wait on `tv_enc_factory_arm_b` before waking the encounter.
    pub dispatch: Wait,
    /// Index of `g_fb_obj_control` in the script globals.
    pub control_global: usize,
    /// The seven `tv_fb_NN` objectives, each followed by a save.
    pub objectives: Vec<Objective>,
}

/// A dormant save thread. It waits for safety independently of the next
/// objective and can be pending concurrently with the other save.
#[derive(Debug)]
pub struct SafeSave {
    /// Index of the save script.
    pub script: usize,
    /// The save script's name, such as `sc_la_mid_save01`.
    pub name: String,
    /// The objective value after which the encounter wakes the save script.
    pub after: i16,
    /// Polling interval of the `game_safe_to_save` wait.
    pub interval: i16,
}

/// Two encounter entrances and three ways to enter the first objective.
#[derive(Debug)]
pub struct LakebedA {
    /// The automatic switch into `set_lakebed_a`.
    pub switch: Switch,
    /// Index of the `enc_lakebed_a` script.
    pub encounter: usize,
    /// The mission's waits on `tv_enc_lakebed_a_01` and `tv_enc_lakebed_a_02`.
    pub dispatch: [Wait; 2],
    /// Index of `g_la_obj_control` in the script globals.
    pub control_global: usize,
    /// The waits on `tv_la_01a`, `tv_la_01b` and `tv_la_01c`.
    pub first: [Wait; 3],
    /// Objectives two through nine.
    pub rest: Vec<Objective>,
    /// The `sc_la_mid_save01` and `sc_la_mid_save02` threads.
    pub saves: [SafeSave; 2],
}

pub(super) fn next_switch(
    route: &MissionRoute<'_>,
    mission: &Mission,
    previous: &Switch,
    name: &str,
) -> Result<Switch> {
    let s = route.automatic_switch(mission, previous.to, zone(mission, name)?)?;
    if s.retained() == 0
        || s.added() == 0
        || s.removed() == 0
        || s.prepare.is_empty()
        || s.commit.iter().any(|v| v.teleport_vehicles)
    {
        return Err(invalid(format!("unexpected overlap for {name}")));
    }
    Ok(s)
}

fn safe_save(
    program: &Program,
    body: &[Expr],
    steps: &[Objective],
    after: i16,
    name: &str,
) -> Result<SafeSave> {
    let script = program.script(name, "dormant")?;
    let bad = || invalid(format!("invalid save thread {name}"));
    let gate = steps
        .iter()
        .find(|s| s.value == after)
        .ok_or_else(bad)?
        .gate
        .expression;
    let i = body.iter().position(|e| e.id == gate).ok_or_else(bad)?;
    if !body.get(i + 3).is_some_and(|e| e.wakes(script))
        || body
            .iter()
            .flat_map(Expr::walk)
            .filter(|e| e.wakes(script))
            .count()
            != 1
    {
        return Err(bad());
    }
    let [wait, save] = program.scripts[script].root.args.as_slice() else {
        return Err(bad());
    };
    if wait.builtin("sleep_until")
        && let [test, period] = wait.args.as_slice()
        && test.builtin("game_safe_to_save")
        && test.ty == "boolean"
        && test.args.is_empty()
        && let Some(interval) = period.short()
        && interval > 0
        && save.builtin("game_save")
        && save.args.is_empty()
    {
        return Ok(SafeSave {
            script,
            name: name.to_owned(),
            after,
            interval,
        });
    }
    Err(bad())
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
    route: &MissionRoute<'_>,
    main: &[Expr],
    insertion: usize,
    lake: &Lakebed,
) -> Result<(Factory, LakebedA)> {
    let volumes = fields(&mission.scenario.root).block("trigger_volumes")?;
    let factory = {
        let switch = next_switch(route, mission, &lake.switch, "set_factory_arm_b")?;
        let encounter = program.script("enc_factory_arm_b", "dormant")?;
        let (gate, test) = dispatch(main, insertion, lake.encounter, encounter, 4)?;
        let dispatch = player_wait(map, volumes, gate, test, "tv_enc_factory_arm_b")?;
        let control_global = control(program, "g_fb_obj_control")?;
        let body = &program.scripts[encounter].root.args;
        let first = body
            .iter()
            .position(|e| e.builtin("sleep_until"))
            .ok_or_else(|| invalid("missing Factory Arm B gate"))?;
        let mut tail = &body[first..];
        let mut steps = Vec::new();
        for n in 1..=7 {
            let bad = || invalid(format!("unexpected Factory Arm B checkpoint {n}"));
            // Check the wait, debug line and assignment using the same
            // parser as Lakebed B. The two wakes do not block the thread.
            let (assignment, rest) = tail.split_at_checked(3).ok_or_else(bad)?;
            let mut step = objectives(map, volumes, assignment, "fb", n..=n, control_global)?
                .pop()
                .ok_or_else(bad)?;
            tail = rest;
            if let Some(script) = match n {
                5 => Some("cs_fb_navpoint_end"),
                7 => Some("sc_la_flood_spawn"),
                _ => None,
            } {
                let wake = program.script(script, "dormant")?;
                let (call, rest) = tail.split_first().ok_or_else(bad)?;
                if !call.wakes(wake) {
                    return Err(bad());
                }
                tail = rest;
            }
            let (save, rest) = tail.split_first().ok_or_else(bad)?;
            if step.alternative.is_some() || !save.builtin("game_save") || !save.args.is_empty() {
                return Err(bad());
            }
            step.save = true;
            steps.push(step);
            tail = rest;
        }
        if !tail.is_empty()
            || body
                .iter()
                .flat_map(Expr::walk)
                .filter(|e| e.checkpoint_call().is_some())
                .count()
                != 7
        {
            return Err(invalid("unexpected Factory Arm B saves"));
        }
        Factory {
            switch,
            encounter,
            dispatch,
            control_global,
            objectives: steps,
        }
    };
    let switch = next_switch(route, mission, &factory.switch, "set_lakebed_a")?;
    let encounter = program.script("enc_lakebed_a", "dormant")?;
    let (gate, test) = dispatch(main, insertion, factory.encounter, encounter, 5)?;
    let bad = || invalid("unexpected Lakebed A entrance or objectives");
    let [a, b] = test.args.as_slice() else {
        return Err(bad());
    };
    if !test.builtin("or") {
        return Err(bad());
    }
    let dispatch = [
        player_wait(map, volumes, gate, a, "tv_enc_lakebed_a_01")?,
        player_wait(map, volumes, gate, b, "tv_enc_lakebed_a_02")?,
    ];
    let control_global = control(program, "g_la_obj_control")?;
    let body = &program.scripts[encounter].root.args;
    let start = body
        .iter()
        .position(|e| e.builtin("sleep_until"))
        .ok_or_else(bad)?;
    let [gate, debug, set, tail @ ..] = &body[start..] else {
        return Err(bad());
    };
    let test = gate.arg(0)?;
    let [a, b, c] = test.args.as_slice() else {
        return Err(bad());
    };
    if !test.builtin("or")
        || !debug.builtin("if")
        || !debug.arg(0)?.named("debug")
        || !debug.arg(1)?.builtin("print")
        || set.global_set("g_la_obj_control")? != control_global
        || body
            .iter()
            .flat_map(Expr::walk)
            .any(|e| e.checkpoint_call().is_some())
    {
        return Err(bad());
    }
    let first = [
        player_wait(map, volumes, gate, a, "tv_la_01a")?,
        player_wait(map, volumes, gate, b, "tv_la_01b")?,
        player_wait(map, volumes, gate, c, "tv_la_01c")?,
    ];
    let rest = objectives(map, volumes, tail, "la", 2..=9, control_global)?;
    if rest.iter().any(|s| s.alternative.is_some() || s.save) {
        return Err(bad());
    }
    let saves = [
        safe_save(program, body, &rest, 2, "sc_la_mid_save01")?,
        safe_save(program, body, &rest, 6, "sc_la_mid_save02")?,
    ];
    Ok((
        factory,
        LakebedA {
            switch,
            encounter,
            dispatch,
            control_global,
            first,
            rest,
            saves,
        },
    ))
}
