//! What a surface material's name comes to, for the ground
//! (docs/apps/studio/ground.md, "What it is made of") and the block-out
//! (docs/apps/studio/blockout.md, "Base textures"): the running game, the
//! renderer's own process and Studio read the same shader, picture and
//! repeat for one name.
//!
//! ```text
//!  dev, starter/<name>, shad:<path>   ground/<name>
//!            │ Starter::resolve            │ sources::source
//!            ▼                             ▼
//!     a shader of the disc        a shader, its level and which of its
//!     and the map that has it     pictures ── ground::Found ─> a square
//! ```

pub mod ground;
pub mod kind;
pub mod lay;
pub mod sources;
pub mod starter;

pub use kind::Kind;
pub use sources::{Biome, Source};
pub use starter::{Resolved, Starter};

/// What can go wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// A material name that comes to no shader.
    #[error("material: {0}")]
    Material(String),
    /// The map lacks what a material is read from.
    #[error("map: {0}")]
    Map(String),
}

pub type Result<T> = std::result::Result<T, Error>;
