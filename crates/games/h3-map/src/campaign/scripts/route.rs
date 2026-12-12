//! Sierra's direct insertion. The mission thread can observe the next
//! encounter volume while the crater thread is still waiting on its path.
use super::*;

/// A direct player-volume wait and the objective assignment it guards.
#[derive(Debug)]
pub struct Objective {
    /// Destination-independent volume name.
    pub name: String,
    /// Resolved source operand and polling interval.
    pub gate: Wait,
    /// Authored short assigned to this encounter's control global.
    pub value: i16,
    /// A direct game_save immediately following this assignment.
    pub save: bool,
}

/// Objective flow up to the first Jungle Walk vehicle placements.
#[derive(Debug)]
pub struct JungleRoute {
    /// Starts at the first checkpoint's continuation, tv_cc_02.
    pub crater: Vec<Objective>,
    /// Parallel mission thread's wait for tv_enc_jungle_walk.
    pub entrance: Wait,
    /// First Jungle Walk objectives following its entry save.
    pub jungle: Vec<Objective>,
}

fn objectives<R: Read + Seek>(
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
        let gate = wait(map, volumes, row, &name)?;
        let Some([diagnostic, set]) = body.get(i + 1..i + 3) else {
            return Err(invalid(format!("truncated assignment after {name}")));
        };
        if !diagnostic.builtin("if")
            || !diagnostic.arg(0)?.named("debug")
            || !diagnostic.arg(1)?.builtin("print")
            || !set.builtin("set")
            || set.arg(0)?.kind != Kind::Global(global)
            || set.arg(1)?.short() != Some(expected)
        {
            return Err(invalid(format!("invalid objective after {name}")));
        }
        let save = body
            .get(i + 3)
            .is_some_and(|e| e.builtin("game_save") && e.args.is_empty());
        steps.push(Objective {
            name,
            gate,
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
        let wait = main.arg(
            i.checked_sub(1)
                .ok_or_else(|| invalid("missing Jungle Walk wait"))?,
        )?;
        let or = wait.arg(0)?;
        let gate = main.arg(i)?.arg(0)?;
        let compare = |e: &Expr, op: &str| -> Result<bool> {
            Ok(e.builtin(op)
                && e.arg(0)?.kind == Kind::Global(self.insertion_global)
                && e.arg(1)?.short() == Some(2))
        };
        if !wait.builtin("sleep_until")
            || wait.args.len() != 2
            || !or.builtin("or")
            || or.args.len() != 2
            || !compare(or.arg(1)?, ">=")?
            || !compare(gate, "<=")?
        {
            return Err(invalid("invalid Jungle Walk insertion gate"));
        }
        let entrance = player_wait(map, volumes, wait, or.arg(0)?, "tv_enc_jungle_walk")?;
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
        Ok(JungleRoute {
            crater,
            entrance,
            jungle,
        })
    }
}
