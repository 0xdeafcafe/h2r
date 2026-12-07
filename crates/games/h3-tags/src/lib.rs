//! Halo 3's tag layouts, kept out of the shared format crates
//! (docs/dev/multi-game.md).
//!
//! [`shader`] is the material root the store and a built map hold (group
//! `rmsh`).
//!
//! [`weapons`] is the pickup glyph set of the Halo 3 weapons and grenades.
#![forbid(unsafe_code)]

pub mod shader;
pub mod weapons;
