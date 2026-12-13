//! Direct on-foot insertion in The Storm. Vehicle loading and the convoy's
//! command scripts are outside this branch. Keep the actual vehicle test.
use super::opening_threads::{append_scripts, delay, entry_ready, require_machine, resident, save};
use super::{Block, Geometry, H3Map, Mission, Result, Switch, checkpoint, fade, name32, trigger_names};
use crate::campaign_scripts::lower_body;
use h3_map::campaign::scripts::{Program, storm::*};
use std::io::{Read, Seek};

const WAVE_SLOT: u32 = 1;
const INDEX_SLOT: u32 = 2;
const TITLE_SCRIPT: u32 = 1;
const FACTORY_SCRIPT: u32 = 3;

// H2's list_get returns an object. As in player0 through player3, cast it to
// a unit. Missing players yield NONE, for which unit_in_vehicle is false.
fn on_foot(nodes: &mut fade::Syntax, tail: usize) -> usize {
    let (gate, predicate) = nodes.typed_call(21, "sleep_until", 4);
    let (not, arg) = nodes.typed_call(25, "not", 5);
    let (or, mut prev) = nodes.typed_call(6, "or", 5);
    nodes.link(tail, gate);
    nodes.link(predicate, not);
    nodes.link(arg, or);
    for index in 0..4 {
        let (test, unit) = nodes.typed_call(222, "unit_in_vehicle", 5);
        let (cast, object) = nodes.typed_call(24, "unit", 51);
        let (get, list) = nodes.typed_call(37, "list_get", 50);
        let (players, _) = nodes.typed_call(28, "players", 31);
        let slot = nodes.push(7, 7, 9, u32::MAX, index);
        nodes.link(prev, test);
        nodes.link(unit, cast);
        nodes.link(object, get);
        nodes.link(list, players);
        nodes.link(players, slot);
        prev = test;
    }
    gate
}

fn wait_for_door(nodes: &mut fade::Syntax, tail: usize, plan: &FactoryA) {
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(15, ">", 5);
    let (position, arg) = nodes.typed_call(257, "device_get_position", 6);
    let name = nodes.token(DOOR);
    let device = nodes.push(60, 54, 9, name, plan.door as u32);
    let zero = nodes.push(6, 6, 9, u32::MAX, 0);
    let poll = nodes.push(7, 7, 9, u32::MAX, plan.door_interval as u32);
    nodes.link(tail, gate);
    nodes.link(head, test);
    nodes.link(args, position);
    nodes.link(arg, device);
    nodes.link(position, zero);
    nodes.link(test, poll);
}

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    steps: &[(&Switch, &Geometry)],
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = factory_a(map, mission, &program)?;
    let linked = entry_ready(root, &plan.switch, steps)?;
    link(root, &program, pitch, &plan, linked)
}

fn link(root: &mut Block, program: &Program, pitch: i16, plan: &FactoryA, linked: bool) -> Result<()> {
    let timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    let (mut nodes, mut scripts, mut globals, release) = fade::visual_with_tail(pitch, &timing, INTRO)?;
    scripts.put_u16(0x20, 1);
    globals.bytes.resize(3 * 0x28, 0);
    for (slot, name, value) in [(WAVE_SLOT, WAVE, 1), (INDEX_SLOT, INDEX, 0)] {
        let at = slot as usize * 0x28;
        name32(&mut globals, at, name)?;
        let init = nodes.push(7, 7, 9, u32::MAX, value);
        globals
            .put_u16(at + 0x20, 7)
            .put_u32(at + 0x24, fade::datum(init));
    }

    // Wait for a live player before starting insertion zero. Keep the source
    // dispatch independent of the intro's subsequent vehicle wait.
    let (startup, players) = fade::player_gate(&mut nodes, &plan.alliances)?;
    let ready = delay(&mut nodes, players, plan.insertion_delay);
    let inserted = checkpoint::objective(&mut nodes, ready, INDEX, INDEX_SLOT, 1, false);
    let first = checkpoint::objective(&mut nodes, inserted, WAVE, WAVE_SLOT, 1, false);
    let dispatched = fade::wake(&mut nodes, first, INTRO, 0);

    let display = fade::wake(&mut nodes, release, TITLE, TITLE_SCRIPT);
    let unloaded = on_foot(&mut nodes, display);
    let saved = save(&mut nodes, unloaded);
    let (title, mut tail) = nodes.typed_call(0, "begin", 4);
    for &ticks in &plan.title_waits {
        tail = delay(&mut nodes, tail, ticks);
    }
    save(&mut nodes, tail);
    let mut definitions = vec![(TITLE, 1, title), (MISSION, 0, startup)];
    if linked {
        require_machine(root, plan.door, DOOR)?;
        let active = resident(&mut nodes, saved, plan.save_interval);
        save(&mut nodes, active);
        let active = resident(&mut nodes, dispatched, plan.dispatch_interval);
        fade::wake(&mut nodes, active, FACTORY, FACTORY_SCRIPT);
        let (factory, head) = nodes.typed_call(0, "begin", 4);
        let gate = checkpoint::volume_wait(&mut nodes, head, &trigger_names(root)?, ENTRY, &plan.enter)?;
        let next = checkpoint::objective(&mut nodes, gate, WAVE, WAVE_SLOT, 2, false);
        wait_for_door(&mut nodes, next, plan);
        definitions.push((FACTORY, 1, factory));
    }
    append_scripts(&mut scripts, definitions)?;
    fade::install(root, nodes, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, pitch: i16) {
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = factory_a(map, mission, &program).unwrap();
    assert_eq!(
        (plan.switch.prepare[0].volume, plan.switch.commit[0].volume),
        (130, 38)
    );
    assert_eq!((plan.enter.volume, plan.door), (5, 78));
    assert_eq!(
        (
            plan.dispatch_interval,
            plan.save_interval,
            plan.enter.interval,
            plan.door_interval
        ),
        (1, 5, 5, 5)
    );
    assert_eq!(plan.title_waits, [30, 30, 1, 1, 10, 110, 15]);
    let bytes = crate::tests::disc_halo2_executable();
    verify(root, pitch, false, false, &bytes);
    // The production writer checks the destination and automatic row. Here the
    // VM receives controlled section changes independently of BSP composition.
    let mut linked = root.clone();
    link(&mut linked, &program, pitch, &plan, true).unwrap();
    verify(&linked, pitch, true, false, &bytes);
    verify(&linked, pitch, true, true, &bytes);

    // Reject a subtly different predicate instead of treating three tests as
    // an all-player check. Mutate only the already decoded source fixture.
    let any = program
        .scripts
        .iter_mut()
        .find(|s| s.name == "any_players_in_vehicle")
        .unwrap();
    any.root.args[0].args.pop().unwrap();
    assert!(factory_a(map, mission, &program).is_err());
}

#[cfg(test)]
fn verify(root: &Block, pitch: i16, linked: bool, aboard: bool, bytes: &[u8]) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), if linked { 4 } else { 3 });
    assert_eq!(scenario.script(MISSION).unwrap().kind(), 0);
    assert_eq!(scenario.script(FACTORY).is_ok(), linked);
    assert_eq!(scenario.globals()[WAVE_SLOT as usize].name().unwrap(), WAVE);
    assert!(!scenario.builtin_names().unwrap().values().any(|s| matches!(
        s.as_str(),
        "object_teleport" | "objectives_show_up_to" | "ai_place"
    )));
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Truthy);
    host.keep = 2000;
    let bind = |vm: &mut Vm<'_>| {
        vm.bindings.bind(
            38,
            Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 4 } else { 0 }))),
        );
        vm.bindings.bind(
            37,
            Box::new(|_, call| Ok(Cell(1 + call.arguments[1].short() as u32))),
        );
        // Hold only the last co-op player in the vehicle, optionally across
        // both the section switch and the independent title checkpoint.
        vm.bindings.bind(
            222,
            Box::new(move |e, call| {
                Ok(Cell::from_bool(
                    call.arguments[0].0 == 4 && e.game_time() < if aboard { 270 } else { 90 },
                ))
            }),
        );
        vm.bindings.bind(
            510,
            Box::new(move |e, _| {
                assert!(linked);
                Ok(Cell::from_short(if e.game_time() >= 140 { 1 } else { 0 }))
            }),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, call| {
                assert!(linked && e.game_time() >= 140);
                assert_eq!(call.arguments[0].short(), 5);
                Ok(Cell::from_bool(e.game_time() >= 180))
            }),
        );
    };
    let mut vm = Vm::new(&scenario, &catalog, &image);
    bind(&mut vm);
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=125 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick == 9 {
            assert_eq!(vm.global(INDEX_SLOT as usize).unwrap().short(), 0);
        }
        if tick == 85 {
            assert!(!host.counts.contains_key(&588));
        }
    }
    assert_eq!(vm.global(0).unwrap().short(), pitch);
    assert_eq!(vm.global(INDEX_SLOT as usize).unwrap().short(), 1);
    assert_eq!(
        host.counts.get(&588).copied().unwrap_or(0),
        if aboard { 0 } else { 1 }
    );
    let state = vm.export_state().encode();
    let mut resumed = Vm::new(&scenario, &catalog, &image);
    resumed.import_state(VmState::decode(&state).unwrap()).unwrap();
    bind(&mut resumed);
    for tick in 126..=330 {
        host.time = tick;
        assert_eq!(resumed.update(&mut host), Pass::Done);
        assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
        if tick == 160 {
            assert_eq!(resumed.global(WAVE_SLOT as usize).unwrap().short(), 1);
            assert_eq!(
                host.counts.get(&588).copied().unwrap_or(0),
                if aboard {
                    0
                } else if linked {
                    2
                } else {
                    1
                }
            );
        }
        if tick == 255 {
            assert_eq!(
                resumed.global(WAVE_SLOT as usize).unwrap().short(),
                if linked { 2 } else { 1 }
            );
            assert_eq!(
                host.counts.get(&588).copied(),
                Some(if aboard {
                    1
                } else if linked {
                    3
                } else {
                    2
                })
            );
        }
    }
    assert_eq!(host.counts.get(&588).copied(), Some(if linked { 3 } else { 2 }));
    assert_eq!(host.counts.contains_key(&257), linked);
    if linked {
        assert!(host.log.iter().find(|e| e.index == 257).unwrap().tick >= 185);
    }
    for opcode in [555, 449, 552] {
        assert_eq!(host.counts.get(&opcode), Some(&1), "{opcode}");
    }
    let release = host.log.iter().find(|e| e.index == 555).unwrap().tick;
    let fade = host.log.iter().find(|e| e.index == 552).unwrap();
    assert_eq!(fade.tick, release + 2);
    assert_eq!(fade.arguments, [0, 0, 0, 15]);
}
