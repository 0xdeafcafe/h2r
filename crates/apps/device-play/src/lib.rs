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
mod apple_pair;
#[cfg(not(target_arch = "wasm32"))]
pub mod build;
#[cfg(not(target_arch = "wasm32"))]
pub mod content;
#[cfg(not(target_arch = "wasm32"))]
pub mod crashes;
#[cfg(not(target_arch = "wasm32"))]
pub mod debugger;
#[cfg(not(target_arch = "wasm32"))]
pub mod driver;
#[cfg(not(target_arch = "wasm32"))]
pub mod find;
#[cfg(not(target_arch = "wasm32"))]
pub mod items;
#[cfg(not(target_arch = "wasm32"))]
mod joining;
#[cfg(not(target_arch = "wasm32"))]
pub mod kept;
#[cfg(not(target_arch = "wasm32"))]
pub mod live;
#[cfg(not(target_arch = "wasm32"))]
pub mod machine;
#[cfg(not(target_arch = "wasm32"))]
pub mod made_of;
#[cfg(not(target_arch = "wasm32"))]
pub mod order;
#[cfg(not(target_arch = "wasm32"))]
mod pace;
#[cfg(not(target_arch = "wasm32"))]
pub mod quest;
#[cfg(not(target_arch = "wasm32"))]
pub mod relay;
#[cfg(not(target_arch = "wasm32"))]
pub mod remedy;
#[cfg(not(target_arch = "wasm32"))]
pub mod route;
#[cfg(not(target_arch = "wasm32"))]
pub mod run;
#[cfg(not(target_arch = "wasm32"))]
pub mod seed;
#[cfg(not(target_arch = "wasm32"))]
pub mod setup;
#[cfg(not(target_arch = "wasm32"))]
pub mod talk;
#[cfg(not(target_arch = "wasm32"))]
pub mod terminal;
#[cfg(not(target_arch = "wasm32"))]
pub mod tools;
#[cfg(not(target_arch = "wasm32"))]
mod watch;
#[cfg(not(target_arch = "wasm32"))]
pub mod xbox;

#[cfg(all(test, unix))]
mod stand_in;
#[cfg(test)]
mod temp;
#[cfg(all(test, unix))]
mod tests;
