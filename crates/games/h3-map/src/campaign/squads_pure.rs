//! A task counter can use an H2 group operand only if the two sets of
//! actors remain identical. This proves one such case, not a general
//! conversion of objective tasks to squad groups.
use super::*;
use crate::tag::Value;

const GROUP: usize = 34;
const STALKER: &str = r"objects\characters\flood_stalker\ai\flood_pureform_stalker";

/// One independent, single-shot test after a player progress wait.
#[derive(Debug)]
pub struct PureStep {
    /// Objective counter value required before this population test.
    pub control: i16,
    /// Objective wait polling interval, in ticks.
    pub period: i16,
    /// Population threshold guarding the conditional placement.
    pub limit: i16,
    /// Range of actor squad rows placed by this step.
    pub rows: std::ops::Range<usize>,
}

/// Later placements in sc_la_flood_spawn. Group indices belong to H3.
#[derive(Debug)]
pub struct PureWaves {
    /// Resolved pure-form squads with their source group hierarchy.
    pub actors: Allies,
    /// Source squad-group index whose membership matches the counted task.
    pub group: usize,
    /// Progress waits and single-shot population tests in source order.
    pub steps: Vec<PureStep>,
}

pub(super) fn uncapped(row: &Struct, gate: bool) -> bool {
    row.int("flags") == Some(if gate { 4 } else { 0 })
        && row.int("inhibit_on_difficulty") == Some(0)
        && row.int("inhibit_groups") == Some(0)
        && row.int("squad_group_filter_index") == Some(-1)
        && row.int("entry_script_index") == Some(-1)
        && row.int("command_script_index") == Some(-1)
        && row.int("exhaustion_script_index") == Some(-1)
        && row.int("lifetime_count") == Some(0)
        && row.int("maximum_body_count") == Some(0)
        && row.float("minimum_strength") == Some(0.0)
        && matches!(row.get("capacity"), Some(Value::Ints(v)) if v.as_slice() == [0,0])
}

pub(super) fn unrestricted(row: &Struct, gate: bool, pure: bool) -> bool {
    uncapped(row, gate)
        && row.int("filter_flags") == Some(i64::from(pure))
        && row.enum_name("filter") == Some(if pure { "flood_pureform" } else { "none" })
        && row.int("script_index") == Some(-1)
        && row.block("activation_script").is_some_and(|s| s.is_empty())
}

fn gate_tree<R: Read + Seek>(map: &H3Map<R>, obj: &Struct) -> Result<()> {
    let bad = || invalid("Lakebed Pure Form gate no longer covers all Pure Forms");
    let tasks = fields(obj).block("tasks")?;
    let task = |i: usize| tasks.get(i).ok_or_else(bad);
    let named = |r: &Struct, name: &str| {
        r.int("name").and_then(|id| map.string_id(id as u32)) == Some(name)
    };
    // Verify an always-open path to a task with areas, even when every
    // conditional child above it is full or inactive.
    if !named(obj, "obj_la_flood")
        || obj.int("first_task_index") != Some(3)
        || !named(task(3)?, "main_gate")
        || !unrestricted(task(3)?, true, false)
        || task(3)?.int("parent_index") != Some(-1)
        || task(3)?.int("next_sibling_index") != Some(-1)
        || !named(task(0)?, "pure_gate")
        || !unrestricted(task(0)?, true, true)
        || !named(task(29)?, "pg_fallback_gate")
        || !unrestricted(task(29)?, true, false)
        || !named(task(31)?, "pg_fg_forward")
        || !unrestricted(task(31)?, false, false)
        || fields(task(31)?).block("areas")?.is_empty()
    {
        return Err(bad());
    }
    for (parent, path) in [
        (3, &[0][..]),
        (0, &[26, 32, 29][..]),
        (29, &[25, 30, 31][..]),
    ] {
        child_path(tasks, parent, path)?;
    }
    Ok(())
}

pub(super) fn child_path(tasks: &[Struct], parent: usize, path: &[i16]) -> Result<()> {
    let bad = || invalid("unexpected Floodgate task hierarchy");
    let task = |i: usize| tasks.get(i).ok_or_else(bad);
    let mut next = number(task(parent)?, "first_child_index")?;
    for &child in path {
        if next != child || number(task(child as usize)?, "parent_index")? != parent as i16 {
            return Err(bad());
        }
        next = number(task(child as usize)?, "next_sibling_index")?;
    }
    Ok(())
}

pub(super) fn membership<R: Read + Seek>(
    map: &H3Map<R>,
    root: &Struct,
    program: &Program,
    plan: &Warehouse,
) -> Result<()> {
    let bad = || invalid("Lakebed Pure Form task and group membership differ");
    let objective = fields(root)
        .block("ai_objectives")?
        .get(10)
        .ok_or_else(bad)?;
    gate_tree(map, objective)?;
    let groups = fields(root).block("squad_groups")?;
    for (index, label, parent) in [
        (0, "gr_all", -1),
        (34, "gr_la_pureforms", 32),
        (35, "gr_la_pure_ini_01", 34),
        (36, "gr_la_pure_ini_02", 34),
        (32, "gr_la_flood", 7),
        (7, "gr_flood", 0),
    ] {
        let row = groups.get(index).ok_or_else(bad)?;
        if name(row, "name")? != label
            || number(row, "parent_index")? != parent
            || number(row, "initial_objective_index")? != -1
        {
            return Err(bad());
        }
    }
    if groups
        .iter()
        .enumerate()
        .any(|(i, g)| matches!(g.int("parent_index"), Some(34..=36)) != matches!(i, 35 | 36))
    {
        return Err(bad());
    }
    // Account for start overrides as well as fireteam defaults, including
    // squads never selected by the direct insertion.
    let palette = fields(root)
        .block("character_palette")?
        .iter()
        .map(|r| {
            let id = reference(map, r, "character", "char")?;
            map.tag_name(id).ok_or_else(bad)
        })
        .collect::<Result<Vec<_>>>()?;
    // These are the three Pure Form slots of this mission. Reject palette
    // changes rather than inferring actor type from a path fragment.
    if palette.len() != 19
        || palette[12..15]
            != [
                r"objects\characters\flood_ranged\ai\flood_pureform_ranged",
                STALKER,
                r"objects\characters\flood_tank\ai\flood_pureform_tank",
            ]
    {
        return Err(bad());
    }
    for squad in fields(root).block("squads")? {
        let inside = matches!(number(squad, "parent_squad_group_index")?, 34..=36);
        if inside
            && (number(squad, "initial_objective_index")? != 10
                || number(squad, "initial_task_index")? != -1)
        {
            return Err(bad());
        }
        for team in fields(squad).block("fire_teams")? {
            for start in fields(team).block("starting_locations")? {
                let index = match number(start, "character_type_index")? {
                    -1 => number(team, "character_type_index")?,
                    other => other,
                };
                let path = *palette.get(index as usize).ok_or_else(bad)?;
                if inside != palette[12..15].contains(&path) || (inside && path != STALKER) {
                    return Err(bad());
                }
            }
        }
    }
    // All seven objective assignments in this mission are group operations.
    // Only the Flood transfer can include Pure Forms. It preserves their
    // objective, even when other surviving encounters change membership.
    let mut transfer = None;
    for (i, script) in program.scripts.iter().enumerate() {
        for e in script.root.walk() {
            if e.builtin("ai_migrate") || e.builtin("ai_set_task") {
                return Err(bad());
            }
            if !e.builtin("ai_set_objective") {
                continue;
            }
            let [group, target] = e.args.as_slice() else {
                return Err(bad());
            };
            match group.kind {
                Kind::Literal(0x4000_0001 | 0x4000_0004 | 0x4000_000a) => (),
                Kind::Literal(0x4000_0007)
                    if group.named("gr_flood")
                        && i == plan.lake_a.encounter
                        && target.named("obj_la_flood")
                        && target.kind == Kind::Literal(fields(objective).u32("name")?)
                        && transfer.is_none() =>
                {
                    transfer = Some(e.id)
                }
                _ => return Err(bad()),
            }
        }
    }
    let entrance = dormant(program, "enc_lakebed_a")?;
    if transfer.is_none() || entrance.get(1).map(|e| e.id) != transfer {
        return Err(bad());
    }
    Ok(())
}

/// Resolve the exact post-prefix waits, group and placements. The source
/// tests the task once per threshold. It never waits for a kill count.
pub fn read_lakebed_pure<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    program: &Program,
    plan: &Warehouse,
) -> Result<PureWaves> {
    const NAMES: [&str; 5] = [
        "sq_la_pure02_01",
        "sq_la_pure04_01",
        "sq_la_pure05_01",
        "sq_la_pure06_01",
        "sq_la_pure06_02",
    ];
    let bad = || invalid("unexpected Pure Form reinforcements");
    let zone = &plan.lake_a.switch;
    if map.header().name != "050_floodvoi"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission.zone_members(zone.to)? != zone.members
    {
        return Err(bad());
    }
    membership(map, &mission.scenario.root, program, plan)?;
    let first = prefix(program, plan, LakeA)?.len();
    let body = &dormant(program, "sc_la_flood_spawn")?[first..];
    if body.len() != 6 {
        return Err(bad());
    }
    let mut steps = Vec::new();
    let mut calls = Vec::new();
    for (pair, (value, rows)) in body.chunks_exact(2).zip([(2, 0..1), (4, 1..2), (5, 2..5)]) {
        let (wait, branch) = (&pair[0], &pair[1]);
        if !builtin(wait, "sleep_until", "void", 2)
            || !control(
                &wait.args[0],
                "g_la_obj_control",
                plan.lake_a.control_global,
                value,
                false,
            )
            || wait.args[1].short() != Some(1)
            || !builtin(branch, "if", "void", 2)
            || !task(&branch.args[0], "obj_la_flood/pure_gate", 0xa000_000a, 6)
            || !builtin(&branch.args[1], "begin", "void", rows.len())
        {
            return Err(bad());
        }
        let names: Vec<_> = NAMES[rows.clone()]
            .iter()
            .map(|n| (*n, Condition::Always))
            .collect();
        calls.extend(checked_placements(&branch.args[1].args, &names)?);
        steps.push(PureStep {
            control: value,
            period: 1,
            limit: 6,
            rows,
        });
    }
    let actors = read_zone_calls(map, mission, &zone.members, calls, false)?;
    for (i, s) in actors.squads.iter().enumerate() {
        let [ft] = s.fireteams.as_slice() else {
            return Err(bad());
        };
        let command = match i {
            0 | 1 => "cs_la_pure_jump_d",
            3 => "cs_la_pure_jump_c",
            _ => "cs_la_pure_jump_b",
        };
        if s.name != NAMES[i]
            || s.parent != GROUP as i16
            || s.team != 0
            || s.trigger != -1
            || ft.count != 3
            || program
                .scripts
                .get(ft.script as usize)
                .map(|s| s.name.as_str())
                != Some(command)
            || ft
                .starts
                .iter()
                .any(|p| p.script != -1 || p.bsp != 5 || p.swarm_count != 0)
        {
            return Err(bad());
        }
    }
    Ok(PureWaves {
        actors,
        group: GROUP,
        steps,
    })
}
