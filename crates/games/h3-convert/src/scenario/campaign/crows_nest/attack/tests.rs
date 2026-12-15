use super::*;

pub(in super::super) fn check<R: Read + Seek>(
    converted: &Converted,
    map: &H3Map<R>,
    mission: &Mission,
    pitch: i16,
    plan: &CommandCenter,
) {
    use crate::scenario::campaign::opening_threads::word;
    use hs::vm::{
        Cell, Pass, Vm, VmImage,
        mock::{Policy, RecordingEngine},
    };
    let mut program = Program::read(&mission.scenario.root).unwrap();
    for (name, a, b) in [
        (ATTACK, 22, 23),
        (ATTACK, 32, 33),
        (ATTACK, 34, 35),
        (ATTACK, 37, 41),
        (PATH[3], 8, 9),
        (PATH[3], 17, 18),
        (PATH[4], 10, 12),
        (PATH[4], 21, 22),
        (PATH[0], 4, 5),
        (PATH[1], 9, 10),
        (PATH[2], 8, 10),
        (PATH[2], 15, 17),
        ("ai_dump_via_phantom", 2, 3),
    ] {
        let i = program.scripts.iter().position(|s| s.name == name).unwrap();
        program.scripts[i].root.args.swap(a, b);
        assert!(
            source::read(map, mission, &program, &plan.hangar).is_err(),
            "{name} accepted {a} and {b} out of order"
        );
        program.scripts[i].root.args.swap(a, b);
    }
    let read = || source::read(map, mission, &program, &plan.hangar).unwrap();
    let src = read();
    assert_eq!(src.actors.squads.len(), 20);
    assert_eq!(plan.hangar.return_path.switch.members, plan.switch.members);
    let incoming = &src.actors.squads[10..];
    assert!(incoming.iter().map(|s| s.index).eq(RIDERS.map(|r| r.0)));
    assert!(
        incoming[3..5]
            .iter()
            .all(|s| s.condition == h3_map::campaign::squads::Condition::NormalOrLower)
    );
    assert!(
        incoming[5..]
            .iter()
            .all(|s| s.condition == h3_map::campaign::squads::Condition::HeroicOrHigher)
    );
    assert_eq!(src.points.each_ref().map(|v| v.len()), [5, 5]);
    let mut keys = squads::required(&src.actors).unwrap();
    let key = crate::structure::key(Game::Halo3.prefix(), FourCC(*b"vehi"), UNIT);
    assert!(keys.remove(&key));
    let mut dst = converted.clone();
    assert!(bind(&mut dst, src, &keys).is_err());
    assert!(
        !dst.root
            .fixups
            .iter()
            .any(|f| matches!(f.offset, 0x160 | 0x228))
    );
    keys.insert(key);
    let bound = bind(&mut dst, read(), &keys).unwrap();
    assert_eq!(bound.ships, [5, 6, 7, 8, 9]);
    let rows = table(&dst.root, 0x160, 0x74).unwrap();
    assert_eq!(rows.len(), 26 * 0x74);
    let at = |i: usize, off| word(rows, i * 0x74 + off);
    for (i, counts) in [
        (10, (1, 3)),
        (13, (1, 3)),
        (15, (3, 1)),
        (17, (1, 2)),
        (19, (3, 1)),
        (23, (1, 3)),
    ] {
        assert_eq!((at(i, 0x2c), at(i + 1, 0x2c)), counts);
        assert_ne!(at(i, 0x36), at(i + 1, 0x36));
        assert_eq!(at(i, 0x26), at(i + 1, 0x26));
    }
    assert_ne!(at(10, 0x26), at(13, 0x26));
    assert_eq!((at(23, 0x30), at(24, 0x30)), (2, 0));
    assert_ne!(bound.assault, bound.reinforcements);
    assert_ne!(bound.covenant, bound.reinforcements);
    let masks = table(&dst.root, 0x228, 8).unwrap();
    assert!(
        masks
            .chunks_exact(8)
            .map(|m| word(m, 4))
            .eq([240, 16, 32, 64, 128])
    );
    link(
        &mut dst.root,
        &program,
        pitch,
        plan,
        Reach::Hangar,
        Some(&bound),
    )
    .unwrap();
    let s = fade::tests::decode(&dst.root);
    let bytes = crate::tests::disc_halo2_executable();
    let exe = xbe::Xbe::parse(&bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&s).unwrap();
    assert_eq!(s.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(s.unrunnable(&catalog).unwrap().is_empty());
    assert_eq!(s.scripts().len(), 17);
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    // The mock owns only the environment. It services commands actually
    // dispatched by 371 and never writes either readiness flag.
    for (difficulty, casualties, advance, release) in [
        (1, false, false, false), // assault can hold indefinitely
        (1, true, false, false),  // released by casualties, reinforcements still at six
        (0, false, true, true),
        (1, true, true, true),
        (2, true, false, true),
        (3, false, true, true),
    ] {
        let mut host = RecordingEngine::new(Policy::Truthy);
        host.keep = 32000;
        // The VM resolves a device name before dispatching device_set_position.
        // Give this door an identity distinct from both its name and other objects.
        const HANGAR_DOOR: u32 = 0xfeed_0151;
        host.named_objects.insert(plan.hangar.door as i16, HANGAR_DOOR);
        let mut vm = Vm::new(&s, &catalog, &image);
        vm.bindings.bind(
            510,
            Box::new(|e, _| Ok(Cell::from_short(if e.game_time() < 350 { 1 } else { 2 }))),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, c| {
                Ok(Cell::from_bool(match c.arguments[0].short() {
                    3 => e.game_time() >= 400,
                    95 | 142 => advance && e.game_time() >= 600,
                    10 => e.game_time() >= 2500,
                    205 => e.game_time() >= 2540,
                    196 => e.game_time() >= 2600,
                    94 => e.game_time() >= 2650,
                    _ => true,
                }))
            }),
        );
        let (assault, reinforcements, covenant) =
            (bound.assault, bound.reinforcements, bound.covenant);
        vm.bindings
            .bind(469, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
        vm.bindings.bind(
            326,
            Box::new(move |e, c| {
                let t = e.game_time();
                let alive = match c.arguments[0].0 {
                    id if id == assault => {
                        if casualties && t >= 600 {
                            0
                        } else {
                            1
                        }
                    }
                    id if id == reinforcements => {
                        if release && t >= 1100 {
                            5
                        } else {
                            6
                        }
                    }
                    id if id == covenant => match t {
                        ..=1450 => 3, // count alone cannot skip the departure signal
                        1451..=1699 => 4,
                        1700..=2399 => 1,
                        _ => 0,
                    },
                    id => panic!("unexpected living-count group {id:#x}"),
                };
                Ok(Cell::from_short(alive))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut active = [None; 5];
        let mut sent = 0;
        for tick in 0..=2750 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            while sent < host.counts.get(&365).copied().unwrap_or(0) as usize {
                let c = host
                    .log
                    .iter()
                    .filter(|c| c.index == 365)
                    .nth(sent)
                    .unwrap();
                let (ship, who, cmd) = [
                    (0, 0xc0050000u32, 9u32),
                    (1, 0xc0060000, 9),
                    (0, 5, 10),
                    (1, 0xc0060000, 11),
                    (2, 0xc0070000, 12),
                    (3, 0xc0080000, 13),
                    (4, 0xc0090000, 14),
                ][sent];
                assert_eq!(c.arguments, [who, cmd]);
                if let Some(slot) = active[ship].take() {
                    vm.stop_thread(slot);
                }
                active[ship] = vm.create_command_thread(&mut host, cmd as u16).unwrap();
                assert!(active[ship].is_some());
                sent += 1;
            }
            for entry in &mut active {
                if let Some(slot) = *entry {
                    let _ = vm.run_command_thread(&mut host, slot);
                    if vm.command_status(slot) == 0 {
                        *entry = None;
                    }
                }
            }
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if tick == 550 {
                assert_eq!(sent, 3);
                assert!(!vm.global(4).unwrap().boolean());
            }
            if tick < 1100 {
                assert!(sent <= 5);
            }
            if tick < 1700 {
                assert!(vm.global(3).unwrap().short() <= 3);
            }
            if tick < 2400 || !release {
                assert!(!vm.global(7).unwrap().boolean());
            }
            if tick < 2500 {
                assert_ne!(vm.global(1).unwrap().short(), 50);
            }
            if tick < 2600 {
                assert!(!host.counts.contains_key(&508));
            }
            if tick < 600 {
                assert!(!host.counts.contains_key(&232));
            }
        }
        if !casualties && !advance {
            assert_eq!(sent, 3);
            assert!(!host.counts.contains_key(&232));
            continue;
        }
        let high = difficulty >= 2;
        assert_eq!(
            sent,
            if !release {
                5
            } else if high {
                7
            } else {
                6
            }
        );
        let calls = |op| {
            host.log
                .iter()
                .filter(|x| x.index == op)
                .collect::<Vec<_>>()
        };
        let loads = calls(232);
        let unloads = calls(233);
        let mut expected = vec![0, 1, 2];
        if release {
            expected.extend(if high { [5, 6] } else { [3, 4] });
        }
        if release && high {
            expected.extend([7, 8, 9]);
        }
        assert_eq!(loads.len(), expected.len());
        assert_eq!(unloads.len(), 2 + (expected.len() - 2) * 4);
        let mut placed = vec![0u32, 1, 2, 3, 4, 5, 6, 7, 10, 11, 12, 13, 14, 8];
        if release {
            if high {
                placed.extend([19, 20, 21, 9, 22, 23, 24, 25]);
            } else {
                placed.extend([15, 16, 17, 18]);
            }
        }
        assert!(calls(290).iter().map(|x| x.arguments[0]).eq(placed));
        assert!(
            calls(331)
                .iter()
                .map(|x| x.arguments[0])
                .eq(expected.iter().map(|&j| bound.cargo[j].1))
        );
        assert_eq!(unloads[0].arguments[1], 0x10000);
        assert_eq!(unloads[1].arguments[1], 0x10000);
        for (i, batch) in unloads[2..].chunks_exact(4).enumerate() {
            assert!(
                batch
                    .iter()
                    .map(|x| x.arguments[1])
                    .eq([0x10001, 0x10002, 0x10003, 0x10004])
            );
            assert_eq!(batch[0].tick - loads[i + 2].tick, 1);
        }
        assert_eq!(unloads[0].tick - loads[0].tick, 1);
        assert_eq!(loads[1].tick - unloads[0].tick, 90);
        assert_eq!(unloads[1].tick - loads[1].tick, 1);
        assert!(loads[2].tick >= unloads[1].tick + 90);
        assert_eq!(unloads[2].tick - loads[2].tick, 1);
        assert!(vm.global(5).unwrap().boolean());
        assert_eq!(vm.global(6).unwrap().boolean(), release);
        assert_eq!(vm.global(7).unwrap().boolean(), release);
        if !release {
            assert_eq!(calls(297).len(), 3);
            assert!(calls(256).is_empty());
            assert!(calls(508).is_empty());
            continue;
        }
        assert_eq!(calls(297).len(), if high { 5 } else { 4 });
        assert_eq!(vm.global(3).unwrap().short(), 4);
        assert_eq!(vm.global(1).unwrap().short(), 50);
        let doors = calls(256);
        assert_eq!(doors.len(), 1);
        assert_eq!(doors[0].arguments, [HANGAR_DOOR, 1f32.to_bits()]);
        assert!(doors[0].tick >= 2400);
        let switches = calls(508);
        assert_eq!(switches.len(), 1);
        assert_eq!(switches[0].arguments, [1]);
        assert!(switches[0].tick >= 2600);
        assert!(calls(588).last().unwrap().tick >= 2650);
    }
}
