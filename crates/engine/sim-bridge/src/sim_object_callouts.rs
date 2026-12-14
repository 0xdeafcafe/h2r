//! Typed entries for the walks' callouts, filled by its lane:
//!
//! - `OBJECT_REPLICATED_TRANSFORM` (`0xa9570`)
//! - `OBJECT_SPATIAL_VISIT` (`0xbb050`)
//! - `OBJECTS_COLLECT` (`0xbf380`)
//! - `WEAPONS_DEFERRED_FIRE` (`0xfd910`)
//! - `OBJECT_TYPE_NEW` (`0x108a90`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
