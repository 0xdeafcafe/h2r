//! The Ark’s direct landing, with optional source-bound flight scripts.
//! Both arrival waits keep their own original condition and timeout.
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

fn arrival(nodes: &mut Syntax, tail: usize, source: &Arrival, either: bool) -> usize {
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let name = nodes.token(GLOBALS[2]);
    let first = nodes.push(5, 5, 13, name, 3);
    let test = if either {
        let (or, args) = nodes.typed_call(6, "or", 5);
        let name = nodes.token(GLOBALS[3]);
        let second = nodes.push(5, 5, 13, name, 4);
        nodes.link(args, first);
        nodes.link(first, second);
        or
    } else {
        first
    };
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
    fade::wake(&mut n, ready, lz, 1);
    let (landing, head) = n.typed_call(0, "begin", 4);
    let depart = fade::wake(&mut n, head, exit, 2);
    let ready = arrival(&mut n, depart, &plan.route, true);
    fade::wake(&mut n, ready, path, 3);

    let (depart, head) = n.typed_call(0, "begin", 4);
    let ready = arrival(&mut n, head, &plan.chapter, false);
    fade::wake(&mut n, ready, chapter, 4);
    let (route, head) = n.typed_call(0, "begin", 4);
    checkpoint::objectives(
        &mut n,
        head,
        &plan.steps,
        GLOBALS[1],
        2,
        &trigger_names(root)?,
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
    let exit = program.scripts.iter_mut().find(|s| s.name == THREADS[2]).unwrap();
    exit.root.args[0].args.pop().unwrap();
    assert!(landing(map, mission, &program).is_err());

    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), THREADS.len());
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
        host.keep = 5000;
        let bind = |vm: &mut Vm<'_>| {
            vm.bindings.bind(
                38,
                Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 1 } else { 0 }))),
            );
            vm.bindings.bind(
                33,
                Box::new(move |e, c| {
                    let tick = e.game_time();
                    assert!(tick >= if transport.is_some() { 150 } else { 1800 });
                    Ok(Cell::from_bool(match c.arguments[0].short() {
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
        assert_eq!(calls.len(), 2);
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
        vm = Vm::new(&scenario, &catalog, &image);
        vm.import_state(VmState::decode(&snapshot).unwrap()).unwrap();
        bind(&mut vm);
        assert_eq!(vm.global(2).unwrap().short(), first[saved_at as usize]);
        for tick in saved_at + 1..=2300 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            assert_eq!(vm.global(2).unwrap().short(), first[tick as usize]);
        }
        for op in [555, 449, 552, 588, 750, 751] {
            assert_eq!(host.counts.get(&op), Some(&1), "{op}")
        }
        for op in [474, 475] {
            assert_eq!(host.counts.get(&op), Some(&2), "{op}")
        }
    }
}
