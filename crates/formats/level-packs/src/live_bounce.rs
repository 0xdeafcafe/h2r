//! The live sun's bounce (`.h2lb`, docs/engine/native-render/lighting/live-bounce.md,
//! "The live sun's bounce"): what Lighting Dynamic needs to move a BSP's
//! sun bounce with a turned sun, written by the bundle's bake beside the
//! bundle (`<state hash>.h2lb` beside `<state hash>.h2lm`), and the CPU
//! reference of the passes `native_render::live_bounce` runs.
//!
//! The bundle's `ambient` holds the sun's bounce at the baked direction.
//! The game solves the first sun's bounce twice from the same surfels and
//! links: once at the baked sun ([`Schedule`]'s reference phase) and every
//! frame at the live one. A texel gathers the surfels' radiance over its
//! own receiver's links ([`LiveBounce::gather`], "Gathers"), the gather the
//! offline solve gives a receiver, and draws `ambient + (E_live - E_ref)`,
//! so with the sun where it was baked the texel is the bundle's, and every
//! other source's light (sky, glow, fill, the other suns) stays baked.
//!
//! | Pass | Per | Does |
//! |---|---|---|
//! | Relight | every surfel, every working frame | `R = rho * (D + I)`, `D` the sun's `k * scale * max(0, n . l) * V`, `V` from a depth map of the static world along the sun |
//! | Bounce | a slice of the surfels ([`BOUNCE_SLICES`]) | `I = sum of w * R[sender]` over the surfel's links |
//! | Receive | a slice of the pages ([`RECEIVE_SLICES`]) | each covered texel's `ambient + sum of w * (R - R_ref)` over its gather |
//!
//! File: [`MAGIC`], the version (u32 LE), then the fields of [`LiveBounce`]
//! in order, little-endian.
use std::path::Path;

use content_hash::Sha256;

/// The first four bytes of the file.
pub const MAGIC: [u8; 4] = *b"H2LB";
/// The layout this code writes and reads. Version 2: each texel names a
/// gather of its receiver's links ([`Page::texels`]); version 1's surfel
/// taps are refused.
pub const VERSION: u32 = 2;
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
/// Every frame bounces one of this many interleaved slices of the surfels.
pub const BOUNCE_SLICES: u32 = 4;
/// Every frame receives one of this many slices of the pages.
pub const RECEIVE_SLICES: u32 = 8;
/// Working frames after the last change of the sun, the strength or the
/// mode before the passes stop: 48 bounces of every surfel, six receives
/// of every page.
pub const SETTLE_FRAMES: u32 = 48 * BOUNCE_SLICES;
/// Full bounce passes the reference phase runs at the baked sun.
pub const REFERENCE_PASSES: u32 = 48;
/// Of those, the passes one frame runs.
pub const REFERENCE_PER_FRAME: u32 = 4;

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
}

/// One BSP's live bounce.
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

impl LiveBounce {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Vec::new();
        let u32s = |w: &mut Vec<u8>, v: u32| w.extend_from_slice(&v.to_le_bytes());
        let f32s = |w: &mut Vec<u8>, v: f32| w.extend_from_slice(&v.to_le_bytes());
        w.extend_from_slice(&MAGIC);
        u32s(&mut w, VERSION);
        w.extend_from_slice(&self.state_hash.0);
        self.to_sun.iter().chain(&self.k).for_each(|&v| f32s(&mut w, v));
        u32s(&mut w, self.surfels.len() as u32);
        for s in &self.surfels {
            s.position.iter().chain(&s.normal).chain(&s.rho).for_each(|&v| f32s(&mut w, v));
            w.push(u8::from(s.lit));
        }
        u32s(&mut w, self.offsets.len() as u32);
        self.offsets.iter().for_each(|&v| u32s(&mut w, v));
        u32s(&mut w, self.links.len() as u32);
        self.links.iter().for_each(|&v| u32s(&mut w, v));
        u32s(&mut w, self.gathers.len() as u32);
        self.gathers.iter().for_each(|&v| u32s(&mut w, v));
        u32s(&mut w, self.gather_words.len() as u32);
        self.gather_words.iter().for_each(|&v| u32s(&mut w, v));
        u32s(&mut w, self.pages.len() as u32);
        for p in &self.pages {
            u32s(&mut w, p.page);
            p.grid.iter().chain(&p.crop).for_each(|&v| u32s(&mut w, v));
            u32s(&mut w, p.texels.len() as u32);
            p.texels.iter().for_each(|&v| u32s(&mut w, v));
        }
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
            Ok(Surfel { position: r.v3()?, normal: r.v3()?, rho: r.v3()?, lit: r.take(1)?[0] != 0 })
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
        if r.at != bytes.len() {
            return Err(LiveBounceError::Malformed("trailing bytes"));
        }
        let lb = Self { state_hash, to_sun, k, surfels, offsets, links, gathers, gather_words, pages };
        lb.check()?;
        Ok(lb)
    }

    /// The rows, senders, gathers and crops agree with the surfels.
    fn check(&self) -> Result<(), LiveBounceError> {
        let n = self.surfels.len();
        if n > MAX_SURFELS {
            return Err(LiveBounceError::Malformed("more surfels than a word names"));
        }
        if self.offsets.len() != n + 1
            || self.offsets.first() != Some(&0)
            || self.offsets.windows(2).any(|w| w[0] > w[1])
            || self.offsets.last().map(|&l| l as usize) != Some(self.links.len())
        {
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
        let count = self.gather_count() as u32;
        for p in &self.pages {
            let [cx, cy, cw, ch] = p.crop;
            if cx + cw > p.grid[0] || cy + ch > p.grid[1] || p.texels.len() != (cw * ch) as usize {
                return Err(LiveBounceError::Malformed("a page's crop disagrees with its texels"));
            }
            if p.texels.iter().any(|&g| g != NO_GATHER && g >= count) {
                return Err(LiveBounceError::Malformed("a texel names a gather outside the file"));
            }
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
        let g = g as usize;
        match (self.gathers.get(g), self.gathers.get(g + 1)) {
            (Some(&a), Some(&b)) => self.gather_words.get(a as usize..b as usize).unwrap_or(&[]),
            _ => &[],
        }
    }

    /// Reads the file at `path`.
    pub fn read(path: &Path) -> Result<Self, LiveBounceError> {
        let bytes = std::fs::read(path).map_err(|source| LiveBounceError::Io { path: path.to_owned(), source })?;
        Self::from_bytes(&bytes)
    }

    /// Writes the file at `path`, staged beside it and renamed.
    pub fn write(&self, path: &Path) -> Result<(), LiveBounceError> {
        let io = |source| LiveBounceError::Io { path: path.to_owned(), source };
        let tmp = path.with_extension("h2lb.tmp");
        std::fs::write(&tmp, self.to_bytes()).map_err(io)?;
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
/// `gi.bounce` and `gi.bounce.view`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Mode {
    /// The bundle's `ambient` with the sun's bounce moved to the live sun.
    #[default]
    Drawn,
    /// The live sun's bounce alone, nothing else.
    Alone,
    /// Off: the bundle's `ambient` as baked.
    Off,
}

impl Mode {
    /// The word the receive pass reads.
    pub fn word(self) -> u32 {
        match self {
            Mode::Drawn => 0,
            Mode::Alone => 1,
            Mode::Off => 2,
        }
    }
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
    /// Full relight-and-bounce passes over every surfel (the reference).
    pub full_passes: u32,
    /// After them, keep `I` as the reference.
    pub keep_reference: bool,
    /// Relight every surfel, then bounce slice `(stride, slice)`.
    pub bounce: Option<(u32, u32)>,
    /// Receive the pages of slice `(stride, slice)` (an index over the
    /// file's pages) in `mode`.
    pub receive: Option<(u32, u32)>,
    pub mode: Mode,
}

impl Work {
    /// Whether the frame does anything.
    pub fn is_idle(&self) -> bool {
        self.sun_map.is_none() && self.full_passes == 0 && !self.keep_reference && self.bounce.is_none() && self.receive.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Reference { done: u32 },
    Live,
}

/// The order the passes run in, the same on the GPU and in [`Solver`]: a
/// function of the frames asked and the sun each gave, never the clock.
///
/// The reference phase solves the baked sun ([`REFERENCE_PASSES`], a few a
/// frame); the live phase then relights every surfel each frame, bounces
/// one slice and receives one slice of pages, from the frame the sun, its
/// strength or the mode changes until [`SETTLE_FRAMES`] after (the mode
/// off: one sweep of the pages), and then idles. A sun moved every frame
/// keeps the passes running; where it stops, the result is the fixed
/// point of that sun, whatever path it took.
#[derive(Clone, Debug, PartialEq)]
pub struct Schedule {
    phase: Phase,
    /// The live sun, strength and mode the last working frame saw.
    last: Option<([f32; 3], f32, Mode)>,
    /// Where the depth map was last drawn towards.
    map: Option<[f32; 3]>,
    /// Working frames since the last change.
    since: u32,
    /// Working frames of the live phase: the slices' clock.
    frame: u32,
}

impl Default for Schedule {
    fn default() -> Self {
        Self::new()
    }
}

impl Schedule {
    pub const fn new() -> Self {
        Self { phase: Phase::Reference { done: 0 }, last: None, map: None, since: 0, frame: 0 }
    }

    /// Whether the reference is solved.
    pub fn live(&self) -> bool {
        self.phase == Phase::Live
    }

    /// Whether the live phase has stopped for a still sun.
    pub fn settled(&self) -> bool {
        self.live() && self.since >= self.settle()
    }

    fn settle(&self) -> u32 {
        match self.last {
            Some((_, _, Mode::Off)) => RECEIVE_SLICES,
            _ => SETTLE_FRAMES,
        }
    }

    /// This frame's work for the live sun `to_sun` at strength `scale` in
    /// `mode`, the bundle's sun baked towards `baked`.
    pub fn next(&mut self, baked: [f32; 3], to_sun: [f32; 3], scale: f32, mode: Mode) -> Work {
        if let Phase::Reference { done } = self.phase {
            let n = REFERENCE_PER_FRAME.min(REFERENCE_PASSES - done);
            let sun_map = (self.map != Some(baked)).then_some(baked);
            self.map = Some(baked);
            let done = done + n;
            let keep = done >= REFERENCE_PASSES;
            self.phase = if keep { Phase::Live } else { Phase::Reference { done } };
            return Work { sun_map, to_sun: baked, scale: 1.0, full_passes: n, keep_reference: keep, mode, ..Work::default() };
        }
        // Off ignores the sun: moving it changes nothing drawn.
        let key = if mode == Mode::Off { ([0.0; 3], 0.0, mode) } else { (to_sun, scale, mode) };
        if self.last != Some(key) {
            self.last = Some(key);
            self.since = 0;
        }
        if self.since >= self.settle() {
            return Work { to_sun, scale, mode, ..Work::default() };
        }
        let sun_map = (mode != Mode::Off && self.map != Some(to_sun)).then_some(to_sun);
        if sun_map.is_some() {
            self.map = Some(to_sun);
        }
        let f = self.frame;
        self.frame = self.frame.wrapping_add(1);
        self.since += 1;
        Work {
            sun_map,
            to_sun,
            scale,
            bounce: (mode != Mode::Off).then_some((BOUNCE_SLICES, f % BOUNCE_SLICES)),
            receive: Some((RECEIVE_SLICES, f % RECEIVE_SLICES)),
            mode,
            ..Work::default()
        }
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

/// The CPU reference of the passes: the same [`Schedule`], the same sums.
/// Visibility is the caller's (`light_bake::transport::sun_share`'s shadow
/// ray in the tests, the depth map on the GPU).
#[derive(Clone, Debug)]
pub struct Solver<'a> {
    pub lb: &'a LiveBounce,
    pub schedule: Schedule,
    /// Radiance out of each surfel.
    pub radiance: Vec<[f32; 3]>,
    /// Light gathered at each surfel: the live solve's.
    pub indirect: Vec<[f32; 3]>,
    /// The same at the baked sun.
    pub reference: Vec<[f32; 3]>,
    /// Radiance out of each surfel at the baked sun: what a texel's gather
    /// reads for `E_ref`.
    pub reference_radiance: Vec<[f32; 3]>,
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
            radiance: vec![[0.0; 3]; n],
            indirect: vec![[0.0; 3]; n],
            reference: vec![[0.0; 3]; n],
            reference_radiance: vec![[0.0; 3]; n],
            received: vec![None; lb.pages.len()],
        }
    }

    fn relight(&mut self, d: &[[f32; 3]]) {
        for (i, s) in self.lb.surfels.iter().enumerate() {
            self.radiance[i] = std::array::from_fn(|c| s.rho[c] * (d[i][c] + self.indirect[i][c]));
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

    /// Texel `(gx, gy)`'s value on page `p` (an index over the file's
    /// pages) in `mode`, over the bundle's `ambient` there.
    pub fn texel(&self, p: usize, gx: u32, gy: u32, ambient: [f32; 3], mode: Mode) -> [f32; 3] {
        let g = self.lb.pages[p].gather_at(gx, gy);
        match mode {
            Mode::Off => ambient,
            Mode::Alone => self.gathered(g, &self.radiance),
            Mode::Drawn => {
                let (live, base) = (self.gathered(g, &self.radiance), self.gathered(g, &self.reference_radiance));
                std::array::from_fn(|c| (ambient[c] + live[c] - base[c]).max(0.0))
            }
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
        let w = self.schedule.next(self.lb.to_sun, to_sun, scale, mode);
        let need_direct = w.full_passes > 0 || w.bounce.is_some();
        let d = if need_direct { direct(self.lb, w.to_sun, w.scale, &visible(w.to_sun)) } else { Vec::new() };
        for _ in 0..w.full_passes {
            self.relight(&d);
            self.bounce(1, 0);
        }
        if w.keep_reference {
            self.reference.clone_from(&self.indirect);
            self.reference_radiance.clone_from(&self.radiance);
        }
        if let Some((stride, slice)) = w.bounce {
            self.relight(&d);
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
