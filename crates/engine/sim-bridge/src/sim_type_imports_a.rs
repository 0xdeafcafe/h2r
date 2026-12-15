//! Typed entries for the type function imports, part A, filled by its lane:
//!
//! - `BASE_OBJECT_IMPORT` (`0xbcc20`)
//! - `UNIT_FUNCTION_IMPORT` (`0xc6b90`)
//! - `UNIT_IMPORT_ANIMATION` (`0xd1410`)
//! - `BIPED_FUNCTION_IMPORT` (`0xde3b0`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
