//! A foreign weapon's picture on a Halo 2 weapon panel, drawn from its
//! model (docs/dev/cross-game-data.md, "Weapon icons").
//!
//! # What retail's panel is
//!
//! Halo 2's weapon panel (`ui\hud\smg`) has no weapon-icon widget. Its
//! background widgets (`weapon_background_right`, `_left` and their `_out`
//! twins) draw `ui\hud\bitmaps\new_hud\backgrounds\smg_bkd`, 8 linear
//! `ARGB8888` images of 103 x 19 (4 sequences of 2): the panel frame, a
//! vertical gradient in green, and the weapon's picture baked in
//! the **blue** channel with its alpha raised, in a box of its own (the
//! SMG's is x 55..88, y 4..15, 34 x 12). Measured on the disc's maps
//! (`h2 bitmap`):
//!
//! | In the image | Frame image (0 to 3) | Picture-only image (4 to 7) |
//! |---|---|---|
//! | frame | blue 189, alpha 191..254 | none |
//! | picture, solid | blue up to 251, alpha 254 | blue up to 125, alpha about 177 |
//! | picture, cut lines | blue about half of the solid | the same |
//! | blue levels | 16 steps of about 15.7 | 16 steps of about 7.8 |
//! | alpha | 191 + blue / 4 (the panel's own 191 under the picture) | linear in blue |
//! | background of the box | blue 0, alpha of the panel beside it | blue 0, alpha 0 |
//!
//! So the picture of a weapon of another game is drawn by painting a
//! silhouette of its own model ([`weapon_glyph::draw::icon`]) into the
//! donor's box, in the donor's encoding.
//!
//! # The data rule
//!
//! Nothing here names a weapon or a tag path. [`find`] reads the donor's
//! own image:
//!
//! 1. the frame colour is the blue of the top row's middle pixel (0 when
//!    that row has none);
//! 2. the picture is the pixels whose blue is above 0 and not the frame's,
//!    grouped into 8-connected parts, leaving out every part that comes
//!    within [`EDGE`] pixels of the image's border (the frame's anti-aliased
//!    corner cuts);
//! 3. its box is the bounding box of the rest.
//!
//! [`repaint`] erases those pixels (blue 0, the alpha of the pixel left of
//! the box on the same row), then paints the silhouette centred in the box:
//! solid where the model is, [`CUT_DEPTH`] less where it has a seam or
//! crease, quantised to the levels the donor's picture uses, with the alpha
//! the donor's own picture has at that blue (a least-squares line through
//! its pixels). Green and red are left as they are.
use tags::model_loose::LooseModel;
use weapon_glyph::draw::{Icon, Tri, Weapon};

/// A part of the picture within this many pixels of the image's border is
/// the frame's.
pub const EDGE: usize = 3;
/// How much darker (as a share of the solid) a seam or crease is: retail's
/// cut lines are blue `0x7e` against `0xfb`.
pub const CUT_DEPTH: f32 = 0.5;

/// A box of pixels, `x1` and `y1` exclusive.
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
}

/// The picture found in an image.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub rect: Rect,
    /// The pixels' indices (`y * width + x`).
    pub pixels: Vec<usize>,
    /// The frame's blue.
    pub frame: u8,
}

/// The picture of `rgba` (`width` x `height`, R, G, B, A): the data rule in
/// the module docs. `None` when the image has none.
pub fn find(rgba: &[u8], width: usize, height: usize) -> Option<Found> {
    if width == 0 || height == 0 || rgba.len() != width * height * 4 {
        return None;
    }
    let blue = |i: usize| rgba[i * 4 + 2];
    let frame = blue(width / 2);
    let lit: Vec<bool> = (0..width * height).map(|i| blue(i) > 0 && blue(i) != frame).collect();
    let mut seen = vec![false; width * height];
    let mut pixels = Vec::new();
    for start in 0..width * height {
        if !lit[start] || seen[start] {
            continue;
        }
        let mut part = vec![start];
        seen[start] = true;
        let mut at = 0;
        let mut touches = false;
        while at < part.len() {
            let i = part[at];
            at += 1;
            let (x, y) = (i % width, i / width);
            touches |= x < EDGE || y < EDGE || x + EDGE >= width || y + EDGE >= height;
            for dy in -1i32..=1 {
                for dx in -1i32..=1 {
                    let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                    if nx < 0 || ny < 0 || nx >= width as i32 || ny >= height as i32 {
                        continue;
                    }
                    let j = ny as usize * width + nx as usize;
                    if lit[j] && !seen[j] {
                        seen[j] = true;
                        part.push(j);
                    }
                }
            }
        }
        if !touches {
            pixels.extend(part);
        }
    }
    if pixels.is_empty() {
        return None;
    }
    pixels.sort_unstable();
    let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0, 0);
    for &i in &pixels {
        let (x, y) = (i % width, i / width);
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x + 1);
        y1 = y1.max(y + 1);
    }
    Some(Found { rect: Rect { x0, y0, x1, y1 }, pixels, frame })
}

/// The blue levels the donor's picture uses (sorted, with 0) and the line
/// `alpha = a0 + a1 * blue` through its pixels.
fn encoding(rgba: &[u8], found: &Found) -> (Vec<u8>, f32, f32) {
    let mut levels: Vec<u8> = found.pixels.iter().map(|&i| rgba[i * 4 + 2]).collect();
    levels.push(0);
    levels.sort_unstable();
    levels.dedup();
    let n = found.pixels.len() as f32;
    let (mut sb, mut sa, mut sbb, mut sba) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for &i in &found.pixels {
        let (b, a) = (f32::from(rgba[i * 4 + 2]), f32::from(rgba[i * 4 + 3]));
        sb += b;
        sa += a;
        sbb += b * b;
        sba += b * a;
    }
    let var = sbb - sb * sb / n;
    let a1 = if var > 1e-3 { (sba - sb * sa / n) / var } else { 0.0 };
    let a0 = sa / n - a1 * sb / n;
    (levels, a0, a1)
}

/// The nearest of `levels` to `v`.
fn nearest(levels: &[u8], v: f32) -> u8 {
    levels
        .iter()
        .copied()
        .min_by(|&a, &b| (f32::from(a) - v).abs().total_cmp(&(f32::from(b) - v).abs()))
        .unwrap_or(0)
}

/// Erase `found`'s picture from `rgba` and paint `icon` in its place
/// (module docs). `icon` is centred in the box; it must fit it.
pub fn repaint(rgba: &mut [u8], width: usize, found: &Found, icon: &Icon) -> Result<(), String> {
    let r = found.rect;
    if icon.width > r.width() || icon.height > r.height() {
        return Err(format!(
            "an icon of {}x{} does not fit the box of {}x{}",
            icon.width,
            icon.height,
            r.width(),
            r.height()
        ));
    }
    let (levels, a0, a1) = encoding(rgba, found);
    let top = f32::from(*levels.last().unwrap_or(&0));
    for &i in &found.pixels {
        let y = i / width;
        let beside = if r.x0 > 0 { rgba[(y * width + r.x0 - 1) * 4 + 3] } else { 0 };
        rgba[i * 4 + 2] = 0;
        rgba[i * 4 + 3] = beside;
    }
    let (ox, oy) = (r.x0 + (r.width() - icon.width) / 2, r.y0 + (r.height() - icon.height) / 2);
    for y in 0..icon.height {
        for x in 0..icon.width {
            let k = y * icon.width + x;
            let shade = (icon.cover[k] * (1.0 - CUT_DEPTH * icon.cut[k])).clamp(0.0, 1.0);
            let level = nearest(&levels, shade * top);
            if level == 0 {
                continue;
            }
            let i = (oy + y) * width + ox + x;
            rgba[i * 4 + 2] = level;
            rgba[i * 4 + 3] = (a0 + a1 * f32::from(level)).round().clamp(0.0, 255.0) as u8;
        }
    }
    Ok(())
}

/// A loose model as the drawer's weapon.
pub fn weapon_of(label: &str, model: &LooseModel) -> Weapon {
    Weapon {
        label: label.to_owned(),
        tris: model.tris.iter().map(|t| Tri { p: t.p, n: t.n, id: t.part }).collect(),
        markers: model.markers.clone(),
    }
}
