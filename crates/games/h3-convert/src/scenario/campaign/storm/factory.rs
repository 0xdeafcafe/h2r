//! Only the first crossing is automatic. The second is armed in two
//! stages by the closer, independently of the middle-door switch.
use super::super::{
    BSP, BSPS, FixupKind, invalid,
    opening_threads::{require_object, table, word},
};
use super::*;
use crate::scenario::{
    CONTROL_PLACEMENT, CONTROLS, DEVICE_GROUP, DEVICE_GROUPS, MACHINE_PLACEMENT, object_type,
    placement,
};
use fade::Syntax;
use lake::*;
use map::scenario_layout::{BlockKind, OBJECT_NAME_STRIDE, OBJECT_NAMES, block as layout};

const GATE: (&str, u32) = (DOOR, 78);
const SWITCH: (&str, u32) = ("lakebed_a_entry_switch", 53);
pub(super) const LAKE_DOOR: (&str, u32) = ("lakebed_a_entry_door", 50);
const ENTRY_SWITCH: (&str, u32) = ("factory_a_entry02_switch", 70);
const MIDDLE_SWITCHES: [(&str, u32); 2] = [
    ("factory_a_middle_switch", 69),
    ("factory_a_middle_switch02", 58),
];

fn devices(root: &Block) -> Result<()> {
    let stride = OBJECT_NAME_STRIDE as usize;
    let names = table(root, OBJECT_NAMES, stride)?;
    let groups = table(root, DEVICE_GROUPS, DEVICE_GROUP)?;
    for (index, name) in [
        (2, "tank_room_a_entry_buttons"),
        (4, "faa_entry_buttons"),
        (5, "faa_exit_buttons"),
        (8, "factory_a_middle_buttons"),
    ] {
        let row = groups
            .chunks_exact(DEVICE_GROUP)
            .nth(index)
            .ok_or_else(|| invalid("missing Factory A group"))?;
        if !row.starts_with(name.as_bytes())
            || row[name.len()] != 0
            || row[0x20..0x24] != [0; 4]
            || row[0x24..0x28] != 1u32.to_le_bytes()
        {
            return Err(invalid(format!("unlinked Factory A group {name}")));
        }
    }
    let machines = layout(BlockKind::Machines).offset;
    // Resolve the compact placement rows by object name. A valid script
    // literal alone says nothing about whether a switch can drive a door.
    for (kind, offset, size, bindings) in [
        (
            object_type::MACHINE,
            machines,
            MACHINE_PLACEMENT,
            &[
                (GATE, 4),
                (("factory_a_entry02", 57), 2),
                (("factory_a_middle", 54), 8),
                (LAKE_DOOR, 5),
            ][..],
        ),
        (
            object_type::CONTROL,
            CONTROLS,
            CONTROL_PLACEMENT,
            &[
                (("factory_a_entry_but_switch", 68), 4),
                (ENTRY_SWITCH, 2),
                (("factory_a_entry02_switch02", 64), 2),
                (MIDDLE_SWITCHES[0], 8),
                (MIDDLE_SWITCHES[1], 8),
                (("factory_a_middle_switch03", 75), 8),
                (("factory_a_middle_switch04", 74), 8),
                (SWITCH, 5),
            ][..],
        ),
    ] {
        let rows = table(root, offset, size)?;
        for &((name, index), group) in bindings {
            let i = index as usize;
            require_object(root, i, name, kind)?;
            let at = usize::from(word(names, i * stride + 0x22));
            let row = rows
                .chunks_exact(size)
                .nth(at)
                .ok_or_else(|| invalid("missing Storm device"))?;
            let flags = word(row, placement::DEVICE_FLAGS);
            if usize::from(word(row, placement::NAME)) != i
                || word(row, placement::POWER_GROUP) != u16::MAX
                || word(row, placement::POSITION_GROUP) != group
                || flags != if index == SWITCH.1 { 2 } else { 0 }
            {
                return Err(invalid(format!("unexpected Factory A wiring for {name}")));
            }
        }
    }
    Ok(())
}

pub(super) fn bind(
    root: &mut Block,
    plan: &LakeEntry,
    steps: &[(&Switch, &Geometry)],
) -> Result<()> {
    let [_, (step, geometry)] = steps else {
        return Err(invalid("expected two Storm crossings"));
    };
    let expected = &plan.switch;
    if (step.from, step.to) != (expected.from, expected.to)
        || step.members != expected.members
        || !geometry
            .members
            .iter()
            .map(|m| &m.source)
            .eq(&expected.members)
        || step.prepare != expected.prepare
        || step.commit != expected.commit
        || table(root, BSPS, BSP)?.len() != 3 * BSP
    {
        return Err(invalid("missing Lake A destination"));
    }
    devices(root)?;
    let names = trigger_names(root)?;
    for (index, name) in [
        (7, ROOM),
        (12, EXIT),
        (144, KILL),
        (151, BACKUP),
        (plan.arrival.volume, ARRIVAL),
        (expected.prepare[0].volume, PREPARE),
        (expected.commit[0].volume, COMMIT),
    ] {
        if names.get(index) != Some(&name) {
            return Err(invalid(format!("missing Storm trigger {name}")));
        }
    }
    // The slot writer derives each landing from the retained member. Keep
    // the intro row. Giving H2 the second automatic row would bypass every
    // scripted gate, including on a restore inside the commit volume.
    let rows = table(root, 0x130, 14)?;
    if rows.len() != 28
        || usize::from(word(rows, 14)) != expected.commit[0].volume
        || word(rows, 16) != 1
        || word(rows, 18) != 2
    {
        return Err(invalid("unexpected Storm automatic landing"));
    }
    let Some(FixupKind::Block { count, child }) = root
        .fixups
        .iter_mut()
        .find(|f| f.offset == 0x130)
        .map(|f| &mut f.kind)
    else {
        return Err(invalid("missing Storm transition rows"));
    };
    *count = 1;
    child.bytes.truncate(14);
    Ok(())
}

pub(super) fn disable_kill(n: &mut Syntax, tail: usize) -> usize {
    let (call, h) = n.typed_call(30, "kill_volume_disable", 4);
    let token = n.token(KILL);
    let v = n.push(13, 13, 9, token, 144);
    n.link(tail, call);
    n.link(h, v);
    call
}

pub(super) fn wait(n: &mut Syntax, tail: usize, test: usize, interval: Option<i16>) -> usize {
    let (gate, head) = n.typed_call(21, "sleep_until", 4);
    n.link(tail, gate);
    n.link(head, test);
    if let Some(ticks) = interval {
        let poll = n.push(7, 7, 9, u32::MAX, ticks as u32);
        n.link(test, poll);
    }
    gate
}

fn volume(n: &mut Syntax, tail: usize, name: &str, id: usize, interval: Option<i16>) -> usize {
    let test = checkpoint::volume_test(n, (name, id as u16));
    wait(n, tail, test, interval)
}

fn device(n: &mut Syntax, (name, id): (&str, u32)) -> usize {
    let token = n.token(name);
    n.push(60, 54, 9, token, id)
}

fn position(n: &mut Syntax, target: (&str, u32), closed: bool) -> usize {
    let (test, args) = if closed {
        n.typed_call(18, "<=", 5)
    } else {
        n.typed_call(15, ">", 5)
    };
    let (get, head) = n.typed_call(257, "device_get_position", 6);
    let arg = device(n, target);
    let zero = n.push(6, 6, 9, u32::MAX, 0);
    n.link(args, get);
    n.link(head, arg);
    n.link(get, zero);
    test
}

pub(super) fn set(
    n: &mut Syntax,
    tail: usize,
    target: (&str, u32),
    power: bool,
    value: f32,
) -> usize {
    let (call, h) = if power {
        n.typed_call(254, "device_set_power", 4)
    } else {
        n.typed_call(256, "device_set_position", 4)
    };
    let arg = device(n, target);
    let number = n.push(6, 6, 9, u32::MAX, value.to_bits());
    n.link(tail, call);
    n.link(h, arg);
    n.link(arg, number);
    call
}

fn player(n: &mut Syntax, i: u32) -> usize {
    let (get, list) = n.typed_call(37, "list_get", 50);
    let (players, _) = n.typed_call(28, "players", 31);
    let index = n.push(7, 7, 9, u32::MAX, i);
    n.link(list, players);
    n.link(players, index);
    get
}

fn backup(n: &mut Syntax, mut tail: usize) -> usize {
    for i in 0..4 {
        let (branch, head) = n.typed_call(2, "if", 4);
        let (both, h) = n.typed_call(5, "and", 5);
        let (exists, left) = n.typed_call(15, ">", 5);
        let (count, list) = n.typed_call(38, "list_count", 7);
        let (players, _) = n.typed_call(28, "players", 31);
        let index = n.push(7, 7, 9, u32::MAX, i);
        n.link(tail, branch);
        n.link(head, both);
        n.link(h, exists);
        n.link(left, count);
        n.link(list, players);
        n.link(count, index);
        let (test, args) = n.typed_call(32, "volume_test_object", 5);
        let token = n.token(BACKUP);
        let v = n.push(13, 13, 9, token, 151);
        let who = player(n, i);
        n.link(exists, test);
        n.link(args, v);
        n.link(v, who);
        let (move_player, obj) = n.typed_call(105, "object_teleport", 4);
        let selected = player(n, i);
        let name = n.token(&format!("faa_coop_teleport_player{i}"));
        let flag = n.push(14, 14, 9, name, 80 + i);
        n.link(both, move_player);
        n.link(obj, selected);
        n.link(selected, flag);
        tail = branch;
    }
    tail
}

fn closer(n: &mut Syntax, p: &LakeEntry) -> usize {
    let (thread, head) = n.typed_call(0, "begin", 4);
    let grace = delay(n, head, p.grace);
    let clear = volume(n, grace, EXIT, 12, None);
    let (unlock, h) = n.typed_call(265, "device_group_change_only_once_more_set", 4);
    let name = n.token("faa_entry_buttons");
    let group = n.push(18, 18, 9, name, p.group);
    let off = n.push(5, 5, 9, u32::MAX, 0);
    n.link(clear, unlock);
    n.link(h, group);
    n.link(group, off);
    let close = set(n, unlock, GATE, false, 0.);
    let shut = position(n, GATE, true);
    let closed = wait(n, close, shut, Some(p.closed_poll));
    let together = backup(n, closed);
    // H2 has no transient H3 zone index (-1). Only the armed prepare
    // box can begin that phase. Its timer survives saves in this thread.
    let prepare = volume(
        n,
        together,
        PREPARE,
        p.switch.prepare[0].volume,
        Some(p.prepare_poll),
    );
    let ready = delay(n, prepare, p.loading);
    let power = set(n, ready, SWITCH, true, 1.);
    let commit = volume(n, power, COMMIT, p.switch.commit[0].volume, Some(1));
    let (switch, h) = n.typed_call(508, "switch_bsp", 4);
    let slot = n.push(7, 7, 9, u32::MAX, 2);
    n.link(commit, switch);
    n.link(h, slot);
    thread
}

pub(super) fn threads(
    n: &mut Syntax,
    opened: usize,
    dispatch: usize,
    p: &LakeEntry,
    scene: Option<&combat::Combat<'_>>,
) -> Vec<(&'static str, u16, usize)> {
    let opened = if let Some(scene) = scene {
        scene.infantry(n, opened)
    } else {
        opened
    };
    let enter = if let Some(scene) = scene {
        let (either, args) = n.typed_call(6, "or", 5);
        let inside = checkpoint::volume_test(n, (ROOM, 7));
        let gunner = scene.gunner(n);
        n.link(args, inside);
        n.link(inside, gunner);
        wait(n, opened, either, None)
    } else {
        volume(n, opened, ROOM, 7, None)
    };
    let enter = if let Some(scene) = scene {
        let drive = scene.drive(n, enter);
        fade::wake(n, drive, combat::SAVE, 7)
    } else {
        enter
    };
    let started = fade::wake(n, enter, CLOSER, 4);
    fade::wake(n, started, MIDDLE, 5);
    let (middle, head) = n.typed_call(0, "begin", 4);
    let (either, h) = n.typed_call(6, "or", 5);
    let left = position(n, MIDDLE_SWITCHES[0], false);
    let right = position(n, MIDDLE_SWITCHES[1], false);
    n.link(h, left);
    n.link(left, right);
    let pressed = wait(n, head, either, None);
    set(n, pressed, ENTRY_SWITCH, false, 1.);

    let (is_lake, eq) = n.typed_call(13, "=", 5);
    let (current, _) = n.typed_call(510, "structure_bsp_index", 7);
    let slot = n.push(7, 7, 9, u32::MAX, 2);
    n.link(eq, current);
    n.link(current, slot);
    let active = wait(n, dispatch, is_lake, Some(p.dispatch_poll));
    fade::wake(n, active, LAKE, 6);
    let (lake, head) = n.typed_call(0, "begin", 4);
    let arrival = volume(n, head, ARRIVAL, p.arrival.volume, Some(p.arrival.interval));
    let open = position(n, LAKE_DOOR, false);
    let opened = wait(n, arrival, open, Some(p.lake_poll));
    let mut scripts = vec![
        (CLOSER, 1, closer(n, p)),
        (MIDDLE, 1, middle),
        (LAKE, 1, lake),
    ];
    if let Some(scene) = scene {
        scene.lake(n, opened);
        scripts.push((combat::SAVE, 1, scene.checkpoint(n)));
        let (closer, h) = n.typed_call(0, "begin", 4);
        let gate = volume(n, h, combat::CHECK, 51, None);
        let (unlock, args) = n.typed_call(265, "device_group_change_only_once_more_set", 4);
        let name = n.token("factory_a_middle_buttons");
        let group = n.push(18, 18, 9, name, scene.middle_group());
        let off = n.push(5, 5, 9, u32::MAX, 0);
        n.link(gate, unlock);
        n.link(args, group);
        n.link(group, off);
        set(n, unlock, ("factory_a_middle02", 76), false, 0.);
        scripts.push((combat::CLOSE, 1, closer));
        scripts.extend(scene.navigation(n));
    }
    scripts
}

#[cfg(test)]
pub(super) fn verify(root: &Block, bytes: &[u8], players: Option<i16>) {
    use hs::vm::mock::{Policy, RecordingEngine};
    use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

    let scenario = fade::tests::decode(root);
    assert_eq!(
        scenario.scripts().len(),
        if players.is_some() { 23 } else { 7 }
    );
    let count = players.unwrap_or(4);
    let aboard = players.is_some();
    let failed = players == Some(1);
    for name in [MIDDLE, CLOSER, LAKE] {
        assert_eq!(scenario.script(name).unwrap().kind(), 1);
    }
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Truthy);
    host.keep = 10000;
    let bind = |vm: &mut Vm<'_>| {
        vm.bindings
            .bind(38, Box::new(move |_, _| Ok(Cell::from_short(count))));
        vm.bindings.bind(
            37,
            Box::new(|_, c| Ok(Cell(1 + c.arguments[1].short() as u32))),
        );
        vm.bindings.bind(
            222,
            Box::new(move |e, c| {
                Ok(Cell::from_bool(
                    aboard && c.arguments[0].0 == count as u32 && e.game_time() < 175,
                ))
            }),
        );
        vm.bindings.bind(
            334,
            Box::new(move |_, c| {
                let slot = c.arguments[0].short();
                if slot == 9 {
                    return Ok(Cell::from_short(2));
                }
                assert!((5..=8).contains(&slot));
                Ok(Cell::from_short(if failed && slot == 8 { 0 } else { 1 }))
            }),
        );
        vm.bindings.bind(
            326,
            Box::new(|e, c| {
                if c.arguments[0].0 & 0x8000_0000 != 0 {
                    return Ok(Cell::from_short(i16::from(c.arguments[0].0 != 0xc3e7_03e7)));
                }
                let slot = c.arguments[0].short();
                if slot == 9 {
                    return Ok(Cell::from_short(2));
                }
                assert!((5..=8).contains(&slot));
                Ok(Cell::from_short(if slot == 8 && e.game_time() < 1060 {
                    1
                } else {
                    0
                }))
            }),
        );
        // Keep both members alive. Either may stay mounted after the
        // other dismounts. An unmounted crew never arms the checkpoint.
        vm.bindings.bind(
            285,
            Box::new(|_, c| {
                let actor = c.arguments[0].0;
                assert!(matches!(actor, 0xc009_0000 | 0xc009_0001));
                Ok(Cell(100 + (actor & 1)))
            }),
        );
        vm.bindings.bind(
            339,
            Box::new(move |e, c| {
                let actor = c.arguments[0].0;
                assert!(matches!(actor, 0xc009_0000 | 0xc009_0001));
                let member = actor & 1;
                let until = match (count, member) {
                    (1, 1) => i32::MAX,
                    (4, _) => 0,
                    (2, 1) | (3, 0) => 1530,
                    _ => 1470,
                };
                Ok(if e.game_time() < until {
                    Cell(42 + member)
                } else {
                    Cell::NONE
                })
            }),
        );
        vm.bindings.bind(
            224,
            Box::new(|_, c| {
                let vehicle = c.arguments[0].0;
                let unit = c.arguments[2].0;
                Ok(Cell::from_bool(vehicle != u32::MAX && vehicle + 58 == unit))
            }),
        );
        vm.bindings.bind(
            340,
            Box::new(|_, c| {
                let slot = c.arguments[0].0;
                assert!(matches!(slot, 0xc000_0000 | 0xc001_0000 | 0xc002_0000));
                Ok(Cell(42 + ((slot >> 16) & 3)))
            }),
        );
        vm.bindings.bind(
            237,
            Box::new(move |_, c| {
                let hog = c.arguments[0].0;
                assert!((42..=44).contains(&hog));
                Ok(if count == 4 && hog == 44 {
                    Cell::NONE
                } else {
                    Cell(hog + 100)
                })
            }),
        );
        vm.bindings.bind(
            335,
            Box::new(|_, c| {
                let unit = c.arguments[0].0;
                Ok(Cell(if unit == u32::MAX {
                    0xc3e7_03e7
                } else {
                    0x8000_0000 | unit
                }))
            }),
        );
        vm.bindings.bind(
            223,
            Box::new(move |e, c| {
                assert_eq!(c.arguments[0].0, 42);
                Ok(Cell::from_bool(count == 2 && e.game_time() >= 240))
            }),
        );
        vm.bindings.bind(
            510,
            Box::new(|e, _| {
                Ok(Cell::from_short(match e.game_time() {
                    0..=139 => 0,
                    140..=1259 => 1,
                    _ => 2,
                }))
            }),
        );
        // After a closing command the device still reports an open door
        // until tick 730. The middle switches can fire independently.
        vm.bindings.bind(
            257,
            Box::new(|e, _| {
                Ok(Cell::from_real(
                    if (180..730).contains(&e.game_time()) || e.game_time() >= 1340 {
                        1.
                    } else {
                        0.
                    },
                ))
            }),
        );
        vm.bindings.bind(
            32,
            Box::new(|e, c| {
                match c.arguments[0].short() {
                    0 => {
                        assert_eq!(c.arguments[1].0, 42);
                        return Ok(Cell::from_bool(e.game_time() >= 60));
                    }
                    2 => {
                        assert!(matches!(c.arguments[1].0, 43 | 44));
                        return Ok(Cell::from_bool(e.game_time() >= 85));
                    }
                    _ => {}
                }
                assert!(e.game_time() >= 730);
                assert_eq!(c.arguments[0].short(), 151);
                Ok(Cell::from_bool(c.arguments[1].0 == 3))
            }),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, c| {
                let tick = e.game_time();
                let inside = match c.arguments[0].short() {
                    5 => tick >= 140,
                    7 => {
                        assert!(tick >= 180);
                        // Two players: the vehicle arm alone must wake
                        // the closer, which still waits for the exit.
                        count != 2 && tick >= 240
                    }
                    12 => {
                        assert!(tick >= 570);
                        tick >= 630
                    }
                    134 => {
                        assert!(tick >= 730);
                        tick >= 820
                    }
                    121 => {
                        assert!(tick >= 1120);
                        tick >= 1210
                    }
                    15 => {
                        assert!(tick >= 1260);
                        tick >= 1290
                    }
                    51 => {
                        assert!(tick >= 1343);
                        tick >= 1400
                    }
                    67 => {
                        assert!(matches!(count, 2 | 3) && tick >= 1530);
                        tick < 1640
                    }
                    v => panic!("unexpected Storm volume {v}"),
                };
                Ok(Cell::from_bool(inside))
            }),
        );
    };
    let mut vm = Vm::new(&scenario, &catalog, &image);
    bind(&mut vm);
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=1840 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick == 990 {
            assert!(!host.counts.contains_key(&254));
            assert!(!host.counts.contains_key(&508));
        }
        if matches!(tick, 990 | 1500 | 1680) {
            let state = vm.export_state().encode();
            vm = Vm::new(&scenario, &catalog, &image);
            vm.import_state(VmState::decode(&state).unwrap()).unwrap();
            bind(&mut vm);
        }
    }
    if players.is_some() {
        // Run the generated command bodies on real VM command threads.
        // The mock host records orders, it does not simulate pathfinding.
        let mut commands = RecordingEngine::new(Policy::Truthy);
        commands.keep = 500;
        for id in [10, 11, 12] {
            let t = vm
                .create_command_thread(&mut commands, id)
                .unwrap()
                .unwrap();
            assert_eq!(vm.run_command_thread(&mut commands, t), Some(Pass::Done));
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            vm.stop_thread(t);
        }
        let moves = commands
            .log
            .iter()
            .filter(|c| c.index == 384)
            .map(|c| c.arguments[0])
            .collect::<Vec<_>>();
        assert_eq!(moves, [0x10000, 0x10001, 0x10002, 0x10003]);
        let exits = commands
            .log
            .iter()
            .filter(|c| c.index == 233)
            .map(|c| (c.arguments[0], c.arguments[1]))
            .collect::<Vec<_>>();
        assert_eq!(exits, [(42, 0x20000), (43, u32::MAX), (44, u32::MAX)]);
    }
    let calls = |id| {
        host.log
            .iter()
            .filter(move |c| c.index == id)
            .collect::<Vec<_>>()
    };
    assert_eq!(calls(30)[0].arguments[0] as u16, 144);
    let writes = calls(256);
    let cleared = matches!(players, Some(2 | 3));
    assert_eq!(
        writes.len(),
        if players.is_some() {
            3 + usize::from(cleared)
        } else {
            2
        }
    );
    assert!(writes[0].tick >= 240 && writes[0].tick < 570);
    assert_eq!(writes[0].arguments[1], 1f32.to_bits());
    assert!((630..730).contains(&writes[1].tick));
    assert_eq!(writes[1].arguments[1], 0);
    assert_eq!(calls(265)[0].tick, writes[1].tick);
    if count >= 3 {
        assert_eq!(calls(105).len(), 1);
        assert_eq!(calls(105)[0].arguments, [3, 82]);
    } else {
        assert!(calls(105).is_empty());
    }
    if players.is_some() {
        let placed = calls(290);
        assert_eq!(
            placed.iter().map(|e| e.arguments[0]).collect::<Vec<_>>(),
            [0, 1, 2, 3, 5, 6, 7, 8, 9, 10, 11, 12, 13]
        );
        let loads = calls(232);
        assert_eq!(loads.len(), if count == 4 { 10 } else { 9 });
        assert_eq!(&loads[0].arguments[..2], &[42, 0x20000]);
        assert_eq!(loads[0].tick, calls(291)[0].tick + 1);
        if count == 4 {
            assert_eq!(&loads[3].arguments[..2], &[42, 0x10002]);
        }
        let unloading = calls(233);
        assert_eq!(unloading.len(), 2);
        assert_eq!(unloading[0].arguments, [44, u32::MAX]);
        assert_eq!(unloading[1].arguments, [43, u32::MAX]);
        assert!(unloading[0].tick >= 175);
        assert!((10..=40).contains(&(unloading[1].tick - unloading[0].tick)));
        assert_eq!(calls(342).len(), 2);
        let orders = calls(365);
        assert!(orders.iter().all(|c| c.arguments[0] != 0xc3e7_03e7));
        assert_eq!(
            orders.iter().filter(|c| c.arguments[1] == 9).count(),
            if count == 4 { 2 } else { 3 }
        );
        for (order, tick) in [(10, 60), (11, 85), (13, 150), (14, 250)] {
            let events = orders
                .iter()
                .filter(|c| c.arguments[1] == order)
                .collect::<Vec<_>>();
            assert_eq!(events.len(), 1);
            assert!(events[0].tick >= tick);
        }
        assert_eq!(orders.iter().any(|c| c.arguments[1] == 12), count != 4);
        assert_eq!(calls(291).len(), 1);
        assert_eq!(calls(291)[0].arguments, [4, 7 - count as u32]);
        assert!(placed[4].tick >= 180 && placed[7].tick < 240);
        assert!(placed[8].tick >= 1340);
        assert_eq!(placed[9].tick, placed[8].tick + 1);
        assert_eq!(placed[10].tick, placed[9].tick + 1);
        assert_eq!(placed[11].tick, placed[10].tick + 1);
        assert_eq!(placed[12].tick, placed[11].tick);
        assert!(writes[2].tick >= 1400);
        assert_eq!(writes[2].arguments[1], 0);
        let saves = calls(588);
        let opening = if failed { 4 } else { 5 };
        assert_eq!(saves.len(), opening + usize::from(cleared));
        assert_eq!(saves[opening - 1].tick, placed[11].tick);
        if cleared {
            assert!((1640..1680).contains(&writes[3].tick));
            assert_eq!(writes[3].arguments[1], 0);
            assert_eq!(saves[opening].tick, writes[3].tick + 90);
        }
        assert_eq!(
            saves
                .iter()
                .filter(|s| (1060..1110).contains(&s.tick))
                .count(),
            usize::from(!failed)
        );
    }
    assert_eq!(calls(254).len(), 1);
    assert!((1120..1130).contains(&calls(254)[0].tick));
    assert_eq!(calls(254)[0].arguments[1], 1f32.to_bits());
    assert_eq!(calls(508).len(), 1);
    assert_eq!(calls(508)[0].tick, 1210);
    assert_eq!(calls(508)[0].arguments, [2]);
}
