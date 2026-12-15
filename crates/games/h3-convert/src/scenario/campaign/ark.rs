//! The Ark’s direct landing, with optional source-bound flight scripts.
//! Both arrival waits keep their own original condition and timeout.
mod bowl;
use super::opening_threads::{append_scripts, delay, save};
use super::{Block, H3Map, Mission, Result, checkpoint, fade, name32, trigger_names};
use crate::campaign_scripts::lower_body;
use fade::Syntax;
use h3_map::campaign::scripts::{Program, ark::*};
use std::io::{Read, Seek};

fn unary(nodes: &mut Syntax, tail: usize, op: u16, name: &str, ty: u16, value: u32) -> usize {
    let (call, head) = nodes.typed_call(op, name, 4);
    let arg = nodes.push(ty, ty, 9, u32::MAX, value);
    nodes.link(tail, call);
    nodes.link(head, arg);
    call
}

fn release(nodes: &mut Syntax, tail: usize) -> usize {
    let enabled = unary(nodes, tail, 474, "player_enable_input", 5, 1);
    unary(nodes, enabled, 475, "player_disable_movement", 5, 0)
}

// Halo 3 uses a long for g_insertion_index here. Keep its type for both
// the assignment and the mission's post-insertion poll.
fn insert(nodes: &mut Syntax, tail: usize) -> usize {
    let (set, head) = nodes.typed_call(4, "set", 4);
    let name = nodes.token(GLOBALS[0]);
    let index = nodes.push(u16::MAX, 8, 13, name, 1);
    let one = nodes.push(8, 8, 9, u32::MAX, 1);
    nodes.link(tail, set);
    nodes.link(head, index);
    nodes.link(index, one);
    set
}

fn inserted(nodes: &mut Syntax, tail: usize) -> usize {
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(17, ">=", 5);
    let name = nodes.token(GLOBALS[0]);
    let index = nodes.push(8, 8, 13, name, 1);
    let one = nodes.push(8, 8, 9, u32::MAX, 1);
    nodes.link(tail, gate);
    nodes.link(head, test);
    nodes.link(args, index);
    nodes.link(index, one);
    gate
}

fn arrived(nodes: &mut Syntax, either: bool) -> usize {
    let name = nodes.token(GLOBALS[2]);
    let first = nodes.push(5, 5, 13, name, 3);
    if either {
        let (or, args) = nodes.typed_call(6, "or", 5);
        let name = nodes.token(GLOBALS[3]);
        let second = nodes.push(5, 5, 13, name, 4);
        nodes.link(args, first);
        nodes.link(first, second);
        or
    } else {
        first
    }
}

fn arrival(nodes: &mut Syntax, tail: usize, source: &Arrival, either: bool) -> usize {
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let test = arrived(nodes, either);
    let period = nodes.push(7, 7, 9, u32::MAX, source.period as u32);
    let timeout = nodes.push(8, 8, 9, u32::MAX, source.timeout);
    nodes.link(tail, gate);
    nodes.link(head, test);
    nodes.link(test, period);
    nodes.link(period, timeout);
    gate
}

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
) -> Result<()> {
    let p = Program::read(&mission.scenario.root)?;
    link(root, map, mission, pitch, &p, None)
}

pub(super) fn link<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    p: &Program,
    flights: Option<&super::ark_flights::Bindings<'_>>,
) -> Result<()> {
    let plan = landing(map, mission, p)?;
    let [ins, lz, exit, path, chapter, main] = THREADS;
    let timing = fade::handoff(&lower_body(&p.scripts[plan.handoff].root, &[]))?;
    let (mut n, mut scripts, mut globals, display) = fade::visual_with_tail(pitch, &timing, ins)?;
    scripts.put_u16(0x20, 1);
    for (name, ty) in GLOBALS.into_iter().zip([8, 7, 5, 5]) {
        let at = globals.bytes.len();
        globals.bytes.resize(at + 0x28, 0);
        name32(&mut globals, at, name)?;
        let initial = n.push(ty, ty, 9, u32::MAX, 0);
        globals
            .put_u16(at + 0x20, ty)
            .put_u32(at + 0x24, fade::datum(initial));
    }
    let (startup, players) = fade::player_gate(&mut n, &plan.alliances)?;
    let (clear, _) = n.typed_call(750, "objectives_clear", 4);
    n.link(players, clear);
    let set = insert(&mut n, clear);
    let set = match flights {
        Some(flights) => flights.launch(&mut n, set),
        None => set,
    };
    fade::wake(&mut n, set, ins, 0);

    // The boarding-only movement lock has no corresponding vehicle here.
    // Release the player with the camera, before either timed wait.
    let live = release(&mut n, display);
    let ready = inserted(&mut n, live);
    let lz_wake = fade::wake(&mut n, ready, lz, 1);
    let (landing, head) = n.typed_call(0, "begin", 4);
    let depart = fade::wake(&mut n, head, exit, 2);
    let ready = arrival(&mut n, depart, &plan.route, true);
    fade::wake(&mut n, ready, path, 3);

    let (depart, head) = n.typed_call(0, "begin", 4);
    let ready = arrival(&mut n, head, &plan.chapter, false);
    fade::wake(&mut n, ready, chapter, 4);
    let names = trigger_names(root)?;
    let (route, head) = n.typed_call(0, "begin", 4);
    checkpoint::objectives(
        &mut n,
        head,
        &plan.steps,
        GLOBALS[1],
        2,
        &names,
        None,
    )?;

    let (title, mut tail) = n.typed_call(0, "begin", 4);
    for &ticks in &plan.title[0] {
        tail = delay(&mut n, tail, ticks)
    }
    tail = release(&mut n, tail);
    for &ticks in &plan.title[1] {
        tail = delay(&mut n, tail, ticks)
    }
    let saved = save(&mut n, tail);
    unary(&mut n, saved, 751, "objectives_show_up_to", 8, plan.objective);
    append_scripts(
        &mut scripts,
        vec![
            (lz, 1, landing),
            (exit, 1, depart),
            (path, 1, route),
            (chapter, 1, title),
            (main, 0, startup),
        ],
    )?;
    if let Some(flights) = flights {
        flights.append(&mut n, &mut scripts)?;
    }
    bowl::append(&mut n, &mut scripts, &mut globals, &names, lz_wake, &plan.bowl,
        flights.and_then(|f| f.bowl.as_ref()))?;
    fade::install(root, n, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, pitch: i16) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = landing(map, mission, &program).unwrap();
    assert_eq!((plan.route.period, plan.route.timeout), (30, 1800));
    assert_eq!((plan.chapter.period, plan.chapter.timeout), (10, 1800));
    assert_eq!(plan.title, [vec![30, 30, 1, 1, 10], vec![110, 15]]);
    assert_eq!(
        plan.steps
            .iter()
            .map(|s| (s.gate.volume, s.gate.interval, s.value))
            .collect::<Vec<_>>(),
        [(136, 10, 10), (137, 10, 20), (274, 10, 30), (275, 10, 40)]
    );
    assert_eq!((plan.bowl.dispatch.volume, plan.bowl.dispatch.interval, plan.bowl.save_period), (139, 1, 5));
    assert_eq!(
        plan.bowl.steps.iter().map(|s| (
            s.gate.volume, s.gate.interval, s.value, s.alternative.as_ref().map(|v| v.1.volume)
        )).collect::<Vec<_>>(),
        [(139, 10, 10, None), (138, 10, 20, None), (140, 10, 30, Some(141)),
         (273, 10, 32, Some(141)), (215, 10, 35, Some(141)), (141, 10, 40, None)]
    );
    assert_eq!((plan.bowl.second_dispatch.volume, plan.bowl.second_dispatch.interval), (142, 1));
    assert_eq!(
        plan.bowl.second_steps.iter().map(|s| (
            s.gate.volume, s.gate.interval, s.value, s.alternative.as_ref().map(|v| v.1.volume)
        )).collect::<Vec<_>>(),
        [(142, 10, 10, None), (204, 10, 20, None), (228, 10, 25, None),
         (267, 10, 26, Some(208)), (238, 10, 27, Some(208)),
         (208, 10, 30, None), (209, 10, 40, None)]
    );
    let second = program.scripts.iter().position(|s| s.name == SECOND_THREADS[0]).unwrap();
    let saved = program.scripts[second].root.args[1].name.take();
    assert!(landing(map, mission, &program).is_err());
    program.scripts[second].root.args[1].name = saved;
    // Accepting the cave OR a transport would bypass the actual landing.
    let main = program.scripts.iter().position(|s| s.name == THREADS[5]).unwrap();
    let gate = program.scripts[main].root.args.iter().position(|e|
        e.name.as_deref() == Some("sleep_until") && e.walk().any(|e| e.name.as_deref() == Some("vol_b1_cave_0"))
    ).unwrap();
    let op = &mut program.scripts[main].root.args[gate].args[0].args[0].name;
    assert_eq!(op.as_deref(), Some("and"));
    *op = Some("or".into());
    assert!(landing(map, mission, &program).is_err());
    program.scripts[main].root.args[gate].args[0].args[0].name = Some("and".into());
    let exit = program.scripts.iter_mut().find(|s| s.name == THREADS[2]).unwrap();
    exit.root.args[0].args.pop().unwrap();
    assert!(landing(map, mission, &program).is_err());

    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), THREADS.len() + BOWL_THREADS.len() + SECOND_THREADS.len());
    assert_eq!(scenario.script(THREADS[5]).unwrap().kind(), 0);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();

    // Exercise the actual on-foot timeout and each expression branch. Only
    // the test fixture provides the signals from the missing flight scripts.
    for transport in [None, Some(3), Some(4)] {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 16000;
        let bind = |vm: &mut Vm<'_>| {
            vm.bindings.bind(
                38,
                Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 1 } else { 0 }))),
            );
            vm.bindings.bind(
                33,
                Box::new(move |e, c| {
                    let tick = e.game_time();
                    let volume = c.arguments[0].short();
                    if volume != 139 {
                        assert!(tick >= if transport.is_some() { 150 } else { 1800 });
                    }
                    Ok(Cell::from_bool(match volume {
                        // The first visit predates both arrivals. A late visit
                        // after a timeout alone must still leave Bowl 1 asleep.
                        139 => !(140..2070).contains(&tick),
                        138 => tick >= 2110,
                        140 => transport == Some(3) && tick >= 2140,
                        273 => transport == Some(3) && tick >= 2170,
                        215 => transport == Some(3) && tick >= 2200,
                        141 => tick >= 2250,
                        142 => false,
                        136 => true,
                        137 => tick >= if transport.is_some() { 320 } else { 1990 },
                        274 => tick >= 2160,
                        275 => tick >= 2240,
                        other => panic!("unexpected Ark trigger {other}"),
                    }))
                }),
            );
        };
        let mut vm = Vm::new(&scenario, &catalog, &image);
        bind(&mut vm);
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut checkpoint = None;
        let mut first = Vec::new();
        let mut bowl = Vec::new();
        for tick in 0..=2300 {
            host.time = tick;
            if tick == 150
                && let Some(slot) = transport
            {
                assert!(vm.set_global(slot, Cell::from_bool(true)))
            }
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if checkpoint.is_none() && host.counts.contains_key(&588) {
                checkpoint = Some((tick, vm.export_state().encode()));
            }
            let current = vm.global(2).unwrap().short();
            first.push(current);
            let progress = vm.global(5).unwrap().short();
            bowl.push(progress);
            if tick < 2070 || transport.is_none() {
                assert_eq!(progress, 0);
            }
            if tick == 2105 {
                assert_eq!(progress, if transport.is_some() { 10 } else { 0 });
                assert_eq!(host.counts.get(&588), Some(&1));
            }
            if tick == 2110 {
                assert_eq!(current, 20)
            }
            if tick == 9 {
                assert_eq!(vm.global(1).unwrap().long(), 0);
            }
            if tick == 100 {
                assert_eq!(vm.global(1).unwrap().long(), 1);
                for opcode in [555, 449, 552, 474, 475] {
                    assert_eq!(host.counts.get(&opcode), Some(&1), "{opcode}")
                }
            }
            if tick == 600 {
                assert_eq!(
                    vm.global(2).unwrap().short(),
                    if transport.is_some() { 20 } else { 0 }
                );
                assert_eq!(host.counts.contains_key(&588), transport == Some(3));
                // Round-trip both waiting and completed chapter threads.
                let state = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                bind(&mut vm);
            }
        }
        assert_eq!(vm.global(0).unwrap().short(), pitch);
        assert_eq!(vm.global(2).unwrap().short(), 40);
        for index in [3, 4] {
            assert_eq!(vm.global(index).unwrap().boolean(), transport == Some(index))
        }
        let calls = host
            .log
            .iter()
            .filter(|c| matches!(c.index, 588 | 751))
            .collect::<Vec<_>>();
        assert_eq!(calls.len(), if transport.is_some() { 3 } else { 2 });
        if transport.is_some() {
            assert_eq!(calls[2].index, 588);
            assert!(calls[2].tick >= 2160);
            // Rear is an alternative for each successive wait. It never
            // skips the intervening assignments. H2 sleep_until waits a
            // full period even if the volume is already occupied.
            assert_eq!(bowl[2249], if transport == Some(3) { 35 } else { 20 });
            let mut changes = bowl.clone();
            changes.dedup();
            assert_eq!(changes, [0, 10, 20, 30, 32, 35, 40]);
            let entered = |value| bowl.iter().position(|&v| v == value).unwrap();
            if transport == Some(4) {
                assert!((2250..2260).contains(&entered(30)));
                for (prior, next) in [(30, 32), (32, 35), (35, 40)] {
                    assert_eq!(entered(next) - entered(prior), 10);
                }
            } else {
                assert!((2250..2260).contains(&entered(40)));
            }
        }
        assert_eq!((calls[0].index, calls[1].index), (588, 751));
        assert_eq!(calls[1].arguments, [0]);
        if transport != Some(3) {
            assert!(calls[0].tick >= 1800 + 197);
        }
        for call in &host.log {
            match call.index {
                475 | 449 => assert_eq!(call.arguments, [0]),
                474 => assert_eq!(call.arguments, [1]),
                552 => assert_eq!(call.arguments, [0, 0, 0, 15]),
                _ => {}
            }
        }

        // Rewind to the actual save-request tick after passing both final
        // route gates. All later route values must replay tick for tick.
        let (saved_at, snapshot) = checkpoint.unwrap();
        assert!(first.contains(&30));
        // The arrival that releases movement at the cave can precede the
        // chapter checkpoint on the second flight. Replay only its suffix.
        assert_eq!(host.counts.get(&475), Some(&(if transport.is_some() { 3 } else { 2 })));
        assert!(host.log.len() < host.keep);
        let replay_start = host.log.len();
        let after_save = host.log.partition_point(|c| c.tick <= saved_at);
        vm = Vm::new(&scenario, &catalog, &image);
        vm.import_state(VmState::decode(&snapshot).unwrap()).unwrap();
        bind(&mut vm);
        assert_eq!(vm.global(2).unwrap().short(), first[saved_at as usize]);
        for tick in saved_at + 1..=2300 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            assert_eq!(vm.global(2).unwrap().short(), first[tick as usize]);
            assert_eq!(vm.global(5).unwrap().short(), bowl[tick as usize]);
        }
        // The recording engine keeps calls across the rewind. One additional
        // Bowl 1 checkpoint is reached on each pass with a live arrival.
        assert_eq!(host.counts.get(&588), Some(&(if transport.is_some() { 3 } else { 1 })));
        assert!(host.log.len() < host.keep);
        assert_eq!(&host.log[replay_start..], &host.log[after_save..replay_start],
            "Ark chapter checkpoint at {saved_at} for flight {transport:?}");
        for op in [555, 449, 552, 750, 751] {
            assert_eq!(host.counts.get(&op), Some(&1), "{op}")
        }
        assert_eq!(host.counts.get(&474), Some(&2));
    }
}
