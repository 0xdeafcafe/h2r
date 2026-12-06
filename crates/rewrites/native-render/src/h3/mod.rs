//! Halo 3's material families, drawn natively (docs/tools/h3/materials.md).
//!
//! `tags::material::ShaderLibrary::drawn` names a stored Halo 3 shader
//! (group `rmsh`, `tags::h3_shader`); [`world::H3World`] binds the level's
//! to the world pass and draws each through its family's WGSL, lit by the
//! BSP's Halo 3 lightmap bundle. Halo 3's maths is hand-written from the
//! retail microcode; [`reference`] is the CPU copy the WGSL is checked
//! against.

pub mod exposure;
pub mod reference;
pub mod world;

/// The standard family: base times detail times `albedo_color`, lit by the
/// SH lightmap's diffuse light ([`reference::shade`]).
pub const STANDARD: &str = include_str!("standard.wgsl");
