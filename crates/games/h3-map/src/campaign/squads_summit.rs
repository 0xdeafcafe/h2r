//! Halo's Ziggurat summit. The two branches share pure-form squads.
//! Keep each squad once and issue every scripted placement in sequence.
use super::*;
use crate::campaign::scripts::{Program, halo::ziggurat};
use std::collections::BTreeMap;

/// Each test is a group count strictly below the supplied threshold.
#[derive(Debug)]
pub struct SummitGate {
    /// Original group index, living count (true) or nonswarm count, exclusive limit.
    pub counts: Vec<(usize, bool, i16)>,
    /// Source polling period and maximum wait, in ticks.
    pub interval: i16,
    /// Maximum wait in ticks, the second half of the pair above.
    pub timeout: u32,
}

/// Placement and checkpoint statements in a linear segment.
#[derive(Debug)]
pub enum SummitAction {
    /// Selected source squad, guarded by spawnme when true.
    Place(usize, bool),
    /// Sleep for random_range(low, high).
    Pause(i16, i16),
    /// Poll counts with the authored time limit.
    Wait(SummitGate),
    /// Request a checkpoint.
    Save,
}

/// The encounter linked from 120_05_ziggurat_top.
#[derive(Debug)]
pub struct Summit {
    /// Source table used to bind the encounter and its caller.
    pub program: Program,
    /// Unique squads, after selecting named starts and resolving their side's point pool.
    pub actors: Allies,
    /// Left, right, above Normal and at most Normal, respectively.
    pub runs: [Vec<SummitAction>; 4],
    /// The two final count guards, separated by enabling the kill volume.
    pub finish: [SummitGate; 2],
    /// Both pure-form volumes start disabled.
    pub disable: [usize; 2],
    /// Final pure-form kill volume.
    pub kill_volume: usize,
    /// H3-only equipment and grenade selections not representable in Xbox squad rows.
    pub losses: Vec<String>,
}

fn gate(e: &Expr) -> Result<SummitGate> {
    let bad = || invalid("unexpected summit count guard");
    if !e.builtin("sleep_until") || e.args.len() != 3 {
        return Err(bad());
    }
    let test = e.arg(0)?;
    let tests = if test.builtin("and") {
        test.args.as_slice()
    } else {
        std::slice::from_ref(test)
    };
    let mut counts = Vec::new();
    for t in tests {
        let c = t.arg(0)?;
        let arg = c.arg(0)?;
        let Kind::Literal(raw) = arg.kind else {
            return Err(bad());
        };
        let living = c.builtin("ai_living_count");
        if !t.builtin("<") || (!living && !c.builtin("ai_nonswarm_count")) || raw >> 16 != 0x4000 {
            return Err(bad());
        }
        let group = raw as u16 as usize;
        let name = match group {
            1 => "all",
            10 => "ziggurat_finale_left",
            9 => "ziggurat_finale_center",
            11 => "ziggurat_finale_right",
            0 => "ziggurat_pureforms",
            _ => return Err(bad()),
        };
        if !arg.named(name) || living != (group == 0) {
            return Err(bad());
        }
        counts.push((group, living, t.arg(1)?.short().ok_or_else(bad)?));
    }
    let Kind::Literal(timeout) = e.arg(2)?.kind else {
        return Err(bad());
    };
    if e.arg(2)?.ty != "long"
        || e.arg(1)?.short() != Some(30)
        || !matches!(
            (counts.as_slice(), timeout),
            ([(1, false, 5 | 10)], 300)
                | ([(10, false, 1), (9, false, 1), (11, false, 1)], 900)
                | (
                    [(10, false, 1), (9, false, 1), (11, false, 1), (0, true, 1)],
                    1800
                )
        )
    {
        return Err(bad());
    }
    Ok(SummitGate {
        counts,
        interval: 30,
        timeout,
    })
}

const SIDES: [&str; 3] = ["left", "center", "right"];

// Validate the helper branch that guards ai_place and teleports each
// combat form. The points reside in the scenario, independent of its AI zones.
fn points(m: &Mission, p: &Program, spawn: usize) -> Result<[Vec<[f32; 3]>; 3]> {
    let bad = || invalid("unexpected summit spawn helper");
    let [data] = fields(&m.scenario.root).block("scripting_data")? else {
        return Err(bad());
    };
    let sets = fields(data).block("point_sets")?;
    let mut pools = std::array::from_fn(|_| Vec::new());
    let mut branch = p.scripts[spawn].root.arg(0)?;
    for (i, side) in SIDES.iter().enumerate() {
        let test = branch.arg(0)?;
        let body = branch.arg(1)?.arg(0)?;
        let choose = body.arg(1)?;
        let random = choose.arg(0)?.arg(0)?.arg(1)?;
        let pt = random.arg(0)?;
        let Kind::Literal(raw) = pt.kind else {
            return Err(bad());
        };
        let set = sets.get((raw >> 16) as usize).ok_or_else(bad)?;
        let key = format!("ziggurat_finale_{side}");
        let place = body.arg(3)?;
        let guard = place.arg(0)?;
        let put = place.arg(1)?;
        if !branch.builtin("if")
            || !test.builtin("=")
            || test.arg(0)?.kind != Kind::Parameter(1)
            || !test.arg(1)?.named(side)
            || !choose.builtin("sleep_until")
            || choose.arg(1)?.short() != Some(1)
            || !random.builtin("ai_random_smart_point")
            || !pt.named(&key)
            || name(set, "name")? != key
            || number(set, "bsp_index")? != 2
            || fields(set).u32("flags")? != 0
            || !place.builtin("if")
            || !guard.builtin("<")
            || !guard.arg(0)?.builtin("ai_nonswarm_count")
            || guard.arg(0)?.arg(0)?.kind != Kind::Parameter(0)
            || guard.arg(1)?.short() != Some(1)
            || !put.arg(1)?.builtin("ai_place")
            || put.arg(1)?.arg(0)?.kind != Kind::Parameter(0)
            || !put.arg(2)?.builtin("ai_teleport")
            || put.arg(2)?.arg(0)?.kind != Kind::Parameter(0)
        {
            return Err(bad());
        }
        for point in fields(set).block("points")? {
            if number(point, "reference_frame_index")? != -1 || number(point, "bsp_index")? != 2 {
                return Err(bad());
            }
            let xyz = finite(point, "position")?;
            if pools[i].contains(&xyz) {
                return Err(bad());
            }
            pools[i].push(xyz);
        }
        if pools[i].len() != [21, 32, 27][i] {
            return Err(bad());
        }
        branch = branch.arg(2)?;
    }
    Ok(pools)
}

#[derive(PartialEq)]
struct Choice {
    side: Option<usize>,
    start: Option<usize>,
    token: String,
}

/// Resolve the final wave script, its source operands and both difficulty branches.
pub fn read_summit<R: Read + Seek>(map: &H3Map<R>, m: &Mission, o: &Opening) -> Result<Summit> {
    use SummitAction::*;
    let bad = || invalid("unexpected Halo summit sequence");
    if map.header().name != "120_halo" || o.zone_index != 0 || o.members != m.zone_members(0)? {
        return Err(bad());
    }
    let p = Program::read(&m.scenario.root)?;
    let ascent = ziggurat::ascent(map, m, &p)?;
    if ascent.control != [40, 50, 60] {
        return Err(bad());
    }
    let spawn = p.script("spawnme", "static")?;
    let pools = points(m, &p, spawn)?;
    let script = &p.scripts[p.script("ziggurat_top_encounter", "dormant")?];
    let [
        first,
        body @ ..,
        difficulty,
        clear,
        kill,
        wake,
        finale,
        _,
        _,
    ] = script.root.args.as_slice()
    else {
        return Err(bad());
    };
    let wave = first.global_set(ziggurat::WAVE)?;
    let change = body.iter().position(|e| e.builtin("set")).ok_or_else(bad)?;
    let next = &body[change];
    let pred = difficulty.arg(0)?;
    if next.arg(0)?.kind != Kind::Global(wave)
        || next.arg(1)?.short() != Some(2)
        || !difficulty.builtin("if")
        || !pred.builtin(">")
        || !pred.arg(0)?.builtin("game_difficulty_get_real")
        || !pred.arg(1)?.named("normal")
        || pred.arg(1)?.kind != Kind::Literal(0x1ffff)
        || !kill.builtin("kill_volume_enable")
        || !kill.arg(0)?.named("kill_final_pure_forms_trig")
        || !wake.builtin("wake")
        || !wake.arg(0)?.named("kill_all_end")
    {
        return Err(bad());
    }
    let Kind::Literal(raw) = kill.arg(0)?.kind else {
        return Err(bad());
    };
    let kill_volume = (raw >> 16) as usize;
    let disable_script = p.script("disable_kill_vols", "dormant")?;
    let startup = &p.scripts[p.script("mission_halo", "startup")?].root;
    let high = &p.scripts[p.script("120_05_ziggurat_top", "dormant")?].root;
    let [.., initial, last] = p.scripts[disable_script].root.args.as_slice() else {
        return Err(bad());
    };
    let Kind::Literal(first_raw) = initial.arg(0)?.kind else {
        return Err(bad());
    };
    if !startup.args.iter().any(|e| e.wakes(disable_script))
        || !initial.builtin("kill_volume_disable")
        || !last.builtin("kill_volume_disable")
        || !initial.arg(0)?.named("kill_pure_forms_trig")
        || last.arg(0)?.kind != Kind::Literal(raw)
        || !high.args.iter().any(|e| {
            e.builtin("kill_volume_enable")
                && e.args
                    .first()
                    .is_some_and(|arg| arg.kind == Kind::Literal(first_raw))
        })
    {
        return Err(bad());
    }
    let disable = [(first_raw >> 16) as usize, kill_volume];
    let finish = [gate(clear)?, gate(finale)?];
    if finish[0].timeout != 900 || finish[1].timeout != 1800 {
        return Err(bad());
    }
    let mut choices = BTreeMap::new();
    let mut calls = Vec::new();
    let mut runs = std::array::from_fn(|_| Vec::new());
    for (run, statements) in [
        &body[..change],
        &body[change + 1..],
        &difficulty.arg(1)?.args[..],
        &difficulty.arg(2)?.args[..],
    ]
    .into_iter()
    .enumerate()
    {
        for e in statements {
            let action = if e.builtin("ai_place") || e.kind == Kind::Call(spawn) {
                let a = e.arg(0)?;
                let Kind::Literal(raw) = a.kind else {
                    return Err(bad());
                };
                let (index, start) = match raw >> 28 {
                    8 => (((raw >> 16) & 0xfff) as usize, Some(raw as u16 as usize)),
                    2 => (raw as u16 as usize, None),
                    _ => return Err(bad()),
                };
                let side = if e.kind == Kind::Call(spawn) {
                    let i = *([0, 2, 1].get(run).ok_or_else(bad)?);
                    if !e.arg(1)?.named(SIDES[i]) {
                        return Err(bad());
                    }
                    Some(i)
                } else {
                    if e.arg(1)?.short() != Some(1) || start.is_some() {
                        return Err(bad());
                    }
                    None
                };
                let choice = Choice {
                    side,
                    start,
                    token: a.name.clone().ok_or_else(bad)?,
                };
                if let Some(old) = choices.insert(index, choice) {
                    if side.is_some() || old != choices[&index] {
                        return Err(bad());
                    }
                } else {
                    calls.push((
                        index,
                        if run == 2 {
                            Condition::HeroicOrHigher
                        } else {
                            Condition::Always
                        },
                        e.id,
                    ));
                }
                Place(index, side.is_some())
            } else if e.builtin("sleep") {
                let random = e.arg(0)?;
                if !random.builtin("random_range")
                    || random.arg(0)?.short() != Some(15)
                    || random.arg(1)?.short() != Some(45)
                {
                    return Err(bad());
                }
                Pause(15, 45)
            } else if e.builtin("sleep_until") {
                let g = gate(e)?;
                if g.timeout != 300 || g.counts[0].2 != if run == 2 { 10 } else { 5 } {
                    return Err(bad());
                }
                Wait(g)
            } else if e.builtin("game_save") {
                Save
            } else if e.builtin("wake")
                || e.builtin("sleep_forever")
                || e.builtin("add_recycling_volume")
                || (e.builtin("if")
                    && e.arg(1)?.builtin("wake")
                    && e.arg(1)?.arg(0)?.named("md_gravemind02"))
            {
                continue;
            } else {
                return Err(bad());
            };
            runs[run].push(action);
        }
        let mut counts = [0; 5];
        for a in &runs[run] {
            counts[match a {
                Place(_, true) => 0,
                Place(_, false) => 1,
                Pause(..) => 2,
                Wait(_) => 3,
                Save => 4,
            }] += 1;
        }
        if counts
            != [
                [13, 5, 12, 2, 1],
                [13, 5, 12, 2, 1],
                [9, 5, 8, 1, 0],
                [0, 5, 0, 0, 0],
            ][run]
        {
            return Err(bad());
        }
    }
    if choices.len() != 45 {
        return Err(bad());
    }
    let mut actors = read_zone_calls(map, m, &o.members, calls, false)?;
    let mut losses = Vec::new();
    let mut ordinals = [0; 3];
    for s in &mut actors.squads {
        let choice = &choices[&s.index];
        let [team] = s.fireteams.as_mut_slice() else {
            return Err(bad());
        };
        if (s.team, s.zone, s.trigger, s.objective, s.task) != (0, 1, -1, 8, -1)
            || team.count != 1
            || team.script != -1
            || team.starts.iter().any(|start| {
                start.script != -1
                    || start.bsp != 2
                    || start.place_on != 0
                    || start.loadout.equipment.is_some()
            })
        {
            return Err(invalid(format!("unexpected summit squad {}", s.name)));
        }
        if let Some(side) = choice.side {
            if !s
                .name
                .starts_with(&format!("ziggurat_finale_{}", SIDES[side]))
                || s.parent != [10, 9, 11][side]
                || team.place_on != 15
            {
                return Err(bad());
            }
            if let Some(i) = choice.start {
                let start = team.starts.get(i).ok_or_else(bad)?;
                if choice.token != format!("{}/{}", s.name, start.name) {
                    return Err(bad());
                }
                team.starts = vec![start.clone()];
            } else if choice.token != s.name || !s.name.ends_with("_boss") || team.starts.len() != 2
            {
                return Err(bad());
            }
            if let Some(eq) = team.loadout.equipment.take() {
                if !s.name.ends_with("_boss") {
                    return Err(bad());
                }
                losses.push(format!("{} equipment {}", s.name, eq.path));
            }
            if team.loadout.grenades == 3 {
                losses.push(format!("{} brute claymore grenades", s.name));
                team.loadout.grenades = 0;
            }
            // The original spawnme rerolls the previous point. Alternate
            // disjoint source pools, rotating the first candidate too.
            let ordinal = ordinals[side];
            ordinals[side] += 1;
            let templates = std::mem::take(&mut team.starts);
            for (i, position) in pools[side].iter().skip(ordinal % 2).step_by(2).enumerate() {
                let mut start = templates[i % templates.len()].clone();
                start.index = i;
                start.position = *position;
                team.starts.push(start);
            }
            let n = team.starts.len();
            team.starts.rotate_left((ordinal / 2) % n);
        } else if choice.token != s.name
            || !s.name.starts_with("120_04_pure_finale_")
            || team.place_on != 0
            || team.starts.len() != 1
        {
            return Err(bad());
        }
    }
    Ok(Summit {
        program: p,
        actors,
        runs,
        finish,
        kill_volume,
        disable,
        losses,
    })
}
