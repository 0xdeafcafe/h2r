//! The `content/sky` package's sky-light items in force
//! (`level_light::sky_light_package`), read at the checkout the game mounted.
pub use level_light::sky_light_package::*;

/// Puts the item of map `map` at map load `generation` in force, once per
/// load (`level_light::sky_light_package::ensure_for_match` over the checkout's
/// package).
pub fn ensure(mem: &dyn guest_layout::memory::GuestMemory, map: &str, generation: u64) {
    #[cfg(feature = "gpu")]
    let package = game_core::native_map::checkout_path(DIR);
    #[cfg(not(feature = "gpu"))]
    let package = std::path::PathBuf::from(DIR);
    let level = Level { game: game_of(map).map(str::to_owned), bound: true };
    ensure_for_level(map, generation, package, || {
        game_core::variant_ext::in_game(&game_core::layout_glue::ReadGm(mem)).day_night()
    }, &level);
}

/// The game the loaded level `map` is of, as a sky preset routes it
/// (`content::package::SKY_GAMES`): the movement and health model of the
/// sandbox its image was built for (`game_core::sandbox::loaded`); a level
/// served from its own file is the host's (`None` with no game registered).
pub fn game_of(map: &str) -> Option<&'static str> {
    game_core::sandbox::game_word(map)
}
