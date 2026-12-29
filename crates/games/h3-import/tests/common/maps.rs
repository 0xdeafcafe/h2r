//! The Halo 3 maps, for the tests over a disc: one test each.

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
