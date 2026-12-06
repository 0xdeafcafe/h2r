//! The Halo 2 material table of the Halo 1 physics
//! (`h1_contract::physics::h2_materials`, docs/rewrites/h1-physics.md,
//! slice 5) against the disc's global materials: every material name of
//! every disc map's globals maps to a Halo 1 type or is one the table
//! leaves without (`NO_TYPE`, each a named gap where a structure uses it).
//!
//! ```sh
//! H2_DISC=... cargo xtask test -p h1convert --disc -E 'test(h2_materials_disc)'
//! ```

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;

use h1_contract::physics::h2_materials::{h1_type, types::*};
use h1convert::materials::{GLOBAL_MATERIALS, GLOBAL_MATERIAL_SIZE};
use map::Map;

/// Global materials with no Halo 1 ground type: the category roots too
/// general to place, flesh Halo 1 has no type for, and the object-only
/// families (electronics, machinery, explosives, holograms, `bounds`).
/// Read from the disc's globals (the same on every map) on 2026-12-06.
const NO_TYPE: &[&str] = &[
    "default_material",
    "soft",
    "soft_organic",
    "soft_organic_flesh",
    "soft_organic_flesh_prophet",
    "soft_organic_flesh_bugger",
    "soft_inorganic",
    "soft_inorganic_vinyl",
    "soft_inorganic_vinyl_hum",
    "soft_inorganic_vinyl_hum_warthog",
    "tough",
    "tough_organic",
    "tough_organic_flesh",
    "tough_organic_flesh_bugger",
    "tough_organic_flesh_brute",
    "tough_organic_flesh_brute_tartarus",
    "tough_organic_bone",
    "tough_inorganic",
    "tough_inorganic_armor",
    "tough_floodflesh",
    "tough_floodflesh_infectionform",
    "hard",
    "hard_floodflesh",
    "hard_floodflesh_juggernaut",
    "brittle",
    "brittle_elec",
    "brittle_elec_hum",
    "brittle_elec_cov",
    "brittle_elec_cov_ag",
    "brittle_elec_cov_ag_ghost",
    "brittle_elec_cov_ag_banshee",
    "brittle_elec_cov_ag_wraith",
    "brittle_elec_cov_ag_creep",
    "brittle_elec_cov_pg",
    "brittle_elec_cov_pg_wraith",
    "brittle_elec_cov_pg_creep",
    "brittle_elec_for",
    "brittle_elec_for_sentinel",
    "brittle_mech",
    "brittle_mech_hum",
    "brittle_mech_hum_engine",
    "brittle_mech_hum_engine_warthog",
    "brittle_mech_hum_engine_scorpion",
    "brittle_mech_hum_engine_pelican",
    "brittle_mech_hum_engine_mongoose",
    "brittle_mech_cov",
    "brittle_mech_for",
    "brittle_explosive",
    "brittle_explosive_hum",
    "brittle_explosive_hum_bomb",
    "brittle_explosive_hum_flamable",
    "brittle_explosive_cov",
    "brittle_explosive_cov_blamite",
    "brittle_explosive_for",
    "energy",
    "energy_holo",
    "energy_holo_hum",
    "energy_holo_hum_cortana",
    "energy_holo_cov",
    "bounds",
];

/// Names whose mapping is pinned: the structure surfaces' families.
const PINNED: &[(&str, u16)] = &[
    ("tough_terrain_dirt", DIRT),
    ("tough_terrain_grass", DIRT),
    ("tough_terrain_gravel", STONE),
    ("tough_terrain_sand", SAND),
    ("tough_terrain_woodfloor", WOOD),
    ("tough_terrain_underbrush", LEAVES),
    ("soft_terrain_snow", SNOW),
    ("hard_terrain", STONE),
    ("hard_terrain_stone", STONE),
    ("hard_terrain_concrete", STONE),
    ("hard_terrain_ice", ICE),
    ("liquid_thin", WATER),
    ("liquid_thin_water_shallow", WATER),
    ("hard_metal_thin_hum_grating", METAL_THIN),
    ("hard_metal_thick_cov", METAL_THICK),
    ("hard_metal_solid_for", METAL_THICK),
    ("brittle_glass_for", GLASS),
    ("soft_organic_plant_leafy", LEAVES),
    ("tough_organic_wood", WOOD),
    ("energy_shield_thick_for", FORCE_FIELD),
];

fn every_name() -> BTreeMap<String, Vec<String>> {
    let disc = std::env::var("H2_DISC").expect("set H2_DISC");
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(&disc).unwrap())).unwrap();
    let partition = iso.partition_offset();
    let mut names: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for e in iso.entries().unwrap() {
        let Some(map) = e
            .path
            .to_ascii_lowercase()
            .strip_prefix("/maps/")
            .and_then(|n| n.strip_suffix(".map"))
            .map(str::to_owned)
        else {
            continue;
        };
        if e.is_dir || ["shared", "single_player_shared"].contains(&map.as_str()) {
            continue;
        }
        let mut m = Map::from_region(
            BufReader::new(File::open(&disc).unwrap()),
            partition + u64::from(e.sector) * xiso::SECTOR,
            u64::from(e.size),
        )
        .unwrap();
        let Some(g) = m.globals().cloned() else { continue };
        let Some(location) = g.location else { continue };
        let b = m.read_tag_bytes(g.id).unwrap();
        let w = |at: usize| u32::from_le_bytes(b[at..at + 4].try_into().unwrap());
        let count = w(GLOBAL_MATERIALS) as usize;
        if count == 0 {
            continue;
        }
        let first = (w(GLOBAL_MATERIALS + 4) - location.address) as usize;
        for i in 0..count {
            let id = w(first + i * GLOBAL_MATERIAL_SIZE) & 0xffff;
            let name = m
                .strings()
                .get(id as usize)
                .cloned()
                .flatten()
                .unwrap_or_else(|| panic!("{map}: material {i} has no name"));
            names.entry(name).or_default().push(map.clone());
        }
    }
    names
}

#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn h2_materials_disc_every_global_material_maps_or_is_named() {
    let names = every_name();
    assert!(!names.is_empty(), "no global materials on the disc");
    let mut unmapped = Vec::new();
    for (name, maps) in &names {
        let t = h1_type(name);
        eprintln!("{name:40} -> {t:?} ({} maps)", maps.len());
        if t.is_none() && !NO_TYPE.contains(&name.as_str()) {
            unmapped.push(name.as_str());
        }
    }
    for &(name, t) in PINNED {
        assert!(names.contains_key(name), "{name} is not a disc material");
        assert_eq!(h1_type(name), Some(t), "{name}");
    }
    for &n in NO_TYPE {
        assert!(names.contains_key(n), "{n} is not a disc material");
        assert_eq!(h1_type(n), None, "{n} maps, so it is not a no-type");
    }
    assert!(unmapped.is_empty(), "global materials no row maps: {unmapped:?}");
}
