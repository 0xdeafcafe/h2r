//! What converted Halo 1 shaders name for the game to answer:
//! `h1convert::shad` writes them; `boot` (`h1_script_builtins::countdown`,
//! `h1_cinematics`) looks them up in guest memory.

/// Names of the object functions that provide the Halo 1 engine timer's
/// individual digits. The boot feature resolves these names in the loaded
/// cache's StringID table before answering the shader's function lookups.
pub const COUNTDOWN_DIGITS: [&str; 9] = [
    "h1_countdown_digit_0",
    "h1_countdown_digit_1",
    "h1_countdown_digit_2",
    "h1_countdown_digit_3",
    "h1_countdown_digit_4",
    "h1_countdown_digit_5",
    "h1_countdown_digit_6",
    "h1_countdown_digit_7",
    "h1_countdown_digit_8",
];

/// Final unbound colour of a converted model reflection parameter block.
pub const MODEL_REFLECTION_SIGNATURE: u32 = u32::from_le_bytes(*b"H1rf");

/// Facing/grazing RGB followed by facing/grazing alpha, before the saved copy.
pub fn model_reflection_start(original_colors: usize) -> Option<usize> {
    match original_colors {
        7 => Some(1),
        8 => Some(4),
        _ => None,
    }
}

/// Whether a shader template is a water one, which the renderer gives a
/// lake mirror where a part of it is flat (`native_render::world::WaterPlane`,
/// `frame_graph::lake`): a template in a `water` folder
/// (`shaders\shader_templates\water\...`: the ocean's `water_static`, the
/// pools' `water_pool` and `water_pool_static`, the lakes'). The shore's
/// `transparent\waves` is not: its stages are foam images, with no
/// reflection a mirror could stand in for. Both halves keep to it: a
/// Halo 1 `swat` converts to the `water_pool` stem
/// (`h1convert::shad::WATER_POOL`), so its flat parts mirror on a Halo 1
/// level as a Halo 2 pool's do
/// (docs/rewrites/native-render/h1-live-reflections.md, slice 1).
pub fn is_water_template(name: &str) -> bool {
    name.split(['\\', '/']).any(|part| part.eq_ignore_ascii_case("water"))
}
