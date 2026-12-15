//! Workertown's one-shot distance reinforcement. The two top-priority
//! tasks each select one isolated, single-fireteam squad. Neither lives
//! under gr_allies or gr_flood, even after Warehouse takes over.
use super::*;
use crate::tag::Value;

/// The `sc_wt_distance` reinforcement: its pause, its wait on the Flood gate task and the extra placement.
#[derive(Debug)]
pub struct Distance {
    /// Ticks the script sleeps after the first placements.
    pub delay: i16,
    /// Polling interval of the wait on `obj_wt_flood/distance_gate`.
    pub period: i16,
    /// Task count at or below which `obj_wt_flood/distance_gate` releases the wait.
    pub limit: i16,
    /// How many `sq_wt_distance_flood` actors the script places while the Marines live.
    pub count: i16,
}

pub(super) fn population(test: &Expr, op: &str, name: &str, task: u32, limit: i16) -> bool {
    builtin(test, op, "boolean", 2)
        && builtin(&test.args[0], "ai_task_count", "short", 1)
        && test.args[0].args[0].ty == "ai"
        && test.args[0].args[0].kind == Kind::Literal(task)
        && test.args[0].args[0].named(name)
        && test.args[1].short() == Some(limit)
}

fn task(row: &Struct, group: i64, gate: bool, command: i64, activation: i64) -> bool {
    row.int("flags") == Some(if gate { 4 } else { 0 })
        // Bit three inhibits grenades, not the Marine task itself.
        && row.int("inhibit_groups") == Some(if group == 15 { 8 } else { 0 })
        && row.int("inhibit_on_difficulty") == Some(0)
        && row.int("squad_group_filter_index") == Some(group)
        && row.int("entry_script_index") == Some(-1)
        && row.int("command_script_index") == Some(command)
        && row.int("exhaustion_script_index") == Some(-1)
        && row.int("script_index") == Some(activation)
        && row.int("lifetime_count") == Some(0)
        && row.int("filter_flags") == Some(0)
        && row.enum_name("filter") == Some("none")
        && matches!(row.get("capacity"), Some(Value::Ints(v)) if v.as_slice() == [0,0])
        && row.int("maximum_body_count") == Some(0)
        && row.float("minimum_strength") == Some(0.0)
        && row.block("areas").is_some_and(|a| a.is_empty() == gate)
        && row.block("activation_script").is_some_and(|a| a.len() == usize::from(activation >= 0))
}

pub(in crate::campaign::squads) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    root: &Struct,
    p: &Program,
) -> Result<Distance> {
    let bad = || invalid("unverified Workertown distance reinforcement");
    let body = dormant(p, "sc_wt_distance")?;
    let [marines, _, flood, effect, pause, set, wait, branch] = body else {
        return Err(bad());
    };
    let ready =
        |e: &Expr| e.kind == Kind::Global(28) && e.ty == "boolean" && e.named("b_wt_distance_mar");
    let yes = |e: &Expr| e.ty == "boolean" && matches!(e.kind, Kind::Literal(v) if v >> 24 == 1);
    let in_gate =
        |e: &Expr, op, limit| population(e, op, "obj_wt_flood/distance_gate", 0xa004_0000, limit);
    let alive = |e: &Expr| population(e, ">", "obj_wt_allies/distance_mar", 0xa013_0001, 0);
    if !builtin(marines, "ai_place", "void", 1)
        || marines.args[0].kind != Kind::Literal(0x2000_0035)
        || !builtin(flood, "ai_place", "void", 1)
        || flood.args[0].kind != Kind::Literal(0x2000_0036)
        || !builtin(effect, "effect_new_on_object_marker", "void", 3)
        || !builtin(pause, "sleep", "void", 1)
        || pause.args[0].short() != Some(10)
        || !builtin(set, "set", "void", 2)
        || !ready(&set.args[0])
        || !yes(&set.args[1])
        || !p.globals.get(28).is_some_and(|g| {
            g.name == "b_wt_distance_mar" && matches!(g.root.kind, Kind::Literal(v) if v >> 24 == 0)
        })
        || !builtin(wait, "sleep_until", "void", 2)
        || !in_gate(&wait.args[0], "<=", 2)
        || wait.args[1].short() != Some(1)
        || !builtin(branch, "if", "void", 2)
        || !alive(&branch.args[0])
        || !builtin(&branch.args[1], "ai_place", "void", 2)
        || branch.args[1].args[0].kind != flood.args[0].kind
        || branch.args[1].args[0].ty != "ai"
        || !branch.args[1].args[0].named("sq_wt_distance_flood")
        || branch.args[1].args[1].short() != Some(4)
    {
        return Err(bad());
    }

    let source = fields(root);
    let groups = source.block("squad_groups")?;
    let rows = source.block("squads")?;
    let objectives = source.block("ai_objectives")?;
    let named =
        |r: &Struct, name: &str| r.int("name").and_then(|i| map.string_id(i as u32)) == Some(name);
    for (obj, group, squad, suffix, first, label, goal) in [
        (0, 16, 54, "flood", 4, "obj_wt_flood", "distance_gate"),
        (1, 15, 53, "mar", 19, "obj_wt_allies", "distance_mar"),
    ] {
        let g = groups.get(group as usize).ok_or_else(bad)?;
        let s = rows.get(squad).ok_or_else(bad)?;
        let o = objectives.get(obj).ok_or_else(bad)?;
        let t = fields(o).block("tasks")?.get(first).ok_or_else(bad)?;
        if name(g, "name")? != format!("gr_wt_distance_{suffix}")
            || g.int("parent_index") != Some(-1)
            || g.int("initial_objective_index") != Some(-1)
            || groups
                .iter()
                .any(|child| child.int("parent_index") == Some(group))
            || rows.iter().enumerate().any(|(i, row)| {
                (i == squad) != (row.int("parent_squad_group_index") == Some(group))
            })
            || name(s, "name")? != format!("sq_wt_distance_{suffix}")
            || s.int("initial_objective_index") != Some(obj as i64)
            || s.int("initial_task_index") != Some(-1)
            || fields(s).block("fire_teams")?.len() != 1
            || !named(o, label)
            || o.int("first_task_index") != Some(first as i64)
            || !named(t, goal)
            || t.int("parent_index") != Some(-1)
            || t.int("priority") != Some(100)
            || !task(t, group, obj == 0, -1, -1)
        {
            return Err(bad());
        }
    }
    // While Marines live the uncapped dg_main branch has an area. Without
    // them dg_ledge remains available. Marine withdrawal can only begin
    // after the ten-tick pause and an empty Flood task, inside distance_mar.
    let f = fields(&objectives[0]).block("tasks")?;
    let m = fields(&objectives[1]).block("tasks")?;
    let lead = p.script("obj_wdg_ma_0_5", "static")?;
    let leave = p.script("obj_wdista_1_20", "static")?;
    let [test] = p.scripts[leave].root.args.as_slice() else {
        return Err(bad());
    };
    if !matches!(p.scripts[lead].root.args.as_slice(), [e] if alive(e))
        || !builtin(test, "and", "boolean", 2)
        || !builtin(&test.args[0], "=", "boolean", 2)
        || !ready(&test.args[0].args[0])
        || !yes(&test.args[0].args[1])
        || !in_gate(&test.args[1], "=", 0)
        || f[4].int("first_child_index") != Some(5)
        || m[19].int("first_child_index") != Some(20)
    {
        return Err(bad());
    }
    for (tasks, index, label, parent, next, command, script) in [
        (f, 5, "dg_main", 4, 6, -1, lead as i64),
        (
            f,
            6,
            "dg_ledge",
            4,
            -1,
            p.script("cs_wt_flood_look", "command_script")? as i64,
            -1,
        ),
        (
            m,
            20,
            "distance_mar_away",
            19,
            -1,
            p.script("cs_wt_mar_run", "command_script")? as i64,
            leave as i64,
        ),
    ] {
        let row = tasks.get(index).ok_or_else(bad)?;
        if !named(row, label)
            || row.int("parent_index") != Some(parent)
            || row.int("next_sibling_index") != Some(next)
            || row.int("first_child_index") != Some(-1)
            || !task(row, -1, false, command, script)
        {
            return Err(bad());
        }
    }
    // No objective assignment or dispersal can capture either orphan.
    for e in p.scripts.iter().flat_map(|s| s.root.walk()) {
        if e.builtin("ai_migrate") || e.builtin("ai_set_task") {
            return Err(bad());
        }
        if e.builtin("ai_set_objective") || e.builtin("ai_flood_disperse") {
            let Kind::Literal(id) = e.arg(0)?.kind else {
                return Err(bad());
            };
            let index = (id & 0xffff) as usize;
            match id >> 16 {
                0x4000 if index < groups.len() && !matches!(index, 15 | 16) => (),
                0x2000 if index < rows.len() && !matches!(index, 53 | 54) => (),
                _ => return Err(bad()),
            }
        }
    }
    Ok(Distance {
        delay: pause.args[0].short().ok_or_else(bad)?,
        period: wait.args[1].short().ok_or_else(bad)?,
        limit: wait.args[0].args[1].short().ok_or_else(bad)?,
        count: branch.args[1].args[1].short().ok_or_else(bad)?,
    })
}
