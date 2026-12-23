//! Game-thread loading screen (scene call `0x2bd0f`). The screen record
//! supplies five bitmap datums. The first five draws build target 1. Four
//! full-screen fans composite the back buffer and the frame history around the
//! wordmark and band draws (docs/engine/native-render/ui/native-menus-overlay.md).
//! All animation reads the loading widget's progress and game clock.

mod bitmap_draw;
mod composite;
pub mod host;
pub mod screen;

use bitmap_draw::{bands, ring_item, sprite};
pub use bitmap_draw::{rotated_uv, strip};
pub use composite::BACK_BUFFER;
use frame_scene::{
    ClipRect, Overlay, OverlayBlend, OverlayError, OverlayItem, OverlayMaterial, OverlayTexture, OverlayVertex, Program,
    Sampler,
};
use guest_layout::memory::{GuestMemory, MemFault};
use sim_tags::generated::layout::{Bitm, BitmImages};
pub use crate::loading_share::{CLOCK, DURATION, Inputs, PROGRESS, START, clock, inputs, progress, share};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use timeline::native::Ui;

/// The loading state's bytes: `+0` set by `0x00028980` and cleared by the
/// first draw, `+1` the clear-black byte ([`crate::view_setup::CLEAR_BLACK`]).
pub const STARTED: u32 = 0x0046_70cc;
pub const ACTIVE: u32 = crate::view_setup::CLEAR_BLACK;
/// The screen record: the bitmaps the draw names.
pub const SCREEN: u32 = 0x0048_5a80;
/// A pointer to the colour block; the tint is its floats at `+4`.
pub const TINT: u32 = 0x0046_86cc;
/// The bitmap datum table: 16-byte entries, the tag data at `+8`.
pub use guest_layout::tags::TAG_ENTRIES_GLOBAL as BITMAPS;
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

/// The draw's placement values, as the package's loading screen gives them
/// (`content/ui/primitives/loading.yaml`, [`screen::layout`]); retail's are
/// [`Layout::retail`].
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub logo_offset: i32,
    /// Each band's offset above the middle and its scroll speed.
    pub bands: Vec<(i32, f32)>,
}

impl Layout {
    pub fn retail() -> Layout {
        Layout { logo_offset: LOGO_OFFSET, bands: BANDS.to_vec() }
    }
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
    /// `0x000288e0` with the widget's offset (`[0x004b99a4]`) and the share
    /// `t`: the smoothed fade-in factor. The state keeps 92 parts in 100 of
    /// itself and takes 8 of the share; a share of 0.999 or more is 1.
    pub fn fade_in(&mut self, t: f32, offset: f32) -> f32 {
        let delta = t - offset;
        let rise = if delta < 0.0 { 0.0 } else { delta };
        self.smooth = self.smooth * 0.92 + rise * (1.0 - 0.92f32);
        if t >= 0.999 {
            1.0
        } else {
            (self.smooth + offset).clamp(0.0, 1.0)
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
            let r = f64::from(e) / f64::from(d);
            (r * r) as f32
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
    let scale = f32::from_bits(0x3f38_51eb) / (1.0 - f * 0.7) / (i * f * 2.0 + 1.0);
    let turn = i + 1.0;
    Ring {
        scale,
        angle0: phase * 0.418_879_03 * turn * 1.1,
        angle1: phase * -0.628_318_55 * turn * 1.1,
        alpha: [look.keep * 0.203_921_57, look.keep * 0.266_666_67],
    }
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
    w[45] = 0xc00;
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
    let corners = std::array::from_fn(|corner| OverlayVertex {
        position: d.corners[corner],
        uv: d.uv[0][corner],
        color: [1.0; 4],
    });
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

/// Bitmap draws either side of the first two full-screen fans in `0x289e0`.
#[cfg(test)]
fn bitmap_passes(frame: &Frame, art: &Bitmaps) -> Result<(Overlay, Overlay), OverlayError> {
    bitmap_passes_with(frame, art, &Layout::retail())
}

fn bitmap_passes_with(frame: &Frame, art: &Bitmaps, layout: &Layout) -> Result<(Overlay, Overlay), OverlayError> {
    let mut background = Overlay::new(CANVAS);
    let mut foreground = Overlay::new(CANVAS);
    let look = &frame.look;
    let full = [0.0, 640.0, 0.0, 480.0];
    if let Some(a) = &art.background {
        sprite(&mut background, a, Some(full), Some(full), 0, sprite_words(1.0, frame.tint, false, look), (ONE, INV_SRC_ALPHA))?;
    }
    if let Some(a) = &art.rings {
        for r in &frame.rings {
            ring_item(&mut background, a, r)?;
        }
    }
    if let Some(a) = &art.sweep {
        let slid = [look.slide, look.slide + 640.0, 0.0, 480.0];
        sprite(&mut background, a, Some(slid), Some(full), 0, sprite_words(1.0, frame.tint, true, look), (DEST_COLOR, ZERO))?;
    }
    if let Some(a) = &art.logo
        && look.keep > 0.0
    {
        sprite(&mut foreground, a, None, None, layout.logo_offset, logo_words(look.keep), (ONE, INV_SRC_ALPHA))?;
    }
    if let Some(a) = &art.strips {
        bands(&mut foreground, a, frame.now, look.keep, &layout.bands)?;
    }
    Ok((background, foreground))
}

/// The retail draw order, including the target changes and all four composite fans.
/// The view rectangle is in left, right, top, bottom order (`0x34420`).
pub fn plan(frame: &Frame, art: &Bitmaps, first_frame: bool, rect: [f32; 4]) -> Result<Overlay, OverlayError> {
    plan_with(frame, art, first_frame, rect, &Layout::retail())
}

/// [`plan`] with the package's placement values: the loading screen's
/// `loading.composite` effect ([`screen`]).
pub fn plan_with(frame: &Frame, art: &Bitmaps, first_frame: bool, rect: [f32; 4], layout: &Layout) -> Result<Overlay, OverlayError> {
    let (background, foreground) = bitmap_passes_with(frame, art, layout)?;
    composite::plan(background, foreground, first_frame, frame.tint, rect)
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

/// The movie wrapper's words at a loading frame, for the one-shot
/// `loading: first frame` line: the intro-pending byte `0x547f28` (set at
/// boot, cleared by the boot intro `0x12bf90` or the loading loop
/// `0x163890` when it starts the movie), the wrapper-initialised byte
/// `0x4e9188` (the movie start `0x156090` refuses while it is clear), the
/// handle `0x4e9194` (non-zero once our player opened a movie) and the
/// start flags `0x4e9190`. `which` names the view that ran.
pub fn first_frame_line(mem: &dyn GuestMemory, which: &str) -> String {
    let pending = mem.u8(INTRO_PENDING).ok();
    let active = mem.u8(MOVIE_WRAPPER).ok();
    let handle = mem.u32(MOVIE_HANDLE).ok();
    let flags = mem.u32(MOVIE_FLAGS).ok();
    let live = handle.is_some_and(|h| h != 0) && active.is_some_and(|a| a != 0);
    let verdict = match (live, active, pending) {
        (true, _, _) => "intro movie live in our player: the loading frames draw it",
        (_, Some(0), _) => "movie wrapper not initialised: every movie start is refused",
        (_, _, Some(0)) => "no intro pending and no movie: the boot intro did not start one",
        _ => "intro pending, no movie yet: the loading loop starts it",
    };
    format!(
        "loading: first frame ({which}): intro_pending={pending:?} wrapper_init={active:?} \
         movie_handle={} movie_flags={} movie_live={live}: {verdict}",
        hex(handle),
        hex(flags),
    )
}

/// `Some(0x..)` or `None`, on one line (`{:#x?}` would spread it over several).
fn hex(v: Option<u32>) -> String {
    v.map_or_else(|| "None".to_owned(), |v| format!("{v:#x}"))
}

/// Say [`first_frame_line`] once, at the first loading frame of either view.
pub fn say_first_frame(mem: &dyn GuestMemory, which: &str) {
    if !FIRST_SAID.swap(true, Ordering::Relaxed) {
        logging::debug!(target: "loading", "{}", first_frame_line(mem, which));
    }
}

const INTRO_PENDING: u32 = 0x0054_7f28;
const MOVIE_WRAPPER: u32 = 0x004e_9188;
const MOVIE_FLAGS: u32 = 0x004e_9190;
const MOVIE_HANDLE: u32 = 0x004e_9194;
static FIRST_SAID: AtomicBool = AtomicBool::new(false);

/// Every loading counter, zero or not.
pub fn counters() -> impl Iterator<Item = (String, u64)> {
    NAMES.iter().zip(&COUNTS).map(|(k, v)| ((*k).to_owned(), v.load(Ordering::Relaxed)))
}

static OUTSIDE_SAID: AtomicBool = AtomicBool::new(false);
static LOOP_SAID: AtomicBool = AtomicBool::new(false);
static DRAW_SAID: AtomicBool = AtomicBool::new(false);

fn once(said: &AtomicBool, line: &str) {
    if !said.swap(true, Ordering::Relaxed) {
        logging::debug!(target: "loading", "{line}");
    }
}

const SMOOTH: u32 = 0x004b_99a8;
const SWEEP_START: u32 = 0x0046_70dc;
const LAST_FADE: u32 = 0x004b_99f8;
const DRAW_STATE: u32 = 0x004b_99b0;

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
    let data = mem.u32(guest_layout::tags::entry_layout::data_field(table, handle))?;
    if data == 0 {
        return Ok(None);
    }
    let bitmap = Bitm::at(data);
    let count = mem.i32(bitmap.addr_of(Bitm::IMAGES_COUNT))?;
    let base = mem.u32(bitmap.addr_of(Bitm::IMAGES))?;
    let mut images = Vec::new();
    if base != 0 {
        for n in 0..count.clamp(0, 16) as u32 {
            let image = BitmImages::at(base.wrapping_add(n * BitmImages::SIZE));
            images.push([
                f32::from(mem.u16(image.addr_of(BitmImages::WIDTH))? as i16),
                f32::from(mem.u16(image.addr_of(BitmImages::HEIGHT))? as i16),
            ]);
        }
    }
    Ok((!images.is_empty()).then_some(Art { tag: handle, images }))
}

/// The end of the screen (`0x00029008`..`0x00029060`): the state words
/// zeroed, the screen no longer loading.
pub fn finish(mem: &mut dyn GuestMemory) -> Result<(), MemFault> {
    host::forget();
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
    draw_in(mem, None)
}

/// A nested scene receives the camera rectangle built by 0x2c560. The
/// caller keeps the parent context installed while its UI walk is active.
pub(crate) fn draw_side(mem: &mut dyn GuestMemory, viewport: [i16; 4]) -> bool {
    let [top, left, bottom, right] = viewport;
    draw_in(mem, Some([left, right, top, bottom].map(f32::from))).unwrap_or_else(|why| {
        crate::gap::once(format_args!("loading: model viewport state did not read: {why:?}"));
        true
    })
}

fn draw_in(mem: &mut dyn GuestMemory, rect: Option<[f32; 4]>) -> Result<bool, MemFault> {
    let was_active = active(mem)?;
    if !was_active {
        note(Ui::LoadingSkippedInactive);
    } else {
        draw_active(mem, rect)?;
    }
    if mem.u32(PROGRESS)? == 0 && mem.f32(LAST_FADE)? == 1.0 {
        finish(mem)?;
        return Ok(false);
    }
    Ok(was_active)
}

fn draw_active(mem: &mut dyn GuestMemory, rect: Option<[f32; 4]>) -> Result<(), MemFault> {
    once(&DRAW_SAID, "loading: draw active");
    note(Ui::LoadingFrames);
    let screen = mem.u32(SCREEN)?;
    if screen == 0 {
        note(Ui::LoadingSkippedNoScreen);
        crate::gap::once("loading: the screen record [0x00485a80] is not set");
    } else {
        draw_art(mem, screen, rect)?;
        mem.set_u8(STARTED, 0)?;
    }
    Ok(())
}

fn draw_art(mem: &mut dyn GuestMemory, screen: u32, rect: Option<[f32; 4]>) -> Result<(), MemFault> {
    // 0x28980 initializes these when the load starts. Reading them here
    // also preserves a sweep across a snapshot restore or a render handoff.
    let mut timers = Timers { smooth: mem.f32(SMOOTH)?, sweep: mem.f32(SWEEP_START)? };
    let i = inputs(mem)?;
    let share = progress(&i);
    // The host's progress reads the share (display only, `crate::load_progress`).
    crate::load_progress::guest_share(share);
    let fade = timers.fade_in(share, mem.f32(SMOOTH - 4)?);
    timers.start_sweep(fade, i.now);
    mem.set_f32(SMOOTH, timers.smooth)?;
    mem.set_f32(SWEEP_START, timers.sweep)?;
    mem.set_f32(LAST_FADE, fade)?;

    let tint = mem.u32(TINT)?;
    if tint == 0 {
        crate::gap::once("loading: the rasterizer tint is unavailable");
        return Ok(());
    }
    let Ok(rgb) = mem.vec3(tint.wrapping_add(4)) else {
        crate::gap::once("loading: the rasterizer tint is unreadable");
        return Ok(());
    };
    let phases = std::array::from_fn(|row| row_phase(timers.sweep, i.start, i.now, row as u32));
    let frame = Frame::new(fade, phases, i.now, rgb);
    let first_frame = mem.u8(STARTED)? != 0;
    write_draw_state(mem, &frame, first_frame)?;
    let bitmaps = read_bitmaps(mem, screen);
    let rect = match rect {
        Some(widget) => widget,
        None => engine::planar_fog::fan_rect(mem)?.map(f32::from_bits),
    };
    // The package's loading screen, through the UI primitives: the doc
    // places the composite and gives its placement values.
    let Some(package) = screen::screen() else {
        note(Ui::LoadingSkippedEmpty);
        return Ok(());
    };
    // What the host redraws the screen from while the guest is away.
    host::keep(host::Kept {
        bitmaps: bitmaps.clone(),
        tint: rgb,
        rect,
        timers,
        offset: mem.f32(SMOOTH - 4)?,
        fade,
        start: i.start,
        clock: i.now,
        share,
        step: host::STEP_DEFAULT,
        at: timeline::host_clock::Instant::now(),
    });
    let plan = screen::draw(package, &frame, &bitmaps, first_frame, rect);
    match plan {
        Ok(list) if !list.is_empty() => {
            let items = list.items.iter().chain(list.offscreens.iter().flat_map(|off| &off.items.items))
                .filter(|item| item.kind == frame_scene::OverlayKind::Quad).count();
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

/// State left by the first-frame setup and the last fan for other render producers.
fn write_draw_state(mem: &mut dyn GuestMemory, frame: &Frame, first_frame: bool) -> Result<(), MemFault> {
    mem.set_u8(DRAW_STATE, 1)?;
    mem.set_u8(DRAW_STATE + 1, 0)?;
    for (n, v) in frame.tint.into_iter().chain([0.7, 0.7, 0.7, 0.05, 0.05, 0.0, 0.0, frame.look.dim, frame.look.blue]).enumerate() {
        mem.set_f32(DRAW_STATE + 4 + n as u32 * 4, v)?;
    }
    if first_frame {
        mem.set_u32(DRAW_STATE + 0x34, 1)?;
        mem.set_u32(DRAW_STATE + 0x38, 3)?;
    }
    mem.set_f32(DRAW_STATE + 0x3c, 2.0)?;
    mem.set_u8(DRAW_STATE + 0x40, 1)?;
    mem.set_u8(DRAW_STATE + 0x41, 0)?;
    let target = mem.u32(DRAW_STATE + 0x34)?;
    mem.set_u32(DRAW_STATE + 0x44, target)?;
    // 0x34420 resets the shader draw cache at entry. Its last setup
    // (0x2938d) publishes clip-far as the vertex callback depth.
    mem.set_u8(engine::render_loop::layer::DRAW_FLAG, 1)?;
    crate::frame_step::layer::clear_cache(mem)?;
    engine::planar_fog::gate_writes(mem)?;
    for (index, word) in composite::blur_words().into_iter().enumerate() {
        mem.set_u32(super::fade::PSDEF + 4 * index as u32, word)?;
    }
    Ok(())
}

fn read_bitmaps(mem: &dyn GuestMemory, screen: u32) -> Bitmaps {
    let mut bitmaps = Bitmaps::default();
    for (slot, at, name) in [
        (&mut bitmaps.background, BACKGROUND, "background"),
        (&mut bitmaps.rings, RINGS, "rings"),
        (&mut bitmaps.sweep, SWEEP, "sweep"),
        (&mut bitmaps.logo, LOGO, "logo"),
        (&mut bitmaps.strips, STRIPS, "bands"),
    ] {
        match mem.u32(screen.wrapping_add(at)).and_then(|handle| art(mem, handle)) {
            Ok(Some(bitmap)) => *slot = Some(bitmap),
            Ok(None) => { crate::gap::once(format_args!("loading: the {name} bitmap is not loaded")); }
            Err(_) => { crate::gap::once(format_args!("loading: the {name} bitmap record is unreadable")); }
        }
    }
    bitmaps
}

#[cfg(test)]
mod tests;
