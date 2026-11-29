//! Path references (lane 3): `210000` to `210db0`.

use crate::entry::{Entry, Port};

/// Guest address to Rust path, one row per ported function of this module.
pub const PORTS: &[Port] = &[];

/// Functions of this module called from outside the AI.
pub const ENTRIES: &[Entry] = &[];
