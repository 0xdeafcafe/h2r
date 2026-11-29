//! The process's shadow registry (docs/engine/shadow-exec.md), for the
//! agent API's `shadow.*` methods and boot's lifted-original source.
//!
//! No sim port registers with it: the native ports answer every call and
//! are checked by their differential tests (`engine/tests/*_differential.rs`),
//! not while the game runs. The registry stays for a port that opts in
//! with [`lifted::shadow`] directly.

pub use lifted::shadow::{Enabled, Error, Mismatch, Port, PortFn, SHADOW, Shadow, Status};

use guest_layout::points;
use runtime::Guest;

/// The game's tick: `[GAME_TIME] + 8`, when that reads.
pub fn game_tick(g: &Guest) -> Option<u64> {
    let read = |a: u32| {
        let mut b = [0; 4];
        g.read_bytes(a, &mut b, 1)
            .ok()
            .map(|()| u32::from_le_bytes(b))
    };
    let time = read(points::GAME_TIME.base).filter(|&p| p != 0)?;
    read(time.wrapping_add(8)).map(u64::from)
}
