//! What the rules and the Forge read of each other without naming each
//! other (docs/dev/crate-structure.md, "The game crate split"): whether the
//! local player flies a Forge monitor, which local user the monitor's HUD
//! is for, and the bodies a film's monitor records give. The Forge and
//! Theater put their answers in at registration
//! (`crate::registration::register_mode_hooks`); core and the Firefight
//! runtime read them here.
//!
//! No answer put in is the true answer where there is no Forge or no
//! Theater film: no monitor, no film, no bodies. It is not a gap.

use std::sync::OnceLock;

use forge::look::body::{Bodies, Draw};

/// The local user the monitor's HUD and notices are for.
pub const USER: u32 = 0;

/// The bodies a film's monitor records give at the film tick Theater plays,
/// with `rgb` reading a palette index from the loaded map.
pub type FilmDraws = fn(&Bodies, &dyn Fn(u8) -> [u8; 3]) -> Vec<Draw>;

/// What Theater gives the Forge of the film it plays
/// (`crate::theater::forge_film`).
#[derive(Clone, Copy)]
pub struct Film {
    /// Whether the film has named any monitor seat's look yet: whether
    /// there are bodies to draw.
    pub active: fn() -> bool,
    pub draws: FilmDraws,
}

static MONITOR: OnceLock<fn() -> bool> = OnceLock::new();
static FILM: OnceLock<Film> = OnceLock::new();

/// Puts in whether the local player flies their Forge body
/// (`crate::forge_controls::monitor`).
pub fn set_monitor(f: fn() -> bool) {
    let _ = MONITOR.set(f);
}

/// Puts in what Theater gives of its film.
pub fn set_film(f: Film) {
    let _ = FILM.set(f);
}

/// A unit test has no install: it puts the answers in as boot does.
#[cfg(test)]
fn installed() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(crate::register_leaf_screens);
}

/// Whether the local player flies their Forge body: false with no Forge.
pub fn monitor() -> bool {
    #[cfg(test)]
    installed();
    MONITOR.get().is_some_and(|f| f())
}

/// Whether a film's monitor records give bodies to draw: false with no
/// film.
pub fn film_active() -> bool {
    #[cfg(test)]
    installed();
    FILM.get().is_some_and(|f| (f.active)())
}

/// The bodies a film's monitor records give now; none with no film.
pub fn film_draws(bodies: &Bodies, rgb: &dyn Fn(u8) -> [u8; 3]) -> Vec<Draw> {
    #[cfg(test)]
    installed();
    FILM.get().map_or_else(Vec::new, |f| (f.draws)(bodies, rgb))
}
