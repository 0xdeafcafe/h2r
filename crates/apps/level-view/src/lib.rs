//! One level drawn by the renderer alone: in Studio, by Studio's own frames
//! ([`desk`], [`level`]), or in a process of its own, which is this diagram
//! (docs/apps/studio/level-view.md).
//!
//! ```text
//!  socket ─> server ─> state ─> draw loop ─> level (native-render) ─> picture
//!            one thread    ^    the main thread  ^                    surface or ring
//!            a connection  └────── read ─────────┘ a thread an open
//! ```
//!
//! The process answers the picture and camera calls the game answers, with
//! the same types, so a client reads either one. There is no guest, no
//! simulation and no game crate in either.
//!
//! Without the feature `process` it is the layers of a level's scene alone
//! ([`scene`], [`imported`], [`decals`], [`plants`], [`fog`]): the browser's Studio draws a
//! level by them, in the page.

#[cfg(feature = "process")]
pub mod bodies;
pub mod carried;
pub mod atlas;
#[cfg(feature = "process")]
pub mod atlas_picture;
pub mod decals;
#[cfg(feature = "process")]
pub mod desk;
#[cfg(feature = "process")]
pub mod draw;
pub mod fog;
#[cfg(feature = "process")]
pub mod ground;
pub mod imported;
#[cfg(feature = "process")]
pub mod level;
#[cfg(feature = "process")]
pub mod opaque;
#[cfg(feature = "process")]
pub mod picture;
pub mod plants;
#[cfg(feature = "process")]
pub mod read;
pub mod scene;
#[cfg(feature = "process")]
pub mod server;
#[cfg(feature = "process")]
pub mod state;
#[cfg(feature = "process")]
pub mod water;
#[cfg(feature = "process")]
pub mod weather;
#[cfg(feature = "process")]
pub mod wire;

/// The binary's file name, without the platform's suffix.
pub const BIN: &str = "level-view";
