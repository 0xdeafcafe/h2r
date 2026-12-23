//! Halo 3's side of the engine's render seams (docs/dev/multi-game.md):
//! its material families, drawn natively (docs/games/h3/materials.md).
//!
//! [`world::H3Look::read`] decodes a stored Halo 3 shader (group `rmsh`)
//! from [`tags_material::ShaderLibrary`]. [`world::H3World`] binds the level's
//! shaders to the world pass as a `native_render::family::ShaderFamily` and draws
//! each through its family's WGSL, lit by the BSP's Halo 3 lightmap bundle.
//! [`objects::H3Objects`] draws an object model's parts through the same
//! family, lit by the object's light probe ([`probe`]). Both add the view's
//! dynamic lights and, under Lighting Dynamic, their shadows and the live
//! sun ([`lights`]; docs/games/h3/dynamic-lighting.md). Halo 3's maths is
//! hand-written from the retail microcode; [`reference`] is the CPU copy
//! the WGSL is checked against. [`water`] is its water on the engine's
//! game-neutral water module, and [`exposure`] its luminance-driven camera
//! exposure, measured by the engine's measure stage
//! (`native_render::exposure`).

pub mod bundles;
pub mod camera_atmosphere;
pub mod colour_fns;
pub mod damage_glow;
#[cfg(test)]
mod cook_torrance_tests;
pub mod day;
pub mod draw_slots;
pub mod exposure;
pub mod lights;
pub mod object_light;
pub mod objects;
pub mod probe;
pub mod reference;
pub mod sky_sun;
pub mod water;
pub mod world;

/// The standard family combines SH diffuse light ([`reference::shade`])
/// with supported object reflections ([`reference::cook_torrance`]).
/// Its vertex stage runs the atmosphere routine ([`ATMOSPHERE`]).
pub const STANDARD: &str = concat!(
    include_str!("atmosphere.wgsl"), "\n", include_str!("cook_torrance.wgsl"), "\n", include_str!("two_lobe_phong.wgsl"), "\n",
    include_str!("terrain_specular.wgsl"), "\n", include_str!("plasma_visibility.wgsl"), "\n",
    include_str!("standard.wgsl")
);

/// Halo 3's atmosphere (`atmosphere.wgsl`): its constants and `h3_scatter`,
/// shared by the family's vertex stages and the water.
pub const ATMOSPHERE: &str = include_str!("atmosphere.wgsl");

/// The object vertex stage the standard family draws an object part with
/// ([`objects::source`]): skinned by the palette, lit by the probe.
pub const OBJECT: &str = include_str!("object.wgsl");

/// The word Halo 3's cluster source claims its levels by: the render glue
/// gives it to a BSP that has a Halo 3 import bundle
/// (`native_render::cluster_light::LevelFacts::marker`).
pub const MARKER: u32 = u32::from_le_bytes(*b"h3lm");

/// Halo 3's source of Dynamic's cluster constants
/// (`native_render::cluster_light`). A Halo 3 level's lighting is all
/// baked (its SH lightmaps; the live passes draw gameplay lights only), so
/// every light placement is counted, and the bundle's sky sun is the sun.
pub struct ImportedClusters;

impl native_render::cluster_light::ClusterSource for ImportedClusters {
    fn name(&self) -> &'static str {
        "halo 3"
    }

    fn claims(&self, facts: &native_render::cluster_light::LevelFacts<'_>) -> bool {
        facts.marker == Some(MARKER)
    }

    fn lights(&self, facts: &native_render::cluster_light::LevelFacts<'_>) -> Vec<native_render::cluster_light::PlacedLight> {
        facts.lights.iter().map(|l| native_render::cluster_light::PlacedLight { bake_only: true, ..*l }).collect()
    }
}

/// Registers Halo 3's render seams: its probes as the Halo 2 object passes' light on a Halo 3
/// level ([`object_light`]), and its HUD's default damage glow ([`damage_glow`]). The app calls it at startup; a later call (a
/// second boot in one process) registers nothing more.
pub fn register() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        engine::render::level_light::register(Box::new(object_light::ProbeLight));
        native_render::cluster_light::register(Box::new(ImportedClusters));
        hud_kit_core::damage_glow::register_default(Box::new(damage_glow::Halo3Glow));
    });
}
