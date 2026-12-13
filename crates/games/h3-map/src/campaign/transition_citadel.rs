//! The introductory beach and gameplay beach share every structure.
//! Their automatic changes remain distinct from the tower's return gates.
use super::*;
use crate::campaign::Opening;

#[path = "transition_citadel_flight.rs"]
pub(super) mod flight;

fn lock_dispatch(program: &Program, main: usize, zone: usize) -> Result<()> {
    let lock = program.script("locka_start", "dormant")?;
    let mut gates =
        program.scripts[main].root.args.windows(2).filter(|pair| {
            pair[1].builtin("if") && pair[1].args.get(1).is_some_and(|e| e.wakes(lock))
        });
    let (Some([wait, wake]), None) = (gates.next(), gates.next()) else {
        return Err(invalid("missing first tower dispatch"));
    };
    let either = wait.arg(0)?;
    let active = either.arg(0)?;
    let skip = either.arg(1)?;
    let guard = wake.arg(0)?;
    if !wait.builtin("sleep_until")
        || wait.args.len() != 2
        || wait.arg(1)?.short() != Some(1)
        || !either.builtin("or")
        || either.args.len() != 2
        || !active.builtin("=")
        || active.args.len() != 2
        || !active.arg(0)?.builtin("current_zone_set_fully_active")
        || !active.arg(0)?.args.is_empty()
        || active.arg(1)?.kind != Kind::Literal(zone as u32)
        || wake.args.len() != 2
        || !skip.builtin(">=")
        || !guard.builtin("<=")
        || !skip.arg(0)?.named("g_insertion_index")
        || !matches!(skip.arg(0)?.kind, Kind::Global(_))
        || skip.arg(0)?.kind != guard.arg(0)?.kind
        || [skip, guard]
            .iter()
            .any(|e| e.args.len() != 2 || e.args[1].short() != Some(5))
    {
        return Err(invalid("unexpected first tower activation"));
    }
    Ok(())
}

pub(super) fn read<R: Read + Seek>(
    map: &H3Map<R>,
    mission: &Mission,
    opening: &Opening,
    program: &Program,
) -> Result<Vec<Switch>> {
    let intro = zone(mission, "set_beach_cin")?;
    let beach = zone(mission, "set_beach")?;
    let tower = zone(mission, "set_cell_a_int")?;
    if opening.zone_index != intro
        || mission.zone_members(intro)? != opening.members
        || mission.zone_members(beach)? != opening.members
        || mission.zones[beach].mask != 7
        || mission.zones[tower].mask != 0x1c
    {
        return Err(invalid("unexpected Covenant beach or first tower geometry"));
    }
    let main = program.script("mission_citadel", "startup")?;
    lock_dispatch(program, main, tower)?;
    let route = program.mission_route(map, mission)?;
    let mut to_beach = route.automatic_switch(mission, intro, beach)?;
    let mut to_tower = route.automatic_switch(mission, beach, tower)?;
    let rows = fields(&mission.scenario.root).block("zone_set_switch_trigger_volumes")?;
    let check = |entries: &[EntryVolume], names: &[(&str, bool)]| -> Result<()> {
        if entries.len() != names.len() {
            return Err(invalid("incomplete Covenant transfer"));
        }
        for (entry, &(name, vehicle)) in entries.iter().zip(names) {
            if map.string_id(entry.name_id) != Some(name)
                || fields(&rows[entry.row]).int("flags")? != i64::from(vehicle)
            {
                return Err(invalid(format!("expected Covenant trigger {name}")));
            }
        }
        Ok(())
    };
    check(
        &to_beach.prepare,
        &[
            ("begin_zone_set:set_beach:*", true),
            ("begin_zone_set:set_beach:old", false),
            ("begin_zone_set:set_beach:backtrack", false),
            ("begin_zone_set:set_beach:02:*", true),
        ],
    )?;
    check(
        &to_beach.commit,
        &[
            ("zone_set:set_beach:02", false),
            ("zone_set:set_beach:01", false),
        ],
    )?;
    check(
        &to_tower.prepare,
        &[
            ("begin_zone_set:set_cell_a_int:*", true),
            ("begin_zone_set:set_cell_a_int", false),
        ],
    )?;
    check(&to_tower.commit, &[("zone_set:set_cell_a_int", false)])?;

    // Only direct startup calls before insertion select the outbound
    // boxes. The tower return thread changes them after tower1_switch.
    let start = program.script("start", "static")?;
    let startup = &program.scripts[main].root.args;
    let before = startup
        .iter()
        .position(|e| e.builtin("if") && e.args.get(1).is_some_and(|a| a.kind == Kind::Call(start)))
        .ok_or_else(|| invalid("missing Covenant insertion dispatch"))?;
    let disabled = [to_beach.prepare[0].name_id, to_tower.prepare[1].name_id];
    let mut seen = Vec::new();
    for (site, action) in &route.zones {
        let ZoneAction::Enable { name_id, enabled } = action else {
            continue;
        };
        if site.script != main
            || ![&to_beach, &to_tower].iter().any(|step| {
                step.prepare
                    .iter()
                    .chain(&step.commit)
                    .any(|v| v.name_id == *name_id)
            })
        {
            continue;
        }
        if *enabled || !startup[..before].iter().any(|e| e.id == site.call.id) {
            return Err(invalid("conditional Covenant trigger change"));
        }
        seen.push(*name_id);
    }
    if seen != disabled {
        return Err(invalid("unexpected Covenant outbound trigger state"));
    }
    for step in [&mut to_beach, &mut to_tower] {
        step.prepare.retain(|v| !disabled.contains(&v.name_id));
    }
    let upper = zone(mission, "set_cell_a_int02")?;
    let ascent = route.automatic_switch(mission, tower, upper)?;
    if ascent.to_mask != 0x318 || ascent.retained() != 0x18 {
        return Err(invalid("unexpected first tower lift geometry"));
    }
    check(
        &ascent.prepare,
        &[("begin_zone_set:set_cell_a_int02", false)],
    )?;
    check(&ascent.commit, &[("zone_set:set_cell_a_int02", false)])?;
    // The return uses the existing arrival slots. A repeated target here
    // would allocate a second set of devices and bypass the objective.
    let generator = super::super::squads::tower::read(map, mission, program)?;
    let flight = flight::waterfront(map, mission, program, &route, generator.flag)?;
    let interior = zone(mission, "set_cell_c_int")?;
    let cell = route.automatic_switch(mission, flight.to, interior)?;
    check(&cell.prepare, &[("begin_zone_set:set_cell_c_int:*", true)])?;
    check(&cell.commit, &[("zone_set:set_cell_c_int", false)])?;
    let index = control(program, "g_insertion_index")?;
    let c = program.script("cellc_start", "dormant")?;
    let lock = program.script("lockc_start", "dormant")?;
    let (gate, active) = dispatch(startup, index, c, lock, 8)?;
    // The route inventory includes alternate insertions, console helpers
    // and the later generator reset. None disables the continuous approach.
    let advance = program.script("ins_citadel_adv", "static")?;
    let reset = program.script("lockc02_start", "dormant")?;
    let teleport = program.script("teleport_tank_run", "static")?;
    let prepare = cell.prepare[0].name_id;
    let commit = cell.commit[0].name_id;
    let mut disables = Vec::new();
    for (site, action) in &route.zones {
        let ZoneAction::Enable { name_id, enabled } = action else {
            continue;
        };
        if *name_id == prepare || *name_id == commit {
            let index = program.scripts[site.script]
                .root
                .args
                .iter()
                .position(|e| e.id == site.call.id);
            disables.push((site.script, index, *name_id, *enabled));
        }
    }
    if (
        cell.from,
        cell.to,
        cell.retained(),
        cell.added(),
        cell.removed(),
    ) != (5, 6, 0x20, 0xc0, 3)
        || gate.arg(1)?.short() != Some(1)
        || !active.builtin("=")
        || !matches!(active.args.as_slice(), [get, zone]
            if get.builtin("current_zone_set_fully_active") && get.args.is_empty()
            && zone.kind == Kind::Literal(interior as u32))
        || disables
            != [
                (advance, Some(31), commit, false),
                (advance, Some(32), prepare, false),
                (reset, Some(48), commit, false),
                (reset, Some(49), prepare, false),
                (teleport, Some(7), commit, false),
            ]
    {
        return Err(invalid(
            "unexpected third tower approach or insertion guard",
        ));
    }
    let high = zone(mission, "set_cell_c_int02")?;
    let rise = route.automatic_switch(mission, interior, high)?;
    check(&rise.prepare, &[("begin_zone_set:set_cell_c_int02", false)])?;
    check(&rise.commit, &[("zone_set:set_cell_c_int02", false)])?;
    // Only the post-generator reset turns off the lift preparation.
    let mut controls = Vec::new();
    for (site, action) in &route.zones {
        if let ZoneAction::Enable { name_id, enabled } = action
            && [rise.prepare[0].name_id, rise.commit[0].name_id].contains(name_id)
        {
            controls.push((site.script, site.call.id, *name_id, *enabled));
        }
    }
    if (
        rise.from,
        rise.to,
        rise.retained(),
        rise.added(),
        rise.removed(),
    ) != (6, 7, 0xc0, 0x200, 0x20)
        || controls
            != [(
                reset,
                program.scripts[reset].root.arg(50)?.id,
                rise.prepare[0].name_id,
                false,
            )]
    {
        return Err(invalid("unexpected third lift trigger state or geometry"));
    }
    Ok(vec![to_beach, to_tower, ascent, flight, cell, rise])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "reads The Covenant from H3_ISO"]
    fn disc_citadel_uses_outbound_triggers_until_the_first_tower() {
        let image = || crate::tests::image().expect("set H3_ISO");
        let entry = crate::campaign::inventory(image())
            .unwrap()
            .into_iter()
            .find(|e| e.info.scenario == "100_citadel")
            .unwrap();
        let mut set = crate::disc::open_set(|| Ok(image()), &entry.info.scenario).unwrap();
        let mission = crate::campaign::read_mission(&mut set.main, &entry).unwrap();
        let opening = crate::campaign::mission_opening(&set.main, &mission).unwrap();
        let changes = opening_switches(&set.main, &mission, &opening).unwrap();
        let [beach, tower, upper, flight, cell, rise] = changes.as_slice() else {
            panic!("expected the first tower and waterfront")
        };
        let rows = |v: &[EntryVolume]| {
            v.iter()
                .map(|e| (e.row, e.volume, e.teleport_vehicles))
                .collect::<Vec<_>>()
        };
        assert_eq!((beach.from, beach.to, tower.from, tower.to), (1, 2, 2, 3));
        assert_eq!(beach.members, opening.members);
        assert_eq!(
            rows(&beach.prepare),
            [(22, 212, false), (27, 239, false), (28, 240, true)]
        );
        assert_eq!(rows(&beach.commit), [(9, 170, false), (23, 213, false)]);
        assert_eq!(rows(&tower.prepare), [(0, 0, true)]);
        assert_eq!(rows(&tower.commit), [(1, 1, false)]);
        assert_eq!(
            (tower.retained(), tower.added(), tower.removed()),
            (4, 24, 3)
        );
        assert_eq!((upper.from, upper.to), (3, 4));
        assert_eq!(rows(&upper.prepare), [(4, 35, false)]);
        assert_eq!(rows(&upper.commit), [(10, 171, false)]);
        assert!(beach.vehicle_member().unwrap().is_none());
        assert!(tower.vehicle_member().unwrap().is_none());
        assert_eq!((flight.from, flight.to), (2, 5));
        assert_eq!(
            (flight.retained(), flight.removed(), flight.added()),
            (3, 4, 32)
        );
        assert_eq!(rows(&flight.prepare), [(7, 69, true)]);
        assert_eq!(rows(&flight.commit), [(11, 172, false)]);
        assert_eq!(flight.vehicle_member().unwrap(), None);
        assert_eq!((cell.from, cell.to, cell.retained()), (5, 6, 0x20));
        assert_eq!(rows(&cell.prepare), [(6, 51, true)]);
        assert_eq!(rows(&cell.commit), [(12, 183, false)]);
        assert_eq!(cell.vehicle_member().unwrap(), None);
        assert_eq!(rows(&rise.prepare), [(17, 188, false)]);
        assert_eq!(rows(&rise.commit), [(5, 40, false)]);
        assert_eq!(rise.vehicle_member().unwrap(), None);
        assert_eq!(
            flight
                .members
                .iter()
                .map(|m| m.bsp_index)
                .collect::<Vec<_>>(),
            [0, 1, 5]
        );

        let mut program = Program::read(&mission.scenario.root).unwrap();
        let top = program.script("locka02_start", "dormant").unwrap();
        for (statement, index, bad) in [(23, 1, 0x00ff_ffff), (25, 1, 0x01ff_ffff), (9, 1, 0)] {
            let original = program.scripts[top].root.args[statement].args[index].kind;
            program.scripts[top].root.args[statement].args[index].kind = Kind::Literal(bad);
            assert!(read(&set.main, &mission, &opening, &program).is_err());
            program.scripts[top].root.args[statement].args[index].kind = original;
        }
        let reset = program.script("lockc02_start", "dormant").unwrap();
        let main = program.script("mission_citadel", "startup").unwrap();
        let flight = program.script("cellb_start", "dormant").unwrap();
        let spawn = program.script("spawn_air_forces", "dormant").unwrap();
        let pilot = program
            .script("cell_b_hornet01a_init_cs", "command_script")
            .unwrap();
        // Reject a different generator, alternate driver, passenger seat,
        // extra co-op craft at two players, or fabricated landing point.
        for (script, path, bad) in [
            (main, &[59, 0, 0][..], Kind::Literal(1)),
            (main, &[63, 0, 0, 1], Kind::Literal(5)),
            (reset, &[49, 1], Kind::Literal(0x01ff_ffff)),
            (reset, &[50, 1], Kind::Literal(0x01ff_ffff)),
            (flight, &[0, 0, 0, 0, 0], Kind::Literal(0x805e_0000)),
            (flight, &[0, 0, 2, 1], Kind::Literal(0)),
            (flight, &[30, 0, 1], Kind::Literal(4)),
            (spawn, &[35, 0, 1], Kind::Literal(2)),
            (pilot, &[4, 0], Kind::Literal(27)),
            (pilot, &[6, 1], Kind::Literal(0x1_0028)),
        ] {
            let replace = |p: &mut Program, value| {
                let mut e = &mut p.scripts[script].root;
                for &i in path {
                    e = &mut e.args[i];
                }
                std::mem::replace(&mut e.kind, value)
            };
            let original = replace(&mut program, bad);
            assert!(
                read(&set.main, &mission, &opening, &program).is_err(),
                "{script} {path:?}"
            );
            replace(&mut program, original);
        }
        use crate::campaign::squads::cell_c;
        let beach = program.script("cellc_start", "dormant").unwrap();
        let tower = program.script("lockc_start", "dormant").unwrap();
        let safe = program.script("lock_c01_saves", "dormant").unwrap();
        let cell = cell_c::read(&set.main, &mission, &program).unwrap();
        assert_eq!(
            cell.actors
                .squads
                .iter()
                .map(|s| s.index)
                .collect::<Vec<_>>(),
            [
                155, 168, 169, 149, 56, 73, 189, 95, 96, 97, 98, 101, 102, 186, 55
            ]
        );
        for (script, path, bad) in [
            (beach, &[15, 0, 1, 0, 0][..], Kind::Literal(0x20000037)),
            (beach, &[15, 1], Kind::Literal(1 << 16)),
            (beach, &[9, 0, 0], Kind::Literal(66 << 16)),
            (tower, &[30, 0, 1, 0], Kind::Literal(81 << 16)),
            (tower, &[25, 0], Kind::Literal(5 << 16)),
            (safe, &[0, 0, 2, 0, 1], Kind::Literal(0)),
        ] {
            let replace = |p: &mut Program, value| {
                let mut e = &mut p.scripts[script].root;
                for &i in path {
                    e = &mut e.args[i];
                }
                std::mem::replace(&mut e.kind, value)
            };
            let original = replace(&mut program, bad);
            assert!(
                cell_c::read(&set.main, &mission, &program).is_err(),
                "{script} {path:?}"
            );
            replace(&mut program, original);
        }
        use crate::campaign::squads::tower::third;
        let high = third::read(&set.main, &mission, &program).unwrap();
        assert_eq!(high.devices, [137, 171, 139, 128, 131, 126]);
        assert_eq!(high.tests, [41, 103, 114]);
        assert_eq!(
            high.actors
                .squads
                .iter()
                .map(|s| s.index)
                .collect::<Vec<_>>(),
            [103, 125, 232]
        );
        assert_eq!(
            high.actors
                .squads
                .iter()
                .flat_map(|s| s.fireteams.iter().map(|t| t.count))
                .collect::<Vec<_>>(),
            [1, 0, 2, 2]
        );
        let setup = program.script("lock_c_elevator_setup", "dormant").unwrap();
        let control = program
            .script("lock_c_elevator_control", "dormant")
            .unwrap();
        let init = program.script("lockc02_init_cs", "command_script").unwrap();
        for (script, path, bad) in [
            (tower, &[6, 0][..], Kind::Script(safe)),
            (setup, &[3, 2], Kind::Literal(0x0089_ffff)),
            (control, &[0, 0, 5, 2, 0], Kind::Global(0)),
            (init, &[1, 0, 1], Kind::Literal(0)),
            (reset, &[8, 0], Kind::Literal(0x2000_007d)),
            (reset, &[11, 0, 0, 0], Kind::Literal(0xbfff_000d)),
            (reset, &[17, 0, 0, 0], Kind::Literal(0x008b_ffff)),
            (reset, &[21, 0, 0, 0], Kind::Literal(0x007e_ffff)),
            (reset, &[24, 1], Kind::Literal(0x00ff_ffff)),
        ] {
            let replace = |p: &mut Program, value| {
                let mut e = &mut p.scripts[script].root;
                for &i in path {
                    e = &mut e.args[i];
                }
                std::mem::replace(&mut e.kind, value)
            };
            let original = replace(&mut program, bad);
            assert!(
                third::read(&set.main, &mission, &program).is_err(),
                "{script} {path:?}"
            );
            replace(&mut program, original);
        }
        use crate::campaign::squads::tower::crash;
        let scene = crash::read(&set.main, &mission, &program).unwrap();
        assert_eq!(scene.exit.members, changes[4].members);
        assert_eq!(rows(&scene.exit.prepare), [(18, 189, false)]);
        assert_eq!(rows(&scene.exit.commit), [(8, 165, false)]);
        assert_eq!(scene.chunks, [132, 133, 134, 135, 136, 137]);
        assert_eq!(scene.objects, [156, 159, 162, 92, 153, 97, 96, 99, 142]);
        assert_eq!(
            scene
                .actors
                .squads
                .iter()
                .map(|s| s.index)
                .collect::<Vec<_>>(),
            [67, 68, 69, 71, 72]
        );
        assert_eq!(scene.actors.squads[0].fireteams[0].index, 1);
        let respawn = program.script(crash::REINFORCEMENT, "dormant").unwrap();
        assert_eq!(scene.exterior, 48);
        assert_eq!(scene.actors.squads[3].fireteams.len(), 1);
        assert_eq!(
            scene.actors.squads[4]
                .fireteams
                .iter()
                .map(|t| (t.count, t.starts.len()))
                .collect::<Vec<_>>(),
            [(2, 2), (3, 4), (2, 2)]
        );
        for (script, path, bad) in [
            (main, &[41, 1][..], Kind::Literal(0x01ff_ffff)),
            (reset, &[32, 0], Kind::Literal(1)),
            (reset, &[32, 1, 17, 0], Kind::Literal(0x2000_0044)),
            (reset, &[32, 2, 3, 0], Kind::Literal(32)),
            (reset, &[32, 2, 4, 2], Kind::Literal(0x0003_ffff)),
            (reset, &[32, 2, 5, 0], Kind::Literal(0x009c_ffff)),
            (reset, &[47, 1], Kind::Literal(0x00ff_ffff)),
            (reset, &[58, 0], Kind::Literal(0x0001_ffff)),
            (reset, &[59, 0, 1, 0, 0], Kind::Literal(0xbfff_0010)),
            (reset, &[61, 0, 0], Kind::Literal(48 << 16)),
            (respawn, &[0, 0], Kind::Literal(1 << 16)),
            (respawn, &[1, 0, 0, 0], Kind::Literal(0x2000_0048)),
            (respawn, &[1, 0, 1, 0], Kind::Literal(120 << 16)),
            (respawn, &[1, 0, 2, 0, 0, 0], Kind::Literal(0xbfff_0010)),
            (respawn, &[1, 0, 2, 0, 1], Kind::Literal(21 << 16)),
            (respawn, &[1, 0, 3, 0, 0], Kind::Literal(0xa000_0011)),
            (respawn, &[1, 0, 3, 1], Kind::Literal(1 << 16)),
            (reset, &[32, 1, 5, 0], Kind::Builtin),
            (reset, &[67, 0], Kind::Script(reset)),
            (reset, &[68, 0, 0], Kind::Literal(165 << 16 | 0xffff)),
            (reset, &[68, 1], Kind::Literal(1 << 16)),
            (reset, &[69, 0], Kind::Literal(0x2000_0047)),
        ] {
            let replace = |p: &mut Program, value| {
                let mut e = &mut p.scripts[script].root;
                for &i in path {
                    e = &mut e.args[i];
                }
                std::mem::replace(&mut e.kind, value)
            };
            let original = replace(&mut program, bad);
            assert!(
                crash::read(&set.main, &mission, &program).is_err(),
                "{script} {path:?}"
            );
            replace(&mut program, original);
        }
        let load = program.script("cell_b_hornet_loadup", "dormant").unwrap();
        flight::read_hornets(&set.main, &mission, &program).unwrap();
        for (script, path, bad) in [
            (spawn, &[4, 0, 1][..], Kind::Literal(0x01ff_ffff)),
            (pilot, &[9, 0], Kind::Literal(60 << 16)),
            (pilot, &[8, 0, 1, 0, 0], Kind::Literal(0x805e_0000)),
            (load, &[5, 1, 0, 0], Kind::Literal(15 << 16)),
            (load, &[11, 1, 0], Kind::Literal(0x80ab_0000)),
            (flight, &[29, 0], Kind::Literal(0x2000_00ab)),
        ] {
            let replace = |p: &mut Program, value| {
                let mut e = &mut p.scripts[script].root;
                for &i in path {
                    e = &mut e.args[i];
                }
                std::mem::replace(&mut e.kind, value)
            };
            let original = replace(&mut program, bad);
            assert!(
                flight::read_hornets(&set.main, &mission, &program).is_err(),
                "{script} {path:?}"
            );
            replace(&mut program, original);
        }
        let disable = program.scripts[main]
            .root
            .args
            .iter()
            .position(|e| {
                e.builtin("zone_set_trigger_volume_enable")
                    && e.args[0].named("begin_zone_set:set_cell_a_int")
            })
            .unwrap();
        let original = program.scripts[main].root.args[disable].args[1].kind;
        program.scripts[main].root.args[disable].args[1].kind = Kind::Literal(0x01ff_ffff);
        assert!(read(&set.main, &mission, &opening, &program).is_err());
        program.scripts[main].root.args[disable].args[1].kind = original;
        let lock = program.script("locka_start", "dormant").unwrap();
        let at = program.scripts[main]
            .root
            .args
            .iter()
            .position(|e| e.builtin("if") && e.args.get(1).is_some_and(|e| e.wakes(lock)))
            .unwrap();
        program.scripts[main].root.args[at - 1].args[0].args[0].args[1].kind = Kind::Literal(2);
        assert!(read(&set.main, &mission, &opening, &program).is_err());
    }
}
