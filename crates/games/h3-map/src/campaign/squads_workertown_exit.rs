//! Workertown's last reinforcement wakes the disperse thread. Its
//! navigation wake is unconditional after the population wait.
use super::*;

/// Workertown's Flood dispersal (`sc_wt_disperse`) and exit nav point (`cs_wt_navpoint_end`).
#[derive(Debug)]
pub struct WorkertownExit {
    /// Index of `gr_wt_flood` in the scenario's squad groups.
    pub group: usize,
    /// Index of `nav_workertown_end` in the scenario's cutscene flags.
    pub flag: usize,
    /// Task count of `obj_wt_flood/main_gate` at or below which the Flood disperse.
    pub limit: i16,
    /// Polling interval of the dispersal wait.
    pub period: i16,
    /// Ticks the nav point script waits for `g_wh_obj_control` before showing the nav point.
    pub timeout: i32,
}

fn control(e: &Expr, slot: usize, op: &str, value: i16) -> bool {
    builtin(e, op, "boolean", 2)
        && e.args[0].kind == Kind::Global(slot)
        && e.args[0].ty == "short"
        && e.args[0].named("g_wh_obj_control")
        && e.args[1].short() == Some(value)
}

fn navpoint(e: &Expr, on: bool) -> bool {
    let call = if on {
        "hud_activate_team_nav_point_flag"
    } else {
        "hud_deactivate_team_nav_point_flag"
    };
    builtin(e, call, "void", if on { 3 } else { 2 })
        && e.args[0].ty == "team"
        && e.args[0].named("player")
        && e.args[0].kind == Kind::Literal(0x0001_ffff)
        && flag(&e.args[1])
        && (!on || e.args[2].kind == Kind::Literal(0.55f32.to_bits()) && e.args[2].ty == "real")
}

fn flag(e: &Expr) -> bool {
    e.ty == "cutscene_flag" && e.named("nav_workertown_end") && e.kind == Kind::Literal(0x0023_ffff)
}

/// Reads and checks Workertown's dispersal and exit nav point scripts.
pub fn read_workertown_exit<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    wt: &Workertown,
    plan: &Warehouse,
) -> Result<WorkertownExit> {
    let bad = || invalid("unsupported Workertown dispersal or exit prompt");
    let p = &wt.program;
    let end = p.script("cs_wt_navpoint_end", "dormant")?;
    let disperse = p.script("sc_wt_disperse", "dormant")?;
    let place = dormant(p, "sc_wt_ai_placement")?;
    let [wait, print, scatter, wake] = dormant(p, "sc_wt_disperse")? else {
        return Err(bad());
    };
    if place.len() != 23
        || !place[21].wakes(disperse)
        || !matches!(wt.waves.last(), Some(Wave::Place {slot, ..})
                if wt.actors.squads.get(*slot).is_some_and(|s| s.expression == place[20].id))
        || !builtin(wait, "sleep_until", "void", 2)
        || !distance::population(
            &wait.args[0],
            "<=",
            "obj_wt_flood/main_gate",
            0xa003_0000,
            5,
        )
        || wait.args[1].short() != Some(5)
        || !builtin(print, "print", "void", 1)
        || !builtin(scatter, "ai_flood_disperse", "void", 2)
        || scatter.args[0].kind != Kind::Literal(0x4000_000e)
        || !scatter.args[0].named("gr_wt_flood")
        || scatter.args[1].kind != Kind::Literal(0xbfff_0002)
        || !scatter.args[1].named("obj_wh_flood")
        || !wake.wakes(end)
        || [disperse, end].into_iter().any(|i| {
            p.scripts
                .iter()
                .flat_map(|s| s.root.walk())
                .filter(|e| e.wakes(i))
                .count()
                != 1
        })
    {
        return Err(bad());
    }

    // The first root, verified by the distance reader, handles only
    // isolated squad 54. All other objective-zero squads belong to 14.
    let src = fields(&mission.scenario.root);
    let owners = src.block("squad_groups")?;
    let group = owners.get(14).ok_or_else(bad)?;
    let objectives = src.block("ai_objectives")?;
    let named =
        |r: &Struct, n: &str| r.int("name").and_then(|v| map.string_id(v as u32)) == Some(n);
    let f = fields(objectives.first().ok_or_else(bad)?).block("tasks")?;
    if name(group, "name")? != "gr_wt_flood"
        || group.int("parent_index") != Some(7)
        || group.int("initial_objective_index") != Some(-1)
        || owners.iter().any(|g| g.int("parent_index") == Some(14))
        || !named(objectives.get(2).ok_or_else(bad)?, "obj_wh_flood")
        || f.get(4).and_then(|r| r.int("next_sibling_index")) != Some(3)
        || f[3].int("parent_index") != Some(-1)
        || f[3].int("next_sibling_index") != Some(-1)
        || !named(&f[3], "main_gate")
    {
        return Err(bad());
    }
    // The normal gate has a cap. The next assault gate has an uncapped
    // path to mg_fallback with areas even when both of its siblings fill.
    pure::child_path(f, 3, &[7, 11])?;
    pure::child_path(f, 11, &[0, 1, 2])?;
    for (i, label, gate) in [
        (3, "main_gate", true),
        (11, "mg_assault_gate", true),
        (2, "mg_fallback", false),
    ] {
        if !named(&f[i], label)
            || !pure::unrestricted(&f[i], gate, false)
            || !gate && fields(&f[i]).block("areas")?.is_empty()
        {
            return Err(bad());
        }
    }
    let mut members = BTreeSet::new();
    for (i, s) in src.block("squads")?.iter().enumerate() {
        let inside = s.int("parent_squad_group_index") == Some(14);
        if inside != (s.int("initial_objective_index") == Some(0) && i != 54)
            || inside && s.int("initial_task_index") != Some(-1)
        {
            return Err(bad());
        }
        if inside {
            members.insert(i);
        }
    }
    if members.len() != 9
        || members
            != wt
                .actors
                .squads
                .iter()
                .filter(|s| s.parent == 14)
                .map(|s| s.index)
                .collect::<BTreeSet<_>>()
    {
        return Err(bad());
    }

    let [delay, branch] = dormant(p, "cs_wt_navpoint_end")? else {
        return Err(bad());
    };
    let wh = plan.control_global;
    if !builtin(delay, "sleep_until", "void", 3)
        || !control(&delay.args[0], wh, ">=", 1)
        || delay.args[1].short() != Some(1)
        || delay.args[2].ty != "long"
        || delay.args[2].kind != Kind::Literal(600)
        || !builtin(branch, "if", "void", 2)
        || !control(&branch.args[0], wh, "<=", 0)
        || !builtin(&branch.args[1], "begin", "void", 3)
        || !named(
            src.block("cutscene_flags")?.get(35).ok_or_else(bad)?,
            "nav_workertown_end",
        )
    {
        return Err(bad());
    }
    let [start, wait_exit, finish] = branch.args[1].args.as_slice() else {
        return Err(bad());
    };
    if !navpoint(start, true)
        || !navpoint(finish, false)
        || !builtin(wait_exit, "sleep_until", "void", 2)
        || wait_exit.args[1].short() != Some(1)
        || !builtin(&wait_exit.args[0], "or", "boolean", 2)
        || !control(&wait_exit.args[0].args[1], wh, ">=", 1)
    {
        return Err(bad());
    }
    let near = &wait_exit.args[0].args[0];
    if !builtin(near, "<=", "boolean", 2)
        || near.args[1].kind != Kind::Literal(1f32.to_bits())
        || !builtin(&near.args[0], "objects_distance_to_flag", "real", 2)
        || !builtin(&near.args[0].args[0], "players", "object_list", 0)
        || !flag(&near.args[0].args[1])
    {
        return Err(bad());
    }
    Ok(WorkertownExit {
        group: 14,
        flag: 35,
        limit: 5,
        period: 5,
        timeout: 600,
    })
}

impl WorkertownExit {
    /// Project the common Room A destination of the normal and assault branches.
    /// Keep this optional and independent of the marker's verified wake.
    pub fn room_a_areas<R: Read + Seek>(
        &self,
        map: &H3Map<R>,
        mission: &Mission,
        p: &Program,
        plan: &Warehouse,
    ) -> Result<BTreeSet<usize>> {
        let bad = || invalid("unsupported Warehouse dispersal areas or activation");
        let objective = fields(&mission.scenario.root)
            .block("ai_objectives")?
            .get(2)
            .ok_or_else(bad)?;
        let tasks = fields(objective).block("tasks")?;
        let named = |i: usize, label: &str| {
            tasks
                .get(i)
                .and_then(|r| r.int("name"))
                .and_then(|id| map.string_id(id as u32))
                == Some(label)
        };
        for (parent, children) in [
            (21, &[4, 6, 3][..]),
            (3, &[0, 1, 23, 24][..]),
            (23, &[2, 11, 12][..]),
            (24, &[14, 15, 16][..]),
        ] {
            pure::child_path(tasks, parent, children)?;
            if tasks[*children.last().ok_or_else(bad)? as usize].int("next_sibling_index")
                != Some(-1)
            {
                return Err(bad());
            }
        }
        if objective.int("first_task_index") != Some(21)
            || !named(21, "main_gate")
            || !pure::unrestricted(&tasks[21], true, false)
            || tasks[21].int("parent_index") != Some(-1)
            || tasks[21].int("next_sibling_index") != Some(-1)
            || !named(3, "room_a_gate")
            || !named(23, "rca_normal_gate")
            || !named(24, "rca_assault_gate")
            || !pure::unrestricted(&tasks[24], true, false)
            || tasks[23].int("maximum_body_count") != Some(6)
            || [0, 1]
                .iter()
                .any(|&i| tasks[i].int("flags") != Some(1 << 10))
        {
            return Err(bad());
        }
        // Higher-priority rooms must not be eligible at the same control values.
        let wh = plan.control_global;
        for (i, lower, upper) in [(3, None, 3), (4, Some(8), 11), (6, Some(4), 7)] {
            let index = p.script(&format!("obj_wroom__2_{i}"), "static")?;
            let [test] = p.scripts[index].root.args.as_slice() else {
                return Err(bad());
            };
            if tasks[i].int("script_index") != Some(index as i64)
                || !pure::uncapped(&tasks[i], true)
                || tasks[i].enum_name("filter") != Some("none")
                || tasks[i].int("filter_flags") != Some(0)
                || !match lower {
                    None => control(test, wh, "<=", upper),
                    Some(lo) => {
                        builtin(test, "and", "boolean", 2)
                            && control(&test.args[0], wh, ">=", lo)
                            && control(&test.args[1], wh, "<=", upper)
                    }
                }
            {
                return Err(bad());
            }
        }
        let branch = |rows: [usize; 3]| -> Result<BTreeSet<usize>> {
            let mut areas = BTreeSet::new();
            for i in rows {
                let t = &tasks[i];
                let refs = fields(t).block("areas")?;
                if t.int("flags") != Some(0)
                    || t.int("first_child_index") != Some(-1)
                    || t.int("inhibit_on_difficulty") != Some(0)
                    || t.int("squad_group_filter_index") != Some(-1)
                    || t.int("script_index") != Some(-1)
                    || t.int("command_script_index") != Some(-1)
                    || t.int("filter_flags") != Some(0)
                    || t.enum_name("filter") != Some("none")
                    || refs.is_empty()
                {
                    return Err(bad());
                }
                for a in refs {
                    if a.int("zone_index") != Some(2)
                        || a.enum_name("area_type") != Some("normal")
                        || a.int("character_flags") != Some(0)
                        || !matches!(a.int("flags"), Some(0 | 1))
                    {
                        return Err(bad());
                    }
                    areas.insert(usize::try_from(number(a, "area_index")?).map_err(|_| bad())?);
                }
            }
            Ok(areas)
        };
        let normal = branch([2, 11, 12])?;
        if normal != branch([14, 15, 16])? {
            return Err(bad());
        }
        Ok(normal)
    }
}
