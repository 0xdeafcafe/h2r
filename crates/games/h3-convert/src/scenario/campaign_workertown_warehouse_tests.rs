//! Script-layer continuation and checkpoint round trip. This fixture
//! uses real destination placements and synthetic BSP descriptors. The
//! geometry is checked separately by the composition tests.
use super::super::*;
use hs::vm::mock::{Policy, RecordingEngine};
use hs::vm::{Cell, Pass, Vm, VmImage, VmState};
use std::rc::Rc;

pub(super) fn check<R: Read + Seek>(
    converted: &Converted,
    level: &Level<'_>,
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    bytes: &[u8],
    actors: bool,
) {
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
    objects::write(
        map,
        s,
        &src,
        level,
        mission.zones[1].mask,
        Sections {
            members: &members,
            homes: Some(&[0, 1, 1, 1]),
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

    // Exercise the short route with the actor thread alive and the full
    // retirement path with the same authored objects and no actors.
    let retire = !actors;
    if retire {
        let path = format!(r"{}\zone_2", c.key.path);
        let bsp = c.refs.id(&TagKey::new(FourCC(*b"sbsp"), &path));
        let light = c.refs.id(&TagKey::new(FourCC(*b"ltmp"), &path));
        let fix = c.root.fixups.iter_mut().find(|f| f.offset == BSPS).unwrap();
        let FixupKind::Block { count, child } = &mut fix.kind else {
            unreachable!()
        };
        *count = 3;
        child.bytes.resize(3 * BSP, 0);
        child
            .tag_ref((2 * BSP + 0x10) as u32, bsp)
            .tag_ref((2 * BSP + 0x18) as u32, light);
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
        *count = 4;
        child.bytes.resize(4 * 0xe, 0xff);
        for (i, volume) in [5, 6].into_iter().enumerate() {
            let at = (i + 2) * 0xe;
            child
                .put_u16(at, volume)
                .put_u16(at + 2, 1)
                .put_u16(at + 4, 2);
        }
    }
    schedule_warehouse(&mut c, map, mission, opening, &members).unwrap();
    let linked = c.root.clone();
    assert!(schedule_warehouse(&mut c, map, mission, opening, &members).is_err());
    assert_eq!(c.root, linked);

    let scenario = fade::tests::decode(&linked);
    let wh = scenario.globals().len() - 1;
    assert_eq!(wh, if actors { 3 } else { 2 });
    assert_eq!(scenario.globals()[wh].name().unwrap(), "g_wh_obj_control");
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
                43 | 46 => false,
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
            Ok(Cell::from_short(if retire && e.game_time() >= 100 {
                2
            } else {
                1
            }))
        }),
    );
    let seen = Rc::new(std::cell::Cell::new(false));
    let read = Rc::clone(&seen);
    resumed.bindings.bind(
        33,
        Box::new(move |_, call| {
            match call.arguments[0].short() {
                43 => {}
                46 => read.set(true),
                volume => panic!("replayed a consumed trigger {volume}"),
            }
            Ok(Cell::from_bool(true))
        }),
    );
    for tick in 81..=300 {
        host.time = tick;
        assert_eq!(resumed.update(&mut host), Pass::Done);
    }
    assert!(seen.get());
    assert!(resumed.faults().is_empty(), "{:?}", resumed.faults());
    assert_eq!(resumed.global(1).unwrap().short(), 14);
    assert_eq!(resumed.global(wh).unwrap().short(), 1);
    assert_eq!(host.counts.get(&588), Some(&6));
    assert_eq!(host.counts.get(&552), Some(&1));
    let doors: Vec<_> = host.log.iter().filter(|call| call.index == 258).collect();
    let positions: Vec<_> = doors
        .iter()
        .map(|call| f32::from_bits(call.arguments[1]))
        .collect();
    let expected = [0.75, 0.75, 0.75, 0., 0., 0., 1.];
    assert_eq!(positions, &expected[..if retire { 7 } else { 4 }]);
    assert!(doors[..2].iter().all(|c| c.tick < 50));
    assert!(doors[2..4].iter().all(|c| (50..100).contains(&c.tick)));
    assert!(doors[4..].iter().all(|c| c.tick >= 100));
    // The identity fixture emits 28 scenery and 98 crates. One other
    // crate has no BSPs and the campaign writer excludes direct bipeds.
    assert_eq!(
        host.counts.get(&52).copied().unwrap_or_default(),
        if retire { 126 } else { 0 }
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
