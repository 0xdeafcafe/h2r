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
    assert_eq!(plan.retiring_folders, [26, 14, 11]);
    let retired = plan.retiring_placements(&mission).unwrap();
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
        plan.doors
            .iter()
            .map(|d| (d.zone, d.fully_active, d.machine, d.mask, d.position))
            .collect::<Vec<_>>(),
        [
            (0, false, 1, 3, 0.75),
            (0, true, 1, 3, 0.75),
            (1, false, 1, 3, 0.75),
            (1, true, 46, 12, 0.0),
            (2, false, 1, 3, 0.0),
            (2, false, 46, 12, 0.0),
            (2, false, 49, 6, 1.0)
        ]
    );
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
