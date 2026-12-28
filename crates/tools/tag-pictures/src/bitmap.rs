//! A bitmap's image as a picture.

use std::io::{Read, Seek};

use map::{Map, TagId};

use crate::Picture;

/// Bitmap tag `id`'s image `image` at its base level, as RGBA.
pub fn bitmap_picture<R: Read + Seek>(
    map: &mut Map<R>,
    files: &mut assets::ResourceFiles,
    id: TagId,
    image: usize,
) -> Result<Picture, String> {
    bitmap_picture_in(map, files, id, image).map(|(picture, _)| picture)
}

/// [`bitmap_picture`], and what it is kept as.
pub fn bitmap_picture_in<R: Read + Seek>(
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
