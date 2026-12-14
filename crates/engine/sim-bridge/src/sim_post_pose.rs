//! Typed entries for the post-update shell and the node matrices, filled
//! by its lane:
//!
//! - `OBJECT_COMPONENT_TRANSFORM` (`0xbc5e0`)
//! - `OBJECT_NODE_MATRICES` (`0xbd090`)
//! - `OBJECT_NODES_NOTIFY` (`0xbe1d0`)
//! - `OBJECT_ATTACHMENTS` (`0xbef30`)
//!
//! Its row [`TYPED`] is listed in `crate::typed_entries::ALL` and registers
//! nothing until the lane fills it with its entries, call lists and installer.
use crate::typed_entries::TypedEntries;

/// This module's row in the typed entry registry (`crate::typed_entries`).
pub const TYPED: TypedEntries = TypedEntries::EMPTY;
