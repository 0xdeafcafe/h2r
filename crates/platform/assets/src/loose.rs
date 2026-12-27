//! A picture of a loose `bitm` record, as RGBA8, with no map open.

use tags::defs::{Record, Val};
use tags::records::BitmapImage;
use tags::repo::RawRes;
use tags::wire::{BinaryRecord, Flags16};

use crate::bitmap::decode_bytes;

fn int(rec: &Record, field: &str) -> Option<i64> {
    match rec.get(field) {
        Some(Val::Int(n)) => Some(*n),
        Some(Val::Enum(n) | Val::Flags(n)) => Some(i64::from(*n)),
        _ => None,
    }
}

/// The width, height and RGBA of image `index` of a `bitm` record, `fetch`
/// giving the bytes of a resource.
pub fn image_rgba(
    bitm: &Record,
    index: usize,
    fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
) -> Result<(usize, usize, Vec<u8>), String> {
    let Some(Val::Block(images)) = bitm.get("images") else {
        return Err("the bitmap has no images".into());
    };
    let img = images.get(index).ok_or_else(|| format!("the bitmap has {} images, not {}", images.len(), index + 1))?;
    let n = |f: &str| int(img, f).ok_or_else(|| format!("image {index}: no {f}"));
    let Some(Val::Raw(tags::defs::RawVal::Res(res))) = img.get("lod_0") else {
        return Err(format!("image {index} has no pixels of its own"));
    };
    let mut wire = BitmapImage::decode(&[0u8; BitmapImage::SIZE]).map_err(|e| e.to_string())?;
    wire.flags = Flags16(n("flags")? as u16);
    let (w, h) = (n("width")? as u16, n("height")? as u16);
    let image = tags::Image {
        format: tags::PixelFormat::from(n("format")? as u16),
        kind: match n("kind")? {
            0 => tags::TextureKind::D2,
            k => return Err(format!("image {index} is of type {k}, not a 2D picture")),
        },
        dimensions: [w, h, 1],
        mip_count: n("mip_count")? as _,
        lods: [None; 3],
        low_detail: None,
        wire,
    };
    let desc = crate::texture_desc(&image, 0).map_err(|e| format!("image {index}: {e}"))?;
    let bytes = fetch(res)?;
    let levels = decode_bytes(&desc, &bytes).map_err(|e| format!("image {index}: {e}"))?;
    let top = levels.first().ok_or_else(|| format!("image {index} decodes to nothing"))?;
    Ok((top.width as usize, top.height as usize, top.rgba.clone()))
}
