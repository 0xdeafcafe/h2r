//! The bitmaps the contrail and effect-quad stage samples
//! (`frame_graph::ribbons`). A scene item names its bitmap by the tag's
//! datum and image ([`frame_scene::effect::EffectMaterial`]); the game
//! decodes the image from the map when it makes the item and registers it
//! here, and the render thread takes it by the same two numbers. The table
//! is cleared when the map changes ([`clear`]).

use std::sync::{Arc, Mutex};

use crate::particle_set::SpriteBitmap;

static BITMAPS: Mutex<Vec<((u32, i16), Arc<SpriteBitmap>)>> = Mutex::new(Vec::new());

/// Registers `bitmap` as `datum`'s `image`, replacing the one held.
pub fn register(datum: u32, image: i16, bitmap: Arc<SpriteBitmap>) {
    let mut all = BITMAPS.lock().unwrap_or_else(|e| e.into_inner());
    match all.iter_mut().find(|(k, _)| *k == (datum, image)) {
        Some((_, held)) => *held = bitmap,
        None => all.push(((datum, image), bitmap)),
    }
}

/// The bitmap registered as `datum`'s `image`.
pub fn get(datum: u32, image: i16) -> Option<Arc<SpriteBitmap>> {
    let all = BITMAPS.lock().unwrap_or_else(|e| e.into_inner());
    all.iter().find(|(k, _)| *k == (datum, image)).map(|(_, b)| Arc::clone(b))
}

/// Forgets every bitmap: the map changed.
pub fn clear() {
    BITMAPS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::Image;

    #[test]
    fn a_bitmap_is_taken_by_its_datum_and_image_until_cleared() {
        clear();
        let a = Arc::new(SpriteBitmap { tag: 0xe000_0002, image: Image::solid([1, 2, 3, 4]) });
        register(0xe000_0002, 0, Arc::clone(&a));
        assert!(Arc::ptr_eq(&get(0xe000_0002, 0).unwrap(), &a));
        assert!(get(0xe000_0002, 1).is_none(), "another image");
        assert!(get(0xe000_0003, 0).is_none(), "another bitmap");
        let b = Arc::new(SpriteBitmap { tag: 0xe000_0002, image: Image::solid([5, 6, 7, 8]) });
        register(0xe000_0002, 0, Arc::clone(&b));
        assert!(Arc::ptr_eq(&get(0xe000_0002, 0).unwrap(), &b), "registering again replaces");
        clear();
        assert!(get(0xe000_0002, 0).is_none());
    }
}
