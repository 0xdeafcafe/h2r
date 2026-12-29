//! Every part of the Halo 3 converters over every map of the disc and the
//! map packs, nothing written: the first layer of `cargo xtask import-check`
//! (docs/tools/import-check/import-check.md).
//!
//! One module a part and one test a map, so a failure names both. Each test
//! names every fault of its map. They read `$H3_ISO` (else
//! `disc/halo3.iso`), `$H3X` (else `disc/h3x`) and the extracted Halo 2 in
//! `$H2_TAGS` (else the game's own data), none of which is written.

mod animation;
mod bitmaps;
mod disc;
mod lightmaps;
#[path = "../common/maps.rs"]
mod maps;
mod materials;
mod models;
mod objects;
mod plants;
mod scripts;
mod sounds;
mod structure;
mod water;

fn install(files: tags::defs::Files) {
    tags::defs::install(files);
    h2_game::register();
    h1_game::register();
    h3_game::register();
}
tag_defs_data::install_for_tests!(crate::install);

pub(crate) use maps::every_map;

/// A map with no test would never be checked.
#[test]
#[ignore = "reads the Halo 3 disc: cargo xtask import-check"]
fn every_map_of_the_disc_has_a_test() {
    disc::run("maps", "all", |source, _, faults| {
        let Some(on_disc) = faults.ok("listing the maps", h3_import::h3_store_import::playable(source.maps())) else { return };
        for map in on_disc.iter().filter(|map| !structure::MAPS.contains(&map.as_str())) {
            faults.add(format!("{map} has no test: add it to every_map"));
        }
        for map in structure::MAPS.iter().filter(|map| !on_disc.iter().any(|m| m == *map)) {
            faults.add(format!("{map} is in no disc or map pack"));
        }
    });
}
