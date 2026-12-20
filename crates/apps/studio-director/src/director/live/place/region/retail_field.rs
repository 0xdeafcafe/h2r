//! Retail ground over a live destination: the in-game Director's library of
//! retail windows (read from the disc at run start, `retail_disc`), and the
//! relief field it lays along a destination, a chain of varied 64 wu
//! regions joined over overlaps of at least [`OVERLAP`] wu.
//! Design: docs/apps/studio-director/retail-ground.md, "In the game".

use std::sync::{Arc, Mutex};

use forge_shapes::noise::Stream;
use pathfind::terrain::{N, Window};

use super::retail_ground::{Model, Style, fill, read_models, vary_filled};
use super::{STEP, smooth};

/// A region's side, wu.
pub const TILE: f32 = (N - 1) as f32 * STEP;
/// The least overlap between neighbouring regions, wu: their heights blend
/// across it.
pub const OVERLAP: f32 = 16.;
/// The low-pass radius, wu: the field keeps the retail shapes smaller than
/// this, and the destination keeps its own larger ones (the canyon, its
/// banks and shelves).
pub const LOW_PASS: f32 = 32.;
/// The banks' high-pass, wu: a bank keeps retail shapes up to a window's
/// size.
pub const BANK_PASS: f32 = 48.;

type Filled = Arc<(Vec<f32>, Vec<bool>)>;

/// One style's retail windows with the level each came from, and their
/// filled heights as they are first used.
pub struct Library {
    pub style: Style,
    pub windows: Vec<(String, Window)>,
    /// The playable half: at least 55% floor, relief up to the median.
    pool: Vec<usize>,
    /// The steep quarter: at least 40% floor, relief from the 75th
    /// percentile, the cliffs and slopes that make banks.
    steep: Vec<usize>,
    /// Lowest and highest window relief.
    range: [f32; 2],
    filled: Mutex<Vec<Option<Filled>>>,
}

impl Library {
    pub fn new(style: Style, windows: Vec<(String, Window)>) -> Self {
        let mut reliefs: Vec<f32> = windows.iter().map(|(_, w)| w.relief()).collect();
        reliefs.sort_by(f32::total_cmp);
        let median = reliefs.get(reliefs.len() / 2).copied().unwrap_or(0.);
        let range = [reliefs.first().copied().unwrap_or(0.), reliefs.last().copied().unwrap_or(0.)];
        let mut pool: Vec<usize> = (0..windows.len()).filter(|&i| windows[i].1.fill >= 0.55 && windows[i].1.relief() <= median).collect();
        if pool.len() < 2 {
            pool = (0..windows.len()).collect();
        }
        let high = reliefs.get(reliefs.len() * 3 / 4).copied().unwrap_or(0.);
        let mut steep: Vec<usize> = (0..windows.len()).filter(|&i| windows[i].1.fill >= 0.4 && windows[i].1.relief() >= high).collect();
        if steep.len() < 2 {
            steep = pool.clone();
        }
        let filled = Mutex::new(vec![None; windows.len()]);
        Self { style, windows, pool, steep, range, filled }
    }

    fn filled(&self, i: usize) -> Filled {
        if let Some(f) = self.filled.lock().unwrap()[i].clone() {
            return f;
        }
        let f = Arc::new(fill(&self.windows[i].1));
        self.filled.lock().unwrap()[i] = Some(f.clone());
        f
    }
}

/// The committed placement statistics (`h2 playspace terrain --stats`).
const STATS: &str = include_str!("../../../../../../../../content/incursion/terrain/placement-stats.json");

/// The placement model that dresses `style`'s ground in a run.
pub fn model(style: Style) -> Option<Model> {
    read_models(STATS).ok()?.into_iter().find(|m| m.family == style.scenery_family())
}

static INSTALLED: Mutex<Vec<Arc<Library>>> = Mutex::new(Vec::new());

/// Makes `library` the one destinations of its style draw on, beside the
/// other styles' (`None` takes them all away: destinations go back to
/// procedural ground).
pub fn install(library: Option<Library>) {
    let mut installed = INSTALLED.lock().unwrap();
    match library {
        Some(library) => {
            installed.retain(|l| l.style != library.style);
            installed.push(Arc::new(library));
        }
        None => installed.clear(),
    }
}

thread_local! {
    static SCOPED: std::cell::RefCell<Vec<Arc<Library>>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Runs `f` with `library` installed on this thread only, over the
/// process's: a test's libraries never reach another test, and while any
/// is scoped the process's are not read.
pub fn with_library<T>(library: Arc<Library>, f: impl FnOnce() -> T) -> T {
    SCOPED.with(|s| s.borrow_mut().push(library));
    let out = f();
    SCOPED.with(|s| s.borrow_mut().pop());
    out
}

/// The library this thread's destinations of `style` draw on.
pub fn installed(style: Style) -> Option<Arc<Library>> {
    let pick = |list: &Vec<Arc<Library>>| list.iter().rev().find(|l| l.style == style).cloned();
    SCOPED.with(|s| {
        let scoped = s.borrow();
        if scoped.is_empty() { pick(&INSTALLED.lock().unwrap()) } else { pick(&scoped) }
    })
}

/// Retail relief on a 0.5 wu grid: the shapes smaller than [`LOW_PASS`]
/// of a chain of varied retail regions laid across `extent`.
#[derive(Clone, Debug, PartialEq)]
pub struct Field {
    /// World XY of sample `(0, 0)`.
    pub origin: [f32; 2],
    pub cols: usize,
    pub rows: usize,
    pub values: Vec<f32>,
    /// Each region: its origin, and the two windows drawn on (level,
    /// window origin, turn).
    pub regions: Vec<([f32; 2], [(String, [f32; 2], u8); 2])>,
}

/// Regions along a span so neighbours overlap by at least [`OVERLAP`]:
/// their starts.
fn starts(span: f32) -> Vec<f32> {
    if span <= TILE {
        return vec![0.];
    }
    let n = ((span - TILE) / (TILE - OVERLAP)).ceil() as usize + 1;
    let stride = (span - TILE) / (n - 1) as f32;
    (0..n).map(|i| i as f32 * stride).collect()
}

/// A separable box blur of `radius` samples, run twice.
pub fn blur(values: &[f32], cols: usize, rows: usize, radius: usize) -> Vec<f32> {
    let pass = |src: &[f32], len: usize, stride: usize, lines: usize, step: usize| -> Vec<f32> {
        let mut out = vec![0.; src.len()];
        for l in 0..lines {
            let at = |i: usize| src[l * step + i * stride];
            for i in 0..len {
                let (a, b) = (i.saturating_sub(radius), (i + radius).min(len - 1));
                let sum: f32 = (a..=b).map(at).sum();
                out[l * step + i * stride] = sum / (b - a + 1) as f32;
            }
        }
        out
    };
    let mut v = values.to_vec();
    for _ in 0..2 {
        v = pass(&v, cols, 1, rows, cols);
        v = pass(&v, rows, cols, cols, 1);
    }
    v
}

impl Field {
    /// Lays regions over `extent` (`[x0, y0, x1, y1]`, world): each two
    /// windows drawn from the library's playable pool (from two levels
    /// when it has them), varied, levelled to their median, blended with
    /// their neighbours by weights that ramp across each overlap, then the
    /// whole high-passed. Deterministic in `seed`.
    pub fn lay(library: &Library, extent: [f32; 4], seed: u32) -> Self {
        Self::lay_from(library, &library.pool, extent, seed, LOW_PASS)
    }

    /// [`Self::lay`] for banks: windows from the steep pool, high-passed at
    /// [`BANK_PASS`], so whole cliffs and ledges come through.
    pub fn lay_banks(library: &Library, extent: [f32; 4], seed: u32) -> Self {
        Self::lay_from(library, &library.steep, extent, seed, BANK_PASS)
    }

    fn lay_from(library: &Library, pool: &[usize], extent: [f32; 4], seed: u32, pass: f32) -> Self {
        let [x0, y0, x1, y1] = extent;
        let cols = ((x1 - x0) / STEP).round() as usize + 1;
        let rows = ((y1 - y0) / STEP).round() as usize + 1;
        let mut sum = vec![0f32; cols * rows];
        let mut weight = vec![0f32; cols * rows];
        let mut rng = Stream::new(seed ^ 0x0f1e_1d5a);
        let mut regions = Vec::new();
        let (along, across) = (starts(x1 - x0), starts(y1 - y0));
        for &sy in &across {
            for &sx in &along {
                let ia = pool[rng.next_u32() as usize % pool.len()];
                let mut ib = ia;
                for k in 0..16 {
                    let j = pool[rng.next_u32() as usize % pool.len()];
                    if j != ia && (library.windows[j].0 != library.windows[ia].0 || k >= 8) {
                        ib = j;
                        break;
                    }
                }
                let turns = [(rng.next_u32() % 8) as u8, (rng.next_u32() % 8) as u8];
                let (fa, fb) = (library.filled(ia), library.filled(ib));
                let (a, b) = (&library.windows[ia], &library.windows[ib]);
                let varied = vary_filled([(&a.1, (&fa.0, &fa.1)), (&b.1, (&fb.0, &fb.1))], turns, library.range, rng.next_u32());
                let mut floor: Vec<f32> = varied.heights.clone();
                floor.sort_by(f32::total_cmp);
                let level = floor[floor.len() / 2];
                // Full weight inside, ramping to nothing across an overlap;
                // a side on the extent's edge keeps full weight.
                let ramp = |d: f32, lo_edge: bool, hi_edge: bool| {
                    let lo = if lo_edge { 1. } else { smooth(d / OVERLAP) };
                    let hi = if hi_edge { 1. } else { smooth((TILE - d) / OVERLAP) };
                    lo.min(hi).max(1e-4)
                };
                let (c0, r0) = ((sx / STEP).round() as usize, (sy / STEP).round() as usize);
                for r in 0..N {
                    for c in 0..N {
                        let (gc, gr) = (c0 + c, r0 + r);
                        if gc >= cols || gr >= rows {
                            continue;
                        }
                        let (dx, dy) = (c as f32 * STEP, r as f32 * STEP);
                        let w = ramp(dx, sx == 0., sx == *along.last().unwrap()) * ramp(dy, sy == 0., sy == *across.last().unwrap());
                        let k = gr * cols + gc;
                        sum[k] += w * (varied.heights[r * N + c] - level);
                        weight[k] += w;
                    }
                }
                regions.push(([x0 + sx, y0 + sy], [(a.0.clone(), a.1.origin, turns[0]), (b.0.clone(), b.1.origin, turns[1])]));
            }
        }
        let joined: Vec<f32> = sum.iter().zip(&weight).map(|(s, w)| if *w > 0. { s / w } else { 0. }).collect();
        let low = blur(&joined, cols, rows, (pass / STEP / 2.) as usize);
        let values = joined.iter().zip(&low).map(|(j, l)| j - l).collect();
        Self { origin: [x0, y0], cols, rows, values, regions }
    }

    /// The field at a sample of its grid, or `None` off it.
    pub fn at(&self, x: f32, y: f32) -> Option<f32> {
        let (c, r) = ((x - self.origin[0]) / STEP, (y - self.origin[1]) / STEP);
        if c < 0. || r < 0. {
            return None;
        }
        let (c, r) = (c.round() as usize, r.round() as usize);
        (c < self.cols && r < self.rows).then(|| self.values[r * self.cols + c])
    }
}

#[cfg(test)]
#[path = "retail_field_tests.rs"]
mod tests;
