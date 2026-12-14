//! Typed entries for the transform setters and getters and the bounds,
//! filled by its lane:
//!
//! - `OBJECT_SET_TRANSFORM` (`0xb7430`)
//! - `OBJECT_SET_VELOCITY` (`0xb7740`)
//! - `OBJECT_WORLD_POSITION` (`0xb9dd0`)
//! - `OBJECT_WORLD_BASIS` (`0xb9fc0`)
//! - `OBJECT_ROOT_VELOCITY` (`0xba1d0`)
//! - `OBJECT_BOUNDS` (`0xbdef0`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
