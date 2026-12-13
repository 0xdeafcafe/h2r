//! Cortana. The mission dispatches Pelican Hill on a player volume while
//! the title, objective and Intro Halls can still be running.
use super::opening_threads::{
    append_scripts, entry_ready, first_objective, save, title_checkpoint, zero_shorts,
};
use super::{Block, Geometry, H3Map, Mission, Result, Switch, checkpoint, fade, trigger_names};
use crate::campaign_scripts::lower_body;
use h3_map::campaign::scripts::{Program, cortana::*};
use std::io::{Read, Seek};

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    steps: &[(&Switch, &Geometry)],
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = intro_halls(map, mission, &program)?;
    let linked = entry_ready(root, &plan.switch, steps)?;
    link(root, &program, pitch, &plan, linked)
}

fn link(
    root: &mut Block,
    program: &Program,
    pitch: i16,
    plan: &IntroHalls,
    linked: bool,
) -> Result<()> {
    let [mission, insertion, title, offer, halls, hill] = THREADS;
    let [index, ih, ph] = GLOBALS;
    let names = trigger_names(root)?;
    let timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    let (mut nodes, mut scripts, mut globals, release) =
        fade::visual_with_tail(pitch, &timing, insertion)?;
    scripts.put_u16(0x20, 1);
    zero_shorts(
        &mut nodes,
        &mut globals,
        &GLOBALS[..if linked { 3 } else { 2 }],
    )?;

    // The direct start installs the authored player flags and pitch. The
    // source start call returns only after the fade and both display wakes.
    let (startup, players) = fade::player_gate(&mut nodes, &plan.alliances)?;
    let (clear, _) = nodes.typed_call(750, "objectives_clear", 4);
    nodes.link(players, clear);
    let inserted = checkpoint::objective(&mut nodes, clear, index, 1, 1, false);
    fade::wake(&mut nodes, inserted, insertion, 0);
    let display = fade::wake(&mut nodes, release, title, 1);
    let prompt = fade::wake(&mut nodes, display, offer, 2);
    let dispatched = fade::wake(&mut nodes, prompt, halls, 3);

    let (show_title, tail) = nodes.typed_call(0, "begin", 4);
    title_checkpoint(&mut nodes, tail, &plan.title_waits);
    let objective = first_objective(&mut nodes, plan.objective_delay);

    let (intro, head) = nodes.typed_call(0, "begin", 4);
    let entry = save(&mut nodes, head);
    checkpoint::objectives(&mut nodes, entry, &plan.halls, ih, 2, &names, None)?;
    let mut definitions = vec![
        (title, 1, show_title),
        (offer, 1, objective),
        (halls, 1, intro),
        (mission, 0, startup),
    ];
    if linked {
        // There is no zone predicate in this wait. H2's collision partitions
        // are independent of both the dispatch and the encounter counters.
        let enter = checkpoint::volume_wait(&mut nodes, dispatched, &names, ENTRY, &plan.enter)?;
        fade::wake(&mut nodes, enter, hill, 5);
        let (pelican, head) = nodes.typed_call(0, "begin", 4);
        let request = save(&mut nodes, head);
        checkpoint::objectives(&mut nodes, request, &plan.hill, ph, 3, &names, None)?;
        definitions.push((hill, 1, pelican));
    }
    append_scripts(&mut scripts, definitions)?;
    fade::install(root, nodes, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, pitch: i16) {
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = intro_halls(map, mission, &program).unwrap();
    assert_eq!(plan.alliances, [[1, 2], [1, 3], [2, 3]]);
    assert_eq!(plan.objective_delay, 270);
    assert_eq!(plan.title_waits, [vec![30, 1, 1, 10], vec![110, 15]]);
    assert!(plan.switch.prepare.iter().map(|e| e.volume).eq([0, 166]));
    assert!(plan.switch.commit.iter().map(|e| e.volume).eq([1, 2, 3]));
    assert_eq!(plan.enter.volume, 20);
    assert_eq!(plan.halls[0].alternative.as_ref().unwrap().1.volume, 152);
    assert_eq!(plan.hill[0].alternative.as_ref().unwrap().1.volume, 22);
    let bytes = crate::tests::disc_halo2_executable();
    verify(root, pitch, false, false, &bytes);
    // Exercise destination bytecode independently of the geometry fixture.
    let mut linked = root.clone();
    link(&mut linked, &program, pitch, &plan, true).unwrap();
    for alternate in [false, true] {
        verify(&linked, pitch, true, alternate, &bytes);
    }
    let hill = program
        .scripts
        .iter_mut()
        .find(|s| s.name == THREADS[5])
        .unwrap();
    let first = hill
        .root
        .args
        .iter_mut()
        .find(|e| e.name.as_deref() == Some("sleep_until"))
        .unwrap();
    first.args[0].args.pop();
    assert!(intro_halls(map, mission, &program).is_err());
}

#[cfg(test)]
fn verify(root: &Block, pitch: i16, linked: bool, alternate: bool, bytes: &[u8]) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), if linked { 6 } else { 5 });
    assert_eq!(scenario.script(THREADS[0]).unwrap().kind(), 0);
    assert_eq!(scenario.script(THREADS[5]).is_ok(), linked);
    assert!(
        !scenario.builtin_names().unwrap().values().any(|s| matches!(
            s.as_str(),
            "structure_bsp_index" | "object_teleport" | "ai_place"
        ))
    );
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 3000;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    let bind = |vm: &mut Vm<'_>| {
        vm.bindings.bind(
            38,
            Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 4 } else { 0 }))),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, call| {
                let tick = e.game_time();
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    146 => !alternate && tick >= 70,
                    152 => alternate && tick >= 70,
                    147 => tick >= 100,
                    148 => tick >= 210,
                    149 => tick >= 240,
                    150 => tick >= 260,
                    // Cross before the last Halls gates while both threads are live.
                    20 if linked => (125..140).contains(&tick),
                    21 if linked => !alternate && tick >= 150,
                    22 if linked => tick >= if alternate { 150 } else { 215 },
                    v @ 23..=29 if linked => tick >= 260 + i32::from(v - 23) * 20,
                    v => panic!("unexpected Cortana volume {v}"),
                }))
            }),
        );
    };
    bind(&mut vm);
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=400 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        match tick {
            9 => assert!(!host.counts.contains_key(&750)),
            30 => assert!(!host.counts.contains_key(&588)),
            60 => assert_eq!(host.counts.get(&588), Some(&1)),
            110 => {
                assert_eq!(vm.global(2).unwrap().short(), 2);
                assert_eq!(host.counts.get(&588), Some(&2));
            }
            185 => {
                if linked {
                    // Entering through 02 satisfies both the first OR and
                    // the separate second wait, each with its own save.
                    let hill = if alternate { 2 } else { 1 };
                    assert_eq!(vm.global(3).unwrap().short(), hill);
                    assert_eq!(host.counts.get(&588).copied(), Some(3 + hill as u64));
                }
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
            295 => assert!(!host.counts.contains_key(&751)),
            _ => {}
        }
    }
    assert_eq!(vm.global(0).unwrap().short(), pitch);
    assert_eq!(vm.global(1).unwrap().short(), 1);
    assert_eq!(vm.global(2).unwrap().short(), 5);
    assert_eq!(vm.global(3).map(|c| c.short()), linked.then_some(9));
    assert_eq!(
        host.counts.get(&588).copied(),
        Some(if linked { 14 } else { 4 })
    );
    assert_eq!(host.counts.get(&309), Some(&3));
    for op in [750, 751, 474, 475, 555, 449, 552] {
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
