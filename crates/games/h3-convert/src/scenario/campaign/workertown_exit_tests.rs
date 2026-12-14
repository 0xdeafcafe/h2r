//! Shared VM test for the source gate, timeout and both prompt exits.
use super::*;

pub(super) fn check(root: &Block, bytes: &[u8]) {
    use super::super::tests::child;
    let (1, zone) = child(root, 0x168) else {
        panic!("missing Room A zone")
    };
    assert_eq!(&zone.bytes[0x24..0x26], &1u16.to_le_bytes());
    let (143, points) = child(zone, 0x28) else {
        panic!("missing Room A points")
    };
    let (7, areas) = child(zone, 0x30) else {
        panic!("missing Room A areas")
    };
    let (1, order) = child(root, 0x240) else {
        panic!("missing Room A order")
    };
    let (7, targets) = child(order, 0x54) else {
        panic!("missing order references")
    };
    for (id, row) in targets.bytes.chunks_exact(8).enumerate() {
        assert_eq!(row[..6], [0; 6]);
        assert_eq!(row[6..], (id as u16).to_le_bytes());
    }
    // Source point 0 and point 484 in the noncontiguous last area (19).
    for (index, area, cluster, sector) in [(0, 0u16, 42u16, 6823u32), (134, 6, 35, 5604)] {
        let p = &points.bytes[index * 0x20..];
        assert_eq!(p[0x10..0x12], area.to_le_bytes());
        assert_eq!(p[0x12..0x14], cluster.to_le_bytes());
        assert_eq!(p[0x14..0x18], sector.to_le_bytes());
    }
    let last = &areas.bytes[6 * 0x88..];
    assert!(last.starts_with(b"areas_20\0"));
    assert_eq!(last[0x38..0x3c], [134, 0, 9, 0]);
    assert_eq!(last[0x3c..0x44], [0, 0, 0, 0, 8, 0, 0, 0]);

    let scenario = fade::tests::decode(root);
    for name in ["sc_wt_disperse", "cs_wt_navpoint_end"] {
        assert_eq!(scenario.script(name).unwrap().kind(), 1);
    }
    let (_, groups) = super::super::tests::child(root, 0x158);
    let wt = groups
        .bytes
        .chunks_exact(0x24)
        .position(|g| g.starts_with(b"gr_wt_flood\0"))
        .unwrap();
    let group = 0x4000_0000 | wt as u32;
    let exe = xbe::Xbe::parse(bytes).unwrap();
    let mut catalog = hs::Catalog::from_xbe(&exe).unwrap();
    catalog.observe(&scenario).unwrap();
    let image = VmImage::from_xbe(&exe, &catalog).unwrap();
    // Early Warehouse entry suppresses the prompt. Otherwise the player
    // either gets close to the flag or enters Warehouse from farther away.
    for (entry, approach, section) in [(700, false, 1), (1190, false, 2), (i32::MAX, true, 1)] {
        let mut host = RecordingEngine::new(Policy::Neutral);
        host.keep = 16384;
        let mut vm = Vm::new(&scenario, &catalog, &image);
        vm.bindings
            .bind(38, Box::new(|_, _| Ok(Cell::from_short(1))));
        // A late crossing must survive restore independently of the marker.
        vm.bindings.bind(
            510,
            Box::new(move |engine, _| {
                Ok(Cell::from_short(if !approach && engine.game_time() < 900 {
                    0
                } else {
                    section
                }))
            }),
        );
        vm.bindings.bind(
            33,
            Box::new(move |engine, call| {
                let t = engine.game_time();
                Ok(Cell::from_bool(match call.arguments[0].short() {
                    v @ 30..=43 => t >= i32::from(v),
                    44 | 45 => t >= entry,
                    _ => false,
                }))
            }),
        );
        let history = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = history.clone();
        vm.bindings.bind(
            326,
            Box::new(move |engine, call| {
                let tick = engine.game_time();
                if call.arguments[0].0 == group {
                    seen.lock().unwrap().push(tick);
                    Ok(Cell::from_short(if tick < 560 { 6 } else { 5 }))
                } else {
                    Ok(Cell::from_short(0))
                }
            }),
        );
        vm.bindings.bind(
            115,
            Box::new(move |engine, call| {
                assert_eq!(call.arguments[1].short(), 35);
                Ok(Cell::from_real(if approach && engine.game_time() >= 1190 {
                    1.0
                } else {
                    1.1
                }))
            }),
        );
        assert_eq!(vm.initialize(&mut host).unwrap(), Pass::Done);
        for tick in 0..=1210 {
            host.time = tick;
            assert_eq!(vm.update(&mut host), Pass::Done);
            assert!(vm.faults().is_empty(), "{:?}", vm.faults());
            if matches!(tick, 545 | 800 | 1180) {
                let saved = vm.export_state().encode();
                vm.import_state(VmState::decode(&saved).unwrap()).unwrap();
            }
        }
        let history = history.lock().unwrap();
        let last_wave = host
            .log
            .iter()
            .find(|c| c.index == 290 && c.arguments == [14])
            .unwrap();
        assert!((5..=6).contains(&(history[0] - last_wave.tick)));
        assert!(history.windows(2).all(|p| p[1] - p[0] == 5));
        let released = *history.last().unwrap();
        assert!((560..565).contains(&released));
        let orders = host
            .log
            .iter()
            .filter(|c| c.index == 333)
            .collect::<Vec<_>>();
        if section == 1 {
            assert_eq!(orders.len(), 1);
            assert_eq!(orders[0].arguments[0], group);
            assert_eq!(orders[0].arguments[1] as u16, 0);
            let due = if approach { released } else { 900 };
            assert!((due..=due + 1).contains(&orders[0].tick));
        } else {
            assert!(orders.is_empty());
        }
        let calls = host
            .log
            .iter()
            .filter(|c| matches!(c.index, 638 | 642))
            .collect::<Vec<_>>();
        if entry == 700 {
            assert!(calls.is_empty());
        } else {
            assert_eq!(calls.len(), 2);
            assert_eq!(calls[0].index, 638);
            assert_eq!(calls[0].arguments, [0, 0xffff_0001, 35, 0.55f32.to_bits()]);
            assert!((600..=601).contains(&(calls[0].tick - released)));
            assert_eq!(calls[1].index, 642);
            assert_eq!(calls[1].arguments, [0xffff_0001, 35]);
            assert!((1190..1195).contains(&calls[1].tick));
        }
    }
}
