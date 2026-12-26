//! The World: a level open for editing, with one tool in hand
//! (docs/apps/studio/design/world.md).

#![allow(dead_code)]

#[cfg(all(test, feature = "native"))]
mod bench;
#[cfg(feature = "native")]
mod events;
mod hand;
