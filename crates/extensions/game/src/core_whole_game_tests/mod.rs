//! Tests that moved out of `game-core` because they need the leaves.
//! The leaves register their screens and mode hooks in this crate's test
//! binary (`register_leaf_screens`, `INSTALL_LEAVES_FOR_TESTS`); `game-core`'s has none.

#[cfg(feature = "rules")]
mod coop_roster;
mod lobby_mode;
mod markers_world;
mod ui_kit_animation;
mod ui_kit_content;
mod ui_kit_data;
mod ui_kit_inject;
mod ui_kit_page;
mod ui_kit_screens;
