//! Draw a foreign weapon's model into the donor HUD's blue and alpha channels.
//!
//! The measured Halo 2 SMG bitmap has framed images and transparent
//! picture-only images. Their respective blue ramps have 16 levels up to
//! 251 and 125. A solid raises alpha by about blue / 4 over the panel's
//! existing alpha, or to about 177 on the transparent layer. The shape and
//! placement come from the image being edited.

use std::collections::BTreeSet;

use tags::defs::{RawVal, Record, Target, Val};
use tags::model_loose::LooseModel;
use tags::repo::{Origin, RawRes, TagKey, sha256};
use tags::rgba_bitmap::{FORMAT_ARGB8888, argb8888_linear};
use weapon_glyph::draw::{Icon, Tri, Weapon};

use crate::sandbox_health_meter::{int, put};

/// Margin used when looking for room inside a blank frame.
pub const EDGE: usize = 3;
/// The darkness of a seam relative to solid blue (retail: 0x7e and 0xfb).
pub const CUT_DEPTH: f32 = 0.5;

/// A box of pixels, with exclusive right and bottom edges.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x0: usize,
    pub y0: usize,
    pub x1: usize,
    pub y1: usize,
}

impl Rect {
    pub fn width(&self) -> usize {
        self.x1 - self.x0
    }

    pub fn height(&self) -> usize {
        self.y1 - self.y0
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let rect = Self {
            x0: self.x0.max(other.x0),
            y0: self.y0.max(other.y0),
            x1: self.x1.min(other.x1),
            y1: self.y1.min(other.y1),
        };
        (rect.x0 < rect.x1 && rect.y0 < rect.y1).then_some(rect)
    }
}

/// The picture found in an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub rect: Rect,
    /// The pixels' indices (`y * width + x`).
    pub pixels: Vec<usize>,
    /// The blue value at the middle of the top row, or zero when transparent.
    pub frame: u8,
}

fn pixel_count(rgba: &[u8], width: usize, height: usize) -> Option<usize> {
    let count = width.checked_mul(height)?;
    (count != 0 && count.checked_mul(4)? == rgba.len()).then_some(count)
}

fn blue(pixel: &[u8]) -> u8 {
    if pixel[3] == 0 { 0 } else { pixel[2] }
}

/// Find visible blue components apart from the frame. The icon can come
/// within two pixels of the edge, including in the low-blue fade layer.
pub fn find(rgba: &[u8], width: usize, height: usize) -> Option<Found> {
    let count = pixel_count(rgba, width, height)?;
    let blue = |i: usize| blue(&rgba[i * 4..][..4]);
    let frame = blue(width / 2);
    let mut seen: Vec<_> = (0..count).map(|i| blue(i) == 0).collect();
    let mut pixels = Vec::new();
    let mut part = Vec::new();
    for start in 0..count {
        if seen[start] {
            continue;
        }
        part.clear();
        part.push(start);
        seen[start] = true;
        let mut at = 0;
        let mut touches_edge = false;
        let mut near_edge = false;
        while at < part.len() {
            let i = part[at];
            at += 1;
            let (x, y) = (i % width, i / width);
            touches_edge |= x == 0 || y == 0 || x + 1 == width || y + 1 == height;
            near_edge |= x < EDGE || y < EDGE || width - x <= EDGE || height - y <= EDGE;
            for ny in y.saturating_sub(1)..=(y + 1).min(height - 1) {
                for nx in x.saturating_sub(1)..=(x + 1).min(width - 1) {
                    let j = ny * width + nx;
                    if !seen[j] {
                        seen[j] = true;
                        part.push(j);
                    }
                }
            }
        }
        // The art has stray one- and two-texel flecks along the edge.
        if !touches_edge && (!near_edge || part.len() >= EDGE) {
            pixels.extend_from_slice(&part);
        }
    }
    if pixels.is_empty() {
        return None;
    }
    pixels.sort_unstable();
    let mut rect = Rect { x0: width, y0: height, x1: 0, y1: 0 };
    for &i in &pixels {
        let (x, y) = (i % width, i / width);
        rect.x0 = rect.x0.min(x);
        rect.y0 = rect.y0.min(y);
        rect.x1 = rect.x1.max(x + 1);
        rect.y1 = rect.y1.max(y + 1);
    }
    Some(Found { rect, pixels, frame })
}

enum Layout {
    Baked(Found),
    EmptyFrame(Rect),
    Transparent,
}

impl Layout {
    fn read(rgba: &[u8], width: usize, height: usize) -> Result<Self, String> {
        pixel_count(rgba, width, height).ok_or("invalid panel image dimensions")?;
        if let Some(found) = find(rgba, width, height) {
            return Ok(Self::Baked(found));
        }
        if rgba.chunks_exact(4).all(|p| p[3] == 0) {
            return Ok(Self::Transparent);
        }
        empty_box(rgba, width, height)
            .map(Self::EmptyFrame)
            .ok_or_else(|| format!("no clear icon area in the {width}x{height} panel"))
    }

    fn rect(&self) -> Option<Rect> {
        match self {
            Self::Baked(found) => Some(found.rect),
            Self::EmptyFrame(rect) => Some(*rect),
            Self::Transparent => None,
        }
    }

    fn found(&self) -> Option<&Found> {
        match self {
            Self::Baked(found) => Some(found),
            _ => None,
        }
    }

    fn ramp(&self, rgba: &[u8], width: usize) -> Ramp {
        match self {
            Self::Baked(found) => {
                let ramp = Ramp::read(rgba, width, found);
                if ramp.levels.len() == 2 {
                    Ramp::measured(ramp.levels[1], ramp.alpha_per_blue)
                } else {
                    ramp
                }
            }
            Self::EmptyFrame(_) => Ramp::measured(251, 0.25),
            Self::Transparent => Ramp::measured(125, 177.0 / 125.0),
        }
    }
}

/// The fade layer carries the same icon with its blue channel halved.
/// Its mask separates a picture that touches the frame in the bright layer.
fn from_fade(
    rgba: &[u8],
    width: usize,
    height: usize,
    layouts: &[Result<Layout, String>],
    images: &[(usize, usize, Vec<u8>)],
) -> Option<Found> {
    pixel_count(rgba, width, height)?;
    let frame = blue(&rgba[width / 2 * 4..][..4]);
    if frame == 0 {
        return None;
    }
    layouts.iter().zip(images).filter_map(|(layer, (_, _, fade))| {
        let found = layer.as_ref().ok()?.found()?;
        if found.frame != 0 {
            return None;
        }
        found.pixels.iter().all(|&i| {
            blue(&rgba[i * 4..][..4]) / 2 == blue(&fade[i * 4..][..4])
        }).then_some(found)
    }).max_by_key(|found| found.pixels.len()).map(|found| Found { frame, ..found.clone() })
}

/// The rightmost clear compartment between the horizontal frame edges.
/// A blank interior has a panel fill on every row. Full-height dividers
/// and edge details break up its clear columns, so the position follows the
/// actual frame even when its dimensions or divider position change.
fn empty_box(rgba: &[u8], width: usize, height: usize) -> Option<Rect> {
    if width <= 2 * EDGE || height <= 2 * EDGE {
        return None;
    }
    let pixel = |x: usize, y: usize| &rgba[(y * width + x) * 4..][..4];
    let row_has_frame = |y| (0..width).filter(|&x| blue(pixel(x, y)) != 0).count() > width / 2;
    let top = (0..EDGE).rfind(|&y| row_has_frame(y))?;
    let bottom = (height - EDGE..height).find(|&y| row_has_frame(y))?;
    let (y0, y1) = ((top + 2).max(EDGE), (bottom - 1).min(height - EDGE));
    if y0 >= y1 {
        return None;
    }
    let clear = |x| (y0..y1).all(|y| {
        let p = pixel(x, y);
        p[2] == 0 && p[3] != 0
    });
    let mut end = width - EDGE;
    while end > EDGE {
        let right = (EDGE..end).rfind(|&x| clear(x))? + 1;
        let left = (EDGE..right).rfind(|&x| !clear(x)).map_or(EDGE, |x| x + 1);
        // Keep a gap beside a divider and enough room for a horizontal icon.
        let inset = usize::from(left > EDGE) * EDGE;
        if right - left >= (y1 - y0) + inset {
            return Some(Rect { x0: left + inset, y0, x1: right, y1 });
        }
        end = left.saturating_sub(1);
    }
    None
}

struct Ramp {
    levels: Vec<u8>,
    alpha_per_blue: f32,
}

impl Ramp {
    fn read(rgba: &[u8], width: usize, found: &Found) -> Self {
        let mut levels = vec![0];
        let mut bb = 0.0;
        let mut ba = 0.0;
        for y in found.rect.y0..found.rect.y1 {
            let base = f32::from(backdrop(rgba, width, found.rect, y));
            let (start, end) = (y * width, (y + 1) * width);
            let first = found.pixels.partition_point(|&i| i < start);
            for &i in found.pixels[first..].iter().take_while(|&&i| i < end) {
                let b = f32::from(rgba[i * 4 + 2]);
                let a = f32::from(rgba[i * 4 + 3]);
                levels.push(b as u8);
                bb += b * b;
                ba += b * (a - base);
            }
        }
        levels.sort_unstable();
        levels.dedup();
        Self { levels, alpha_per_blue: if bb > 0.0 { (ba / bb).max(0.0) } else { 0.0 } }
    }

    fn measured(peak: u8, alpha_per_blue: f32) -> Self {
        let levels = (0..=16).map(|i| ((i * u16::from(peak) + 8) / 16) as u8).collect();
        Self { levels, alpha_per_blue }
    }

    fn level(&self, shade: f32) -> u8 {
        let want = shade * f32::from(*self.levels.last().unwrap_or(&0));
        self.levels
            .iter()
            .copied()
            .min_by(|&a, &b| (f32::from(a) - want).abs().total_cmp(&(f32::from(b) - want).abs()))
            .unwrap_or(0)
    }
}

fn backdrop(rgba: &[u8], width: usize, rect: Rect, y: usize) -> u8 {
    let row = &rgba[y * width * 4..][..width * 4];
    let sample = &row[rect.x0 * 4..][..4];
    let left = row[..rect.x0 * 4].chunks_exact(4).rev().enumerate();
    let right = row[rect.x1 * 4..].chunks_exact(4).enumerate();
    left.chain(right)
        .filter(|&(_, p)| blue(p) == 0)
        .min_by_key(|&(distance, p)| {
            let colour = u16::from(p[0].abs_diff(sample[0])) + u16::from(p[1].abs_diff(sample[1]));
            (colour, distance)
        })
        .map_or(0, |(_, p)| p[3])
}

fn paint(
    rgba: &mut [u8],
    width: usize,
    rect: Rect,
    found: Option<&Found>,
    icon: &Icon,
    ramp: &Ramp,
) -> Result<(), String> {
    if icon.width > rect.width() || icon.height > rect.height() {
        return Err(format!(
            "an icon of {}x{} does not fit the box of {}x{}",
            icon.width, icon.height, rect.width(), rect.height()
        ));
    }
    let count = icon.width.checked_mul(icon.height).ok_or("invalid icon dimensions")?;
    if count == 0 || count != icon.cover.len() || count != icon.cut.len() {
        return Err("invalid icon dimensions".into());
    }
    let ox = rect.x0 + (rect.width() - icon.width) / 2;
    let oy = rect.y0 + (rect.height() - icon.height) / 2;
    let old = found.map_or(&[][..], |f| f.pixels.as_slice());
    let mut picture = Vec::new();
    for k in 0..count {
        let shade = (icon.cover[k] * (1.0 - CUT_DEPTH * icon.cut[k])).clamp(0.0, 1.0);
        let b = ramp.level(shade);
        if b == 0 {
            continue;
        }
        let i = (oy + k / icon.width) * width + ox + k % icon.width;
        if blue(&rgba[i * 4..][..4]) != 0 && old.binary_search(&i).is_err() {
            return Err("the new icon would overlap the panel frame".into());
        }
        picture.push((i, b));
    }

    if let Some(found) = found {
        let r = found.rect;
        let background: Vec<_> = (r.y0..r.y1).map(|y| backdrop(rgba, width, r, y)).collect();
        for &i in old {
            rgba[i * 4 + 2] = 0;
            rgba[i * 4 + 3] = background[i / width - r.y0];
        }
    }
    for (i, b) in picture {
        let a = f32::from(rgba[i * 4 + 3]) + ramp.alpha_per_blue * f32::from(b);
        rgba[i * 4 + 2] = b;
        rgba[i * 4 + 3] = a.round().clamp(0.0, 255.0) as u8;
    }
    Ok(())
}

/// Erase the found picture and centre an already drawn icon in its box.
pub fn repaint(rgba: &mut [u8], width: usize, found: &Found, icon: &Icon) -> Result<(), String> {
    let stride = width.checked_mul(4).filter(|&n| n != 0).ok_or("invalid image width")?;
    let rect = found.rect;
    if rgba.len() % stride != 0
        || rect.x0 >= rect.x1 || rect.y0 >= rect.y1
        || rect.x1 > width || rect.y1 > rgba.len() / stride
        || found.pixels.is_empty()
        || found.pixels.windows(2).any(|p| p[0] >= p[1])
        || found.pixels.iter().any(|&i| {
            !(rect.x0..rect.x1).contains(&(i % width)) || !(rect.y0..rect.y1).contains(&(i / width))
        })
    {
        return Err("invalid picture bounds".into());
    }
    let ramp = Ramp::read(rgba, width, found);
    paint(rgba, width, rect, Some(found), icon, &ramp)
}

fn draw(wp: &Weapon, rect: Rect) -> Result<Icon, String> {
    let (icon, _) = weapon_glyph::draw::icon(wp, rect.width(), rect.height())
        .map_err(|e| format!("no picture can be drawn: {e}"))?;
    if icon.cover.iter().all(|&cover| cover == 0.0) {
        return Err(format!("no picture can be drawn from {}", wp.label));
    }
    Ok(icon)
}

/// Fit and paint a weapon into one decoded Halo 2 panel image. Returns the
/// size of the centred silhouette. A fully transparent layer needs a linked
/// panel to supply its position.
pub fn panel(rgba: &mut [u8], width: usize, height: usize, wp: &Weapon) -> Result<(usize, usize), String> {
    let layout = Layout::read(rgba, width, height)?;
    let rect = layout.rect().ok_or("a transparent icon layer needs a linked panel")?;
    let icon = draw(wp, rect)?;
    let ramp = layout.ramp(rgba, width);
    paint(rgba, width, rect, layout.found(), &icon, &ramp)?;
    Ok((icon.width, icon.height))
}

/// Paint layers or variants whose sequence and registration put them in
/// the same pixel coordinates. They share one silhouette and each keeps its
/// own ink ramp. A transparent layer borrows placement from the other
/// images. An error leaves every input image intact.
pub fn panel_linked(
    images: &mut [(usize, usize, Vec<u8>)],
    wp: &Weapon,
) -> Result<(usize, usize), String> {
    panel_with(images, |rect| draw(wp,rect))
}

pub(crate) fn panel_with(
    images:&mut [(usize,usize,Vec<u8>)],
    paint_icon:impl FnOnce(Rect)->Result<Icon,String>,
)->Result<(usize,usize),String> {
    let (width, height, _) = images.first().ok_or("no linked panel images")?;
    let mut layouts = Vec::new();
    for (i, (w, h, rgba)) in images.iter().enumerate() {
        if (w, h) != (width, height) {
            return Err(format!("image {i} has a different size from its linked panel"));
        }
        layouts.push(Layout::read(rgba, *w, *h));
    }
    for (i, (w, h, rgba)) in images.iter().enumerate() {
        if matches!(layouts[i], Ok(Layout::Baked(_) | Layout::Transparent)) {
            continue;
        }
        if let Some(part) = from_fade(rgba, *w, *h, &layouts, images) {
            layouts[i] = Ok(Layout::Baked(part));
        }
    }
    let layouts = layouts.into_iter().enumerate()
        .map(|(i, layout)| layout.map_err(|e| format!("image {i}: {e}")))
        .collect::<Result<Vec<_>, _>>()?;
    let mut rect = None;
    for layout in &layouts {
        if let Some(area) = layout.rect() {
            rect = Some(match rect {
                Some(shared) => area.intersect(shared).ok_or("linked panels have no common icon area")?,
                None => area,
            });
        }
    }
    let rect = rect.ok_or("no linked image has an icon area")?;
    let icon = paint_icon(rect)?;
    let mut painted = Vec::with_capacity(images.len());
    for (i, ((w, _, rgba), layout)) in images.iter().zip(layouts).enumerate() {
        let mut next = rgba.clone();
        let ramp = layout.ramp(rgba, *w);
        paint(&mut next, *w, rect, layout.found(), &icon, &ramp).map_err(|e| format!("image {i}: {e}"))?;
        painted.push(next);
    }
    for ((_, _, rgba), pixels) in images.iter_mut().zip(painted) {
        *rgba = pixels;
    }
    Ok((icon.width, icon.height))
}

/// Whole images drawn by the selected panel sequences. Include the
/// alternate frames of a sequence, which the game uses for flashing.
pub(crate) fn panel_images(
    bitmap: &Record,
    sequences: &BTreeSet<i64>,
    image_count: usize,
) -> Result<BTreeSet<usize>, String> {
    let rows = match bitmap.get("sequences") {
        Some(Val::Block(rows)) => rows.as_slice(),
        _ => &[],
    };
    let mut images = BTreeSet::new();
    for &sequence in sequences {
        let row = usize::try_from(sequence).ok().and_then(|i| rows.get(i));
        let (first, count) = match row {
            Some(row) => {
                if matches!(row.get("sprites"), Some(Val::Block(sprites)) if !sprites.is_empty()) {
                    return Err(format!("panel sequence {sequence} is a cropped sprite atlas"));
                }
                let first = int(row, "first_image").and_then(|i| usize::try_from(i).ok()).unwrap_or(0);
                let count = int(row, "image_count").and_then(|i| usize::try_from(i).ok()).unwrap_or(0);
                (first, count.max(1))
            }
            None => (0, 1),
        };
        let end = first.checked_add(count).filter(|&end| end <= image_count)
            .ok_or_else(|| format!("panel sequence {sequence} reads {count} images at {first} of {image_count}"))?;
        images.extend(first..end);
    }
    Ok(images)
}

/// Store an edited 2D image as lossless linear ARGB8888. Dimensions,
/// registration and sequence links stay in the donor records. Old mips
/// and cache handles are cleared with the old encoding.
pub fn rgba_lod(image: &mut Record, derived: &TagKey, rgba: &[u8]) -> Result<(RawRes, Vec<u8>), String> {
    let dim = |name| int(image, name).and_then(|n| u16::try_from(n).ok());
    let (w, h) = (dim("width").ok_or("invalid panel width")?, dim("height").ok_or("invalid panel height")?);
    if int(image, "kind") != Some(0) || pixel_count(rgba, usize::from(w), usize::from(h)).is_none() {
        return Err("invalid 2D panel image".into());
    }
    let pixels = argb8888_linear(w, h, rgba).map_err(|e| e.to_string())?;
    let len = u32::try_from(pixels.len()).map_err(|_| "panel LOD exceeds 4 GiB")?;
    let res = RawRes { origin: Origin::Local, len, hash: sha256(&pixels) };
    // These are the power-of-two, compressed, palettised, swizzled and linear bits.
    let flags = (int(image, "flags").ok_or("no panel image flags")? & !0x1f)
        | 0x10 | i64::from(w.is_power_of_two() && h.is_power_of_two());
    let mut updated = image.clone();
    for (field, value) in [
        ("format", i64::from(FORMAT_ARGB8888)),
        ("flags", flags),
        ("mip_count", 0),
        ("pixel_offset", 0),
        ("lod_0_size", i64::from(len)),
        ("lod_1_size", 0),
        ("lod_2_size", 0),
        ("cache_handle_0", -1),
        ("cache_handle_1", -1),
        ("cache_handle_2", -1),
        ("reduced_image_offset", 0),
        ("reduced_image_size", 0),
        ("reduced_image_format", 0),
        ("reduced_image_width", 0),
        ("reduced_image_height", 0),
        ("reduced_image_depth", 0),
    ] {
        put(&mut updated, field, value)?;
    }
    for (field, raw) in [
        ("lod_0", RawVal::Res(res.clone())),
        ("lod_1", RawVal::Word(u32::MAX)),
        ("lod_2", RawVal::Word(u32::MAX)),
    ] {
        updated.set(field, Val::Raw(raw)).map_err(|e| format!("{field}: {e}"))?;
    }
    updated.set("own_tag", Val::Datum(Target::Key(derived.clone()))).map_err(|e| format!("own_tag: {e}"))?;
    *image = updated;
    Ok((res, pixels))
}

/// A loose model as the drawer's weapon.
pub fn weapon_of(label: &str, model: &LooseModel) -> Weapon {
    Weapon {
        label: label.to_owned(),
        tris: model.tris.iter().map(|t| Tri { p: t.p, n: t.n, id: t.part }).collect(),
        markers: model.markers.clone(),
    }
}
