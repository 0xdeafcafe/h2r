//! Draw gaps: a UI, HUD or render draw this crate does not port yet.
//! A gap never stops the game. It is logged once a run by its name,
//! counted by the caller's own counter, and the draw is nothing (or the
//! fallback the caller names). Sim and memory-corruption stops stay
//! panics (docs/graphics/native-menus-overlay.md, "Gaps").

use std::fmt::Display;

use timeline::native::Ui;

/// Logs `name` at warn the first time it is seen this run (target `gap`);
/// true then, false after.
pub fn once(name: impl Display) -> bool {
    if !logging::once::first(format_args!("gap\0{name}")) {
        return false;
    }
    logging::warn!(target: "gap", "{name}; it draws as nothing");
    true
}

/// A gap met: [`once`] by name, and `counter` counted every time.
pub fn hit(name: impl Display, counter: Ui) {
    counter.count();
    once(name);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_new_once() {
        assert!(once("gap test: a name"));
        assert!(!once("gap test: a name"));
        assert!(once("gap test: another name"));
    }
}
