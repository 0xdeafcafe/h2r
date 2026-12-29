//! The world of a level imported from another game, as the renderer draws it
//! (docs/engine/native-render/world/imported-level.md). The game and a
//! process with no game (`level-view`) make it by the same steps:
//!
//! ```text
//!  a BSP's materials ─> Looks ──────────────────────────────┐
//!  the scenario's atmospheres ─> SourceFog ─────────────────┤
//!  <data>/lightmaps, <data>/materials ─> Structure ─────────┼─> Halo3 ─> ProgramSet
//!    (by the BSP's index and its structure's checksum)      │     └─> the level the
//!                                                           │         object parts are in
//!  no game: Read::of ─> Drawn ─> the world's stages ────────┘
//! ```
//!
//! What a material looks like, how it is lit and what its shader does are
//! the game crates' (`h1_render`, `h3_render`). This crate only finds what
//! they need and says what is missing.

pub mod alone;
pub mod halo3;
pub mod looks;
pub mod packs;

pub use alone::{Drawn, Read, Shared};
pub use halo3::{Halo3, InLevel, Pictures, SourceFog, hide};
pub use looks::{Left, Looks};
pub use packs::Structure;
