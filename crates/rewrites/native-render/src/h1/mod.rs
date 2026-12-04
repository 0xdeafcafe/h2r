//! Halo 1's shader family, drawn natively (docs/rewrites/native-render/h1-shaders.md).
//!
//! `tags::material::ShaderLibrary::drawn` names a Halo 1 group; [`look`]
//! turns it into an [`look::H1Look`]; [`pipeline`] caches the wgpu pipeline
//! of its key. Halo 1's maths is hand-written Rust and WGSL. A Halo 2
//! material never comes here.

pub mod blend;
pub mod look;
pub mod object;
pub mod objects;
pub mod pipeline;
pub mod plasma;
pub mod reference;
pub mod world;

/// WGSL shared by every family program.
pub const COMMON: &str = include_str!("common.wgsl");
/// The view block and the view epilogue every family program draws through.
pub const VIEW: &str = include_str!("view.wgsl");
/// The placeholder program every group draws with until its family is built.
pub const PLACEHOLDER: &str = include_str!("placeholder.wgsl");

/// A family's WGSL: [`COMMON`] and [`VIEW`] ahead of its `body`.
pub fn source(body: &str) -> String {
    format!("{COMMON}\n{VIEW}\n{body}")
}
