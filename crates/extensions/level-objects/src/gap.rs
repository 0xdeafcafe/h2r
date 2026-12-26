//! What does not draw, said once.

use std::fmt::Display;

/// Logs `name` at error the first time it is seen this run (target `gap`,
/// under the same key as `render_bridge::gap::once`); true then, false
/// after.
pub fn once(name: impl Display) -> bool {
    if !logging::once::first(format_args!("gap\0{name}")) {
        return false;
    }
    logging::error!(target: "gap", "{name}; it draws as nothing");
    true
}
