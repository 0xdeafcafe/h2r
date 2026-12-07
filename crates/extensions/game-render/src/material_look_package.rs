//! The `content/sky` package's material looks in force
//! (`level_light::material_look_package`), read at the checkout the game
//! mounted, and the glow dial by shader datum.
pub use level_light::material_look_package::*;

use crate::sky_light_package::DIR;

/// Reads the package for `map` and keeps it, once per map load
/// (`level_light::material_look_package::ensure_in`).
pub fn ensure(map: &str, generation: u64) {
    #[cfg(feature = "gpu")]
    let package = game_core::native_map::checkout_path(DIR);
    #[cfg(not(feature = "gpu"))]
    let package = std::path::PathBuf::from(DIR);
    ensure_in(map, generation, package);
}

/// The glow dial of the shader tag with datum `shader` in the running map.
pub fn glow_scale_of_datum(shader: u32) -> f32 {
    match sim_bridge::tag_names::path_of(shader) {
        Some(path) => glow_scale(&path),
        None => 1.0,
    }
}
