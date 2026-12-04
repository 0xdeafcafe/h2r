//! How far the native renderer reaches before it stops drawing something:
//! the distance limits LOD Distance (`graphics.lod_distance`) widens
//! (docs/rewrites/engine/occlusion-culling.md, "Reach").
//!
//! The setting's level is a number of half units, 0 for Retail up to
//! [`HIGHEST_LEVEL`]. [`Reach::for_level`] turns it into one factor per
//! limit; Retail is exactly 1 for every limit, so a call site that
//! multiplies a retail distance by its factor draws the original game.
//! `game-core`'s `LodDistance` publishes the level it samples
//! ([`set_level`]); the walks that own a limit read it ([`objects`],
//! [`decorators`]). Plain data and two process-wide words: no guest
//! addresses.

use std::sync::atomic::{AtomicU32, Ordering};

/// The Highest choice (`setting_defs::LOD_HIGHEST`).
pub const HIGHEST_LEVEL: u32 = 9;

/// The reach every limit takes at Highest, before its own cap.
pub const HIGHEST_REACH: f32 = 4.0;

/// The most the object disappear and fade distances reach: objects are
/// few and their records are what the game already builds.
pub const OBJECTS_CAP: f32 = 4.0;

/// The most the decorator draw distances reach. A decorator group costs in
/// proportion to the area it covers (the square of the factor), and the
/// grid walk keeps at most 256 cells, so a wider reach would drop cells
/// near the player in place of the far ones it adds.
pub const DECORATORS_CAP: f32 = 2.0;

/// One factor per limit, each at least 1 (a level never draws less than
/// retail).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    /// The model's disappear and begin-fade distances and the range its
    /// level of detail fades over (`hlmt +0x28`), for the objects the
    /// display passes draw.
    pub objects: f32,
    /// The decorator grid's draw distance box, each detail level's
    /// distance, and the projected size its shader level is chosen by.
    pub decorators: f32,
}

impl Reach {
    /// Retail: every limit as the game has it.
    pub const RETAIL: Reach = Reach { objects: 1.0, decorators: 1.0 };

    /// The factors of a LOD Distance level (half units; Highest is
    /// [`HIGHEST_LEVEL`]). A level below 1.5x reaches retail's distances,
    /// never fewer.
    pub fn for_level(level: u32) -> Reach {
        if level == 0 {
            return Self::RETAIL;
        }
        let reach = if level >= HIGHEST_LEVEL { HIGHEST_REACH } else { (level as f32 * 0.5).max(1.0) };
        Reach { objects: reach.min(OBJECTS_CAP), decorators: reach.min(DECORATORS_CAP) }
    }
}

static OBJECTS: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0f32
static DECORATORS: AtomicU32 = AtomicU32::new(0x3f80_0000);

/// Tests that set the level hold this, in every crate that links it; each
/// restores Retail before it lets go.
#[doc(hidden)]
pub static TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Publishes a LOD Distance level's factors.
pub fn set_level(level: u32) -> Reach {
    let reach = Reach::for_level(level);
    OBJECTS.store(reach.objects.to_bits(), Ordering::Relaxed);
    DECORATORS.store(reach.decorators.to_bits(), Ordering::Relaxed);
    reach
}

/// The object factor now; 1 until [`set_level`].
pub fn objects() -> f32 {
    f32::from_bits(OBJECTS.load(Ordering::Relaxed))
}

/// The decorator factor now; 1 until [`set_level`].
pub fn decorators() -> f32 {
    f32::from_bits(DECORATORS.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retail_is_one_for_every_limit_and_no_level_reaches_less() {
        assert_eq!(Reach::for_level(0), Reach::RETAIL);
        for level in 0..=HIGHEST_LEVEL {
            let r = Reach::for_level(level);
            assert!(r.objects >= 1.0 && r.decorators >= 1.0, "level {level}");
        }
    }

    #[test]
    fn each_level_scales_each_limit_up_to_its_cap() {
        // (level, objects, decorators): 0.5x and 1x keep retail's distances.
        for (level, objects, decorators) in [
            (1, 1.0, 1.0),
            (2, 1.0, 1.0),
            (3, 1.5, 1.5),
            (4, 2.0, 2.0),
            (6, 3.0, 2.0),
            (8, 4.0, 2.0),
            (HIGHEST_LEVEL, 4.0, 2.0),
        ] {
            let r = Reach::for_level(level);
            assert_eq!((r.objects, r.decorators), (objects, decorators), "level {level}");
        }
    }

    #[test]
    fn the_published_level_is_what_the_walks_read() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_level(HIGHEST_LEVEL);
        assert_eq!((objects(), decorators()), (4.0, 2.0));
        set_level(0);
        assert_eq!((objects(), decorators()), (1.0, 1.0));
    }
}
