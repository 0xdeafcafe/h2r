//! The World: a level open for editing, with one tool in hand
//! (docs/apps/studio/design/world.md).

#![allow(dead_code)]

#[cfg(feature = "native")]
mod ground;
mod hand;
#[cfg(feature = "native")]
mod land;
#[cfg(feature = "native")]
mod paint;
