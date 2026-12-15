//! Typed entries for the function values, filled by its lane:
//!
//! - `OBJECT_FUNCTION_EVALUATE` (`0xba8c0`)
//! - `OBJECT_CHANGE_COLORS` (`0xbe8e0`)
//! - `OBJECT_FUNCTION_IMPORT` (`0x108d90`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
