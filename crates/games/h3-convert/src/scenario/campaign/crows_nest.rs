//! Direct gameplay in Crow's Nest. Preserve the independent objective,
//! title and mission threads, including their checkpoint ordering.
use super::opening_threads::{append_scripts, delay, entry_ready, require_machine, resident, save};
use super::{Block, Geometry, H3Map, Mission, Result, Switch, checkpoint, fade, name32, trigger_names};
use crate::campaign_scripts::lower_body;
use h3_map::campaign::scripts::{Program, crows_nest::*};
use std::io::{Read, Seek};

mod attack;
mod hangar;
pub use attack::schedule_hangar;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    Cave,
    Highway,
    Hangar,
}

const BASE: u32 = 1;
const INDEX: u32 = 2;
const COMMAND_SCRIPT: u32 = 1;
const CAVE_SCRIPT: u32 = 2;
const TITLE_SCRIPT: u32 = 3;
const OBJECTIVE_SCRIPT: u32 = 4;
const HIGHWAY_SCRIPT: u32 = 6;

fn shut(nodes: &mut fade::Syntax, tail: usize, name: &str, index: usize) -> usize {
    let (call, head) = nodes.typed_call(258, "device_set_position_immediate", 4);
    let name = nodes.token(name);
    let device = nodes.push(60, 54, 9, name, index as u32);
    let position = nodes.push(6, 6, 9, u32::MAX, 0);
    nodes.link(tail, call);
    nodes.link(head, device);
    nodes.link(device, position);
    call
}

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    steps: &[(&Switch, &Geometry)],
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = command_center(map, mission, &program)?;
    let reach = if !entry_ready(root, &plan.switch, steps)? {
        Reach::Cave
    } else if let [_, (step, geometry)] = steps {
        hangar::bind(root, &plan.hangar, step, geometry)?;
        Reach::Hangar
    } else if steps.len() == 1 {
        Reach::Highway
    } else {
        return Err(super::invalid("unexpected Crow's Nest continuation"));
    };
    link(root, &program, pitch, &plan, reach, None)
}

fn link(root: &mut Block, program: &Program, pitch: i16, plan: &CommandCenter, reach: Reach, attack: Option<&attack::Link>) -> Result<()> {
    let names = trigger_names(root)?;
    require_machine(root, plan.door, DOOR)?;
    let timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    let (mut nodes, mut scripts, mut globals, release) = fade::visual_with_tail(pitch, &timing, INSERTION)?;
    // Slot zero is a dormant insertion. Its continuation executes after
    // the last fade wait, the point where ins_command_center_start sees
    // script_finished and unblocks the insertion-zero mission branch.
    scripts.put_u16(0x20, 1);
    globals.bytes.resize(3 * 0x28, 0);
    for (slot, name) in [(BASE, CONTROL), (INDEX, INSERTION_INDEX)] {
        let at = slot as usize * 0x28;
        name32(&mut globals, at, name)?;
        let init = nodes.push(7, 7, 9, u32::MAX, 0);
        globals
            .put_u16(at + 0x20, 7)
            .put_u32(at + 0x24, fade::datum(init));
    }
    let started = checkpoint::objective(&mut nodes, release, INSERTION_INDEX, INDEX, 1, false);
    let first = fade::wake(&mut nodes, started, COMMAND, COMMAND_SCRIPT);
    let enter = checkpoint::volume_wait(&mut nodes, first, &names, CAVE_VOLUME, &plan.cave)?;
    let onward = fade::wake(&mut nodes, enter, CAVE, CAVE_SCRIPT);

    let (command, head) = nodes.typed_call(0, "begin", 4);
    let closed = shut(&mut nodes, head, DOOR, plan.door);
    checkpoint::objective(&mut nodes, closed, CONTROL, BASE, plan.command_control, true);
    let (cave, head) = nodes.typed_call(0, "begin", 4);
    let request = save(&mut nodes, head);
    let entered = checkpoint::objective(&mut nodes, request, CONTROL, BASE, plan.cave_control, false);
    checkpoint::volume_wait(&mut nodes, entered, &names, RESUME, &plan.resume)?;

    let (title, mut tail) = nodes.typed_call(0, "begin", 4);
    for &ticks in &plan.title_waits {
        tail = delay(&mut nodes, tail, ticks);
    }
    save(&mut nodes, tail);
    let (offer, head) = nodes.typed_call(0, "begin", 4);
    let gate = checkpoint::volume_wait(&mut nodes, head, &names, MARINES, &plan.objective)?;
    let ready = delay(&mut nodes, gate, plan.objective_delay);
    let (show, args) = nodes.typed_call(751, "objectives_show_up_to", 4);
    let objective = nodes.push(8, 8, 9, u32::MAX, plan.objective_index);
    nodes.link(ready, show);
    nodes.link(args, objective);

    let (startup, players) = fade::player_gate(&mut nodes, &plan.alliances)?;
    let (clear, _) = nodes.typed_call(750, "objectives_clear", 4);
    nodes.link(players, clear);
    let display = fade::wake(&mut nodes, clear, TITLE, TITLE_SCRIPT);
    let objective = fade::wake(&mut nodes, display, OFFER, OBJECTIVE_SCRIPT);
    let closed = shut(&mut nodes, objective, DOOR, plan.door);
    fade::wake(&mut nodes, closed, INSERTION, 0);

    let mut definitions = vec![
        (COMMAND, 1, command),
        (CAVE, 1, cave),
        (TITLE, 1, title),
        (OFFER, 1, offer),
        (MISSION, 0, startup),
    ];
    if reach != Reach::Cave {
        let active = resident(&mut nodes, onward, plan.highway.interval);
        let gate = checkpoint::volume_wait(&mut nodes, active, &names, HIGHWAY_VOLUME, &plan.highway)?;
        let dispatched = fade::wake(&mut nodes, gate, HIGHWAY, HIGHWAY_SCRIPT);
        let (encounter, head) = nodes.typed_call(0, "begin", 4);
        let request = save(&mut nodes, head);
        checkpoint::objective(&mut nodes, request, CONTROL, BASE, plan.highway_control, false);
        definitions.push((HIGHWAY, 1, encounter));
        if reach == Reach::Hangar {
            super::opening_threads::zero_shorts(&mut nodes, &mut globals, &[POSITION])?;
            let entry = hangar::append(&mut nodes, &names, &plan.hangar, dispatched, attack)?;
            definitions.push((HANGAR, 1, entry));
            if let Some(attack) = attack {
                attack.append(&mut nodes, &mut globals, &names, &plan.hangar, &mut definitions)?;
            }
        }
    }
    append_scripts(&mut scripts, definitions)?;
    fade::install(root, nodes, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(converted: &super::Converted, map: &H3Map<R>, mission: &Mission, pitch: i16) {
    let root = &converted.root;
    let program = Program::read(&mission.scenario.root).unwrap();
    let plan = command_center(map, mission, &program).unwrap();
    assert_eq!(
        (plan.command_control, plan.cave_control, plan.highway_control),
        (10, 20, 30)
    );
    assert_eq!(
        (plan.objective.volume, plan.objective_delay, plan.objective_index),
        (82, 270, 0)
    );
    assert_eq!(
        (plan.cave.volume, plan.resume.volume, plan.highway.volume),
        (8, 39, 7)
    );
    assert_eq!(
        (plan.switch.prepare[0].volume, plan.switch.commit[0].volume),
        (154, 153)
    );
    assert_eq!(plan.title_waits, [30, 1, 1, 10, 110, 15]);
    let bytes = crate::tests::disc_halo2_executable();
    verify(root, pitch, Reach::Cave, &bytes);
    hangar::check(&plan.hangar);
    // Exercise each destination's bytecode without composing the extra
    // geometry. The production writer requires both real switch rows.
    for reach in [Reach::Highway, Reach::Hangar] {
        let mut linked = root.clone();
        link(&mut linked, &program, pitch, &plan, reach, None).unwrap();
        verify(&linked, pitch, reach, &bytes);
    }
    attack::check(converted, map, mission, pitch, &plan);
    let mut corrupt = program;
    let script = corrupt.scripts.iter().position(|s| s.name == HANGAR).unwrap();
    for (a, b) in [(5, 9), (31, 32), (32, 33), (39, 44), (45, 47)] {
        corrupt.scripts[script].root.args.swap(a, b);
        assert!(command_center(map, mission, &corrupt).is_err(), "accepted swapped Hangar calls {a}, {b}");
        corrupt.scripts[script].root.args.swap(a, b);
    }
    // No invented completion, volume-only dispatch or save before the
    // return's second player gate. Mutate actual source expressions.
    for (name, a, b) in [
        (MISSION, 38, 40),
        ("object_management", 6, 7),
        ("020_04_covenant_phantom_attack", 22, 23),
        ("020_04_covenant_phantom_attack", 37, 38),
        ("020_04_covenant_phantom_attack", 40, 41),
        ("020_04_covenant_phantom_attack", 43, 44),
        ("020_04_covenant_phantom_attack", 45, 46),
        ("020_04_phantom02path", 17, 18),
        ("020_04_phantom03path", 21, 22),
        ("020_05_loop01_return", 10, 11),
    ] {
        let script = corrupt.scripts.iter().position(|s| s.name == name).unwrap();
        corrupt.scripts[script].root.args.swap(a, b);
        assert!(command_center(map, mission, &corrupt).is_err(), "accepted swapped {name} calls {a}, {b}");
        corrupt.scripts[script].root.args.swap(a, b);
    }
    let mission_script = corrupt.scripts.iter_mut().find(|s| s.name == MISSION).unwrap();
    mission_script.root.args[40].args[0].args[0].args.pop().unwrap();
    assert!(command_center(map, mission, &corrupt).is_err(), "accepted return without hangar_a_done");
}

#[cfg(test)]
fn verify(root: &Block, pitch: i16, reach: Reach, bytes: &[u8]) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    let highway = reach != Reach::Cave;
    let hangar = reach == Reach::Hangar;
    assert_eq!(scenario.scripts().len(), 6 + usize::from(highway) + usize::from(hangar));
    assert_eq!(scenario.script(HANGAR).is_ok(), hangar);
    if hangar {
        assert_eq!(scenario.globals()[hangar::POS as usize].name().unwrap(), POSITION);
    }
    assert_eq!(scenario.script(MISSION).unwrap().kind(), 0);
    assert_eq!(scenario.script(HIGHWAY).is_ok(), highway);
    assert_eq!(scenario.globals()[BASE as usize].name().unwrap(), CONTROL);
    assert!(
        !scenario
            .builtin_names()
            .unwrap()
            .values()
            .any(|s| s == "object_teleport")
    );
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 2000;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings.bind(
        38,
        Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 1 } else { 0 }))),
    );
    vm.bindings.bind(
        33,
        Box::new(|e, call| {
            Ok(Cell::from_bool(match call.arguments[0].short() {
                82 => e.game_time() >= 40,
                8 => e.game_time() >= 100,
                39 => false,
                volume => panic!("unexpected early gate {volume}"),
            }))
        }),
    );
    vm.bindings.bind(510, Box::new(|_, _| Ok(Cell::from_short(0))));
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=125 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick == 9 {
            assert!(!host.counts.contains_key(&750));
        }
        if tick == 40 {
            assert_eq!(vm.global(BASE as usize).unwrap().short(), 0);
            assert!(!host.counts.contains_key(&588));
        }
        if tick == 90 {
            assert_eq!(vm.global(BASE as usize).unwrap().short(), 10);
            assert_eq!(host.counts.get(&588), Some(&1));
        }
    }
    assert_eq!(vm.global(0).unwrap().short(), pitch);
    assert_eq!(vm.global(BASE as usize).unwrap().short(), 20);
    assert_eq!(vm.global(INDEX as usize).unwrap().short(), 1);
    assert_eq!(host.counts.get(&588), Some(&2));
    let state = vm.export_state().encode();
    let mut resumed = Vm::new(&scenario, &catalog, &image);
    resumed.import_state(VmState::decode(&state).unwrap()).unwrap();
    resumed.bindings.bind(
        510,
        Box::new(move |e, _| Ok(Cell::from_short(match e.game_time() {
            0..=204 => 0,
            205..=339 => 1,
            _ if hangar => 2,
            _ => 1,
        }))),
    );
    resumed.bindings.bind(
        33,
        Box::new(move |e, call| {
            Ok(Cell::from_bool(match call.arguments[0].short() {
                39 => e.game_time() >= 140,
                7 => {
                    assert!(highway && e.game_time() >= 205);
                    e.game_time() >= 240
                }
                2 if hangar => (265..=280).contains(&e.game_time()),
                145 if hangar => {
                    assert!(e.game_time() >= 341);
                    e.game_time() >= 375
                }
                3 if hangar => e.game_time() >= 405,
                95 if hangar => e.game_time() >= 435,
                142 if hangar => e.game_time() >= 465,
                n => panic!("replayed volume {n} after restore"),
            }))
        }),
    );
    for tick in 126..=330 {
        host.time = tick;
        assert_eq!(resumed.update(&mut host), Pass::Done);
        assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
        if tick == 220 {
            assert_eq!(resumed.global(BASE as usize).unwrap().short(), 20);
            assert_eq!(host.counts.get(&588), Some(&3));
        }
        if tick == 300 {
            assert!(!host.counts.contains_key(&751));
        }
    }
    assert_eq!(
        resumed.global(BASE as usize).unwrap().short(),
        if highway { 30 } else { 20 }
    );
    assert_eq!(host.counts.get(&588).copied(), Some(if highway { 4 } else { 3 }));
    for opcode in [750, 751, 555, 449, 552] {
        assert_eq!(host.counts.get(&opcode), Some(&1), "{opcode}");
    }
    assert_eq!(host.counts.get(&258), Some(&2));
    if hangar {
        for tick in 331..=490 {
            host.time = tick;
            assert_eq!(resumed.update(&mut host), Pass::Done);
            assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
            if tick == 390 {
                // Restore while waiting for the door. The entry save,
                // regroup and door command must each remain single-shot.
                let state = resumed.export_state().encode();
                resumed.import_state(VmState::decode(&state).unwrap()).unwrap();
            }
            if matches!(tick, 339 | 360 | 390 | 420 | 450 | 490) {
                assert_eq!(resumed.global(BASE as usize).unwrap().short(), if tick < 340 { 30 } else { 40 });
                let expected = match tick { 420 => 1, 450 => 2, 490 => 3, _ => 0 };
                assert_eq!(resumed.global(hangar::POS as usize).unwrap().short(), expected);
                assert_eq!(host.counts.get(&588).copied(), Some(if tick < 375 { 4 } else { 5 }));
                assert_eq!(host.counts.get(&31).copied().unwrap_or(0), if tick < 375 { 0 } else { 1 });
            }
        }
        let regroup = host.log.iter().find(|e| e.index == 31).unwrap();
        assert_eq!(regroup.arguments, [145, 81]);
        let shut = host.log.iter().filter(|e| e.index == 258).next_back().unwrap();
        // The neutral host resolves every device name to NONE.
        assert_eq!(shut.arguments, [u32::MAX, 0]);
        assert_eq!(shut.tick, regroup.tick);
        assert_eq!(host.counts.get(&258), Some(&3));
    }
    let release = host.log.iter().find(|e| e.index == 555).unwrap().tick;
    let fade = host.log.iter().find(|e| e.index == 552).unwrap();
    assert_eq!(fade.tick, release + 2);
    assert_eq!(fade.arguments, [0, 0, 0, 15]);
    assert_eq!(host.log.iter().find(|e| e.index == 751).unwrap().arguments, [0]);
}
