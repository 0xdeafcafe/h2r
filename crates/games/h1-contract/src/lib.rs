//! The names both Halo 1 halves share: what the converters (`h1text`,
//! `h1scripts`, `h1_convert`, in `crates/tools`) write into a converted map,
//! and what the game's Halo 1 hooks (`boot`) read back from guest memory.
//!
//! Only names, offsets, markers, slot tables and small layout types live
//! here, so the in-game half needs no converter crate
//! (docs/dev/crate-structure.md, "W3. The Halo 1 merge"). The converters
//! re-export each item from the module it was written beside, so
//! `h1_assets::text::hud::SCENARIO_HELP` and `h1_contract::hud::SCENARIO_HELP` are
//! the same constant.
//!
//! - [`hud`]: the converted `hmt ` tag's runtime fields and the controller
//!   glyphs of a mission message (docs/games/h1/campaign/text.md).
//! - [`hud_builtins`]: the retired Halo 2 script slots the HUD controls
//!   and the scenario help list are installed on.
//! - [`cinematics`]: the checkpointed scenario globals of the cinematic
//!   effects.
//! - [`unit_builtins`]: the retail slots the host answers for converted
//!   campaigns (docs/games/h1-runtime/script-builtins.md).
//! - [`script_fields`]: the Halo 2 scenario fields the script tables go in.
//! - [`shader`]: object function names and the model reflection marker.
//! - [`shaders`]: where Halo 1's nine shader groups lay their fields, blocks
//!   and references (docs/engine/native-render/h1-shaders.md).
//! - [`physics`]: Halo 1's movement data and the `h1mv` store entry that
//!   keeps it (docs/games/h1/physics.md).
//! - [`campaign`]: the campaign's levels in play order.
//! - [`functions`]: Halo 1's object functions carried with a converted
//!   object for the native evaluator (docs/games/h1/objects/objects-build.md).
//!
//! No game data is in this crate.
#![forbid(unsafe_code)]

pub mod campaign;
pub mod cinematics;
pub mod functions;
pub mod hud;
pub mod hud_builtins;
pub mod physics;
pub mod script_fields;
pub mod shader;
pub mod shaders;
pub mod unit_builtins;
