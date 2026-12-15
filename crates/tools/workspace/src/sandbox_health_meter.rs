//! The health meter's bitmap, fitted to the shield plate of the HUD it is
//! added to (docs/games/h1-runtime/health.md, "The health meter in the HUD").
//!
//! The meter is a band around the shield plate, so the two read as one
//! instrument: the shield fills the plate, the health the band. One
//! generator makes it for every HUD. For each screen mode it:
//!
//! 1. **Measures the plate.** The shield meter's image and the image of
//!    every widget drawn with it ([`Plate`]) are read from their bitmaps
//!    and laid in the shield image's texel space ([`shift`]); a texel is
//!    shown when it draws with an alpha of [`SHOWN_ALPHA`] or more. The
//!    plate is the shield meter and each widget whose shown texels enclose
//!    the shield meter's (its frame, its border); the rest (the motion
//!    tracker) only have to stay clear of the band ([`measure`]).
//! 2. **Wraps it** ([`fit`], [`crate::sandbox_health_band`]): the band
//!    follows the plate's outline [`BAND_GAP`] clear texels off it, around
//!    the side that faces the middle of the screen ([`Side`]) and down both
//!    ends to the plate's far edge. It is an eighth of the plate's depth
//!    thick down the ends ([`thickness`], [`Outline::depth`]) and two and a
//!    half times that along the plate's long run ([`long`]), in
//!    [`SEGMENTS`] segments with a cross at their middle.
//! 3. **Writes the image** ([`meter_rgba`]) for Halo 2's legacy meter
//!    shader: a segment's blue is the fill it lights at ([`threshold`]),
//!    its alpha a quarter of the plate's own opacity and its green the
//!    rest ([`split`]), so an unlit segment shows dim and a lit one as the
//!    plate; the cross has the whole opacity in its alpha and is always lit.
//!
//! The widget keeps the shield meter's offset and effects; its
//! registration puts the image where the fit says ([`registration`]), so
//! the band follows the plate under any scale.
//!
//! The pixels are linear `ARGB8888` through `tags::rgba_bitmap`'s encoder,
//! the writer of the `bitmap` builder.

use std::collections::BTreeMap;

use h1_convert::health_hud::{BAND_GAP, BAND_LONG, BAND_MIN, BAND_ROWS, METER_SUFFIX, SEGMENTS, SHOWN_ALPHA};
use map::FourCC;
use tags::defs::{Record, Target, Val, decode, default_record, encode};
use tags::records::BitmapImage;
use tags::repo::{LooseTag, Origin, RawRes, Region, TagKey, sha256};
use tags::rgba_bitmap::{FORMAT_ARGB8888, argb8888_linear};
use tags::wire::{BinaryRecord, Flags16};

use crate::edit::def_of;
use crate::sandbox_health_band::{Band, Cell, wrap};

const BITM: FourCC = FourCC(*b"bitm");
/// The image flags of a linear picture (the `bitmap` builder's).
const LINEAR: i64 = 0x290;
/// `texture_layout` of an interface bitmap, `import_format` 32-bit colour.
const INTERFACE: i64 = 4;
const COLOUR_32: i64 = 4;

/// The side of the plate the band wraps: the one that faces the middle of
/// the screen. The band is open on the other side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Over the plate's top and down its ends (a plate anchored at the
    /// bottom).
    Above,
    /// Under the plate's bottom and up its ends (a plate anchored at the
    /// top).
    Below,
}

/// One widget of the plate: what it draws and where.
#[derive(Clone, Debug, PartialEq)]
pub struct Layer {
    pub bitmap: TagKey,
    /// The sequence it draws in fullscreen, half and quarter screen.
    pub sequences: [i64; 3],
    /// Its offset in each.
    pub offsets: [(i16, i16); 3],
    /// Whether it draws through the legacy meter shader, which shows a
    /// texel's alpha plus its green.
    pub legacy: bool,
}

/// The shield meter and the widgets drawn with it
/// (`sandbox_health::plate_of`).
#[derive(Clone, Debug, PartialEq)]
pub struct Plate {
    pub shield: Layer,
    /// Widgets on the shield meter's anchor that share its registration
    /// and effects: the meter's frame, the motion tracker.
    pub others: Vec<Layer>,
    /// The shield meter's registration in each screen mode.
    pub registration: [(f32, f32); 3],
    pub side: Side,
}

impl Plate {
    /// The shield meter, then the others.
    pub fn layers(&self) -> impl Iterator<Item = &Layer> {
        std::iter::once(&self.shield).chain(&self.others)
    }
}

/// A decoded image: `width * height` texels of R, G, B, A.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

impl Picture {
    /// The alpha texel (`x`, `y`) draws with: its own, plus its green
    /// through the legacy meter shader.
    pub fn shown(&self, x: usize, y: usize, legacy: bool) -> u8 {
        let at = (y * self.width + x) * 4;
        let (green, alpha) = (self.rgba[at + 1], self.rgba[at + 3]);
        if legacy { alpha.saturating_add(green) } else { alpha }
    }

    /// The alpha of every shown texel.
    fn levels(&self, legacy: bool) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                let level = self.shown(x, y, legacy);
                if level >= SHOWN_ALPHA {
                    out.push(level);
                }
            }
        }
        out
    }
}

/// Shown texels in the shield image's texel space: for each row, its first
/// and last shown column, and for each column its first and last shown
/// row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outline {
    rows: BTreeMap<i32, (i32, i32)>,
    columns: BTreeMap<i32, (i32, i32)>,
}

/// Widens the span at `key` of `spans` to take in `first..=last`.
fn widen(spans: &mut BTreeMap<i32, (i32, i32)>, key: i32, first: i32, last: i32) {
    let span = spans.entry(key).or_insert((first, last));
    span.0 = span.0.min(first);
    span.1 = span.1.max(last);
}

impl Outline {
    /// Adds the shown texels of `picture`, whose top left texel is `at`.
    pub fn add(&mut self, picture: &Picture, legacy: bool, at: (i32, i32)) {
        for y in 0..picture.height {
            for x in 0..picture.width {
                if picture.shown(x, y, legacy) < SHOWN_ALPHA {
                    continue;
                }
                let (column, row) = (at.0 + x as i32, at.1 + y as i32);
                widen(&mut self.rows, row, column, column);
                widen(&mut self.columns, column, row, row);
            }
        }
    }

    /// Adds every row and column of `other`.
    pub fn join(&mut self, other: &Outline) {
        for (&y, &(first, last)) in &other.rows {
            widen(&mut self.rows, y, first, last);
        }
        for (&x, &(first, last)) in &other.columns {
            widen(&mut self.columns, x, first, last);
        }
    }

    /// Each shown row's first and last column.
    pub fn rows(&self) -> &BTreeMap<i32, (i32, i32)> {
        &self.rows
    }

    /// The first and last shown column and row: left, top, right, bottom.
    /// `None` when nothing shows.
    pub fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
        let (&top, _) = self.rows.first_key_value()?;
        let (&bottom, _) = self.rows.last_key_value()?;
        let left = self.rows.values().map(|span| span.0).min()?;
        let right = self.rows.values().map(|span| span.1).max()?;
        Some((left, top, right, bottom))
    }

    /// Whether every shown texel of `other` is within these bounds.
    pub fn encloses(&self, other: &Outline) -> bool {
        match (self.bounds(), other.bounds()) {
            (Some(a), Some(b)) => a.0 <= b.0 && a.1 <= b.1 && a.2 >= b.2 && a.3 >= b.3,
            _ => false,
        }
    }

    /// Whether (`x`, `y`) is within row `y`'s shown columns.
    pub fn covers(&self, x: i32, y: i32) -> bool {
        self.rows.get(&y).is_some_and(|&(first, last)| (first..=last).contains(&x))
    }

    /// The plate's depth: the median over its shown columns of the rows
    /// from a column's first shown texel to its last. A plate that is an
    /// arch, a chevron or a curve is as deep as its stroke and fill run,
    /// not as its bounds are high. 0 when nothing shows.
    pub fn depth(&self) -> usize {
        let mut spans: Vec<i32> = self.columns.values().map(|&(first, last)| last - first + 1).collect();
        spans.sort_unstable();
        spans.get(spans.len() / 2).map_or(0, |&rows| rows.max(0) as usize)
    }

    /// The body: the rows from the widest one out, up and down, as far as
    /// each is a quarter as wide as the row before it or more. That leaves
    /// out a stray texel under a plate (a row of one texel beside a row of
    /// 63) and keeps a plate that narrows to a point or a foot. Its
    /// columns are cut to those rows.
    pub fn body(&self) -> Outline {
        let width = |span: &(i32, i32)| span.1 - span.0 + 1;
        let Some((&widest, _)) = self.rows.iter().max_by_key(|&(&y, span)| (width(span), std::cmp::Reverse(y))) else {
            return Outline::default();
        };
        // Whether row `to` carries on the body from row `from`.
        let carries = |from: i32, to: i32| match (self.rows.get(&from), self.rows.get(&to)) {
            (Some(before), Some(next)) => 4 * width(next) >= width(before),
            _ => false,
        };
        let (mut top, mut bottom) = (widest, widest);
        while carries(top, top - 1) {
            top -= 1;
        }
        while carries(bottom, bottom + 1) {
            bottom += 1;
        }
        let columns = self
            .columns
            .iter()
            .filter_map(|(&x, &(first, last))| {
                let (first, last) = (first.max(top), last.min(bottom));
                (first <= last).then_some((x, (first, last)))
            })
            .collect();
        Outline { rows: self.rows.range(top..=bottom).map(|(&y, &span)| (y, span)).collect(), columns }
    }
}

/// The band's thickness down the ends of a plate `depth` rows deep
/// ([`Outline::depth`]): one in [`BAND_ROWS`] of them, to the nearest
/// texel, and [`BAND_MIN`] at least.
pub fn thickness(depth: usize) -> usize {
    ((depth + BAND_ROWS / 2) / BAND_ROWS).max(BAND_MIN)
}

/// The band's thickness along the plate's long run for `thickness` down
/// its ends: [`BAND_LONG`] times it, rounded down (7 for 3, 10 for 4).
pub fn long(thickness: usize) -> usize {
    thickness * BAND_LONG.0 / BAND_LONG.1
}

/// The blue of segment `segment` (0 the first): the legacy meter shader
/// lights a texel whose blue is below the fill, so segment `i` of `n` is
/// lit above `i / n` (the next 255th up, and 1 for the first, which is
/// unlit only at no fill at all).
pub fn threshold(segment: usize) -> u8 {
    ((255 * segment).div_ceil(SEGMENTS)).clamp(1, 255) as u8
}

/// The green and alpha of a segment texel for the lit opacity `lit`: the
/// alpha, a quarter, shows on both sides of the fill; the green adds the
/// rest on the lit side.
pub fn split(lit: u8) -> (u8, u8) {
    let alpha = lit / 4;
    (lit - alpha, alpha)
}

/// The band's R, G, B, A rows at the lit opacity `lit`. A clear texel
/// beside a segment carries that segment's blue ([`Band::order`]).
pub fn meter_rgba(band: &Band, lit: u8) -> Vec<u8> {
    let (green, alpha) = split(lit);
    let mut out = Vec::with_capacity(band.width * band.height * 4);
    for y in 0..band.height {
        for x in 0..band.width {
            let blue = band.order(x, y).map_or(0, |n| threshold(usize::from(n)));
            let texel = match band.cells[y * band.width + x] {
                Cell::Cross => [0, 0, 0, lit],
                Cell::Segment(_) => [0, green, blue, alpha],
                Cell::Clear => [0, 0, blue, 0],
            };
            out.extend_from_slice(&texel);
        }
    }
    out
}

/// The band of one plate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fit {
    /// The band; its origin is in the shield image's texel space.
    pub band: Band,
    /// The opacity of a lit texel: the shield meter's own (the median of
    /// its shown texels).
    pub lit: u8,
}

/// The band around the plate `measured` on `side`, clear of everything
/// else drawn with the shield meter.
pub fn fit(side: Side, measured: &Measured) -> Result<Fit, String> {
    let ends = thickness(measured.plate.depth());
    let band = wrap(measured.plate.rows(), side, BAND_GAP, ends, long(ends), SEGMENTS)?;
    for y in 0..band.height {
        for x in 0..band.width {
            let (px, py) = (band.origin.0 + x as i32, band.origin.1 + y as i32);
            if band.cells[y * band.width + x] != Cell::Clear && measured.others.iter().any(|other| other.covers(px, py)) {
                return Err(format!("the health band meets a widget drawn with the shield meter at ({px}, {py})"));
            }
        }
    }
    Ok(Fit { band, lit: measured.lit })
}

/// Where the top left texel of an image of size `other` is in the shield
/// image's texel space, for a widget that shares the shield meter's
/// `registration` and whose offset is the shield meter's plus `moved`.
/// The widget draw puts an image's corner `floor(registration * size)`
/// texels before its point (`0x22aff1`, `hud_kit_core::walk::bitmap_widget`).
pub fn shift(registration: (f32, f32), shield: (usize, usize), other: (usize, usize), moved: (i32, i32)) -> (i32, i32) {
    let corner = |fraction: f32, size: usize| (fraction * size as f32).floor() as i32;
    (
        corner(registration.0, shield.0) - corner(registration.0, other.0) + moved.0,
        corner(registration.1, shield.1) - corner(registration.1, other.1) + moved.1,
    )
}

/// The registration that draws `fit`'s image at its origin, for a shield
/// meter of image size `size` registered at `shield`, from the same
/// offset: the point half a texel into the image's texel that the shield
/// meter's point is in, so the draw's `floor` and `ceil` land on whole
/// texels whatever the float.
pub fn registration(shield: (f32, f32), size: (usize, usize), fit: &Fit) -> (f32, f32) {
    let axis = |fraction: f32, shield: usize, origin: i32, meter: usize| {
        let point = (fraction * shield as f32).floor() - origin as f32;
        (point + 0.5) / meter as f32
    };
    (
        axis(shield.0, size.0, fit.band.origin.0, fit.band.width),
        axis(shield.1, size.1, fit.band.origin.1, fit.band.height),
    )
}

/// The meter of one screen mode: its image in the meter bitmap's sequence
/// `sequence`, and the widget's registration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub sequence: i64,
    pub registration: (f32, f32),
}

/// The meter's bitmap and the raw bytes of its images.
pub struct Meter {
    pub bitmap: LooseTag,
    /// The bytes behind each `RawRes` of the bitmap.
    pub raws: Vec<(RawRes, Vec<u8>)>,
    /// Fullscreen, half and quarter screen.
    pub modes: [Placed; 3],
    /// The fit of each sequence of the bitmap: what the tests check the
    /// written images against.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fits: Vec<Fit>,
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

/// The RGBA of image `index` of a `bitm` record, `fetch` giving the bytes
/// of a resource.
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

/// The images of a `bitm` record, decoded once each.
struct Sheets<'a> {
    bitm: &'a Record,
    seen: BTreeMap<usize, Picture>,
}

impl Sheets<'_> {
    fn image(
        &mut self,
        index: usize,
        fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
    ) -> Result<&Picture, String> {
        if !self.seen.contains_key(&index) {
            let (width, height, rgba) = image_rgba(self.bitm, index, fetch)?;
            self.seen.insert(index, Picture { width, height, rgba });
        }
        Ok(&self.seen[&index])
    }

    /// The part of its image a sprite record draws.
    fn sprite(
        &mut self,
        sprite: &Record,
        fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
    ) -> Result<Picture, String> {
        let index = int(sprite, "image_index")
            .and_then(|i| usize::try_from(i).ok())
            .ok_or("a sprite names no image")?;
        let sheet = self.image(index, fetch)?;
        let edge = |field: &str, size: usize| match sprite.get(field) {
            Some(Val::Float(v)) => Ok(((v * size as f32).round().max(0.0) as usize).min(size)),
            _ => Err(format!("a sprite has no {field}")),
        };
        let (x0, x1) = (edge("left_edge", sheet.width)?, edge("right_edge", sheet.width)?);
        let (y0, y1) = (edge("top_edge", sheet.height)?, edge("bottom_edge", sheet.height)?);
        if x1 <= x0 || y1 <= y0 {
            return Err("a sprite covers no texel".into());
        }
        let mut rgba = Vec::with_capacity((x1 - x0) * (y1 - y0) * 4);
        for y in y0..y1 {
            rgba.extend_from_slice(&sheet.rgba[(y * sheet.width + x0) * 4..(y * sheet.width + x1) * 4]);
        }
        Ok(Picture { width: x1 - x0, height: y1 - y0, rgba })
    }
}

/// What a widget that draws `sequence` of a `bitm` record may show: every
/// sprite of the sequence, or with no sprites every image. The draw takes
/// the first, the second for a user in the Elite's state (`0x22ae21`,
/// `hud_kit_core::walk::sprite`), and a digit widget the sprite of its
/// digit. A bitmap with no sequences is drawn by image 0.
pub fn pictures(
    bitm: &Record,
    sequence: i64,
    fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
) -> Result<Vec<Picture>, String> {
    let Some(Val::Block(seqs)) = bitm.get("sequences") else {
        return Err("the bitmap has no sequences".into());
    };
    let mut sheets = Sheets { bitm, seen: BTreeMap::new() };
    if seqs.is_empty() {
        if sequence != 0 {
            return Err(format!("the bitmap has no sequence {sequence}"));
        }
        return Ok(vec![sheets.image(0, fetch)?.clone()]);
    }
    let seq = usize::try_from(sequence)
        .ok()
        .and_then(|s| seqs.get(s))
        .ok_or_else(|| format!("the bitmap has {} sequences, not {}", seqs.len(), sequence + 1))?;
    let mut out = Vec::new();
    if let Some(Val::Block(sprites)) = seq.get("sprites") {
        for record in sprites {
            out.push(sheets.sprite(record, &mut *fetch)?);
        }
        if !out.is_empty() {
            return Ok(out);
        }
    }
    match (int(seq, "first_image"), int(seq, "image_count")) {
        (Some(first), Some(count)) if count > 0 && first >= 0 => {
            for index in first..first + count {
                out.push(sheets.image(index as usize, &mut *fetch)?.clone());
            }
            Ok(out)
        }
        _ => Err(format!("sequence {sequence} has no image")),
    }
}

fn meets(at: (i32, i32), size: (usize, usize), shield: (usize, usize)) -> bool {
    at.0 < shield.0 as i32 && at.0 + size.0 as i32 > 0 && at.1 < shield.1 as i32 && at.1 + size.1 as i32 > 0
}

/// The plate of screen mode `mode` (0 fullscreen, 1 half, 2 quarter): the
/// shield meter's image size and opacity, the plate's outline and the
/// outline of each other widget drawn with it. `drawn` holds the pictures
/// of each layer's sequence; a layer whose image does not meet the shield
/// image's rectangle is left out.
pub fn measure(
    plate: &Plate,
    mode: usize,
    drawn: &BTreeMap<(TagKey, i64), Vec<Picture>>,
) -> Result<Measured, String> {
    let of = |layer: &Layer| drawn.get(&(layer.bitmap.clone(), layer.sequences[mode]));
    let shield = &plate.shield;
    let nothing = || format!("{}: the shield meter draws nothing in screen mode {mode}", shield.bitmap);
    let own = of(shield).ok_or_else(nothing)?;
    let first = own.first().ok_or_else(nothing)?;
    let size = (first.width, first.height);
    let mut meter = Outline::default();
    let mut levels = Vec::new();
    for picture in own {
        if (picture.width, picture.height) != size {
            return Err(format!("{}: the shield meter's images are not one size", shield.bitmap));
        }
        meter.add(picture, shield.legacy, (0, 0));
        levels.extend(picture.levels(shield.legacy));
    }
    if meter.bounds().is_none() {
        return Err(format!(
            "{}: the shield meter shows no texel (none draws with alpha {SHOWN_ALPHA} or more)",
            shield.bitmap
        ));
    }
    levels.sort_unstable();
    let lit = levels[levels.len() / 2];
    let mut whole = meter.clone();
    let mut others = Vec::new();
    for layer in &plate.others {
        let Some(found) = of(layer) else { continue };
        let moved = (
            i32::from(layer.offsets[mode].0) - i32::from(shield.offsets[mode].0),
            i32::from(layer.offsets[mode].1) - i32::from(shield.offsets[mode].1),
        );
        for picture in found {
            let other = (picture.width, picture.height);
            let at = shift(plate.registration[mode], size, other, moved);
            if !meets(at, other, size) {
                continue;
            }
            let mut one = Outline::default();
            one.add(picture, layer.legacy, at);
            if one.encloses(&meter) {
                whole.join(&one);
            } else if one.bounds().is_some() {
                others.push(one);
            }
        }
    }
    Ok(Measured { size, lit, plate: whole.body(), others })
}

/// What [`measure`] reads of one screen mode's plate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Measured {
    /// The shield meter's image size.
    pub size: (usize, usize),
    /// The median alpha of the shield meter's shown texels.
    pub lit: u8,
    /// The plate: the shield meter and what encloses it, less stray rows
    /// ([`Outline::body`]).
    pub plate: Outline,
    /// Each other picture drawn with the shield meter.
    pub others: Vec<Outline>,
}

/// The pictures of every sequence `plate`'s layers draw, by bitmap and
/// sequence. `art` holds the layers' bitmap tags, `fetch` gives the bytes
/// of a resource. A sequence below 0 draws nothing.
pub fn draw(
    plate: &Plate,
    art: &BTreeMap<TagKey, LooseTag>,
    fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
) -> Result<BTreeMap<(TagKey, i64), Vec<Picture>>, String> {
    let def = def_of(BITM).map_err(|e| e.to_string())?;
    let mut drawn = BTreeMap::new();
    for layer in plate.layers() {
        let tag = art
            .get(&layer.bitmap)
            .ok_or_else(|| format!("the health meter is fitted to {}, which the store lacks", layer.bitmap))?;
        let bitm = decode(def, tag).map_err(|e| format!("reading {}: {e}", layer.bitmap))?;
        for sequence in layer.sequences {
            let at = (layer.bitmap.clone(), sequence);
            if sequence < 0 || drawn.contains_key(&at) {
                continue;
            }
            let found = pictures(&bitm, sequence, &mut *fetch).map_err(|e| format!("{}: {e}", layer.bitmap))?;
            drawn.insert(at, found);
        }
    }
    Ok(drawn)
}

/// The meter for the HUD `hud`, fitted to `plate` in each screen mode:
/// one image and one sequence per distinct fit, in the order fullscreen,
/// half, quarter. `art` holds the plate's bitmap tags, `fetch` gives the
/// bytes of a resource.
pub fn make(
    hud: &TagKey,
    plate: &Plate,
    art: &BTreeMap<TagKey, LooseTag>,
    fetch: &mut dyn FnMut(&RawRes) -> Result<Vec<u8>, String>,
) -> Result<Meter, String> {
    let drawn = draw(plate, art, fetch)?;
    let mut fits: Vec<Fit> = Vec::new();
    let mut modes = [Placed { sequence: 0, registration: (0.0, 0.0) }; 3];
    for (mode, placed) in modes.iter_mut().enumerate() {
        let measured = measure(plate, mode, &drawn)?;
        let fit = fit(plate.side, &measured).map_err(|e| format!("{}: {e}", plate.shield.bitmap))?;
        let at = registration(plate.registration[mode], measured.size, &fit);
        let sequence = match fits.iter().position(|known| *known == fit) {
            Some(known) => known,
            None => {
                fits.push(fit);
                fits.len() - 1
            }
        };
        *placed = Placed { sequence: sequence as i64, registration: at };
    }
    let key = TagKey::new(BITM, format!("{}{METER_SUFFIX}", hud.path));
    let images: Vec<(usize, usize, Vec<u8>)> =
        fits.iter().map(|fit| (fit.band.width, fit.band.height, meter_rgba(&fit.band, fit.lit))).collect();
    let mut raws = Vec::new();
    let bitmap = picture(&key, &images, &mut raws)?;
    Ok(Meter { bitmap, raws, modes, fits })
}

/// A `bitm` of one linear `ARGB8888` image per entry of `images` (width,
/// height and RGBA rows), one sequence each. The pixels are added to
/// `raws`.
pub(crate) fn picture(
    key: &TagKey,
    images: &[(usize, usize, Vec<u8>)],
    raws: &mut Vec<(RawRes, Vec<u8>)>,
) -> Result<LooseTag, String> {
    let sequences: Vec<Vec<(usize, usize, Vec<u8>)>> = images.iter().map(|image| vec![image.clone()]).collect();
    sheet(key, &sequences, raws)
}

/// A `bitm` of one sequence per entry of `sequences`, each of its images
/// (width, height and RGBA rows) in order: linear `ARGB8888`.
pub(crate) fn sheet(
    key: &TagKey,
    sequences: &[Vec<(usize, usize, Vec<u8>)>],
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
    for images in sequences {
        let mut seq = default_record(seq_def);
        put(&mut seq, "first_image", imgs.len() as i64)?;
        put(&mut seq, "image_count", images.len() as i64)?;
        seqs.push(seq);
        for (width, height, rgba) in images {
            let w = u16::try_from(*width).map_err(|_| "picture too wide")?;
            let h = u16::try_from(*height).map_err(|_| "picture too high")?;
            let pixels = argb8888_linear(w, h, rgba).map_err(|e| e.to_string())?;
            let res = RawRes { origin: Origin::Local, len: pixels.len() as u32, hash: sha256(&pixels) };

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
    }
    rec.set("sequences", Val::Block(seqs)).map_err(|e| e.to_string())?;
    rec.set("images", Val::Block(imgs)).map_err(|e| e.to_string())?;
    encode(def, key.clone(), &rec, Region::Metadata).map_err(|e| format!("writing {key}: {e}"))
}
