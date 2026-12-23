//! The sun of the world being drawn, as the frame noted it: the direction
//! the flares, the Sun Glare, the clouds, the shafts and `render.sun` read
//! ([`sun`], [`sky_sun`]). The world's sun frame (`gpu::GpuWorld::note_sun`)
//! notes it in a GPU build; the frame step notes it from the sky tag when
//! no world stage has ([`note_from_tag`]). `glamour` re-exports the notes
//! for its GPU readers.

use std::sync::Mutex;

/// The unit vector towards the sun of the world being drawn, noted by the
/// sun's frame (`gpu::sun_frame`) and `None` for a world with no sun. The
/// direction is the world's, not the eye's: each eye projects it.
/// With it, whether the sun is one the level's sky names (a Halo 3
/// level's, [`sky_sun`]).
static SUN: Mutex<Option<([f32; 3], bool)>> = Mutex::new(None);

/// Records the sun the frame drawing now has, not a sky's.
pub fn note_sun(to_sun: Option<[f32; 3]>) {
    *SUN.lock().unwrap_or_else(|e| e.into_inner()) = to_sun.map(|d| (d, false));
}

/// Notes the sun of the world being drawn, whatever the Lighting row
/// holds: the sky tag's direction `tag_to_sun` (`None` for a world with no
/// sun bake) through the live override `live` (`sun_live::direction`);
/// `sky` when it is the sun the level's sky names (Halo 3's). Returns what
/// it noted.
pub fn note_world_sun(tag_to_sun: Option<[f32; 3]>, sky: bool, live: impl FnOnce([f32; 3]) -> [f32; 3]) -> Option<[f32; 3]> {
    let to_sun = tag_to_sun.map(live);
    *SUN.lock().unwrap_or_else(|e| e.into_inner()) = to_sun.map(|d| (d, sky));
    to_sun
}

/// The sun noted for the frame drawing now.
pub fn sun() -> Option<[f32; 3]> {
    SUN.lock().unwrap_or_else(|e| e.into_inner()).map(|(d, _)| d)
}

/// The sun noted for the frame drawing now when it is the one the level's
/// sky names (a Halo 3 level's, docs/games/h3/dynamic-lighting.md, "The
/// sun"), which the clouds take under every Lighting value.
pub fn sky_sun() -> Option<[f32; 3]> {
    SUN.lock().unwrap_or_else(|e| e.into_inner()).and_then(|(d, sky)| sky.then_some(d))
}

/// Notes the sun of a world whose stage noted none (the editor's held game,
/// `render_bridge::one_frame::lights`) from its sky tag's `tag_to_sun`: the
/// tag's sun and the live light it gives (`sun_live`), the world's sun
/// through that light, and, in a GPU build, the painted sky's, the fog's
/// and the clouds' tint for it (`atmosphere::note_live_tint`). A build
/// without the GPU draws no sky, so it has no tint to note.
pub fn note_from_tag(tag_to_sun: [f32; 3]) {
    crate::sun_live::note_tag(tag_to_sun);
    let light = crate::sun_live::light(tag_to_sun);
    crate::sun_live::note_light(Some(light));
    note_world_sun(Some(tag_to_sun), false, |_| light.to_light);
    #[cfg(feature = "gpu")]
    crate::atmosphere::note_live_tint();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A world's sun is its sky tag's through the live override; a world
    /// with none notes none (it is not the clouds' fallback).
    #[test]
    fn a_worlds_sun_is_the_tags_through_the_live_override() {
        let tag = [1.0, 0.0, 0.0];
        assert_eq!(note_world_sun(Some(tag), false, |t| t), Some(tag));
        assert_eq!(note_world_sun(Some(tag), false, |_| [0.0, 0.0, 1.0]), Some([0.0, 0.0, 1.0]));
        assert_eq!(note_world_sun(None, true, |_| unreachable!("no tag, no override")), None);
    }

    /// One test, as the noted sun is the process's: the last noted wins, a
    /// sky's sun reads as the sky's until a sun that is not one is noted.
    #[test]
    fn the_noted_sun_is_the_last_one_and_can_be_cleared() {
        note_sun(Some([0.0, 0.0, 1.0]));
        assert_eq!(sun(), Some([0.0, 0.0, 1.0]));
        assert_eq!(sky_sun(), None, "a bake's sun is not the sky's");
        let sky = [0.641, 0.299, 0.707];
        note_world_sun(Some(sky), true, |t| t);
        assert_eq!((sun(), sky_sun()), (Some(sky), Some(sky)));
        note_sun(None);
        assert_eq!((sun(), sky_sun()), (None, None));
    }
}
