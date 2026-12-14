//! The health meter's bitmaps, written from the shield meter's own image
//! (docs/games/h1-runtime/health.md, "The health meter in the HUD").
//!
//! For each screen mode's shield sequence the build reads the shield
//! meter's image, takes the visible band (the box of its texels whose alpha
//! is at least [`BAND_ALPHA`]), squashes the band's alpha to
//! [`METER_HEIGHT`] rows, and writes two new `bitm` tags with one sequence
//! per distinct shield sequence:
//!
//! - the fill bitmap: alpha is the silhouette, blue the left-to-right ramp
//!   `ammo_meter` (`widget_legacy_meter`) fills by, red and green 0 (the
//!   shader adds a texel's green to its alpha on the filled side);
//! - the backing bitmap: the same silhouette at [`BACKING_ALPHA`] / 255 of
//!   its alpha, drawn under the fill through a plain HUD shader, so the
//!   empty part of the strip shows as the retail shield meter's empty band
//!   does.
//!
//! The pixels are linear `ARGB8888` through `tags::rgba_bitmap`'s encoder,
//! the writer of the `bitmap` builder.

use h1_convert::health_hud::{BACKING_ALPHA, BAND_ALPHA, GAP, METER_HEIGHT, RAMP_MAX};
use map::FourCC;
use tags::defs::{Record, Target, Val, decode, default_record, encode};
use tags::records::BitmapImage;
use tags::repo::{LooseTag, Origin, RawRes, Region, TagKey, sha256};
use tags::rgba_bitmap::{FORMAT_ARGB8888, argb8888_linear};
use tags::wire::{BinaryRecord, Flags16};

use crate::edit::def_of;

const BITM: FourCC = FourCC(*b"bitm");
/// The image flags of a linear picture (the `bitmap` builder's).
const LINEAR: i64 = 0x290;
/// `texture_layout` of an interface bitmap, `import_format` 32-bit colour.
const INTERFACE: i64 = 4;
const COLOUR_32: i64 = 4;

/// The visible band of a shield meter's image, in its texels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Band {
    pub x0: usize,
    pub y0: usize,
    pub width: usize,
    pub height: usize,
}

/// The box of the texels of `rgba` (`width` x `height`, R, G, B, A) whose
/// alpha is at least [`BAND_ALPHA`]; `None` when there is none.
pub fn band(rgba: &[u8], width: usize, height: usize) -> Option<Band> {
    if rgba.len() != width * height * 4 {
        return None;
    }
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for y in 0..height {
        for x in 0..width {
            if rgba[(y * width + x) * 4 + 3] >= BAND_ALPHA {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x + 1);
                y1 = y1.max(y + 1);
            }
        }
    }
    (x1 > 0).then_some(Band { x0, y0, width: x1 - x0, height: y1 - y0 })
}

/// The alpha of the band squashed to [`METER_HEIGHT`] rows, row by row:
/// each output row is the mean of the source rows it covers (fractional
/// rows by their overlap). `band.width * METER_HEIGHT` bytes.
pub fn silhouette(rgba: &[u8], width: usize, band: &Band) -> Vec<u8> {
    let rows = METER_HEIGHT as usize;
    let step = band.height as f64 / rows as f64;
    let mut out = Vec::with_capacity(band.width * rows);
    for r in 0..rows {
        let (lo, hi) = (r as f64 * step, (r + 1) as f64 * step);
        for x in 0..band.width {
            let mut sum = 0.0;
            for i in lo.floor() as usize..(hi.ceil() as usize).min(band.height) {
                let overlap = hi.min((i + 1) as f64) - lo.max(i as f64);
                let a = rgba[((band.y0 + i) * width + band.x0 + x) * 4 + 3];
                sum += f64::from(a) * overlap;
            }
            out.push((sum / step).round().clamp(0.0, 255.0) as u8);
        }
    }
    out
}

/// The fill ramp: blue per column, 0 at the left to [`RAMP_MAX`] at the
/// right, rising by at most one step per column.
pub fn ramp(width: usize) -> Vec<u8> {
    (0..width)
        .map(|x| match width {
            0 | 1 => 0,
            w => (f64::from(RAMP_MAX) * x as f64 / (w - 1) as f64).round() as u8,
        })
        .collect()
}

/// The fill bitmap's RGBA rows for `silhouette` (`width` columns).
pub fn fill_rgba(silhouette: &[u8], width: usize) -> Vec<u8> {
    let ramp = ramp(width);
    silhouette
        .chunks(width)
        .flat_map(|row| row.iter().zip(&ramp).flat_map(|(&a, &blue)| [0, 0, blue, a]))
        .collect()
}

/// The backing bitmap's RGBA rows for `silhouette`.
pub fn backing_rgba(silhouette: &[u8]) -> Vec<u8> {
    silhouette
        .iter()
        .flat_map(|&a| {
            let dim = (u16::from(a) * u16::from(BACKING_ALPHA) + 127) / 255;
            [255, 255, 255, dim as u8]
        })
        .collect()
}

/// Where the strip of one screen mode goes: its image in the strip
/// bitmaps' sequence `sequence`, and the widget's offset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placed {
    pub sequence: i64,
    pub offset: (i16, i16),
}

/// The widget offset that puts a strip of `strip` columns on the shield
/// meter's visible band, its bottom [`GAP`] above the band's top: the
/// strip's left edge is the band's, so the same registration (a fraction
/// of each bitmap's size, `reg`) lands both. `bitmap` is the shield image's
/// size, `offset` the shield widget's.
pub fn place(offset: (i16, i16), reg: (f32, f32), bitmap: (usize, usize), band: &Band, strip: usize) -> (i16, i16) {
    let h = f64::from(METER_HEIGHT);
    let x = f64::from(offset.0) + f64::from(reg.0) * (strip as f64 - bitmap.0 as f64) + band.x0 as f64;
    let y = f64::from(offset.1) - f64::from(reg.1) * (bitmap.1 as f64 - h) + band.y0 as f64
        - f64::from(GAP)
        - h;
    (x.round() as i16, y.round() as i16)
}

/// One shield image's strip.
struct Mode {
    band: Band,
    size: (usize, usize),
    silhouette: Vec<u8>,
}

/// The two bitmaps and the raw bytes of their images.
pub struct Strips {
    pub fill: LooseTag,
    pub backing: LooseTag,
    /// The bytes behind each `RawRes` of the two tags.
    pub raws: Vec<(RawRes, Vec<u8>)>,
    /// The shield image each strip sequence was made from, and its size and band.
    pub modes: Vec<(i64, (usize, usize), Band)>,
}

impl Strips {
    /// The strip of the shield sequence `source`, placed for the shield
    /// widget's `offset` and `reg`.
    pub fn placed(&self, source: i64, offset: (i16, i16), reg: (f32, f32)) -> Option<Placed> {
        let at = self.modes.iter().position(|(s, ..)| *s == source)?;
        let (_, size, band) = &self.modes[at];
        Some(Placed { sequence: at as i64, offset: place(offset, reg, *size, band, band.width) })
    }
}

pub(crate) fn int(rec: &Record, field: &str) -> Option<i64> {
    match rec.get(field) {
        Some(Val::Int(n)) => Some(*n),
        Some(Val::Enum(n)) => Some(i64::from(*n)),
        Some(Val::Flags(n)) => Some(i64::from(*n)),
        _ => None,
    }
}

/// `n` in the kind `rec`'s field already holds.
pub(crate) fn put(rec: &mut Record, field: &str, n: i64) -> Result<(), String> {
    let v = match rec.get(field) {
        Some(Val::Enum(_)) => Val::Enum(n as u32),
        Some(Val::Flags(_)) => Val::Flags(n as u32),
        _ => Val::Int(n),
    };
    rec.set(field, v).map_err(|e| format!("{field}: {e}"))
}

/// The RGBA of image `index` of the shield meter's `bitm` record, `fetch`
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
    let desc = assets::texture_desc(&image, 0).map_err(|e| format!("image {index}: {e}"))?;
    let bytes = fetch(res)?;
    let levels = assets::bitmap::decode_bytes(&desc, &bytes).map_err(|e| format!("image {index}: {e}"))?;
    let top = levels.first().ok_or_else(|| format!("image {index} decodes to nothing"))?;
    Ok((top.width as usize, top.height as usize, top.rgba.clone()))
}

/// The image the shield meter's sequence `sequence` draws: its first
/// image (a bitmap with no sequences is drawn by image).
pub fn image_of_sequence(bitm: &Record, sequence: i64) -> Result<usize, String> {
    let Some(Val::Block(seqs)) = bitm.get("sequences") else {
        return Err("the bitmap has no sequences".into());
    };
    if seqs.is_empty() {
        return usize::try_from(sequence).map_err(|_| format!("sequence {sequence}"));
    }
    let seq = usize::try_from(sequence)
        .ok()
        .and_then(|s| seqs.get(s))
        .ok_or_else(|| format!("the bitmap has {} sequences, not {}", seqs.len(), sequence + 1))?;
    match (int(seq, "first_image"), int(seq, "image_count")) {
        (Some(first), Some(count)) if count > 0 && first >= 0 => Ok(first as usize),
        _ => Err(format!("sequence {sequence} has no image")),
    }
}

/// The strip bitmaps for the shield bitmap `shield` (its tag) and the
/// shield sequences `sources`, one strip sequence per distinct source in
/// order of first use. `fetch` gives the bytes of a resource of the
/// shield bitmap.
pub fn make(
    shield_key: &TagKey,
    shield: &LooseTag,
    sources: [i64; 3],
    fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
) -> Result<Strips, String> {
    let def = def_of(BITM).map_err(|e| e.to_string())?;
    let bitm = decode(def, shield).map_err(|e| format!("reading {shield_key}: {e}"))?;
    let mut distinct: Vec<i64> = Vec::new();
    for s in sources {
        if !distinct.contains(&s) {
            distinct.push(s);
        }
    }
    let mut modes = Vec::new();
    for &s in &distinct {
        let index = image_of_sequence(&bitm, s).map_err(|e| format!("{shield_key}: {e}"))?;
        let (w, h, rgba) = image_rgba(&bitm, index, fetch).map_err(|e| format!("{shield_key}: {e}"))?;
        let band = band(&rgba, w, h)
            .ok_or_else(|| format!("{shield_key}: sequence {s} has no visible band (no texel with alpha {BAND_ALPHA} or more)"))?;
        let silhouette = silhouette(&rgba, w, &band);
        modes.push(Mode { band, size: (w, h), silhouette });
    }
    let mut raws = Vec::new();
    let fill_key = TagKey::new(BITM, format!("{}{}", shield_key.path, h1_convert::health_hud::FILL_SUFFIX));
    let back_key = TagKey::new(BITM, format!("{}{}", shield_key.path, h1_convert::health_hud::BACKING_SUFFIX));
    let pixels = |f: &dyn Fn(&Mode) -> Vec<u8>| -> Vec<(usize, Vec<u8>)> {
        modes.iter().map(|m| (m.band.width, f(m))).collect()
    };
    let fill = pixels(&|m| fill_rgba(&m.silhouette, m.band.width));
    let back = pixels(&|m| backing_rgba(&m.silhouette));
    let fill = bitmap(&fill_key, &fill, &mut raws)?;
    let backing = bitmap(&back_key, &back, &mut raws)?;
    Ok(Strips {
        fill,
        backing,
        raws,
        modes: distinct.iter().zip(&modes).map(|(&s, m)| (s, m.size, m.band)).collect(),
    })
}

/// A `bitm` of one linear `ARGB8888` image per entry of `images` (width
/// and RGBA rows, [`METER_HEIGHT`] high), one sequence each. The pixels are
/// added to `raws`.
pub fn bitmap(
    key: &TagKey,
    images: &[(usize, Vec<u8>)],
    raws: &mut Vec<(RawRes, Vec<u8>)>,
) -> Result<LooseTag, String> {
    let sized: Vec<(usize, usize, Vec<u8>)> =
        images.iter().map(|(w, rgba)| (*w, METER_HEIGHT as usize, rgba.clone())).collect();
    picture(key, &sized, raws)
}

/// A `bitm` of one linear `ARGB8888` image per entry of `images` (width,
/// height and RGBA rows), one sequence each.
pub(crate) fn picture(
    key: &TagKey,
    images: &[(usize, usize, Vec<u8>)],
    raws: &mut Vec<(RawRes, Vec<u8>)>,
) -> Result<LooseTag, String> {
    let def = def_of(BITM).map_err(|e| e.to_string())?;
    let mut rec = default_record(def);
    put(&mut rec, "texture_layout", INTERFACE)?;
    put(&mut rec, "import_format", COLOUR_32)?;
    put(&mut rec, "image_usage", 1)?;
    let seq_def = def.child("sequences").ok_or("bitm has no sequences")?;
    let img_def = def.child("images").ok_or("bitm has no images")?;
    let mut seqs = Vec::new();
    let mut imgs = Vec::new();
    for (i, (width, height, rgba)) in images.iter().enumerate() {
        let w = u16::try_from(*width).map_err(|_| "picture too wide")?;
        let h = u16::try_from(*height).map_err(|_| "picture too high")?;
        let pixels = argb8888_linear(w, h, rgba).map_err(|e| e.to_string())?;
        let res = RawRes { origin: Origin::Local, len: pixels.len() as u32, hash: sha256(&pixels) };

        let mut seq = default_record(seq_def);
        put(&mut seq, "first_image", i as i64)?;
        put(&mut seq, "image_count", 1)?;
        seqs.push(seq);

        let mut img = default_record(img_def);
        put(&mut img, "width", i64::from(w))?;
        put(&mut img, "height", i64::from(h))?;
        put(&mut img, "depth", 1)?;
        put(&mut img, "kind", 0)?;
        put(&mut img, "format", i64::from(FORMAT_ARGB8888))?;
        put(&mut img, "flags", LINEAR)?;
        img.set("registration_pixel", Val::List(vec![Val::Int(i64::from(w / 2)), Val::Int(i64::from(h / 2))]))
            .map_err(|e| format!("registration_pixel: {e}"))?;
        put(&mut img, "mip_count", 0)?;
        put(&mut img, "lod_bias", 11)?;
        put(&mut img, "cache_policy", 16)?;
        put(&mut img, "pixel_offset", 0)?;
        img.set("lod_0", Val::Raw(tags::defs::RawVal::Res(res.clone()))).map_err(|e| format!("lod_0: {e}"))?;
        put(&mut img, "lod_0_size", i64::from(res.len))?;
        img.set("own_tag", Val::Datum(Target::Key(key.clone()))).map_err(|e| format!("own_tag: {e}"))?;
        imgs.push(img);
        raws.push((res, pixels));
    }
    rec.set("sequences", Val::Block(seqs)).map_err(|e| e.to_string())?;
    rec.set("images", Val::Block(imgs)).map_err(|e| e.to_string())?;
    encode(def, key.clone(), &rec, Region::Metadata).map_err(|e| format!("writing {key}: {e}"))
}
