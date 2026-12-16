//! The level-light seam: a loaded level that lights its objects itself,
//! in place of Halo 2's lightmap sample under the object
//! (docs/engine/native-render/objects/native-objects.md, "Object
//! lighting"; docs/dev/multi-game.md, "Seams").
//!
//! A game crate implements [`LevelObjectLight`] and the app registers it
//! at startup ([`register`]). The frame's record refresh
//! (`object_lighting::refresh`, `0x0003dfe0`) asks [`answer`] with the
//! root object's bounding sphere; where a source answers, the record's
//! light (`+0x54`) is that source's [`ObjectLight`], written over what the
//! light build left (`object_lighting::light::write_level`). Every object
//! the translated Halo 2 passes draw on that level, a converted Halo 1
//! weapon included, then takes the light the level's own objects take.
//! Where no source answers, the record is retail's.

use guest_layout::memory::GuestMemory;
use std::sync::RwLock;

/// Extra points around a stationary object's centre in units of its
/// bounding radius. An empty slice leaves the single sample unchanged.
pub type Footprint = fn(&dyn GuestMemory, u16) -> &'static [[f32; 3]];

static FOOTPRINTS: RwLock<Vec<Footprint>> = RwLock::new(Vec::new());

/// Registers a level's lightmap sampling pattern at app startup.
pub fn register_footprint(pattern: Footprint) {
    FOOTPRINTS
        .write()
        .unwrap_or_else(|e| e.into_inner())
        .push(pattern);
}

#[cfg(feature = "runtime-glue")]
pub(crate) fn footprint(mem: &dyn GuestMemory, kind: u16) -> &'static [[f32; 3]] {
    FOOTPRINTS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .map(|pattern| pattern(mem, kind))
        .find(|points| !points.is_empty())
        .unwrap_or_default()
}

/// The light a record draws with, in the light build's terms
/// (`0x000d4080`'s fields): colours at half range for Halo 2's `x2`
/// object pass, so a colour of 0.5 draws the base map whole. Each
/// direction is the way the light travels (from the light to the
/// object), as the build stores its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ObjectLight {
    /// Light `+0x00`, the ambient (lighting `+0x10`, vector input 24).
    pub ambient: [f32; 3],
    /// Light `+0x20`, the primary colour (lighting `+0x30`, input 15).
    pub primary: [f32; 3],
    /// Light `+0x2c`, the primary's direction (lighting `+0x3c`, input
    /// 14); unit length.
    pub primary_direction: [f32; 3],
    /// Light `+0x38`, the secondary colour (lighting `+0x48`, input 17).
    pub secondary: [f32; 3],
    /// Light `+0x44`, the secondary's direction (lighting `+0x54`, input
    /// 16); unit length.
    pub secondary_direction: [f32; 3],
}

/// Sphere sampler for one view. Its primary already includes the live
/// direction, colour and strength. The receiver applies visibility only.
pub type LiveObjects = Box<dyn Fn([f32; 3], f32) -> ObjectLight>;

/// A kind of level that lights its objects itself.
pub trait LevelObjectLight: Send + Sync {
    /// Who answers, for the log and `render.object`.
    fn name(&self) -> &'static str;
    /// Whether the loaded level is one this source lights.
    fn claims(&self) -> bool;
    /// The light of an object whose bounding sphere is `centre`,
    /// `radius`; `None` when the loaded level is not one this source
    /// lights.
    fn light(&self, centre: [f32; 3], radius: f32) -> Option<ObjectLight>;

    /// Called at opaque issue after this view published its sun. By
    /// default the receiver keeps the record and scales its direct part.
    fn live_objects(&self) -> Option<LiveObjects> {
        None
    }
}

/// The registered [`LevelObjectLight`]s, in the order they were
/// registered.
#[derive(Default)]
pub struct LevelLights(RwLock<Vec<Box<dyn LevelObjectLight>>>);

impl LevelLights {
    pub const fn new() -> Self {
        Self(RwLock::new(Vec::new()))
    }

    pub fn register(&self, source: Box<dyn LevelObjectLight>) {
        self.0.write().unwrap_or_else(|e| e.into_inner()).push(source);
    }

    /// The first registered source's light for the sphere, `None` when
    /// none answers.
    pub fn answer(&self, centre: [f32; 3], radius: f32) -> Option<ObjectLight> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).iter().find_map(|s| s.light(centre, radius))
    }

    /// The name of the first source that claims the loaded level.
    pub fn claimed(&self) -> Option<&'static str> {
        self.0.read().unwrap_or_else(|e| e.into_inner()).iter().find(|s| s.claims()).map(|s| s.name())
    }
}

static SOURCES: LevelLights = LevelLights::new();

/// Adds `source` to the ones [`answer`] asks. The app calls each game's
/// `register()` once at startup, which calls this.
pub fn register(source: Box<dyn LevelObjectLight>) {
    SOURCES.register(source);
}

/// [`LevelLights::answer`] over the registered sources.
pub fn answer(centre: [f32; 3], radius: f32) -> Option<ObjectLight> {
    SOURCES.answer(centre, radius)
}

/// The level's sampler, if the source provides a live fit for this view.
/// Release the registry before sampling any objects.
pub fn live_objects() -> Option<LiveObjects> {
    SOURCES.0.read().unwrap_or_else(|e| e.into_inner()).iter().find_map(|s| s.live_objects())
}

/// [`LevelLights::claimed`] over the registered sources.
pub fn claimed() -> Option<&'static str> {
    SOURCES.claimed()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Answers for spheres of radius `radius` alone.
    struct BySize(&'static str, f32, f32);

    impl LevelObjectLight for BySize {
        fn name(&self) -> &'static str {
            self.0
        }
        fn claims(&self) -> bool {
            true
        }
        fn light(&self, _: [f32; 3], radius: f32) -> Option<ObjectLight> {
            (radius == self.1).then_some(ObjectLight {
                ambient: [self.2; 3],
                primary: [0.0; 3],
                primary_direction: [0.0, 0.0, -1.0],
                secondary: [0.0; 3],
                secondary_direction: [0.0, 0.0, 1.0],
            })
        }
    }

    #[test]
    fn the_first_source_that_answers_lights_the_object_and_none_leaves_it_retails() {
        let lights = LevelLights::new();
        assert_eq!(lights.answer([0.0; 3], 1.0), None, "nothing registered");
        assert_eq!(lights.claimed(), None);
        lights.register(Box::new(BySize("a", 1.0, 0.25)));
        lights.register(Box::new(BySize("b", 2.0, 0.5)));
        assert_eq!(lights.answer([0.0; 3], 2.0).map(|l| l.ambient), Some([0.5; 3]));
        assert_eq!(lights.answer([0.0; 3], 1.0).map(|l| l.ambient), Some([0.25; 3]));
        assert_eq!(lights.answer([0.0; 3], 3.0), None, "no source answers");
        assert_eq!(lights.claimed(), Some("a"));
    }
}
