//! Script-layer continuation and checkpoint round trip. This fixture
//! uses real destination placements and synthetic BSP descriptors. The
//! geometry is checked separately by the composition tests.
use super::super::*;
#[path = "campaign/workertown_exit_tests.rs"]
mod exit;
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
    for last in if actors { 1..=1 } else { 2..=6 } {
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
    if last == 5 {
        // Lakebed B contains 22 direct folder members. The two empty
        // scenery slots have no palette entry and cannot be retired.
        let rows = mission.scenario.root.block("scenery").unwrap();
        for i in [173, 174] {
            assert_eq!(rows[i].int("editor_folder_index"), Some(16));
            assert_eq!(rows[i].int("palette_index"), Some(-1));
        }
    }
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
    for zone in 3..=last {
        mask |= mission.zones[zone].mask;
        for member in mission.zone_members(zone).unwrap() {
            if !installed.iter().any(|m| m.bsp_index == member.bsp_index) {
                installed.push(member);
                // Lakebed A owns the arrival slot. The newly loaded
                // ship interior is fully resident on the second side.
                homes.push(if zone == 6 { 7 } else { zone as u16 });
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
        &std::collections::BTreeMap::new(),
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
    for zone in 2..=last.min(5) {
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
        let n = if zone == 5 { 7 } else { 2 };
        *count += n as u32;
        child.bytes.resize(*count as usize * 0xe, 0xff);
        for i in 0..n {
            let volume = (zone * 2 + 1 + i) as u16;
            let at = (i + (zone - 1) * 2) * 0xe;
            child
                .put_u16(at, volume)
                .put_u16(at + 2, (zone - 1) as u16)
                .put_u16(at + 4, zone as u16);
        }
    }
    if last == 5 {
        check_room_a(&c, map, mission, opening, &members, bytes, false);
    } else if last == 6 {
        install_ship(&mut c, map, mission, opening, &members);
        check_room_a(&c, map, mission, opening, &members, bytes, true);
    }
    schedule_warehouse(&mut c, map, mission, opening, &members).unwrap();
    let linked = c.root.clone();
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
    assert_eq!(c.root, linked);

    if last >= 4 {
        factory_route(&linked, bytes, last);
        return;
    }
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
    assert_eq!(host.counts.get(&258), Some(&7));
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
            assert_eq!(host.counts.get(&258), Some(&15));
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
    let expected = [
        0.75, 0.75, 0.875, 0.75, 0., 0.875, 1., 0., 0., 1., 0., 0., 1., 0.85, 0.,
    ];
    assert_eq!(
        positions,
        &expected[..if lakebed {
            15
        } else if retire {
            10
        } else {
            7
        }]
    );
    assert!(doors[..3].iter().all(|c| c.tick < 50));
    assert!(doors[3..7].iter().all(|c| (50..100).contains(&c.tick)));
    assert!(
        doors
            .iter()
            .skip(7)
            .take(3)
            .all(|c| (100..180).contains(&c.tick))
    );
    assert!(doors.iter().skip(10).all(|c| c.tick >= 180));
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

fn check_room_a<R: Read + Seek>(
    base: &Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    members: &[ZoneMember],
    bytes: &[u8],
    ship: bool,
) {
    use super::tests::child;
    use h3_map::campaign::{
        squads::{FloodWave, read_floodgate_wave, read_warehouse_room, read_workertown_waves},
        transition::workertown_to_warehouse,
    };
    let selection = WorkertownWaves::Infection;
    let wt = read_workertown_waves(map, mission, opening, selection).unwrap();
    let plan = workertown_to_warehouse(map, mission, &wt.program).unwrap();
    let room = read_warehouse_room(map, mission, &wt.program, &plan).unwrap();
    let mut written = squads::required(&wt.actors).unwrap();
    written.extend(squads::required(&room.actors).unwrap());
    let mut waves = Vec::new();
    for wave in FloodWave::ALL {
        let actors = read_floodgate_wave(map, mission, &wt.program, &plan, wave).unwrap();
        written.extend(squads::required(&actors).unwrap());
        waves.push(actors);
    }
    // Synthetic descriptors model the full graph in destination slot one.
    // Independent graph tests exercise the rebasing at composition time.
    let mut members: Vec<_> = members.iter().cloned().map(|source| {
        let (clusters, sectors) = match source.bsp_index {
            0 => (0..31, 0..5322),
            1 => (31..48, 5322..6889),
            2 => (48..55, 6889..7381),
            7 => (55..56, 7381..7570),
            _ => unreachable!(),
        };
        crate::structure::zone::Member {
            source, checksum: 0, clusters, sectors: Some(sectors),
            placements: 0..0, materials: 0..0, surfaces: vec![],
        }
    }).collect();
    let mut converted = base.clone();
    if ship {
        let saved = members[1].sectors.take();
        let mut partial = base.clone();
        let omitted = schedule_warehouse_actors(
            &mut partial, map, mission, opening, &members, &written, selection,
        ).unwrap();
        assert_eq!(omitted.len(), 1);
        assert!(omitted[0].contains("missing complete Warehouse navigation"));
        assert!(!partial.root.fixups.iter().any(|f| matches!(f.offset, 0x168 | 0x240)));
        assert!(fade::tests::decode(&partial.root).script("cs_wt_navpoint_end").is_ok());
        members[1].sectors = saved;
        let skipped = schedule_warehouse_actors(
            &mut converted, map, mission, opening, &members, &written, selection,
        ).unwrap();
        assert!(skipped.is_empty(), "{skipped:?}");
        check_disposal(&converted.root, bytes);
        exit::check(&converted.root, bytes);
        return;
    }
    let mut missing = written.clone();
    missing.retain(|key| !key.path.ends_with("flood_infection"));
    assert!(
        schedule_warehouse_actors(
            &mut converted,
            map,
            mission,
            opening,
            &members,
            &missing,
            WorkertownWaves::Marines
        )
        .is_err()
    );
    assert_eq!(converted.root, base.root);
    // Dropping the carrier must leave the two independent Lakebeds active.
    let mut partial = base.clone();
    let mut no_carrier = written.clone();
    no_carrier.retain(|key| !key.path.ends_with("flood_carrier"));
    let skipped = schedule_warehouse_actors(
        &mut partial, map, mission, opening, &members, &no_carrier, selection,
    ).unwrap();
    assert_eq!(skipped.len(), 1);
    assert!(skipped[0].contains("flood_carrier"));
    let sparse = fade::tests::decode(&partial.root);
    assert!(sparse.script("sc_wh_ai_placement_room_b").is_err());
    assert!(sparse.script("ai_lb_combat_spawn").is_ok());
    assert!(sparse.script("sc_la_flood_spawn").is_ok());
    let skipped = schedule_warehouse_actors(
        &mut converted,
        map,
        mission,
        opening,
        &members,
        &written,
        selection,
    )
    .unwrap();
    assert!(skipped.is_empty(), "{skipped:?}");
    converted.to_store().unwrap();

    let (count, rows) = child(&converted.root, 0x160);
    assert_eq!(count, 75);
    let (group_count, groups) = child(&converted.root, 0x158);
    let pure_group = groups.bytes.chunks_exact(0x24).position(|g|g.starts_with(b"gr_la_pureforms\0")).unwrap();
    assert!(pure_group < group_count as usize);
    let combat_group = groups.bytes.chunks_exact(0x24).position(|g|g.starts_with(b"gr_la_combat\0")).unwrap();
    assert!(combat_group < group_count as usize);
    for (i, starts) in [4,4,6,6,6,3,3,3,3,3,3,3,3,3].into_iter().enumerate() {
        let at = (61 + i) * 0x74;
        assert_eq!(child(rows, (at+0x48) as u32).0, starts);
    }
    for (i, starts) in [15,9,9,7,8].into_iter().enumerate() {
        let at = (56 + i) * 0x74;
        assert_eq!(child(rows, (at+0x48) as u32).0, starts);
    }
    let short = |row: &[u8], at: usize| i16::from_le_bytes(row[at..at + 2].try_into().unwrap());
    for (i, squad) in room.actors.squads.iter().enumerate() {
        let at = (15 + i) * 0x74;
        let row = &rows.bytes[at..at + 0x74];
        assert!(row.starts_with(squad.name.as_bytes()));
        assert_eq!(short(row, 0x24), [0, 0, 4, 0, 4, 4, 4, 4, 4][i]);
        let desired = squad.fireteams.iter().map(|t| t.count).sum::<i16>();
        assert_eq!((short(row, 0x2c), short(row, 0x2e)), (desired, desired));
        assert_eq!(short(row, 0x70), -1);
        let (n, starts) = child(rows, (at + 0x48) as u32);
        assert_eq!(
            n as usize,
            squad
                .fireteams
                .iter()
                .map(|t| t.starts.len())
                .sum::<usize>()
        );
        assert!(
            starts
                .bytes
                .chunks_exact(0x64)
                .all(|s| short(s, 0x60) == -1)
        );
    }

    let teams = waves.iter().flat_map(|a| &a.squads).flat_map(|s| &s.fireteams);
    for (i, team) in teams.enumerate() {
        let at = (24 + i) * 0x74;
        let row = &rows.bytes[at..at + 0x74];
        assert_eq!((short(row, 0x2c), short(row, 0x2e)), (team.count, team.count));
        let (n, starts) = child(rows, (at + 0x48) as u32);
        assert_eq!(n as usize, team.starts.len());
        for (p, original) in starts.bytes.chunks_exact(0x64).zip(&team.starts) {
            assert_eq!(short(p, 0x2e), original.swarm_count);
            assert_eq!(short(p, 0x60), -1);
            for j in 0..3 {
                assert_eq!(&p[4+j*4..8+j*4], &original.position[j].to_le_bytes());
            }
        }
    }
    let scenario = fade::tests::decode(&converted.root);
    assert_eq!(
        scenario.script("sc_wh_ai_placement_room_a").unwrap().kind(),
        1
    );
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for difficulty in [1, 2] {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 2048;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
        vm.bindings
            .bind(510, Box::new(|_, _| Ok(Cell::from_short(1))));
        vm.bindings.bind(
            33,
            Box::new(|engine, call| {
                // Leave both the Workertown and the first Warehouse objective
                // waits blocked while the independent encounter starts.
                Ok(Cell::from_bool(
                    call.arguments[0].short() == 44 && engine.game_time() >= 20,
                ))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut start = None;
        for tick in 0..=50 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if start.is_none()
                && host
                    .log
                    .iter()
                    .any(|c| c.index == 290 && c.arguments[0] == 15)
            {
                assert!(tick >= 20);
                start = Some(tick);
                // Restore in the first sleep. The encounter must resume
                // without testing the entrance or placing the Marines again.
                let saved = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
                vm.bindings
                    .bind(510, Box::new(|_, _| Ok(Cell::from_short(1))));
                vm.bindings
                    .bind(468, Box::new(move |_, _| Ok(Cell::from_short(difficulty))));
                vm.bindings.bind(
                    33,
                    Box::new(|_, call| {
                        assert_ne!(call.arguments[0].short(), 44);
                        Ok(Cell::from_bool(false))
                    }),
                );
            }
        }
        let first = start.expect("Warehouse Marines");
        let actual: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.index == 290 && c.arguments[0] >= 15)
            .map(|c| (c.arguments[0], c.tick - first))
            .collect();
        let mut expected = vec![(15, 0), (16, 0), (17, 1), (18, 2), (19, 2)];
        if difficulty >= 2 {
            expected.extend([(20, 2), (21, 2)]);
        }
        expected.extend([(22, 3), (23, 3)]);
        assert_eq!(actual, expected);
        assert_eq!(vm.global(3).unwrap().short(), 0);
        assert!(!host.counts.contains_key(&299));
        assert!(!host.counts.contains_key(&588));
    }

    // Hold each entrance closed independently. In particular Lakebed A
    // must place its Flood from Factory seven even with its entrance closed.
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 8192;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings.bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
    vm.bindings.bind(510, Box::new(|_, _| Ok(Cell::from_short(1))));
    // At Factory control four the first wait sees five, then exactly four.
    // Two more survivors keep the second wait blocked until the transfer.
    vm.bindings.bind(326, Box::new(|engine, call| {
        let tick = engine.game_time();
        Ok(Cell::from_short(match call.arguments[0].0 {
            28 => 3,
            37 => 3,
            38 => if tick < 110 { 2 } else { 1 },
            61 | 62 if tick > 110 => 1,
            _ => 0,
        }))
    }));
    vm.bindings.bind(33, Box::new(|engine, call| {
        let tick = engine.game_time();
        Ok(Cell::from_bool(match call.arguments[0].short() {
            44..=49 => tick >= 20,
            50..=57 => tick >= 40,
            91 => tick >= 60,
            58 => tick >= 80,
            69..=75 => tick >= 100,
            76 => tick >= 120,
            77 => tick >= 146,
            _ => false,
        }))
    }));
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=145 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
    }
    let placed: Vec<_> = host.log.iter().filter(|c| c.index == 290 && (24..56).contains(&c.arguments[0]))
        .map(|c| (c.arguments[0], c.tick)).collect();
    assert!(placed.iter().map(|p| p.0).eq(24..56), "{placed:?}");
    for (i, earliest, offsets) in [
        (0, 40, &[0,1,1,1][..]),
        (4, 60, &[0,0][..]),
        (6, 80, &[0,0,0,0,1,1,1][..]),
        (13, 100, &[0,0,1,1,2][..]),
        (18, 120, &[0,1,1,2,2,3,3,3,3,3,3,4,4,4][..]),
    ] {
        let first = placed[i].1;
        assert!((earliest..earliest+20).contains(&first), "{placed:?}");
        for (n, &offset) in offsets.iter().enumerate() {
            assert_eq!(placed[i+n].1, first + offset);
        }
    }
    assert_eq!(vm.global(7).unwrap().short(), 0);
    let factory = |host: &RecordingEngine| host.log.iter()
        .filter(|c| c.index == 290 && (61..66).contains(&c.arguments[0]))
        .map(|c| (c.arguments[0], c.tick)).collect::<Vec<_>>();
    let first = factory(&host);
    assert!(first.iter().map(|p|p.0).eq([61,62]), "{first:?}");
    assert!((110..120).contains(&first[0].1));
    for tick in 146..=160 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
    }
    let full = factory(&host);
    assert!(full.iter().map(|p|p.0).eq(61..66), "{full:?}");
    assert!(full[2].1 >= 146);
    // Save after the transfer, before the first Lakebed volume. Restore
    // without the entrance trigger so no assignment can run a second time.
    let saved = vm.export_state().encode();
    vm = Vm::new(&scenario, &catalog, &image);
    vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
    for (target, moved) in [(28,true),(37,true),(38,true),(61,true),(62,true),(63,false)] {
        let name = format!("la_transfer_{target}");
        let slot = scenario.globals().iter().position(|g| g.name().unwrap() == name).unwrap();
        assert_eq!(vm.global(slot).unwrap().boolean(), moved, "{name}");
    }
    vm.bindings.bind(510, Box::new(|_, _| Ok(Cell::from_short(1))));
    // The transferred nine fall to six. A local survivor keeps the total
    // over six until tick 190. The three late Factory squads stay behind.
    // Pure Forms independently sample their three one-shot conditions.
    let sample = std::sync::Arc::new(std::sync::Mutex::new(vec![5i16,6,7]));
    let counts = sample.clone();
    vm.bindings.bind(326, Box::new(move |engine, call| {
        let tick = engine.game_time();
        Ok(Cell::from_short(match call.arguments[0].0 {
            id if id == (0x4000_0000 | pure_group as u32) =>
                counts.lock().unwrap().pop().expect("one sample per conditional"),
            id if id == (0x4000_0000 | combat_group as u32) => i16::from(tick < 190),
            28 => 3,
            37 if tick < 180 => 3,
            38 | 61 | 62 => 1,
            63..=65 => 3,
            _ => 0,
        }))
    }));
    vm.bindings.bind(33,Box::new(|engine, call| {
        let tick = engine.game_time();
        Ok(Cell::from_bool(match call.arguments[0].short() {
            79 => true,
            82 => tick >= 200,
            83..=84 => tick >= 220,
            85 => tick >= 240,
            _ => false,
        }))
    }));
    for tick in 161..=265 {
        host.time=tick;
        assert_eq!(vm.update(&mut host),Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
    }
    assert!(sample.lock().unwrap().is_empty());
    let placed: Vec<_> = host.log.iter().filter(|c|c.index==290 && (56..61).contains(&c.arguments[0]))
        .map(|c| (c.arguments[0],c.tick)).collect();
    assert!(placed.iter().map(|p|p.0).eq([57,58,59,60]),"{placed:?}");
    assert!((220..240).contains(&placed[0].1));
    assert!(placed[1].1>=240 && placed[1..].iter().all(|p|p.1==placed[1].1));
    let combat: Vec<_> = host.log.iter().filter(|c|c.index==290 && c.arguments[0]>=66)
        .map(|c| (c.arguments[0],c.tick)).collect();
    assert!(combat.iter().map(|p|p.0).eq(66..75), "{combat:?}");
    for (rows, range) in combat.chunks_exact(3).zip([190..200,200..220,220..240]) {
        assert!(range.contains(&rows[0].1) && rows.iter().all(|r|r.1 == rows[0].1), "{combat:?}");
    }
    assert_eq!(factory(&host),full);
    assert_eq!(vm.global(7).unwrap().short(),5);
}

// Drive the actual mission dispatch and the first control of each section
// separately. Restoring inside the Factory wait must not replay Workertown.
fn check_disposal(root: &Block, bytes: &[u8]) {
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.script("gs_disposable_ai").unwrap().kind(), 1);
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    let mut host = RecordingEngine::new(Policy::Neutral);
    host.keep = 16384;
    let mut vm = Vm::new(&scenario, &catalog, &image);
    vm.bindings.bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
    vm.bindings.bind(510, Box::new(|_, _| Ok(Cell::from_short(1))));
    vm.bindings.bind(33, Box::new(|engine, call| {
        let tick = engine.game_time();
        Ok(Cell::from_bool(match call.arguments[0].short() {
            44 => tick >= 10,
            45 => tick >= 70,
            58 => tick >= 95,
            59 => tick >= 140,
            69 => tick >= 170,
            70 => tick >= 210,
            77 => tick >= 240,
            79 => tick >= 280,
            90 => tick >= 350,
            _ => false,
        }))
    }));
    assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
    for tick in 0..=440 {
        host.time = tick;
        assert_eq!(vm.update(&mut host), Pass::Done);
        assert!(vm.faults().is_empty(), "{:?}", vm.faults());
        if tick == 205 {
            assert_eq!(host.counts.get(&299), Some(&3));
            let saved = vm.export_state().encode();
            vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
        }
    }
    let (_, groups) = super::tests::child(root, 0x158);
    let calls: Vec<_> = host.log.iter().filter(|c| c.index == 299).collect();
    assert_eq!(calls.len(), 6);
    for (call, (name, range)) in calls.iter().zip([
        ("gr_wt_flood", 70..140),
        ("gr_wt_marines", 70..140),
        ("gr_wh_flood", 140..210),
        ("gr_lb_flood", 210..280),
        ("gr_fb_flood", 280..350),
        ("gr_la_flood", 350..440),
    ]) {
        let target = groups.bytes.chunks_exact(0x24)
            .position(|g| g.starts_with(format!("{name}\0").as_bytes())).unwrap();
        assert_eq!(call.arguments, [0x4000_0000 | target as u32, 1], "{name}");
        assert!(range.contains(&call.tick), "{calls:?}");
    }
    assert_eq!(calls[0].tick, calls[1].tick);
}

fn install_ship<R: Read + Seek>(
    c: &mut Converted,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    members: &[ZoneMember],
) {
    use crate::flocks::{TRIGGER_VOLUME, TRIGGER_VOLUMES};
    use map::scenario_layout::cluster_switch;

    fn table(root: &mut Block, offset: u32) -> (&mut u32, &mut Block) {
        let fix = root.fixups.iter_mut().find(|f| f.offset == offset).unwrap();
        let FixupKind::Block { count, child } = &mut fix.kind else {
            panic!("missing table")
        };
        (count, child)
    }
    let reject = |broken: &mut Converted| {
        let original = broken.root.clone();
        assert!(schedule_warehouse(broken, map, mission, opening, members).is_err());
        assert_eq!(broken.root, original);
    };
    for (slot, suffix) in [(6, "zone_6"), (7, "zone_6_slot_1")] {
        let path = format!(r"{}\{suffix}", c.key.path);
        let geometry = c.refs.id(&TagKey::new(FourCC(*b"sbsp"), &path));
        let lighting = c.refs.id(&TagKey::new(FourCC(*b"ltmp"), &path));
        let (count, rows) = table(&mut c.root, BSPS);
        *count += 1;
        rows.bytes.resize((slot + 1) * BSP, 0);
        rows.tag_ref((slot * BSP + 0x10) as u32, geometry)
            .tag_ref((slot * BSP + 0x18) as u32, lighting);
        reject(c);
    }
    let (count, volumes) = table(&mut c.root, TRIGGER_VOLUMES);
    assert_eq!(*count, 121);
    for (name, span) in [("zone_6_member_5", 0..3), ("zone_6_member_6", 3..5)] {
        let at = volumes.bytes.len();
        *count += 1;
        volumes.bytes.resize(at + TRIGGER_VOLUME, 0);
        volumes.string_id(at as u32, name);
        assert!(cluster_switch::mark(&mut volumes.bytes[at..], span));
    }
    for (volume, from, to) in [(18, 5, 6), (121, 7, 6), (122, 6, 7)] {
        let (count, switches) = table(&mut c.root, 0x130);
        let at = switches.bytes.len();
        *count += 1;
        switches.bytes.resize(at + 0xe, 0xff);
        switches
            .put_u16(at, volume)
            .put_u16(at + 2, from)
            .put_u16(at + 4, to);
        if volume != 122 {
            reject(c);
        }
    }
    // Entry must land on the retained side, and both cluster switches
    // must point towards the fully resident side of their own span.
    for (row, dest) in [(15, 7), (16, 7), (17, 6)] {
        let mut broken = c.clone();
        table(&mut broken.root, 0x130)
            .1
            .put_u16(row * 0xe + 4, dest);
        reject(&mut broken);
    }
    let mut broken = c.clone();
    let triggers = table(&mut broken.root, TRIGGER_VOLUMES).1;
    assert!(cluster_switch::mark(
        &mut triggers.bytes[122 * TRIGGER_VOLUME..],
        2..5
    ));
    reject(&mut broken);
    for field in [0x10, 0x18] {
        let mut broken = c.clone();
        let refs = &mut table(&mut broken.root, BSPS).1.fixups;
        let at = |slot: usize| (slot * BSP + field) as u32;
        let wrong = refs
            .iter()
            .find(|f| f.offset == at(6))
            .unwrap()
            .kind
            .clone();
        refs.iter_mut().find(|f| f.offset == at(7)).unwrap().kind = wrong;
        reject(&mut broken);
    }
}

fn factory_route(root: &Block, bytes: &[u8], last: usize) {
    let lake_a = last >= 5;
    let ship = last == 6;
    let scenario = fade::tests::decode(root);
    assert_eq!(scenario.globals()[5].name().unwrap(), "g_fb_obj_control");
    assert_eq!(scenario.script("enc_factory_arm_b").unwrap().kind(), 1);
    assert_eq!(scenario.script("enc_lakebed_a").is_ok(), lake_a);
    assert_eq!(scenario.script("enc_floodship").is_ok(), ship);
    if ship {
        assert_eq!(scenario.globals()[7].name().unwrap(), "g_fs_obj_control");
        assert_eq!(
            scenario.script("050_floodvoi_mission_won").unwrap().kind(),
            1
        );
    }
    if lake_a {
        assert_eq!(scenario.globals()[6].name().unwrap(), "g_la_obj_control");
        assert_eq!(scenario.script("sc_la_mid_save01").unwrap().kind(), 1);
        assert_eq!(scenario.script("sc_la_mid_save02").unwrap().kind(), 1);
    }
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    assert_eq!(scenario.validate(&catalog).unwrap().unrooted_live_nodes, 0);
    assert!(scenario.unrunnable(&catalog).unwrap().is_empty());
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    for arm in 0..if lake_a { 3 } else { 1 } {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 4096;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
        vm.bindings.bind(
            510,
            Box::new(move |e, _| {
                Ok(Cell::from_short(match e.game_time() {
                    77.. if lake_a => 5,
                    40.. => 4,
                    30.. => 3,
                    25.. => 2,
                    20.. => 1,
                    _ => 0,
                }))
            }),
        );
        vm.bindings.bind(
            33,
            Box::new(move |e, call| {
                let time = e.game_time();
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    // Keep the first three encounters waiting independently.
                    30 | 45 | 59 => false,
                    44 => time >= 20,
                    58 => time >= 30,
                    69 => time >= 40,
                    v @ 70..=76 => time >= 50 + 5 * i32::from(v - 70),
                    v @ 77..=78 if lake_a => v == 77 + arm % 2 && time >= 78,
                    v @ 79..=81 if lake_a => v == 79 + arm && time >= 85,
                    v @ 82..=89 if lake_a => time >= 90 + 5 * i32::from(v - 82),
                    90 if ship => false,
                    v => panic!("unexpected Factory volume {v}"),
                }))
            }),
        );
        vm.bindings
            .bind(585, Box::new(|_, _| Ok(Cell::from_bool(false))));
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        let mut fb_saves = Vec::new();
        let mut la_values = Vec::new();
        for tick in 0..=if ship { 175 } else { 140 } {
            host.time = tick;
            let before = host.counts.get(&588).copied().unwrap_or(0);
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            let saves = host.counts.get(&588).copied().unwrap_or(0);
            let fb = vm.global(5).unwrap().short();
            if fb > 0 && before != saves && tick < 85 {
                fb_saves.push(fb);
            }
            if !lake_a {
                continue;
            }
            let la = vm.global(6).unwrap().short();
            if la_values.last() != Some(&la) {
                la_values.push(la);
            }
            if tick == 115 {
                // Both independent saves are pending. Restoring must
                // leave the objective thread free to reach the last gate.
                assert_eq!(saves, 8);
                assert!(la >= 6);
                let saved = vm.export_state().encode();
                vm = Vm::new(&scenario, &catalog, &image);
                vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
                vm.bindings.bind(
                    585,
                    Box::new(|e, _| Ok(Cell::from_bool(e.game_time() >= 130))),
                );
                vm.bindings.bind(
                    33,
                    Box::new(move |e, call| {
                        Ok(Cell::from_bool(match call.arguments[0].short() {
                            30 | 45 | 59 => false,
                            90 if ship => e.game_time() >= 155,
                            v @ 87..=89 => e.game_time() >= 90 + 5 * i32::from(v - 82),
                            v => panic!("replayed trigger {v}"),
                        }))
                    }),
                );
                if ship {
                    // Restore while both the independent ship dispatch and
                    // the lock thread are still waiting on Lakebed A.
                    vm.bindings.bind(
                        510,
                        Box::new(|e, _| {
                            Ok(Cell::from_short(match e.game_time() {
                                160.. => 7,
                                145.. => 6,
                                _ => 5,
                            }))
                        }),
                    );
                    vm.bindings
                        .bind(259, Box::new(|_, _| Ok(Cell::from_real(0.0))));
                }
            }
            if ship && tick < 155 {
                assert_eq!(vm.global(7).unwrap().short(), 0);
            }
            if tick == 128 {
                assert_eq!((la, saves), (9, 8));
            }
        }
        assert_eq!(fb_saves, [1, 2, 3, 4, 5, 6, 7]);
        let requests: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.index == 588 && c.tick >= 85)
            .map(|c| c.tick)
            .collect();
        if lake_a {
            assert_eq!(la_values, (0..=9).collect::<Vec<_>>());
            if ship {
                assert_eq!(vm.global(7).unwrap().short(), 1);
                assert_eq!(requests.len(), 3);
                assert_eq!(&requests[..2], &[130, 130]);
                assert!(requests[2] >= 155);
            } else {
                assert_eq!(requests, [130, 130]);
            }
        } else {
            assert!(requests.is_empty());
        }
        let actions: Vec<_> = host
            .log
            .iter()
            .filter(|c| c.tick >= 40 && matches!(c.index, 258 | 52))
            .collect();
        // One of the 26 Transition A scenery rows belongs only to
        // the outro BSP. The other 25 and all 29 crates are linked.
        assert_eq!(
            actions.len(),
            if ship {
                130
            } else if lake_a {
                79
            } else {
                57
            }
        );
        let door = |i: usize| {
            assert_eq!(actions[i].index, 258);
            f32::from_bits(actions[i].arguments[1])
        };
        assert_eq!([door(0), door(1), door(2)], [0., 0.85, 0.]);
        assert!(actions[3..57].iter().all(|c| c.index == 52));
        if lake_a {
            assert_eq!(door(57), 0.);
            assert!(actions[58..78].iter().all(|c| c.index == 52));
            assert_eq!(door(78), 0.65);
        }
        if ship {
            assert_eq!(door(79), 0.0);
            assert_eq!(actions[79].arguments[0], actions[78].arguments[0]);
            assert!(actions[79..].iter().all(|c| (145..160).contains(&c.tick)));
            assert!(actions[80..].iter().all(|c| c.index == 52));
        }
    }
}
