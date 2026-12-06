//! Whose physics moves the objects of a mixed sandbox: the `game.physics`
//! setting (docs/games/h1/asset-store.md, "Settings").
//!
//! `native` lets each object run its own game's physics, so a Halo 1 object
//! keeps Halo 1's; `halo2` puts everything on Halo 2's update. Nothing
//! reads it yet: [`halo1_allowed`] is the accessor the sim will read.

use std::sync::atomic::{AtomicBool, Ordering};

use settings::{Store, Value};

use crate::setting_defs::{GAME_PHYSICS, PHYSICS_HALO2};

static HALO1_ALLOWED: AtomicBool = AtomicBool::new(true);

/// Whether an object may run Halo 1's physics (`game.physics` is `native`),
/// or all of them run Halo 2's.
pub fn halo1_allowed() -> bool {
    HALO1_ALLOWED.load(Ordering::Relaxed)
}

/// Sets the accessor from `store`'s `game.physics` now, and again each
/// time it changes. Once, at boot.
pub fn install(store: &Store) {
    HALO1_ALLOWED.store(crate::setting_defs::game_physics(store) != "halo2", Ordering::Relaxed);
    store.on_change(GAME_PHYSICS.key, |v| {
        if let Value::Int(v) = v {
            HALO1_ALLOWED.store(*v != PHYSICS_HALO2, Ordering::Relaxed);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halo1_is_allowed_unless_everything_runs_halo2() {
        let _g = crate::sandbox::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let s = Store::defaults(crate::setting_defs::ALL);
        install(&s);
        assert!(halo1_allowed());
        s.set(GAME_PHYSICS.key, Value::Int(PHYSICS_HALO2)).unwrap();
        assert!(!halo1_allowed());
        s.set(GAME_PHYSICS.key, Value::Int(crate::setting_defs::PHYSICS_NATIVE)).unwrap();
        assert!(halo1_allowed());
    }
}
