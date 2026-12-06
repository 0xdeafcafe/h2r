//! Halo 3's material families, drawn natively (docs/games/h3/materials.md).
//!
//! `tags::material::ShaderLibrary::drawn` names a stored Halo 3 shader
//! (group `rmsh`, `tags::h3_shader`); [`world::H3World`] binds the level's
//! to the world pass and draws each through its family's WGSL, lit by the
//! BSP's Halo 3 lightmap bundle. [`objects::H3Objects`] draws an object
//! model's parts through the same family, lit by the object's light probe
//! ([`probe`]). Both add the view's dynamic lights and, under Lighting
//! Dynamic, their shadows and the live sun ([`lights`];
//! docs/games/h3/dynamic-lighting.md). Halo 3's maths is hand-written from the retail microcode;
//! [`reference`] is the CPU copy the WGSL is checked against.

pub mod exposure;
pub mod lights;
pub mod objects;
pub mod probe;
pub mod reference;
pub mod water;
pub mod world;

/// The standard family: base times detail times `albedo_color`, lit by the
/// SH lightmap's diffuse light ([`reference::shade`]).
pub const STANDARD: &str = include_str!("standard.wgsl");

/// The object vertex stage the standard family draws an object part with
/// ([`objects::source`]): skinned by the palette, lit by the probe.
pub const OBJECT: &str = include_str!("object.wgsl");
