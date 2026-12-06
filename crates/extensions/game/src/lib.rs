//! Our additions to the game: the façade over `game-core` and the leaf crates.
//! It keeps registration, the plan and the agent's methods, which name every feature.
//!
//! `boot` is the composition root above this crate and re-exports it.
#![recursion_limit = "256"]

// Everything in the core crate answers to `game::x` and `crate::x` as before.
pub use game_core::*;
// The VR modules answer to `game::x` too.
pub use game_vr::*;
// The Superbounce and Pogo Stick modules (docs/dev/crate-structure.md); they answer to `game::x` through `pub use game_superbounce::*`.
pub use game_superbounce::*;
// The Halo 1 modules (docs/dev/crate-structure.md); they answer to `game::x` through `pub use h1_runtime::*`.
pub use h1_runtime::*;
// The rules runtime, the Firefight host and the actors' net modules answer to `game::x` too.
#[cfg(feature = "rules")]
pub use game_rules::*;
// The Forge's modules answer to `game::x` too.
pub use game_forge::*;
// Theater's modules answer to `game::x` too.
pub use game_theater::*;
// The render glue, HUD draws and render packages answer to `game::x` too.
pub use game_render::*;

pub mod agent_methods;
mod agent_route;
mod guest_calls;
pub use guest_calls::GUEST_CALL_LISTS;
// The feature registration boot and the browser share (registration.rs),
// and the browser's whole plan over it (plan.rs).
pub mod registration;
/// What a unit test of the kit calls where boot would have registered the leaves' screens
/// (`ui_kit::screen_registry`) and the modes' hooks (`mode_hooks`, `forge_view`): the root names
/// the façade's registration, so no core module does.
#[cfg(test)]
pub(crate) fn install_leaf_screens() {
    registration::register_screens();
    registration::register_mode_hooks();
}

/// Hands [`install_leaf_screens`] to `game-core` (`game_core::LEAF_INSTALL`)
/// when this crate's test binary starts, before any test: core's lazy test
/// installs then register the leaves as boot does. A start-up entry, as
/// the `ctor` crate makes, without the dependency.
#[cfg(test)]
#[used]
#[cfg_attr(target_vendor = "apple", unsafe(link_section = "__DATA,__mod_init_func"))]
#[cfg_attr(target_os = "linux", unsafe(link_section = ".init_array"))]
static INSTALL_LEAVES_FOR_TESTS: extern "C" fn() = {
    extern "C" fn install() {
        let _ = game_core::LEAF_INSTALL.set(install_leaf_screens);
    }
    install
};
pub mod plan;
pub mod snapshot_probe;
// `audio.meter`: the host mixer's output level (docs/platform/audio/audio.md).
pub mod mixer_meter;

// The announcer against the superbounce HUD: both crates, so the test lives here.
#[cfg(test)]
#[path = "medal_announcer_tests.rs"]
mod medal_announcer_tests;

// Core tests that need the leaves' screens and mode hooks.
#[cfg(test)]
mod core_whole_game_tests;
