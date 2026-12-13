//! Direct start in Tsavo's damaged elevator. Leave the title, elevator,
//! and cavern independently resumable on the Xbox script VM.
use super::{
    Block, FixupKind, H3Map, Mission, Result, checkpoint, fade, invalid, name32, trigger_names,
};
use crate::campaign_scripts::lower_body;
use crate::scenario::object_type;
use fade::Syntax;
use h3_map::campaign::scripts::{Program, tsavo::*};
use map::scenario_layout::{OBJECT_NAME_STRIDE, OBJECT_NAMES};
use std::io::{Read, Seek};

fn check_devices(root: &Block, plan: &Elevator) -> Result<()> {
    let stride = OBJECT_NAME_STRIDE as usize;
    let names = root
        .fixups
        .iter()
        .find_map(|f| match &f.kind {
            FixupKind::Block { count, child }
                if f.offset == OBJECT_NAMES && *count as usize * stride == child.bytes.len() =>
            {
                Some(&child.bytes)
            }
            _ => None,
        })
        .ok_or_else(|| invalid("missing Tsavo object names"))?;
    for (i, (&slot, name)) in plan.devices.iter().zip(DEVICES).enumerate() {
        let ty = if i == 3 {
            object_type::CONTROL
        } else {
            object_type::MACHINE
        };
        if !names.chunks_exact(stride).nth(slot).is_some_and(|row| {
            row.starts_with(name.as_bytes())
                && row[name.len()] == 0
                && row[32..34] == u16::from(ty).to_le_bytes()
                && row[34..36] != u16::MAX.to_le_bytes()
        }) {
            return Err(invalid(format!("unbound Tsavo device {name} at {slot}")));
        }
    }
    Ok(())
}

fn unary(nodes: &mut Syntax, tail: usize, op: u16, name: &str, ty: u16, value: u32) -> usize {
    let (call, head) = nodes.typed_call(op, name, 4);
    let arg = nodes.push(ty, ty, 9, u32::MAX, value);
    nodes.link(tail, call);
    nodes.link(head, arg);
    call
}

fn delay(nodes: &mut Syntax, tail: usize, ticks: i16) -> usize {
    unary(nodes, tail, 19, "sleep", 7, ticks as u32)
}

fn device(nodes: &mut Syntax, plan: &Elevator, i: usize) -> usize {
    let token = nodes.token(DEVICES[i]);
    nodes.push(60, 54, 9, token, plan.devices[i] as u32)
}

const POSITION: (u16, &str) = (256, "device_set_position");
const IMMEDIATE: (u16, &str) = (258, "device_set_position_immediate");
const POWER: (u16, &str) = (254, "device_set_power");

fn command(
    nodes: &mut Syntax,
    tail: usize,
    plan: &Elevator,
    i: usize,
    (op, name): (u16, &str),
    value: u32,
) -> usize {
    let (call, head) = nodes.typed_call(op, name, 4);
    let d = device(nodes, plan, i);
    let pos = nodes.push(6, 6, 9, u32::MAX, value);
    nodes.link(tail, call);
    nodes.link(head, d);
    nodes.link(d, pos);
    call
}

fn entrance(nodes: &mut Syntax, mut tail: usize, plan: &Elevator, names: &[&str]) -> Result<()> {
    for &ticks in &plan.lineup {
        tail = delay(nodes, tail, ticks)
    }
    // The player may have opened the entrance manually during lineup.
    let (branch, cond) = nodes.typed_call(2, "if", 4);
    let (closed, args) = nodes.typed_call(13, "=", 5);
    let (read, arg) = nodes.typed_call(257, "device_get_position", 6);
    let door = device(nodes, plan, 0);
    let zero = nodes.push(6, 6, 9, u32::MAX, 0);
    let (body, head) = nodes.typed_call(0, "begin", 4);
    nodes.link(tail, branch);
    nodes.link(cond, closed);
    nodes.link(args, read);
    nodes.link(arg, door);
    nodes.link(read, zero);
    nodes.link(closed, body);

    // The exclusion gate checks the live player list every poll.
    if names.get(plan.clear.volume) != Some(&CLEAR) {
        return Err(invalid("unbound Tsavo entrance safety volume"));
    }
    let start = delay(nodes, head, plan.button[0]);
    let (wait, test) = nodes.typed_call(21, "sleep_until", 4);
    let (absent, args) = nodes.typed_call(13, "=", 5);
    let occupied = checkpoint::volume_test(nodes, (CLEAR, plan.clear.volume as u16));
    let empty = nodes.push(5, 5, 9, u32::MAX, 0);
    let poll = nodes.push(7, 7, 9, u32::MAX, plan.clear.interval as u32);
    nodes.link(start, wait);
    nodes.link(test, absent);
    nodes.link(args, occupied);
    nodes.link(occupied, empty);
    nodes.link(absent, poll);
    let push = delay(nodes, wait, plan.button[1]);
    let open = command(nodes, push, plan, 0, POSITION, 1f32.to_bits());
    let pressed = command(nodes, open, plan, 2, POSITION, 1f32.to_bits());
    command(nodes, pressed, plan, 3, POWER, 0);
    Ok(())
}

pub(super) fn write<R: Read + Seek>(
    root: &mut Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
) -> Result<()> {
    let program = Program::read(&mission.scenario.root)?;
    let plan = opening(map, mission, &program)?;
    check_devices(root, &plan)?;
    let names = trigger_names(root)?;
    let [mission, title, elevator, cavern] = THREADS;
    let [index, upper, lower] = GLOBALS;
    let mut timing = fade::handoff(&lower_body(&program.scripts[plan.handoff].root, &[]))?;
    timing.before.insert(0, plan.title_delay);
    let (mut n, mut scripts, mut globals, mut tail) =
        fade::visual_with_tail(pitch, &timing, title)?;
    scripts.put_u16(0x20, 1);
    for name in GLOBALS {
        let at = globals.bytes.len();
        globals.bytes.resize(at + 0x28, 0);
        name32(&mut globals, at, name)?;
        let init = n.push(7, 7, 9, u32::MAX, 0);
        globals
            .put_u16(at + 0x20, 7)
            .put_u32(at + 0x24, fade::datum(init));
    }
    // A direct start skips the explosion and temporary cinematic input
    // lock. Keep the title's positive release and its own save request.
    for &ticks in &plan.gameplay[0] {
        tail = delay(&mut n, tail, ticks)
    }
    tail = unary(&mut n, tail, 474, "player_enable_input", 5, 1);
    tail = unary(&mut n, tail, 475, "player_disable_movement", 5, 0);
    for &ticks in &plan.gameplay[1] {
        tail = delay(&mut n, tail, ticks)
    }
    let (save, _) = n.typed_call(588, "game_save", 4);
    n.link(tail, save);

    let (lift, head) = n.typed_call(0, "begin", 4);
    tail = fade::wake(&mut n, head, title, 0);
    tail = unary(&mut n, tail, 474, "player_enable_input", 5, 1);
    tail = unary(&mut n, tail, 478, "player_camera_control", 5, 1);
    for i in 0..2 {
        let (create, arg) = n.typed_call(48, "object_create_anew", 4);
        let token = n.token(DEVICES[i]);
        let name = n.push(56, 56, 9, token, plan.devices[i] as u32);
        n.link(tail, create);
        n.link(arg, name);
        tail = command(&mut n, create, &plan, i, POSITION, 0);
    }
    tail = checkpoint::objectives(&mut n, tail, &plan.paths[0], upper, 2, &names, None)?;
    entrance(&mut n, tail, &plan, &names)?;

    let (passage, head) = n.typed_call(0, "begin", 4);
    tail = head;
    for step in &plan.paths[1] {
        tail = checkpoint::objectives(
            &mut n,
            tail,
            std::slice::from_ref(step),
            lower,
            3,
            &names,
            None,
        )?;
        match step.value {
            1 => tail = delay(&mut n, tail, plan.cavern_delay),
            4 => tail = command(&mut n, tail, &plan, 1, IMMEDIATE, plan.exit_position),
            7 => {
                tail = command(&mut n, tail, &plan, 0, POWER, 0);
                tail = command(&mut n, tail, &plan, 0, IMMEDIATE, 0);
            }
            _ => {}
        }
    }
    let (startup, players) = fade::player_gate(&mut n, &plan.alliances)?;
    let (clear, _) = n.typed_call(750, "objectives_clear", 4);
    n.link(players, clear);
    let inserted = checkpoint::objective(&mut n, clear, index, 1, 1, false);
    let started = fade::wake(&mut n, inserted, elevator, 1);
    let entered = checkpoint::volume_wait(&mut n, started, &names, "tv_elev_oc2", &plan.dispatch)?;
    fade::wake(&mut n, entered, cavern, 2);
    for (name, kind, entry) in [
        (elevator, 1, lift),
        (cavern, 1, passage),
        (mission, 0, startup),
    ] {
        let at = scripts.bytes.len();
        scripts.bytes.resize(at + 0x28, 0);
        name32(&mut scripts, at, name)?;
        scripts
            .put_u16(at + 0x20, kind)
            .put_u16(at + 0x22, 4)
            .put_u32(at + 0x24, fade::datum(entry));
    }
    fade::install(root, n, scripts, globals);
    Ok(())
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(root: &Block, map: &H3Map<R>, mission: &Mission, pitch: i16) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let mut p = Program::read(&mission.scenario.root).unwrap();
    let mut plan = opening(map, mission, &p).unwrap();
    assert_eq!(plan.devices, [89, 93, 91, 90]);
    assert_eq!(plan.dispatch.volume, 27);
    assert_eq!(plan.clear.volume, 125);
    assert_eq!(plan.title_delay, 75);
    assert_eq!(plan.gameplay, [vec![30, 1, 1, 10], vec![110, 15]]);
    assert_eq!(plan.lineup, [120, 30, 30]);
    assert_eq!(plan.button, [60, 30]);
    assert_eq!(plan.exit_position, 0.63f32.to_bits());
    plan.devices.swap(0, 1);
    assert!(check_devices(root, &plan).is_err());
    let cave = p.scripts.iter_mut().find(|s| s.name == THREADS[3]).unwrap();
    cave.root
        .args
        .retain(|e| e.name.as_deref() != Some("game_save"));
    assert!(opening(map, mission, &p).is_err());

    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.scripts().len(), 4);
    assert_eq!(scenario.script(THREADS[0]).unwrap().kind(), 0);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for manual in [false, true] {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 5000;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings.bind(
            38,
            Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 10 { 1 } else { 0 }))),
        );
        vm.bindings.bind(
            257,
            Box::new(move |_, _| Ok(Cell::from_real(if manual { 1. } else { 0. }))),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, call| {
                let tick = e.game_time();
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    26 => tick >= 40,
                    27 => (70..95).contains(&tick),
                    28 => tick >= 100,
                    125 => {
                        assert!(!manual && tick >= 340);
                        tick < 500
                    }
                    // Only the independent mission wait can observe the brief
                    // pulse at gate two and wake this thread before gate three.
                    29 => {
                        assert!(tick >= 70);
                        tick >= 560
                    }
                    v @ 30..=36 => tick >= 560 + i32::from(v - 29) * 20,
                    v => panic!("unexpected Tsavo gate {v}"),
                }))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        for tick in 0..=720 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            match tick {
                9 => assert!(!host.counts.contains_key(&474)),
                60 => {
                    assert_eq!(vm.global(2).unwrap().short(), 1);
                    assert_eq!(host.counts.get(&588), Some(&1));
                }
                90 => assert_eq!(vm.global(2).unwrap().short(), 2),
                515 => {
                    assert_eq!(host.counts.get(&256), Some(&2));
                    assert_eq!(host.counts.get(&588), Some(&2));
                }
                575 => {
                    assert_eq!(vm.global(3).unwrap().short(), 1);
                    assert_eq!(host.counts.get(&588), Some(&3));
                    let state = vm.export_state().encode();
                    vm.import_state(VmState::decode(&state).unwrap()).unwrap();
                }
                635 => {
                    assert_eq!(vm.global(3).unwrap().short(), 4);
                    assert_eq!(host.counts.get(&258), Some(&1));
                }
                _ => {}
            }
        }
        assert_eq!(vm.global(0).unwrap().short(), pitch);
        assert_eq!(vm.global(1).unwrap().short(), 1);
        assert_eq!(vm.global(2).unwrap().short(), 3);
        assert_eq!(vm.global(3).unwrap().short(), 8);
        assert_eq!(host.counts.get(&588), Some(&4));
        assert_eq!(host.counts.get(&48), Some(&2));
        assert_eq!(host.counts.get(&474), Some(&2));
        assert_eq!(host.counts.get(&478), Some(&1));
        assert_eq!(
            host.counts.get(&254).copied(),
            Some(if manual { 1 } else { 2 })
        );
        let values = |op| {
            host.log
                .iter()
                .filter(|e| e.index == op)
                .map(|e| *e.arguments.last().unwrap())
                .collect::<Vec<_>>()
        };
        assert_eq!(values(475), [0]);
        assert_eq!(values(474), [1, 1]);
        assert_eq!(values(478), [1]);
        assert_eq!(values(552), [150]);
        assert_eq!(values(258), [0.63f32.to_bits(), 0]);
        let mut expected = vec![0, 0];
        if !manual {
            expected.extend([1f32.to_bits(); 2]);
        }
        assert_eq!(values(256), expected);
    }
}
