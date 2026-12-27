//! The stage's pictures as bitmaps, and those made last kept.
//!
//! Packing a picture is the longest step of a build, and most of a map's
//! pictures are the ones it had before: a build after its ground changed
//! packs the few that say where each material shows, and takes the rest
//! from here.

use std::sync::{Arc, Mutex, PoisonError};

use h1_assets::bitmaps::picture;
use h1_assets::models::Converted;

use crate::stage::texture::Image;
use crate::stage::{Error, Result};

/// How many bitmaps are kept, 6 megabytes each at the most: two maps' worth.
const KEPT: usize = 24;

/// What a picture is for, which says how it is packed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Use {
    /// Colour, drawn whole whatever alpha it has.
    Colour,
    /// Colour, with an alpha the shader reads.
    Alpha,
    /// Directions: a bump map.
    Bump,
}

/// A picture by what it is for, its size and its pixels' hash.
type Key = (Use, [u32; 2], [u8; 32]);

/// The one used longest ago first.
static MADE: Mutex<Vec<(Key, Arc<Converted>)>> = Mutex::new(Vec::new());

/// `img` as a bitmap, packed or as it was packed before.
pub(crate) fn bitmap(img: &Image, what: Use) -> Result<Converted> {
    let key = (what, [img.width, img.height], tags::repo::sha256(&img.pixels));
    if let Some(made) = known(&key) {
        return Ok(Converted::clone(&made));
    }
    let made = match what {
        Use::Colour => picture::dxt5(img.width, img.height, &img.pixels, false),
        Use::Alpha => picture::dxt5(img.width, img.height, &img.pixels, true),
        Use::Bump => picture::bump(img.width, img.height, &img.pixels),
    };
    let made = made.map_err(|e| Error::Build(format!("a stage texture of {}x{}: {e}", img.width, img.height)))?;
    let mut all = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    all.push((key, Arc::new(made.clone())));
    if all.len() > KEPT {
        all.remove(0);
    }
    Ok(made)
}

fn known(key: &Key) -> Option<Arc<Converted>> {
    let mut all = MADE.lock().unwrap_or_else(PoisonError::into_inner);
    let at = all.iter().position(|(k, _)| k == key)?;
    let entry = all.remove(at);
    let made = entry.1.clone();
    all.push(entry);
    Some(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(pixel: [u8; 4]) -> Image {
        Image { width: 8, height: 8, pixels: pixel.repeat(64) }
    }

    /// The alpha that says which of two pictures shows must be in the map.
    #[test]
    fn a_picture_s_alpha_is_kept_when_the_shader_reads_it() {
        let img = image([90, 90, 90, 40]);
        let first_block = |what| bitmap(&img, what).expect("a bitmap").raw[0].0[0];
        assert_eq!(first_block(Use::Alpha), 40);
        assert_eq!(first_block(Use::Colour), 255);
        // Blue, green, red, alpha, as they lie in the texture.
        let bump = bitmap(&image([128, 128, 255, 255]), Use::Bump).expect("a bitmap");
        assert_eq!(bump.raw[0].0[..4], [255, 128, 128, 255]);
    }

    #[test]
    fn a_picture_made_before_is_not_made_again() {
        let img = image([1, 2, 3, 77]);
        let key = (Use::Alpha, [8, 8], tags::repo::sha256(&img.pixels));
        let made = bitmap(&img, Use::Alpha).expect("a bitmap");
        let kept = known(&key).expect("it is kept");
        assert_eq!(kept.raw, made.raw);
        assert!(known(&(Use::Colour, key.1, key.2)).is_none(), "what it is for tells it apart");
    }
}
