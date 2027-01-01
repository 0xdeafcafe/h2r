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

pub(super) const WAVE_SLOT: u32 = 4;
const SPEAKER_SLOT: u32 = 5;
/// The original's table: a door bound inside it is found at either size
/// (`H2_POOLS`).
const MAX_NAMES: usize = map::limits::Limits::RETAIL.object_names;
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
pub(super) fn bind_machine(root: &mut Block, index: usize, name: &str) -> Result<u32> {
    // Scheduling actors relinks the script graph on the converted scenario.
    // The original conversion already moved this name into the Xbox table.
    if index >= MAX_NAMES && require_machine(root, index, name).is_err() {
        let names = table(root, OBJECT_NAMES, STRIDE)?;
        let mut rows = names
            .chunks_exact(STRIDE)
            .take(MAX_NAMES)
            .enumerate()
            .filter(|(_, row)| row.starts_with(name.as_bytes()) && row[name.len()] == 0);
        if let (Some((i, _)), None) = (rows.next(), rows.next()) {
            require_machine(root, i, name)?;
            return Ok(i as u32);
        }
    }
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

fn position(n: &mut Syntax, tail: usize, name: &str, d: &Door, open: bool) -> usize {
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
    cmd
}

fn summit(n: &mut Syntax, head: usize, p: &Ascent) -> (usize, usize) {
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
    let (guard, head) = n.typed_call(21, "sleep_until", 4);
    let (eq, args) = n.typed_call(13, "=", 5);
    let name = n.token(WAVE);
    let wave = n.push(7, 7, 13, name, WAVE_SLOT);
    let seven = n.push(7, 7, 9, u32::MAX, 7);
    n.link(head, eq);
    n.link(args, wave);
    n.link(wave, seven);
    (saved, guard)
}

pub(super) fn append(
    n: &mut Syntax,
    scripts: &mut Block,
    globals: &mut Block,
    tail: usize,
    names: &[&str],
    plan: &Ascent,
    doors: &[Door],
    combat: Option<combat::Encounter<'_>>,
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
    let (saved, complete) = summit(n, head, plan);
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
            let encounter = combat.as_ref().and_then(|c| c.room.as_ref());
            // The trigger overlaps the commit volume. Never teleport the
            // players or create the carrier while the old geometry is live.
            let ready = if encounter.is_some() {
                active(n, head, next.first, 1)
            } else {
                head
            };
            let saved = save(n, ready);
            let set = checkpoint::objective(n, saved, GLOBALS[1], CONTROL, plan.control[2], false);
            let opened = position(n, set, DOORS[1], next, true);
            scripts_out.push((room, 1, control));
            let (retire, head) = n.typed_call(0, "begin", 4);
            let active = active(n, head, next.first, plan.polls[1]);
            position(n, active, DOORS[0], first, false);
            scripts_out.push((management, 0, retire));
            if let Some(scene) = encounter {
                let index = scripts.bytes.len() / 0x28 + scripts_out.len();
                let roots = scene.emit(n, opened, next.name, index as u32, names)?;
                for (name, root) in control::THREADS_OUT.into_iter().zip(roots) {
                    scripts_out.push((name, 1, root));
                }
            }
        }
    }
    let tail = if let Some(encounter) = combat {
        let slot = scripts.bytes.len() / 0x28 + scripts_out.len();
        let script = encounter.emit(n, names)?;
        scripts_out.push((combat::NAME, 1, script));
        let wake = fade::wake(n, saved, combat::NAME, slot as u32);
        encounter.enable(n, wake, names)?
    } else {
        saved
    };
    n.link(tail, complete);
    append_scripts(scripts, scripts_out)
}

#[cfg(test)]
pub(super) fn check<R: Read + Seek>(
    converted: &super::super::Converted,
    map: &H3Map<R>,
    mission: &Mission,
    insertion: &super::super::Opening,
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
    use super::super::squads;
    use h3_map::campaign::squads::read_summit;
    let summit = read_summit(map, mission, insertion).unwrap();
    assert_eq!(summit.actors.squads.len(), 45);
    assert_eq!(summit.disable, [247, 248]);
    assert_eq!(summit.losses.len(), 8);
    let room = h3_map::campaign::squads::ControlRoom::read(map, mission, program).unwrap();
    let actors = squads::merge(&summit.actors, &room.actors).unwrap();
    let arbiter = &actors.squads[47];
    assert_eq!(arbiter.name, "arbiter_trench");
    assert_eq!(arbiter.condition, h3_map::campaign::squads::Condition::Solo);
    let starts = &arbiter.fireteams[0].starts;
    assert_eq!(starts.len(), 1);
    assert_eq!((starts[0].index, starts[0].bsp, starts[0].name.as_str()), (1, 3, "actor"));
    assert_eq!(actors.squads[48].name, "343_spark_combat");
    let mut destination = converted.clone();
    let keys = squads::required(&actors).unwrap();
    let rows = squads::write_summit(&mut destination, &actors, &keys).unwrap();
    assert_eq!(rows.squads[&96], 47);
    assert_eq!(rows.squads[&218], 48);
    let keys = squads::required(&summit.actors).unwrap();
    let mut candidate = converted.clone();
    let before = candidate.root.clone();
    assert!(
        schedule_summit(
            &mut candidate,
            map,
            mission,
            insertion,
            &[],
            &[],
            &Default::default()
        )
        .is_err()
    );
    assert_eq!(candidate.root, before);
    let rows = squads::write_summit(&mut candidate, &summit.actors, &keys).unwrap();
    assert_eq!(rows.groups[&1], 1);
    assert_eq!(rows.groups[&0], 0);
    assert_eq!(rows.placements.len(), 45);
    for &(_, s) in &rows.placements {
        let starts = &s.fireteams[0].starts;
        if s.name.starts_with("ziggurat_finale_") {
            assert!((10..=16).contains(&starts.len()));
            assert!(starts.iter().all(|x| x.bsp == 2));
        } else {
            assert_eq!(starts.len(), 1)
        }
    }
    let mut linked = candidate.root;
    let name = bind_machine(&mut linked, plan.doors[0], DOORS[0]).unwrap();
    assert!((name as usize) < MAX_NAMES);
    require_machine(&linked, name as usize, DOORS[0]).unwrap();
    assert!(require_machine(&linked, plan.doors[0], DOORS[0]).is_err());
    let target = [Door {
        name,
        first: 3,
        arrival: 4,
    }];
    assert_eq!(
        bind_machine(&mut linked, plan.doors[0], DOORS[0]).unwrap(),
        name
    );
    let encounter = combat::Encounter {
        plan: &summit,
        rows,
        room: None,
    };
    link(
        &mut linked,
        insertion.script_pitch,
        program,
        opening,
        &plan,
        &target,
        Some(encounter),
    )
    .unwrap();
    let bytes = crate::tests::disc_halo2_executable();
    verify(&linked, &bytes, false);
    verify(&linked, &bytes, true);

    // A tempting substitution for the live operand is the boss that
    // was just destroyed. That is a different Monitor and a different row.
    let mut wrong = summit.program;
    let wait = &mut wrong.scripts[166].root.args[44];
    let count = &mut wait.args[0].args[0].args[1].args[0];
    count.args[0].kind = h3_map::campaign::scripts::Kind::Literal(0x2000_0104);
    assert!(h3_map::campaign::squads::ControlRoom::read(map, mission, &wrong).is_err());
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
    host.keep = 15000;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings
        .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
    vm.bindings.bind(
        510,
        Box::new(|e, _| Ok(Cell::from_short(if e.game_time() < 6800 { 2 } else { 4 }))),
    );
    vm.bindings.bind(
        469,
        Box::new(move |_, _| Ok(Cell::from_short(if shortcut { 2 } else { 1 }))),
    );
    vm.bindings.bind(
        330,
        Box::new(move |e, call| {
            let reference = call.arguments[0].0;
            let count = match reference {
                0..=44 => 0,
                0x4000_0001 => 5, // forces each <5 wait to reach its 300 tick timeout
                0x4000_0002..=0x4000_0004 => i16::from(shortcut || e.game_time() < 4100),
                _ => panic!("unexpected combat guard {reference:#x}"),
            };
            Ok(Cell::from_short(count))
        }),
    );
    vm.bindings.bind(
        326,
        Box::new(|e, call| {
            assert_eq!(call.arguments[0].0, 0x4000_0000);
            Ok(Cell::from_short(i16::from(e.game_time() < 4450)))
        }),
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
                    assert!(tick >= 6800);
                    6900
                }
                v => panic!("unexpected ascent trigger {v}"),
            };
            Ok(Cell::from_bool(tick >= enter))
        }),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    let saves = if shortcut { 6 } else { 7 };
    for tick in 0..=7010 {
        host.time = tick;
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
            3550 | 4449 => {
                assert_eq!(vm.global(WAVE_SLOT as usize).unwrap().short(), 2);
                assert!(!host.counts.contains_key(&296));
                assert!(!host.counts.contains_key(&508));
            }
            6700 => {
                assert_eq!(vm.global(WAVE_SLOT as usize).unwrap().short(), 7);
                assert_eq!(host.counts.get(&296), Some(&1));
                assert_eq!(host.counts.get(&508), Some(&1));
                assert_eq!(host.counts.get(&588), Some(&(saves + 2)));
                assert!(!host.counts.contains_key(&256));
            }
            6945 => assert!(!host.counts.contains_key(&256)),
            _ => {}
        }
        if matches!(tick, 430 | 1020 | 1600 | 3550 | 6700) {
            let state = vm.export_state().encode();
            vm.import_state(VmState::decode(&state).unwrap()).unwrap();
        }
    }
    assert_eq!(host.counts.get(&588).copied(), Some(saves + 3));
    assert_eq!(
        host.counts.get(&290),
        Some(&(if shortcut { 35 } else { 26 }))
    );
    assert_eq!(host.counts.get(&291), Some(&15));
    let calls = |op| {
        host.log
            .iter()
            .filter(move |c| c.index == op)
            .map(|c| (c.tick, c.arguments[0]))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        calls(30).into_iter().map(|c| c.1).collect::<Vec<_>>(),
        [247, 248]
    );
    let enabled = calls(29);
    assert_eq!(enabled.iter().map(|c| c.1).collect::<Vec<_>>(), [247, 248]);
    let cleanup = calls(296)[0];
    assert_eq!(cleanup.1, 0x4000_0001);
    if shortcut {
        assert_eq!(cleanup.0 - enabled[1].0, 1800);
    } else {
        assert!((4450..=4510).contains(&cleanup.0));
    }
    let places = calls(290);
    for pair in places[..13].windows(2) {
        assert!((16..=46).contains(&(pair[1].0 - pair[0].0)));
    }
    assert!(places[13].0 - places[12].0 >= 600);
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
