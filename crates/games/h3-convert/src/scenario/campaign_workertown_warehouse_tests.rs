//! Script-layer continuation and checkpoint round trip. This fixture
//! uses real destination placements and synthetic BSP descriptors. The
//! geometry is checked separately by the composition tests.
use super::super::*;
use hs::vm::mock::{Policy, RecordingEngine};
use hs::vm::{Cell, Pass, Vm, VmImage, VmState};

pub(super) fn check<R: Read + Seek>(
    converted: &Converted,
    level: &Level<'_>,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    bytes: &[u8],
    actors: bool,
) {
    for last in if actors { 1..=1 } else { 2..=3 } {
        check_route(converted, level, map, mission, opening, bytes, actors, last);
    }
}

fn check_route<R: Read + Seek>(
    converted: &Converted,
    level: &Level<'_>,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    bytes: &[u8],
    actors: bool,
    last: usize,
) {
    let retire = last >= 2;
    let lakebed = last >= 3;
    let mut c = converted.clone();
    let members = mission.zone_members(1).unwrap();
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
    assert_eq!(c.root, converted.root);

    let path = format!(r"{}\zone_1", c.key.path);
    let target = c.refs.id(&TagKey::new(FourCC(*b"sbsp"), &path));
    let lighting = c.refs.id(&TagKey::new(FourCC(*b"ltmp"), &path));
    let fix = c.root.fixups.iter_mut().find(|f| f.offset == BSPS).unwrap();
    let FixupKind::Block { count, child } = &mut fix.kind else {
        panic!("missing BSP rows")
    };
    assert_eq!(*count, 1);
    *count = 2;
    child.bytes.resize(BSP * 2, 0);
    child
        .tag_ref((BSP + 0x10) as u32, target)
        .tag_ref((BSP + 0x18) as u32, lighting);
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
    let mut switches = Block::new(vec![0xff; 2 * 0xe]);
    for (i, volume) in [3, 4].into_iter().enumerate() {
        let at = i * 0xe;
        switches
            .put_u16(at, volume)
            .put_u16(at + 2, 0)
            .put_u16(at + 4, 1);
    }
    c.root.block(0x130, 2, switches);
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members[..3]).is_err());
    // The opening alone has the first door but lacks the second one.
    let incomplete = c.root.clone();
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
    assert_eq!(c.root, incomplete);

    let mut placements = Block::zeroed(ROOT);
    let s = &mission.scenario.root;
    let src = crate::scenario::read(map, s, map.tag_name(mission.scenario.id).unwrap()).unwrap();
    let mut installed = members.clone();
    let mut homes = vec![0, 1, 1, 1];
    let mut mask = mission.zones[1].mask;
    if lakebed {
        mask |= mission.zones[3].mask;
        for member in mission.zone_members(3).unwrap() {
            if !installed.iter().any(|m| m.bsp_index == member.bsp_index) {
                installed.push(member);
                homes.push(3);
            }
        }
    }
    objects::write(
        map,
        s,
        &src,
        level,
        mask,
        Sections {
            members: &installed,
            homes: Some(&homes),
        },
        &mut placements,
        &mut c.refs,
        &mut c.report,
    )
    .unwrap();
    c.root
        .fixups
        .retain(|f| !placements.fixups.iter().any(|p| p.offset == f.offset));
    c.root.fixups.extend(placements.fixups);

    // A descriptor alone must not activate downstream threads.
    for zone in 2..=last {
        let path = format!(r"{}\zone_{zone}", c.key.path);
        let bsp = c.refs.id(&TagKey::new(FourCC(*b"sbsp"), &path));
        let light = c.refs.id(&TagKey::new(FourCC(*b"ltmp"), &path));
        let fix = c.root.fixups.iter_mut().find(|f| f.offset == BSPS).unwrap();
        let FixupKind::Block { count, child } = &mut fix.kind else {
            unreachable!()
        };
        *count = (zone + 1) as u32;
        child.bytes.resize((zone + 1) * BSP, 0);
        child
            .tag_ref((zone * BSP + 0x10) as u32, bsp)
            .tag_ref((zone * BSP + 0x18) as u32, light);
        assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
        let fix = c
            .root
            .fixups
            .iter_mut()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let FixupKind::Block { count, child } = &mut fix.kind else {
            unreachable!()
        };
        *count = (zone * 2) as u32;
        child.bytes.resize(zone * 2 * 0xe, 0xff);
        for i in 0..2 {
            let volume = (zone * 2 + 1 + i) as u16;
            let at = (i + (zone - 1) * 2) * 0xe;
            child
                .put_u16(at, volume)
                .put_u16(at + 2, (zone - 1) as u16)
                .put_u16(at + 4, zone as u16);
        }
    }
    schedule_warehouse(&mut c, map, mission, opening, &members).unwrap();
    let linked = c.root.clone();
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
    assert_eq!(c.root, linked);

    let scenario = fade::tests::decode(&linked);
    let wh = scenario.globals().len() - 2 - usize::from(lakebed);
    let ta = wh + 1;
    let lb = ta + 1;
    if lakebed {
        assert_eq!(scenario.globals()[lb].name().unwrap(), "g_lb_obj_control");
        assert_eq!(scenario.script("enc_lakebed_b").unwrap().kind(), 1);
    } else {
        assert!(scenario.script("enc_lakebed_b").is_err());
    }
    assert_eq!(wh, if actors { 3 } else { 2 });
    assert_eq!(scenario.globals()[wh].name().unwrap(), "g_wh_obj_control");
    assert_eq!(scenario.globals()[ta].name().unwrap(), "g_ta_obj_control");
    assert_eq!(scenario.script("gs_lock_doors").unwrap().kind(), 1);
    assert_eq!(scenario.script("enc_warehouse").unwrap().kind(), 1);
    assert!(scenario.script("ins_warehouse").is_err());
    assert!(
        !scenario
            .builtin_names()
            .unwrap()
            .values()
            .any(|n| n == "object_teleport")
    );
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 2048;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings
        .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
    vm.bindings.bind(
        510,
        Box::new(|e, _| Ok(Cell::from_short(if e.game_time() >= 50 { 1 } else { 0 }))),
    );
    vm.bindings.bind(
        33,
        Box::new(|engine, call| {
            let time = engine.game_time();
            let volume = call.arguments[0].short();
            let active = match volume {
                30..=42 => time >= i32::from(volume),
                // Hold the last Workertown gate closed through the Warehouse
                // checkpoint. These two encounter threads must be independent.
                43 | 46 | 58 => false,
                44 => time >= 60,
                45 => time >= 70,
                _ => panic!("unexpected trigger {volume}"),
            };
            Ok(Cell::from_bool(active))
        }),
    );
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=80 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick == 65 {
            assert_eq!(vm.global(wh).unwrap().short(), 0);
            assert_eq!(host.counts.get(&588), Some(&5));
        }
    }
    assert_eq!(vm.global(1).unwrap().short(), 13);
    assert_eq!(vm.global(wh).unwrap().short(), 1);
    assert_eq!(host.counts.get(&588), Some(&6));
    assert_eq!(host.counts.get(&258), Some(&4));
    assert!(!host.counts.contains_key(&52));
    let saved = vm.export_state().encode();
    let mut resumed = Vm::new(&scenario, &catalog, &image);
    resumed
        .import_state(VmState::decode(&saved).unwrap())
        .unwrap();
    resumed.bindings.bind(
        510,
        Box::new(move |e, _| {
            Ok(Cell::from_short(if lakebed && e.game_time() >= 180 {
                3
            } else if retire && e.game_time() >= 100 {
                2
            } else {
                1
            }))
        }),
    );
    resumed.bindings.bind(
        33,
        Box::new(move |engine, call| {
            let time = engine.game_time();
            let active = match call.arguments[0].short() {
                43 => true,
                46..=56 => time >= 90 + 5 * i32::from(call.arguments[0].short() - 46),
                // Exercise both exits independently. Requiring both, or
                // skipping the second binding, stalls one of these runs.
                58 if lakebed => time >= 185,
                59 if lakebed => false,
                57 => actors && time >= 150,
                120 => !actors && time >= 150,
                91..=97 => time >= 160 + 5 * i32::from(call.arguments[0].short() - 91),
                volume => panic!("replayed a consumed trigger {volume}"),
            };
            Ok(Cell::from_bool(active))
        }),
    );
    let mut values = vec![1];
    let mut transition = vec![0];
    let mut saved_at = Vec::new();
    let mut lake_saves = Vec::new();
    let mut lake_values = vec![0];
    for tick in 81..=300 {
        host.time = tick;
        let before = host.counts[&588];
        assert_eq!(resumed.update(&mut host), Pass::Done);
        let current = resumed.global(wh).unwrap().short();
        let next = resumed.global(ta).unwrap().short();
        if values.last() != Some(&current) {
            values.push(current);
        }
        if transition.last() != Some(&next) {
            assert_eq!(current, 13);
            transition.push(next);
        }
        let lake = if lakebed {
            resumed.global(lb).unwrap().short()
        } else {
            0
        };
        if lake_values.last() != Some(&lake) {
            lake_values.push(lake);
        }
        if host.counts[&588] != before {
            assert_eq!(host.counts[&588], before + 1);
            if next == 0 {
                saved_at.push(current);
            } else {
                lake_saves.push(lake);
            }
        }
        if lakebed && tick == 188 {
            // The Lakebed entry overlaps TA6. Restore while TA7 and LB1
            // are both pending, with the previous doors already retired.
            assert_eq!((next, lake), (6, 0));
            assert_eq!(lake_saves, [0]);
            assert_eq!(host.counts.get(&258), Some(&12));
            let saved = resumed.export_state().encode();
            resumed = Vm::new(&scenario, &catalog, &image);
            resumed
                .import_state(VmState::decode(&saved).unwrap())
                .unwrap();
            resumed.bindings.bind(
                33,
                Box::new(|engine, call| {
                    let time = engine.game_time();
                    Ok(Cell::from_bool(match call.arguments[0].short() {
                        97 => time >= 190,
                        v @ 59..=68 => time >= 205 + 5 * i32::from(v - 59),
                        volume => panic!("unexpected trigger after Lakebed restore: {volume}"),
                    }))
                }),
            );
        }
        if tick == 149 {
            assert_eq!((current, next), (12, 0));
        }
    }
    assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
    assert_eq!(resumed.global(1).unwrap().short(), 14);
    assert_eq!(values, (1..=13).collect::<Vec<_>>());
    assert_eq!(transition, (0..=7).collect::<Vec<_>>());
    assert_eq!(saved_at, [3, 5, 7, 9, 11, 12, 13]);
    if lakebed {
        assert_eq!(lake_values, (0..=10).collect::<Vec<_>>());
        assert_eq!(lake_saves, [0, 1, 3, 5, 7, 9, 10]);
        assert_eq!(host.counts.get(&588), Some(&20));
    } else {
        assert!(lake_saves.is_empty());
        assert_eq!(host.counts.get(&588), Some(&13));
    }
    assert_eq!(host.counts.get(&552), Some(&1));
    let doors: Vec<_> = host.log.iter().filter(|call| call.index == 258).collect();
    let positions: Vec<_> = doors
        .iter()
        .map(|call| f32::from_bits(call.arguments[1]))
        .collect();
    let expected = [0.75, 0.75, 0.75, 0., 0., 0., 1., 0., 0., 1., 0.85, 0.];
    assert_eq!(
        positions,
        &expected[..if lakebed {
            12
        } else if retire {
            7
        } else {
            4
        }]
    );
    assert!(doors[..2].iter().all(|c| c.tick < 50));
    assert!(doors[2..4].iter().all(|c| (50..100).contains(&c.tick)));
    assert!(
        doors
            .iter()
            .skip(4)
            .take(3)
            .all(|c| (100..180).contains(&c.tick))
    );
    assert!(doors.iter().skip(7).all(|c| c.tick >= 180));
    // The identity fixture emits 28 scenery and 98 crates. One other
    // crate has no BSPs and the campaign writer excludes direct bipeds.
    // Warehouse retires 50 scenery and 70 crates between its two closing
    // commands and the three fully-active door updates.
    if lakebed {
        let actions: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.tick >= 180 && matches!(c.index, 52 | 258))
            .map(|c| c.index)
            .collect();
        assert_eq!(actions.len(), 125);
        assert_eq!(actions[..2], [258, 258]);
        assert!(actions[2..122].iter().all(|&op| op == 52));
        assert_eq!(actions[122..], [258, 258, 258]);
    }
    assert_eq!(
        host.counts.get(&52).copied().unwrap_or_default(),
        if lakebed {
            246
        } else if retire {
            126
        } else {
            0
        }
    );
    assert!(
        host.log
            .iter()
            .filter(|c| c.index == 52)
            .all(|c| c.tick >= 100)
    );
    if actors {
        // The original actor thread survived both relinking and restore.
        assert_eq!(
            host.log
                .iter()
                .filter(|c| c.index == 290 && c.arguments[0] == 2)
                .count(),
            1
        );
    }
}
