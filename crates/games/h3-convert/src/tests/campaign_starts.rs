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

// A handoff needs a physical point inside the authored box on a walkable
// polygon in the shared BSP. Match the source cluster through the two
// independent cluster numberings. A centre in empty air proves nothing.
fn crossing_point(
    volume: &Struct,
    before: &structure::zone::Geometry,
    after: &structure::zone::Geometry,
    shared: usize,
) -> Option<[f32; 3]> {
    let field = |key| -> [f32; 3] { volume.floats(key).unwrap().try_into().unwrap() };
    let [f, u, p, extents] = ["forward", "up", "position", "extents"].map(field);
    let left = std::array::from_fn(|i| {
        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
        u[j] * f[k] - u[k] * f[j]
    });
    let local = |g: &structure::zone::Geometry, at: [f32; 3]| -> Option<usize> {
        let owner = g.members.iter().find(|m| m.source.bsp_index == shared)?;
        let c = &g.structure;
        let leaf = locate(&c.collision, at)?;
        let cluster = usize::from(c.leaf_clusters[leaf]);
        if !owner.clusters.contains(&cluster) {
            return None;
        }
        Some(cluster - owner.clusters.start)
    };
    let nav = before.structure.pathfinding.as_ref()?;
    for sector in 0..nav.sectors.len() {
        let polygon = nav.sector_polygon(sector)?;
        if polygon.len() < 3 {
            continue;
        }
        let mut point: [f32; 3] = std::array::from_fn(|k| {
            polygon.iter().map(|&v| nav.vertices[v][k]).sum::<f32>() / polygon.len() as f32
        });
        point[2] += 0.15;
        if ![f, left, u].into_iter().zip(extents).all(|(axis, size)| {
            let t = (0..3).map(|k| (point[k] - p[k]) * axis[k]).sum::<f32>();
            t > 0. && t < size
        }) {
            continue;
        }
        if let Some(source) = local(before, point)
            && local(after, point) == Some(source)
        {
            return Some(point);
        }
    }
    None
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
            let no_hogs = crate::scenario::Level {
                key: level.key.clone(),
                fog: None,
                items: &|o| {
                    if o.name() == "warthog" {
                        Err("missing vehicle conversion".into())
                    } else {
                        (level.items)(o)
                    }
                },
                ..level
            };
            let error = crate::scenario::campaign::convert_slots(
                &set.main, &mission, &opening, &source, &no_hogs, &slots,
            ).unwrap_err();
            assert!(error.to_string().contains("beach_hog01"), "{error}");
            crate::scenario::campaign::check_covenant_slots(
                &scenario.root,
                &opening,
                root.block("trigger_volumes").unwrap().len(),
            );
        }
        scenario.to_store().unwrap();
    }
    if stem == "100_citadel" {
        let mut changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        assert_eq!(changes.len(), 6);
        let triggers = root.block("trigger_volumes").unwrap();
        for (i, change) in changes.iter().enumerate() {
            let shared = change.retained().trailing_zeros() as usize;
            let mut input = Vec::new();
            for member in &change.members {
                let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
                c.fogged = false;
                input.push(c);
            }
            let mut target =
                structure::zone::compose_slots(&mut set.main, &mission, change.to, prefix, input)
                    .unwrap();
            if i < 2 {
                assert_eq!(target.len(), [2, 1][i]);
            } else {
                assert!(!target.is_empty());
            }
            for slot in &mut target {
                let zone = &mut slot.geometry;
                let nav = zone.structure.pathfinding.as_ref().unwrap();
                assert!(
                    nav.validate(Some(zone.structure.collision.surfaces.len()))
                        .is_empty()
                );
                let bundle =
                    crate::lighting::zone::convert_for_start(&mut set, zone, stem, prefix, shared)
                        .unwrap();
                assert_eq!(bundle.manifest.structure_checksum, zone.structure.checksum);
                zone.structure.to_store(&globals).unwrap();
            }
            for entry in &change.commit {
                let origins = slots.iter().filter(|s| s.zone == change.from);
                let at = origins.enumerate().find_map(|(j, before)| {
                    let after = match change.to {
                        2 => &target[j],
                        5 | 7 => target.iter().find(|s| s.full[1])?,
                        6 => target.iter().find(|s| s.full[0])?,
                        _ => &target[0],
                    };
                    change.members.iter().find_map(|m| {
                        let bsp = m.bsp_index;
                        if change.retained() & (1 << bsp) == 0 {
                            return None;
                        }
                        crossing_point(
                            &triggers[entry.volume],
                            &before.geometry,
                            &after.geometry,
                            bsp,
                        )
                    })
                });
                assert!(
                    at.is_some(),
                    "missing Covenant crossing at {}",
                    entry.volume
                );
            }
            slots.extend(target);
        }
        let mut scenario = crate::scenario::campaign::convert_route(
            &set.main, &mission, &opening, &source, &level, &slots, &changes,
        )
        .unwrap();
        let field = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { count: rows, child } = &field.kind else {
            panic!("missing Covenant switches");
        };
        assert!(*rows >= 13);
        let actual: Vec<_> = child
            .bytes
            .chunks_exact(14)
            .map(|r| {
                let word = |i: usize| usize::from(u16::from_le_bytes([r[i], r[i + 1]]));
                (word(0), word(2), word(4))
            })
            .collect();
        assert_eq!(
            actual[..6],
            [
                (170, 0, 2),
                (170, 1, 3),
                (213, 0, 2),
                (213, 1, 3),
                (1, 2, 4),
                (1, 3, 4),
            ]
        );
        let (171, 4, upper) = actual[6] else {
            panic!("missing upper tower entry")
        };
        assert_eq!(slots[upper].zone, 4);
        let (172, 2, arrival) = actual[7] else {
            panic!("missing flight from beach");
        };
        assert_eq!(actual[8], (172, 3, arrival));
        assert_eq!(slots[arrival].zone, 5);
        assert!(slots[arrival].full[1]);
        let air = (2..4).find(|&i| slots[i].full[1]).unwrap();
        assert!(crossing_point(&triggers[172], &slots[air].geometry, &slots[arrival].geometry, 1).is_some());
        assert!(!actual.iter().any(|&(id, _, _)| matches!(id, 51 | 69)));
        let water: Vec<_> = slots.iter().enumerate().filter(|(_,slot)|slot.zone==5)
            .map(|(i,_)|i).collect();
        let (183, _, interior) = actual[9] else {panic!("missing third tower entry")};
        assert_eq!(slots[interior].zone, 6);
        assert!(slots[interior].full[0]);
        assert!(actual.iter().filter(|r|r.0==183).copied().eq(water.iter().map(|&i|(183,i,interior))));
        let shore = water.iter().copied().find(|&i|slots[i].full[2]).unwrap();
        assert!(crossing_point(&triggers[183], &slots[shore].geometry, &slots[interior].geometry, 5).is_some());
        let high = actual.iter().find(|r| r.0 == 40).unwrap().2;
        assert_eq!(slots[high].zone, 7);
        assert!(slots[high].full[1]);
        let hall = slots.iter().enumerate().filter(|(_, s)| s.zone == 6);
        assert!(actual.iter().copied().filter(|r| r.0 == 40).eq(hall.clone().map(|(i, _)| (40, i, high))));
        let (_, origin) = hall.into_iter().find(|(_, s)| s.full[2]).unwrap();
        assert!(crossing_point(&triggers[40], &origin.geometry, &slots[high].geometry, 7).is_some());
        assert!(!actual.iter().any(|r| matches!(r.0, 188 | 165 | 189)));
        let exit = slots.iter().position(|s| s.zone == 6 && s.full[1]).unwrap();
        let from = slots.iter().find(|s| s.zone == 7 && s.full[0]).unwrap();
        assert!(crossing_point(&triggers[165], &from.geometry, &slots[exit].geometry, 6).is_some());
        use map::scenario_layout::cluster_switch;
        let field = scenario.root.fixups.iter().find(|f| f.offset == 0x108).unwrap();
        let map::build::FixupKind::Block { child, .. } = &field.kind else { panic!() };
        for id in [69, 172, 51, 183, 188, 40] {
            let v = child.bytes.chunks_exact(cluster_switch::SIZE).nth(id).unwrap();
            assert_eq!(cluster_switch::range(v), None);
            for (j, name) in ["forward", "up", "position", "extents"].iter().enumerate() {
                for (axis, &value) in triggers[id].floats(name).unwrap().iter().enumerate() {
                    let offset = 12 + j * 12 + axis * 4;
                    assert_eq!(v[offset..offset + 4], value.to_le_bytes());
                }
            }
        }
        let mut internal: Vec<_> = actual[9..]
            .iter()
            .filter(|&&(_, from, _)| from < 5)
            .map(|&(id, from, to)| {
                assert!(id >= triggers.len());
                (from, to)
            })
            .collect();
        internal.sort_unstable();
        assert_eq!(internal, [(0, 1), (1, 0), (2, 3), (3, 2)]);
        let back = (2..4).find(|&i| slots[i].full[2]).unwrap();
        for (gate, from, to, shared) in [(171, 4, upper, 4), (1, upper, 4, 3), (170, 4, back, 2)] {
            assert!(crossing_point(&triggers[gate], &slots[from].geometry, &slots[to].geometry, shared).is_some(),
                "missing tower crossing through {gate} from {from} to {to}");
        }
        use crate::scenario::campaign::{schedule_tower, squads};
        let program = campaign::scripts::Program::read(root).unwrap();
        let tower = campaign::squads::tower::read(&set.main, &mission, &program).unwrap();
        assert_eq!(tower.devices, [138, 170, 140, 127, 129, 130, 150]);
        assert_eq!(tower.tests, [4, 39, 115, 96, 98]);
        assert_eq!(tower.actors.squads.iter().map(|s| s.index).collect::<Vec<_>>(), [33, 34]);
        let flight = campaign::transition::read_hornets(&set.main, &mission, &program).unwrap();
        assert_eq!(flight.actors.squads.iter().map(|s| s.index).collect::<Vec<_>>(), [171, 172, 245, 246, 94]);
        let cell = campaign::squads::cell_c::read(&set.main,&mission,&program).unwrap();
        assert_eq!(cell.volumes,[70,251,43,109,79,81,101,102]);
        let mut generator = campaign::squads::tower::third::read(&set.main, &mission, &program).unwrap();
        squads::prepare_third(&mut generator);
        let mut written = squads::required(&tower.actors).unwrap();
        written.extend(squads::required(&generator.actors).unwrap());
        let crash = campaign::squads::tower::crash::read(&set.main, &mission, &program).unwrap();
        written.extend(squads::required(&crash.actors).unwrap());
        written.extend(squads::required(&cell.actors).unwrap());
        written.extend(squads::required(&flight.actors).unwrap());
        let schedule = |c: &mut crate::scenario::Converted, tags: &_| {
            schedule_tower(c, &set.main, &mission, &opening, &changes, &slots, tags)
        };
        let mut missing = written.clone();
        missing.retain(|key| !key.path.ends_with(r"\hornet\hornet"));
        // The object writer preserves unresolved names with both indices
        // set to -1. A failed late link must leave the beach scripts intact.
        use map::scenario_layout::{OBJECT_NAMES, OBJECT_NAME_STRIDE};
        for name in [
            "beach_hog01", "beach_hog02", "cov_capital_ship", "tower3_glass",
            "crater_shield", "high_charity", "flood_chunks_132",
        ] {
            let mut missing = scenario.clone();
            let field = missing.root.fixups.iter_mut().find(|f| f.offset == OBJECT_NAMES).unwrap();
            let map::build::FixupKind::Block { child, .. } = &mut field.kind else { panic!() };
            let row = child.bytes.chunks_exact_mut(OBJECT_NAME_STRIDE as usize)
                .find(|r| r.starts_with(name.as_bytes()) && r[name.len()] == 0).unwrap();
            if name.starts_with("flood_chunks_") {
                // The anonymous source placement gets no synthetic name
                // at all when its scenery could not be exported.
                row[..32].fill(0);
            } else {
                row[0x20..0x24].fill(0xff);
            }
            let original = missing.root.clone();
            let error = schedule(&mut missing, &written).unwrap_err();
            assert!(error.to_string().contains(name), "{name} failed with {error}");
            assert!(missing.root == original, "partial link after losing {name}");
        }
        // A valid slot for a different object of the same type is still
        // the wrong binding. Check the back-reference, not just the kind.
        let mut wrong = scenario.clone();
        let field = wrong.root.fixups.iter_mut().find(|f| f.offset == OBJECT_NAMES).unwrap();
        let map::build::FixupKind::Block { child, .. } = &mut field.kind else { panic!() };
        let stride = OBJECT_NAME_STRIDE as usize;
        let slot = 99 * stride + 0x22;
        child.bytes.copy_within(slot..slot + 2, 96 * stride + 0x22);
        let error = schedule(&mut wrong, &written).unwrap_err();
        assert!(error.to_string().contains("high_charity"), "{error}");
        let opening_root = scenario.root.clone();
        let mut no_carrier = written.clone();
        no_carrier.retain(|key| !key.path.ends_with(r"\ai\flood_carrier"));
        assert_eq!(no_carrier.len() + 1, written.len());
        assert!(schedule(&mut scenario, &no_carrier).is_err());
        assert!(scenario.root == opening_root, "missing carrier changed the opening");
        let mut no_swarm = written.clone();
        no_swarm.retain(|key| !key.path.ends_with(r"\ai\flood_infection"));
        assert_eq!(no_swarm.len() + 1, written.len());
        assert!(schedule(&mut scenario, &no_swarm).is_err());
        let mut no_stalker = written.clone();
        no_stalker.retain(|key| !key.path.ends_with(r"\ai\brute_stalker"));
        assert_eq!(no_stalker.len() + 1, written.len());
        assert!(schedule(&mut scenario, &no_stalker).is_err());
        let mut no_shade=written.clone();
        no_shade.retain(|key| !key.path.ends_with(r"\shade\shade"));
        assert_eq!(no_shade.len()+1,written.len());
        assert!(schedule(&mut scenario,&no_shade).is_err());
        assert_eq!(missing.len() + 1, written.len());
        assert!(schedule(&mut scenario, &missing).is_err());
        let missing = written.iter().skip(1).cloned().collect();
        assert!(schedule(&mut scenario, &missing).is_err());
        let mut wrong = scenario.clone();
        let field = wrong.root.fixups.iter_mut().find(|f| f.offset == 0x130).unwrap();
        let map::build::FixupKind::Block { child, .. } = &mut field.kind else { panic!() };
        child.bytes[7 * 14 + 2] = upper as u8;
        assert!(schedule(&mut wrong, &written).is_err());
        schedule(&mut scenario, &written).unwrap();
        assert!(schedule(&mut scenario, &written).is_err());
        crate::scenario::campaign::check_tower(&scenario.root, upper, back, arrival, interior, high, exit);
        scenario.to_store().unwrap();
        // The cinematic insertion has the same mask as the beach, but
        // has no script return and is not the flight origin.
        changes[3].from = 1;
        assert!(crate::scenario::campaign::convert_route(
            &set.main, &mission, &opening, &source, &level, &slots, &changes,
        ).is_err());
        changes[3].from = 2;
        // An identical membership mask alone cannot justify reuse of the
        // local slot number if one collision tree has different leaves.
        slots[2].geometry.structure.leaf_clusters[0] ^= 1;
        assert!(
            crate::scenario::campaign::convert_route(
                &set.main, &mission, &opening, &source, &level, &slots, &changes,
            )
            .is_err()
        );
        slots.truncate(count);
    }
    if stem == "030_outskirts" {
        use map::scenario_layout::cluster_switch;
        let changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        assert_eq!(changes.len(), 3);
        let triggers = root.block("trigger_volumes").unwrap();
        for (i, change) in changes.iter().enumerate() {
            let shared = change.vehicle_member().unwrap().unwrap();
            let mut input = Vec::new();
            for member in &change.members {
                let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
                c.fogged = false;
                input.push(c);
            }
            let triangles = input.iter().map(|s| s.triangles()).sum::<usize>();
            let mut target =
                structure::zone::compose_slots(&mut set.main, &mission, change.to, prefix, input)
                    .unwrap_or_else(|e| panic!("Tsavo zone {}: {e}", change.to));
            assert_eq!(target.len(), 2);
            for (home, slot) in target.iter_mut().enumerate() {
                assert_eq!(slot.full, [home == 0, home == 1]);
                let zone = &mut slot.geometry;
                assert_eq!(zone.seam_faces, [1, 68, 23][i]);
                assert_eq!(zone.structure.triangles(), triangles);
                assert!(zone.structure.collision.planes.len() <= 0x8000);
                let nav = zone.structure.pathfinding.as_ref().unwrap();
                assert!(
                    nav.validate(Some(zone.structure.collision.surfaces.len()))
                        .is_empty()
                );
                if i == 2 {
                    assert_eq!(nav.links.len(), [56_625, 64_394][home]);
                }
                let bundle =
                    crate::lighting::zone::convert_for_start(&mut set, zone, stem, prefix, shared)
                        .unwrap_or_else(|e| {
                            panic!("Tsavo slot {} lighting: {e}", slots.len() + home)
                        });
                assert_eq!(bundle.manifest.structure_checksum, zone.structure.checksum);
                zone.structure.to_store(&globals).unwrap();
            }
            for entry in &change.commit {
                let at = crossing_point(
                    &triggers[entry.volume],
                    &slots.last().unwrap().geometry,
                    &target[0].geometry,
                    shared,
                )
                .unwrap_or_else(|| panic!("no shared Tsavo collision at trigger {}", entry.volume));
                eprintln!("Tsavo trigger {} on BSP {shared}: {at:?}", entry.volume);
            }
            slots.extend(target);
        }
        let scenario = crate::scenario::campaign::convert_route(
            &set.main, &mission, &opening, &source, &level, &slots, &changes,
        )
        .unwrap();
        let table = |off| {
            let f = scenario
                .root
                .fixups
                .iter()
                .find(|f| f.offset == off)
                .unwrap();
            let map::build::FixupKind::Block { child, .. } = &f.kind else {
                panic!()
            };
            child.bytes.as_slice()
        };
        let volumes = table(0x108)
            .chunks_exact(cluster_switch::SIZE)
            .collect::<Vec<_>>();
        let rows = table(0x130)
            .chunks_exact(14)
            .map(|row| {
                let word = |k: usize| u16::from_le_bytes([row[k], row[k + 1]]) as usize;
                (word(0), word(2), word(4))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            rows[..8],
            [
                (0, 0, 1),
                (1, 0, 1),
                (2, 1, 3),
                (2, 2, 3),
                (3, 1, 3),
                (3, 2, 3),
                (4, 3, 5),
                (4, 4, 5),
            ]
        );
        assert_eq!(rows.len(), 14);
        assert_eq!(volumes.len(), triggers.len() + 6);
        for (i, range) in [2..8, 2..8, 6..13, 6..13, 7..23].into_iter().enumerate() {
            assert!(cluster_switch::is_transfer(volumes[i]));
            assert_eq!(cluster_switch::range(volumes[i]), Some(range));
            for (n, name) in ["forward", "up", "position", "extents"].iter().enumerate() {
                for (axis, &value) in triggers[i].floats(name).unwrap().iter().enumerate() {
                    let at = 0xc + n * 12 + axis * 4;
                    assert_eq!(volumes[i][at..at + 4], value.to_le_bytes());
                }
            }
        }
        for (i, &(v, from, to)) in rows[8..].iter().enumerate() {
            let base = 1 + (i / 2) * 2;
            assert_eq!(
                (v, from, to),
                (triggers.len() + i, base + 1 - i % 2, base + i % 2)
            );
            assert!(!cluster_switch::is_transfer(volumes[v]));
            assert_eq!(volumes[v][0x30..0x40], [0; 16]);
            let member = &slots[to].geometry.members[i % 2];
            let span = member.clusters.start as u16..member.clusters.end as u16;
            assert_eq!(cluster_switch::range(volumes[v]), Some(span));
        }
        scenario.to_store().unwrap();
        slots.truncate(count);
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
        let mut scenario = scenario;
        let summit = campaign::squads::read_summit(&set.main, &mission, &opening).unwrap();
        let room = campaign::squads::ControlRoom::read(&set.main, &mission, &summit.program).unwrap();
        assert_eq!(room.flags, [[32, 31, 30, 29], [59, 60, 61, 62]]);
        assert_eq!(room.actors.squads.iter().map(|s| s.index).collect::<Vec<_>>(), [260, 259]);
        let mut written = crate::scenario::campaign::squads::required(&summit.actors).unwrap();
        written.extend(crate::scenario::campaign::squads::required(&room.actors).unwrap());
        let gear = room.equipment.map(|path| structure::key(prefix, map::FourCC(*b"weap"), &path));
        written.insert(gear[1].clone());
        written.remove(&gear[0]);
        let before = scenario.root.bytes.clone();
        let schedule = |scenario: &mut _, written: &_| {
            crate::scenario::campaign::schedule_summit(
                scenario, &set.main, &mission, &opening, &changes, &slots, written,
            )
        };
        assert!(schedule(&mut scenario, &written).is_err());
        assert_eq!(scenario.root.bytes, before);
        written.insert(gear[0].clone());
        schedule(&mut scenario, &written).unwrap();
        scenario.to_store().unwrap();
        slots.truncate(count);
    }
    if stem == "110_hc" {
        let changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        assert_eq!(changes.len(), 6);
        let change = &changes[0];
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
            &set.main, &mission, &opening, &source, &level, &slots, &changes[..1],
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
        let final_slot = slots.pop().unwrap();
        assert!(
            crate::scenario::campaign::convert_route(
                &set.main, &mission, &opening, &source, &level, &slots, &changes[..1],
            )
            .is_err()
        );
        slots.push(final_slot);
        let mut origins = Vec::new();
        let mut first = 1;
        for (change, (prepare, commit, arrival)) in changes[1..]
            .iter()
            .zip([(&[4usize][..], 5, 1), (&[6][..], 7, 2), (&[8, 9][..], 10, 3),
                  (&[11, 12][..], 13, 3), (&[14][..], 15, 2)])
        {
            assert!(change.prepare.iter().map(|v| v.volume).eq(prepare.iter().copied()));
            assert!(change.commit.iter().map(|v| v.volume).eq([commit]));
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
        let mut rows = child.bytes.chunks_exact(14).skip(3);
        for (previous, commit, member, range) in origins {
            if commit == 13 {
                // This crossing only runs after the prison script enables it.
                assert!(child.bytes.chunks_exact(14).all(|row| row[..2] != [13, 0]));
                continue;
            }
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
        let changes =
            campaign::transition::opening_switches(&set.main, &mission, &opening).unwrap();
        assert_eq!(changes.len(), 6);
        // Workertown is the direct, single-structure opening already
        // present in level.bsps. Only onward partitions go in the route.
        assert_eq!(opening.members.len(), 1);
        let mut destinations = Vec::new();
        for (index, change) in changes.iter().enumerate() {
            let mut active = Vec::new();
            for member in &change.members {
                let mut c = structure::convert(&mut set, member.bsp_index, prefix).unwrap();
                c.fogged = false;
                active.push(c);
            }
            let mut target =
                structure::zone::compose_slots(&mut set.main, &mission, change.to, prefix, active)
                    .unwrap();
            assert_eq!(target.len(), if index == 5 { 2 } else { 1 });
            if index == 0 {
                assert_eq!(target[0].geometry.members.len(), 4);
            }
            for slot in &mut target {
                let zone = &mut slot.geometry;
                assert!(zone.structure.pathfinding.is_some());
                let lamp = crate::lighting::zone::convert_for_start(
                    &mut set, zone, stem, prefix, change.members[0].bsp_index,
                )
                .unwrap();
                assert_eq!(lamp.manifest.structure_checksum, zone.structure.checksum);
                zone.structure.to_store(&globals).unwrap();
            }
            destinations.extend(target);
        }
        let mut scenario = crate::scenario::campaign::convert_route(
            &set.main, &mission, &opening, &source, &level, &destinations, &changes,
        )
        .unwrap();
        assert_eq!(destinations.len(), 7);
        let switches = scenario
            .root
            .fixups
            .iter()
            .find(|f| f.offset == 0x130)
            .unwrap();
        let map::build::FixupKind::Block { count, child } = &switches.kind else {
            panic!()
        };
        assert_eq!(*count, 18);
        assert_eq!(child.bytes.len(), 18 * 14);
        let rows: std::collections::BTreeSet<_> = child
            .bytes
            .chunks_exact(14)
            .map(|row| {
                let word = |i: usize| u16::from_le_bytes([row[i], row[i + 1]]);
                (word(0), word(2), word(4))
            })
            .collect();
        for volume in 3..=17 {
            let from = ((volume - 3) / 2).min(4);
            assert!(rows.contains(&(volume, from, from + 1)));
        }
        for row in [(18, 5, 6), (121, 7, 6), (122, 6, 7)] {
            assert!(rows.contains(&row), "missing Floodship handoff {row:?}");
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
