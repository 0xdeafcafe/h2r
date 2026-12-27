//! One level drawn by the renderer alone, in a process of its own
//! (docs/apps/studio/level-view.md).
//!
//! ```text
//!  socket ─> server ─> state ─> draw loop ─> level (native-render) ─> picture
//!            one thread    ^    the main thread  ^                    surface or ring
//!            a connection  └────── read ─────────┘ a thread an open
//! ```
//!
//! It answers the picture and camera calls the game answers, with the same
//! types, so a client reads either one. It has no guest, no simulation and
//! no game crate.

pub mod carried;
pub mod decals;
pub mod draw;
pub mod fog;
pub mod ground;
pub mod level;
pub mod opaque;
pub mod picture;
pub mod plants;
pub mod read;
pub mod scene;
pub mod server;
pub mod state;
pub mod wire;

/// The binary's file name, without the platform's suffix.
pub const BIN: &str = "level-view";
