//! The data points a feature registers by name for UI data to read
//! (docs/rewrites/ui-prim/ui-primitives.md, "Data points"; slice B2).
//!
//! The registry is `ui_prim::points`: value, list, point, setter and
//! action points, read by name, a name no feature registered a named error.
//! The game's features share [`global`].

pub use ui_prim::points::*;
