//! Halo through the Ziggurat and control room entry. Zone zero's collision slots are not
//! encounter numbers. Dispatch each encounter on its own volume.
use super::opening_threads::{
    append_scripts, first_objective, save, title_checkpoint, zero_shorts,
};
use super::{Block, Geometry, H3Map, Mission, Result, Switch, checkpoint, fade, trigger_names};
mod ascent;
mod combat;
mod control;
use crate::campaign_scripts::lower_body;
pub use combat::schedule_summit;
use h3_map::campaign::scripts::{Program, halo::*};
use std::io::{Read, Seek};

const FINISHED: &str = "cin_halo_intro_finished";
const CONTROL: u32 = 2;
const FINISHED_SLOT: u32 = 3;

// H2 has no H3 script_finished by name. The intro sets a scenario-local
// completion flag after the fade's final sleep. Save and restore preserve
// both this flag and the crash site's independent five-tick poll.
fn finished(nodes: &mut fade::Syntax, previous: usize, interval: i16) -> usize {
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(13, "=", 5);
    let name = nodes.token(FINISHED);
    let state = nodes.push(7, 7, 13, name, FINISHED_SLOT);
    let one = nodes.push(7, 7, 9, u32::MAX, 1);
    let poll = nodes.push(7, 7, 9, u32::MAX, interval as u32);
    nodes.link(previous, gate);
    nodes.link(head, test);
    nodes.link(args, state);
    nodes.link(state, one);
    nodes.link(test, poll);
    gate
}

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    steps: &[(&Switch, &Geometry)],
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = crash_site(map, mission, &program)?;
    let climb = ziggurat::ascent(map, mission, &program)?;
    let doors = ascent::bind(root, &climb, steps)?;
    link(root, pitch, &program, &plan, &climb, &doors, None)
}

fn link(
    root: &mut Block,
    pitch: i16,
    program: &Program,
    plan: &CrashSite,
    climb: &ziggurat::Ascent,
    doors: &[ascent::Door],
    combat: Option<combat::Encounter<'_>>,
) -> Result<()> {
    let [mission, intro, title, offer, crash, drop_down, valley] = THREADS;
    let [index, control] = GLOBALS;
    let names = trigger_names(root)?;
    let timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    let (mut n, mut scripts, mut globals, release) =
        fade::visual_with_wake(pitch, &timing, intro, Some((title, 1)))?;
    scripts.put_u16(0x20, 1);
    zero_shorts(&mut n, &mut globals, &[index, control, FINISHED])?;
    checkpoint::objective(&mut n, release, FINISHED, FINISHED_SLOT, 1, false);
    let (show, head) = n.typed_call(0, "begin", 4);
    let prompt = fade::wake(&mut n, head, offer, 2);
    title_checkpoint(&mut n, prompt, &plan.title_waits);
    let objective = first_objective(&mut n, plan.objective_delay);

    let (startup, players) = fade::player_gate(&mut n, &plan.alliances)?;
    let players = match &combat {
        Some(link) => link.disable(&mut n, players, &names)?,
        None => players,
    };
    let start = fade::wake(&mut n, players, intro, 0);
    let inserted = checkpoint::objective(&mut n, start, index, 1, 1, false);
    let mut tail = fade::wake(&mut n, inserted, crash, 3);
    for (i, target) in [drop_down, valley].into_iter().enumerate() {
        let entry = checkpoint::volume_wait(&mut n, tail, &names, VOLUMES[i], &plan.dispatch[i])?;
        tail = fade::wake(&mut n, entry, target, 4 + i as u32);
    }
    let continuation = tail;
    let mut definitions = vec![(title, 1, show), (offer, 1, objective)];
    for (i, thread) in [crash, drop_down, valley].into_iter().enumerate() {
        let (begin, mut tail) = n.typed_call(0, "begin", 4);
        if i == 0 {
            tail = finished(&mut n, tail, plan.finished_interval)
        }
        tail = checkpoint::objective(&mut n, tail, control, CONTROL, plan.initial[i], i == 0);
        if let Some(path) = plan.paths.get(i) {
            tail = checkpoint::objectives(&mut n, tail, path, control, CONTROL, &names, None)?;
        }
        if i > 0 {
            let gate =
                checkpoint::volume_wait(&mut n, tail, &names, VOLUMES[i + 1], &plan.last[i - 1])?;
            if i == 2 {
                save(&mut n, gate);
            }
        }
        definitions.push((thread, 1, begin));
    }
    definitions.push((mission, 0, startup));
    append_scripts(&mut scripts, definitions)?;
    ascent::append(
        &mut n,
        &mut scripts,
        &mut globals,
        continuation,
        &names,
        climb,
        doors,
        combat,
    )?;
    fade::install(root, n, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(
    converted: &super::Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &super::Opening,
) {
    let root = &converted.root;
    let pitch = opening.script_pitch;
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = crash_site(map, mission, &program).unwrap();
    assert_eq!(plan.alliances.len(), 12);
    assert_eq!(plan.finished_interval, 5);
    assert_eq!(plan.initial, [10, 20, 30]);
    assert_eq!(plan.objective_delay, 270);
    assert_eq!(plan.title_waits, [vec![30, 1, 1, 10], vec![110, 15]]);
    assert!(
        plan.dispatch
            .iter()
            .map(|w| (w.volume, w.interval))
            .eq([(37, 1), (0, 1)])
    );
    assert!(
        plan.last
            .iter()
            .map(|w| (w.volume, w.interval))
            .eq([(41, 5), (47, 1)])
    );
    assert!(
        plan.paths
            .iter()
            .flatten()
            .map(|s| (s.value, s.gate.interval))
            .eq([
                (11, 5),
                (14, 5),
                (16, 5),
                (18, 5),
                (21, 5),
                (23, 5),
                (25, 5)
            ])
    );
    ascent::check(converted, map, mission, opening, &program, &plan);
    // Changing a combat count must invalidate the release path.
    let finale = program
        .scripts
        .iter_mut()
        .find(|s| s.name == "ziggurat_top_encounter")
        .unwrap();
    let [.., wait, _, _] = finale.root.args.as_mut_slice() else {
        panic!("missing finale guard")
    };
    wait.args[0].args.pop().unwrap();
    assert!(ziggurat::ascent(map, mission, &program).is_err());
    // The checkpoint must depend on completion of the correct intro.
    let crash = program
        .scripts
        .iter_mut()
        .find(|s| s.name == THREADS[4])
        .unwrap();
    crash.root.args[1].args[0].args[0].name = Some("120_title1".to_owned());
    assert!(crash_site(map, mission, &program).is_err());

    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), 10);
    assert_eq!(scenario.script(THREADS[0]).unwrap().kind(), 0);
    assert!(
        !scenario.builtin_names().unwrap().values().any(|s| matches!(
            s.as_str(),
            "structure_bsp_index" | "object_teleport" | "ai_place" | "script_finished"
        ))
    );
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 3000;
    let bind = |vm: &mut Vm<'_>| {
        vm.bindings.bind(
            38,
            Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 4 } else { 0 }))),
        );
        vm.bindings.bind(
            33,
            Box::new(|e, call| {
                let tick = e.game_time();
                let enter = match call.arguments[0].short() {
                    39 => 70,
                    208 => 90,
                    209 => 110,
                    210 => 130,
                    37 => 150,
                    40 => 170,
                    211 => 190,
                    212 => 210,
                    // Valley dispatch precedes the final Drop Down dialogue.
                    0 => 230,
                    41 => 260,
                    47 => 310,
                    13 | 100 => i32::MAX,
                    v => panic!("unexpected Halo volume {v}"),
                };
                Ok(Cell::from_bool(tick >= enter))
            }),
        );
    };
    let mut vm = Vm::new(&scenario, &catalog, &image);
    bind(&mut vm);
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    let mut changes = Vec::new();
    let mut last = 0;
    for tick in 0..=340 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        let control = vm.global(CONTROL as usize).unwrap().short();
        if control != last {
            changes.push(control);
            last = control;
        }
        match tick {
            9 => assert_eq!(vm.global(1).unwrap().short(), 0),
            35 => {
                assert_eq!(vm.global(1).unwrap().short(), 1);
                assert_eq!(vm.global(FINISHED_SLOT as usize).unwrap().short(), 0);
                assert!(!host.counts.contains_key(&588));
            }
            60 => {
                assert_eq!(control, 10);
                assert_eq!(host.counts.get(&588), Some(&1));
            }
            240 => {
                assert_eq!(control, 30);
                assert_eq!(host.counts.get(&588), Some(&2));
            }
            270 => assert!(!host.counts.contains_key(&751)),
            299 => {
                // A title started after the fade would still be waiting.
                assert_eq!(host.counts.get(&751), Some(&1));
                assert_eq!(host.counts.get(&588), Some(&2));
            }
            _ => {}
        }
        if matches!(tick, 35 | 60 | 240) {
            let state = vm.export_state().encode();
            vm = Vm::new(&scenario, &catalog, &image);
            vm.import_state(VmState::decode(&state).unwrap()).unwrap();
            bind(&mut vm);
        }
    }
    assert_eq!(vm.global(0).unwrap().short(), pitch);
    assert_eq!(changes, [10, 11, 14, 16, 18, 20, 21, 23, 25, 30]);
    assert_eq!(host.counts.get(&588), Some(&3));
    assert_eq!(host.counts.get(&309), Some(&12));
    for op in [751, 474, 475, 555, 449, 552] {
        assert_eq!(host.counts.get(&op), Some(&1), "{op}");
    }
    assert_eq!(
        host.log.iter().find(|e| e.index == 751).unwrap().arguments,
        [0]
    );
    assert_eq!(
        host.log.iter().find(|e| e.index == 552).unwrap().arguments,
        [0, 0, 0, 15]
    );
}
