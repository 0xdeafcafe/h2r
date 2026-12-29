//! The Halo 1 level conversion over every map, nothing written: the first
//! layer of `cargo xtask import-check`
//! (docs/tools/import-check/import-check.md).
//!
//! The converters of single assets have their own tests over every map, in
//! their crates (`h1-assets`, `h1-convert`, `h1-objects`, `h1-campaign`).
//! These read `$H1_ISO`, `$H1PC`, `$H1PCCE` and `$H2_DISC` (else `disc/`)
//! and the extracted Halo 2 in `$H2_TAGS` (else the game's own data).

mod disc;
mod level;
#[path = "../common/maps.rs"]
mod maps;

pub(crate) use maps::every_map;

tag_defs_data::install_for_tests!();

/// A map with no test would never be checked.
#[test]
#[ignore = "reads the Halo 1 disc: cargo xtask import-check"]
fn every_map_of_the_disc_has_a_test() {
    disc::run("maps", "all", |source, _, faults| {
        let there: Vec<&str> = source.stems().collect();
        for map in there.iter().filter(|map| !level::MAPS.contains(map)) {
            faults.add(format!("{map} has no test: add it to every_map"));
        }
        for map in level::MAPS.iter().filter(|map| !there.contains(map)) {
            faults.add(format!("{map} is on no disc and in no folder"));
        }
    });
}
