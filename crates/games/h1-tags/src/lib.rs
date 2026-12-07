//! Halo 1's tag layouts and script slots: what the converters write and the
//! runtime reads, kept out of the shared format crates
//! (docs/dev/multi-game.md).
//!
//! | Module | Holds |
//! |---|---|
//! | [`attachment`] | The attachment population word and the point physics an effect's attachment carries |
//! | [`glow`] | The marker-chain glow's extra inputs in a Halo 2 layer |
//! | [`lightning`] | The lightning endpoints a layer carries |
//! | [`conversation`] | The wire contract between converted conversations and the runtime |
//! | [`ai_slots`] | Converted AI calls on the retail Halo 2 interpreter, and the `hs` seam they register through |
//! | [`weapons`] | The pickup glyphs for the Halo 1 weapons |
#![forbid(unsafe_code)]

pub mod ai_slots;
pub mod attachment;
pub mod conversation;
pub mod glow;
pub mod lightning;
pub mod weapons;

/// Registers this crate's seam implementations with the engine crates that
/// call them: `hs`'s marked calls (`hs::marked`). Idempotent; the
/// composition root and the converters' entry points call it.
pub fn register() {
    hs::marked::register(&ai_slots::MarkedAiControl);
}
