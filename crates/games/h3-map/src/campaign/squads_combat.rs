//! The one Flood transfer changes objective membership without changing
//! squad identity. Retain cohorts only for squads with a single placement.
use super::*;

/// Script order: the five Factory squads, then three Lakebed squads.
pub struct CombatWaves {
    /// Resolved Factory and Lakebed combat squads in placement order.
    pub actors: Allies,
    /// Installed combat squads affected by the objective assignment, before
    /// splitting fireteams. Includes Factory waves that can arrive late.
    pub transfer: BTreeSet<usize>,
}

fn gates<R: Read + Seek>(
    map: &H3Map<R>,
    root: &Struct,
    p: &Program,
    plan: &Warehouse,
) -> Result<()> {
    let bad = || invalid("unsupported Floodgate combat task topology");
    let objectives = fields(root).block("ai_objectives")?;
    let fb = objectives.get(8).ok_or_else(bad)?;
    let la = objectives.get(10).ok_or_else(bad)?;
    let named = |r: &Struct, name: &str| {
        r.int("name").and_then(|id| map.string_id(id as u32)) == Some(name)
    };
    if !named(fb, "obj_fb_flood") || fb.int("first_task_index") != Some(0) {
        return Err(bad());
    }
    let a = fields(fb).block("tasks")?;
    let b = fields(la).block("tasks")?;
    // Even if every limited child fills, an unrestricted path leads to
    // a task with areas. Factory control never exceeds seven.
    for (rows, parent, path) in [
        (a, 0, &[9, 10, 16, 17][..]),
        (a, 17, &[18, 19][..]),
        (b, 3, &[0, 1][..]),
        (b, 1, &[2, 4, 5, 16][..]),
        (b, 16, &[20, 17, 19, 18][..]),
    ] {
        pure::child_path(rows, parent, path)?;
    }
    let end = &a[19];
    let combat = &b[1];
    let [blank] = fields(combat).block("activation_script")? else {
        return Err(bad());
    };
    let [active] = fields(end).block("activation_script")? else {
        return Err(bad());
    };
    let index = p.script("obj_fsra_o_8_19", "static")?;
    let [test] = p.scripts[index].root.args.as_slice() else {
        return Err(bad());
    };
    if !named(&a[0], "main_gate")
        || !pure::unrestricted(&a[0], true, false)
        || a[0].int("parent_index") != Some(-1)
        || a[0].int("next_sibling_index") != Some(-1)
        || !pure::unrestricted(&a[17], true, false)
        || !named(end, "sra_objcon_7")
        || !pure::uncapped(end, false)
        || end.enum_name("filter") != Some("none")
        || end.int("filter_flags") != Some(0)
        || fields(end).block("areas")?.is_empty()
        || end.int("script_index") != Some(index as i64)
        || name(active, "script_name")? != p.scripts[index].name
        || !builtin(test, "<=", "boolean", 2)
        || test.args[0].kind != Kind::Global(plan.factory.control_global)
        || test.args[1].short() != Some(7)
        || !named(combat, "combat_gate")
        || !pure::uncapped(combat, true)
        || combat.enum_name("filter") != Some("flood_combat")
        || combat.int("filter_flags") != Some(1)
        || combat.int("script_index") != Some(-1)
        || !name(blank, "script_source")?.is_empty()
        || !pure::unrestricted(&b[16], true, false)
        || !pure::unrestricted(&b[18], false, false)
        || fields(&b[18]).block("areas")?.is_empty()
    {
        return Err(bad());
    }
    Ok(())
}

fn inherited(s: &Squad, groups: &[Group]) -> Result<bool> {
    let mut at = s.parent;
    for _ in 0..=groups.len() {
        if at == -1 {
            return Ok(false);
        }
        if at == 7 {
            return Ok(true);
        }
        at = groups
            .iter()
            .find(|g| g.index == at as usize)
            .ok_or_else(|| invalid("missing Floodgate group ancestor"))?
            .parent;
    }
    Err(invalid("cyclic Floodgate group"))
}

fn combat(s: &Squad) -> Result<bool> {
    let mut same = None;
    for team in &s.fireteams {
        for start in &team.starts {
            let char = start
                .loadout
                .character
                .as_ref()
                .or(team.loadout.character.as_ref())
                .ok_or_else(|| invalid("unresolved Flood character"))?;
            let yes = match char.path.as_str() {
                r"objects\characters\floodcombat_human\ai\flood_combat_human"
                | r"objects\characters\floodcombat_elite\ai\floodcombat_elite"
                | r"objects\characters\floodcombat_brute\ai\floodcombat_brute" => true,
                r"objects\characters\flood_stalker\ai\flood_pureform_stalker"
                | r"objects\characters\flood_infection\ai\flood_infection"
                | r"objects\characters\floodcarrier\ai\flood_carrier" => false,
                _ => return Err(invalid(format!("unsupported transfer class {}", char.path))),
            };
            if same.replace(yes).is_some_and(|a| a != yes) {
                return Err(invalid("mixed combat and noncombat starts"));
            }
        }
    }
    same.ok_or_else(|| invalid("empty transfer squad"))
}

/// Resolve the two task predicates, transfer, post-transfer waits and
/// reinforcements against the same single-placement encounter projection.
pub fn read_floodgate_combat<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    p: &Program,
    plan: &Warehouse,
    installed: &Allies,
) -> Result<CombatWaves> {
    let bad = || invalid("unexpected Floodgate combat reinforcements");
    let root = &mission.scenario.root;
    if map.header().name != "050_floodvoi"
        || map.singleton(FourCc::new("scnr").unwrap())? != mission.scenario.id
        || mission.zone_members(plan.factory.switch.to)? != plan.factory.switch.members
        || mission.zone_members(plan.lake_a.switch.to)? != plan.lake_a.switch.members
    {
        return Err(bad());
    }
    pure::membership(map, root, p, plan)?;
    let groups = fields(root).block("squad_groups")?;
    for (index, label, parent) in [(28, "gr_fb_flood", 7), (33, "gr_la_combat", 32)] {
        let row = groups.get(index).ok_or_else(bad)?;
        if name(row, "name")? != label
            || number(row, "parent_index")? != parent
            || number(row, "initial_objective_index")? != -1
            || groups
                .iter()
                .any(|g| g.int("parent_index") == Some(index as i64))
        {
            return Err(bad());
        }
    }
    gates(map, root, p, plan)?;
    let n = prefix(p, plan, Factory)?.len();
    let rest = &dormant(p, "sc_fb_spawn")?[n..];
    let [_, _, _, gate, _, _, _, stop, ..] = rest else {
        return Err(bad());
    };
    if !builtin(gate, "sleep_until", "void", 2)
        || !task(&gate.args[0], "obj_fb_flood/main_gate", 0xa000_0008, 1)
        || gate.args[1].short() != Some(1)
        || !stop.builtin("sleep_until")
    {
        return Err(bad());
    }
    let names = [
        "sq_fb_flood04",
        "sq_fb_flood05",
        "sq_fb_flood06",
        "sq_fb_flood07",
        "sq_fb_flood08",
    ];
    let calls = checked_placements(&rest[1..7], &names.map(|s| (s, Condition::Always)))?;
    let mut actors = read_zone_calls(map, mission, &plan.factory.switch.members, calls, false)?;
    for (s, expected) in actors.squads.iter().zip(names) {
        let [ft] = s.fireteams.as_slice() else {
            return Err(bad());
        };
        if s.name != expected
            || (s.parent, s.team, s.objective, s.task, s.trigger) != (28, 4, 8, -1, -1)
            || ft.script != -1
            || ft
                .starts
                .iter()
                .any(|v| v.bsp != 4 || v.script != -1 || v.swarm_count != 0)
        {
            return Err(bad());
        }
    }
    let wake = p.script("sc_la_combat_spawn", "dormant")?;
    let entrance = dormant(p, "enc_lakebed_a")?;
    if !entrance.get(6).is_some_and(|e| e.wakes(wake))
        || entrance[..6]
            .iter()
            .any(|e| e.builtin("sleep") || e.builtin("sleep_until"))
        || entrance
            .iter()
            .flat_map(Expr::walk)
            .filter(|e| e.wakes(wake))
            .count()
            != 1
    {
        return Err(bad());
    }
    let body = dormant(p, "sc_la_combat_spawn")?;
    let names = ["sq_la_combat_04", "sq_la_combat_05", "sq_la_combat_06"];
    if body.len() != 9 {
        return Err(bad());
    }
    let mut calls = Vec::new();
    for ((chunk, at), name) in body.chunks_exact(3).zip([1, 2, 4]).zip(names) {
        if !builtin(&chunk[0], "sleep_until", "void", 2)
            || !control(
                &chunk[0].args[0],
                "g_la_obj_control",
                plan.lake_a.control_global,
                at,
                false,
            )
            || chunk[0].args[1].short() != Some(1)
            || !builtin(&chunk[1], "sleep_until", "void", 2)
            || !task(
                &chunk[1].args[0],
                "obj_la_flood/combat_gate",
                0xa001_000a,
                6,
            )
            || chunk[1].args[1].short() != Some(1)
        {
            return Err(bad());
        }
        calls.extend(checked_placements(
            &chunk[2..],
            &[(name, Condition::Always)],
        )?);
    }
    let lake = read_zone_calls(map, mission, &plan.lake_a.switch.members, calls, false)?;
    for (i, s) in lake.squads.iter().enumerate() {
        let command = if i == 2 {
            "cs_la_combat_floodship"
        } else {
            "cs_la_roof_jump"
        };
        if s.name != names[i]
            || (s.parent, s.team, s.objective, s.task, s.trigger) != (33, 0, 10, -1, -1)
            || s.fireteams.len() != 3
            || s.fireteams.iter().any(|ft| {
                p.scripts.get(ft.script as usize).map(|s| s.name.as_str()) != Some(command)
                    || ft
                        .starts
                        .iter()
                        .any(|v| v.bsp != 5 || v.script != -1 || v.swarm_count != 0)
            })
        {
            return Err(bad());
        }
    }
    actors.squads.extend(lake.squads);
    for g in lake.groups {
        if !actors.groups.iter().any(|x| x.index == g.index) {
            actors.groups.push(g);
        }
    }
    actors.groups.sort_by_key(|g| g.index);
    let mut transfer = BTreeSet::new();
    let mut unique = BTreeSet::new();
    for batch in [installed, &actors] {
        for s in &batch.squads {
            if !unique.insert(s.index) {
                return Err(invalid("repeated Floodgate cohort"));
            }
            if (s.parent == 28) != (s.objective == 8)
                || (s.parent == 33 && s.objective != 10)
                || (matches!(s.objective, 8 | 10) && s.task != -1)
            {
                return Err(bad());
            }
            if !inherited(s, &batch.groups)? {
                continue;
            }
            let selected = combat(s)?;
            if (s.objective == 8 && !selected)
                || (s.objective == 10 && (s.parent == 33) != selected)
            {
                return Err(bad());
            }
            if selected && s.objective != 10 {
                transfer.insert(s.index);
            }
        }
    }
    Ok(CombatWaves { actors, transfer })
}
