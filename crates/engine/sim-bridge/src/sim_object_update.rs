//! Typed entries for the per-object updates and the type dispatchers,
//! filled by its lane:
//!
//! - `OBJECT_PRE_UPDATE` (`0xbc470`)
//! - `OBJECT_POST_UPDATE` (`0xbc820`)
//! - `OBJECT_TYPE_POST_UPDATE` (`0x108cd0`)
//! - `OBJECT_TYPE_POSE` (`0x109050`)
//! - `OBJECT_TYPE_AFTER_ROOT` (`0x1090d0`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
