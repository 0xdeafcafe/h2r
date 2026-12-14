//! Typed entries for the wake leaves and the getters, filled by its lane:
//!
//! - `ANIMATION_VALID` (`0xb6780`)
//! - `OBJECT_WAKE` (`0xb7360`)
//! - `OBJECT_NODE_MATRIX` (`0xb8bd0`)
//! - `OBJECT_GET_TYPED` (`0xbadc0`)
//! - `OBJECT_ROOT` (`0xbaf80`)
//! - `OBJECT_WAKE_FOR_POST` (`0xbba20`)
//! - `OBJECT_WAKE_CHILDREN` (`0xbc7b0`)
//! - `OBJECT_HAS_ANIMATION` (`0xbf5a0`)
//! - `OBJECT_ATTACHED` (`0xbfc90`)
//! - `NODE_MASK_SET` (`0xbfe20`)
//! - `NODE_MASK_INVERT` (`0xbfe80`)
//! - `NODE_MASK_TRIM` (`0xbfed0`)
//! - `NODE_MASK_EMPTY` (`0xbff10`)
//! - `OBJECT_EARLY_MOVER_WAKE` (`0x109580`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
