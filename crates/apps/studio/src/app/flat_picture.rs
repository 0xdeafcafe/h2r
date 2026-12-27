//! Flat pictures: one of RGBA rows, and a bitmap of the map as a thumbnail,
//! a preview and a hover card show it.

use std::io::{Read, Seek};
use std::sync::Arc;

use map::{Map, TagId};

use super::map_pack::Picture;

/// A picture from RGBA rows, `None` when empty or not `width` x `height`.
pub fn picture(width: u32, height: u32, rgba: Vec<u8>) -> Option<Arc<Picture>> {
    let ok = width > 0 && height > 0 && rgba.len() == (width * height * 4) as usize;
    ok.then(|| {
        Arc::new(Picture {
            width,
            height,
            rgba,
        })
    })
}

/// Bitmap tag `id`'s image `image` at its base level, as RGBA.
pub(crate) fn bitmap_picture<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    image: usize,
) -> Result<Picture, String> {
    bitmap_picture_in(map, files, id, image).map(|(picture, _)| picture)
}

impl super::App {
    /// Bitmap tag `id`'s image `image` at its base level, as RGBA.
    pub fn bitmap_picture(&self, id: TagId, image: usize) -> Result<Picture, String> {
        let mut map = self.open_shown_map()?;
        let mut files = self.shown_raw_files()?;
        bitmap_picture(&mut map, &mut files, id, image)
    }

    /// The sequence of the shown map's bitmap `id` that is its image `image`
    /// whole: what a HUD names in place of it.
    pub(crate) fn bitmap_sequence(&self, id: TagId, image: usize) -> Result<i8, String> {
        let mut map = self.open_shown_map()?;
        let decoded = tags::DecodedTag::read(&mut map, id).map_err(|e| e.to_string())?;
        let tags::TagData::Bitmap(b) = decoded.data else {
            return Err("not a bitmap".into());
        };
        sequence_of(&b, image).ok_or_else(|| "A HUD draws a picture by its bitmap's sequences, and this one is in none of them".to_owned())
    }

    /// How large the first image of the shown map's bitmap `id` is.
    pub(crate) fn bitmap_size(&self, id: TagId) -> Result<[u32; 2], String> {
        let mut map = self.open_shown_map()?;
        let decoded = tags::DecodedTag::read(&mut map, id).map_err(|e| e.to_string())?;
        let tags::TagData::Bitmap(b) = decoded.data else {
            return Err("not a bitmap".into());
        };
        let image = b.images.first().ok_or("the bitmap has no images")?;
        Ok([image.dimensions[0], image.dimensions[1]].map(u32::from))
    }
}

/// The first sequence of `b` a HUD draws as all of image `image`.
fn sequence_of(b: &tags::Bitmap, image: usize) -> Option<i8> {
    let last = i8::try_from(b.sequences.len().max(1) - 1).unwrap_or(i8::MAX);
    (0..=last).find(|n| hud_edit::render::sprite_at(b, *n).is_ok_and(|at| {
        let [left, right, top, bottom] = at.bounds;
        at.image == image && [left, right] == [0.0, 1.0] && [top, bottom] == [0.0, 1.0]
    }))
}

/// [`bitmap_picture`], and what it is kept as.
pub(crate) fn bitmap_picture_in<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    image: usize,
) -> Result<(Picture, tags::PixelFormat), String> {
    let decoded = tags::DecodedTag::read(map, id).map_err(|e| e.to_string())?;
    let tags::TagData::Bitmap(b) = decoded.data else {
        return Err("not a bitmap".into());
    };
    let img = b
        .images
        .get(image)
        .ok_or_else(|| format!("the bitmap has {} images", b.images.len()))?;
    let d = assets::decode_image(img, files).map_err(|e| e.to_string())?;
    let l = d
        .levels
        .into_iter()
        .find(|l| l.level == 0 && l.face == 0)
        .ok_or("the image has no base level")?;
    let n = (l.width * l.height * 4) as usize;
    let rgba = l.rgba.get(..n).ok_or("the base level is short")?.to_vec();
    let picture = Picture {
        width: l.width,
        height: l.height,
        rgba,
    };
    Ok((picture, img.format))
}

/// `pic` at most `edge` pixels on its longer side, by the nearest texel.
/// A picture that fits is returned as it is.
pub fn shrink(pic: &Picture, edge: u32) -> Picture {
    let (w, h) = (pic.width, pic.height);
    let long = w.max(h);
    if long <= edge || w == 0 || h == 0 || pic.rgba.len() != (w * h * 4) as usize {
        return pic.clone();
    }
    let (nw, nh) = ((w * edge / long).max(1), (h * edge / long).max(1));
    let mut rgba = Vec::with_capacity((nw * nh * 4) as usize);
    for y in 0..nh {
        let sy = (y * h / nh).min(h - 1);
        for x in 0..nw {
            let sx = (x * w / nw).min(w - 1);
            let at = ((sy * w + sx) * 4) as usize;
            rgba.extend_from_slice(&pic.rgba[at..at + 4]);
        }
    }
    Picture {
        width: nw,
        height: nh,
        rgba,
    }
}
