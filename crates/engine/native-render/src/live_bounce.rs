//! The live light on the GPU (docs/engine/native-render/lighting/live-bounce.md,
//! "The live sun's bounce", and dynamic-live-gi.md, "Bright Dynamic"):
//! under Lighting Evolved the bundle's first sun's bounce follows the live
//! sun (`sun_live`, which `render.sun`, `sun.*`, Studio's Sun strip and
//! scripts write) over the baked `ambient`; under Lighting Dynamic every
//! texel's light is solved live from the sun, the sky, the placed lights,
//! the glow and the fill, with no baked `ambient`. Nothing is re-baked.
//!
//! [`LiveBounce`] holds a BSP's `.h2lb` on the GPU and one live `ambient`
//! texture per page, which both of the bundle's groups bind in place of
//! the baked one ([`crate::program::ProgramSet::install_bundle`]). The
//! view's sun frame ([`crate::gpu::GpuWorld::sun_frame`]) plans one
//! frame's work ([`LiveBounce::plan`], once a frame whatever the views)
//! and records it before the cascades ([`LiveBounce::record`]):
//!
//! | Step | Where |
//! |---|---|
//! | The order, the same as the CPU reference's | `level_packs::live_bounce::Schedule` |
//! | The sun's depth map of the static world, when the sun moved | [`crate::sun_world::SunDepth::record_faces`] |
//! | Relight, bounce, keep, meter, receive | `live_bounce.wgsl` |
//! | Each received page's words into its live `ambient` | a buffer-to-texture copy |
//!
//! [`mode`] picks what the pages hold from the Lighting value the walk
//! draws ([`note_lighting`]) and the `gi.*` params: outside Dynamic,
//! `gi.bounce` 0 puts the bundle's `ambient` back; `gi.bounce.view` 1
//! draws the sun's bounce alone. Under Dynamic it is [`Mode::Live`] (or the
//! bounce alone, for the view): no param draws a baked ambient under it.
//!
//! Under Dynamic the relight also takes the frame's attached lights
//! ([`attached`]: four, each through its own depth cube), and each plan
//! notes the solve's sun colour, sky fill and whole-level sun map for the
//! volumetrics ([`crate::volumes::note_live_sun`]).
//!
//! Under Dynamic's live light the passes also read the atmosphere
//! (dynamic-live-gi.md, "Sky light": [`crate::atmosphere::shape`], the
//! sky's SH through each texel's bent cone and the sun's `k'`) and the
//! cloud shadow map ([`crate::cloud_shadow`]); the placed lights take their
//! live colour and state ([`set_lamps_live`]); a converged capture runs a
//! full burst first ([`request_converged`]); and the received pages are
//! read back for the objects' light ([`live_ambient_at`]).
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

use level_packs::live_bounce::{self as file, Knobs, Mode, Schedule, Stage, Work};

use crate::sun_world::SunGeometry;

pub mod attached;
#[cfg(test)]
mod gpu_tests;

/// The sun map's edge in texels.
pub const MAP_EDGE: u32 = 2048;
/// The roof map's edge in texels: the static world's depth from straight
/// above, drawn once a BSP, read by the froxel grid's sky fill
/// (`volumes::LiveSun::roof`).
pub const ROOF_EDGE: u32 = 1024;
/// Straight up: the roof map is drawn towards it.
pub const ZENITH: [f32; 3] = [0.0, 0.0, 1.0];
/// The sun map's format.
const MAP_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Words a row of a page's output is padded to: 256 bytes, the copy's
/// row alignment.
const ROW_WORDS: u32 = 64;
/// The 1D passes' workgroup.
const GROUP: u32 = 64;
/// The meter's workgroup (`METER_GROUP` in `live_bounce.wgsl`).
const METER_GROUP: u32 = 256;
/// The receive pass's workgroup edge.
const TILE: u32 = 8;
/// The params block's bytes (`Params` in `live_bounce.wgsl`).
const PARAMS_BYTES: u64 = 400;
/// Where `live_bounce.wgsl`'s group binds the cloud shadow map and its
/// block ([`crate::cloud_shadow::wgsl`]), after the attached lights' 10-12.
const CLOUD_BINDING: u32 = 13;
/// Frames a readback of the received pages waits before it maps.
const MAP_AFTER_FRAMES: u32 = 3;
/// Working frames between two readbacks of the received pages.
const READBACK_EVERY: u32 = 8;
/// A page block's bytes (`Page`).
const PAGE_BYTES: u64 = 64;

const WGSL: &str = include_str!("live_bounce.wgsl");

/// `gi.bounce`: 1 on (the default), 0 off.
static ENABLED: AtomicBool = AtomicBool::new(true);
/// `gi.bounce.view`: 0 drawn, 1 the live bounce alone.
static VIEW: AtomicU32 = AtomicU32::new(0);
/// The walk draws Lighting Dynamic ([`note_lighting`]).
static DYNAMIC: AtomicBool = AtomicBool::new(false);
/// The display frames walked ([`note_frame`]).
static FRAME: AtomicU64 = AtomicU64::new(0);
/// A converged capture asked for the fixed point ([`request_converged`]).
static CONVERGE: AtomicBool = AtomicBool::new(false);
/// No request is pending ([`converged`]).
static CONVERGED: AtomicBool = AtomicBool::new(true);

/// A dial held as an `f32`'s bits.
struct Dial(AtomicU32);

impl Dial {
    const fn new(v: f32) -> Self {
        Self(AtomicU32::new(v.to_bits()))
    }
    fn get(&self) -> f32 {
        f32::from_bits(self.0.load(Ordering::Relaxed))
    }
    /// Sets `v` held in `lo..=hi`; a value that is not a number is refused.
    fn set(&self, v: f32, lo: f32, hi: f32) {
        if v.is_finite() {
            self.0.store(v.clamp(lo, hi).to_bits(), Ordering::Relaxed);
        }
    }
}

// Bright Dynamic's dials (dynamic-live-gi.md, "Dials"), at
// `level_packs::live_bounce::Knobs::default`'s values.
static SKY: Dial = Dial::new(1.5);
static LAMPS: Dial = Dial::new(3.0);
static GLOW: Dial = Dial::new(2.5);
static FILL: Dial = Dial::new(1.0);
static FLOOR: Dial = Dial::new(0.03);
static GAIN: Dial = Dial::new(1.0);
static BOUNCES: Dial = Dial::new(3.0);
static AUTO: Dial = Dial::new(1.0);
static TERM: Dial = Dial::new(0.0);
static EXPOSURE: Dial = Dial::new(1.0);
static SHOULDER: Dial = Dial::new(0.8);
static WATER: Dial = Dial::new(1.0);
static ATTACHED: Dial = Dial::new(1.0);

/// `gi.attached`: the attached lights' strength in the solve, 0 (none) to 8.
pub fn set_attached(v: f32) {
    ATTACHED.set(v, 0.0, 8.0);
}

pub fn attached_scale() -> f32 {
    ATTACHED.get()
}

/// `gi.bounce`: 0 or less off, anything else on.
pub fn set_enabled(v: f32) {
    ENABLED.store(!(v <= 0.0), Ordering::Relaxed);
}

pub fn enabled() -> bool {
    ENABLED.load(Ordering::Relaxed)
}

/// `gi.bounce.view`: 1 (from 0.5) the live bounce alone; else drawn.
pub fn set_view(v: f32) {
    VIEW.store(u32::from(v >= 0.5), Ordering::Relaxed);
}

pub fn view() -> f32 {
    VIEW.load(Ordering::Relaxed) as f32
}

/// `gi.sky`: the sky term's strength, 0 to 8.
pub fn set_sky(v: f32) {
    SKY.set(v, 0.0, 8.0);
}

/// `gi.sky` now: the live sky term without a bounce takes it too
/// ([`crate::sky_visibility::sky_light`]).
pub fn sky_strength() -> f32 {
    SKY.get()
}

/// `gi.lamps`: the placed lights' strength, 0 to 8.
pub fn set_lamps(v: f32) {
    LAMPS.set(v, 0.0, 8.0);
}

/// `gi.glow`: the glowing materials' strength, 0 to 8.
pub fn set_glow(v: f32) {
    GLOW.set(v, 0.0, 8.0);
}

/// `gi.fill`: the fill's share, 0 to 4.
pub fn set_fill(v: f32) {
    FILL.set(v, 0.0, 4.0);
}

/// `gi.floor`: the least light, page units, 0 to 0.5.
pub fn set_floor(v: f32) {
    FLOOR.set(v, 0.0, 0.5);
}

/// `gi.bounce.gain`: the bounce colour's scale, 0 to 4 (held under
/// `MAX_RHO` per surfel).
pub fn set_gain(v: f32) {
    GAIN.set(v, 0.0, 4.0);
}

/// `gi.bounces`: bounce passes a burst runs, 0 to `MAX_BOUNCES`.
pub fn set_bounces(v: f32) {
    BOUNCES.set(v.round(), 0.0, file::MAX_BOUNCES as f32);
}

/// `gi.exposure.auto`: 1 on, 0 off.
pub fn set_auto(v: f32) {
    AUTO.set(if v >= 0.5 { 1.0 } else { 0.0 }, 0.0, 1.0);
}

/// `gi.view`: 0 all, else one term alone (1 sky, 2 bounce, 3 lamps,
/// 4 fill, 5 the exposure as grey).
pub fn set_term(v: f32) {
    TERM.set(v.round(), 0.0, 5.0);
}

/// `gi.exposure`: the light's scale under Dynamic, 0.1 to 8.
pub fn set_exposure(v: f32) {
    EXPOSURE.set(v, 0.1, 8.0);
}

/// `gi.shoulder`: where the light starts to roll off towards 1.5 under
/// Dynamic; 0 (or 1.5 and over) none.
pub fn set_shoulder(v: f32) {
    SHOULDER.set(v, 0.0, 1.5);
}

/// `gi.water`: the light water reflects onto its surroundings, 0 to 4.
pub fn set_water(v: f32) {
    WATER.set(v, 0.0, 4.0);
}

/// The dials now.
pub fn knobs() -> Knobs {
    Knobs {
        sky: SKY.get(),
        lamps: LAMPS.get(),
        glow: GLOW.get(),
        fill: FILL.get(),
        floor: FLOOR.get(),
        gain: GAIN.get(),
        bounces: BOUNCES.get() as u32,
        auto: AUTO.get() >= 0.5,
        view: TERM.get() as u32,
        water: WATER.get(),
        shape: None,
    }
}

/// The walk draws Lighting Dynamic (`frame_graph::walk`);
/// any other value gets the bundle's ambient.
pub fn note_lighting(dynamic: bool) {
    DYNAMIC.store(dynamic, Ordering::Relaxed);
}

/// Whether the walk draws Lighting Dynamic ([`note_lighting`]).
pub fn dynamic() -> bool {
    DYNAMIC.load(Ordering::Relaxed)
}

/// What the passes write, from the Lighting value and the params.
pub fn mode() -> Mode {
    mode_of(DYNAMIC.load(Ordering::Relaxed), enabled(), VIEW.load(Ordering::Relaxed) == 1)
}

/// [`mode`] under Lighting Dynamic or not, `gi.bounce` on or off and the
/// bounce view or not. Dynamic never draws a baked ambient page: neither
/// `gi.bounce` 0 nor any other param puts [`Mode::Off`] or
/// [`Mode::Drawn`] (the bundle's `ambient`) back under it
/// (dynamic-live-gi.md, "What Dynamic draws").
pub fn mode_of(dynamic: bool, enabled: bool, alone: bool) -> Mode {
    match (dynamic, enabled, alone) {
        (_, _, true) if dynamic || enabled => Mode::Alone,
        (true, _, _) => Mode::Live,
        (false, false, _) => Mode::Off,
        (false, true, _) => Mode::Drawn,
    }
}

/// Bright Dynamic's exposure and shoulder for the arm (the sun block's
/// `info[0].zw`, `SunBlock::exposed`): `(gi.exposure, gi.shoulder)` while
/// the pages hold [`Mode::Live`], else `None` (the arm's light as it is).
pub fn exposure() -> Option<(f32, f32)> {
    (mode() == Mode::Live).then(exposure_dials).flatten()
}

/// `gi.exposure` and `gi.shoulder` whatever the mode: the no-bake path
/// takes them (dynamic-live-gi.md, "No bake"), so the fade to the bounce
/// keeps the tone curve.
pub fn exposure_dials() -> Option<(f32, f32)> {
    Some((EXPOSURE.get(), SHOULDER.get()))
}

/// A frame starts its walk (`frame_graph`): the passes run at most once
/// in it, whatever the views.
pub fn note_frame() {
    FRAME.fetch_add(1, Ordering::Relaxed);
}

/// The display frames walked: the clock of the passes and the cloud
/// shadow map's freshness.
pub fn frame() -> u64 {
    FRAME.load(Ordering::Relaxed)
}

/// Asks the passes to run to the fixed point (`render.capture {gi:
/// "converged"}`): the next working frames run a full burst of
/// `MAX_BOUNCES` passes and receive every page. Nothing to wait for with
/// no live bounce drawn.
pub fn request_converged() {
    if status().is_some() {
        CONVERGED.store(false, Ordering::Relaxed);
        CONVERGE.store(true, Ordering::Relaxed);
    }
}

/// True when no request is pending: the last request's burst ran and its
/// pages were received (or no live bounce is drawn).
pub fn converged() -> bool {
    CONVERGED.load(Ordering::Relaxed) || status().is_none()
}

/// Each placed light's live colour over its fitted strength, in the
/// file's order (0 off), and its generation; `None`: every light as fitted.
static LAMPS_LIVE: Mutex<(u64, Option<Vec<[f32; 3]>>)> = Mutex::new((0, None));

/// The placed lights' live colour and state (dynamic-live-gi.md,
/// "Emitters"): per light of the `.h2lb` (its `lamps` order) a scale of
/// its fitted colour, black when off; `None` puts every light back at its
/// fitted strength. A change restarts a burst; a light past the list
/// keeps its fitted strength.
pub fn set_lamps_live(scales: Option<Vec<[f32; 3]>>) {
    let mut l = LAMPS_LIVE.lock().unwrap_or_else(|e| e.into_inner());
    if l.1 != scales {
        l.0 += 1;
        l.1 = scales;
    }
}

/// The table's lamp rows for `fitted` strengths under the live `scales`.
pub fn lamp_rows(fitted: &[[f32; 3]], scales: Option<&[[f32; 3]]>) -> Vec<[f32; 4]> {
    fitted
        .iter()
        .enumerate()
        .map(|(i, l)| {
            let k = scales.and_then(|s| s.get(i)).copied().unwrap_or([1.0; 3]);
            [l[0] * k[0], l[1] * k[1], l[2] * k[2], 0.0]
        })
        .collect()
}

/// The received pages' live `ambient` as last read back, for the objects
/// ([`live_ambient_at`]).
struct LiveWords {
    /// Per page: the bundle page, its rectangle in the bundle page, its
    /// first word and its words a row.
    pages: Vec<(u32, [u32; 4], u32, u32)>,
    words: Vec<u32>,
}

static LIVE_WORDS: Mutex<Option<Arc<LiveWords>>> = Mutex::new(None);

/// The live ambient the world draws at bundle page `page`, texel `(x, y)`
/// of mip 0, page units (before the arm's exposure and transfer), from the
/// last readback of the received pages: `None` outside Dynamic's live
/// light, before the first readback, or outside the received crops.
pub fn live_ambient_at(page: u32, x: u32, y: u32) -> Option<[f32; 3]> {
    if mode() != Mode::Live {
        return None;
    }
    let words = LIVE_WORDS.lock().unwrap_or_else(|e| e.into_inner()).clone()?;
    let &(_, rect, first, row) = words.pages.iter().find(|(p, r, ..)| *p == page && x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3])?;
    let at = first + (y - rect[1]) * row + (x - rect[0]);
    words.words.get(at as usize).map(|&w| level_packs::lightmap_bundle::rgb9e5_unpack(w))
}

/// What `lighting.state` says of the live light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Status {
    pub surfels: usize,
    pub links: usize,
    pub pages: usize,
    /// The reference is solved.
    pub live: bool,
    /// The passes have stopped for a still sun.
    pub settled: bool,
    pub mode: Mode,
    /// Where the passes are.
    pub stage: Stage,
    /// Bounce passes over every surfel since the install.
    pub passes: u64,
    /// Sun maps drawn since the install.
    pub maps: u64,
    /// The file's placed lights, lamp taps and clusters.
    pub lamps: usize,
    pub taps: usize,
    pub clusters: usize,
    /// Attached lights the relight took this frame (their cubes drawn).
    pub attached: usize,
}

/// The last planned frame's status; `None` with no live bounce drawn.
static STATUS: Mutex<Option<Status>> = Mutex::new(None);

pub fn status() -> Option<Status> {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner())
}

/// Clears [`status`], the objects' live ambient and the cloud shadow
/// map's square: the BSP that held them went.
pub fn retire() {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    crate::volumes::retire_live_sun();
    crate::volumes::retire();
    *LIVE_WORDS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    crate::cloud_shadow::note_bounds(None);
    CONVERGED.store(true, Ordering::Relaxed);
}

/// A page's live `ambient`: `Rgb9e5Ufloat`, one mip, the bundle page's
/// size, made holding the bundle's level 0. Bound by both of the bundle's
/// groups in place of the baked layer.
pub fn live_ambient(device: &wgpu::Device, queue: &wgpu::Queue, page: &level_packs::lightmap_bundle::Page) -> Option<(wgpu::Texture, wgpu::TextureView)> {
    let level = page.mips.first()?;
    let (width, height) = (page.width.max(1), page.height.max(1));
    if level.ambient.len() != (width * height) as usize {
        return None;
    }
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("live bounce ambient"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgb9e5Ufloat,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = level.ambient.iter().flat_map(|w| w.to_le_bytes()).collect();
    gfx::churn::upload_bytes(bytes.len());
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: Some(height) },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    Some((texture, view))
}

/// A page's smooth normals (live-sun-facing.md, "The facing"): each grid
/// texel of `page`'s gathers, its gather's shading normal as `Rgba8Snorm`
/// (`(n, 1)`, [`level_packs::live_bounce::normal_word`]), and zero where
/// it has none, the grid's size, one mip. Dynamic's arm binds it in the
/// `shade` layer's place and lights the live sun's facing on it.
pub fn live_normal(device: &wgpu::Device, queue: &wgpu::Queue, lb: &file::LiveBounce, page: &file::Page) -> Option<wgpu::TextureView> {
    let words = normal_texels(lb, page)?;
    let [width, height] = page.grid;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("live bounce normals"),
        size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Snorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    gfx::churn::upload_bytes(bytes.len());
    queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &texture, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &bytes,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * width), rows_per_image: Some(height) },
        wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
    );
    Some(texture.create_view(&wgpu::TextureViewDescriptor::default()))
}

/// [`live_normal`]'s texels, row-major over `page`'s grid: each gather's
/// normal word, zero where none. `None` for an empty grid or a file whose
/// gathers carry no normals.
pub fn normal_texels(lb: &file::LiveBounce, page: &file::Page) -> Option<Vec<u32>> {
    let [width, height] = page.grid;
    if width == 0 || height == 0 || lb.texel_normal.is_empty() || lb.texel_normal.len() != lb.gather_count() {
        return None;
    }
    let mut words = vec![0u32; (width * height) as usize];
    for y in 0..height {
        for x in 0..width {
            if let Some(g) = page.gather_at(x, y) {
                words[(y * width + x) as usize] = lb.texel_normal.get(g as usize).copied().unwrap_or(0);
            }
        }
    }
    Some(words)
}

/// One page the passes write: its texels' gathers, the bundle page's baked
/// `ambient` (read), its live one (written) and the bundle page's size.
pub struct PageInput<'a> {
    pub page: &'a file::Page,
    pub baked: wgpu::TextureView,
    pub live: wgpu::Texture,
    pub size: [u32; 2],
}

/// The bundle texels a page's crop covers, `[x, y, w, h]`: the crop's
/// grid rectangle scaled to the bundle page.
pub fn bundle_rect(page: &file::Page, size: [u32; 2]) -> [u32; 4] {
    let [cx, cy, cw, ch] = page.crop;
    let lo = |c: u32, n: u32, g: u32| ((u64::from(c) * u64::from(n)) / u64::from(g.max(1))) as u32;
    let hi = |c: u32, n: u32, g: u32| (((u64::from(c) * u64::from(n)) + u64::from(g.max(1)) - 1) / u64::from(g.max(1))).min(u64::from(n)) as u32;
    let (x0, y0) = (lo(cx, size[0], page.grid[0]), lo(cy, size[1], page.grid[1]));
    let (x1, y1) = (hi(cx + cw, size[0], page.grid[0]), hi(cy + ch, size[1], page.grid[1]));
    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
}

/// The rows of a depth map along a sun towards `to_sun` over the sphere
/// at `centre` of `radius`: x and y in -1..1 across, depth 0 (nearest the
/// sun) to 1, the fourth row `(0, 0, 0, 1)`.
pub fn map_rows(to_sun: [f32; 3], centre: [f32; 3], radius: f32) -> [[f32; 4]; 4] {
    let (u, v, w) = crate::sun_world::light_axes(to_sun);
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let r = radius.max(1e-3);
    let row = |a: [f32; 3], s: f32, o: f32| [a[0] * s, a[1] * s, a[2] * s, o];
    [
        row(u, 1.0 / r, -dot(u, centre) / r),
        row(v, 1.0 / r, -dot(v, centre) / r),
        row(w, 0.5 / r, (r - dot(w, centre)) * 0.5 / r),
        [0.0, 0.0, 0.0, 1.0],
    ]
}

/// What the params block takes from the file: its meter and tint, and
/// where the table's and the extra words' parts start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Layout {
    pub meter_ref: f32,
    pub tint: [f32; 3],
    /// Meter partials, first lamp strength, first cluster, clusters.
    pub table_at: [u32; 4],
    /// First lamp word, first tap row, first tap word, first texel info.
    pub extra_at: [u32; 4],
    /// First water row, first water word, first water direction, first
    /// water patch (8 words each); all zero for a file with no water.
    pub water_at: [u32; 4],
    /// The file has water taps and patches to read.
    pub water: bool,
    /// The gathers: `cs_gather`'s and `cs_keep_gathers`' threads.
    pub gathers: u32,
}

impl Layout {
    /// The layout of `lb`'s table and extra words (`live_bounce.wgsl`'s
    /// bindings 8 and 9).
    pub fn of(lb: &file::LiveBounce) -> Self {
        let n = lb.surfels.len() as u32;
        let partials = n.div_ceil(METER_GROUP).max(1);
        let lamps_at = 1 + partials;
        let clusters_at = lamps_at + lb.lamps.len() as u32;
        let words_at = n + 1;
        let tap_rows_at = words_at + lb.lamp_words.len() as u32;
        let taps_at = tap_rows_at + lb.tap_rows.len() as u32;
        let info_at = taps_at + lb.tap_words.len() as u32;
        let water = !lb.water.is_empty() && !lb.water_rows.is_empty();
        let rows_at = info_at + 3 * lb.gather_count() as u32;
        let water_words_at = rows_at + lb.water_rows.len() as u32;
        let dirs_at = water_words_at + lb.water_words.len() as u32;
        let patches_at = dirs_at + lb.water_dirs.len() as u32;
        Self {
            meter_ref: lb.meter_ref,
            tint: lb.tint,
            table_at: [partials, lamps_at, clusters_at, lb.clusters.len() as u32],
            extra_at: [words_at, tap_rows_at, taps_at, info_at],
            water_at: if water { [rows_at, water_words_at, dirs_at, patches_at] } else { [0; 4] },
            water,
            gathers: lb.gather_count() as u32,
        }
    }

    /// The table's first contents: the meter's state (the bake's meter,
    /// auto 1), zeroed partials, each lamp's strength, each cluster's flat
    /// sky and key.
    pub fn table(&self, lb: &file::LiveBounce) -> Vec<[f32; 4]> {
        let mut t = vec![[self.meter_ref, 1.0, 0.0, 0.0]];
        t.extend(std::iter::repeat_n([0.0f32; 4], self.table_at[0] as usize));
        t.extend(lb.lamps.iter().map(|l| [l[0], l[1], l[2], 0.0]));
        t.extend(lb.clusters.iter().map(|c| [c.sky[0], c.sky[1], c.sky[2], c.key]));
        t
    }

    /// The extra words: lamp rows and words, tap rows and words, then a
    /// sky word, a cluster and a fill (`rgb9e5`) a gather, then the water
    /// rows, words and directions and the patches (position, cluster,
    /// normal and lit, 8 words each).
    pub fn extra(lb: &file::LiveBounce) -> Vec<u32> {
        let mut e: Vec<u32> = lb.lamp_rows.iter().chain(&lb.lamp_words).chain(&lb.tap_rows).chain(&lb.tap_words).copied().collect();
        for g in 0..lb.gather_count() {
            e.push(lb.texel_sky[g]);
            e.push(lb.texel_cluster[g]);
            e.push(level_packs::lightmap_bundle::rgb9e5_pack(lb.texel_fill[g]));
        }
        if !lb.water.is_empty() && !lb.water_rows.is_empty() {
            e.extend(lb.water_rows.iter().chain(&lb.water_words).chain(&lb.water_dirs));
            for p in &lb.water {
                e.extend(p.position.iter().map(|v| v.to_bits()));
                e.push(p.cluster);
                e.extend(p.normal.iter().map(|v| v.to_bits()));
                e.push(u32::from(p.lit));
            }
        }
        e
    }
}

/// The params block's bytes. Under the live light the sun's `k` takes the
/// shape's `k' / k` and the sky its shape (`Work::knobs.shape`); the
/// reference's passes and the other modes read neither.
fn params_bytes(work: &Work, k: [f32; 3], rows: &[[f32; 4]; 4], radius: f32, surfels: u32, layout: &Layout, list: [u32; 2]) -> Vec<u8> {
    let texel = 2.0 * radius / MAP_EDGE as f32;
    let (stride, slice) = if work.full_passes > 0 { (1, 0) } else { work.bounce.unwrap_or((1, 0)) };
    let s = work.scale;
    let kn = &work.knobs;
    let shape = kn.shape.filter(|_| work.sources() == Mode::Live);
    let tint = shape.map_or([1.0; 3], |sh| sh.sun);
    let k: [f32; 3] = std::array::from_fn(|c| k[c] * tint[c]);
    let f: [[f32; 4]; 6] = [
        [work.to_sun[0], work.to_sun[1], work.to_sun[2], 0.0],
        [k[0] * s, k[1] * s, k[2] * s, 0.0],
        rows[0],
        rows[1],
        rows[2],
        [MAP_EDGE as f32, 1.5 * texel, 1.0 / MAP_EDGE as f32, 0.0],
    ];
    let mut out: Vec<u8> = f.iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
    for c in [surfels, stride, slice, work.sources().word()] {
        out.extend_from_slice(&c.to_le_bytes());
    }
    let t = layout.tint;
    let g: [[f32; 4]; 3] = [
        [kn.sky, kn.lamps, kn.glow, kn.fill],
        [kn.floor, kn.gain, layout.meter_ref, kn.view as f32],
        [t[0], t[1], t[2], if kn.auto { 1.0 } else { 0.0 }],
    ];
    out.extend(g.iter().flatten().flat_map(|x| x.to_le_bytes()));
    for c in layout.table_at.iter().chain(&layout.extra_at).chain(&layout.water_at) {
        out.extend_from_slice(&c.to_le_bytes());
    }
    // gi.water; the reference's passes are the sun's bounce alone.
    let water = if layout.water && work.full_passes == 0 { kn.water } else { 0.0 };
    out.extend([water, f32::from_bits(layout.gathers), f32::from_bits(list[0]), f32::from_bits(list[1])].iter().flat_map(|x| x.to_le_bytes()));
    let mut sky = [[0.0f32; 4]; 11];
    if let Some(sh) = shape.as_ref() {
        for (i, c) in sh.sh.iter().enumerate() {
            sky[i] = [c[0], c[1], c[2], 0.0];
        }
        sky[9] = [sh.reference[0], sh.reference[1], sh.reference[2], 1.0];
        sky[10] = [sh.cloud, file::open_sky(Some(sh)), 0.0, 0.0];
    } else {
        sky[10] = [0.0, 1.0, 0.0, 0.0];
    }
    out.extend(sky.iter().flatten().flat_map(|x| x.to_le_bytes()));
    debug_assert_eq!(out.len() as u64, PARAMS_BYTES);
    out
}

/// One frame's planned work ([`LiveBounce::plan`]).
pub struct Planned {
    work: Work,
    rows: [[f32; 4]; 4],
    /// The attached lights' cube faces to draw first: layer and rows.
    faces: Vec<(u32, [[f32; 4]; 4])>,
    /// Copy the received words here after the copies into the pages.
    readback: Option<wgpu::Buffer>,
}

struct GpuPage {
    group: wgpu::BindGroup,
    live: wgpu::Texture,
    rect: [u32; 4],
    /// The page's first word in the output.
    first: u32,
    /// Words a row.
    row: u32,
}

struct State {
    schedule: Schedule,
    /// The frame last planned ([`FRAME`]).
    planned: Option<u64>,
    /// Where the sun map was last drawn towards.
    map: Option<[f32; 3]>,
    maps: u64,
    /// The attached lights' slots and cubes.
    slots: attached::Slots,
    /// The lamps' live generation the table holds ([`set_lamps_live`]).
    lamps: u64,
    /// A converged capture's burst is running.
    converging: bool,
    /// The received pages' readback, and the working frames since the last.
    readback: Readback,
    since_readback: u32,
    /// A record has drawn the roof map: the grid may read it.
    roof: bool,
}

/// The received pages' copy on its way to the CPU.
enum Readback {
    Idle,
    /// Copied in a frame `frames` ago.
    Copied(wgpu::Buffer, u32),
    Mapping(wgpu::Buffer, Arc<Mutex<Option<bool>>>),
}

/// A BSP's live light on the GPU.
pub struct LiveBounce {
    device: wgpu::Device,
    to_sun: [f32; 3],
    k: [f32; 3],
    /// The clusters' flat skies' mean: the volumetrics' sky fill.
    sky_mean: [f32; 3],
    surfels: u32,
    links: usize,
    lamps: usize,
    taps: usize,
    clusters: usize,
    layout: Layout,
    /// The placed lights' fitted strengths, and where the table holds them.
    fitted: Vec<[f32; 3]>,
    table: wgpu::Buffer,
    /// The gathers of each slice of the pages a trickle receives: first
    /// index in the gathers' buffer, and how many.
    slices: Vec<[u32; 2]>,
    /// The received pages' words: bundle page, rectangle, first word, row.
    placed: Vec<(u32, [u32; 4], u32, u32)>,
    words_len: u32,
    centre: [f32; 3],
    radius: f32,
    /// The surfels' bounds.
    lo_hi: [[f32; 3]; 2],
    state: Mutex<State>,
    params: wgpu::Buffer,
    shared: wgpu::BindGroup,
    words: wgpu::Buffer,
    pages: Vec<GpuPage>,
    relight: wgpu::ComputePipeline,
    bounce: wgpu::ComputePipeline,
    keep: wgpu::ComputePipeline,
    keep_gathers: wgpu::ComputePipeline,
    gather: wgpu::ComputePipeline,
    meter: wgpu::ComputePipeline,
    meter_final: wgpu::ComputePipeline,
    receive: wgpu::ComputePipeline,
    map: wgpu::TextureView,
    depth: crate::sun_world::SunDepth,
    /// The attached lights' words (`attached::Plan::words`), their cubes'
    /// layers and the pass that draws them.
    attached: wgpu::Buffer,
    cube_layers: Vec<wgpu::TextureView>,
    cube_depth: crate::sun_world::SunDepth,
    /// The roof map ([`ROOF_EDGE`]) and its own pass, whose kept face draws
    /// it once a world (`SunDepth::record_faces` skips a face it holds).
    roof: wgpu::TextureView,
    roof_depth: crate::sun_world::SunDepth,
}

fn storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Storage { read_only }, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    }
}

fn uniform(binding: u32, size: u64) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: std::num::NonZeroU64::new(size) },
        count: None,
    }
}

fn texture(binding: u32, sample_type: wgpu::TextureSampleType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Texture { sample_type, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
        count: None,
    }
}

fn buffer(device: &wgpu::Device, label: &str, bytes: &[u8], usage: wgpu::BufferUsages) -> wgpu::Buffer {
    // A storage binding may not be empty.
    let padded;
    let contents = if bytes.len() < 16 {
        padded = [bytes, &[0u8; 16][..16 - bytes.len()]].concat();
        &padded[..]
    } else {
        bytes
    };
    gfx::churn::create_buffer_init(device, &wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
}

/// The surfels' block: position and lit, normal and sky word, bounce
/// colour and cluster, glow (`Surfel` in `live_bounce.wgsl`).
fn surfel_bytes(lb: &file::LiveBounce) -> Vec<u8> {
    lb.surfels
        .iter()
        .flat_map(|s| {
            let w = if s.lit { 1.0f32 } else { 0.0 };
            [
                s.position[0], s.position[1], s.position[2], w,
                s.normal[0], s.normal[1], s.normal[2], f32::from_bits(s.sky),
                s.rho[0], s.rho[1], s.rho[2], f32::from_bits(s.cluster),
                s.glow[0], s.glow[1], s.glow[2], 0.0,
            ]
        })
        .flat_map(f32::to_le_bytes)
        .collect()
}

impl LiveBounce {
    /// `lb` on the GPU over `pages` (each with its texels' gathers, its
    /// bundle page's baked and live `ambient`). Refused when it has no
    /// surfel or no page, or a buffer is over the device's storage binding.
    pub fn new(device: &wgpu::Device, lb: &file::LiveBounce, pages: Vec<PageInput<'_>>) -> Result<Self, String> {
        let n = lb.surfels.len();
        if n == 0 || pages.is_empty() {
            return Err("the live bounce has no surfel or no page the bundle draws".into());
        }
        let [lo, hi] = lb.bounds().ok_or("no surfel")?;
        let centre = std::array::from_fn(|i| 0.5 * (lo[i] + hi[i]));
        let radius = 0.5 * (0..3).map(|i| (hi[i] - lo[i]).powi(2)).sum::<f32>().sqrt() + 1.0;
        let layout = Layout::of(lb);
        let graph: Vec<u8> = lb.offsets.iter().chain(&lb.links).flat_map(|w| w.to_le_bytes()).collect();
        let table: Vec<u8> = layout.table(lb).iter().flatten().flat_map(|x| x.to_le_bytes()).collect();
        let extra: Vec<u8> = Layout::extra(lb).iter().flat_map(|w| w.to_le_bytes()).collect();
        let read = wgpu::BufferUsages::STORAGE;
        let surfels = buffer(device, "live bounce surfels", &surfel_bytes(lb), read);
        let graph = buffer(device, "live bounce links", &graph, read);
        let table = buffer(device, "live bounce table", &table, read | wgpu::BufferUsages::COPY_DST);
        let extra_buffer = buffer(device, "live bounce lamps and texels", &extra, read);
        let radiance = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce radiance"),
            size: 8 * n as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        // Each surfel's indirect light and its reference radiance, then
        // each gather's light this frame and its reference (`cs_gather`,
        // `cs_keep_gathers`).
        let indirect = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce indirect"),
            size: 32 * (n as u64 + u64::from(layout.gathers)),
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        // The gathers' rows and words, then every page's texels one after
        // another, and each page's words' place in the output.
        let first_word = lb.gathers.len() as u32;
        let mut gather_words: Vec<u32> = lb.gathers.iter().chain(&lb.gather_words).copied().collect();
        let mut placed = Vec::with_capacity(pages.len());
        let mut words = 0u32;
        for p in &pages {
            let first_texel = gather_words.len() as u32;
            gather_words.extend_from_slice(&p.page.texels);
            let rect = bundle_rect(p.page, p.size);
            let row = rect[2].div_ceil(ROW_WORDS) * ROW_WORDS;
            placed.push((first_texel, words, row, rect));
            words += row * rect[3];
        }
        // The gathers of each slice of the pages a trickle receives
        // (`RECEIVE_SLICES`), once each: what `cs_gather` lights for their
        // texels to blend in one dispatch. A frame that receives every page
        // lights every gather.
        let mut slices = Vec::with_capacity(file::RECEIVE_SLICES as usize);
        for k in 0..file::RECEIVE_SLICES as usize {
            let mut list: Vec<u32> = pages
                .iter()
                .skip(k)
                .step_by(file::RECEIVE_SLICES as usize)
                .flat_map(|p| p.page.texels.iter().copied())
                .filter(|&g| g != file::NO_GATHER)
                .collect();
            list.sort_unstable();
            list.dedup();
            slices.push([gather_words.len() as u32, list.len() as u32]);
            gather_words.extend_from_slice(&list);
        }
        let gather_bytes: Vec<u8> = gather_words.iter().flat_map(|w| w.to_le_bytes()).collect();
        let limit = u64::from(device.limits().max_storage_buffer_binding_size);
        if gather_bytes.len() as u64 > limit || graph.size() > limit || extra_buffer.size() > limit {
            return Err(format!("the live bounce's gathers, links or lamps are over the device's {limit} byte storage binding"));
        }
        let gather_buffer = buffer(device, "live bounce gathers", &gather_bytes, read);
        let words_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce words"),
            size: 4 * u64::from(words.max(4)),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce params"),
            size: PARAMS_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let map_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("live bounce sun map"),
            size: wgpu::Extent3d { width: MAP_EDGE, height: MAP_EDGE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MAP_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let map = map_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let roof = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("live bounce roof map"),
                size: wgpu::Extent3d { width: ROOF_EDGE, height: ROOF_EDGE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: MAP_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());
        // The attached lights' cubes: six layers a slot.
        let cubes = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("live bounce attached cubes"),
            size: wgpu::Extent3d { width: attached::EDGE, height: attached::EDGE, depth_or_array_layers: attached::LAYERS },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: MAP_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let cube_array = cubes.create_view(&wgpu::TextureViewDescriptor {
            label: Some("live bounce attached cubes"),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let cube_layers: Vec<wgpu::TextureView> = (0..attached::LAYERS)
            .map(|k| {
                cubes.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("live bounce attached face"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: k,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let cube_compare = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("live bounce attached compare"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let attached_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("live bounce attached"),
            size: (16 * attached::WORDS) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let shared_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("live bounce"),
            entries: &[
                uniform(0, PARAMS_BYTES),
                storage(1, true),
                storage(2, true),
                storage(3, false),
                storage(4, false),
                storage(5, true),
                storage(6, false),
                texture(7, wgpu::TextureSampleType::Depth),
                storage(8, false),
                storage(9, true),
                storage(10, true),
                wgpu::BindGroupLayoutEntry {
                    binding: 11,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 12,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                crate::cloud_shadow::layout_entries(CLOUD_BINDING, wgpu::ShaderStages::COMPUTE)[0],
                crate::cloud_shadow::layout_entries(CLOUD_BINDING, wgpu::ShaderStages::COMPUTE)[1],
            ],
        });
        let cloud = crate::cloud_shadow::registered(device);
        crate::cloud_shadow::note_bounds(Some([lo, hi]));
        let page_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("live bounce page"),
            entries: &[uniform(0, PAGE_BYTES), texture(1, wgpu::TextureSampleType::Float { filterable: true })],
        });
        let shared = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("live bounce"),
            layout: &shared_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: params.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: surfels.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: graph.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: radiance.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: indirect.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: gather_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 6, resource: words_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 7, resource: wgpu::BindingResource::TextureView(&map) },
                wgpu::BindGroupEntry { binding: 8, resource: table.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 9, resource: extra_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 10, resource: attached_buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 11, resource: wgpu::BindingResource::TextureView(&cube_array) },
                wgpu::BindGroupEntry { binding: 12, resource: wgpu::BindingResource::Sampler(&cube_compare) },
                cloud.entries(CLOUD_BINDING)[0].clone(),
                cloud.entries(CLOUD_BINDING)[1].clone(),
            ],
        });
        let readback_pages: Vec<(u32, [u32; 4], u32, u32)> = pages.iter().zip(&placed).map(|(p, &(_, first, row, rect))| (p.page.page, rect, first, row)).collect();
        let gpu_pages = pages
            .into_iter()
            .zip(placed)
            .map(|(p, (first_texel, first, row, rect))| {
                let c = p.page.crop;
                let block: [u32; 16] = [
                    rect[0], rect[1], rect[2], rect[3],
                    p.size[0], p.size[1], p.page.grid[0], p.page.grid[1],
                    c[0], c[1], c[2], c[3],
                    first_texel, first, row, first_word,
                ];
                let bytes: Vec<u8> = block.iter().flat_map(|w| w.to_le_bytes()).collect();
                let ubo = buffer(device, "live bounce page", &bytes, wgpu::BufferUsages::UNIFORM);
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("live bounce page"),
                    layout: &page_layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: ubo.as_entire_binding() },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&p.baked) },
                    ],
                });
                GpuPage { group, live: p.live, rect, first, row }
            })
            .collect();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("live bounce"),
            source: wgpu::ShaderSource::Wgsl(source().into()),
        });
        let one = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("live bounce"),
            bind_group_layouts: &[Some(&shared_layout)],
            immediate_size: 0,
        });
        let two = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("live bounce receive"),
            bind_group_layouts: &[Some(&shared_layout), Some(&page_layout)],
            immediate_size: 0,
        });
        let pipeline = |entry: &'static str, layout: &wgpu::PipelineLayout| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(layout),
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let clusters = lb.clusters.len().max(1) as f32;
        let sky_mean = std::array::from_fn(|c| lb.clusters.iter().map(|k| k.sky[c]).sum::<f32>() / clusters);
        Ok(Self {
            device: device.clone(),
            to_sun: lb.to_sun,
            k: lb.k,
            sky_mean,
            surfels: n as u32,
            links: lb.links.len(),
            lamps: lb.lamps.len(),
            taps: lb.tap_words.len(),
            clusters: lb.clusters.len(),
            layout,
            fitted: lb.lamps.clone(),
            table,
            placed: readback_pages,
            slices,
            words_len: words,
            centre,
            radius,
            lo_hi: [lo, hi],
            state: Mutex::new(State {
                schedule: Schedule::new(),
                planned: None,
                map: None,
                maps: 0,
                slots: attached::Slots::default(),
                lamps: 0,
                converging: false,
                readback: Readback::Idle,
                since_readback: 0,
                roof: false,
            }),
            params,
            shared,
            words: words_buffer,
            pages: gpu_pages,
            relight: pipeline("cs_relight", &one),
            bounce: pipeline("cs_bounce", &one),
            keep: pipeline("cs_keep", &one),
            keep_gathers: pipeline("cs_keep_gathers", &one),
            gather: pipeline("cs_gather", &one),
            meter: pipeline("cs_meter", &one),
            meter_final: pipeline("cs_meter_final", &one),
            receive: pipeline("cs_receive", &two),
            map,
            depth: crate::sun_world::SunDepth::new(device),
            attached: attached_buffer,
            cube_layers,
            cube_depth: crate::sun_world::SunDepth::new(device),
            roof,
            roof_depth: crate::sun_world::SunDepth::new(device),
        })
    }

    /// The gathers `cs_gather` lights for the pages `receive` names: a
    /// slice's list, or every gather ([`file::NO_GATHER`] as the list).
    fn gather_list(&self, receive: Option<(u32, u32)>) -> [u32; 2] {
        match receive {
            Some((stride, slice)) if stride == file::RECEIVE_SLICES && stride > 1 => self.slices.get(slice as usize).copied().unwrap_or([0, 0]),
            Some(_) => [file::NO_GATHER, self.layout.gathers],
            None => [0, 0],
        }
    }

    /// The first sun's fitted `k`, page units.
    pub fn k(&self) -> [f32; 3] {
        self.k
    }

    /// The surfels' bounds: the BSP's lit extent.
    pub fn bounds(&self) -> Option<[[f32; 3]; 2]> {
        Some(self.lo_hi)
    }

    /// The baked sun's direction, towards the sun: the authored sun the
    /// atmosphere's shape is relative to.
    pub fn authored_sun(&self) -> [f32; 3] {
        self.to_sun
    }

    /// This frame's work for the live `light` at strength `scale` (`sun.scale`;
    /// the light's own weight is taken here), with the writes to run ahead
    /// of [`Self::record`] (the params, and under [`Mode::Live`] the
    /// attached lights, and the lamps' live strengths when they changed):
    /// `None` when the frame was planned already (a second view) or has
    /// nothing to do. The light that casts (the sun, or past sunset the
    /// moon, docs/engine/native-render/lighting/dynamic-live-gi.md, "Day
    /// and night") is the solve's sun; the sky is the true sun's.
    pub fn plan(&self, light: &crate::day_cycle::Light, scale: f32) -> Option<(Planned, Vec<(wgpu::Buffer, u64, Vec<u8>)>)> {
        let to_sun = light.to_light;
        let scale = scale * light.weight;
        let frame = FRAME.load(Ordering::Relaxed);
        let mut state = self.state.lock().unwrap_or_else(|e| e.into_inner());
        if state.planned == Some(frame) {
            return None;
        }
        state.planned = Some(frame);
        self.poll_readback(&mut state);
        let mode = mode();
        let mut writes = Vec::new();
        let mut knobs = knobs();
        // The attached lights (slice 3) light the relight under Live alone;
        // a change of them trickles the solve, as does their going.
        let lights = if mode == Mode::Live { attached::offered() } else { Vec::new() };
        let attached = if mode == Mode::Live {
            Some(state.slots.plan(&lights, attached_scale()))
        } else {
            if state.slots.clear() {
                state.schedule.stir();
            }
            None
        };
        if attached.as_ref().is_some_and(|a| a.changed || !a.faces.is_empty()) {
            state.schedule.stir();
        }
        if mode == Mode::Live {
            // The atmosphere's sky and sun (dynamic-live-gi.md, "Sky light").
            // The moon's light takes its own colour in place of the
            // atmosphere's sun.
            let mut shape = crate::atmosphere::shape(light.to_sun, self.to_sun);
            if let Some(colour) = light.moon {
                shape.sun = colour;
            }
            knobs.shape = Some(shape);
            // The lamps' live colour and state: the table's rows again, and
            // a burst.
            let (generation, scales) = LAMPS_LIVE.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if generation != state.lamps && !self.fitted.is_empty() {
                state.lamps = generation;
                let rows = lamp_rows(&self.fitted, scales.as_deref());
                let at = 16 * u64::from(self.layout.table_at[1]);
                writes.push((self.table.clone(), at, rows.iter().flatten().flat_map(|x| x.to_le_bytes()).collect()));
                state.schedule.restart();
            }
            // Drifting clouds keep the solve trickling.
            if crate::cloud_shadow::drifting() {
                state.schedule.keep_trickling();
            }
        }
        // A converged capture: a burst of every bounce pass, then done.
        if CONVERGE.swap(false, Ordering::Relaxed) {
            state.schedule.restart();
            state.converging = true;
        }
        if state.converging {
            knobs.bounces = file::MAX_BOUNCES;
        }
        let work = state.schedule.next_with(self.to_sun, to_sun, scale, mode, knobs);
        if state.converging && state.schedule.live() && state.schedule.stage() != Stage::Burst {
            // This frame's work ends the burst: the frame drawn with it is
            // the fixed point.
            state.converging = false;
            CONVERGED.store(true, Ordering::Relaxed);
        }
        if let Some(dir) = work.sun_map {
            state.map = Some(dir);
            state.maps += 1;
        }
        *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Status {
            surfels: self.surfels as usize,
            links: self.links,
            pages: self.pages.len(),
            live: state.schedule.live(),
            settled: state.schedule.settled(),
            mode,
            stage: state.schedule.stage(),
            passes: state.schedule.passes(),
            maps: state.maps,
            lamps: self.lamps,
            taps: self.taps,
            clusters: self.clusters,
            attached: attached.as_ref().map_or(0, |a| a.lit),
        });
        // The volumetrics read the solve's sun colour, its sky and the
        // whole-level sun map (drawn towards `state.map` by this frame's
        // record at the latest).
        let far = state.map.map(|towards| crate::volumes::FarMap {
            view: self.map.clone(),
            towards,
            rows: map_rows(towards, self.centre, self.radius),
            bias: 2.0 / MAP_EDGE as f32,
        });
        // Under the live light the atmosphere's shape tints the sun (`k'`)
        // and scales the sky by the open sky's change.
        let shape = work.knobs.shape.filter(|_| mode == Mode::Live);
        let colour: [f32; 3] = std::array::from_fn(|c| self.k[c] * shape.map_or(1.0, |s| s.sun[c]));
        let open = file::open_sky(shape.as_ref());
        let sky = self.sky_mean.map(|c| c * SKY.get() * open / std::f32::consts::PI);
        // The roof map once a record has drawn it; the haze's floor.
        let roof = state.roof.then(|| crate::volumes::FarMap {
            view: self.roof.clone(),
            towards: ZENITH,
            rows: map_rows(ZENITH, self.centre, self.radius),
            bias: 2.0 / ROOF_EDGE as f32,
        });
        let floor = Some(self.lo_hi[0][2]);
        crate::volumes::note_live_sun(&self.device, Some(crate::volumes::LiveSun { colour, sky, far, roof, floor }));
        if work.is_idle() {
            return None;
        }
        state.roof = true;
        let rows = map_rows(state.map.unwrap_or(work.to_sun), self.centre, self.radius);
        let bytes = params_bytes(&work, self.k, &rows, self.radius, self.surfels, &self.layout, self.gather_list(work.receive));
        writes.push((self.params.clone(), 0, bytes));
        let mut faces = Vec::new();
        if let Some(a) = attached {
            writes.push((self.attached.clone(), 0, a.words.iter().flatten().flat_map(|x| x.to_le_bytes()).collect()));
            faces = a.faces;
        }
        // The maps' face rows go into their kept slots as writes ahead of
        // the record, in the order it names the faces, so a moved sun or
        // light makes no buffer or group (`SunDepth::face_writes`,
        // docs/engine/native-render/lighting/dynamic-gpu-memory.md).
        if work.sun_map.is_some() {
            self.depth.face_writes(&self.device, &[rows], &mut writes);
        }
        if !faces.is_empty() {
            let rows: Vec<[[f32; 4]; 4]> = faces
                .iter()
                .filter(|(layer, _)| (*layer as usize) < self.cube_layers.len())
                .map(|(_, rows)| *rows)
                .collect();
            self.cube_depth.face_writes(&self.device, &rows, &mut writes);
        }
        // Under the live light, every few working frames that receive pages,
        // their words go to the CPU for the objects.
        let readback = mode == Mode::Live && work.receive.is_some() && matches!(state.readback, Readback::Idle) && {
            state.since_readback += 1;
            state.since_readback >= READBACK_EVERY || state.schedule.stage() != Stage::Burst && state.since_readback >= 1 && work.receive == Some((1, 0))
        };
        let readback = readback.then(|| {
            state.since_readback = 0;
            let buffer = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("live bounce words readback"),
                size: 4 * u64::from(self.words_len.max(4)),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            state.readback = Readback::Copied(buffer.clone(), 0);
            buffer
        });
        Some((Planned { work, rows, faces, readback }, writes))
    }

    /// Moves the received pages' readback on, once a frame: maps the copy
    /// a few frames after it was recorded and, mapped, publishes the words
    /// for [`live_ambient_at`]. A failed map is logged once and the
    /// objects keep the last words.
    fn poll_readback(&self, state: &mut State) {
        match std::mem::replace(&mut state.readback, Readback::Idle) {
            Readback::Idle => {}
            Readback::Copied(buffer, frames) if frames + 1 < MAP_AFTER_FRAMES => state.readback = Readback::Copied(buffer, frames + 1),
            Readback::Copied(buffer, _) => {
                let flag = Arc::new(Mutex::new(None));
                let set = Arc::clone(&flag);
                buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
                    *set.lock().unwrap_or_else(|e| e.into_inner()) = Some(r.is_ok());
                });
                state.readback = Readback::Mapping(buffer, flag);
            }
            Readback::Mapping(buffer, flag) => {
                let _ = self.device.poll(wgpu::PollType::Poll);
                let done = *flag.lock().unwrap_or_else(|e| e.into_inner());
                match done {
                    None => state.readback = Readback::Mapping(buffer, flag),
                    Some(true) => {
                        match buffer.slice(..).get_mapped_range() {
                            Ok(bytes) => {
                                let words = bytes.chunks_exact(4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
                                *LIVE_WORDS.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(LiveWords { pages: self.placed.clone(), words }));
                            }
                            Err(_) => logging::error_once!(target: "native_render", "live bounce: the received pages did not read back; objects keep the last"),
                        }
                        buffer.unmap();
                    }
                    Some(false) => logging::error_once!(target: "native_render", "live bounce: the received pages failed to map; objects keep the last"),
                }
            }
        }
    }

    /// Records `planned`: the sun map of the static `world` when the sun
    /// moved, the passes (with the meter under [`Mode::Live`]), then each
    /// received page's copy into its live `ambient`.
    pub fn record(&self, encoder: &mut wgpu::CommandEncoder, planned: &Planned, world: &SunGeometry) {
        let w = &planned.work;
        if w.sun_map.is_some() {
            self.depth.record_faces(&self.device, encoder, &[(&self.map, planned.rows)], world, &[]);
        }
        // The roof map: drawn the first time and when the world changes,
        // else the kept face is skipped.
        self.roof_depth.record_faces(&self.device, encoder, &[(&self.roof, map_rows(ZENITH, self.centre, self.radius))], world, &[]);
        // The attached lights' cube faces whose light came or moved, of the
        // static world, before the relight reads them.
        if !planned.faces.is_empty() {
            let faces: Vec<(&wgpu::TextureView, [[f32; 4]; 4])> =
                planned.faces.iter().filter_map(|(layer, rows)| Some((self.cube_layers.get(*layer as usize)?, *rows))).collect();
            self.cube_depth.record_faces(&self.device, encoder, &faces, world, &[]);
        }
        let received: Vec<&GpuPage> = match w.receive {
            Some((stride, slice)) => self.pages.iter().skip(slice as usize).step_by(stride.max(1) as usize).filter(|p| p.rect[2] > 0 && p.rect[3] > 0).collect(),
            None => Vec::new(),
        };
        let all = self.surfels.div_ceil(GROUP);
        let gathers = self.layout.gathers.div_ceil(GROUP);
        // A compute pass a step, each timed under its own label
        // (`profile.gpu`'s passes).
        let shared = &self.shared;
        let step = |encoder: &mut wgpu::CommandEncoder, label: &'static str, runs: &[(&wgpu::ComputePipeline, u32)]| {
            if runs.is_empty() {
                return;
            }
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor { label: Some(label), timestamp_writes: gfx::timing::pass_stamps(label).compute() });
            pass.set_bind_group(0, shared, &[]);
            for (pipeline, groups) in runs {
                pass.set_pipeline(pipeline);
                pass.dispatch_workgroups(*groups, 1, 1);
            }
        };
        let mut reference = Vec::new();
        for _ in 0..w.full_passes {
            reference.push((&self.relight, all));
            reference.push((&self.bounce, all));
        }
        if w.keep_reference {
            reference.push((&self.keep, all));
            reference.push((&self.keep_gathers, gathers));
        }
        step(encoder, "live bounce reference", &reference);
        if let Some((stride, _)) = w.bounce {
            let mut relight = vec![(&self.relight, all)];
            if w.sources() == Mode::Live {
                relight.push((&self.meter, self.surfels.div_ceil(METER_GROUP)));
                relight.push((&self.meter_final, 1));
            }
            step(encoder, "live bounce relight", &relight);
            step(encoder, "live bounce links", &[(&self.bounce, self.surfels.div_ceil(stride.max(1)).div_ceil(GROUP))]);
        }
        // The received pages' gathers' light once, for their texels to
        // blend; the bundle's ambient (Off) reads none.
        if !received.is_empty() && w.sources() != Mode::Off {
            let listed = self.gather_list(w.receive)[1];
            step(encoder, "live bounce gathers", &[(&self.gather, listed.div_ceil(GROUP))]);
        }
        if !received.is_empty() {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("live bounce receive"),
                timestamp_writes: gfx::timing::pass_stamps("live bounce receive").compute(),
            });
            pass.set_pipeline(&self.receive);
            pass.set_bind_group(0, shared, &[]);
            for p in &received {
                pass.set_bind_group(1, &p.group, &[]);
                pass.dispatch_workgroups(p.rect[2].div_ceil(TILE), p.rect[3].div_ceil(TILE), 1);
            }
        }
        for p in &received {
            encoder.copy_buffer_to_texture(
                wgpu::TexelCopyBufferInfo {
                    buffer: &self.words,
                    layout: wgpu::TexelCopyBufferLayout { offset: 4 * u64::from(p.first), bytes_per_row: Some(4 * p.row), rows_per_image: Some(p.rect[3]) },
                },
                wgpu::TexelCopyTextureInfo {
                    texture: &p.live,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: p.rect[0], y: p.rect[1], z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::Extent3d { width: p.rect[2], height: p.rect[3], depth_or_array_layers: 1 },
            );
        }
        if let Some(read) = &planned.readback {
            encoder.copy_buffer_to_buffer(&self.words, 0, read, 0, read.size().min(self.words.size()));
        }
    }
}

/// The passes' module: `live_bounce.wgsl`, the cloud shadow map's lookup
/// at its bindings and the lamps' window ([`attached::WINDOW_WGSL`]).
fn source() -> String {
    format!("{WGSL}\n{}\n{}", crate::cloud_shadow::wgsl(0, CLOUD_BINDING), attached::WINDOW_WGSL)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_passes_validate() {
        shaders::validate(&source()).expect("live bounce WGSL");
    }

    /// The attached lights' words sit where `attached_light` reads them.
    #[test]
    fn the_attached_words_are_where_the_shader_reads_them() {
        assert!(WGSL.contains(&format!("const ATTACHED_MAX: u32 = {}u;", attached::MAX)));
        assert!(WGSL.contains(&format!("const ATTACHED_FACES_AT: u32 = {}u;", attached::FACES_AT)));
        set_attached(f32::NAN);
        assert_eq!(attached_scale(), 1.0, "a NaN is refused");
        set_attached(20.0);
        assert_eq!(attached_scale(), 8.0);
        set_attached(1.0);
    }

    #[test]
    fn a_crop_scales_to_the_bundle_page() {
        let page = file::Page { page: 0, grid: [8, 4], crop: [1, 1, 3, 2], texels: vec![file::NO_GATHER; 6] };
        assert_eq!(bundle_rect(&page, [8, 4]), [1, 1, 3, 2]);
        assert_eq!(bundle_rect(&page, [16, 8]), [2, 2, 6, 4], "a 2x bundle doubles it");
        assert_eq!(bundle_rect(&page, [4, 2]), [0, 0, 2, 2], "a smaller page covers every texel it touches");
    }

    #[test]
    fn the_sun_map_holds_the_sphere_with_the_sun_at_depth_0() {
        let (centre, radius) = ([10.0, -4.0, 2.0], 50.0);
        let to_sun = [0.3, -0.2, 0.93f32];
        let l = (to_sun.iter().map(|x| x * x).sum::<f32>()).sqrt();
        let to_sun = to_sun.map(|x| x / l);
        let rows = map_rows(to_sun, centre, radius);
        let at = |p: [f32; 3]| rows.map(|r| r[0] * p[0] + r[1] * p[1] + r[2] * p[2] + r[3]);
        let c = at(centre);
        assert!(c[0].abs() < 1e-5 && c[1].abs() < 1e-5 && (c[2] - 0.5).abs() < 1e-5);
        let sunward = at(std::array::from_fn(|i| centre[i] + to_sun[i] * radius));
        assert!(sunward[2].abs() < 1e-4, "nearest the sun is depth 0: {sunward:?}");
        let away = at(std::array::from_fn(|i| centre[i] - to_sun[i] * radius));
        assert!((away[2] - 1.0).abs() < 1e-4);
    }

    #[test]
    fn the_params_block_is_the_shaders_size_and_reads_the_slice() {
        let work = Work { to_sun: [0.0, 0.0, 1.0], scale: 0.5, bounce: Some((4, 3)), mode: Mode::Alone, ..Work::default() };
        let rows = map_rows([0.0, 0.0, 1.0], [0.0; 3], 10.0);
        let layout = Layout { meter_ref: -2.0, tint: [0.5, 0.75, 1.0], table_at: [3, 4, 5, 6], extra_at: [7, 8, 9, 10], water_at: [11, 12, 13, 14], water: true, gathers: 77 };
        let b = params_bytes(&work, [2.0, 4.0, 6.0], &rows, 10.0, 99, &layout, [5, 6]);
        assert_eq!(b.len() as u64, PARAMS_BYTES);
        let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        let u = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([f(4), f(5), f(6)], [1.0, 2.0, 3.0], "k times the strength");
        assert_eq!([u(24), u(25), u(26), u(27)], [99, 4, 3, 1]);
        let k = Knobs::default();
        assert_eq!([f(28), f(29), f(30), f(31)], [k.sky, k.lamps, k.glow, k.fill]);
        assert_eq!([f(32), f(33), f(34), f(35)], [k.floor, k.gain, -2.0, 0.0]);
        assert_eq!([f(36), f(37), f(38), f(39)], [0.5, 0.75, 1.0, 1.0], "the tint, and auto on");
        assert_eq!((40..48).map(u).collect::<Vec<_>>(), vec![3, 4, 5, 6, 7, 8, 9, 10]);
        assert_eq!((48..52).map(u).collect::<Vec<_>>(), vec![11, 12, 13, 14], "where the water starts");
        assert_eq!(f(52), Knobs::default().water, "gi.water");
        assert_eq!([u(53), u(54), u(55)], [77, 5, 6], "the gathers, and the list cs_gather lights");
        assert_eq!([f(56 + 36), f(56 + 39), f(56 + 41)], [0.0, 0.0, 1.0], "no shape: off, and the fill's open sky 1");
        let reference = Work { full_passes: 4, bounce: Some((4, 3)), mode: Mode::Live, ..work };
        let b = params_bytes(&reference, [1.0; 3], &rows, 10.0, 99, &layout, [0, 0]);
        let u = |i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([u(25), u(26), u(27)], [1, 0, Mode::Drawn.word()], "the reference bounces every surfel, lit by the sun alone");
        let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!(f(52), 0.0, "and without water");
        // The live light's shape: k' on the sun, the SH, the reference and
        // the cloud; the reference's passes read none of it.
        let shape = file::SkyShape { sun: [1.0, 0.5, 0.25], cloud: 0.25, ..file::SkyShape::flat() };
        let live = Work { mode: Mode::Live, knobs: Knobs { shape: Some(shape), ..Knobs::default() }, ..work };
        let b = params_bytes(&live, [2.0, 4.0, 8.0], &rows, 10.0, 99, &layout, [0, 0]);
        let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([f(4), f(5), f(6)], [1.0, 1.0, 1.0], "k' / k on the sun, times the strength");
        assert_eq!(f(56), shape.sh[0][0]);
        assert_eq!([f(56 + 36), f(56 + 37), f(56 + 38), f(56 + 39)], [1.0, 1.0, 1.0, 1.0]);
        assert_eq!(f(56 + 40), 0.25);
        let early = Work { full_passes: 4, ..live };
        let b = params_bytes(&early, [2.0, 4.0, 8.0], &rows, 10.0, 99, &layout, [0, 0]);
        let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
        assert_eq!([f(4), f(5), f(6), f(56 + 39)], [1.0, 2.0, 4.0, 0.0], "the reference: the fitted sun, no shape");
    }

    #[test]
    fn the_lamps_take_their_live_colour_and_state() {
        let fitted = [[2.0, 2.0, 2.0], [1.0, 0.5, 0.25]];
        assert_eq!(lamp_rows(&fitted, None), vec![[2.0, 2.0, 2.0, 0.0], [1.0, 0.5, 0.25, 0.0]]);
        let rows = lamp_rows(&fitted, Some(&[[0.0; 3]]));
        assert_eq!(rows, vec![[0.0; 4], [1.0, 0.5, 0.25, 0.0]], "the first off, the second past the list as fitted");
        let rows = lamp_rows(&fitted, Some(&[[1.0, 0.5, 0.0], [2.0; 3]]));
        assert_eq!(rows, vec![[2.0, 1.0, 0.0, 0.0], [2.0, 1.0, 0.5, 0.0]]);
    }

    /// The table and the extra words land where the layout says, as the
    /// shader reads them.
    #[test]
    fn the_layout_places_lamps_clusters_taps_and_texels() {
        let s = file::Surfel { position: [0.0; 3], normal: [0.0, 0.0, 1.0], rho: [0.5; 3], lit: true, cluster: 0, sky: 0, glow: [0.0; 3] };
        let lb = file::LiveBounce {
            state_hash: content_hash::Sha256([0; 32]),
            to_sun: [0.0, 0.0, 1.0],
            k: [1.0; 3],
            surfels: vec![s, s],
            offsets: vec![0, 0, 0],
            links: Vec::new(),
            gathers: vec![0, 0],
            gather_words: Vec::new(),
            pages: Vec::new(),
            lamps: vec![[3.0, 2.0, 1.0]],
            lamp_rows: vec![0, 1, 1],
            lamp_words: vec![file::lamp(0, 0.5)],
            tap_rows: vec![0, 1],
            tap_words: vec![file::lamp(0, 0.25)],
            texel_sky: vec![file::sky_word([0.0, 0.0, 1.0], 1.0)],
            texel_cluster: vec![0],
            texel_fill: vec![[0.5; 3]],
            texel_normal: vec![file::normal_word([0.0, 0.0, 1.0])],
            clusters: vec![file::ClusterLight { sky: [0.1, 0.2, 0.3], key: 1.5 }],
            water: vec![file::WaterPatch { position: [1.0, 2.0, 3.0], normal: [0.0, 0.0, 1.0], lit: true, cluster: 0 }],
            water_rows: vec![0, 1, 1, 1],
            water_words: vec![file::lamp(0, 0.5)],
            water_dirs: vec![file::sky_word([0.0, 0.0, 1.0], 1.0)],
            tint: [1.0; 3],
            meter_ref: -1.0,
        };
        let layout = Layout::of(&lb);
        let table = layout.table(&lb);
        assert_eq!(table[0], [-1.0, 1.0, 0.0, 0.0], "the meter starts at the bake's, auto 1");
        assert_eq!(table[layout.table_at[1] as usize], [3.0, 2.0, 1.0, 0.0]);
        assert_eq!(table[layout.table_at[2] as usize], [0.1, 0.2, 0.3, 1.5]);
        assert_eq!(table.len() as u32, layout.table_at[2] + layout.table_at[3]);
        let extra = Layout::extra(&lb);
        assert_eq!(&extra[..3], &[0, 1, 1], "surfel lamp rows first");
        assert_eq!(extra[layout.extra_at[0] as usize], file::lamp(0, 0.5));
        assert_eq!(&extra[layout.extra_at[1] as usize..][..2], &[0, 1]);
        assert_eq!(extra[layout.extra_at[2] as usize], file::lamp(0, 0.25));
        let info = layout.extra_at[3] as usize;
        assert_eq!(extra[info], lb.texel_sky[0]);
        assert_eq!(extra[info + 1], 0);
        assert_eq!(level_packs::lightmap_bundle::rgb9e5_unpack(extra[info + 2]), [0.5; 3]);
        let [rows, words, dirs, patches] = layout.water_at.map(|a| a as usize);
        assert_eq!(rows, info + 3, "the water follows the texels");
        assert_eq!(&extra[rows..rows + 4], &[0, 1, 1, 1]);
        assert_eq!(extra[words], file::lamp(0, 0.5));
        assert_eq!(extra[dirs], lb.water_dirs[0]);
        assert_eq!(f32::from_bits(extra[patches + 2]), 3.0);
        assert_eq!(&extra[patches + 3..patches + 4], &[0], "its cluster");
        assert_eq!(extra[patches + 7], 1, "lit");
        assert_eq!(extra.len(), patches + 8);
        let no_water = file::LiveBounce { water: Vec::new(), water_rows: Vec::new(), water_words: Vec::new(), water_dirs: Vec::new(), ..lb.clone() };
        assert_eq!(Layout::of(&no_water).water_at, [0; 4]);
        assert_eq!(Layout::extra(&no_water).len(), info + 3, "a file with no water adds no words");
    }

    /// A page's normal texels cover its grid: each grid texel with a
    /// gather holds that gather's normal word and the rest zero, where the
    /// arm lights on the geometric normal; a file without normals has none.
    #[test]
    fn the_normal_texels_cover_the_grid_with_each_gathers_normal() {
        let up = file::normal_word([0.0, 0.0, 1.0]);
        let lb = file::LiveBounce {
            state_hash: content_hash::Sha256([0; 32]),
            to_sun: [0.0, 0.0, 1.0],
            k: [1.0; 3],
            surfels: Vec::new(),
            offsets: vec![0],
            links: Vec::new(),
            gathers: vec![0, 0],
            gather_words: Vec::new(),
            pages: Vec::new(),
            lamps: Vec::new(),
            lamp_rows: vec![0],
            lamp_words: Vec::new(),
            tap_rows: vec![0, 0],
            tap_words: Vec::new(),
            texel_sky: vec![0],
            texel_cluster: vec![file::NO_CLUSTER],
            texel_fill: vec![[0.0; 3]],
            texel_normal: vec![up],
            clusters: Vec::new(),
            water: Vec::new(),
            water_rows: Vec::new(),
            water_words: Vec::new(),
            water_dirs: Vec::new(),
            tint: [1.0; 3],
            meter_ref: 0.0,
        };
        let page = file::Page { page: 0, grid: [3, 2], crop: [1, 1, 2, 1], texels: vec![0, file::NO_GATHER] };
        let words = normal_texels(&lb, &page).unwrap();
        assert_eq!(words.len(), 6);
        assert_eq!(words[4], up, "grid texel (1, 1) holds gather 0's normal");
        assert_eq!(words.iter().filter(|&&w| w != 0).count(), 1);
        let none = file::LiveBounce { texel_normal: Vec::new(), ..lb };
        assert_eq!(normal_texels(&none, &page), None, "no normals: the arm keeps the geometric one");
    }

    #[test]
    fn the_params_pick_the_mode() {
        set_enabled(1.0);
        set_view(0.0);
        note_lighting(false);
        assert_eq!(mode(), Mode::Drawn, "outside Dynamic: the baked ambient with the sun's bounce moved");
        assert_eq!(exposure(), None);
        note_lighting(true);
        assert_eq!(mode(), Mode::Live, "Dynamic: Bright Dynamic");
        assert!(exposure().is_some());
        // `gi.bounce` and the bounce view never put a baked ambient under Dynamic back.
        set_view(0.0);
        assert_eq!(mode(), Mode::Live, "Dynamic is live whatever the params");
        set_view(1.0);
        assert_eq!(mode(), Mode::Alone);
        set_enabled(0.0);
        assert_eq!(mode(), Mode::Alone, "gi.bounce 0 under Dynamic: still no baked ambient");
        set_view(0.0);
        assert_eq!(mode(), Mode::Live, "gi.bounce 0 under Dynamic draws the live light");
        note_lighting(false);
        assert_eq!(mode(), Mode::Off, "outside Dynamic with gi.bounce 0: the bundle's ambient");
        set_enabled(1.0);
        set_view(0.0);
    }

    /// Lighting Dynamic, with the live bounce file (the passes run) or
    /// without (the pages' ambient is the sky term, `sky_visibility`),
    /// never picks a mode whose pages hold the bundle's baked `ambient`,
    /// whatever `gi.bounce` and the bounce view say; other values still do.
    #[test]
    fn dynamic_never_picks_a_baked_ambient() {
        for enabled in [false, true] {
            for alone in [false, true] {
                let m = mode_of(true, enabled, alone);
                assert!(matches!(m, Mode::Live | Mode::Alone), "Dynamic, gi.bounce {enabled}, view {alone}: {m:?}");
            }
        }
        assert_eq!(mode_of(false, false, false), Mode::Off);
        assert_eq!(mode_of(false, false, true), Mode::Off, "off wins over the view outside Dynamic");
        assert_eq!(mode_of(false, true, false), Mode::Drawn);
        assert_eq!(mode_of(false, true, true), Mode::Alone);
    }

    #[test]
    fn the_dials_hold_their_ranges_and_refuse_nan() {
        set_sky(2.0);
        set_bounces(2.6);
        set_floor(f32::NAN);
        set_term(9.0);
        let k = knobs();
        assert_eq!((k.sky, k.bounces, k.floor, k.view), (2.0, 3, 0.03, 5));
        set_bounces(99.0);
        assert_eq!(knobs().bounces, file::MAX_BOUNCES);
        set_sky(Knobs::default().sky);
        set_bounces(3.0);
        set_term(0.0);
        assert_eq!(knobs(), Knobs::default());
    }
}
