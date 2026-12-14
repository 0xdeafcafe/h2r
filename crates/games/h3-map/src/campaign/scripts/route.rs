//! Sierra's direct insertion. The mission thread can observe the next
//! encounter volume while the crater thread is still waiting on its path.
use super::super::JungleObjective;
use super::*;

/// A player-volume wait and the objective assignment it guards.
#[derive(Debug)]
pub struct Objective {
    /// Destination-independent volume name.
    pub name: String,
    /// Resolved source operand and polling interval.
    pub gate: Wait,
    /// The second arm of one OR condition, sharing the same sleep and period.
    pub alternative: Option<(String, Wait)>,
    /// Authored short assigned to this encounter's control global.
    pub value: i16,
    /// A direct game_save immediately following this assignment.
    pub save: bool,
}

#[path = "ambush.rs"]
mod ambush;
pub use ambush::Ambush;

#[path = "grunt_camp.rs"]
mod camp;
pub use camp::GruntCamp;

/// Independent encounter threads for Sierra's direct insertion.
#[derive(Debug)]
pub struct JungleRoute {
    /// Starts at the first checkpoint's continuation, tv_cc_02.
    pub crater: Vec<Objective>,
    /// Parallel mission thread's wait for tv_enc_jungle_walk.
    pub entrance: Wait,
    /// First Jungle Walk objectives following its entry save.
    pub jungle: Vec<Objective>,
    /// Upper Jungle Walk gates 04 through 08, after the first squad placements.
    pub after_placements: Vec<JungleObjective>,
    /// Grunt Camp starts from the mission thread independently of Jungle Walk.
    pub camp: GruntCamp,
    /// Mission-thread dispatch immediately after the Grunt Camp wake.
    pub path_entrance: Wait,
    /// Path A objectives, including the upper encounter after gate three.
    pub path_a: Vec<JungleObjective>,
    /// Substation starts independently of the Path A objective thread.
    pub substation_entrance: Wait,
    /// Dock, mid and ridge controls in source order.
    pub substation: Vec<JungleObjective>,
    /// The mission thread wakes Path B at insertion six.
    pub path_b_entrance: Wait,
    /// Seven controls through the two Jackal draws.
    pub path_b: Vec<JungleObjective>,
    /// Separate mission dispatch and the shared approach to the dam.
    pub ambush: Ambush,
}

// Both encounter threads use the same direct diagnostic and assignment
// after a gate. A save inside a conditional is not an unconditional save.
pub(in crate::campaign) fn assignment(body: &[Expr], name: &str, global: usize, expected: i16) -> Result<bool> {
    let Some([diagnostic, set]) = body.get(1..3) else {
        return Err(invalid(format!("truncated assignment after {name}")));
    };
    if !diagnostic.builtin("if")
        || diagnostic.args.len() != 2
        || !diagnostic.arg(0)?.named("debug")
        || !diagnostic.arg(1)?.builtin("print")
        || !set.builtin("set")
        || set.args.len() != 2
        || set.arg(0)?.kind != Kind::Global(global)
        || set.arg(1)?.short() != Some(expected)
    {
        return Err(invalid(format!("invalid objective after {name}")));
    }
    Ok(body
        .get(3)
        .is_some_and(|e| e.builtin("game_save") && e.args.is_empty()))
}

pub(in crate::campaign) fn objectives<R: Read + Seek>(
    map: &H3Map<R>,
    volumes: &[Struct],
    body: &[Expr],
    prefix: &str,
    range: std::ops::RangeInclusive<i16>,
    global: usize,
) -> Result<Vec<Objective>> {
    let mut gates = body
        .iter()
        .enumerate()
        .filter(|(_, e)| e.builtin("sleep_until"));
    let mut steps = Vec::new();
    for expected in range {
        let name = format!("tv_{prefix}_{expected:02}");
        let (i, row) = gates
            .next()
            .ok_or_else(|| invalid(format!("missing {name}")))?;
        let condition = row.arg(0)?;
        let (name, gate, alternative) = if condition.builtin("or") {
            let [a, b] = condition.args.as_slice() else {
                return Err(invalid(format!("expected two paths at {name}")));
            };
            let left = format!("{name}a");
            let right = format!("{name}b");
            let first = player_wait(map, volumes, row, a, &left)?;
            let second = player_wait(map, volumes, row, b, &right)?;
            (left, first, Some((right, second)))
        } else {
            let gate = wait(map, volumes, row, &name)?;
            (name, gate, None)
        };
        let save = assignment(&body[i..], &name, global, expected)?;
        steps.push(Objective {
            name,
            gate,
            alternative,
            value: expected,
            save,
        });
    }
    if gates.next().is_some()
        || steps.iter().filter(|s| s.save).count()
            != body.iter().filter(|e| e.builtin("game_save")).count()
    {
        return Err(invalid(format!("unexpected {prefix} wait or save")));
    }
    Ok(steps)
}

fn jungle_gate<'a>(
    body: &[Expr],
    value: i16,
    global: usize,
    name_at: &impl Fn(usize) -> Option<&'a str>,
) -> Result<JungleObjective> {
    let name = format!("tv_jw_{value:02}");
    let bad = || invalid(format!("invalid Jungle Walk gate {name}"));
    let wait = body
        .first()
        .filter(|e| e.builtin("sleep_until"))
        .ok_or_else(bad)?;
    let interval = match wait.args.as_slice() {
        [_] if value == 5 => None,
        [_, period] if value != 5 && period.short().is_some_and(|n| n > 0) => period.short(),
        _ => return Err(bad()),
    };
    let condition = wait.arg(0)?;
    let tests = if value == 6 {
        if !condition.builtin("or") || condition.args.len() != 2 {
            return Err(bad());
        }
        condition.args.as_slice()
    } else {
        std::slice::from_ref(condition)
    };
    let mut volumes = Vec::new();
    for (i, test) in tests.iter().enumerate() {
        let expected = match (value, i) {
            (6, 0) => "tv_jw_06a",
            (6, 1) => "tv_jw_06b",
            _ => name.as_str(),
        };
        let [arg] = test.args.as_slice() else {
            return Err(bad());
        };
        let Kind::Literal(word) = arg.kind else {
            return Err(bad());
        };
        let index = (word >> 16) as usize;
        if !test.builtin("volume_test_players")
            || test.ty != "boolean"
            || arg.ty != "trigger_volume"
            || !arg.named(expected)
            || name_at(index) != Some(expected)
        {
            return Err(bad());
        }
        volumes.push((expected.to_owned(), index));
    }
    let save = assignment(body, &name, global, value)?;
    Ok(JungleObjective {
        expression: wait.id,
        volumes,
        interval,
        value,
        save,
    })
}

// The placement reader checks the four squads and the heroic branch. Anchor
// the continuation to their one-tick sleep. Never skip over a new wait, save
// or placement while looking for an objective with the right name.
fn upper_jungle<'a>(
    placements: &[Expr],
    global: usize,
    name_at: impl Fn(usize) -> Option<&'a str>,
) -> Result<Vec<JungleObjective>> {
    let Some([sleep, capture, disregard, tail @ ..]) = placements.get(5..) else {
        return Err(invalid("truncated Jungle Walk placement continuation"));
    };
    if !sleep.builtin("sleep")
        || sleep.args.len() != 1
        || sleep.arg(0)?.short() != Some(1)
        || !capture.builtin("set")
        || !capture.arg(0)?.named("dead_brute")
        || !capture.arg(1)?.named("sq_jw_u_cov_01/brute")
        || !disregard.builtin("ai_disregard")
        || !disregard.arg(0)?.builtin("ai_get_object")
        || !disregard.arg(0)?.arg(0)?.named("sq_jw_phantom_05")
        || disregard.arg(1)?.kind != Kind::Literal(0x01ff_ffff)
    {
        return Err(invalid("invalid Jungle Walk placement continuation"));
    }
    let mut steps = Vec::new();
    let mut body = tail;
    for value in 4..=8 {
        let step = jungle_gate(body, value, global, &name_at)?;
        body = &body[3 + usize::from(step.save)..];
        if value == 4 {
            let [segment, scale, music, rest @ ..] = body else {
                return Err(invalid("truncated Jungle Walk upper segment"));
            };
            if !segment.builtin("data_mine_set_mission_segment")
                || !segment.arg(0)?.named("010_21_jungle_walk_upper")
                || !scale.builtin("player_control_scale_all_input")
                || !music.builtin("set")
                || !music.arg(0)?.named("g_music_010_03")
            {
                return Err(invalid("invalid Jungle Walk upper segment"));
            }
            body = rest;
        }
        steps.push(step);
    }
    let [lower, placement, ..] = body else {
        return Err(invalid("truncated Jungle Walk lower segment"));
    };
    if !lower.builtin("data_mine_set_mission_segment")
        || !lower.arg(0)?.named("010_22_jungle_walk_lower")
        || !placement.builtin("ai_place")
        || !placement.arg(0)?.named("sq_jw_phantom_02")
    {
        return Err(invalid("invalid Jungle Walk lower boundary"));
    }
    Ok(steps)
}

// Path A uses the default polling interval. The assignment comes before
// the diagnostic, opposite to the order in Chief's Crater.
fn path_steps<R: Read + Seek>(
    map: &H3Map<R>, volumes: &[Struct], body: &[Expr], p: &Program,
) -> Result<Vec<JungleObjective>> {
    let global = p.globals.iter().position(|g|
        g.name == "g_pa_obj_control" && g.root.short() == Some(0)
    ).ok_or_else(|| invalid("missing Path A control"))?;
    let saves = body.iter().enumerate().filter_map(|(i, e)|
        (e.builtin("game_save") && e.args.is_empty()).then_some(i));
    if body.len() != 59 || !saves.eq([2, 25, 29, 33])
        || !body[19].builtin("sleep") || body[19].arg(0)?.short() != Some(1)
        || !body[34].builtin("data_mine_set_mission_segment")
        || !body[34].arg(0)?.named("010_41_path_a_upper")
    {
        return Err(invalid("unexpected Path A entry or checkpoint order"));
    }
    direct_steps(map, volumes, body, global, "pa", &[22, 26, 30, 40, 44, 47, 50, 53, 56])
}

fn substation_steps<R: Read + Seek>(
    map: &H3Map<R>, volumes: &[Struct], body: &[Expr], p: &Program,
) -> Result<Vec<JungleObjective>> {
    let global = p.globals.iter().position(|g|
        g.name == "g_ss_obj_control" && g.root.short() == Some(0)
    ).ok_or_else(|| invalid("missing Substation control"))?;
    let saves = body.iter().enumerate().filter_map(|(i, e)|
        (e.builtin("game_save") && e.args.is_empty()).then_some(i));
    if body.len() != 81 || !saves.eq([2, 24, 37, 47, 56, 60, 65, 71, 76, 80])
        || !body[20].builtin("sleep") || body[20].arg(0)?.short() != Some(1)
        || !body[48].arg(0)?.named("010_51_substation_mid")
        || !body[66].arg(0)?.named("010_52_substation_ridge")
        || body.iter().flat_map(Expr::walk).filter(|e| e.builtin("sleep_until")).count() != 10
    {
        return Err(invalid("unexpected Substation entry or checkpoint order"));
    }
    direct_steps(map, volumes, body, global, "ss", &[21,34,41,44,53,57,62,68,73,77])
}

fn path_b_steps<R: Read + Seek>(
    map: &H3Map<R>, volumes: &[Struct], body: &[Expr], p: &Program,
) -> Result<Vec<JungleObjective>> {
    let global = p.globals.iter().position(|g|
        g.name == "g_pb_obj_control" && g.root.short() == Some(0)
    ).ok_or_else(|| invalid("missing Path B control"))?;
    let saves = body.iter().enumerate().filter_map(|(i, e)|
        (e.builtin("game_save") && e.args.is_empty()).then_some(i));
    if body.len() != 44 || !saves.eq([2, 18, 27, 35, 43])
        || !body[10].wakes(p.script("ai_pb_jackal_spawn", "dormant")?)
        || !body[11].builtin("sleep") || body[11].arg(0)?.short() != Some(1)
        || !body[19].builtin("ai_set_objective")
        || !body[19].arg(0)?.named("gr_ss_covenant")
        || !body[19].arg(1)?.named("obj_pb_covenant")
        || !body[23].arg(0)?.named("010_61_path_b_mid")
        || !body[31].arg(0)?.named("010_62_path_b_end")
        || body.iter().flat_map(Expr::walk).filter(|e| e.builtin("sleep_until")).count() != 7
    {
        return Err(invalid("unexpected Path B entry or checkpoint order"));
    }
    direct_steps(map, volumes, body, global, "pb", &[15, 20, 24, 28, 32, 36, 40])
}

fn direct_steps<R: Read + Seek>(
    map: &H3Map<R>, volumes: &[Struct], body: &[Expr], global: usize, prefix: &str, indices: &[usize],
) -> Result<Vec<JungleObjective>> {
    let mut gates = Vec::new();
    for (i, &at) in indices.iter().enumerate() {
        let value = i as i16 + 1;
        let name = format!("tv_{prefix}_{value:02}");
        let bad = || invalid(format!("invalid Sierra gate {name}"));
        let wait = &body[at];
        let test = wait.arg(0)?;
        let target = test.arg(0)?;
        let Kind::Literal(word) = target.kind else { return Err(bad()) };
        let index = (word >> 16) as usize;
        // Path B prints first. Path A and Substation assign first.
        let (set, debug) = if prefix == "pb" {
            (&body[at + 2], &body[at + 1])
        } else {
            (&body[at + 1], &body[at + 2])
        };
        if !wait.builtin("sleep_until") || wait.args.len() != 1
            || !test.builtin("volume_test_players") || test.args.len() != 1
            || target.ty != "trigger_volume" || !target.named(&name)
            || map.string_id(fields(volumes.get(index).ok_or_else(bad)?).u32("name")?) != Some(name.as_str())
            || !set.builtin("set") || set.args.len() != 2
            || set.arg(0)?.kind != Kind::Global(global) || set.arg(1)?.short() != Some(value)
            || !debug.builtin("if") || !debug.arg(0)?.named("debug")
            || !debug.arg(1)?.builtin("print")
        {
            return Err(bad());
        }
        gates.push(JungleObjective {
            expression: wait.id, volumes: vec![(name, index)], interval: None, value,
            save: body.get(at + 3).is_some_and(|e| e.builtin("game_save")),
        });
    }
    Ok(gates)
}

// The initial insertion is one. Later encounters are enabled only after
// their player-volume alternative, on the same startup thread.
fn insertion_gate<R: Read + Seek>(
    map: &H3Map<R>, volumes: &[Struct], main: &Expr, global: usize, i: usize,
    script: usize, stage: i16, name: &str,
) -> Result<Wait> {
    let wait = main.arg(i.checked_sub(1).ok_or_else(|| invalid("missing insertion wait"))?)?;
    let wake = main.arg(i)?;
    let or = wait.arg(0)?;
    let compare = |e: &Expr, op: &str| -> Result<bool> {
        Ok(e.builtin(op) && e.args.len() == 2 && e.arg(0)?.kind == Kind::Global(global)
            && e.arg(1)?.short() == Some(stage))
    };
    if !or.builtin("or") || or.args.len() != 2 || !compare(or.arg(1)?, ">=")?
        || !wake.builtin("if") || wake.args.len() != 2
        || !compare(wake.arg(0)?, "<=")? || !wake.arg(1)?.wakes(script)
    {
        return Err(invalid(format!("invalid insertion gate at {name}")));
    }
    player_wait(map, volumes, wait, or.arg(0)?, name)
}

impl OpeningScripts {
    /// Check the separate crater and Jungle Walk branches for insertion zero.
    /// The source graph and its first-checkpoint dependency closure stay intact.
    pub fn jungle_route<R: Read + Seek>(
        &self,
        map: &H3Map<R>,
        mission: &Mission,
    ) -> Result<JungleRoute> {
        let p = &self.program;
        let volumes = fields(&mission.scenario.root).block("trigger_volumes")?;
        let enc = &p.scripts[self.encounter].root.args;
        let after = position(enc, "checkpoint continuation", |e| {
            e.id == self.resume.expression
        })?;
        let crater = objectives(
            map,
            volumes,
            &enc[after..],
            "cc",
            2..=11,
            self.control_global,
        )?;
        let main = &p.scripts[p.script("mission_jungle", "startup")?].root;
        let next = p.script("enc_jungle_walk", "dormant")?;
        let i = position(&main.args, "Jungle Walk wake", |e| {
            e.builtin("if") && e.args.get(1).is_some_and(|a| a.wakes(next))
        })?;
        let entrance = insertion_gate(
            map, volumes, main, self.insertion_global, i, next, 2, "tv_enc_jungle_walk",
        )?;
        let camp = camp::read(map, volumes, self, main, i + 2)?;
        let path = p.script("enc_path_a", "dormant")?;
        let path_entrance = insertion_gate(
            map, volumes, main, self.insertion_global, i + 4, path, 4, "tv_enc_path_a",
        )?;
        let path_a = path_steps(map, volumes, &p.scripts[path].root.args, p)?;
        let station = p.script("enc_substation", "dormant")?;
        let substation_entrance = insertion_gate(
            map, volumes, main, self.insertion_global, i + 6, station, 5, "tv_enc_substation",
        )?;
        let substation = substation_steps(map, volumes, &p.scripts[station].root.args, p)?;
        let path = p.script("enc_path_b", "dormant")?;
        let path_b_entrance = insertion_gate(
            map, volumes, main, self.insertion_global, i + 8, path, 6, "tv_enc_path_b",
        )?;
        let path_b = path_b_steps(map, volumes, &p.scripts[path].root.args, p)?;
        let body = &p.scripts[next].root.args;
        let stop = position(body, "first Jungle Walk placement", |e| {
            e.builtin("ai_place")
        })?;
        let start = position(body, "Jungle Walk entry save", |e| {
            e.builtin("game_save") && e.args.is_empty()
        })?;
        if start >= stop
            || body[..start].iter().any(|e| e.builtin("sleep_until"))
            || !body[stop].arg(0)?.named("sq_jw_phantom_01")
        {
            return Err(invalid("invalid Jungle Walk entry"));
        }
        let global = p
            .globals
            .iter()
            .position(|g| g.name == "g_jw_obj_control" && g.root.short() == Some(0))
            .ok_or_else(|| invalid("missing Jungle Walk control initializer"))?;
        let jungle = objectives(map, volumes, &body[start + 1..stop], "jw", 1..=3, global)?;
        let after_placements = upper_jungle(&body[stop..], global, |i| {
            map.string_id(volumes.get(i)?.int("name")? as u32)
        })?;
        Ok(JungleRoute {
            crater,
            entrance,
            jungle,
            after_placements,
            camp,
            path_entrance,
            path_a,
            substation_entrance,
            substation,
            path_b_entrance,
            path_b,
            ambush: ambush::read(map, volumes, self, main, i + 10)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(name: &str, args: Vec<Expr>) -> Expr {
        Expr {
            id: TagId(0),
            line: 0,
            opcode: 0,
            ty: "boolean",
            name: Some(name.into()),
            kind: Kind::Builtin,
            args,
        }
    }

    fn short(n: u32) -> Expr {
        Expr {
            ty: "short",
            kind: Kind::Literal(n << 16 | 0xffff),
            ..call("", vec![])
        }
    }

    fn volume(name: &str, i: u32) -> Expr {
        call(
            "volume_test_players",
            vec![Expr {
                ty: "trigger_volume",
                kind: Kind::Literal(i << 16 | 0xffff),
                ..call(name, vec![])
            }],
        )
    }

    fn body(args: Vec<Expr>, value: u32) -> Vec<Expr> {
        vec![
            call("sleep_until", args),
            call("if", vec![call("debug", vec![]), call("print", vec![])]),
            call(
                "set",
                vec![
                    Expr {
                        kind: Kind::Global(7),
                        ..call("control", vec![])
                    },
                    short(value),
                ],
            ),
        ]
    }

    #[test]
    fn jungle_default_wait_preserves_omitted_period() {
        let mut rows = body(vec![volume("tv_jw_05", 0)], 5);
        let resolve = |_: usize| Some("tv_jw_05");
        let step = jungle_gate(&rows, 5, 7, &resolve).unwrap();
        assert_eq!(step.interval, None);
        assert!(!step.save);
        assert!(jungle_gate(&rows, 5, 8, &resolve).is_err());
        rows[0].args.push(short(1));
        assert!(jungle_gate(&rows, 5, 7, &resolve).is_err());
    }

    #[test]
    fn jungle_either_gate_checks_both_source_bindings_and_direct_save() {
        let either = call("or", vec![volume("tv_jw_06a", 1), volume("tv_jw_06b", 4)]);
        let mut rows = body(vec![either, short(1)], 6);
        rows.push(call("game_save", vec![]));
        let resolve = |i: usize| match i {
            1 => Some("tv_jw_06a"),
            4 => Some("tv_jw_06b"),
            _ => None,
        };
        let step = jungle_gate(&rows, 6, 7, &resolve).unwrap();
        assert_eq!(step.interval, Some(1));
        assert_eq!(
            step.volumes,
            [("tv_jw_06a".into(), 1), ("tv_jw_06b".into(), 4)]
        );
        assert!(step.save);
        assert!(jungle_gate(&rows, 6, 7, &|_| Some("tv_jw_06a")).is_err());
        rows[0].args[0].name = Some("and".into());
        assert!(jungle_gate(&rows, 6, 7, &resolve).is_err());
        rows[0].args[0].name = Some("or".into());
        rows[0].args[0].args.pop();
        assert!(jungle_gate(&rows, 6, 7, &resolve).is_err());
    }
}
