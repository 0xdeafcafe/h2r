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
    ensure_for_match(map, generation, package, || {
        game_core::variant_ext::in_game(&game_core::layout_glue::ReadGm(mem)).day_night()
    });
}
