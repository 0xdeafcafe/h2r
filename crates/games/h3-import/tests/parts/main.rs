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
mod materials;
mod models;
mod objects;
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

/// One test for each Halo 3 map, named `map_<stem>`, that runs `$check`
/// with the source and the stem as the part `$part`.
macro_rules! every_map {
    ($part:literal, $check:path) => {
        $crate::every_map! { $part, $check;
            map_chill "chill", map_construct "construct", map_cyberdyne "cyberdyne",
            map_deadlock "deadlock", map_guardian "guardian", map_isolation "isolation",
            map_riverworld "riverworld", map_salvation "salvation", map_shrine "shrine",
            map_snowbound "snowbound", map_zanzibar "zanzibar",
            map_005_intro "005_intro", map_010_jungle "010_jungle", map_020_base "020_base",
            map_030_outskirts "030_outskirts", map_040_voi "040_voi", map_050_floodvoi "050_floodvoi",
            map_070_waste "070_waste", map_100_citadel "100_citadel", map_110_hc "110_hc",
            map_120_halo "120_halo", map_130_epilogue "130_epilogue",
            map_armory "armory", map_bunkerworld "bunkerworld", map_chillout "chillout",
            map_descent "descent", map_docks "docks", map_fortress "fortress",
            map_ghosttown "ghosttown", map_lockout "lockout", map_midship "midship",
            map_sandbox "sandbox", map_sidewinder "sidewinder", map_spacecamp "spacecamp",
            map_warehouse "warehouse",
        }
    };
    ($part:literal, $check:path; $($name:ident $stem:literal,)+) => {
        /// The maps the tests of this part name.
        #[allow(dead_code)]
        pub const MAPS: &[&str] = &[$($stem),+];
        $(
            #[test]
            #[ignore = "reads the Halo 3 disc: cargo xtask import-check"]
            fn $name() {
                $crate::disc::run($part, $stem, $check);
            }
        )+
    };
}
pub(crate) use every_map;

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
