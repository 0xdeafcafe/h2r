//! Halo 3's side of the engine's render seams (docs/dev/multi-game.md):
//! its material families, drawn natively (docs/games/h3/materials.md).
//!
//! `tags_material::ShaderLibrary::drawn` names a stored Halo 3 shader
//! (group `rmsh`, `h3_tags::shader`); [`world::H3World`] binds the level's
//! to the world pass (as a `native_render::family::ShaderFamily`) and draws
//! each through its family's WGSL, lit by the BSP's Halo 3 lightmap bundle.
//! [`objects::H3Objects`] draws an object model's parts through the same
//! family, lit by the object's light probe ([`probe`]). Both add the view's
//! dynamic lights and, under Lighting Dynamic, their shadows and the live
//! sun ([`lights`]; docs/games/h3/dynamic-lighting.md). Halo 3's maths is
//! hand-written from the retail microcode; [`reference`] is the CPU copy
//! the WGSL is checked against. [`water`] is its water on the engine's
//! game-neutral water module, and [`exposure`] its luminance-driven camera
//! exposure, measured by a frame stage ([`exposure_stage`]) the app
//! registers ([`register`]).

pub mod bundles;
pub mod camera_atmosphere;
pub mod colour_fns;
pub mod day;
pub mod draw_slots;
pub mod exposure;
pub mod exposure_stage;
pub mod lights;
pub mod object_light;
pub mod objects;
pub mod probe;
pub mod reference;
pub mod water;
pub mod world;

/// The standard family: base times detail times `albedo_color`, lit by the
/// SH lightmap's diffuse light ([`reference::shade`]), with the atmosphere
/// routine ([`ATMOSPHERE`]) its vertex stage runs.
pub const STANDARD: &str = concat!(include_str!("atmosphere.wgsl"), "\n", include_str!("standard.wgsl"));

/// Halo 3's atmosphere (`atmosphere.wgsl`): its constants and `h3_scatter`,
/// shared by the family's vertex stages and the water.
pub const ATMOSPHERE: &str = include_str!("atmosphere.wgsl");

/// The object vertex stage the standard family draws an object part with
/// ([`objects::source`]): skinned by the palette, lit by the probe.
pub const OBJECT: &str = include_str!("object.wgsl");

/// Registers Halo 3's render seams: its frame stage, the luminance
/// measure, and its probes as the Halo 2 object passes' light on a Halo 3
/// level ([`object_light`]). The app calls it at startup; a later call (a
/// second boot in one process) registers nothing more.
pub fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        native_render::frame_graph::game_stages::register(Box::new(exposure_stage::Measure));
        engine::render::level_light::register(Box::new(object_light::ProbeLight));
    });
}
