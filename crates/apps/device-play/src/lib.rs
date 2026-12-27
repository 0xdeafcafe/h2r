//! The game on a person's own devices (docs/apps/device-play/device-play.md):
//! one action that works out what is stale and does only that, and what
//! follows the game that then runs there.
//!
//! [`board`] is what a window or a command says of it, as plain data. The
//! rest is the machinery, which a browser has none of.

pub mod board;

#[cfg(not(target_arch = "wasm32"))]
mod apk;
#[cfg(not(target_arch = "wasm32"))]
pub mod apple;
#[cfg(not(target_arch = "wasm32"))]
pub mod build;
#[cfg(not(target_arch = "wasm32"))]
pub mod content;
#[cfg(not(target_arch = "wasm32"))]
pub mod driver;
#[cfg(not(target_arch = "wasm32"))]
pub mod kept;
#[cfg(not(target_arch = "wasm32"))]
pub mod quest;
#[cfg(not(target_arch = "wasm32"))]
pub mod remedy;
#[cfg(not(target_arch = "wasm32"))]
pub mod seed;
#[cfg(test)]
mod temp;
#[cfg(not(target_arch = "wasm32"))]
pub mod tools;
