//! Campaign structure checks on the Xbox 360 disc. The four scenario starts
//! and the scripted arrival can differ, even in the same zone set. Test
//! each active BSP independently of joining zones or running scripts.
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
    let mut contacts = vec![false; staging.len()];
    for member in members {
        let i = member.bsp_index;
        let c = structure::convert(&mut set, i, prefix).unwrap();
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
        if i != 0 && staging.is_empty() {
            continue;
        }
        let written = c.written(&globals).unwrap();
        let probe = |p: &[f32; 3]| sample(&c, &written, *p);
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
