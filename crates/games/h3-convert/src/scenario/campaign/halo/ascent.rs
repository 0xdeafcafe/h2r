//! The summit door is behind a combat guard. No destination or elapsed
//! time can stand in for the final wave's completion signal.
use super::super::{
    BSP, BSPS, FixupKind, flocks, invalid, name32,
    opening_threads::{delay, require_machine, table, word},
};
use super::*;
use crate::scenario::{MACHINE_PLACEMENT, placement};
use fade::Syntax;
use map::scenario_layout::{BlockKind, OBJECT_NAME_STRIDE, OBJECT_NAMES, block};
use ziggurat::*;

const WAVE_SLOT: u32 = 4;
const SPEAKER_SLOT: u32 = 5;
const MAX_NAMES: usize = 0x280;
const STRIDE: usize = OBJECT_NAME_STRIDE as usize;

pub(super) struct Door {
    name: u32,
    first: u32,
    arrival: u32,
}

fn child(root: &mut Block, offset: u32) -> Result<&mut Block> {
    for f in &mut root.fixups {
        if f.offset == offset
            && let FixupKind::Block { child, .. } = &mut f.kind
        {
            return Ok(child);
        }
    }
    Err(invalid("missing Halo placement table"))
}

// The source door names exceed the Xbox runtime name table. Exchange only
// with an unbound row, and only when neither name is a moving trigger frame.
fn bind_machine(root: &mut Block, index: usize, name: &str) -> Result<u32> {
    require_machine(root, index, name)?;
    if index < MAX_NAMES {
        return Ok(index as u32);
    }
    let names = table(root, OBJECT_NAMES, STRIDE)?;
    let row = usize::from(word(names, index * STRIDE + 0x22));
    let machines = block(BlockKind::Machines).offset;
    let machine = table(root, machines, MACHINE_PLACEMENT)?
        .chunks_exact(MACHINE_PLACEMENT)
        .nth(row)
        .ok_or_else(|| invalid("missing Halo door placement"))?;
    if usize::from(word(machine, placement::NAME)) != index {
        return Err(invalid("mismatched Halo door placement"));
    }
    let volumes = table(root, flocks::TRIGGER_VOLUMES, flocks::TRIGGER_VOLUME)?;
    let attached = |i: usize| {
        volumes
            .chunks_exact(flocks::TRIGGER_VOLUME)
            .any(|v| usize::from(word(v, 4)) == i)
    };
    if attached(index) {
        return Err(invalid("cannot move a Halo door used as a trigger frame"));
    }
    let free = names
        .chunks_exact(STRIDE)
        .take(MAX_NAMES)
        .enumerate()
        .position(|(i, r)| r[0x20..0x24] == [0xff; 4] && !attached(i))
        .ok_or_else(|| invalid("no free Xbox object name for the Halo door"))?;
    let names = child(root, OBJECT_NAMES)?;
    for j in 0..STRIDE {
        names.bytes.swap(index * STRIDE + j, free * STRIDE + j)
    }
    child(root, machines)?.put_u16(row * MACHINE_PLACEMENT + placement::NAME, free as u16);
    require_machine(root, free, name)?;
    Ok(free as u32)
}

// The automatic rows identify both the source slot range and the arrival
// slot, which need not be the first partition of the destination.
pub(super) fn bind(
    root: &mut Block,
    plan: &Ascent,
    steps: &[(&Switch, &Geometry)],
) -> Result<Vec<Door>> {
    let mut out = Vec::new();
    let mut base = 0;
    for (i, (&(step, geometry), expected)) in steps.iter().zip(&plan.switches).enumerate() {
        if (step.from, step.to) != (expected.from, expected.to)
            || step.members != expected.members
            || !geometry
                .members
                .iter()
                .map(|m| &m.source)
                .eq(&expected.members)
            || step.prepare != expected.prepare
            || step.commit != expected.commit
        {
            return Err(invalid("unexpected Halo door destination"));
        }
        let rows = table(root, 0x130, 14)?;
        let arrivals = rows
            .chunks_exact(14)
            .filter(|r| usize::from(word(r, 0)) == expected.commit[0].volume)
            .map(|r| (u32::from(word(r, 2)), u32::from(word(r, 4))))
            .collect::<Vec<_>>();
        let &(_, arrival) = arrivals
            .first()
            .ok_or_else(|| invalid("missing Halo switch rows"))?;
        let first = base + arrivals.len() as u32;
        if arrival < first
            || arrival as usize >= table(root, BSPS, BSP)?.len() / BSP
            || !(base..first).all(|origin| arrivals.contains(&(origin, arrival)))
        {
            return Err(invalid("inconsistent Halo arrival slots"));
        }
        let name = bind_machine(root, plan.doors[i], DOORS[i])?;
        out.push(Door {
            name,
            first,
            arrival,
        });
        base = first;
    }
    Ok(out)
}

fn gate(n: &mut Syntax, tail: usize, names: &[&str], gate: &Gate) -> Result<usize> {
    let (sleep, head) = n.typed_call(21, "sleep_until", 4);
    n.link(tail, sleep);
    let (mut previous, mut test) = (head, None);
    if gate.volumes.len() > 1 {
        let (either, args) = n.typed_call(6, "or", 5);
        n.link(head, either);
        previous = args;
        test = Some(either);
    }
    for &(name, index) in &gate.volumes {
        if names.get(index) != Some(&name) || index > i16::MAX as usize {
            return Err(invalid(format!("missing Halo gate {name}")));
        }
        let volume = checkpoint::volume_test(n, (name, index as u16));
        n.link(previous, volume);
        previous = volume;
    }
    let poll = n.push(7, 7, 9, u32::MAX, gate.interval as u32);
    n.link(test.unwrap_or(previous), poll);
    Ok(sleep)
}

fn active(n: &mut Syntax, tail: usize, first: u32, interval: i16) -> usize {
    let (wait, head) = n.typed_call(21, "sleep_until", 4);
    let (test, args) = n.typed_call(17, ">=", 5);
    let (slot, _) = n.typed_call(510, "structure_bsp_index", 7);
    let first = n.push(7, 7, 9, u32::MAX, first);
    let poll = n.push(7, 7, 9, u32::MAX, interval as u32);
    n.link(tail, wait);
    n.link(head, test);
    n.link(args, slot);
    n.link(slot, first);
    n.link(test, poll);
    wait
}

fn position(n: &mut Syntax, tail: usize, name: &str, d: &Door, open: bool) {
    let (cmd, head) = if open {
        n.typed_call(256, "device_set_position", 4)
    } else {
        n.typed_call(258, "device_set_position_immediate", 4)
    };
    let token = n.token(name);
    let machine = n.push(60, 54, 9, token, d.name);
    let pos = n.push(6, 6, 9, u32::MAX, if open { 1f32.to_bits() } else { 0 });
    n.link(tail, cmd);
    n.link(head, machine);
    n.link(machine, pos);
}

fn summit(n: &mut Syntax, head: usize, p: &Ascent) -> usize {
    let set = checkpoint::objective(n, head, GLOBALS[1], CONTROL, p.control[1], false);
    let (stop, args) = n.typed_call(20, "sleep_forever", 4);
    let name = n.token(SCRIPTS[1]);
    let script = n.push(10, 10, 9, name, 8);
    n.link(set, stop);
    n.link(args, script);
    let lead = delay(n, stop, p.spark[0]);
    let (wait, args) = n.typed_call(21, "sleep_until", 4);
    let name = n.token(SPEAKING);
    let talking = n.push(5, 5, 13, name, SPEAKER_SLOT);
    let interval = n.push(7, 7, 9, u32::MAX, p.speaker.0 as u32);
    let timeout = n.push(8, 8, 9, u32::MAX, p.speaker.1);
    n.link(lead, wait);
    n.link(args, talking);
    n.link(talking, interval);
    n.link(interval, timeout);
    let mut tail = wait;
    for &ticks in &p.spark[1..] {
        tail = delay(n, tail, ticks)
    }
    let saved = save(n, tail);
    // The first statement of ziggurat_top_encounter begins wave one.
    // Only the remaining combat script can write seven. Its placement
    // graph and AI predicates are not linked in this export.
    let start = checkpoint::objective(n, saved, WAVE, WAVE_SLOT, 1, false);
    let (guard, head) = n.typed_call(21, "sleep_until", 4);
    let (eq, args) = n.typed_call(13, "=", 5);
    let name = n.token(WAVE);
    let wave = n.push(7, 7, 13, name, WAVE_SLOT);
    let seven = n.push(7, 7, 9, u32::MAX, 7);
    n.link(start, guard);
    n.link(head, eq);
    n.link(args, wave);
    n.link(wave, seven);
    guard
}

pub(super) fn append(
    n: &mut Syntax,
    scripts: &mut Block,
    globals: &mut Block,
    tail: usize,
    names: &[&str],
    plan: &Ascent,
    doors: &[Door],
) -> Result<()> {
    let [base, path, peak, open, room, management] = SCRIPTS;
    zero_shorts(n, globals, &[WAVE])?;
    let at = globals.bytes.len();
    globals.bytes.resize(at + 0x28, 0);
    name32(globals, at, SPEAKING)?;
    let initial = n.push(5, 5, 9, u32::MAX, 0);
    globals
        .put_u16(at + 0x20, 5)
        .put_u32(at + 0x24, fade::datum(initial));
    let begin = gate(n, tail, names, &plan.dispatch[0])?;
    let entry = fade::wake(n, begin, base, 7);
    let top = gate(n, entry, names, &plan.dispatch[1])?;
    let onward = fade::wake(n, top, peak, 9);
    let (start, head) = n.typed_call(0, "begin", 4);
    let saved = save(n, head);
    let set = checkpoint::objective(n, saved, GLOBALS[1], CONTROL, plan.control[0], false);
    fade::wake(n, set, path, 8);
    let (climb, mut tail) = n.typed_call(0, "begin", 4);
    for (test, checkpoint) in &plan.climb {
        tail = gate(n, tail, names, test)?;
        if *checkpoint {
            tail = save(n, tail)
        }
    }
    let (summit_script, head) = n.typed_call(0, "begin", 4);
    let complete = summit(n, head, plan);
    let mut scripts_out = vec![(base, 1, start), (path, 1, climb), (peak, 1, summit_script)];
    if let Some(first) = doors.first() {
        let (switch, head) = n.typed_call(508, "switch_bsp", 4);
        let slot = n.push(7, 7, 9, u32::MAX, first.arrival);
        n.link(complete, switch);
        n.link(head, slot);
        let live = active(n, switch, first.first, plan.polls[0]);
        let door = fade::wake(n, live, open, 10);
        save(n, door);
        let (vignette, head) = n.typed_call(0, "begin", 4);
        let mut tail = gate(n, head, names, &plan.final_gate)?;
        for &ticks in &plan.door_waits {
            tail = delay(n, tail, ticks)
        }
        position(n, tail, DOORS[0], first, true);
        scripts_out.push((open, 1, vignette));
        if let Some(next) = doors.get(1) {
            let entered = gate(n, onward, names, &plan.dispatch[2])?;
            fade::wake(n, entered, room, 11);
            let (control, head) = n.typed_call(0, "begin", 4);
            let saved = save(n, head);
            let set = checkpoint::objective(n, saved, GLOBALS[1], CONTROL, plan.control[2], false);
            position(n, set, DOORS[1], next, true);
            scripts_out.push((room, 1, control));
            let (retire, head) = n.typed_call(0, "begin", 4);
            let active = active(n, head, next.first, plan.polls[1]);
            position(n, active, DOORS[0], first, false);
            scripts_out.push((management, 0, retire));
        }
    }
    append_scripts(scripts, scripts_out)
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(
    root: &Block,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    program: &Program,
    opening: &CrashSite,
) {
    let plan = ziggurat::ascent(map, mission, program).unwrap();
    assert_eq!(plan.control, [40, 50, 60]);
    assert_eq!(plan.doors, [1320, 1319]);
    assert_eq!(plan.speaker, (5, 60));
    assert_eq!(plan.spark, [60, 15, 15, 15, 15, 15, 90, 120]);
    assert_eq!(plan.door_waits, [30, 15, 10]);
    assert_eq!(plan.polls, [1, 1]);
    assert_eq!(plan.final_gate.volumes, [("ziggurat_final_trig", 11)]);
    assert_eq!(plan.switches[0].prepare[0].volume, 1);
    assert_eq!(plan.switches[0].commit[0].volume, 205);
    assert_eq!(plan.switches[1].prepare[0].volume, 204);
    assert_eq!(plan.switches[1].commit[0].volume, 216);
    // The opening contains the real entrance machine. Link a controlled
    // slot layout independently of composing the destination geometry.
    let mut linked = root.clone();
    let name = bind_machine(&mut linked, plan.doors[0], DOORS[0]).unwrap();
    assert!((name as usize) < MAX_NAMES);
    require_machine(&linked, name as usize, DOORS[0]).unwrap();
    assert!(require_machine(&linked, plan.doors[0], DOORS[0]).is_err());
    let target = [Door {
        name,
        first: 3,
        arrival: 4,
    }];
    link(&mut linked, pitch, program, opening, &plan, &target).unwrap();
    let bytes = crate::tests::disc_halo2_executable();
    verify(&linked, &bytes, false);
    verify(&linked, &bytes, true);
}

#[cfg(test)]
fn verify(root: &Block, bytes: &[u8], shortcut: bool) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
    let scenario = fade::tests::decode(root);
    assert!(scenario.script(SCRIPTS[3]).is_ok());
    assert!(scenario.script(SCRIPTS[4]).is_err());
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 5000;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings
        .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
    vm.bindings.bind(
        510,
        Box::new(|e, _| Ok(Cell::from_short(if e.game_time() < 1175 { 2 } else { 4 }))),
    );
    vm.bindings.bind(
        33,
        Box::new(move |e, call| {
            let tick = e.game_time();
            let enter = match call.arguments[0].short() {
                39 | 208 | 209 | 210 => 75,
                37 | 40 | 211 | 212 | 41 => 145,
                0 | 47 => 240,
                13 if shortcut => i32::MAX,
                13 | 100 => 360,
                5 if shortcut => i32::MAX,
                5 | 219 => 390,
                14 => 420,
                7 => 450,
                218 => 480,
                15 => 510,
                9 => 540,
                35 => {
                    if shortcut {
                        460
                    } else {
                        560
                    }
                }
                11 => {
                    assert!(tick >= 1175);
                    1200
                }
                v => panic!("unexpected ascent trigger {v}"),
            };
            Ok(Cell::from_bool(tick >= enter))
        }),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    let saves = if shortcut { 6 } else { 7 };
    for tick in 0..=1300 {
        host.time = tick;
        // Test fixture only. No game script writes seven in place of AI.
        if tick == 1050 || tick == 1100 {
            assert!(vm.set_global(
                WAVE_SLOT as usize,
                Cell::from_short(if tick == 1050 { 6 } else { 7 })
            ));
        }
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        match tick {
            380 => {
                assert_eq!(vm.global(CONTROL as usize).unwrap().short(), 40);
                assert_eq!(host.counts.get(&588), Some(&4));
            }
            580 => assert_eq!(vm.global(CONTROL as usize).unwrap().short(), 50),
            1020 => {
                assert_eq!(vm.global(WAVE_SLOT as usize).unwrap().short(), 1);
                assert_eq!(host.counts.get(&588), Some(&saves));
            }
            1099 => assert!(!host.counts.contains_key(&508)),
            1150 => {
                assert_eq!(host.counts.get(&508), Some(&1));
                assert_eq!(host.counts.get(&588), Some(&saves));
                assert!(!host.counts.contains_key(&256));
            }
            1245 => assert!(!host.counts.contains_key(&256)),
            _ => {}
        }
        if matches!(tick, 430 | 1020 | 1150) {
            let state = vm.export_state().encode();
            vm.import_state(VmState::decode(&state).unwrap()).unwrap();
        }
    }
    assert_eq!(host.counts.get(&588).copied(), Some(saves + 1));
    assert_eq!(host.counts.get(&256), Some(&1));
    assert_eq!(
        host.log.iter().find(|e| e.index == 508).unwrap().arguments,
        [4]
    );
    assert_eq!(
        host.log.iter().find(|e| e.index == 256).unwrap().arguments[1],
        1f32.to_bits()
    );
}
