//! Direct gameplay in Crow's Nest. Preserve the independent objective,
//! title and mission threads, including their checkpoint ordering.
use super::{
    BSP, BSPS, Block, FixupKind, Geometry, H3Map, Mission, Result, Switch, checkpoint, fade, invalid, name32,
    trigger_names,
};
use crate::campaign_scripts::lower_body;
use crate::scenario::object_type;
use h3_map::campaign::scripts::{Program, crows_nest::*};
use map::scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES};
use std::io::{Read, Seek};

const BASE: u32 = 1;
const INDEX: u32 = 2;
const COMMAND_SCRIPT: u32 = 1;
const CAVE_SCRIPT: u32 = 2;
const TITLE_SCRIPT: u32 = 3;
const OBJECTIVE_SCRIPT: u32 = 4;
const HIGHWAY_SCRIPT: u32 = 6;

fn table(root: &Block, offset: u32, stride: usize) -> Result<&[u8]> {
    if let Some(FixupKind::Block { count, child }) =
        root.fixups.iter().find(|f| f.offset == offset).map(|f| &f.kind)
        && child.bytes.len() == *count as usize * stride
    {
        return Ok(&child.bytes);
    }
    Err(invalid(format!("missing Crow's Nest block {offset:#x}")))
}

fn word(row: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([row[at], row[at + 1]])
}

// slots::overlap has already matched every target member and tag to the
// descriptor. Require the exact authored commit and its installed row.
fn highway_ready(root: &Block, expected: &Switch, steps: &[(&Switch, &Geometry)]) -> Result<bool> {
    let Some(&(step, geometry)) = steps.first() else {
        return Ok(false);
    };
    if (step.from, step.to) != (expected.from, expected.to)
        || step.members != expected.members
        || !geometry.members.iter().map(|m| &m.source).eq(&expected.members)
        || step.commit.len() != 1
        || step.commit[0].row != expected.commit[0].row
        || step.commit[0].volume != expected.commit[0].volume
        || table(root, BSPS, BSP)?.len() < 2 * BSP
        || !table(root, 0x130, 14)?
            .chunks_exact(14)
            .any(|r| usize::from(word(r, 0)) == expected.commit[0].volume && word(r, 2) == 0 && word(r, 4) == 1)
    {
        return Err(invalid("missing or unlinked Crow's Nest entry switch"));
    }
    Ok(true)
}

fn shut(nodes: &mut fade::Syntax, tail: usize, index: usize) -> usize {
    let (call, head) = nodes.typed_call(258, "device_set_position_immediate", 4);
    let name = nodes.token(DOOR);
    let device = nodes.push(60, 54, 9, name, index as u32);
    let position = nodes.push(6, 6, 9, u32::MAX, 0);
    nodes.link(tail, call);
    nodes.link(head, device);
    nodes.link(device, position);
    call
}

fn delay(nodes: &mut fade::Syntax, tail: usize, ticks: i16) -> usize {
    let (call, head) = nodes.typed_call(19, "sleep", 4);
    let arg = nodes.push(7, 7, 9, u32::MAX, ticks as u32);
    nodes.link(tail, call);
    nodes.link(head, arg);
    call
}

fn save(nodes: &mut fade::Syntax, tail: usize) -> usize {
    let (call, _) = nodes.typed_call(588, "game_save", 4);
    nodes.link(tail, call);
    call
}

fn resident(nodes: &mut fade::Syntax, tail: usize, interval: i16) -> usize {
    // A player reaching Cave A does not imply a zone switch. Wait until
    // the target structure is live before polling its highway trigger.
    let (gate, head) = nodes.typed_call(21, "sleep_until", 4);
    let (test, args) = nodes.typed_call(13, "=", 5);
    let (current, _) = nodes.typed_call(510, "structure_bsp_index", 7);
    let section = nodes.push(7, 7, 9, u32::MAX, 1);
    let poll = nodes.push(7, 7, 9, u32::MAX, interval as u32);
    nodes.link(tail, gate);
    nodes.link(head, test);
    nodes.link(args, current);
    nodes.link(current, section);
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
    let plan = command_center(map, mission, &program)?;
    let highway = highway_ready(root, &plan.switch, steps)?;
    link(root, &program, pitch, &plan, highway)
}

fn link(root: &mut Block, program: &Program, pitch: i16, plan: &CommandCenter, highway: bool) -> Result<()> {
    let names = trigger_names(root)?;
    let door = table(root, OBJECT_NAMES, OBJECT_NAME_STRIDE as usize)?
        .chunks_exact(OBJECT_NAME_STRIDE as usize)
        .nth(plan.door)
        .ok_or_else(|| invalid("missing cinematic door name"))?;
    if !door.starts_with(DOOR.as_bytes())
        || door[DOOR.len()] != 0
        || word(door, 0x20) != u16::from(object_type::MACHINE)
        || word(door, 0x22) == u16::MAX
    {
        return Err(invalid("unbound Command Center cinematic door"));
    }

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
    let closed = shut(&mut nodes, head, plan.door);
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
    let closed = shut(&mut nodes, objective, plan.door);
    fade::wake(&mut nodes, closed, INSERTION, 0);

    let mut definitions = vec![
        (COMMAND, 1, command),
        (CAVE, 1, cave),
        (TITLE, 1, title),
        (OFFER, 1, offer),
        (MISSION, 0, startup),
    ];
    if highway {
        let active = resident(&mut nodes, onward, plan.highway.interval);
        let gate = checkpoint::volume_wait(&mut nodes, active, &names, HIGHWAY_VOLUME, &plan.highway)?;
        fade::wake(&mut nodes, gate, HIGHWAY, HIGHWAY_SCRIPT);
        let (encounter, head) = nodes.typed_call(0, "begin", 4);
        let request = save(&mut nodes, head);
        checkpoint::objective(&mut nodes, request, CONTROL, BASE, plan.highway_control, false);
        definitions.push((HIGHWAY, 1, encounter));
    }
    for (name, kind, entry) in definitions {
        let at = scripts.bytes.len();
        scripts.bytes.resize(at + 0x28, 0);
        name32(&mut scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, kind)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, fade::datum(entry));
    }
    fade::install(root, nodes, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, pitch: i16) {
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
    verify(root, pitch, false, &bytes);
    // Exercise the destination bytecode independently of composing the
    // second geometry. The production writer requires the actual switch.
    let mut linked = root.clone();
    link(&mut linked, &program, pitch, &plan, true).unwrap();
    verify(&linked, pitch, true, &bytes);
}

#[cfg(test)]
fn verify(root: &Block, pitch: i16, highway: bool, bytes: &[u8]) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), if highway { 7 } else { 6 });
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
        Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 205 { 1 } else { 0 }))),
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
    let release = host.log.iter().find(|e| e.index == 555).unwrap().tick;
    let fade = host.log.iter().find(|e| e.index == 552).unwrap();
    assert_eq!(fade.tick, release + 2);
    assert_eq!(fade.arguments, [0, 0, 0, 15]);
    assert_eq!(host.log.iter().find(|e| e.index == 751).unwrap().arguments, [0]);
}
