//! What Halo 2's retail physics models float on: the density each `phmo`
//! gives (`sim_objects::phmo_floats`, docs/engine/native-render/water.md,
//! "Waves as simulation state") and the table of the note
//! docs/engine/notes/2026-12-10-halo-2-phmo-densities.md. Ignored,
//! disc-only (`H2_DISC`).
//!
//! `cargo xtask test -p sim-bridge --disc -E 'test(phmo_floats_disc)' -- --nocapture`
//!
//! Each tag is read the way the game's definition walk reads it, through
//! a [`TagBytes`] over the tag's own bytes at its address, and the shapes
//! volume is the engine reader's, so the table is what the sim computes.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::BufReader;
use std::path::PathBuf;

use sim_objects::object_floats::VEHICLE_DRAG;
use sim_objects::phmo_floats::{self, MIN_DENSITY, WATER_PER_WU3};
use sim_tags::{Fault, TagBytes, TagLoc};

/// One tag's bytes at its address.
struct Ram {
    base: u32,
    bytes: Vec<u8>,
}

impl TagBytes for Ram {
    fn tag_count(&self) -> u32 {
        0
    }
    fn locate(&self, _: u16) -> Result<Option<TagLoc>, Fault> {
        Ok(None)
    }
    fn read(&self, at: u32, buf: &mut [u8]) -> Result<(), Fault> {
        let end = at.checked_sub(self.base).map(|o| o as usize + buf.len());
        match end {
            Some(end) if end <= self.bytes.len() => {
                buf.copy_from_slice(&self.bytes[(at - self.base) as usize..end]);
                Ok(())
            }
            _ => Err(Fault::Read { at, len: buf.len() as u32 }),
        }
    }
}

fn disc() -> Option<PathBuf> {
    let p = PathBuf::from(std::env::var_os("H2_DISC")?);
    p.exists().then_some(p)
}

/// Every `phmo` of every map on the disc: map, name, tag bytes.
fn each_phmo(path: &std::path::Path, mut visit: impl FnMut(&str, &str, Ram) -> bool) {
    let mut iso = xiso::Xiso::open(BufReader::new(File::open(path).unwrap())).unwrap();
    let part = iso.partition_offset();
    let mut entries = iso.entries().unwrap();
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    for file in entries.iter().filter(|e| !e.is_dir && e.path.to_ascii_lowercase().ends_with(".map")) {
        let mut map = map::Map::from_region(
            BufReader::new(File::open(path).unwrap()),
            part + u64::from(file.sector) * xiso::SECTOR,
            u64::from(file.size),
        )
        .unwrap();
        let found: Vec<_> = map
            .tags()
            .iter()
            .filter(|t| t.group == tags::collision::PHMO)
            .filter_map(|t| Some((t.id, t.name.clone()?, t.location.as_ref()?.address)))
            .collect();
        for (id, name, base) in found {
            let bytes = map.read_tag_bytes(id).unwrap();
            if !visit(&file.path, &name, Ram { base, bytes }) {
                return;
            }
        }
    }
}

/// The retail bodies of the note's table: tag, density in water's units
/// the note records (from the shapes' meshes; a sphere's or a pill's mesh
/// is a little under its volume), the tolerance the reader may differ by.
/// A density under [`MIN_DENSITY`] is given the floor.
const TABLE: &[(&str, f32)] = &[
    ("objects\\vehicles\\warthog\\warthog", 0.2295),
    ("objects\\vehicles\\ghost\\ghost", 0.226),
    ("objects\\vehicles\\banshee\\banshee", 0.053),
    ("objects\\vehicles\\scorpion\\scorpion", 0.356),
    ("objects\\vehicles\\wraith\\wraith", 0.353),
    ("objects\\vehicles\\spectre\\spectre", 0.2295),
    ("objects\\vehicles\\pelican\\pelican", 0.064),
    ("objects\\vehicles\\phantom\\phantom", MIN_DENSITY),
    ("objects\\gear\\human\\military\\crate_packing\\crate_packing", 0.2295),
    ("objects\\gear\\human\\military\\crate_packing_giant\\crate_packing_giant", 0.2295),
    ("objects\\gear\\covenant\\military\\crate_space\\crate_space", 0.2295),
    ("objects\\gear\\human\\industrial\\crate_tech\\crate_tech", 0.2295),
    ("objects\\gear\\human\\military\\drum_55gal\\drum_55gal", 0.2295),
    ("objects\\gear\\human\\military\\drum_12gal\\drum_12gal", 0.053),
    ("objects\\gear\\human\\military\\fusion_coil\\fusion_coil", 0.2295),
    ("objects\\gear\\human\\military\\blitzcan\\blitzcan", 0.053),
    ("objects\\weapons\\multiplayer\\ball\\ball", MIN_DENSITY),
    ("objects\\weapons\\multiplayer\\assault_bomb\\assault_bomb", 0.053),
    ("objects\\weapons\\melee\\gravity_hammer\\gravity_hammer", 0.2295),
    ("objects\\weapons\\melee\\jackal_shield\\jackal_shield", MIN_DENSITY),
    ("objects\\weapons\\fixed\\plasma_cannon\\plasma_cannon", 0.053),
];

/// The table's tags float at the density the note records: mass over the
/// shapes' volume against water's, 1 wu = 3.048 m, 1000 kg per cubic metre.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn phmo_floats_disc_table() {
    let Some(path) = disc() else {
        eprintln!("H2_DISC not set: skipped");
        return;
    };
    let mut found: BTreeMap<&str, (f32, f32, f32, [f32; 3], [f32; 3])> = BTreeMap::new();
    each_phmo(&path, |_, name, ram| {
        if let Some((key, _)) = TABLE.iter().find(|(n, _)| *n == name)
            && !found.contains_key(*key)
        {
            let model = phmo_floats::read(&ram, ram.base).unwrap();
            let volume: f32 = model.bodies.iter().filter(|b| b.mass > 0.0).flat_map(|b| &b.shapes).map(|s| s.volume()).sum();
            let f = phmo_floats::floater(&model, VEHICLE_DRAG).unwrap_or_else(|| panic!("{name}: no floater"));
            // The bodies' masses are the tag's.
            assert!((f.mass - model.mass).abs() <= 0.01 * model.mass, "{name}: {} of {}", f.mass, model.mass);
            found.insert(*key, (f.mass, volume, f.density, f.min, f.max));
        }
        found.len() < TABLE.len()
    });
    println!("{:<62} {:>10} {:>10} {:>8}  box (wu)", "tag", "mass", "volume wu3", "density");
    for (name, expected) in TABLE {
        let (mass, volume, density, min, max) = *found.get(name).unwrap_or_else(|| panic!("{name} is not on the disc"));
        println!(
            "{:<62} {:>10.3} {:>10.4} {:>8.4}  {:.2} x {:.2} x {:.2}",
            name.trim_start_matches("objects\\"),
            mass,
            volume,
            density,
            max[0] - min[0],
            max[1] - min[1],
            max[2] - min[2]
        );
        assert!((density - expected).abs() < 0.02, "{name}: {density} against the note's {expected}");
        assert!(density < 1.0, "{name} floats");
        // Mass over the volume of water the shapes displace.
        assert!((density.max(MIN_DENSITY) - (mass / (volume * WATER_PER_WU3)).max(MIN_DENSITY)).abs() < 1e-4);
    }
}

/// Every physics model on the disc reads, and none is denser than water.
#[test]
#[ignore = "reads the Halo 2 disc ($H2_DISC)"]
fn phmo_floats_disc_sweep() {
    let Some(path) = disc() else {
        eprintln!("H2_DISC not set: skipped");
        return;
    };
    let (mut tags, mut bodies, mut none) = (0u32, 0u32, Vec::new());
    let mut sinks: BTreeMap<String, f32> = BTreeMap::new();
    let mut seen = std::collections::BTreeSet::new();
    each_phmo(&path, |_, name, ram| {
        if !seen.insert(name.to_string()) {
            return true;
        }
        tags += 1;
        let model = phmo_floats::read(&ram, ram.base).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        match phmo_floats::floater(&model, VEHICLE_DRAG) {
            Some(f) => {
                bodies += 1;
                assert!(f.density.is_finite() && f.density >= MIN_DENSITY, "{name}: {}", f.density);
                if f.density >= 1.0 {
                    sinks.insert(name.to_string(), f.density);
                }
            }
            None => none.push(name.to_string()),
        }
        true
    });
    println!("{tags} distinct phmo tags, {bodies} with a floater, {} without, {} at or over water's density", none.len(), sinks.len());
    for (name, d) in &sinks {
        println!("  sinks: {name}: {d:.3}");
    }
    for name in none.iter().take(40) {
        println!("  no floater: {name}");
    }
    assert!(tags > 100, "{tags}");
}
