//! Typed entries for the pose slots, the scenery after-root and the crate
//! update, filled by its lane:
//!
//! - `VEHICLE_POSE` (`0xf0f50`)
//! - `DEVICE_POSE` (`0x107000`)
//! - `SCENERY_AFTER_ROOT` (`0x10a390`)
//! - `CRATE_UPDATE` (`0x11bce0`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
