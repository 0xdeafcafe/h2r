//! The Halo 1 maps, for the tests over a disc: one test each.

/// One test for each Halo 1 map, named `map_<stem>`, that runs `$check`
/// with the source and the stem as the part `$part`: the campaign, the
/// disc's multiplayer maps, Halo PC's own and the community's.
macro_rules! every_map {
    ($part:literal, $check:path) => {
        $crate::every_map! { $part, $check;
            map_a10 "a10", map_a30 "a30", map_a50 "a50", map_b30 "b30", map_b40 "b40",
            map_c10 "c10", map_c20 "c20", map_c40 "c40", map_d20 "d20", map_d40 "d40",
            map_beavercreek "beavercreek", map_bloodgulch "bloodgulch",
            map_boardingaction "boardingaction", map_carousel "carousel", map_chillout "chillout",
            map_damnation "damnation", map_hangemhigh "hangemhigh", map_longest "longest",
            map_prisoner "prisoner", map_putput "putput", map_ratrace "ratrace",
            map_sidewinder "sidewinder", map_wizard "wizard",
            map_dangercanyon "dangercanyon", map_deathisland "deathisland",
            map_gephyrophobia "gephyrophobia", map_icefields "icefields",
            map_infinity "infinity", map_timberland "timberland",
            map_yoyorast_island_v2 "yoyorast_island_v2",
        }
    };
    ($part:literal, $check:path; $($name:ident $stem:literal,)+) => {
        /// The maps the tests of this part name.
        #[allow(dead_code)]
        pub const MAPS: &[&str] = &[$($stem),+];
        $(
            #[test]
            #[ignore = "reads the Halo 1 disc: cargo xtask import-check"]
            fn $name() {
                $crate::disc::run($part, $stem, $check);
            }
        )+
    };
}
pub(crate) use every_map;
