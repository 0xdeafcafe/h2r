//! The live-cube seam: which loaded levels' models read the view's live
//! environment probe where their layer-3 pass fetches a cube
//! (docs/rewrites/native-render/h1-live-reflections.md, "Stems").
//!
//! A game crate implements [`LiveCubeLevel`] and the app registers it at
//! startup ([`register`], docs/dev/multi-game.md, "Seams"). The objects'
//! glue asks [`claimed`] when a level's load begins; a level no one claims
//! draws its cubes as authored. A claim is by content: a marker the
//! level's converter wrote (multi-game.md, rule 5).

use guest_layout::memory::GuestMemory;
use std::sync::RwLock;

/// A kind of level whose models' layer-3 cube fetches read the live probe
/// at Reflections Planar and Full (`EngineStages::live_cubes`).
pub trait LiveCubeLevel: Send + Sync {
    /// Who claims, for the log.
    fn name(&self) -> &'static str;
    /// Whether the loaded level is one of this kind, read from what its
    /// converter wrote into the loaded map.
    fn claims(&self, mem: &dyn GuestMemory) -> bool;
}

/// The registered [`LiveCubeLevel`]s, in the order they were registered.
#[derive(Default)]
pub struct LiveCubeLevels(RwLock<Vec<Box<dyn LiveCubeLevel>>>);

impl LiveCubeLevels {
    pub const fn new() -> Self {
        Self(RwLock::new(Vec::new()))
    }

    pub fn register(&self, level: Box<dyn LiveCubeLevel>) {
        self.0.write().unwrap_or_else(|e| e.into_inner()).push(level);
    }

    /// The name of the first kind that claims the loaded level, `None` when
    /// none does.
    pub fn claimed(&self, mem: &dyn GuestMemory) -> Option<&'static str> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).iter().find(|l| l.claims(mem)).map(|l| l.name())
    }
}

static LEVELS: LiveCubeLevels = LiveCubeLevels::new();

/// Adds `level` to the kinds [`claimed`] asks. The app calls each game's
/// `register()` once at startup, which calls this.
pub fn register(level: Box<dyn LiveCubeLevel>) {
    LEVELS.register(level);
}

/// [`LiveCubeLevels::claimed`] over the registered kinds.
pub fn claimed(mem: &dyn GuestMemory) -> Option<&'static str> {
    LEVELS.claimed(mem)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::memory::FlatMemory;

    /// Claims a level whose word at 0x100 is `word`.
    struct Marked(&'static str, u32);

    impl LiveCubeLevel for Marked {
        fn name(&self) -> &'static str {
            self.0
        }
        fn claims(&self, mem: &dyn GuestMemory) -> bool {
            let mut w = [0u8; 4];
            mem.read(0x100, &mut w).is_ok() && u32::from_le_bytes(w) == self.1
        }
    }

    #[test]
    fn a_level_is_claimed_by_its_marker_and_unclaimed_without_one() {
        let levels = LiveCubeLevels::new();
        let mut mem = FlatMemory::new(0, 0x200);
        assert_eq!(levels.claimed(&mem), None, "no kind registered");
        levels.register(Box::new(Marked("a", 7)));
        levels.register(Box::new(Marked("b", 9)));
        assert_eq!(levels.claimed(&mem), None, "no marker");
        GuestMemory::write(&mut mem, 0x100, &9u32.to_le_bytes()).unwrap();
        assert_eq!(levels.claimed(&mem), Some("b"));
        GuestMemory::write(&mut mem, 0x100, &7u32.to_le_bytes()).unwrap();
        assert_eq!(levels.claimed(&mem), Some("a"));
        assert_eq!(levels.claimed(&FlatMemory::new(0x1000, 4)), None, "the read fails");
    }
}
