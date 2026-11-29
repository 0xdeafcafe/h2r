//! The campaign loading screen's draw `0x000289e0`, made in Rust
//! (docs/graphics/native-menus-overlay.md, "The loading screen in Rust").
//! The guest body never runs: while the loading byte `[0x004670cd]` is set,
//! [`draw`] reads the retail progress and clock, advances the animation in
//! guest state, and places one native overlay pass.
//!
//! | Guest | Rust |
//! |---|---|
//! | the progress or fade clock (`0x00028b1b`..`0x00028bab`) and the smoothing `0x000288e0` | [`progress`], [`Timers::fade_in`] |
//! | the sweep's start stamp `[0x004670dc]` and the rows' phase (`0x00028d30`) | [`Timers::sweep`], [`row_phase`] |
//! | the factors `[0x004b99dc]`, `[0x004b99e0]`, the slide and the fade-out alpha (`0x00028c0f`..`0x00028cf7`) | [`Look::new`] |
//! | the background and the sweep, `0x0002a8d0` | [`sprite`] items over [`sprite_words`] |
//! | the three rings, `0x00029b00` | [`ring`] items over [`ring_words`] |
//! | the wordmark, `0x0002a8d0` in its alpha form | [`wordmark`] with the moving sweep sampled inside the letters |
//! | the scrolling bands, `0x0002a2f0` | [`strip`] items over [`strip_words`] |
//! | the end (`0x00029002`..`0x00029060`) | [`finish`]: the state words zeroed |
//!
//! The bitmap quads use the overlay stage's pixel shader path. The background,
//! rings, sweep and bands reproduce the combiner words at `0x00484f68`,
//! `[0x0048503c]` and `[0x00485040]`. The
//! guest draws the background, the rings and the sweep into an offscreen
//! target and composites it with the fans at `0x00034420` (setups
//! `0x00029080`, `0x000296c0`, `0x00029370`); those fans are not ported:
//! the items draw straight over the frame. The wordmark samples the
//! light directly in its overlay material. A
//! bitmap the guest's screen record does not name, or one not loaded, is a
//! named gap ([`crate::gap`]): that draw is nothing.

use frame_scene::{
    ClipRect, Overlay, OverlayBlend, OverlayError, OverlayItem, OverlayMaterial, OverlayTexture, OverlayVertex, Program,
    Sampler,
};
use guest_layout::memory::{GuestMemory, MemFault};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use timeline::native::Ui;

/// The loading state's bytes: `+0` set by `0x00028980` and cleared by the
/// first draw, `+1` the clear-black byte ([`crate::view_setup::CLEAR_BLACK`]).
pub const STARTED: u32 = 0x0046_70cc;
pub const ACTIVE: u32 = crate::view_setup::CLEAR_BLACK;
/// A pointer to the load's progress float, or 0 (`0x00028980`'s ECX).
pub const PROGRESS: u32 = 0x0046_70d0;
/// The clock when the screen opened.
pub const START: u32 = 0x0046_70d8;
/// The fade's length in seconds when there is no progress float.
pub const DURATION: u32 = 0x0046_70e0;
/// The game clock (`0x00146630`): a flag byte, its tick scale at `+4`, the
/// tick count at `+8`.
pub const CLOCK: u32 = 0x0051_0c54;
/// The screen record: the bitmaps the draw names.
pub const SCREEN: u32 = 0x0048_5a80;
/// A pointer to the colour block; the tint is its floats at `+4`.
pub const TINT: u32 = 0x0046_86cc;
/// The bitmap datum table: 16-byte entries, the tag data at `+8`.
pub const BITMAPS: u32 = 0x004e_3b44;
/// The six words `0x00028950` zeroes at the end.
pub const STATE_WORDS: [u32; 6] =
    [0x0046_70cc, 0x0046_70d0, 0x0046_70d4, 0x0046_70d8, 0x0046_70dc, 0x0046_70e0];

/// The rasterizer block references consumed by `0x000289e0`.
pub const BACKGROUND: u32 = 0x1c;
pub const SWEEP: u32 = 0x24;
pub const RINGS: u32 = 0x2c;
pub const LOGO: u32 = 0x3c;
pub const STRIPS: u32 = 0x44;

pub const PSDEF_WORDS: usize = 60;
/// The UI's guest frame.
pub const CANVAS: [u32; 2] = scene_extract::ui::CANVAS;
const ADD: u32 = 0x8006;
const ONE: u32 = 1;
const INV_SRC_ALPHA: u32 = 0x303;
const DEST_COLOR: u32 = 0x306;
const ZERO: u32 = 0;

/// The rings' rows.
pub const ROWS: u32 = 3;
/// The bands' placement, one per image of the bands' bitmap: the offset
/// above the middle and the scroll speed (the table at `0x0002a34a`).
pub const BANDS: [(i32, f32); 5] = [(58, 0.01), (64, 0.03), (-19, 0.05), (-22, 0.08), (60, 0.02)];
/// The logo's vertical offset (`0x00028f71`).
pub const LOGO_OFFSET: i32 = -14;

/// What the timers need from the guest each frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inputs {
    /// The game clock, seconds (`0x00146630`).
    pub now: f32,
    /// The clock when the screen opened.
    pub start: f32,
    /// The load's progress float, when the loader named one.
    pub progress: Option<f32>,
    /// The fade's length when it did not.
    pub duration: f32,
}

/// The share through the screen, 0 to 1 (`0x00028b1b`): the progress
/// float's value clamped, else the time since the screen opened over the
/// fade's length, else 0.
pub fn progress(i: &Inputs) -> f32 {
    if let Some(p) = i.progress {
        return if p < 0.0 { 0.0 } else if p > 1.0 { 1.0 } else { p };
    }
    if i.duration > 0.0 {
        let elapsed = (i.now - i.start).max(0.0);
        let share = elapsed / i.duration;
        return if share < 0.0 { 0.0 } else if share > 1.0 { 1.0 } else { share };
    }
    0.0
}

/// Animation state corresponding to the guest's `[0x004b99a8]` and `[0x004670dc]`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Timers {
    /// The smoothed share (`[0x004b99a8]`).
    pub smooth: f32,
    /// The clock when the fade-in passed 0.15, 0 until then.
    pub sweep: f32,
}

impl Timers {
    /// `0x000288e0` with its offset (`[0x004b99a4]`, always 0) and the share
    /// `t`: the smoothed fade-in factor. The state keeps 92 parts in 100 of
    /// itself and takes 8 of the share; a share of 0.999 or more is 1.
    pub fn fade_in(&mut self, t: f32) -> f32 {
        let rise = if 0.0 > t { 0.0 } else { t };
        self.smooth = self.smooth * 0.92 + rise * 0.08;
        if t < 0.999 {
            self.smooth.clamp(0.0, 1.0)
        } else {
            1.0
        }
    }

    /// `0x00028bb7`..`0x00028be9`: the sweep starts at the first frame the
    /// factor is past 0.15, stamped with the clock.
    pub fn start_sweep(&mut self, fade: f32, now: f32) {
        if fade > 0.15 && self.sweep == 0.0 {
            self.sweep = now;
        }
    }
}

/// A row's animation phase `g` (`0x00028d30`): 0 before the sweep starts;
/// then the square of the time since over `d` until it is reached, and
/// beyond it one plus twice the overshoot over `d`. `d` is the time from
/// the screen's opening to the sweep's start, stretched by 1.1, and half a
/// second later for each row; a `d` not past 0 runs at twice the time.
pub fn row_phase(sweep: f32, start: f32, now: f32, row: u32) -> f32 {
    if sweep == 0.0 {
        return 0.0;
    }
    let e = if 0.0 > now - sweep { 0.0 } else { now - sweep };
    let d = (sweep - start) * 1.1 + row as f32 * 0.5;
    if d > 0.0 {
        if d >= e {
            let r = e / d;
            r * r
        } else {
            (e - d) / d * 2.0 + 1.0
        }
    } else {
        e * 2.0
    }
}

/// The factors one frame's draws share, from the fade-in factor `f`
/// (`0x00028c0f`..`0x00028cf7`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub fade: f32,
    /// What is left of the screen, `1 - f * f` from 0 to 1: the logo's,
    /// the bands' and the rings' alpha base.
    pub keep: f32,
    /// `[0x004b99e0]`: one minus 0.66 of the square of the hump
    /// `1 - (2 f - 1)^2`; the sweep adds blue for one minus this.
    pub blue: f32,
    /// `[0x004b99dc]`: `f^3 - 0.25`; the final combiner scales by one
    /// minus this.
    pub dim: f32,
    /// How far right the sweep's source window starts, `(1 - f) * 640`.
    pub slide: f32,
}

impl Look {
    pub fn new(f: f32) -> Look {
        let keep = 1.0 - f * f;
        let keep = if 0.0 > keep { 0.0 } else if keep > 1.0 { 1.0 } else { keep };
        let hump = 1.0 - (f * 2.0 - 1.0) * (f * 2.0 - 1.0);
        Look {
            fade: f,
            keep,
            blue: 1.0 - hump * hump * 0.66,
            dim: ((f as f64).powf(3.0) - 0.25) as f32,
            slide: (1.0 - f) * 640.0,
        }
    }
}

/// One ring (`0x00028e07`): a quad of the rings' bitmap, drawn by
/// `0x00029b00`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ring {
    /// The size over the image's: `0.72 / (1 - 0.7 f) / (1 + 2 row f)`.
    pub scale: f32,
    /// The first stage's angle, radians (`0x00029b00`'s fourth argument).
    pub angle0: f32,
    /// The second stage's angle (its eighth).
    pub angle1: f32,
    /// The constants' alphas: the first and second stage's.
    pub alpha: [f32; 2],
}

pub fn ring(row: u32, look: &Look, phase: f32) -> Ring {
    let i = row as f32;
    let f = look.fade;
    let scale = 0.72 / (1.0 - f * 0.7) / (i * f * 2.0 + 1.0);
    let turn = i + 1.0;
    Ring {
        scale,
        angle0: phase * 0.418_879_03 * turn * 1.1,
        angle1: phase * -0.628_318_55 * turn * 1.1,
        alpha: [look.keep * 0.203_921_57, look.keep * 0.266_666_67],
    }
}

/// A rotated quad's texture coordinates by corner (top left, top right,
/// bottom right, bottom left): the corner `(cx, cy)` of the unit square,
/// turned by `angle`, scaled by `k`, moved to `0..1`.
pub fn rotated_uv(angle: f32, k: f32) -> [[f32; 2]; 4] {
    let (s, c) = (angle.sin(), angle.cos());
    [(-1.0f32, -1.0f32), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(cx, cy)| {
        [((cx * c - cy * s) * k + 1.0) * 0.5, ((cx * s + cy * c) * k + 1.0) * 0.5]
    })
}

/// `0x00131fc0`: `v` times 255, rounded to nearest with ties to even, in
/// the top byte.
pub fn pack_alpha(v: f32) -> u32 {
    let n = (f64::from(v) * 255.0).round_ties_even() as i32 as u32;
    n << 24
}

/// `0x00131f40`: alpha and the colour packed ARGB, each channel times 255
/// rounded to nearest with ties to even and masked to a byte.
pub fn pack_argb(alpha: f32, rgb: [f32; 3]) -> u32 {
    let byte = |v: f32| ((f64::from(v) * 255.0).round_ties_even() as i32 as u32) & 0xff;
    byte(rgb[2]) | (byte(rgb[1]) << 8) | (byte(rgb[0]) << 16) | (byte(alpha) << 24)
}

fn clamp01(v: f32) -> f32 {
    if 0.0 > v {
        0.0
    } else if v > 1.0 {
        1.0
    } else {
        v
    }
}

/// The words `0x0002a8d0` writes for the background and the sweep
/// (`0x0002ac13`..`0x0002ad27`): stage 0 adds blue by one minus `blue` to
/// the texel, stage 1 tints it and takes the alpha, the final combiner
/// scales by one minus `dim`. `multiply` is the sweep's flag.
pub fn sprite_words(alpha: f32, tint: [f32; 3], multiply: bool, look: &Look) -> [u32; PSDEF_WORDS] {
    let mut w = [0u32; PSDEF_WORDS];
    w[53] = 0x0001_1002;
    w[54] = 1;
    w[10] = pack_alpha(clamp01(1.0 - look.blue));
    w[18] = 0xff;
    w[34] = 0x0820_0211;
    w[45] = if multiply { 0x800 } else { 0 };
    w[11] = pack_argb(alpha, tint);
    w[35] = 0x0801_1811;
    w[46] = 0xcd;
    w[43] = pack_alpha(clamp01(1.0 - look.dim));
    w[8] = if multiply { 0x0f11_0000 } else { 0x0f20_0000 };
    // The sprite's seventh flag is 0 in every call here.
    w[9] = 0x0c0d_1d00;
    w
}

/// The words of `0x0002a8d0`'s alpha form (`0x0002ad29`..`0x0002ad99`),
/// the logo's: the texel's alpha scaled by `alpha`.
pub fn logo_words(alpha: f32) -> [u32; PSDEF_WORDS] {
    let mut w = [0u32; PSDEF_WORDS];
    w[53] = 0x0001_1001;
    w[54] = 1;
    w[10] = pack_alpha(clamp01(alpha));
    w[0] = 0x1811_0000;
    w[26] = 0x80;
    w[8] = 0x0818_0000;
    w[9] = 0x1800;
    w
}

/// The rings' words (`0x00029d9c`..`0x00029eac`): two projected stages,
/// each stage's constant alpha its own.
pub fn ring_words(ring: &Ring) -> [u32; PSDEF_WORDS] {
    let mut w = [0u32; PSDEF_WORDS];
    w[54] = 0x21;
    w[53] = 0x0001_1002;
    w[10] = pack_alpha(clamp01(ring.alpha[0]));
    w[18] = pack_alpha(clamp01(ring.alpha[1]));
    w[34] = 0x0811_0912;
    w[45] = 0xc0;
    w[8] = 0x0c;
    w[9] = 0;
    w
}

/// The bands' words (`0x0002a4fe`..`0x0002a59d`).
pub fn strip_words(alpha: f32) -> [u32; PSDEF_WORDS] {
    let mut w = [0u32; PSDEF_WORDS];
    w[54] = 1;
    w[53] = 0x0001_1001;
    w[10] = pack_alpha(clamp01(alpha));
    w[34] = 0x0820_0000;
    w[45] = 0x80;
    w[0] = 0x1811_0000;
    w[26] = 0x0001_0080;
    w[8] = 0x0818_0000;
    w[9] = 0x1800;
    w
}

/// A bitmap tag's image sizes, as the draw reads them.
#[derive(Clone, Debug, PartialEq)]
pub struct Art {
    pub tag: u32,
    /// Width and height of each image, pixels.
    pub images: Vec<[f32; 2]>,
}

impl Art {
    /// Image `n`'s size, 1 by 1 when it has none (`0x0002a96b`).
    fn size(&self, n: usize) -> [f32; 2] {
        self.images.get(n).map_or([1.0, 1.0], |&[w, h]| [if 1.0 > w { 1.0 } else { w }, if 1.0 > h { 1.0 } else { h }])
    }

    fn texture(&self, image: u16) -> OverlayTexture {
        OverlayTexture::Bitmap { tag: self.tag, image }
    }
}

/// The five bitmaps the draw names; each may be missing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bitmaps {
    pub background: Option<Art>,
    pub rings: Option<Art>,
    pub sweep: Option<Art>,
    pub logo: Option<Art>,
    pub strips: Option<Art>,
}

/// The rectangles of a sprite (`0x0002ade2`..`0x0002ae5e`): `[left, right,
/// top, bottom]` of the source window in texels and of the destination in
/// canvas pixels. A sprite with no source takes the image's whole; with no
/// destination, the image's size centred, moved down by `offset`.
pub fn sprite_rects(size: [f32; 2], src: Option<[f32; 4]>, dest: Option<[f32; 4]>, offset: i32) -> ([f32; 4], [f32; 4]) {
    let [w, h] = size;
    let src = src.unwrap_or([0.0, w, 0.0, h]);
    let (hw, hh) = (w * 0.5, h * 0.5);
    let off = offset as f32;
    let dest = dest.unwrap_or([320.0 - hw, hw + 320.0, 240.0 - hh + off, off + hh + 240.0]);
    (src, dest)
}

/// One item of the pass: the guest's state at its fan.
struct Draw {
    words: [u32; PSDEF_WORDS],
    stages: [Option<OverlayTexture>; 4],
    corners: [[f32; 2]; 4],
    uv: [[[f32; 2]; 4]; 4],
    blend: (u32, u32),
    wrap: bool,
}

fn push(list: &mut Overlay, d: Draw) -> Result<(), OverlayError> {
    let texture = d.stages.iter().flatten().next().copied().unwrap_or(OverlayTexture::None);
    let material = OverlayMaterial {
        program: Program::Shader { tag: 0 },
        texture,
        sampler: Sampler { wrap: d.wrap, point: false },
        blend: OverlayBlend::On { source: d.blend.0, dest: d.blend.1, equation: ADD },
    };
    let corners = d.corners.map(|position| OverlayVertex { position, uv: [0.0; 2], color: [1.0; 4] });
    let n = list.push_quad(material, ClipRect::full(list.size), corners)?;
    let item = &mut list.items[n as usize];
    item.shader_words = Some(Box::new(d.words));
    item.shader_stages = d.stages;
    item.stage_uv = Some(Box::new(std::array::from_fn(|corner| std::array::from_fn(|stage| d.uv[stage][corner]))));
    item.color_write = OverlayItem::RGB_WRITE;
    Ok(())
}

/// The corners of a rectangle `[left, right, top, bottom]`: top left, top
/// right, bottom right, bottom left.
fn rect_corners([l, r, t, b]: [f32; 4]) -> [[f32; 2]; 4] {
    [[l, t], [r, t], [r, b], [l, b]]
}

/// The texture coordinates of source window `src` over an image `size`
/// (`0x0002ae65`: the reciprocal of the size times each edge).
fn window_uv(src: [f32; 4], size: [f32; 2]) -> [[f32; 2]; 4] {
    let (iw, ih) = (1.0 / size[0], 1.0 / size[1]);
    rect_corners([src[0] * iw, src[1] * iw, src[2] * ih, src[3] * ih])
}

/// A sprite (`0x0002a8d0`): the image drawn from `src` to `dest`.
fn sprite(
    list: &mut Overlay,
    art: &Art,
    src: Option<[f32; 4]>,
    dest: Option<[f32; 4]>,
    offset: i32,
    words: [u32; PSDEF_WORDS],
    blend: (u32, u32),
) -> Result<(), OverlayError> {
    let size = art.size(0);
    let (src, dest) = sprite_rects(size, src, dest, offset);
    let uv = window_uv(src, size);
    push(
        list,
        Draw {
            words,
            stages: [Some(art.texture(0)), None, None, None],
            corners: rect_corners(dest),
            uv: [uv; 4],
            blend,
            wrap: true,
        },
    )
}

/// The filled wordmark is image 0 at `screen + 0x3c`. The direct
/// overlay samples the sweep in canvas space and the lettering in local
/// UV space. Its alpha masks the light, including the holes in letters.
fn wordmark(list: &mut Overlay, art: &Art, sweep: Option<&Art>, slide: f32, opacity: f32) -> Result<(), OverlayError> {
    let Some(sweep) = sweep else {
        return sprite(list, art, None, None, LOGO_OFFSET, logo_words(opacity), (ONE, INV_SRC_ALPHA));
    };
    let size = art.size(0);
    let (src, dest) = sprite_rects(size, None, None, LOGO_OFFSET);
    let corners = rect_corners(dest);
    let width = sweep.size(0)[0];
    let light_uv = corners.map(|[x, _]| [(slide + x) / width, 0.5]);
    push(list, Draw {
        words: native_render::overlay::lit_bitmap_words((pack_alpha(opacity) >> 24) as u8),
        stages: [Some(art.texture(0)), Some(sweep.texture(0)), None, None],
        corners,
        uv: [window_uv(src, size), light_uv, [[0.0; 2]; 4], [[0.0; 2]; 4]],
        blend: (ONE, INV_SRC_ALPHA),
        wrap: false,
    })
}

/// A ring (`0x00029b00`): the rings' image 0 and image 1 over one quad
/// centred on the canvas, each turned by its own angle.
fn ring_item(list: &mut Overlay, art: &Art, r: &Ring) -> Result<(), OverlayError> {
    // The first image's size; 1 by 1 when the tag has none (`0x00029b45`).
    let [w, h] = art.images.first().copied().unwrap_or([1.0, 1.0]);
    let m = r.scale;
    let hw = m * w * 0.5;
    let hh = m * h * 0.5;
    let rect = [320.0 - hw, hw + 320.0, 240.0 - hh, hh + 240.0];
    // Both stages' scales are the ring's own over the larger of the two,
    // which are equal: 1.
    let k = if m > 0.0 { 1.0 } else { m };
    push(
        list,
        Draw {
            words: ring_words(r),
            stages: [Some(art.texture(0)), Some(art.texture(1)), None, None],
            corners: rect_corners(rect),
            uv: [rotated_uv(r.angle0, k), rotated_uv(r.angle1, k), [[0.0; 2]; 4], [[0.0; 2]; 4]],
            blend: (ONE, INV_SRC_ALPHA),
            wrap: false,
        },
    )
}

/// The band `n` (`0x0002a606`..`0x0002a88f`): the bands' image `n` across
/// the canvas at its height, scrolled by its speed times the clock.
pub fn strip(n: usize, art: &Art, now: f32) -> Option<([[f32; 2]; 4], [[f32; 2]; 4])> {
    let (x, speed) = *BANDS.get(n)?;
    let [w, h] = art.size(n);
    let h2 = h * 0.5;
    let y = 240.0 - (x as f32 - h2);
    let (top, bottom) = (y - h2, h2 + y);
    let u0 = 0.0 - speed * now;
    let u1 = 640.0 / w + u0;
    Some((
        rect_corners([0.0, 640.0, top, bottom]),
        [[u0, 0.0], [u1, 0.0], [u1, 1.0], [u0, 1.0]],
    ))
}

/// What one frame draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub look: Look,
    pub rings: [Ring; ROWS as usize],
    pub now: f32,
    pub tint: [f32; 3],
}

impl Frame {
    pub fn new(fade: f32, phases: [f32; ROWS as usize], now: f32, tint: [f32; 3]) -> Frame {
        let look = Look::new(fade);
        Frame { look, rings: std::array::from_fn(|row| ring(row as u32, &look, phases[row])), now, tint }
    }
}

/// The frame's pass, in the guest's call order: the background, the three
/// rings, the sweep, the logo and the bands (`0x000289e0`). A bitmap that
/// is not there leaves its draws out.
pub fn plan(frame: &Frame, art: &Bitmaps) -> Result<Overlay, OverlayError> {
    art_plan(frame, art, frame.look.slide, frame.look.keep)
}

fn art_plan(frame: &Frame, art: &Bitmaps, wordmark_slide: f32, wordmark_opacity: f32) -> Result<Overlay, OverlayError> {
    let mut list = Overlay::new(CANVAS);
    let look = &frame.look;
    let full = [0.0, 640.0, 0.0, 480.0];
    if let Some(a) = &art.background {
        sprite(&mut list, a, Some(full), Some(full), 0, sprite_words(1.0, frame.tint, false, look), (ONE, INV_SRC_ALPHA))?;
    }
    if let Some(a) = &art.rings
        && a.images.len() >= 2
    {
        for r in &frame.rings {
            ring_item(&mut list, a, r)?;
        }
    }
    if let Some(a) = &art.sweep {
        let slid = [look.slide, look.slide + 640.0, 0.0, 480.0];
        sprite(&mut list, a, Some(slid), Some(full), 0, sprite_words(1.0, frame.tint, true, look), (DEST_COLOR, ZERO))?;
    }
    if let Some(a) = &art.logo
        && wordmark_opacity > 0.0
    {
        wordmark(&mut list, a, art.sweep.as_ref(), wordmark_slide, wordmark_opacity)?;
    }
    if let Some(a) = &art.strips
        && look.keep > 0.0
    {
        for n in 0..BANDS.len().min(a.images.len()) {
            let Some((corners, uv)) = strip(n, a, frame.now) else { continue };
            push(
                &mut list,
                Draw {
                    words: strip_words(look.keep),
                    stages: [Some(a.texture(n as u16)), None, None, None],
                    corners,
                    uv: [uv; 4],
                    blend: (ONE, INV_SRC_ALPHA),
                    wrap: true,
                },
            )?;
        }
    }
    Ok(list)
}

/// The cache-copy loop has its own progress argument and no game clock
/// during a direct level boot. Use the same draw list with the copy's
/// elapsed time and the five bitmap records from the menu map. Its
/// localized level title sits below the logo and scrolling bands. The
/// copy callback `0x002233a0` draws the separate percentage.
pub fn copy_plan(
    art: &Bitmaps,
    title: &[u16],
    fonts: Option<&dyn scene_extract::ui::UiText>,
    inputs: Inputs,
    timers: &mut Timers,
    tint: [f32; 3],
) -> Result<Overlay, OverlayError> {
    let frame = advance(inputs, timers, tint);
    // A copy can wait at one percentage or finish before the resident
    // sets do. Keep the wordmark up to the handoff. Move the same light
    // ramp at the fastest ticker's UV rate while progress is stationary.
    let elapsed = (inputs.now - inputs.start).max(0.0);
    let slide = art.sweep.as_ref().map_or(frame.look.slide, |sweep| {
        (frame.look.slide - elapsed * sweep.size(0)[0] * BANDS[3].1).rem_euclid(CANVAS[0] as f32)
    });
    let mut list = art_plan(&frame, art, slide, 1.0)?;
    title_run(&mut list, title, fonts, 1.0)?;
    Ok(list)
}

fn title_run(
    list: &mut Overlay,
    title: &[u16],
    fonts: Option<&dyn scene_extract::ui::UiText>,
    alpha: f32,
) -> Result<(), OverlayError> {
    if !title.is_empty() {
        // Font 3 and centred justification are the progress callback's
        // selections at 0x22344e and 0x223430.
        const FONT: u16 = 3;
        let rect = [24.0, 308.0, 616.0, 404.0];
        let glyphs = fonts.and_then(|f| f.shape(FONT, title, rect, scene_extract::ui::Justify::Centre));
        match glyphs {
            Some(glyphs) if !glyphs.is_empty() => {
                list.push_text_run(OverlayMaterial::text(FONT), ClipRect::full(CANVAS), [1.0, 1.0, 1.0, alpha], &glyphs)?;
            }
            _ => {
                crate::gap::once("loading: the menu font could not lay out the campaign level title");
            }
        }
    }
    Ok(())
}

/// The loading counters, process-wide and cumulative: `render.scene` reads
/// these through [`counters`], since its counters are the bridge's own
/// sources and not the timeline columns `render.stats` reads (a count made
/// only through `Ui::count` lands in the frame's thread-local column).
static COUNTS: [AtomicU64; NAMES.len()] = [const { AtomicU64::new(0) }; NAMES.len()];
const NAMES: [&str; 10] = [
    "native_ui_loading_outside_frames",
    "native_ui_loading_loop_frames",
    "native_ui_loading_frames",
    "native_ui_loading_quads_placed",
    "native_ui_loading_skipped_inactive",
    "native_ui_loading_skipped_no_screen",
    "native_ui_loading_skipped_empty",
    "native_ui_loading_skipped_refused",
    "native_ui_loading_skipped_unplaced",
    "native_ui_overlay_loading_quads",
];

fn bump(slot: usize) {
    COUNTS[slot].fetch_add(1, Ordering::Relaxed);
}

/// Counts `ui` in the timeline's column and in [`counters`].
fn note(ui: Ui) {
    let slot = match ui {
        Ui::LoadingOutsideFrames => 0,
        Ui::LoadingFrames => 2,
        Ui::LoadingQuadsPlaced => 3,
        Ui::LoadingSkippedInactive => 4,
        Ui::LoadingSkippedNoScreen => 5,
        Ui::LoadingSkippedEmpty => 6,
        Ui::LoadingSkippedRefused => 7,
        Ui::LoadingSkippedUnplaced => 8,
        Ui::OverlayLoadingQuads => 9,
        _ => return ui.count(),
    };
    bump(slot);
    ui.count();
}

/// Count the overlay after its assets and draw list reach the frame.
pub fn note_placed(items: usize) {
    note(Ui::OverlayLoadingQuads);
    for _ in 0..items {
        note(Ui::LoadingQuadsPlaced);
    }
}

/// The outside view ran (`one_frame::menu::outside`): counted, said once.
pub fn note_outside() {
    once(&OUTSIDE_SAID, "loading: outside runs");
    note(Ui::LoadingOutsideFrames);
}

/// The frame loop view ran (`one_frame::menu::loop_view`, the map load's
/// frames): counted, said once.
pub fn note_loop() {
    once(&LOOP_SAID, "loading: loop view runs");
    bump(1);
}

/// Every loading counter, zero or not.
pub fn counters() -> impl Iterator<Item = (String, u64)> {
    NAMES.iter().zip(&COUNTS).map(|(k, v)| ((*k).to_owned(), v.load(Ordering::Relaxed)))
}

static OUTSIDE_SAID: AtomicBool = AtomicBool::new(false);
static LOOP_SAID: AtomicBool = AtomicBool::new(false);
static DRAW_SAID: AtomicBool = AtomicBool::new(false);

fn once(said: &AtomicBool, line: &str) {
    if !said.swap(true, Ordering::Relaxed) {
        eprintln!("{line}");
    }
}

const SMOOTH: u32 = 0x004b_99a8;
const SWEEP_START: u32 = 0x0046_70dc;
const LAST_FADE: u32 = 0x004b_99f8;
const DRAW_STATE: u32 = 0x004b_99b0;

/// `0x00146630`: the game clock in seconds, 0 with no clock running.
fn clock(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    let at = mem.u32(CLOCK)?;
    if at == 0 || mem.u8(at)? == 0 {
        return Ok(0.0);
    }
    Ok(mem.i32(at + 8)? as f32 * mem.f32(at + 4)?)
}

/// The loading screen's share through the load, 0 to 1, as the screen
/// reads it ([`progress`] over the state at [`START`], [`PROGRESS`] and
/// [`DURATION`]). 1 is the "100%" the screen shows; 0 with no screen open.
pub fn share(mem: &dyn GuestMemory) -> Result<f32, MemFault> {
    Ok(progress(&inputs(mem)?))
}

fn inputs(mem: &dyn GuestMemory) -> Result<Inputs, MemFault> {
    let pointer = mem.u32(PROGRESS)?;
    let progress_in = if pointer == 0 { None } else { Some(mem.f32(pointer)?) };
    Ok(Inputs {
        now: clock(mem)?,
        start: mem.f32(START)?,
        progress: progress_in,
        duration: mem.f32(DURATION)?,
    })
}

/// A bitmap tag's image sizes by its datum, `None` for no handle or a tag
/// not in the table (`0x00029b28`).
fn art(mem: &dyn GuestMemory, handle: u32) -> Result<Option<Art>, MemFault> {
    if handle == u32::MAX {
        return Ok(None);
    }
    let table = mem.u32(BITMAPS)?;
    if table == 0 {
        return Ok(None);
    }
    let entry = table.wrapping_add((handle & 0xffff) << 4);
    let data = mem.u32(entry.wrapping_add(8))?;
    if data == 0 {
        return Ok(None);
    }
    let count = mem.i32(data + 0x44)?;
    let base = mem.u32(data + 0x48)?;
    let mut images = Vec::new();
    if base != 0 {
        for n in 0..count.clamp(0, 16) as u32 {
            let at = base + n * 0x74;
            images.push([f32::from(mem.u16(at + 4)? as i16), f32::from(mem.u16(at + 6)? as i16)]);
        }
    }
    Ok((!images.is_empty()).then_some(Art { tag: handle, images }))
}

/// The end of the screen (`0x00029008`..`0x00029060`): the state words
/// zeroed, the screen no longer loading.
pub fn finish(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    for at in STATE_WORDS {
        mem.set_u32(at, 0)?;
    }
    // The final rep stosd at 0x2905e includes LAST_FADE.
    mem.write(DRAW_STATE, &[0; 0x13 * 4])
}

/// The gate read by the game view before placing its full-screen overlay.
pub fn active(mem: &dyn GuestMemory) -> Result<bool, MemFault> {
    Ok(mem.u8(ACTIVE)? != 0)
}

/// The return in AL from `0x000289e0`: an active load consumes the game
/// view, even while its rasterizer record is unavailable. Completing a
/// timed fade releases the view in the same frame.
pub fn draw(mem: &mut dyn GuestMemory) -> Result<bool, MemFault> {
    if !active(mem)? {
        note(Ui::LoadingSkippedInactive);
        return Ok(false);
    }
    once(&DRAW_SAID, "loading: draw active");
    note(Ui::LoadingFrames);
    let screen = mem.u32(SCREEN)?;
    if screen == 0 {
        note(Ui::LoadingSkippedNoScreen);
        crate::gap::once("loading: the screen record [0x00485a80] is not set");
    } else {
        draw_art(mem, screen)?;
        mem.set_u8(STARTED, 0)?;
    }
    if mem.u32(PROGRESS)? == 0 && mem.f32(LAST_FADE)? == 1.0 {
        finish(mem)?;
        return Ok(false);
    }
    Ok(true)
}

fn advance(i: Inputs, timers: &mut Timers, tint: [f32; 3]) -> Frame {
    let fade = timers.fade_in(progress(&i));
    timers.start_sweep(fade, i.now);
    let phases = std::array::from_fn(|row| row_phase(timers.sweep, i.start, i.now, row as u32));
    Frame::new(fade, phases, i.now, tint)
}

/// The rasterizer tint at `[[0x004686cc]+4]`, RGB.
pub fn tint(mem: &dyn GuestMemory) -> Result<[f32; 3], MemFault> {
    let rgb = mem.u32(TINT)?.wrapping_add(4);
    Ok([mem.f32(rgb)?, mem.f32(rgb + 4)?, mem.f32(rgb + 8)?])
}

fn draw_art(mem: &mut dyn GuestMemory, screen: u32) -> Result<(), MemFault> {
    // 0x28980 initializes these when the load starts. Reading them here
    // also preserves a sweep across a snapshot restore or a render handoff.
    let mut timers = Timers { smooth: mem.f32(SMOOTH)?, sweep: mem.f32(SWEEP_START)? };
    let frame = advance(inputs(mem)?, &mut timers, tint(mem)?);
    mem.set_f32(SMOOTH, timers.smooth)?;
    mem.set_f32(SWEEP_START, timers.sweep)?;
    mem.set_f32(LAST_FADE, frame.look.fade)?;
    let bitmaps = read_bitmaps(mem, screen)?;
    let plan = plan(&frame, &bitmaps).and_then(|mut list| {
        if frame.look.keep > 0.0
            && let Some(host) = super::host()
            && let Some(title) = host.loading_title(mem)
        {
            title_run(&mut list, &title, host.ui_text(mem).as_deref(), frame.look.keep)?;
        }
        Ok(list)
    });
    match plan {
        Ok(list) if !list.is_empty() => {
            let items = list.items.len();
            if super::screen_draw::try_place_part(mem, list, "loading screen") {
                note_placed(items);
            } else {
                note(Ui::LoadingSkippedUnplaced);
            }
        }
        Ok(_) => note(Ui::LoadingSkippedEmpty),
        Err(why) => {
            note(Ui::LoadingSkippedRefused);
            crate::gap::once(format_args!("loading: the overlay refused the pass: {why:?}"));
        }
    }
    Ok(())
}

fn read_bitmaps(mem: &dyn GuestMemory, screen: u32) -> Result<Bitmaps, MemFault> {
    let mut bitmaps = Bitmaps::default();
    for (slot, at, name) in [
        (&mut bitmaps.background, BACKGROUND, "background"),
        (&mut bitmaps.rings, RINGS, "rings"),
        (&mut bitmaps.sweep, SWEEP, "sweep"),
        (&mut bitmaps.logo, LOGO, "logo"),
        (&mut bitmaps.strips, STRIPS, "bands"),
    ] {
        let handle = mem.u32(screen + at)?;
        *slot = art(mem, handle)?;
        if slot.is_none() {
            crate::gap::once(format_args!("loading: the {name} bitmap {handle:#010x} is not loaded"));
        }
    }
    Ok(bitmaps)
}

#[cfg(test)]
mod tests;
