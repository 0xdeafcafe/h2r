//! Typed entries for object delete, filled by its lane:
//!
//! - `OBJECT_DELETE_TREE` (`0xb83b0`)
//! - `OBJECT_FREE_TREE` (`0xb8460`)
//! - `OBJECT_DELETE` (`0xb8540`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
