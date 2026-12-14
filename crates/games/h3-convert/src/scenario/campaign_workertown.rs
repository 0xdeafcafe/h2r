//! The direct Workertown opening. The chapter transition and encounter run
//! in parallel. The optional actor branch requires exported characters.
//! Dialogue, placement command scripts and the next zone remain separate.
use super::{
    Block, Converted, H3Map, Mission, Opening, Result, TagKey, checkpoint, fade, invalid, name32,
    squads, trigger_names,
};
use crate::campaign_scripts::{Node, Op, lower_body};
use h3_map::campaign::scripts::{Expr, Kind, Objective, Program, Wait};
use h3_map::campaign::squads::{Workertown, WorkertownWaves};
use h3_map::tag::Struct;
use std::collections::BTreeSet;
use std::io::{Read, Seek};

#[path = "campaign_workertown_warehouse.rs"]
mod warehouse;
#[path = "campaign_workertown_waves.rs"]
mod waves;
pub use warehouse::{schedule_warehouse, schedule_warehouse_actors};
#[cfg(test)]
#[path = "campaign_workertown_warehouse_tests.rs"]
mod warehouse_tests;

const CONTROL: &str = "g_wt_obj_control";
const CHAPTER: &str = "chapter_home";
const ENCOUNTER: &str = "enc_workertown";
const MISSION: &str = "mission_floodvoi";
const PLACEMENT: &str = "sc_wt_ai_placement";
const DISTANCE: &str = "sc_wt_distance";
const PLACEMENT_SLOT: usize = 3;
const DISTANCE_SLOT: usize = 4;

fn body<'a>(p: &'a Program, name: &str, schedule: &str, names: &[&str]) -> Result<Node<'a>> {
    let mut defs = p.scripts.iter().filter(|s| s.name == name);
    let (Some(def), None) = (defs.next(), defs.next()) else {
        return Err(invalid(format!("expected one script {name}")));
    };
    let root = lower_body(&def.root, names);
    if def.schedule != Some(schedule) || root.op != Op::Begin {
        return Err(invalid(format!("expected {schedule} script {name}")));
    }
    Ok(root)
}

fn alliances(startup: &Node<'_>) -> Result<Vec<[u16; 2]>> {
    let mut out = Vec::new();
    for row in &startup.source.args {
        if row.kind != Kind::Builtin || row.name.as_deref() != Some("ai_allegiance") {
            continue;
        }
        let [a, b] = row.args.as_slice() else {
            return Err(invalid("invalid allegiance arguments"));
        };
        let team = |expr: &Expr| match expr.kind {
            Kind::Literal(raw) if expr.ty == "team" => Ok((raw >> 16) as u16),
            _ => Err(invalid("missing campaign team literal")),
        };
        out.push([team(a)?, team(b)?]);
    }
    if out.is_empty() {
        return Err(invalid("missing Floodgate allegiances"));
    }
    Ok(out)
}

fn wakes(node: &Node<'_>, name: &str) -> bool {
    node.op == Op::Wake
        && node
            .args
            .first()
            .is_some_and(|s| s.source.name.as_deref() == Some(name))
}

fn check_dispatch(startup: &Node<'_>, insertion: &Node<'_>) -> Result<()> {
    // The direct insertion sets the index to one. Only the <= 1 branch
    // wakes this encounter, before the wait for the warehouse.
    if let [.., set, chapter] = insertion.args.as_slice()
        && set.op == Op::Set && wakes(chapter, CHAPTER)
        && let [index, one] = set.args.as_slice()
        && index.source.name.as_deref() == Some("g_insertion_index") && one.op == Op::Short(1)
        && startup.args.iter().any(|branch| {
            branch.op == Op::If
                && matches!(branch.args.as_slice(), [test, wake, ..] if test.op == Op::AtMost
                    && matches!(test.args.as_slice(), [i, v] if i.op == index.op && v.op == Op::Short(1))
                    && wakes(wake, ENCOUNTER))
        })
    {
        return Ok(());
    }
    Err(invalid(
        "invalid Workertown insertion or encounter dispatch",
    ))
}

fn route(
    nodes: &mut fade::Syntax,
    mut previous: usize,
    encounter: &Node<'_>,
    names: &[&str],
    control: usize,
    actors: bool,
) -> Result<()> {
    // Only direct statements in the authored begin are unconditional.
    let mut rest = encounter.args.as_slice();
    let mut placement = false;
    while let Some((first, tail)) = rest.split_first() {
        if first.op == Op::SleepUntil {
            break;
        }
        if matches!(first.op, Op::Set | Op::Save | Op::SaveImmediate) {
            return Err(invalid("unexpected action before Workertown's first gate"));
        }
        if wakes(first, PLACEMENT) {
            if placement {
                return Err(invalid("duplicate Workertown actor wake"));
            }
            placement = true;
            if actors {
                previous = fade::wake(nodes, previous, PLACEMENT, PLACEMENT_SLOT as u32);
            }
        }
        rest = tail;
    }
    if actors && !placement {
        return Err(invalid("missing Workertown actor wake"));
    }
    for ordinal in 1..=14 {
        let name = format!("tv_wt_{ordinal:02}");
        let bad = || invalid(format!("invalid Workertown checkpoint at {name}"));
        let [wait, debug, action, tail @ ..] = rest else {
            return Err(bad());
        };
        let [test, period] = wait.args.as_slice() else {
            return Err(bad());
        };
        let [volume] = test.args.as_slice() else {
            return Err(bad());
        };
        let (Op::Volume(index), Op::Short(interval)) = (volume.op, period.op) else {
            return Err(bad());
        };
        if wait.op != Op::SleepUntil
            || test.op != Op::VolumeTestObjects
            || interval <= 0
            || names.get(index as usize) != Some(&name.as_str())
            || debug.op != Op::If
            || !matches!(debug.args.as_slice(), [flag, print]
                if flag.source.name.as_deref() == Some("debug") && print.op == Op::Print)
        {
            return Err(bad());
        }
        let gate = Wait {
            expression: wait.source.id,
            volume: index as usize,
            interval,
        };
        rest = tail;
        if ordinal == 2 {
            // Gate two wakes a distance scene. It does not set control to
            // two or save. Retain the wait without fabricating either.
            if !wakes(action, DISTANCE) {
                return Err(bad());
            }
            previous = checkpoint::volume_wait(nodes, previous, names, &name, &gate)?;
            if actors {
                previous = fade::wake(nodes, previous, DISTANCE, DISTANCE_SLOT as u32);
            }
            continue;
        }
        if action.op != Op::Set
            || !matches!(action.args.as_slice(), [lhs, rhs]
            if lhs.op == Op::Global(control) && rhs.op == Op::Short(ordinal))
        {
            return Err(bad());
        }
        let save = rest.first().is_some_and(|next| next.op == Op::Save);
        if save {
            rest = &rest[1..];
        }
        let step = Objective {
            name,
            gate,
            alternative: None,
            value: ordinal,
            save,
        };
        previous = checkpoint::objectives(nodes, previous, &[step], CONTROL, 1, names, None)?;
    }
    if !rest.is_empty() {
        return Err(invalid("unexpected continuation after Workertown gate 14"));
    }
    Ok(())
}

/// Link the opening squads and their independent placement threads to the
/// existing direct start. Failure preserves its visual and checkpoint scripts.
/// The caller reports unresolved command scripts and task assignments.
pub fn schedule_workertown<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    written: &BTreeSet<TagKey>,
) -> Result<()> {
    schedule_workertown_waves(
        converted,
        map,
        mission,
        opening,
        written,
        WorkertownWaves::Base,
    )
}

/// Select an extended actor branch. All references, placements and source
/// predicates are verified before the destination scenario is changed.
pub fn schedule_workertown_waves<R: Read + Seek>(
    converted: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    written: &BTreeSet<TagKey>,
    selection: WorkertownWaves,
) -> Result<()> {
    let source = h3_map::campaign::squads::read_workertown_waves(map, mission, opening, selection)?;
    let mut candidate = converted.clone();
    let bindings = squads::write_workertown(&mut candidate, &source, written)?;
    let _ = link(
        &mut candidate.root,
        &source.program,
        opening.script_pitch,
        Some((&bindings, &source)),
    )?;
    *converted = candidate;
    Ok(())
}

pub(super) fn write(root: &mut Block, scenario: &Struct, pitch: i16) -> Result<()> {
    link(root, &Program::read(scenario)?, pitch, None).map(|_| ())
}

// The mission thread through its Workertown wake. Every supported actor
// selection shares these same startup cells, including the terminal wake.
struct Startup {
    nodes: fade::Syntax,
    scripts: Block,
    globals: Block,
    control: usize,
    startup: usize,
    tail: usize,
}

fn startup(p: &Program, pitch: i16, names: &[&str]) -> Result<Startup> {
    let mission = body(p, MISSION, "startup", names)?;
    let insertion = body(p, "ins_workertown", "static", names)?;
    let chapter = body(p, CHAPTER, "dormant", names)?;
    let title = body(p, "cinematic_fade_to_title", "static", names)?;
    check_dispatch(&mission, &insertion)?;
    let [.., delay, black, _, _] = insertion.args.as_slice() else {
        return Err(invalid("missing Workertown transition"));
    };
    if !matches!(black.op, Op::Call(_))
        || black.source.name.as_deref() != Some("cinematic_snap_to_black")
        || !matches!(chapter.args.first(), Some(call) if matches!(call.op, Op::Call(_))
            && call.source.name.as_deref() == Some("cinematic_fade_to_title"))
    {
        return Err(invalid("invalid Workertown title transition"));
    }
    let timing = fade::title_transition(delay, &title)?;
    let (mut nodes, scripts, mut globals) = fade::visual(pitch, &timing, CHAPTER)?;
    let control = p
        .globals
        .iter()
        .position(|g| g.name == CONTROL)
        .ok_or_else(|| invalid("missing Workertown objective control"))?;
    if lower_body(&p.globals[control].root, names).op != Op::Short(0) {
        return Err(invalid("invalid Workertown initial control"));
    }
    let init = nodes.push(7, 7, 9, u32::MAX, 0);
    globals.bytes.resize(2 * 0x28, 0);
    name32(&mut globals, 0x28, CONTROL)?;
    globals
        .put_u16(0x28 + 0x20, 7)
        .put_u32(0x28 + 0x24, fade::datum(init));
    let (startup, gate) = fade::player_gate(&mut nodes, &alliances(&mission)?)?;
    let chapter_wake = fade::wake(&mut nodes, gate, CHAPTER, 0);
    let tail = fade::wake(&mut nodes, chapter_wake, ENCOUNTER, 1);
    Ok(Startup {
        nodes,
        scripts,
        globals,
        control,
        startup,
        tail,
    })
}

fn link(
    root: &mut Block,
    p: &Program,
    pitch: i16,
    actors: Option<(&squads::Bindings<'_>, &Workertown)>,
) -> Result<Option<usize>> {
    let names = trigger_names(root)?;
    let Startup {
        mut nodes,
        mut scripts,
        mut globals,
        control,
        startup,
        ..
    } = startup(p, pitch, &names)?;
    let encounter = body(p, ENCOUNTER, "dormant", &names)?;
    let (start, head) = nodes.typed_call(0, "begin", 4);
    route(
        &mut nodes,
        head,
        &encounter,
        &names,
        control,
        actors.is_some(),
    )?;
    let mut definitions = vec![(1, ENCOUNTER, 1, start), (2, MISSION, 0, startup)];
    let mut placement_tail = None;
    if let Some((bindings, source)) = actors {
        let [arbiter, marines, flood, ..] = bindings.placements.as_slice() else {
            return Err(invalid("incomplete Workertown placement sequence"));
        };
        let (placement, head) = nodes.typed_call(0, "begin", 4);
        let tail = squads::append_selected(&mut nodes, head, std::slice::from_ref(arbiter))?;
        placement_tail = Some(waves::append(
            &mut nodes, &mut globals, tail, bindings, &source.waves,
        )?);
        definitions.push((PLACEMENT_SLOT, PLACEMENT, 1, placement));

        // Keep the delay in its own dormant thread. The objective thread
        // continues polling tv_wt_03 while this scene is asleep.
        let (distance, head) = nodes.typed_call(0, "begin", 4);
        let first = squads::append_selected(&mut nodes, head, std::slice::from_ref(marines))?;
        let (sleep, arg) = nodes.typed_call(19, "sleep", 4);
        let ticks = nodes.push(7, 7, 9, u32::MAX, source.delay as u32);
        nodes.link(first, sleep);
        nodes.link(arg, ticks);
        let placed = squads::append_selected(&mut nodes, sleep, std::slice::from_ref(flood))?;
        waves::reinforce(&mut nodes, placed, marines, flood, &source.distance);
        definitions.push((DISTANCE_SLOT, DISTANCE, 1, distance));
    }
    scripts.bytes.resize((1 + definitions.len()) * 0x28, 0);
    scripts.put_u16(0x20, 1);
    for (slot, name, kind, entry) in definitions {
        let at = slot * 0x28;
        name32(&mut scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, kind)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, fade::datum(entry));
    }
    fade::install(root, nodes, scripts, globals);
    Ok(placement_tail)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use h3_map::campaign;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    pub(super) fn child(b: &Block, at: u32) -> (u32, &Block) {
        b.fixups
            .iter()
            .find_map(|fix| match &fix.kind {
                FixupKind::Block { count, child } if fix.offset == at => Some((*count, child)),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing campaign block {at:#x}"))
    }

    #[test]
    #[ignore = "converts Floodgate from the Halo 3 disc and runs its opening on the Xbox Halo 2 script VM"]
    fn disc_floodgate_campaign_scenario() {
        let Some(path) = crate::tests::iso_path() else {
            return;
        };
        let image = || std::fs::File::open(&path).map(std::io::BufReader::new);
        let entry = campaign::inventory(image().unwrap())
            .unwrap()
            .into_iter()
            .find(|e| e.info.map_id == 3050)
            .unwrap();
        let mut set = h3_map::disc::open_set(image, &entry.info.scenario).unwrap();
        let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
        let opening = campaign::mission_opening(&set.main, &mission).unwrap();
        let prefix = Game::Halo3.prefix();
        let [member] = opening.members.as_slice() else {
            panic!("expected one structure")
        };
        let bsp = crate::structure::convert(&mut set, member.bsp_index, prefix).unwrap();
        let bsps = [BspRef::from(&bsp)];
        let path = set.main.tag_name(mission.scenario.id).unwrap();
        let mut level = Level {
            key: crate::structure::key(prefix, FourCC(*b"scnr"), path),
            bsps: &bsps,
            fog: None,
            items: &|o| Ok(o.key(Game::Halo3.prefix())),
            objects: &|o| Ok(o.key(Game::Halo3.prefix())),
            skies: &|o| {
                Ok(crate::structure::key(
                    Game::Halo3.prefix(),
                    FourCC(*b"sky "),
                    &o.path,
                ))
            },
            sound_scenery: &|_| Err("sound conversion outside this test".into()),
        };
        let mut converted = convert(&set.main, &mission, &opening, &level).unwrap();
        level.bsps = &[];
        assert!(convert(&set.main, &mission, &opening, &level).is_err());
        assert!(converted.to_store().unwrap().templates.is_empty());
        let root = &converted.root;
        for (offset, count) in [
            (BSPS, 1),
            (CLUSTER_DATA, 1),
            (BSP_POINTS, 1),
            (0x100, 4),
            (PROFILES, 8),
            (FLAGS, 49),
            (flocks::TRIGGER_VOLUMES, 121),
            (KILL_TRIGGERS, 1),
        ] {
            assert_eq!(child(root, offset).0, count, "field {offset:#x}");
        }
        let starts = child(root, 0x100).1;
        let points = child(child(root, SCRIPTING_DATA).1, 0).1;
        assert!(points.bytes.starts_with(b"set_workertown\0"));
        let names = child(points, 0x20).1;
        for (i, point) in opening.starts.iter().enumerate() {
            let at = i * 0x34;
            assert_eq!(&starts.bytes[at + 0x12..at + 0x14], &[0, 0]);
            assert_eq!(&starts.bytes[at..at + 4], &point.position[0].to_le_bytes());
            assert!(
                names.bytes[i * 0x3c..].starts_with(format!("player{i}_wt_start\0").as_bytes())
            );
        }
        // Check the actor-free startup and the updated script roots.
        let bytes = crate::tests::disc_halo2_executable();
        check_schedule(root, &bytes, 0, false, 1);
        super::warehouse_tests::check(
            &converted, &level, &set.main, &mission, &opening, &bytes, false,
        );
        let selected = campaign::squads::read_workertown(&set.main, &mission, &opening).unwrap();
        assert_eq!(selected.delay, 240);
        assert_eq!(
            selected
                .actors
                .squads
                .iter()
                .map(|s| s.index)
                .collect::<Vec<_>>(),
            [0, 53, 54]
        );
        let written = squads::required(&selected.actors).unwrap();
        let mut missing = written.clone();
        missing.retain(|key| key.group != FourCC(*b"char"));
        let before = converted.root.clone();
        assert!(
            schedule_workertown(&mut converted, &set.main, &mission, &opening, &missing).is_err()
        );
        assert_eq!(converted.root, before);
        let empty = converted.clone();
        schedule_workertown(&mut converted, &set.main, &mission, &opening, &written).unwrap();
        assert!(converted.to_store().unwrap().templates.is_empty());
        let root = &converted.root;
        assert_eq!(child(root, 0x158).0, 5);
        assert_eq!(child(root, 0x178).0, 4);
        let (n, rows) = child(root, 0x160);
        assert_eq!(n, 3);
        for (i, squad) in selected.actors.squads.iter().enumerate() {
            let at = i * 0x74;
            assert!(rows.bytes[at..].starts_with(squad.name.as_bytes()));
            assert_eq!(&rows.bytes[at + 0x24..at + 0x26], &squad.team.to_le_bytes());
            let (count, starts) = child(rows, (at + 0x48) as u32);
            assert_eq!(count, [1, 2, 6][i]);
            for (start, row) in squad.fireteams[0]
                .starts
                .iter()
                .zip(starts.bytes.chunks_exact(0x64))
            {
                for (i, v) in start.position.iter().enumerate() {
                    assert_eq!(&row[4 + i * 4..8 + i * 4], &v.to_le_bytes());
                }
                // Neither source command index can name an H2 script.
                assert_eq!(&row[0x60..0x62], &u16::MAX.to_le_bytes());
            }
        }
        check_schedule(root, &bytes, 3, false, 1);
        check_schedule(root, &bytes, 3, true, 1);

        let complete = campaign::squads::read_workertown_waves(
            &set.main,
            &mission,
            &opening,
            WorkertownWaves::Infection,
        )
        .unwrap();
        let mut written = squads::required(&complete.actors).unwrap();
        assert_eq!(
            complete
                .actors
                .squads
                .iter()
                .map(|s| s.index)
                .collect::<Vec<_>>(),
            [0, 53, 54, 52, 3, 4, 1, 2, 5, 7, 13, 6, 14, 12, 55]
        );
        for (selection, count) in [
            (WorkertownWaves::Infection, 15),
            (WorkertownWaves::Marines, 8),
            (WorkertownWaves::Alley, 6),
        ] {
            let mut c = empty.clone();
            if selection == WorkertownWaves::Marines {
                written.retain(|k| !k.path.ends_with("flood_infection"));
                assert!(
                    schedule_workertown_waves(
                        &mut c,
                        &set.main,
                        &mission,
                        &opening,
                        &written,
                        WorkertownWaves::Infection
                    )
                    .is_err()
                );
                assert_eq!(c.root, before);
            }
            if selection == WorkertownWaves::Alley {
                written.retain(|k| {
                    !k.path.ends_with("marine_female") && !k.path.ends_with("marine_sgt")
                });
            }
            schedule_workertown_waves(&mut c, &set.main, &mission, &opening, &written, selection)
                .unwrap();
            let (n, rows) = child(&c.root, 0x160);
            assert_eq!(n, count);
            for (i, s) in complete.actors.squads.iter().enumerate().take(n as usize) {
                let base = i * 0x74;
                let desired = s
                    .fireteams
                    .iter()
                    .map(|t| t.count)
                    .sum::<i16>()
                    .to_le_bytes();
                assert_eq!(&rows.bytes[base + 0x2c..base + 0x2e], &desired);
                assert_eq!(&rows.bytes[base + 0x2e..base + 0x30], &desired);
                let (num, starts) = child(rows, (base + 0x48) as u32);
                let candidates = s
                    .fireteams
                    .iter()
                    .flat_map(|ft| &ft.starts)
                    .collect::<Vec<_>>();
                assert_eq!(num as usize, candidates.len());
                for (start, row) in candidates.iter().zip(starts.bytes.chunks_exact(0x64)) {
                    assert_eq!(&row[0x2e..0x30], &start.swarm_count.to_le_bytes());
                    assert_eq!(&row[0x38..0x3c], &start.movement_distance.to_le_bytes());
                }
            }
            check_schedule(&c.root, &bytes, count, false, 1);
            if selection == WorkertownWaves::Infection {
                assert!(c.to_store().unwrap().templates.is_empty());
                check_schedule(&c.root, &bytes, count, true, 2);
                super::warehouse_tests::check(
                    &c, &level, &set.main, &mission, &opening, &bytes, true,
                );
            }
        }
    }

    fn check_schedule(root: &Block, bytes: &[u8], squads: u32, coop: bool, difficulty: i16) {
        let program = fade::tests::decode(root);
        let exe = xbe::Xbe::parse(bytes).unwrap();
        let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
        catalog.observe(&program).unwrap();
        assert_eq!(program.validate(&catalog).unwrap().unrooted_live_nodes, 0);
        assert!(program.unrunnable(&catalog).unwrap().is_empty());
        let image = VmImage::from_xbe(&exe, &catalog).unwrap();
        let mut vm = Vm::new(&program, &catalog, &image);
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 512;
        vm.bindings
            .bind(569, Box::new(move |_, _| Ok(Cell::from_bool(coop))));
        vm.bindings
            .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
        vm.bindings.bind(
            33,
            Box::new(|engine, call| {
                let volume = call.arguments[0].short();
                assert!((30..=43).contains(&volume));
                Ok(Cell::from_bool(engine.game_time() >= i32::from(volume)))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        for tick in 0..=30 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        }
        assert_eq!(vm.global(1).unwrap().short(), 1);
        assert_eq!(host.counts.get(&588), Some(&1));
        let saved = vm.export_state().encode();
        let mut resumed = Vm::new(&program, &catalog, &image);
        resumed
            .import_state(VmState::decode(&saved).unwrap())
            .unwrap();
        resumed.bindings.bind(
            33,
            Box::new(|engine, call| {
                let volume = call.arguments[0].short();
                assert!((31..=43).contains(&volume));
                Ok(Cell::from_bool(engine.game_time() >= i32::from(volume)))
            }),
        );
        resumed
            .bindings
            .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        let history = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        if squads == 3 {
            let observed = history.clone();
            resumed.bindings.bind(326, Box::new(move |engine, call| {
                let tick = engine.game_time();
                let squad = call.arguments[0].short();
                observed.lock().unwrap().push((tick, squad));
                Ok(Cell::from_short(match squad {
                    2 if tick < 315 => 3,
                    2 => 2,
                    // In co-op, no Marine survives at the only sample.
                    1 => i16::from(!coop || tick > 315),
                    _ => panic!("unexpected distance squad {squad}"),
                }))
            }));
        }
        for tick in 31..=550 {
            host.time = tick;
            assert_eq!(resumed.update(&mut host), Pass::Done);
            if squads == 3 && tick == 300 {
                let pending = resumed.export_state().encode();
                resumed.import_state(VmState::decode(&pending).unwrap()).unwrap();
            }
            let control = if tick == 31 {
                1
            } else {
                (tick - 29).min(14) as i16
            };
            assert_eq!(resumed.global(1).unwrap().short(), control);
        }
        assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
        if squads == 3 {
            let repeats = host.log.iter().filter(|c| c.index == 291).collect::<Vec<_>>();
            assert_eq!(repeats.len(), usize::from(!coop));
            if let [repeat] = repeats.as_slice() {
                assert_eq!(repeat.arguments, [2, 4]);
                assert_eq!(repeat.tick, 315);
            }
            let first = host.log.iter().find(|c| c.index == 290 && c.arguments == [2]).unwrap();
            // A call condition runs one polling period after sleep_until starts.
            let mut expected = (first.tick + 11..=315).map(|tick| (tick, 2)).collect::<Vec<_>>();
            expected.push((315, 1));
            assert_eq!(*history.lock().unwrap(), expected);
        }
        let mut placements = BTreeMap::new();
        for call in host
            .log
            .iter()
            .filter(|call| matches!(call.index, 290 | 291))
        {
            if squads == 3 && call.index == 291 {
                continue; // The sole permitted repeat was verified above.
            }
            let slot = call.arguments[0];
            assert!(
                placements.insert(slot, call.tick).is_none(),
                "repeated squad {slot}"
            );
            if difficulty < 2 && matches!(slot, 10 | 12) {
                assert_eq!(call.index, 291);
                assert_eq!(call.arguments[1] as i16, 3);
            } else {
                assert_eq!(call.index, 290);
            }
        }
        assert!(
            placements.keys().copied().eq(u32::from(coop)..squads),
            "{placements:?}"
        );
        if squads > 0 {
            if !coop {
                assert!(placements[&0] < 30);
            }
            assert!((31..=32).contains(&placements[&1]));
            assert_eq!(placements[&2] - placements[&1], 240);
        }
        for (slot, goal) in [(3, 6), (4, 7), (5, 8), (6, 9), (7, 9)] {
            if slot < squads {
                assert!((29 + goal..=31 + goal).contains(&placements[&slot]));
            }
        }
        if squads == 15 {
            // No dialogue cue has fired. The original three-argument
            // sleep_until wakes at its timeout, after objective 12.
            let start = placements[&8];
            assert!((341..=343).contains(&start));
            for (slot, offset) in [(9, 0), (10, 0), (11, 60), (12, 60), (13, 180), (14, 180)] {
                assert_eq!(placements[&slot] - start, offset);
            }
        }
        for (builtin, count) in [(309, 6), (555, 1), (449, 1), (552, 1), (588, 5)] {
            assert_eq!(host.counts.get(&builtin), Some(&count), "builtin {builtin}");
        }
    }
}
