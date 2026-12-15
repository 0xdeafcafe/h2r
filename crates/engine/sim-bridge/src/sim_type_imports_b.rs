//! Typed entries for the type function imports, part B, filled by its lane:
//!
//! - `PROJECTILE_FUNCTION_IMPORT` (`0xfbe70`)
//! - `WEAPON_FUNCTION_IMPORT` (`0xff5f0`)
//! - `DEVICE_FUNCTION_IMPORT` (`0x106d70`)
//! - `MACHINE_FUNCTION_IMPORT` (`0x11bd60`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
