//! Targeting (lane 2): `25e000` to `268000`.

use crate::entry::{Entry, Port};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];
