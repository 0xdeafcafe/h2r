//! The live light of Lighting Dynamic (`.h2lb`,
//! docs/engine/native-render/lighting/live-bounce.md, "The live sun's
//! bounce", and dynamic-live-gi.md, "Bright Dynamic"): what Lighting
//! Dynamic needs to light a BSP's pages live, written by the bundle's bake
//! beside the bundle (`<state hash>.h2lb` beside `<state hash>.h2lm`), and
//! the CPU reference of the passes `native_render::live_bounce` runs.
//!
//! Two models share the surfels, links and gathers ([`Mode`]):
//!
//! | Mode | A texel draws |
//! |---|---|
//! | [`Mode::Live`] (`gi.live` 1) | `max(floor, key * auto * (E_sky + E + E_lamps + F))`: the sky through the texel's sky visibility, the gather of the surfels lit by sun, sky, placed lights and glow, the lamp taps and the fill. The bundle's `ambient` is not read |
//! | [`Mode::Drawn`] (`gi.live` 0) | `ambient + (E_live - E_ref)`, `E` over the sun alone: the first sun's bounce moved, everything else baked |
//!
//! | Pass | Per | Does |
//! |---|---|---|
//! | Relight | every surfel, every working frame | `R = rho * (D + I) + M`, `D` the sun's `k * scale * max(0, n . l) * V` (plus, live, the sky's `o * C` and the placed lights' footprints), `M` the glow |
//! | Bounce | every surfel, every working frame ([`BOUNCE_SLICES`] is 1) | `I = sum of w * R[sender]` over the surfel's links |
//! | Meter | every surfel, live | the log-mean of `D + I` against the bake's ([`LiveBounce::meter_ref`]): `auto` |
//! | Receive | every page (a burst, and the frame that settles) or a slice ([`RECEIVE_SLICES`]) | each covered texel's light |
//!
//! File: [`MAGIC`], the version (u32 LE), then the fields of [`LiveBounce`]
//! in order, little-endian; [`LiveBounce::write`] puts those bytes in a zstd
//! frame ([`crate::frame`]) and [`LiveBounce::read`] takes one or bare.
use std::path::Path;

use content_hash::Sha256;

/// The first four bytes of the file.
pub const MAGIC: [u8; 4] = *b"H2LB";
/// The layout this code writes and reads. Version 3: Bright Dynamic's sky
/// visibility, lamp taps and footprints, glow, fill and cluster keys;
/// version 4: the water patches and each surfel's and gather's water taps;
/// version 5: each gather's smooth shading normal ([`normal_word`]), which
/// the arm lights the live sun's facing on; older versions are refused.
pub const VERSION: u32 = 5;
/// The file's extension, beside the bundle's (`lightmap_bundle::EXTENSION`).
pub const EXTENSION: &str = "h2lb";
/// [`Page::texels`]' word for a texel with no gather.
pub const NO_GATHER: u32 = u32::MAX;
/// Bits of a link's or a gather's word that name its surfel.
pub const SURFEL_BITS: u32 = 20;
/// The most surfels a file may hold (`1 << SURFEL_BITS`).
pub const MAX_SURFELS: usize = 1 << SURFEL_BITS;
/// A gather word's weight is stored over this many steps in its top 12 bits.
pub const TAP_STEPS: u32 = 4095;
/// A link's weight unit, as the transport stores it: `(units + 1) / 256`.
pub const LINK_STEPS: f32 = 256.0;
/// The most placed lights a lamp word names (its low 16 bits).
pub const MAX_LAMPS: usize = 1 << 16;
/// The most lamp taps a texel keeps.
pub const MAX_TAPS: usize = 8;
/// The most water patches a file holds (a water word's low 16 bits).
pub const MAX_WATER: usize = 1 << 16;
/// The most water taps a surfel or a texel keeps.
pub const MAX_WATER_TAPS: usize = 6;
/// Water's reflectance looking straight down (about 2%).
pub const WATER_F0: f32 = 0.02;
/// The exponent of the sun's glint on water: the lobe of the reflected
/// sun, `(N + 1) / 2 * cos^N` as an exitance.
pub const WATER_SHARPNESS: f32 = 48.0;
/// Every working frame bounces one of this many interleaved slices of the
/// surfels: 1, every surfel. A full pass of the links costs less than the
/// pages' receive, and each frame a pass nearer the fixed point is what
/// settles a change in [`SETTLE_PASSES`] frames
/// (docs/engine/native-render/notes/2026-12-08-live-bounce-speed.md).
pub const BOUNCE_SLICES: u32 = 1;
/// A trickle frame receives one of this many slices of the pages; a burst
/// frame and the frame a change settles on receive every page.
pub const RECEIVE_SLICES: u32 = 8;
/// Bounce passes a change takes to settle: on Coagulation 12 passes from
/// another sun's fixed point leave every surfel within 0.03% of the new
/// one (8 within 0.5%).
pub const SETTLE_PASSES: u32 = 12;
/// Working frames after the last change of the sun, the strength or the
/// mode before the passes stop under [`Mode::Drawn`] and [`Mode::Alone`]:
/// a bounce of every surfel each, the last receiving every page.
pub const SETTLE_FRAMES: u32 = SETTLE_PASSES / BOUNCE_SLICES;
/// Under [`Mode::Live`], the trickle's frames after the burst: with the
/// default burst (`gi.bounces` 3), [`SETTLE_PASSES`] in all.
pub const TRICKLE_FRAMES: u32 = 9;
/// The most bounce passes a burst runs (`gi.bounces`).
pub const MAX_BOUNCES: u32 = 8;
/// Full bounce passes the reference phase runs at the baked sun: on
/// Coagulation 16 leave every surfel within 0.005% of the fixed point.
pub const REFERENCE_PASSES: u32 = 16;
/// Of those, the passes one frame runs.
pub const REFERENCE_PER_FRAME: u32 = 4;
/// The bounce colour's ceiling under `gi.bounce.gain`, so the series
/// cannot diverge (`light_bake::solve::MAX_REFLECTANCE`).
pub const MAX_RHO: f32 = 0.95;
/// The least luminance the meter and the key take the log of, page units
/// (a quarter of a stored step).
pub const METER_FLOOR: f32 = 1.0e-3;
/// The range auto exposure moves in (dynamic-live-gi.md, "Staying bright").
pub const AUTO_RANGE: (f32, f32) = (0.7, 2.5);
/// The range a cluster's key is held in.
pub const KEY_RANGE: (f32, f32) = (0.5, 2.0);
/// A cluster word for no cluster.
pub const NO_CLUSTER: u32 = u32::MAX;

/// A sender of bounce light: the transport's surfel with its bounce colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surfel {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    /// The bounce colour: the surfel's albedo times the fit's gain, held
    /// under the solve's ceiling (`light_bake::solve::reflectance`).
    pub rho: [f32; 3],
    /// Its cluster's lighting sky is the first sun's: the sun lights it.
    pub lit: bool,
    /// Its cluster: an index into [`LiveBounce::clusters`], or [`NO_CLUSTER`].
    pub cluster: u32,
    /// Its sky visibility ([`sky_word`]): where the open sky is and how
    /// much of it the surfel's rays reach.
    pub sky: u32,
    /// The light it emits, page units (exitance): its material's glow at
    /// the fitted scale of its glow group.
    pub glow: [f32; 3],
}

/// A piece of water surface that sends the sun's and the sky's reflection
/// to what sees it (live-bounce.md, "Water").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterPatch {
    pub position: [f32; 3],
    /// Unit, facing up out of the water.
    pub normal: [f32; 3],
    /// Its cluster is lit by the first sun, as [`Surfel::lit`].
    pub lit: bool,
    /// Its cluster: an index into [`LiveBounce::clusters`], or [`NO_CLUSTER`].
    pub cluster: u32,
}

/// One retail page's texels: for each texel of `crop` (row-major), the
/// gather its light is read from ([`LiveBounce::gather`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    /// The retail page number (`LightmapKey::page`).
    pub page: u32,
    /// The receivers' grid over the page, in texels: the retail page's
    /// level 0, or level 1 where the transport took its receivers there.
    pub grid: [u32; 2],
    /// `[x, y, w, h]` in grid texels: the rectangle that holds every texel
    /// with a gather.
    pub crop: [u32; 4],
    /// `crop`'s `w * h` texels, each a gather's index; a texel with none is
    /// [`NO_GATHER`].
    pub texels: Vec<u32>,
}

impl Page {
    /// The gather of grid texel `(x, y)`, when it lies in the crop and has
    /// one.
    pub fn gather_at(&self, x: u32, y: u32) -> Option<u32> {
        let [cx, cy, cw, ch] = self.crop;
        if x < cx || y < cy || x >= cx + cw || y >= cy + ch {
            return None;
        }
        self.texels.get(((y - cy) * cw + (x - cx)) as usize).copied().filter(|&g| g != NO_GATHER)
    }

    /// The grid texel a texel `(x, y)` of a `size` page of the bundle
    /// lies in.
    pub fn grid_of(&self, x: u32, y: u32, size: [u32; 2]) -> (u32, u32) {
        let g = |v: u32, n: u32, gn: u32| ((u64::from(v) * u64::from(gn)) / u64::from(n.max(1))) as u32;
        (g(x, size[0], self.grid[0]), g(y, size[1], self.grid[1]))
    }

    /// The grid texels a texel `(x, y)` of a `size` page of the bundle
    /// reads its light from, with their bilinear weights: the texel's
    /// centre on the grid between the four grid centres about it, so a
    /// grid coarser than the page (level 1) draws a smooth ramp, not
    /// 2 by 2 steps. Taps with no gather ([`Self::gather_at`]) drop out and
    /// the rest are scaled to sum to 1; `None` where none has one. On a grid
    /// the page's size every texel reads its own grid texel alone.
    /// `live_bounce.wgsl`'s `cs_receive` does the same.
    pub fn grid_taps(&self, x: u32, y: u32, size: [u32; 2]) -> Option<Vec<(u32, f32)>> {
        let at = |v: u32, n: u32, gn: u32| (v as f32 + 0.5) * gn as f32 / n.max(1) as f32 - 0.5;
        let (fx, fy) = (at(x, size[0], self.grid[0]), at(y, size[1], self.grid[1]));
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let mut taps = Vec::with_capacity(4);
        for (dy, wy) in [(0, 1.0 - ty), (1, ty)] {
            for (dx, wx) in [(0, 1.0 - tx), (1, tx)] {
                let w = wx * wy;
                let (gx, gy) = (x0 as i64 + dx, y0 as i64 + dy);
                if w <= 0.0 || gx < 0 || gy < 0 {
                    continue;
                }
                if let Some(g) = self.gather_at(gx as u32, gy as u32) {
                    taps.push((g, w));
                }
            }
        }
        let sum: f32 = taps.iter().map(|t| t.1).sum();
        if sum <= 0.0 {
            return None;
        }
        Some(taps.into_iter().map(|(g, w)| (g, w / sum)).collect())
    }

    /// The page laid out as the bundle's repacked page is
    /// (gpu-lightmaps.md, "Repacked charts"): the same grid, each grid
    /// texel taking the gather of the retail point its centre comes from
    /// under its chart (`charts`, this page's, of a retail page of
    /// `retail` texels on a bundle page of `bundle`). A texel in the
    /// gutter within [`crate::lightmap_bundle::packed::REACH`] bundle
    /// texels of a chart takes that chart's nearest point, so the edge
    /// filters against its own light. No charts: the page as it is.
    pub fn repacked(&self, charts: &[crate::lightmap_bundle::ChartRemap], retail: [u32; 2], bundle: [u32; 2]) -> Page {
        if charts.is_empty() {
            return self.clone();
        }
        let [gw, gh] = self.grid;
        let reach = crate::lightmap_bundle::packed::REACH as f32;
        let mut full = vec![NO_GATHER; (gw as usize) * (gh as usize)];
        for y in 0..gh {
            for x in 0..gw {
                // The centre, in bundle texels.
                let p = [(x as f32 + 0.5) * bundle[0] as f32 / gw.max(1) as f32, (y as f32 + 0.5) * bundle[1] as f32 / gh.max(1) as f32];
                let near = charts
                    .iter()
                    .map(|c| {
                        let [x0, y0, x1, y1] = c.placed().map(|v| v as f32);
                        let q = [p[0].clamp(x0, x1), p[1].clamp(y0, y1)];
                        ((p[0] - q[0]).abs().max((p[1] - q[1]).abs()), q, c)
                    })
                    .filter(|(d, _, _)| *d <= reach)
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                let Some((_, q, c)) = near else { continue };
                let uv = c.unmap_uv([q[0] / bundle[0] as f32, q[1] / bundle[1] as f32], retail, bundle);
                // Inside the chart's own retail texels, half a grid texel in.
                let [rx0, ry0, rx1, ry1] = c.rect.map(|v| v as f32);
                let inside = |v: f32, lo: f32, hi: f32, n: u32, g: u32| {
                    let half = 0.5 * n as f32 / g.max(1) as f32;
                    (v * n as f32).clamp(lo + half.min(0.5 * (hi - lo)), hi - half.min(0.5 * (hi - lo))) / n as f32
                };
                let uv = [inside(uv[0], rx0, rx1, retail[0], gw), inside(uv[1], ry0, ry1, retail[1], gh)];
                let g = |v: f32, n: u32| ((v * n as f32).floor().max(0.0) as u32).min(n.saturating_sub(1));
                if let Some(gather) = self.gather_at(g(uv[0], gw), g(uv[1], gh)) {
                    full[(y * gw + x) as usize] = gather;
                }
            }
        }
        let mut crop: Option<[u32; 4]> = None;
        for y in 0..gh {
            for x in 0..gw {
                if full[(y * gw + x) as usize] != NO_GATHER {
                    crop = Some(match crop {
                        None => [x, y, x + 1, y + 1],
                        Some([x0, y0, x1, y1]) => [x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1)],
                    });
                }
            }
        }
        let [x0, y0, x1, y1] = crop.unwrap_or([0, 0, 0, 0]);
        let mut texels = Vec::with_capacity(((x1 - x0) * (y1 - y0)) as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                texels.push(full[(y * gw + x) as usize]);
            }
        }
        Page { page: self.page, grid: self.grid, crop: [x0, y0, x1 - x0, y1 - y0], texels }
    }
}

/// A cluster's live light: the flat sky it sees and its key.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClusterLight {
    /// The cluster's sky as a uniform dome, page units (exitance): the
    /// fitted sky's cosine-weighted mean over the upper hemisphere, times
    /// the recipe's sky gain. Black for a cluster with no sky.
    pub sky: [f32; 3],
    /// The baked key (dynamic-live-gi.md, "Staying bright"): the log-mean
    /// of the fit's light over the cluster's texels over that of the live
    /// light at the authored state, held in [`KEY_RANGE`].
    pub key: f32,
}

/// One BSP's live light.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveBounce {
    /// The bundle it was baked with: refused beside any other.
    pub state_hash: Sha256,
    /// The first sun's baked direction, towards the sun
    /// (`lightmap_bundle::Sun::direction`).
    pub to_sun: [f32; 3],
    /// The first sun's `k`, page units (`lightmap_bundle::Sun::colour`).
    pub k: [f32; 3],
    pub surfels: Vec<Surfel>,
    /// Each surfel's links in compressed rows: surfel `i`'s are
    /// `links[offsets[i]..offsets[i + 1]]`, each [`link`].
    pub offsets: Vec<u32>,
    pub links: Vec<u32>,
    /// The texels' gathers in compressed rows: gather `g`'s words are
    /// `gather_words[gathers[g]..gathers[g + 1]]`, each [`tap`]: a surfel
    /// and the share of a receiver's rays that met it.
    pub gathers: Vec<u32>,
    pub gather_words: Vec<u32>,
    pub pages: Vec<Page>,
    /// Each placed light's strength, page units: irradiance on a surface
    /// facing it at a share of 1 (its definition's fitted scale).
    pub lamps: Vec<[f32; 3]>,
    /// Each surfel's placed lights in compressed rows (the transport's
    /// footprints): surfel `i`'s are
    /// `lamp_words[lamp_rows[i]..lamp_rows[i + 1]]`, each [`lamp`].
    pub lamp_rows: Vec<u32>,
    pub lamp_words: Vec<u32>,
    /// Each gather's lamp taps in compressed rows, at most [`MAX_TAPS`]:
    /// the placed lights that reach the texel's receiver and their exact
    /// direct share, shadow ray and all ([`lamp`]).
    pub tap_rows: Vec<u32>,
    pub tap_words: Vec<u32>,
    /// Per gather: its sky visibility ([`sky_word`]), its cluster and its
    /// fill (page units: the light retail holds that the fitted sources
    /// leave out, with its own bounce).
    pub texel_sky: Vec<u32>,
    pub texel_cluster: Vec<u32>,
    pub texel_fill: Vec<[f32; 3]>,
    /// Per gather: its receiver's smooth shading normal in the world frame
    /// ([`normal_word`]), the normal the bake's tangent frame is about.
    /// Under Dynamic the arm lights the live sun's facing on it, so a
    /// faceted surface takes the sun as one smooth surface
    /// (live-sun-facing.md, "The facing").
    pub texel_normal: Vec<u32>,
    pub clusters: Vec<ClusterLight>,
    /// The water patches ([`WaterPatch`]).
    pub water: Vec<WaterPatch>,
    /// Water taps in compressed rows over the surfels, then the gathers
    /// (row `n + g` is gather `g`'s); empty for a file with no water.
    /// Each word is a [`lamp`] word naming a patch and its share (the
    /// receiver's form factor to it, shadow ray and all); `water_dirs`
    /// holds beside each a [`sky_word`] of the unit direction from the
    /// patch to the receiver.
    pub water_rows: Vec<u32>,
    pub water_words: Vec<u32>,
    pub water_dirs: Vec<u32>,
    /// The floor's colour: the mean of the clusters' skies with its largest
    /// channel 1 (white with no sky).
    pub tint: [f32; 3],
    /// The log-mean of `D + I` over the surfels at the authored state
    /// ([`meter`]): what auto exposure holds the live meter to.
    pub meter_ref: f32,
}

/// A link's word: the sender and the weight in `1 / 256` steps, `units`
/// 1 to 256 (the transport's word without its gate).
pub fn link(sender: u32, units: u32) -> u32 {
    debug_assert!((sender as usize) < MAX_SURFELS && (1..=256).contains(&units));
    sender | (units - 1) << SURFEL_BITS
}

/// A link's or gather word's surfel.
pub fn surfel_of(word: u32) -> usize {
    (word & ((1 << SURFEL_BITS) - 1)) as usize
}

/// A link's weight.
pub fn link_weight(word: u32) -> f32 {
    (((word >> SURFEL_BITS) & 0xff) + 1) as f32 / LINK_STEPS
}

/// A gather's word: the surfel and the weight, 0 to 1, in [`TAP_STEPS`].
pub fn tap(surfel: u32, weight: f32) -> u32 {
    debug_assert!((surfel as usize) < MAX_SURFELS);
    let w = (weight.clamp(0.0, 1.0) * TAP_STEPS as f32).round() as u32;
    surfel | w << SURFEL_BITS
}

/// A gather word's weight.
pub fn tap_weight(word: u32) -> f32 {
    (word >> SURFEL_BITS) as f32 / TAP_STEPS as f32
}

/// A lamp word: the placed light (low 16 bits) and its share at unit
/// strength, 0 to 1, as unorm16 (high 16 bits).
pub fn lamp(light: u32, share: f32) -> u32 {
    debug_assert!((light as usize) < MAX_LAMPS);
    let s = (share.clamp(0.0, 1.0) * 65535.0).round() as u32;
    (light & 0xffff) | s << 16
}

/// A lamp word's light.
pub fn lamp_of(word: u32) -> usize {
    (word & 0xffff) as usize
}

/// A lamp word's share.
pub fn lamp_share(word: u32) -> f32 {
    (word >> 16) as f32 / 65535.0
}

/// A sky visibility word (dynamic-live-gi.md, "Sky light"): the bent
/// direction `bent` (world frame, its length the share of the open rays
/// that agree with it) as three snorm8, and the openness `open` (the
/// cosine-weighted share of rays that leave the level) as unorm8.
pub fn sky_word(bent: [f32; 3], open: f32) -> u32 {
    let b = bent.map(|v| u32::from(crate::lightmap_bundle::snorm8_pack(v) as u8));
    let o = (open.clamp(0.0, 1.0) * 255.0).round() as u32;
    b[0] | b[1] << 8 | b[2] << 16 | o << 24
}

/// A sky word's openness, 0 to 1.
pub fn openness(word: u32) -> f32 {
    (word >> 24) as f32 / 255.0
}

/// The share of the open sky a point with none in view still takes (the
/// underside of an overhang, a ledge's shade): the sky reaches it round the
/// rock and by the rock's own bounce, which the gathers lose where a surfel's
/// cell sits under the surface (dead surfels) and the sky senders are
/// left out. Retail's shade there is lit rock. A **Guess**; `live_bounce.wgsl`
/// carries the same number (`SKY_OCCLUDED`).
pub const SKY_OCCLUDED: f32 = 0.25;

/// A sky word's openness for the sky term: [`openness`] held at
/// [`SKY_OCCLUDED`] or over. A cluster with no sky has a black `C`, so
/// sealed rooms stay dark.
pub fn sky_open(word: u32) -> f32 {
    openness(word).max(SKY_OCCLUDED)
}

/// A sky word's bent direction.
pub fn bent(word: u32) -> [f32; 3] {
    [0, 8, 16].map(|s| crate::lightmap_bundle::snorm8_unpack(((word >> s) & 0xff) as u8 as i8))
}

/// A normal word: the unit vector `n` (world frame) as three snorm8 in the
/// low bytes and 127 in the top one, so an `Rgba8Snorm` texel of it reads
/// `(n, 1)` and a texel with none `(0, 0, 0, 0)`. A zero `n` is the zero
/// word.
pub fn normal_word(n: [f32; 3]) -> u32 {
    let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    if l.is_nan() || l <= 1e-12 {
        return 0;
    }
    let b = n.map(|v| u32::from(crate::lightmap_bundle::snorm8_pack(v / l) as u8));
    b[0] | b[1] << 8 | b[2] << 16 | 127 << 24
}

/// A normal word's vector, unit; `None` for the zero word.
pub fn normal_of(word: u32) -> Option<[f32; 3]> {
    if word >> 24 == 0 {
        return None;
    }
    let v = [0, 8, 16].map(|s| crate::lightmap_bundle::snorm8_unpack(((word >> s) & 0xff) as u8 as i8));
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (l > 1e-6).then(|| v.map(|c| c / l))
}

/// Luminance of linear RGB (Rec. 709).
pub fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// The meter (dynamic-live-gi.md, "Staying bright"): the mean over the
/// surfels of `ln(max(luminance(D + I), METER_FLOOR))`. Surfels are cells
/// of one grid, so each weighs the same.
pub fn meter(e: &[[f32; 3]]) -> f32 {
    if e.is_empty() {
        return 0.0;
    }
    e.iter().map(|&c| luminance(c).max(METER_FLOOR).ln()).sum::<f32>() / e.len() as f32
}

#[derive(Debug, thiserror::Error)]
pub enum LiveBounceError {
    #[error("{path}: {source}")]
    Io { path: std::path::PathBuf, source: std::io::Error },
    #[error("not a live bounce file")]
    Magic,
    #[error("live bounce version {0}, this build reads {VERSION}: bake the BSP again")]
    Outdated(u32),
    #[error("the live bounce file is truncated")]
    Truncated,
    #[error("the live bounce file is malformed: {0}")]
    Malformed(&'static str),
}

/// Compressed rows over `count` items into `words` words are well formed.
fn rows_ok(rows: &[u32], count: usize, words: usize) -> bool {
    rows.len() == count + 1
        && rows.first() == Some(&0)
        && rows.windows(2).all(|w| w[0] <= w[1])
        && rows.last().map(|&l| l as usize) == Some(words)
}

/// Row `i` of compressed rows `rows` over `words`; empty past the end.
fn row<'a>(rows: &[u32], words: &'a [u32], i: usize) -> &'a [u32] {
    match (rows.get(i), rows.get(i + 1)) {
        (Some(&a), Some(&b)) => words.get(a as usize..b as usize).unwrap_or(&[]),
        _ => &[],
    }
}

impl LiveBounce {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Vec::new();
        fn u32s(w: &mut Vec<u8>, v: u32) {
            w.extend_from_slice(&v.to_le_bytes());
        }
        fn f32s(w: &mut Vec<u8>, v: f32) {
            w.extend_from_slice(&v.to_le_bytes());
        }
        fn words(w: &mut Vec<u8>, v: &[u32]) {
            u32s(w, v.len() as u32);
            v.iter().for_each(|&x| u32s(w, x));
        }
        fn colours(w: &mut Vec<u8>, v: &[[f32; 3]]) {
            u32s(w, v.len() as u32);
            v.iter().flatten().for_each(|&x| f32s(w, x));
        }
        w.extend_from_slice(&MAGIC);
        u32s(&mut w, VERSION);
        w.extend_from_slice(&self.state_hash.0);
        self.to_sun.iter().chain(&self.k).for_each(|&v| f32s(&mut w, v));
        u32s(&mut w, self.surfels.len() as u32);
        for s in &self.surfels {
            s.position.iter().chain(&s.normal).chain(&s.rho).for_each(|&v| f32s(&mut w, v));
            w.push(u8::from(s.lit));
            u32s(&mut w, s.cluster);
            u32s(&mut w, s.sky);
            s.glow.iter().for_each(|&v| f32s(&mut w, v));
        }
        words(&mut w, &self.offsets);
        words(&mut w, &self.links);
        words(&mut w, &self.gathers);
        words(&mut w, &self.gather_words);
        u32s(&mut w, self.pages.len() as u32);
        for p in &self.pages {
            u32s(&mut w, p.page);
            p.grid.iter().chain(&p.crop).for_each(|&v| u32s(&mut w, v));
            words(&mut w, &p.texels);
        }
        colours(&mut w, &self.lamps);
        words(&mut w, &self.lamp_rows);
        words(&mut w, &self.lamp_words);
        words(&mut w, &self.tap_rows);
        words(&mut w, &self.tap_words);
        words(&mut w, &self.texel_sky);
        words(&mut w, &self.texel_cluster);
        colours(&mut w, &self.texel_fill);
        words(&mut w, &self.texel_normal);
        u32s(&mut w, self.clusters.len() as u32);
        for c in &self.clusters {
            c.sky.iter().for_each(|&v| f32s(&mut w, v));
            f32s(&mut w, c.key);
        }
        u32s(&mut w, self.water.len() as u32);
        for p in &self.water {
            p.position.iter().chain(&p.normal).for_each(|&v| f32s(&mut w, v));
            w.push(u8::from(p.lit));
            u32s(&mut w, p.cluster);
        }
        words(&mut w, &self.water_rows);
        words(&mut w, &self.water_words);
        words(&mut w, &self.water_dirs);
        self.tint.iter().for_each(|&v| f32s(&mut w, v));
        f32s(&mut w, self.meter_ref);
        w
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, LiveBounceError> {
        let mut r = Reader { b: bytes, at: 0 };
        if r.take(4)? != MAGIC {
            return Err(LiveBounceError::Magic);
        }
        let version = r.u32()?;
        if version != VERSION {
            return Err(LiveBounceError::Outdated(version));
        }
        let state_hash = Sha256(r.take(32)?.try_into().map_err(|_| LiveBounceError::Truncated)?);
        let to_sun = r.v3()?;
        let k = r.v3()?;
        let surfels = r.many(|r| {
            Ok(Surfel {
                position: r.v3()?,
                normal: r.v3()?,
                rho: r.v3()?,
                lit: r.take(1)?[0] != 0,
                cluster: r.u32()?,
                sky: r.u32()?,
                glow: r.v3()?,
            })
        })?;
        let offsets = r.many(Reader::u32)?;
        let links = r.many(Reader::u32)?;
        let gathers = r.many(Reader::u32)?;
        let gather_words = r.many(Reader::u32)?;
        let pages = r.many(|r| {
            let page = r.u32()?;
            let grid = [r.u32()?, r.u32()?];
            let crop = [r.u32()?, r.u32()?, r.u32()?, r.u32()?];
            let texels = r.many(Reader::u32)?;
            Ok(Page { page, grid, crop, texels })
        })?;
        let lamps = r.many(Reader::v3)?;
        let lamp_rows = r.many(Reader::u32)?;
        let lamp_words = r.many(Reader::u32)?;
        let tap_rows = r.many(Reader::u32)?;
        let tap_words = r.many(Reader::u32)?;
        let texel_sky = r.many(Reader::u32)?;
        let texel_cluster = r.many(Reader::u32)?;
        let texel_fill = r.many(Reader::v3)?;
        let texel_normal = r.many(Reader::u32)?;
        let clusters = r.many(|r| Ok(ClusterLight { sky: r.v3()?, key: r.f32()? }))?;
        let water = r.many(|r| Ok(WaterPatch { position: r.v3()?, normal: r.v3()?, lit: r.take(1)?[0] != 0, cluster: r.u32()? }))?;
        let water_rows = r.many(Reader::u32)?;
        let water_words = r.many(Reader::u32)?;
        let water_dirs = r.many(Reader::u32)?;
        let tint = r.v3()?;
        let meter_ref = r.f32()?;
        if r.at != bytes.len() {
            return Err(LiveBounceError::Malformed("trailing bytes"));
        }
        let lb = Self {
            state_hash,
            to_sun,
            k,
            surfels,
            offsets,
            links,
            gathers,
            gather_words,
            pages,
            lamps,
            lamp_rows,
            lamp_words,
            tap_rows,
            tap_words,
            texel_sky,
            texel_cluster,
            texel_fill,
            texel_normal,
            clusters,
            water,
            water_rows,
            water_words,
            water_dirs,
            tint,
            meter_ref,
        };
        lb.check()?;
        Ok(lb)
    }

    /// The rows, senders, gathers, crops, lamps and clusters agree with
    /// the surfels and with each other.
    fn check(&self) -> Result<(), LiveBounceError> {
        let n = self.surfels.len();
        if n > MAX_SURFELS {
            return Err(LiveBounceError::Malformed("more surfels than a word names"));
        }
        if !rows_ok(&self.offsets, n, self.links.len()) {
            return Err(LiveBounceError::Malformed("link rows disagree with the surfels"));
        }
        if self.links.iter().any(|&l| surfel_of(l) >= n) {
            return Err(LiveBounceError::Malformed("a link names a surfel outside the file"));
        }
        if self.gathers.first() != Some(&0)
            || self.gathers.windows(2).any(|w| w[0] > w[1])
            || self.gathers.last().map(|&l| l as usize) != Some(self.gather_words.len())
        {
            return Err(LiveBounceError::Malformed("gather rows disagree with their words"));
        }
        if self.gather_words.iter().any(|&t| surfel_of(t) >= n) {
            return Err(LiveBounceError::Malformed("a gather names a surfel outside the file"));
        }
        let count = self.gather_count();
        for p in &self.pages {
            let [cx, cy, cw, ch] = p.crop;
            if cx + cw > p.grid[0] || cy + ch > p.grid[1] || p.texels.len() != (cw * ch) as usize {
                return Err(LiveBounceError::Malformed("a page's crop disagrees with its texels"));
            }
            if p.texels.iter().any(|&g| g != NO_GATHER && g as usize >= count) {
                return Err(LiveBounceError::Malformed("a texel names a gather outside the file"));
            }
        }
        if self.lamps.len() > MAX_LAMPS {
            return Err(LiveBounceError::Malformed("more placed lights than a word names"));
        }
        if !rows_ok(&self.lamp_rows, n, self.lamp_words.len()) || !rows_ok(&self.tap_rows, count, self.tap_words.len()) {
            return Err(LiveBounceError::Malformed("lamp rows disagree with the surfels or the gathers"));
        }
        if self.lamp_words.iter().chain(&self.tap_words).any(|&w| lamp_of(w) >= self.lamps.len()) {
            return Err(LiveBounceError::Malformed("a lamp word names a light outside the file"));
        }
        if self.texel_sky.len() != count || self.texel_cluster.len() != count || self.texel_fill.len() != count || self.texel_normal.len() != count {
            return Err(LiveBounceError::Malformed("the texels' sky, cluster, fill or normal disagree with the gathers"));
        }
        if self.water.len() > MAX_WATER {
            return Err(LiveBounceError::Malformed("more water patches than a word names"));
        }
        if self.water_dirs.len() != self.water_words.len()
            || (self.water_rows.is_empty() && !self.water_words.is_empty())
            || (!self.water_rows.is_empty() && !rows_ok(&self.water_rows, n + count, self.water_words.len()))
        {
            return Err(LiveBounceError::Malformed("water rows disagree with the surfels, the gathers or the words"));
        }
        if self.water_words.iter().any(|&w| lamp_of(w) >= self.water.len()) {
            return Err(LiveBounceError::Malformed("a water word names a patch outside the file"));
        }
        let clusters = self.clusters.len();
        let named = |c: u32| c == NO_CLUSTER || (c as usize) < clusters;
        if !self.water.iter().all(|p| named(p.cluster)) {
            return Err(LiveBounceError::Malformed("a water patch's cluster outside the file"));
        }
        if !self.surfels.iter().all(|s| named(s.cluster)) || !self.texel_cluster.iter().all(|&c| named(c)) {
            return Err(LiveBounceError::Malformed("a cluster outside the file"));
        }
        Ok(())
    }

    /// How many gathers the file holds.
    pub fn gather_count(&self) -> usize {
        self.gathers.len().saturating_sub(1)
    }

    /// Gather `g`'s words, each [`tap`]: its receiver's links to surfels
    /// (live-bounce.md, "Gathers").
    pub fn gather(&self, g: u32) -> &[u32] {
        row(&self.gathers, &self.gather_words, g as usize)
    }

    /// Surfel `i`'s placed lights, each [`lamp`].
    pub fn surfel_lamps(&self, i: usize) -> &[u32] {
        row(&self.lamp_rows, &self.lamp_words, i)
    }

    /// Gather `g`'s lamp taps, each [`lamp`].
    pub fn taps(&self, g: u32) -> &[u32] {
        row(&self.tap_rows, &self.tap_words, g as usize)
    }

    /// Row `row` of the water taps (surfel `i` is row `i`, gather `g` row
    /// `surfels + g`): the words ([`lamp`]) and the directions beside them.
    pub fn water_taps(&self, row: usize) -> (&[u32], &[u32]) {
        (self::row(&self.water_rows, &self.water_words, row), self::row(&self.water_rows, &self.water_dirs, row))
    }

    /// Cluster `c`'s light; none (no sky, key 1) for no cluster.
    pub fn cluster(&self, c: u32) -> ClusterLight {
        self.clusters.get(c as usize).copied().unwrap_or(ClusterLight { sky: [0.0; 3], key: 1.0 })
    }

    /// Reads the file at `path`, in a zstd frame or bare.
    pub fn read(path: &Path) -> Result<Self, LiveBounceError> {
        let io = |source| LiveBounceError::Io { path: path.to_owned(), source };
        let bytes = crate::frame::unpack(std::fs::read(path).map_err(io)?).map_err(io)?;
        Self::from_bytes(&bytes)
    }

    /// Writes the file at `path` in a zstd frame ([`crate::frame`]), staged
    /// beside it and renamed.
    pub fn write(&self, path: &Path) -> Result<(), LiveBounceError> {
        let io = |source| LiveBounceError::Io { path: path.to_owned(), source };
        let tmp = path.with_extension("h2lb.tmp");
        std::fs::write(&tmp, crate::frame::pack(&self.to_bytes()).map_err(io)?).map_err(io)?;
        std::fs::rename(&tmp, path).map_err(io)
    }

    /// The live bounce beside the bundle at `bundle`.
    pub fn path_beside(bundle: &Path) -> std::path::PathBuf {
        bundle.with_extension(EXTENSION)
    }

    /// The smallest box that holds every surfel, `[min, max]`.
    pub fn bounds(&self) -> Option<[[f32; 3]; 2]> {
        let mut it = self.surfels.iter().map(|s| s.position);
        let first = it.next()?;
        Some(it.fold([first, first], |[lo, hi], p| {
            [std::array::from_fn(|i| lo[i].min(p[i])), std::array::from_fn(|i| hi[i].max(p[i]))]
        }))
    }
}

struct Reader<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], LiveBounceError> {
        let s = self.b.get(self.at..self.at + n).ok_or(LiveBounceError::Truncated)?;
        self.at += n;
        Ok(s)
    }
    fn u32(&mut self) -> Result<u32, LiveBounceError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().map_err(|_| LiveBounceError::Truncated)?))
    }
    fn f32(&mut self) -> Result<f32, LiveBounceError> {
        Ok(f32::from_bits(self.u32()?))
    }
    fn v3(&mut self) -> Result<[f32; 3], LiveBounceError> {
        Ok([self.f32()?, self.f32()?, self.f32()?])
    }
    fn many<T>(&mut self, mut f: impl FnMut(&mut Self) -> Result<T, LiveBounceError>) -> Result<Vec<T>, LiveBounceError> {
        let n = self.u32()? as usize;
        if n > self.b.len() {
            return Err(LiveBounceError::Malformed("an impossible count"));
        }
        (0..n).map(|_| f(self)).collect()
    }
}

/// What the passes draw into the live `ambient` (`render.param`
/// `gi.bounce`, `gi.bounce.view` and `gi.live`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Bright Dynamic (`gi.live` 1): every texel's light solved live, the
    /// bundle's `ambient` unread.
    #[default]
    Live,
    /// The bundle's `ambient` with the sun's bounce moved to the live sun
    /// (`gi.live` 0).
    Drawn,
    /// The live sun's bounce alone, nothing else.
    Alone,
    /// Off: the bundle's `ambient` as baked.
    Off,
}

impl Mode {
    /// The word the passes read.
    pub fn word(self) -> u32 {
        match self {
            Mode::Drawn => 0,
            Mode::Alone => 1,
            Mode::Off => 2,
            Mode::Live => 3,
        }
    }
}

/// Bright Dynamic's dials (dynamic-live-gi.md, "Dials"): the `gi.*`
/// `render.param`s the solve and the receive read. A change of any starts
/// a burst.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Knobs {
    /// `gi.sky`: the sky term's strength.
    pub sky: f32,
    /// `gi.lamps`: the placed lights' strength.
    pub lamps: f32,
    /// `gi.glow`: the glowing materials' strength.
    pub glow: f32,
    /// `gi.fill`: the fill's share.
    pub fill: f32,
    /// `gi.floor`: the least light, page units, in the floor's tint.
    pub floor: f32,
    /// `gi.bounce.gain`: the bounce colour's scale, held under [`MAX_RHO`].
    pub gain: f32,
    /// `gi.bounces`: bounce passes a burst runs, at most [`MAX_BOUNCES`].
    pub bounces: u32,
    /// `gi.exposure.auto`: auto exposure on.
    pub auto: bool,
    /// `gi.view`: 0 all; one term alone: 1 sky, 2 bounce, 3 lamps, 4 fill,
    /// 5 the texel's exposure (`key * auto`) as grey.
    pub view: u32,
    /// `gi.water`: the light water reflects onto its surroundings (the
    /// sun's glint and the sky's mirror image), 0 off.
    pub water: f32,
    /// The live sky's shape (slice 2, "Sky light"): `None` is slice 1's
    /// flat dome and the fitted sun.
    pub shape: Option<SkyShape>,
}

impl Default for Knobs {
    fn default() -> Self {
        Self { sky: 1.5, lamps: 3.0, glow: 2.5, fill: 1.0, floor: 0.03, gain: 1.0, bounces: 3, auto: true, view: 0, water: 1.0, shape: None }
    }
}

/// The live sky (dynamic-live-gi.md, "Sky light"): the atmosphere's
/// radiance as quadratic SH a channel (`native_render::atmosphere`), what
/// an open floor saw of it at the authored sun, the clouds' dimming and
/// the sun's colour change. A cluster's fitted sky `C` stays the colour:
/// the shape only moves it with the sun, the bent direction and the cone.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyShape {
    /// The live sky's radiance, SH order 2 (9 coefficients, the band
    /// order of [`sh9`]) a channel: `(1 - a) M + a M_ref * mean(M) /
    /// mean(M_ref)`, `a` `sky.authored`.
    pub sh: [[f32; 3]; 9],
    /// The mean radiance over the upper hemisphere at the authored sun:
    /// what the fitted sky `C` stands for. An open floor at the authored
    /// sun gathers `C` exactly.
    pub reference: [f32; 3],
    /// `sky.cloud * cover`, 0 to 1: the sky term's dimming, pulled to grey
    /// by the same share.
    pub cloud: f32,
    /// `k' / k`: the sun's colour through the atmosphere at its live
    /// elevation over that at the authored one, faded out below the
    /// horizon.
    pub sun: [f32; 3],
}

impl SkyShape {
    /// The shape that draws as slice 1: a uniform sky, no cloud, the
    /// fitted sun.
    pub fn flat() -> Self {
        let mut sh = [[0.0; 3]; 9];
        sh[0] = [1.0 / SH_Y00; 3];
        Self { sh, reference: [1.0; 3], cloud: 0.0, sun: [1.0; 3] }
    }
}

/// `Y00`, the constant band of the real SH basis.
pub const SH_Y00: f32 = 0.282_094_8;

/// The real SH basis to order 2 at unit direction `d`: `Y00`, `Y1-1`,
/// `Y10`, `Y11`, `Y2-2`, `Y2-1`, `Y20`, `Y21`, `Y22` (Ramamoorthi and
/// Hanrahan's order).
pub fn sh9(d: [f32; 3]) -> [f32; 9] {
    let [x, y, z] = d;
    [
        SH_Y00,
        0.488_602_5 * y,
        0.488_602_5 * z,
        0.488_602_5 * x,
        1.092_548_4 * x * y,
        1.092_548_4 * y * z,
        0.315_391_57 * (3.0 * z * z - 1.0),
        1.092_548_4 * x * z,
        0.546_274_2 * (x * x - y * y),
    ]
}

/// The cosine of the half angle of the cone a texel of openness `o` sees
/// the sky through: the cone whose cosine-weighted share of a hemisphere
/// is `o` (`sin^2` of the half angle), held off a point so its mean stays
/// finite.
pub fn cone_cos(o: f32) -> f32 {
    (1.0 - o.clamp(0.0, 1.0)).sqrt().min(0.999)
}

/// The mean of the SH radiance `sh` over the cone of half-angle cosine
/// `c` round unit direction `d` (Funk-Hecke: band `l` scales by
/// `2 pi * integral of P_l over c..1`), held at zero or more.
pub fn cone_mean(sh: &[[f32; 3]; 9], d: [f32; 3], c: f32) -> [f32; 3] {
    let y = sh9(d);
    let pi = std::f32::consts::PI;
    let band = [2.0 * pi * (1.0 - c), pi * (1.0 - c * c), pi * c * (1.0 - c * c)];
    let solid = 2.0 * pi * (1.0 - c);
    std::array::from_fn(|ch| {
        let mut v = 0.0;
        for (i, yi) in y.iter().enumerate() {
            let l = if i == 0 { 0 } else if i < 4 { 1 } else { 2 };
            v += band[l] * sh[i][ch] * yi;
        }
        (v / solid.max(1e-6)).max(0.0)
    })
}

/// The sky term's scale at a texel or surfel of sky word `word` under
/// `shape`, a channel: the live sky's mean through the bent cone over the
/// authored sky's open-floor mean, dimmed and greyed by the clouds. 1 on
/// an open floor at the authored sun with no cloud; `[1; 3]` with no shape.
pub fn sky_scale(shape: Option<&SkyShape>, word: u32) -> [f32; 3] {
    let Some(s) = shape else { return [1.0; 3] };
    let o = sky_open(word);
    let b = bent(word);
    let len = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt();
    let d = if len > 1e-3 { b.map(|v| v / len) } else { [0.0, 0.0, 1.0] };
    let mean = cone_mean(&s.sh, d, cone_cos(o));
    let r: [f32; 3] = std::array::from_fn(|c| if s.reference[c] > 1e-6 { mean[c] / s.reference[c] } else { 0.0 });
    let w = s.cloud.clamp(0.0, 1.0);
    let grey = luminance(r);
    r.map(|v| (v + (grey - v) * w) * (1.0 - w))
}

/// The open sky's change, as one number: the luminance of [`sky_scale`]
/// for an open floor. The fill follows it in the open
/// (`mix(1, gi.sky * sky_now / sky_ref, o)`); 1 with no shape.
pub fn open_sky(shape: Option<&SkyShape>) -> f32 {
    luminance(sky_scale(shape, sky_word([0.0, 0.0, 1.0], 1.0)))
}

/// One frame's work ([`Schedule::next`]).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Work {
    /// Draw the sun's depth map of the static world towards this sun
    /// first.
    pub sun_map: Option<[f32; 3]>,
    /// The sun the relight reads, and its strength (1 in the reference).
    pub to_sun: [f32; 3],
    pub scale: f32,
    /// Full relight-and-bounce passes over every surfel at the baked sun,
    /// lit by the sun alone (the reference).
    pub full_passes: u32,
    /// After them, keep `I` as the reference.
    pub keep_reference: bool,
    /// Relight every surfel, then bounce slice `(stride, slice)`.
    pub bounce: Option<(u32, u32)>,
    /// Receive the pages of slice `(stride, slice)` (an index over the
    /// file's pages) in `mode`.
    pub receive: Option<(u32, u32)>,
    pub mode: Mode,
    pub knobs: Knobs,
}

impl Work {
    /// Whether the frame does anything.
    pub fn is_idle(&self) -> bool {
        self.sun_map.is_none() && self.full_passes == 0 && !self.keep_reference && self.bounce.is_none() && self.receive.is_none()
    }

    /// The mode the relight lights by: the reference's passes are the
    /// sun's alone.
    pub fn sources(&self) -> Mode {
        if self.full_passes > 0 { Mode::Drawn } else { self.mode }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Reference { done: u32 },
    Live,
}

/// Where the passes are (`lighting.state`'s `live_bounce.phase`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    /// The baked sun's reference is being solved.
    Reference,
    /// [`Mode::Live`]: every surfel bounced, every page received, a frame.
    Burst,
    /// Slices of the surfels and pages a frame.
    Trickle,
    /// Nothing runs until the next change.
    Settled,
}

impl Stage {
    pub fn name(self) -> &'static str {
        match self {
            Stage::Reference => "reference",
            Stage::Burst => "burst",
            Stage::Trickle => "trickle",
            Stage::Settled => "settled",
        }
    }
}

/// What a change is told by: the sun, its strength, the mode and the dials.
type Said = ([f32; 3], f32, Mode, Knobs);

/// The order the passes run in, the same on the GPU and in [`Solver`]: a
/// function of the frames asked and the sun and dials each gave, never the
/// clock.
///
/// The reference phase solves the baked sun ([`REFERENCE_PASSES`], a few a
/// frame). Then, from the frame the sun, its strength, the mode or a dial
/// changes:
///
/// | Mode | Each working frame | Stops |
/// |---|---|---|
/// | [`Mode::Live`] | a burst of `gi.bounces` frames, each bouncing every surfel and receiving every page; then a trickle, every surfel and one slice of the pages | [`TRICKLE_FRAMES`] after the burst |
/// | [`Mode::Drawn`], [`Mode::Alone`] | every surfel and one slice of the pages | [`SETTLE_FRAMES`] after the change |
/// | [`Mode::Off`] | one slice of the pages, no bounce | one sweep of the pages |
///
/// The frame a [`Mode::Live`], [`Mode::Drawn`] or [`Mode::Alone`] change
/// settles on receives every page, so what stays drawn is the last pass's.
///
/// A sun moved every frame keeps the passes running; where it stops, the
/// result is the fixed point of that sun, whatever path it took.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    phase: Phase,
    /// What the last working frame saw.
    last: Option<Said>,
    /// Where the depth map was last drawn towards.
    map: Option<[f32; 3]>,
    /// Working frames since the last change.
    since: u32,
    /// Working frames of the live phase: the slices' clock.
    frame: u32,
    /// Bounce passes run since the install.
    passes: u64,
}

impl Default for Schedule {
    fn default() -> Self {
        Self::new()
    }
}

impl Schedule {
    pub const fn new() -> Self {
        Self { phase: Phase::Reference { done: 0 }, last: None, map: None, since: 0, frame: 0, passes: 0 }
    }

    /// Whether the reference is solved.
    pub fn live(&self) -> bool {
        self.phase == Phase::Live
    }

    /// Whether the live phase has stopped for a still sun.
    pub fn settled(&self) -> bool {
        self.live() && self.since >= self.settle()
    }

    /// Where the passes are.
    pub fn stage(&self) -> Stage {
        if !self.live() {
            Stage::Reference
        } else if self.settled() {
            Stage::Settled
        } else if self.since < self.burst() {
            Stage::Burst
        } else {
            Stage::Trickle
        }
    }

    /// Bounce passes over every surfel run since the install (a slice
    /// counts its share).
    pub fn passes(&self) -> u64 {
        self.passes
    }

    /// The burst's frames for the last change: `gi.bounces` under Live.
    fn burst(&self) -> u32 {
        match self.last {
            Some((_, _, Mode::Live, k)) => k.bounces.min(MAX_BOUNCES),
            _ => 0,
        }
    }

    fn settle(&self) -> u32 {
        match self.last {
            Some((_, _, Mode::Off, _)) => RECEIVE_SLICES,
            Some((_, _, Mode::Live, _)) => self.burst() + TRICKLE_FRAMES,
            _ => SETTLE_FRAMES,
        }
    }

    /// A small change the next frame's relight takes (an attached light
    /// moved, came or went: dynamic-live-gi.md, "Slice 3"): a settled or
    /// trickling live phase trickles again for [`TRICKLE_FRAMES`], with no
    /// burst. A burst in progress, the reference and a schedule that has
    /// seen no frame are left as they are.
    pub fn stir(&mut self) {
        if !self.live() || self.last.is_none() {
            return;
        }
        let burst = self.burst();
        if self.since > burst {
            self.since = burst;
        }
    }

    /// Keeps a settled or trickling [`Mode::Live`] solve trickling for
    /// another [`TRICKLE_FRAMES`] (dynamic-live-gi.md, "Bounces": while
    /// clouds drift, a lamp flickers or a glow animates), without a new
    /// burst. Nothing in the reference phase or another mode.
    pub fn keep_trickling(&mut self) {
        if self.live() && matches!(self.last, Some((_, _, Mode::Live, _))) {
            self.since = self.since.min(self.burst());
        }
    }

    /// Treats the next frame as a change: a burst under [`Mode::Live`]
    /// (a lamp's live colour or state changed, or a converged capture
    /// asked for the fixed point).
    pub fn restart(&mut self) {
        self.last = None;
    }

    /// This frame's work for the live sun `to_sun` at strength `scale` in
    /// `mode` with the default dials, the bundle's sun baked towards
    /// `baked`.
    pub fn next(&mut self, baked: [f32; 3], to_sun: [f32; 3], scale: f32, mode: Mode) -> Work {
        self.next_with(baked, to_sun, scale, mode, Knobs::default())
    }

    /// This frame's work with the dials `knobs`.
    pub fn next_with(&mut self, baked: [f32; 3], to_sun: [f32; 3], scale: f32, mode: Mode, knobs: Knobs) -> Work {
        if let Phase::Reference { done } = self.phase {
            let n = REFERENCE_PER_FRAME.min(REFERENCE_PASSES - done);
            let sun_map = (self.map != Some(baked)).then_some(baked);
            self.map = Some(baked);
            let done = done + n;
            let keep = done >= REFERENCE_PASSES;
            self.phase = if keep { Phase::Live } else { Phase::Reference { done } };
            self.passes += u64::from(n);
            return Work { sun_map, to_sun: baked, scale: 1.0, full_passes: n, keep_reference: keep, mode, knobs, ..Work::default() };
        }
        // Off ignores the sun: moving it changes nothing drawn. The dials
        // change only what Live draws.
        let said = match mode {
            Mode::Off => ([0.0; 3], 0.0, mode, Knobs::default()),
            Mode::Live => (to_sun, scale, mode, knobs),
            Mode::Drawn => (to_sun, scale, mode, Knobs { water: knobs.water, ..Knobs::default() }),
            _ => (to_sun, scale, mode, Knobs::default()),
        };
        if self.last != Some(said) {
            self.last = Some(said);
            self.since = 0;
        }
        if self.since >= self.settle() {
            return Work { to_sun, scale, mode, knobs, ..Work::default() };
        }
        let sun_map = (mode != Mode::Off && self.map != Some(to_sun)).then_some(to_sun);
        if sun_map.is_some() {
            self.map = Some(to_sun);
        }
        let burst = self.since < self.burst();
        // The frame the change settles on: every page takes the last pass.
        let last = mode != Mode::Off && self.since + 1 >= self.settle();
        let f = self.frame;
        self.frame = self.frame.wrapping_add(1);
        self.since += 1;
        let (bounce, receive) = if burst || last {
            self.passes += 1;
            (Some((1, 0)), Some((1, 0)))
        } else {
            if mode != Mode::Off {
                self.passes += 1;
            }
            ((mode != Mode::Off).then_some((BOUNCE_SLICES, f % BOUNCE_SLICES)), Some((RECEIVE_SLICES, f % RECEIVE_SLICES)))
        };
        Work { sun_map, to_sun, scale, bounce, receive, mode, knobs, ..Work::default() }
    }
}

/// The sun's direct light on each surfel: `k * scale * max(0, n . l) * v`,
/// `v` the surfel's lit fraction, zero on a surfel the sun does not light.
pub fn direct(lb: &LiveBounce, to_sun: [f32; 3], scale: f32, visible: &[f32]) -> Vec<[f32; 3]> {
    lb.surfels
        .iter()
        .zip(visible)
        .map(|(s, &v)| {
            let f = s.normal[0] * to_sun[0] + s.normal[1] * to_sun[1] + s.normal[2] * to_sun[2];
            if s.lit && f > 0.0 { lb.k.map(|k| k * scale * f * v) } else { [0.0; 3] }
        })
        .collect()
}

/// Water's reflectance at the cosine `c` of the angle to its normal
/// (Schlick: [`WATER_F0`] head on, 1 at grazing).
pub fn water_fresnel(c: f32) -> f32 {
    let m = 1.0 - c.clamp(0.0, 1.0);
    WATER_F0 + (1.0 - WATER_F0) * m * m * m * m * m
}

/// What `patch` sends along the unit direction `v` (patch to receiver), as
/// an exitance (pi times the radiance, so a receiver's form factor to the
/// patch weighs it as it weighs a surface's `R`): the sun's glint, a lobe
/// of [`WATER_SHARPNESS`] about the mirror direction of the sun, from
/// the irradiance `sun` on the patch (the sun's `k * scale` times its lit
/// fraction) with Fresnel at the sun's angle; and, with `sky` (its flat
/// colour times `gi.sky`), the sky's mirror image with Fresnel at the
/// view's angle. The same arithmetic as `patch_light` in `live_bounce.wgsl`.
pub fn water_radiance(patch: &WaterPatch, to_sun: [f32; 3], sun: [f32; 3], sky: Option<[f32; 3]>, v: [f32; 3]) -> [f32; 3] {
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let n = patch.normal;
    let f = dot(n, to_sun);
    let mut out = [0.0f32; 3];
    if patch.lit && f > 0.0 {
        let r: [f32; 3] = std::array::from_fn(|c| 2.0 * f * n[c] - to_sun[c]);
        let t = dot(r, v).max(0.0);
        let glint = water_fresnel(f) * f * (WATER_SHARPNESS + 1.0) * 0.5 * t.powf(WATER_SHARPNESS);
        (0..3).for_each(|c| out[c] += glint * sun[c]);
    }
    if let Some(sky) = sky {
        let fv = water_fresnel(dot(n, v).max(0.0));
        (0..3).for_each(|c| out[c] += fv * sky[c]);
    }
    out
}

/// The light water sends to row `row` (a surfel's `i`, a gather's
/// `surfels + g`): the sum over its water taps of the share times what the
/// patch sends along the tap's direction ([`water_radiance`]), times
/// `gi.water`. `lit` holds each patch's lit fraction (1 past its end);
/// `sky` adds the sky's mirror image (`gi.sky` times the cluster's flat
/// sky), which only Lighting Dynamic draws.
pub fn water_in(lb: &LiveBounce, row: usize, to_sun: [f32; 3], scale: f32, lit: &[f32], sky: bool, knobs: &Knobs) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    if knobs.water <= 0.0 {
        return sum;
    }
    let (words, dirs) = lb.water_taps(row);
    for (&w, &d) in words.iter().zip(dirs) {
        let p = lamp_of(w);
        let Some(patch) = lb.water.get(p) else { continue };
        let vis = lit.get(p).copied().unwrap_or(1.0);
        let sun = lb.k.map(|k| k * scale * vis);
        let s = sky.then(|| lb.cluster(patch.cluster).sky.map(|c| c * knobs.sky));
        let b = bent(d);
        let len = (b[0] * b[0] + b[1] * b[1] + b[2] * b[2]).sqrt().max(1e-6);
        let r = water_radiance(patch, to_sun, sun, s, b.map(|x| x / len));
        let share = lamp_share(w) * knobs.water;
        (0..3).for_each(|c| sum[c] += share * r[c]);
    }
    sum
}

/// What lights each surfel in a relight.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lighting {
    /// Direct light arriving, page units.
    pub direct: Vec<[f32; 3]>,
    /// The bounce colour.
    pub rho: Vec<[f32; 3]>,
    /// Light emitted, page units.
    pub emit: Vec<[f32; 3]>,
    /// The light water sends each surfel ([`water_in`]), page units; the
    /// meter leaves it out. Empty: none.
    pub water: Vec<[f32; 3]>,
}

/// Each surfel's lighting for the sun `to_sun` at `scale`, lit by
/// `sources`: under [`Mode::Live`] the sun (times the shape's `k' / k`),
/// the sky (`gi.sky * o * C * sky_scale`, `C` its cluster's fitted sky), the placed lights through their footprints
/// (`gi.lamps`) and the glow (`gi.glow`), the bounce colour times
/// `gi.bounce.gain` under [`MAX_RHO`]; otherwise the sun alone.
pub fn lighting(lb: &LiveBounce, to_sun: [f32; 3], scale: f32, visible: &[f32], sources: Mode, knobs: &Knobs) -> Lighting {
    let mut direct = direct(lb, to_sun, scale, visible);
    let n = lb.surfels.len();
    let lit = visible.get(n..).unwrap_or(&[]);
    let water = if lb.water.is_empty() || knobs.water <= 0.0 {
        Vec::new()
    } else {
        (0..n).map(|i| water_in(lb, i, to_sun, scale, lit, sources == Mode::Live, knobs)).collect()
    };
    if sources != Mode::Live {
        return Lighting { direct, rho: lb.surfels.iter().map(|s| s.rho).collect(), emit: vec![[0.0; 3]; n], water };
    }
    let shape = knobs.shape.as_ref();
    let tint = shape.map_or([1.0; 3], |s| s.sun);
    for (i, s) in lb.surfels.iter().enumerate() {
        let o = sky_open(s.sky) * knobs.sky;
        let c = lb.cluster(s.cluster).sky;
        let scale = sky_scale(shape, s.sky);
        let mut d = direct[i];
        (0..3).for_each(|k| d[k] = d[k] * tint[k] + o * c[k] * scale[k]);
        for &w in lb.surfel_lamps(i) {
            let (l, share) = (lb.lamps[lamp_of(w)], lamp_share(w) * knobs.lamps);
            (0..3).for_each(|k| d[k] += share * l[k]);
        }
        direct[i] = d;
    }
    Lighting {
        direct,
        rho: lb.surfels.iter().map(|s| s.rho.map(|r| (r * knobs.gain).clamp(0.0, MAX_RHO))).collect(),
        emit: lb.surfels.iter().map(|s| s.glow.map(|g| g * knobs.glow)).collect(),
        water,
    }
}

/// One texel's live terms, before the key and auto exposure, page units.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Terms {
    /// `gi.sky * o * C * sky_scale` ([`sky_scale`]).
    pub sky: [f32; 3],
    /// The gather of the surfels' radiance.
    pub bounce: [f32; 3],
    /// `gi.lamps * sum of share * strength` over the lamp taps.
    pub lamps: [f32; 3],
    /// `F * gi.fill * mix(1, gi.sky * open_sky, o)`: indoors the fill
    /// stays, in the open it follows the live sky ([`open_sky`]).
    pub fill: [f32; 3],
    /// The light water sends the texel ([`water_in`]); [`terms`] leaves it
    /// zero, [`live_texel_water`] sets it.
    pub water: [f32; 3],
    /// The cluster's key.
    pub key: f32,
}

impl Terms {
    pub fn sum(&self) -> [f32; 3] {
        std::array::from_fn(|c| self.sky[c] + self.bounce[c] + self.lamps[c] + self.fill[c] + self.water[c])
    }
}

/// Gather `g`'s terms over the surfels' `radiance`.
pub fn terms(lb: &LiveBounce, g: u32, radiance: &[[f32; 3]], knobs: &Knobs) -> Terms {
    let gi = g as usize;
    let o = lb.texel_sky.get(gi).map_or(0.0, |&w| openness(w));
    let so = lb.texel_sky.get(gi).map_or(0.0, |&w| sky_open(w));
    let cl = lb.cluster(lb.texel_cluster.get(gi).copied().unwrap_or(NO_CLUSTER));
    let mut t = Terms { key: cl.key, ..Terms::default() };
    let shape = knobs.shape.as_ref();
    let scale = sky_scale(shape, lb.texel_sky.get(gi).copied().unwrap_or(0));
    (0..3).for_each(|c| t.sky[c] = knobs.sky * so * cl.sky[c] * scale[c]);
    for &w in lb.gather(g) {
        let (r, s) = (radiance[surfel_of(w)], tap_weight(w));
        (0..3).for_each(|c| t.bounce[c] += s * r[c]);
    }
    for &w in lb.taps(g) {
        let (l, s) = (lb.lamps[lamp_of(w)], knobs.lamps * lamp_share(w));
        (0..3).for_each(|c| t.lamps[c] += s * l[c]);
    }
    let f = lb.texel_fill.get(gi).copied().unwrap_or([0.0; 3]);
    let fw = knobs.fill * (1.0 + (knobs.sky * open_sky(shape) - 1.0) * o);
    (0..3).for_each(|c| t.fill[c] = fw * f[c]);
    t
}

/// Bright Dynamic's texel (dynamic-live-gi.md, "Staying bright"):
/// `max(floor, key * auto * sum)`, or one term alone under `gi.view`; a
/// texel with no gather draws the floor.
pub fn live_texel(lb: &LiveBounce, g: Option<u32>, radiance: &[[f32; 3]], knobs: &Knobs, auto: f32) -> [f32; 3] {
    live_texel_water(lb, g, radiance, knobs, auto, [0.0; 3])
}

/// [`live_texel`] with the light water sends the texel (`water`, from
/// [`water_in`]) in its sum, exposed like the other terms.
pub fn live_texel_water(lb: &LiveBounce, g: Option<u32>, radiance: &[[f32; 3]], knobs: &Knobs, auto: f32, water: [f32; 3]) -> [f32; 3] {
    let floor = lb.tint.map(|t| t * knobs.floor);
    let Some(g) = g else { return floor };
    let mut t = terms(lb, g, radiance, knobs);
    t.water = water;
    let a = t.key * auto;
    let scaled = |v: [f32; 3]| v.map(|x| x * a);
    match knobs.view {
        1 => scaled(t.sky),
        2 => scaled(t.bounce),
        3 => scaled(t.lamps),
        4 => scaled(t.fill),
        5 => [0.25 * a; 3],
        _ => {
            let s = scaled(t.sum());
            std::array::from_fn(|c| s[c].max(floor[c]))
        }
    }
}

/// Auto exposure from the live `meter` (dynamic-live-gi.md, "Staying
/// bright"): the bake's meter over it, in [`AUTO_RANGE`]; 1 when off.
pub fn auto_exposure(lb: &LiveBounce, meter: f32, knobs: &Knobs) -> f32 {
    if !knobs.auto {
        return 1.0;
    }
    (lb.meter_ref - meter).exp().clamp(AUTO_RANGE.0, AUTO_RANGE.1)
}

/// The fixed point of the live model at the sun `to_sun` (strength 1) by
/// `passes` full passes from no indirect light: each surfel's radiance
/// out, and its `D + I` (what the meter reads). The bake's keys and
/// [`LiveBounce::meter_ref`] are this at the authored state.
pub fn converge(lb: &LiveBounce, to_sun: [f32; 3], visible: &[f32], knobs: &Knobs, passes: u32) -> (Vec<[f32; 3]>, Vec<[f32; 3]>) {
    let l = lighting(lb, to_sun, 1.0, visible, Mode::Live, knobs);
    let n = lb.surfels.len();
    let mut indirect = vec![[0.0f32; 3]; n];
    let mut radiance = vec![[0.0f32; 3]; n];
    let water = |i: usize| l.water.get(i).copied().unwrap_or([0.0; 3]);
    for _ in 0..passes.max(1) {
        for i in 0..n {
            radiance[i] = std::array::from_fn(|c| l.rho[i][c] * (l.direct[i][c] + indirect[i][c] + water(i)[c]) + l.emit[i][c]);
        }
        for i in 0..n {
            let (a, b) = (lb.offsets[i] as usize, lb.offsets[i + 1] as usize);
            let mut sum = [0.0f32; 3];
            for &w in &lb.links[a..b] {
                let (r, wt) = (radiance[surfel_of(w)], link_weight(w));
                (0..3).for_each(|c| sum[c] += r[c] * wt);
            }
            indirect[i] = sum;
        }
    }
    for i in 0..n {
        radiance[i] = std::array::from_fn(|c| l.rho[i][c] * (l.direct[i][c] + indirect[i][c] + water(i)[c]) + l.emit[i][c]);
    }
    let e = (0..n).map(|i| std::array::from_fn(|c| l.direct[i][c] + indirect[i][c])).collect();
    (radiance, e)
}

/// Rounds of [`fit_hue`]: each corrects what the sky's share of a cluster's
/// light can move, so the second and third take up the rest.
pub const HUE_ROUNDS: u32 = 3;

/// Gives each cluster's flat sky the hue its texels' fitted light has
/// (dynamic-live-gi.md, "Staying bright"). The key is one number, so it
/// can only match a cluster's luminance: the colour of its shade is the
/// sky's `C` (a sky-blue or grey fit) plus the bounce, and with the bounce
/// weak under an overhang that left Retail's warm rock grey. Per round:
/// converge at the authored sun, take each cluster's log-mean ratio of
/// `targets[g]` (the fitted light of gather `g`, `None` for none) to the
/// live texel's, per channel, drop its luminance (the key's), and scale
/// the cluster's `sky` by it, each round held in `HUE_RANGE`. A cluster
/// with a black sky has no hue to move.
pub fn fit_hue(lb: &mut LiveBounce, to_sun: [f32; 3], visible: &[f32], knobs: &Knobs, targets: &[Option<[f32; 3]>]) {
    const HUE_RANGE: (f32, f32) = (0.5, 2.0);
    let floor = METER_FLOOR * 0.1;
    for _ in 0..HUE_ROUNDS {
        let (radiance, _) = converge(lb, to_sun, visible, knobs, 8);
        let mut sums = vec![([0.0f64; 3], 0u32); lb.clusters.len()];
        for (g, want) in targets.iter().enumerate() {
            let Some(want) = want else { continue };
            let Some(&c) = lb.texel_cluster.get(g) else { continue };
            let got = terms(lb, g as u32, &radiance, knobs).sum();
            if (0..3).any(|k| want[k] <= floor || got[k] <= floor) {
                continue;
            }
            if let Some(s) = sums.get_mut(c as usize) {
                (0..3).for_each(|k| s.0[k] += f64::from(want[k].ln() - got[k].ln()));
                s.1 += 1;
            }
        }
        for (cl, (sum, count)) in lb.clusters.iter_mut().zip(sums) {
            if count == 0 || cl.sky.iter().all(|&v| v <= 0.0) {
                continue;
            }
            let h: [f32; 3] = std::array::from_fn(|k| (sum[k] / f64::from(count)).exp() as f32);
            let l = luminance(h).max(1e-6);
            for k in 0..3 {
                cl.sky[k] *= (h[k] / l).clamp(HUE_RANGE.0, HUE_RANGE.1);
            }
        }
    }
}

/// The CPU reference of the passes: the same [`Schedule`], the same sums.
/// Visibility is the caller's (`light_bake::transport::sun_share`'s shadow
/// ray in the tests, the depth map on the GPU).
#[derive(Clone, Debug)]
pub struct Solver<'a> {
    pub lb: &'a LiveBounce,
    pub schedule: Schedule,
    /// The dials each step reads.
    pub knobs: Knobs,
    /// Radiance out of each surfel.
    pub radiance: Vec<[f32; 3]>,
    /// Light gathered at each surfel: the live solve's.
    pub indirect: Vec<[f32; 3]>,
    /// The same at the baked sun.
    pub reference: Vec<[f32; 3]>,
    /// Radiance out of each surfel at the baked sun: what a texel's gather
    /// reads for `E_ref`.
    pub reference_radiance: Vec<[f32; 3]>,
    /// The meter at the last live relight, and the auto exposure it gave.
    pub meter: f32,
    pub auto: f32,
    /// The sun and strength of the last relight, and each water patch's lit
    /// fraction then: what a texel's water taps read.
    pub sun: ([f32; 3], f32),
    pub water_lit: Vec<f32>,
    /// The mode each page was last received in, and its texels then
    /// (`None`: never received, the bundle's own).
    pub received: Vec<Option<(Mode, Vec<[f32; 3]>)>>,
}

impl<'a> Solver<'a> {
    pub fn new(lb: &'a LiveBounce) -> Self {
        let n = lb.surfels.len();
        Self {
            lb,
            schedule: Schedule::new(),
            knobs: Knobs::default(),
            radiance: vec![[0.0; 3]; n],
            indirect: vec![[0.0; 3]; n],
            reference: vec![[0.0; 3]; n],
            reference_radiance: vec![[0.0; 3]; n],
            meter: lb.meter_ref,
            auto: 1.0,
            sun: (lb.to_sun, 1.0),
            water_lit: Vec::new(),
            received: vec![None; lb.pages.len()],
        }
    }

    fn relight(&mut self, l: &Lighting) {
        for i in 0..self.lb.surfels.len() {
            let w = l.water.get(i).copied().unwrap_or([0.0; 3]);
            self.radiance[i] = std::array::from_fn(|c| l.rho[i][c] * (l.direct[i][c] + self.indirect[i][c] + w[c]) + l.emit[i][c]);
        }
    }

    fn bounce(&mut self, stride: u32, slice: u32) {
        let n = self.lb.surfels.len();
        let mut i = slice as usize;
        while i < n {
            let (a, b) = (self.lb.offsets[i] as usize, self.lb.offsets[i + 1] as usize);
            let mut sum = [0.0f32; 3];
            for &l in &self.lb.links[a..b] {
                let (r, w) = (self.radiance[surfel_of(l)], link_weight(l));
                (0..3).for_each(|c| sum[c] += r[c] * w);
            }
            self.indirect[i] = sum;
            i += stride as usize;
        }
    }

    /// Gather `g` over each surfel's `v`: `sum of w * v[surfel]`.
    fn gathered(&self, g: Option<u32>, v: &[[f32; 3]]) -> [f32; 3] {
        let mut sum = [0.0f32; 3];
        for &t in g.map_or(&[][..], |g| self.lb.gather(g)) {
            let (x, w) = (v[surfel_of(t)], tap_weight(t));
            (0..3).for_each(|c| sum[c] += x[c] * w);
        }
        sum
    }

    /// The light water sends gather `g`'s receiver ([`water_in`]) at the last
    /// relight's sun, the sky's mirror image too under `sky`.
    fn water_for(&self, g: Option<u32>, sky: bool) -> [f32; 3] {
        match g {
            Some(g) if !self.lb.water.is_empty() => {
                water_in(self.lb, self.lb.surfels.len() + g as usize, self.sun.0, self.sun.1, &self.water_lit, sky, &self.knobs)
            }
            _ => [0.0; 3],
        }
    }

    /// Texel `(gx, gy)`'s value on page `p` (an index over the file's
    /// pages) in `mode`, over the bundle's `ambient` there.
    pub fn texel(&self, p: usize, gx: u32, gy: u32, ambient: [f32; 3], mode: Mode) -> [f32; 3] {
        let g = self.lb.pages[p].gather_at(gx, gy);
        match mode {
            Mode::Off => ambient,
            Mode::Alone => self.gathered(g, &self.radiance),
            Mode::Drawn => {
                let (live, base) = (self.gathered(g, &self.radiance), self.gathered(g, &self.reference_radiance));
                let water = self.water_for(g, false);
                std::array::from_fn(|c| (ambient[c] + live[c] - base[c] + water[c]).max(0.0))
            }
            Mode::Live => live_texel_water(self.lb, g, &self.radiance, &self.knobs, self.auto, self.water_for(g, true)),
        }
    }

    /// The change the live sun makes at texel `(gx, gy)` of page `p`:
    /// `E_live - E_ref` over its gather, whatever was last received.
    pub fn change(&self, p: usize, gx: u32, gy: u32) -> [f32; 3] {
        let g = self.lb.pages[p].gather_at(gx, gy);
        let (live, base) = (self.gathered(g, &self.radiance), self.gathered(g, &self.reference_radiance));
        std::array::from_fn(|c| live[c] - base[c])
    }

    /// Runs one frame for the live sun. `visible(to_sun)` gives each
    /// surfel's lit fraction towards a sun; `ambient(page, gx, gy)` the
    /// bundle's at a grid texel. Returns the frame's work.
    pub fn step(
        &mut self,
        to_sun: [f32; 3],
        scale: f32,
        mode: Mode,
        visible: &mut dyn FnMut([f32; 3]) -> Vec<f32>,
        ambient: &dyn Fn(u32, u32, u32) -> [f32; 3],
    ) -> Work {
        let w = self.schedule.next_with(self.lb.to_sun, to_sun, scale, mode, self.knobs);
        let need = w.full_passes > 0 || w.bounce.is_some();
        // The reference is the sun's bounce alone: water joins the live
        // light, so `E_live - E_ref` carries it whole.
        let knobs = if w.full_passes > 0 { Knobs { water: 0.0, ..w.knobs } } else { w.knobs };
        let l = if need {
            let seen = visible(w.to_sun);
            if w.full_passes == 0 {
                self.sun = (w.to_sun, w.scale);
                self.water_lit = seen.get(self.lb.surfels.len()..).unwrap_or(&[]).to_vec();
            }
            lighting(self.lb, w.to_sun, w.scale, &seen, w.sources(), &knobs)
        } else {
            Lighting::default()
        };
        for _ in 0..w.full_passes {
            self.relight(&l);
            self.bounce(1, 0);
        }
        if w.keep_reference {
            self.reference.clone_from(&self.indirect);
            self.reference_radiance.clone_from(&self.radiance);
        }
        if let Some((stride, slice)) = w.bounce {
            self.relight(&l);
            if w.mode == Mode::Live {
                let e: Vec<[f32; 3]> = (0..self.lb.surfels.len()).map(|i| std::array::from_fn(|c| l.direct[i][c] + self.indirect[i][c])).collect();
                self.meter = meter(&e);
                self.auto = auto_exposure(self.lb, self.meter, &w.knobs);
            }
            self.bounce(stride, slice);
        }
        if let Some((stride, slice)) = w.receive {
            for p in (slice as usize..self.lb.pages.len()).step_by(stride as usize) {
                let page = &self.lb.pages[p];
                let [cx, cy, cw, ch] = page.crop;
                let mut texels = Vec::with_capacity((cw * ch) as usize);
                for gy in cy..cy + ch {
                    for gx in cx..cx + cw {
                        texels.push(self.texel(p, gx, gy, ambient(page.page, gx, gy), w.mode));
                    }
                }
                self.received[p] = Some((w.mode, texels));
            }
        }
        w
    }
}

#[cfg(test)]
mod tests;
