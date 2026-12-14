use super::*;

#[test]
fn transitions_keep_shared_members_and_distinguish_replacement() {
    let switch = Switch {
        from: 9,
        to: 3,
        from_mask: 0b0011,
        to_mask: 0b1010,
        members: Vec::new(),
        prepare: Vec::new(),
        commit: Vec::new(),
    };
    assert_eq!(switch.retained(), 0b0010);
    assert_eq!(switch.added(), 0b1000);
    assert_eq!(switch.removed(), 0b0001);
}

#[test]
#[ignore = "reads the Xbox 360 Floodgate map from H3_ISO"]
fn disc_flood_ship_handoff_retires_only_factory_arm_b_crates() {
    let image = || crate::tests::image().expect("set H3_ISO");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3050)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = workertown_to_warehouse(&set.main, &mission, &program).unwrap();
    let corridor = plan.corridor(&mission, &program).unwrap();
    assert_eq!(corridor.map(|d| (d.machine, d.mask, d.position)), [(0, 1, 0.875), (11, 2, 1.)]);
    let wh = program.script("gs_wh_doors", "static").unwrap();
    let value = &mut program.scripts[wh].root.args[1].args[1].kind;
    let original = std::mem::replace(value, Kind::Literal(0));
    assert!(plan.corridor(&mission, &program).is_err());
    program.scripts[wh].root.args[1].args[1].kind = original;
    let ship = &plan.floodship;
    let switch = &ship.switch;
    assert_eq!((switch.from, switch.to, switch.to_mask), (5, 6, 0xe0));
    assert_eq!(
        (switch.retained(), switch.added(), switch.removed()),
        (0xa0, 0x40, 0x10)
    );
    let entries = |v: &[EntryVolume]| {
        v.iter()
            .map(|e| (e.row, e.volume, e.teleport_vehicles))
            .collect::<Vec<_>>()
    };
    assert_eq!(entries(&switch.prepare), [(25, 28, false)]);
    assert_eq!(entries(&switch.commit), [(15, 18, false)]);
    assert_eq!((ship.dispatch.volume, ship.dispatch.interval), (90, 1));
    assert_eq!(ship.control, 77);
    let release = &plan.locks[12];
    assert_eq!(release.retiring_folders, [13]);
    let members = release.retiring_placements(&mission).unwrap();
    let crates = (0..=31)
        .chain(34..=36)
        .chain(83..=93)
        .chain([305, 369, 370, 371]);
    assert_eq!(members, crates.map(|i| ("crates", i)).collect::<Vec<_>>());
    assert!(plan.locks[13].doors.is_empty());
    // Retiring a folder before disabling the outgoing triggers changes the script.
    let lock = program.script("gs_lock_doors", "dormant").unwrap();
    program.scripts[lock].root.args.swap(64, 65);
    assert!(workertown_to_warehouse(&set.main, &mission, &program).is_err());
}

#[test]
#[ignore = "reads the Xbox 360 Floodgate map from H3_ISO"]
fn disc_workertown_to_warehouse() {
    let image = || crate::tests::image().expect("set H3_ISO");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3050)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let mut program = Program::read(&mission.scenario.root).unwrap();
    let plan = workertown_to_warehouse(&set.main, &mission, &program).unwrap();
    let switch = &plan.switch;
    assert_eq!((switch.from, switch.to), (0, 1));
    assert_eq!((switch.from_mask, switch.to_mask), (1, 0x87));
    assert_eq!(
        (switch.retained(), switch.added(), switch.removed()),
        (1, 0x86, 0)
    );
    assert_eq!(switch.members, mission.zone_members(1).unwrap());
    assert_eq!(
        switch
            .members
            .iter()
            .map(|m| m.bsp_index)
            .collect::<Vec<_>>(),
        [0, 1, 2, 7]
    );
    let entries = |v: &[EntryVolume]| v.iter().map(|e| (e.row, e.volume)).collect::<Vec<_>>();
    assert_eq!(entries(&switch.prepare), [(17, 20)]);
    assert_eq!(entries(&switch.commit), [(0, 3), (1, 4)]);
    assert_eq!(switch.commit[0].name_id, switch.commit[1].name_id);
    assert!(
        switch
            .prepare
            .iter()
            .chain(&switch.commit)
            .all(|e| !e.teleport_vehicles)
    );
    assert_eq!(
        (
            plan.retirement.from,
            plan.retirement.to,
            plan.retirement.removed()
        ),
        (1, 2, 1)
    );
    assert_eq!(entries(&plan.retirement.prepare), [(18, 21)]);
    assert_eq!(entries(&plan.retirement.commit), [(2, 5), (3, 6)]);
    let lake = &plan.lakebed;
    assert_eq!(
        (lake.switch.from, lake.switch.to, lake.switch.to_mask),
        (2, 3, 0x1c)
    );
    assert_eq!(lake.switch.retained(), 4);
    assert_eq!(entries(&lake.switch.prepare), [(19, 22), (20, 23)]);
    assert_eq!(entries(&lake.switch.commit), [(4, 7), (5, 8)]);
    assert_eq!((lake.encounter, lake.control_global), (269, 47));
    assert_eq!((lake.dispatch.volume, lake.dispatch.interval), (58, 1));
    assert_eq!(lake.objectives.len(), 10);
    for (step, n) in lake.objectives.iter().zip(1..=10) {
        assert_eq!((step.gate.volume, step.gate.interval), (58 + n, 1));
        assert!(step.alternative.is_none());
        assert_eq!(step.value, n as i16);
        assert_eq!(step.save, matches!(n, 1 | 3 | 5 | 7 | 9 | 10));
    }
    let factory = &plan.factory;
    assert_eq!(
        (
            factory.switch.from,
            factory.switch.to,
            factory.switch.to_mask
        ),
        (3, 4, 0x98)
    );
    assert_eq!(
        entries(&factory.switch.prepare),
        [(21, 24), (22, 25), (27, 114)]
    );
    assert_eq!(entries(&factory.switch.commit), [(6, 9), (7, 10)]);
    assert_eq!(
        (
            factory.encounter,
            factory.control_global,
            factory.dispatch.volume
        ),
        (283, 48, 69)
    );
    assert_eq!(factory.objectives.len(), 7);
    for (step, n) in factory.objectives.iter().zip(1..=7) {
        assert_eq!(
            (step.gate.volume, step.gate.interval, step.value),
            (69 + n, 1, n as i16)
        );
        assert!(step.save && step.alternative.is_none());
    }
    let lake_a = &plan.lake_a;
    assert_eq!(
        (lake_a.switch.from, lake_a.switch.to, lake_a.switch.to_mask),
        (4, 5, 0xb0)
    );
    assert_eq!(entries(&lake_a.switch.prepare), [(23, 26), (24, 27)]);
    assert_eq!(
        entries(&lake_a.switch.commit),
        (8..=14).map(|i| (i, i + 3)).collect::<Vec<_>>()
    );
    assert_eq!((lake_a.encounter, lake_a.control_global), (285, 49));
    assert_eq!(lake_a.dispatch.each_ref().map(|w| w.volume), [77, 78]);
    assert_eq!(lake_a.first.each_ref().map(|w| w.volume), [79, 80, 81]);
    assert_eq!(lake_a.rest.len(), 8);
    for (step, n) in lake_a.rest.iter().zip(2..=9) {
        assert_eq!(
            (step.gate.volume, step.gate.interval, step.value),
            (80 + n, 1, n as i16)
        );
        assert!(!step.save && step.alternative.is_none());
    }
    assert_eq!(
        lake_a
            .saves
            .each_ref()
            .map(|s| (s.script, s.after, s.interval)),
        [(287, 2, 1), (288, 6, 1)]
    );
    assert_eq!(plan.locks.len(), 14);
    for (i, phase) in plan.locks.iter().enumerate() {
        assert_eq!(
            (phase.zone, phase.fully_active, phase.interval),
            (i / 2, i % 2 == 1, 1)
        );
        if !matches!(i, 4 | 6 | 8 | 10 | 12) {
            assert!(phase.retiring_folders.is_empty());
        }
    }
    assert_eq!(plan.locks[8].retiring_folders, [21, 22]);
    assert_eq!(
        plan.locks[8].retiring_placements(&mission).unwrap().len(),
        55
    );
    assert_eq!(plan.locks[10].retiring_folders, [16, 17]);
    assert_eq!(
        plan.locks[10].retiring_placements(&mission).unwrap().len(),
        22
    );
    assert_eq!(plan.locks[6].retiring_folders, [25, 15, 12]);
    let warehouse = plan.locks[6].retiring_placements(&mission).unwrap();
    assert_eq!(warehouse.len(), 134);
    for (range, kind) in [(0..14, "bipeds"), (14..64, "scenery"), (64..134, "crates")] {
        assert!(warehouse[range].iter().all(|(block, _)| *block == kind));
    }
    assert_eq!(plan.locks[4].retiring_folders, [26, 14, 11]);
    let retired = plan.locks[4].retiring_placements(&mission).unwrap();
    assert_eq!(retired.len(), 138);
    for (range, kind) in [(0..11, "bipeds"), (11..39, "scenery"), (39..138, "crates")] {
        assert!(retired[range].iter().all(|(block, _)| *block == kind));
    }
    assert_eq!(
        (plan.startup, plan.encounter, plan.control_global),
        (258, 262, 45)
    );
    assert_eq!(
        (
            plan.last_save.value,
            plan.last_save.gate.volume,
            plan.last_save.save
        ),
        (13, 42, true)
    );
    assert_eq!(
        (
            plan.last_gate.value,
            plan.last_gate.gate.volume,
            plan.last_gate.save
        ),
        (14, 43, false)
    );
    assert_eq!((plan.dispatch.volume, plan.dispatch.interval), (44, 1));
    assert_eq!(plan.transition_global, 46);
    assert_eq!(plan.warehouse.len(), 13);
    for (step, n) in plan.warehouse.iter().zip(1..=13) {
        assert_eq!(step.gate.volume, 44 + n);
        assert_eq!(step.gate.interval, 1);
        assert_eq!(step.value, n as i16);
        assert_eq!(step.save, matches!(n, 1 | 3 | 5 | 7 | 9 | 11 | 12 | 13));
        assert_eq!(step.alternative.is_some(), n == 13);
    }
    let exit = &plan.warehouse[12];
    assert_eq!(exit.name, "tv_wh_13a");
    let (name, other) = exit.alternative.as_ref().unwrap();
    assert_eq!(name, "tv_wh_13b");
    assert_eq!((other.volume, other.interval), (120, 1));
    assert_eq!(other.expression, exit.gate.expression);
    assert_eq!(plan.transition.len(), 7);
    for (step, n) in plan.transition.iter().zip(1..=7) {
        assert_eq!(step.gate.volume, 90 + n);
        assert_eq!(step.gate.interval, 1);
        assert_eq!(step.value, n as i16);
        assert!(!step.save && step.alternative.is_none());
    }
    assert_eq!(
        plan.locks
            .iter()
            .flat_map(|p| p.doors.iter().map(move |d| (
                p.zone,
                p.fully_active,
                d.machine,
                d.mask,
                d.position
            )))
            .collect::<Vec<_>>(),
        [
            (0, false, 1, 3, 0.75),
            (0, true, 1, 3, 0.75),
            (1, false, 1, 3, 0.75),
            (1, true, 46, 12, 0.0),
            (2, false, 1, 3, 0.0),
            (2, false, 46, 12, 0.0),
            (2, false, 49, 6, 1.0),
            (3, false, 46, 12, 0.0),
            (3, false, 49, 6, 0.0),
            (3, true, 46, 12, 1.0),
            (3, true, 27, 24, 0.85),
            (3, true, 31, 48, 0.0),
            (4, false, 46, 12, 0.0),
            (4, false, 27, 24, 0.85),
            (4, false, 31, 48, 0.0),
            (5, false, 27, 24, 0.0),
            (5, true, 31, 48, 0.65),
            (6, false, 31, 48, 0.0),
        ]
    );
    // The Factory save at five follows the navpoint wake. It is not
    // conditional on the result of that script.
    let i = program.scripts[factory.encounter]
        .root
        .args
        .iter()
        .position(|e| e.id == factory.objectives[4].gate.expression)
        .unwrap();
    program.scripts[factory.encounter]
        .root
        .args
        .swap(i + 3, i + 4);
    assert!(workertown_to_warehouse(&set.main, &mission, &program).is_err());
    program.scripts[factory.encounter]
        .root
        .args
        .swap(i + 3, i + 4);
    let save = lake_a.saves[1].script;
    program.scripts[save].root.args.swap(0, 1);
    assert!(workertown_to_warehouse(&set.main, &mission, &program).is_err());
    program.scripts[save].root.args.swap(0, 1);
    // An entry save after the first objective is not the original entry save.
    let body = &mut program.scripts[lake.encounter].root.args;
    let entry = body.iter().position(|e| e.id == lake.entry_save).unwrap();
    body.swap(entry, entry + 1);
    assert!(workertown_to_warehouse(&set.main, &mission, &program).is_err());
    program.scripts[lake.encounter]
        .root
        .args
        .swap(entry, entry + 1);
    // A second arm whose token disagrees with its volume index is invalid.
    let body = &mut program.scripts[plan.encounter].root.args;
    let index = body
        .iter()
        .position(|e| e.id == exit.gate.expression)
        .unwrap();
    let arg = &mut body[index].args[0].args[1].args[0];
    let original = arg.kind;
    arg.kind = Kind::Literal(0x0039_ffff);
    assert!(workertown_to_warehouse(&set.main, &mission, &program).is_err());
    program.scripts[plan.encounter].root.args[index].args[0].args[1].args[0].kind = original;
    // An insertion-only wake must never be interpreted as the continuous path.
    let gate = program.scripts[plan.startup]
        .root
        .args
        .iter_mut()
        .find(|e| e.id == plan.dispatch.expression)
        .unwrap();
    gate.args[0].args[1].args[1].kind = Kind::Literal(0x0001_ffff);
    assert!(workertown_to_warehouse(&set.main, &mission, &program).is_err());
}

#[test]
#[ignore = "reads the Tsavo Highway zone changes from H3_ISO"]
fn disc_tsavo_forward_vehicle_transfers() {
    let image = || crate::tests::image().expect("set H3_ISO");
    let entry = crate::campaign::inventory(image())
        .unwrap()
        .into_iter()
        .find(|e| e.info.map_id == 3030)
        .unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let opening = crate::campaign::mission_opening(&set.main, &mission).unwrap();
    let mut steps = opening_switches(&set.main, &mission, &opening).unwrap();
    assert_eq!(steps.len(), 3);
    for (i, step) in steps.iter().enumerate() {
        assert_eq!((step.from, step.to), (i, i + 1));
        assert_eq!((step.from_mask, step.to_mask), (3 << i, 6 << i));
        assert_eq!(step.vehicle_member().unwrap(), Some(i + 1));
        assert_eq!(step.prepare.len(), 1);
        assert_eq!(
            (step.prepare[0].row, step.prepare[0].volume),
            (9 + i, 97 + i)
        );
        let expected = [0..2, 2..4, 4..5];
        assert!(
            step.commit
                .iter()
                .map(|v| (v.row, v.volume))
                .eq(expected[i].clone().map(|v| (v, v)))
        );
    }
    steps[0].commit[0].teleport_vehicles = false;
    assert!(steps[0].vehicle_member().is_err());
    steps[1].from_mask = steps[1].to_mask;
    assert!(steps[1].vehicle_member().is_err());
}


#[test]
#[ignore = "reads Sierra 117 zone changes from H3_ISO"]
fn disc_sierra_forward_route_reaches_the_dam() {
    let image = || crate::tests::image().expect("set H3_ISO");
    let entry = crate::campaign::inventory(image()).unwrap().into_iter()
        .find(|e| e.info.map_id == 3010).unwrap();
    let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
    let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
    let opening = crate::campaign::mission_opening(&set.main, &mission).unwrap();
    let steps = opening_switches(&set.main, &mission, &opening).unwrap();
    let expected: &[(usize, usize, &[usize], &[usize])] = &[
        (1, 2, &[1], &[2]),
        (2, 3, &[3], &[4]),
        (3, 4, &[5, 6], &[7]),
        (4, 5, &[8, 9, 10, 160], &[11]),
        (5, 6, &[12, 161], &[13]),
        (6, 7, &[14, 15, 16], &[17]),
        (7, 9, &[18], &[19, 162]),
        (9, 10, &[20], &[21, 22]),
    ];
    assert_eq!(steps.len(), expected.len());
    for (step, &(from, to, prepare, commit)) in steps.iter().zip(expected) {
        assert_eq!((step.from, step.to), (from, to));
        assert!(step.prepare.iter().map(|v| v.volume).eq(prepare.iter().copied()));
        assert!(step.commit.iter().map(|v| v.volume).eq(commit.iter().copied()));
        assert_eq!(step.vehicle_member().unwrap(), None);
        assert_ne!(step.retained(), 0);
    }
    let program = Program::read(&mission.scenario.root).unwrap();
    let route = program.mission_route(&set.main, &mission).unwrap();
    assert!(route.zones.iter().any(|(site, action)|
        program.scripts[site.script].name == "ins_brute_ambush"
            && matches!(action, crate::campaign::scripts::ZoneAction::Switch(9))));
    assert!(!route.triggers.iter().any(|row| row.commit == Some(8)));
}
