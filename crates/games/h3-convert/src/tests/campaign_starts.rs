//! Campaign structure checks on the Xbox 360 disc. The four scenario starts
//! and the scripted arrival can differ, even in the same zone set. Test
//! each source BSP before combining the active geometry and lighting.
use super::{halo2_globals, iso_path, structure, trace_written};
use h1_convert::{collision::locate, query::first_hit};
use h3_map::{campaign, disc, tag::Struct};
use std::fs::File;
use std::io::BufReader;

// A vehicle point is the authored pilot or driver, never a passenger seat.
enum Arrival {
    Starts,
    Flags(&'static str),
    Vehicle(&'static str),
    FlagsThenVehicle(&'static str, &'static str),
}

fn position(row: &Struct) -> [f32; 3] {
    row.floats("position").unwrap().try_into().unwrap()
}

// Only accept an instance hit when the serialized collision tree returns
// a surface containing the intersection. The segment is one world unit.
fn sample(c: &structure::Converted, w: &structure::Written, p: [f32; 3]) -> (bool, Option<f64>) {
    let Some(leaf) = locate(&c.collision, p) else {
        return (false, None);
    };
    if usize::from(c.leaf_clusters[leaf]) >= c.source_clusters {
        return (false, None);
    }
    let down = [p[0], p[1], p[2] - 1.0];
    let mut hit = first_hit(&c.collision, p, down);
    if !c.placements.is_empty()
        && let Some((t, keys, _, surfaces)) = trace_written(c, w, p, down)
        && surfaces.iter().any(|s| keys.contains(s))
        && hit.is_none_or(|d| t < d)
    {
        hit = Some(t);
    }
    (true, hit.filter(|&t| t > 0.0 && t <= 1.0))
}

fn check(stem: &str, zone: &str, mask: u32, arrival: Arrival) {
    let Some(path) = iso_path() else {
        eprintln!("skipped: no disc/halo3.iso (set H3_ISO)");
        return;
    };
    let prefix = h1_store::key::Game::Halo3.prefix();
    let image = || File::open(&path).map(BufReader::new);
    let entry = campaign::inventory(image().unwrap())
        .unwrap()
        .into_iter()
        .find(|e| e.info.scenario == stem)
        .unwrap();
    let mut set = disc::open_set(image, stem).unwrap();
    let mission = campaign::read_mission(&mut set.main, &entry).unwrap();
    let zone_index = mission.zones.iter().position(|z| z.name == zone).unwrap();
    assert_eq!(mission.zones[zone_index].mask, mask);
    let members = mission.zone_members(zone_index).unwrap();
    let globals = crate::materials::globals(
        &halo2_globals(),
        &crate::materials::read_globals(&mut set.main).unwrap(),
    );
    let root = &mission.scenario.root;
    let source_path = set.main.tag_name(mission.scenario.id).unwrap();
    let source = crate::scenario::read(&set.main, root, source_path).unwrap();
    assert_eq!(source.starts.len(), 4);
    assert!(source.starts.iter().all(|s| s.bsp == 0));
    let raw: Vec<_> = source.starts.iter().map(|s| s.position).collect();
    let flags = |pattern: &str| {
        let rows = root.block("cutscene_flags").unwrap();
        (0..4)
            .map(|i| {
                let name = pattern.replace('#', &i.to_string());
                let row = rows
                    .iter()
                    .find(|row| {
                        row.int("name").and_then(|id| set.main.string_id(id as u32))
                            == Some(name.as_str())
                    })
                    .unwrap_or_else(|| panic!("{stem}: missing flag {name}"));
                position(row)
            })
            .collect::<Vec<_>>()
    };
    let vehicle = |name: &str| {
        let squad = root
            .block("squads")
            .unwrap()
            .iter()
            .find(|s| s.text("name").as_deref() == Some(name))
            .unwrap();
        let team = &squad.block("fire_teams").unwrap()[0];
        assert!(team.int("vehicle_type_index").unwrap() >= 0);
        position(&team.block("starting_locations").unwrap()[0])
    };
    let on_foot = matches!(arrival, Arrival::Starts | Arrival::Flags(_));
    let mut staging = Vec::new();
    let points = match arrival {
        Arrival::Starts => raw.clone(),
        Arrival::Flags(pattern) => flags(pattern),
        Arrival::Vehicle(name) => vec![vehicle(name)],
        Arrival::FlagsThenVehicle(pattern, name) => {
            staging = flags(pattern);
            vec![vehicle(name)]
        }
    };
    assert!(members.iter().any(|m| m.bsp_index == 0));
    let opening = campaign::mission_opening(&set.main, &mission).unwrap();
    assert_eq!(opening.zone_index, zone_index);
    let mut active = Vec::new();
    let mut contacts = vec![false; staging.len()];
    for member in members {
        let i = member.bsp_index;
        let mut c = structure::convert(&mut set, i, prefix).unwrap();
        c.fogged = false;
        let name = set.main.tag_name(member.bsp).unwrap();
        let src = &mission.bsps[i];
        assert_eq!(c.source_clusters, src.clusters as usize);
        assert_eq!(c.placements.len(), src.instances as usize);
        assert!(c.triangles() > 0, "{stem} BSP {i} has no geometry");
        assert_eq!(c.sbsp, structure::key(prefix, map::FourCC(*b"sbsp"), name));
        assert_eq!(c.ltmp, structure::key(prefix, map::FourCC(*b"ltmp"), name));
        c.to_store(&globals).unwrap();
        eprintln!(
            "BSP {stem} {i} clusters={} triangles={} instances={}",
            c.source_clusters,
            c.triangles(),
            c.placements.len()
        );
        active.push(c);
        let c = active.last().unwrap();
        if i != 0 && staging.is_empty() {
            continue;
        }
        let written = c.written(&globals).unwrap();
        let probe = |p: &[f32; 3]| sample(c, &written, *p);
        // Pre-boarding teleports can be embedded in sloping ground. Check
        // proximity on both sides of the flag, retaining the exact result
        // separately. This does not move any spawn or test vehicle seats.
        for (slot, &[x, y, z]) in staging.iter().enumerate() {
            let exact = probe(&[x, y, z]);
            let rise = 0.125;
            let dz = probe(&[x, y, z + rise])
                .1
                .map(|distance| f64::from(rise) - distance);
            eprintln!("STAGING {stem} BSP {i} slot {slot} exact={exact:?} floor_minus_flag={dz:?}");
            // The four beach flags lie within 0.01 world units of the
            // surface, including slots 0 and 2 just below it.
            contacts[slot] |= dz.is_some_and(|d| d.abs() <= 0.01);
        }
        if i == 0 {
            let results: Vec<_> = points.iter().map(probe).collect();
            eprintln!(
                "START {stem} raw={:?} arrival={results:?}",
                raw.iter().map(probe).collect::<Vec<_>>()
            );
            for (point, (valid, floor)) in points.iter().zip(results) {
                assert!(valid, "{stem} arrival {point:?} outside the first BSP");
                if on_foot {
                    assert!(floor.is_some(), "{stem} missing floor below {point:?}");
                }
            }
        }
    }
    assert!(
        contacts.iter().all(|&v| v),
        "{stem} staging flags near ground: {contacts:?}"
    );
    let bsps: Vec<_> = active.iter().map(crate::scenario::BspRef::from).collect();
    let level = crate::scenario::Level {
        key: structure::key(prefix, map::FourCC(*b"scnr"), &source.path),
        bsps: &bsps,
        fog: None,
        items: &|o| Ok(o.key(prefix)),
        objects: &|o| Ok(o.key(prefix)),
        skies: &|o| Ok(structure::key(prefix, map::FourCC(*b"sky "), &o.path)),
        sound_scenery: &|_| Err("sound conversion outside this test".into()),
    };
    let triangles = active.iter().map(|c| c.triangles()).sum::<usize>();
    let mut slots =
        structure::zone::compose_slots(&mut set.main, &mission, zone_index, prefix, active)
            .unwrap_or_else(|e| panic!("{stem} geometry: {e}"));
    let count = match stem {
        "100_citadel" => 2,
        "120_halo" => 3,
        _ => 1,
    };
    assert_eq!(slots.len(), count);
    for i in 0..opening.members.len() {
        assert!(
            slots.iter().any(|slot| slot.full[i]),
            "missing coverage of member {i}"
        );
    }
    if count > 1 {
        let scenario = crate::scenario::campaign::convert_slots(
            &set.main, &mission, &opening, &source, &level, &slots,
        )
        .unwrap();
        let switches = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { count: rows, .. } = &switches.kind else {
            panic!("switch rows")
        };
        assert_eq!(*rows as usize, count * (count - 1));
        if stem == "100_citadel" {
            crate::scenario::campaign::check_covenant_slots(
                &scenario.root,
                &opening,
                root.block("trigger_volumes").unwrap().len(),
            );
        }
        scenario.to_store().unwrap();
    }
    if stem == "120_halo" {
        let changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        assert_eq!(changes.len(), 2);
        let mut origins = Vec::new();
        let mut first = 0;
        for (change, (prepare, commit, arrival)) in changes.iter().zip([(1, 205, 2), (204, 216, 3)])
        {
            assert_eq!(change.prepare[0].volume, prepare);
            assert_eq!(change.commit[0].volume, commit);
            let mut active = Vec::new();
            for member in &change.members {
                let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
                c.fogged = false;
                active.push(c);
            }
            let mut target =
                structure::zone::compose_slots(&mut set.main, &mission, change.to, prefix, active)
                    .unwrap();
            for slot in &mut target {
                crate::lighting::zone::convert_for_start(
                    &mut set,
                    &mut slot.geometry,
                    stem,
                    prefix,
                    arrival,
                )
                .unwrap();
                slot.geometry.structure.to_store(&globals).unwrap();
            }
            let end = slots.len();
            let range = end..end + target.len();
            origins.push((first..end, commit, arrival, range));
            first = end;
            slots.extend(target);
        }
        let scenario = crate::scenario::campaign::convert_route(
            &set.main, &mission, &opening, &source, &level, &slots, &changes,
        )
        .unwrap();
        let field = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { child, .. } = &field.kind else {
            panic!()
        };
        let mut rows = child.bytes.chunks_exact(14);
        for (previous, commit, member, range) in origins {
            for from in previous {
                let row = rows.next().unwrap();
                let word = |i: usize| usize::from(u16::from_le_bytes([row[i], row[i + 1]]));
                assert_eq!((word(0), word(2)), (commit, from));
                let to = word(4);
                assert!(range.contains(&to));
                let slot = &slots[to];
                assert!(
                    slot.geometry
                        .members
                        .iter()
                        .zip(&slot.full)
                        .any(|(m, &full)| m.source.bsp_index == member && full)
                );
            }
        }
        scenario.to_store().unwrap();
        slots.truncate(count);
    }
    if stem == "110_hc" {
        let changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        let [change] = changes.as_slice() else {
            panic!("expected Pelican Hill")
        };
        assert_eq!(change.retained(), 0x21);
        let mut active = Vec::new();
        for member in &change.members {
            let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
            c.fogged = false;
            active.push(c);
        }
        let mut target =
            structure::zone::compose_slots(&mut set.main, &mission, change.to, prefix, active)
                .unwrap();
        assert_eq!(target.len(), 2);
        assert_eq!(target[0].full, [true, false, true]);
        assert_eq!(target[1].full, [false, true, true]);
        for slot in &mut target {
            crate::lighting::zone::convert_for_start(&mut set, &mut slot.geometry, stem, prefix, 0)
                .unwrap();
            slot.geometry.structure.to_store(&globals).unwrap();
        }
        slots.extend(target);
        let scenario = crate::scenario::campaign::convert_route(
            &set.main, &mission, &opening, &source, &level, &slots, &changes,
        )
        .unwrap();
        let field = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { count, child } = &field.kind else {
            panic!()
        };
        assert_eq!(*count, 5);
        let rows: Vec<_> = child.bytes.chunks_exact(14).collect();
        for (volume, row) in (1u8..=3).zip(&rows) {
            assert_eq!(row[..6], [volume, 0, 0, 0, 1, 0]);
        }
        assert_eq!(rows[3][2..6], [2, 0, 1, 0]);
        assert_eq!(rows[4][2..6], [1, 0, 2, 0]);
        scenario.to_store().unwrap();
        slots.pop();
        assert!(
            crate::scenario::campaign::convert_route(
                &set.main, &mission, &opening, &source, &level, &slots, &changes,
            )
            .is_err()
        );
        slots.truncate(1);
    }
    if matches!(stem, "020_base" | "040_voi" | "070_waste") {
        let changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        let mut targets = Vec::new();
        for change in &changes {
            let mut active = Vec::new();
            for member in &change.members {
                let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
                c.fogged = false;
                active.push(c);
            }
            let start = change.retained().trailing_zeros() as usize;
            let mut target = structure::zone::compose_members(
                &mut set.main,
                &mission,
                change.to,
                prefix,
                active,
            )
            .unwrap();
            crate::lighting::zone::convert_for_start(&mut set, &mut target, stem, prefix, start)
                .unwrap();
            target.structure.to_store(&globals).unwrap();
            targets.push(target);
        }
        let initial = (opening.members.len() > 1).then_some(&slots[0].geometry);
        let steps: Vec<_> = changes.iter().zip(&targets).collect();
        let scenario = crate::scenario::campaign::convert_overlap(
            &set.main, &mission, &opening, &source, &level, initial, &steps,
        )
        .unwrap();
        let field = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { count, child } = &field.kind else {
            panic!()
        };
        let expected: &[(u8, u8)] = match stem {
            "020_base" => &[(153, 0), (155, 1), (207, 1)],
            "040_voi" => &[(38, 0)],
            "070_waste" => &[(1, 0)],
            _ => unreachable!(),
        };
        assert_eq!(*count as usize, expected.len());
        for (row, &(volume, from)) in child.bytes.chunks_exact(14).zip(expected) {
            assert_eq!(row[..6], [volume, 0, from, 0, from + 1, 0]);
        }
        scenario.to_store().unwrap();
    }
    if stem == "050_floodvoi" {
        let program = campaign::scripts::Program::read(&mission.scenario.root).unwrap();
        let warehouse =
            campaign::transition::workertown_to_warehouse(&set.main, &mission, &program).unwrap();
        let mut active = Vec::new();
        for member in &warehouse.switch.members {
            let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
            c.fogged = false;
            active.push(c);
        }
        let retiring = warehouse
            .retirement
            .members
            .iter()
            .map(|member| {
                let index = warehouse
                    .switch
                    .members
                    .iter()
                    .position(|m| m == member)
                    .unwrap();
                active[index].clone()
            })
            .collect();
        let mut next = structure::zone::compose_members(
            &mut set.main,
            &mission,
            warehouse.retirement.to,
            prefix,
            retiring,
        )
        .unwrap();
        crate::lighting::zone::convert_for_start(&mut set, &mut next, stem, prefix, 1).unwrap();
        next.structure.to_store(&globals).unwrap();
        let mut destination = structure::zone::compose_members(
            &mut set.main,
            &mission,
            warehouse.switch.to,
            prefix,
            active,
        )
        .unwrap();
        assert_eq!(destination.members.len(), 4);
        assert!(destination.structure.pathfinding.is_some());
        let lamp =
            crate::lighting::zone::convert_for_start(&mut set, &mut destination, stem, prefix, 0)
                .unwrap();
        assert_eq!(
            lamp.manifest.structure_checksum,
            destination.structure.checksum
        );
        destination.structure.to_store(&globals).unwrap();
        let mut zones = vec![destination, next];
        for change in [&warehouse.lakebed.switch, &warehouse.factory.switch, &warehouse.lake_a.switch] {
            let mut active = Vec::new();
            for member in &change.members {
                let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
                c.fogged = false;
                active.push(c);
            }
            let mut zone =
                structure::zone::compose_members(&mut set.main, &mission, change.to, prefix, active)
                    .unwrap();
            let first = change.members[0].bsp_index;
            let lamp = crate::lighting::zone::convert_for_start(&mut set, &mut zone, stem, prefix, first)
                .unwrap();
            assert_eq!(lamp.manifest.structure_checksum, zone.structure.checksum);
            zone.structure.to_store(&globals).unwrap();
            zones.push(zone);
        }
        let route = [
            &warehouse.switch,
            &warehouse.retirement,
            &warehouse.lakebed.switch,
            &warehouse.factory.switch,
            &warehouse.lake_a.switch,
        ];
        let steps: Vec<_> = route.into_iter().zip(&zones).collect();
        let mut scenario = crate::scenario::campaign::convert_overlap(
            &set.main, &mission, &opening, &source, &level, None, &steps,
        )
        .unwrap();
        let switches = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { count, child } = &switches.kind else {
            panic!()
        };
        assert_eq!(*count, 15);
        assert_eq!(child.bytes.len(), 15 * 14);
        for (row, volume) in child.bytes.chunks_exact(14).zip(3u8..=17) {
            let from = ((volume - 3) / 2).min(4);
            assert_eq!(row[..6], [volume, 0, from, 0, from + 1, 0]);
        }
        crate::scenario::campaign::schedule_warehouse(
            &mut scenario,
            &set.main,
            &mission,
            &opening,
            &warehouse.switch.members,
        )
        .unwrap();
        scenario.to_store().unwrap();
    }
    let mut keys = std::collections::BTreeSet::new();
    for (index, slot) in slots.into_iter().enumerate() {
        let mut zone = slot.geometry;
        assert!(keys.insert(zone.structure.sbsp.clone()));
        if index == 0 {
            let written = zone.structure.written(&globals).unwrap();
            for point in &points {
                let (inside, floor) = sample(&zone.structure, &written, *point);
                assert!(inside, "{stem} arrival {point:?} outside the composed BSP");
                if on_foot {
                    assert!(
                        floor.is_some(),
                        "{stem} missing composed floor below {point:?}"
                    );
                }
            }
        }
        assert_eq!(zone.structure.triangles(), triangles);
        assert!(zone.structure.pathfinding.is_some());
        if zone.members.len() > 1 {
            let bundle = crate::lighting::zone::convert_for_start(
                &mut set,
                &mut zone,
                stem,
                prefix,
                opening.starts[0].bsp_index,
            )
            .unwrap_or_else(|e| panic!("{stem} lighting: {e}"));
            assert_eq!(bundle.manifest.structure_checksum, zone.structure.checksum);
        }
        zone.structure
            .to_store(&globals)
            .unwrap_or_else(|e| panic!("{stem} store: {e}"));
        eprintln!(
            "ZONE {stem} slot={index} members={} seams={} doors={} triangles={triangles}",
            zone.members.len(),
            zone.seam_faces,
            zone.door_links.len()
        );
    }
}

// Zone sets and insertion-zero destinations from each mission's start script.
// The Ark has no initial zone switch. Its cinematic suggests the default zone.
macro_rules! mission {
    ($test:ident, $name:literal, $zone:literal, $mask:literal, $arrival:expr) => {
        #[test]
        #[ignore = "converts the opening zone from the Halo 3 disc ($H3_ISO)"]
        fn $test() {
            check($name, $zone, $mask, $arrival)
        }
    };
}
mission!(
    disc_crows_nest,
    "020_base",
    "020_06_00_cinematic",
    0x121,
    Arrival::Flags("player#_start")
);
mission!(
    disc_tsavo_highway,
    "030_outskirts",
    "ab",
    0x3,
    Arrival::Starts
);
mission!(
    disc_the_storm,
    "040_voi",
    "intro",
    0x1,
    Arrival::Vehicle("intro_hog")
);
mission!(
    disc_floodgate,
    "050_floodvoi",
    "set_workertown",
    0x1,
    Arrival::Flags("player#_wt_start")
);
mission!(
    disc_the_ark,
    "070_waste",
    "070_000",
    0x1001,
    Arrival::Vehicle("allies_lz_pelican_0")
);
mission!(
    disc_the_covenant,
    "100_citadel",
    "set_beach_cin",
    0x7,
    Arrival::FlagsThenVehicle("teleport_init_player#", "beach_pelican")
);
mission!(
    disc_cortana,
    "110_hc",
    "set_intro_halls",
    0xa1,
    Arrival::Flags("start_player#")
);
mission!(
    disc_halo,
    "120_halo",
    "120_00_01_02",
    0x7,
    Arrival::Flags("player#_start")
);
