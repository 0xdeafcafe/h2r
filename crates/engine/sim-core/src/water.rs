//! Water waves as simulation state (docs/engine/native-render/water.md,
//! "Waves as simulation state").
//!
//! A wave is a function of a surface's place and the game tick, so every
//! peer, a paused game and a replay read the same height: the clock is
//! [`game_seconds`] of the tick, never a wall clock, and the maths holds
//! no render or game type. The renderer's CPU reference
//! (`native_render::water::reference`) re-exports [`signed`],
//! [`displacement_texel`], [`Wave`] and [`displace`] from here, so the
//! shader's maths and the simulation's have one source.
//!
//! The seam: a game's loader builds a [`WaveBody`] from its water and
//! publishes its level's [`Bodies`]; anything in the simulation asks
//! [`Bodies::sample`] (or [`Bodies::depth`]) for the surface at a point
//! and a tick. Nothing here names a game.

use std::sync::{Arc, RwLock};

mod grid;
use grid::{EDGE, Index, barycentric};
#[cfg(test)]
use grid::Grid;

/// Game ticks a second (the sim's fixed rate).
pub const TICKS_PER_SECOND: u32 = 30;

/// The water's clock at game tick `tick`, in seconds: the same tick is
/// the same time on every peer, a paused game's tick does not move, and a
/// replay's tick is the recorded one.
pub fn game_seconds(tick: u32) -> f32 {
    (f64::from(tick) / f64::from(TICKS_PER_SECOND)) as f32
}

/// A wave map's texel `t` (0..1) as the signed value it stands for:
/// `t * range - range / 2`.
pub fn signed(t: f32, range: f32) -> f32 {
    t * range - 0.5 * range
}

/// One displacement fetch's three values: the texel's green on the
/// forward axis (range y), red on the side axis (range x), blue up
/// (range z), as the vertex microcode routes them.
pub fn displacement_texel(texel: [f32; 3], range: [f32; 3]) -> [f32; 3] {
    [signed(texel[1], range[1]), signed(texel[0], range[0]), signed(texel[2], range[2])]
}

/// The inputs of a vertex's displacement.
#[derive(Clone, Copy, Debug)]
pub struct Wave {
    /// The main and aux fetches' values ([`displacement_texel`]).
    pub main: [f32; 3],
    pub aux: [f32; 3],
    /// `wave_height`, `wave_height_aux`.
    pub heights: [f32; 2],
    /// The displacement array's scale (x, y).
    pub scale: [f32; 2],
    /// The vertex's wave amplitude (its water value 0).
    pub amplitude: f32,
    /// The global shape's height and choppiness factors (1, 1 for none).
    pub shape: [f32; 2],
    /// `choppiness_forward`, `_backward`, `_side`.
    pub chop: [f32; 3],
}

/// How far a vertex moves along its tangent, its side (minus its
/// binormal) and its normal: the main and aux waves summed by their
/// heights, over the square root of the absolute UV scale product, times the
/// amplitude; forward chopped by the backward choppiness where it leans
/// back (>= 0) and the forward where it leans ahead, side by the side
/// choppiness, both by the shape's choppiness; up by the shape's height.
pub fn displace(w: &Wave) -> [f32; 3] {
    let area = (w.scale[0] * w.scale[1]).abs();
    if area == 0.0 {
        return [0.0; 3];
    }
    let k = w.amplitude / area.sqrt();
    let d: [f32; 3] = std::array::from_fn(|i| (w.main[i] * w.heights[0] + w.aux[i] * w.heights[1]) * k);
    let forward = d[0] * if d[0] >= 0.0 { w.chop[1] } else { w.chop[0] } * w.shape[1];
    let side = d[1] * w.chop[2] * w.shape[1];
    [forward, side, d[2] * w.shape[0]]
}

/// RGBA8 texels in `layers` square slices stacked down one image (the
/// water pack's arrays), read as the water's samplers do: bilinear within
/// a slice, the two nearest slices mixed, wrapped or clamped at the edge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Texels {
    pub width: u32,
    /// One slice's height.
    pub slice_height: u32,
    pub layers: u32,
    /// `width * slice_height * layers` RGBA8 texels, rows down.
    pub rgba: Vec<u8>,
    pub wrap: bool,
}

impl Texels {
    /// A stack of `layers` slices of `width` by `slice_height` texels;
    /// `None` when `rgba` is not that many texels or a size is 0.
    pub fn new(width: u32, slice_height: u32, layers: u32, rgba: Vec<u8>, wrap: bool) -> Option<Self> {
        let want = width as usize * slice_height as usize * layers as usize * 4;
        (width > 0 && slice_height > 0 && layers > 0 && rgba.len() == want).then_some(Self { width, slice_height, layers, rgba, wrap })
    }

    fn texel(&self, layer: u32, x: i64, y: i64) -> [f32; 4] {
        let (w, h) = (i64::from(self.width), i64::from(self.slice_height));
        let (x, y) = if self.wrap { (x.rem_euclid(w), y.rem_euclid(h)) } else { (x.clamp(0, w - 1), y.clamp(0, h - 1)) };
        let at = ((layer as usize * h as usize + y as usize) * w as usize + x as usize) * 4;
        std::array::from_fn(|i| f32::from(self.rgba[at + i]) / 255.0)
    }

    /// Slice `layer` at `uv`, bilinear.
    pub fn sample(&self, uv: [f32; 2], layer: u32) -> [f32; 4] {
        let fx = uv[0] * self.width as f32 - 0.5;
        let fy = uv[1] * self.slice_height as f32 - 0.5;
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let (a, b) = (self.texel(layer, x0, y0), self.texel(layer, x0 + 1, y0));
        let (c, d) = (self.texel(layer, x0, y0 + 1), self.texel(layer, x0 + 1, y0 + 1));
        std::array::from_fn(|i| {
            let top = a[i] + (b[i] - a[i]) * tx;
            let bottom = c[i] + (d[i] - c[i]) * tx;
            top + (bottom - top) * ty
        })
    }

    /// The array at slice position `z` (0..1 through its slices, wrapping),
    /// the two nearest slices mixed (`water_array` in `water.wgsl`).
    pub fn fetch(&self, uv: [f32; 2], z: f32) -> [f32; 4] {
        let n = self.layers;
        let s = z.rem_euclid(1.0) * n as f32;
        let lo = (s.floor() as u32) % n;
        let hi = (lo + 1) % n;
        let f = s.fract();
        let (a, b) = (self.sample(uv, lo), self.sample(uv, hi));
        std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f)
    }
}

/// A look's wave values, as the water block steps them
/// (`native_render::water::look_block`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WaveLook {
    /// The displacement array's transform: scale x, y, offset x, y; the
    /// main wave's, its offset scrolling by `displ_scroll` a second.
    pub displ_xform: [f32; 4],
    pub displ_scroll: [f32; 2],
    /// The aux wave's transform, its offset scrolling by `slope_scroll` a second.
    pub slope_xform: [f32; 4],
    pub slope_scroll: [f32; 2],
    /// `displacement_range_x`, `_y`, `_z`.
    pub range: [f32; 3],
    /// `wave_height`, `wave_height_aux`.
    pub heights: [f32; 2],
    /// `choppiness_forward`, `_backward`, `_side`.
    pub chop: [f32; 3],
    /// `time_warp_period`, `time_warp_aux_period`: seconds a slice cycle.
    pub periods: [f32; 2],
}

/// Where in a cycle `seconds` is for a `period` (0 for none).
fn warp(period: f32, seconds: f32) -> f32 {
    if period > 0.0 { (seconds / period).fract() } else { 0.0 }
}

impl WaveLook {
    /// The slice positions of the main and aux fetches at `seconds`.
    pub fn slices(&self, seconds: f32) -> [f32; 2] {
        [warp(self.periods[0], seconds), warp(self.periods[1], seconds)]
    }

    /// The main wave's transform at `seconds`: its offset scrolled and
    /// wrapped.
    pub fn main_xform(&self, seconds: f32) -> [f32; 4] {
        let mut x = self.displ_xform;
        x[2] = (x[2] + self.displ_scroll[0] * seconds).rem_euclid(1.0);
        x[3] = (x[3] + self.displ_scroll[1] * seconds).rem_euclid(1.0);
        x
    }

    /// The aux wave's transform at `seconds`: its offset scrolled and
    /// wrapped.
    pub fn aux_xform(&self, seconds: f32) -> [f32; 4] {
        let mut x = self.slope_xform;
        x[2] = (x[2] + self.slope_scroll[0] * seconds).rem_euclid(1.0);
        x[3] = (x[3] + self.slope_scroll[1] * seconds).rem_euclid(1.0);
        x
    }

    /// A vertex's displacement (forward, side, up) at `uv` with
    /// `amplitude` and the global `shape` (height, choppiness) at
    /// `seconds`, read from `array`: the vertex stage of `water.wgsl`.
    pub fn displacement(&self, array: &Texels, uv: [f32; 2], amplitude: f32, shape: [f32; 2], seconds: f32) -> [f32; 3] {
        let [main_slice, aux_slice] = self.slices(seconds);
        let at = |x: [f32; 4], z: f32| {
            let t = array.fetch([uv[0] * x[0] + x[2], uv[1] * x[1] + x[3]], z);
            displacement_texel([t[0], t[1], t[2]], self.range)
        };
        displace(&Wave {
            main: at(self.main_xform(seconds), main_slice),
            aux: at(self.aux_xform(seconds), aux_slice),
            heights: self.heights,
            scale: [self.displ_xform[0], self.displ_xform[1]],
            amplitude,
            shape,
            chop: self.chop,
        })
    }
}

/// How a surface's global shape is read.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Full waves everywhere.
    None,
    /// Painted: the map's red the height, green the choppiness, read at
    /// the vertex's shape coordinates.
    Painted(Texels),
    /// By depth under the surface: `saturate(depth / influence)`.
    Depth(f32),
}

/// One vertex: place, normal, texture coordinates, and the water's own
/// amplitude, depth and shape coordinates.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub amplitude: f32,
    pub depth: f32,
    pub shape_uv: [f32; 2],
}

/// A surface of one look: its triangles over its corners.
#[derive(Clone, Debug)]
pub struct WaveSurface {
    pub look: WaveLook,
    pub array: Arc<Texels>,
    pub shape: Shape,
    pub corners: Vec<Corner>,
    pub triangles: Vec<[u32; 3]>,
}

/// What a query reads: the surface's height (world z), its unit normal and
/// how fast the water under it runs, world units a second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Sample {
    pub height: f32,
    pub normal: [f32; 3],
    pub flow: [f32; 3],
}

/// A convex volume of water: where a surface has water under it, and how
/// that water runs.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Volume {
    /// Outward normals and distances: inside where `dot(normal, p) <= distance`.
    pub planes: Vec<[f32; 4]>,
    /// World units a second.
    pub flow: [f32; 3],
}

/// The least a plane's normal points up for the plane to be a volume's lid.
const LID: f32 = 0.5;

impl Volume {
    /// Whether `p` is inside its sides and above its bottom ([`within`]).
    pub fn holds(&self, p: [f32; 3]) -> bool {
        within(&self.planes, p)
    }
}

/// Whether `p` is inside the sides and above the bottom of a volume of
/// `planes`. Its lid is not read: the waves are the surface, and their crests
/// stand over it.
pub fn within(planes: &[[f32; 4]], p: [f32; 3]) -> bool {
    planes.iter().filter(|n| n[2] <= LID).all(|n| n[0] * p[0] + n[1] * p[1] + n[2] * p[2] <= n[3])
}

/// How far, in world units, the normal's finite differences reach.
pub const NORMAL_STEP: f32 = 0.05;

impl WaveSurface {
    fn shape_at(&self, shape_uv: [f32; 2], depth: f32) -> [f32; 2] {
        match &self.shape {
            Shape::None => [1.0, 1.0],
            Shape::Painted(map) => {
                let t = map.sample(shape_uv, 0);
                [t[0], t[1]]
            }
            Shape::Depth(influence) => [(depth / influence.max(1e-6)).clamp(0.0, 1.0), 1.0],
        }
    }

    /// The waved height at `(x, y)`: of the triangles holding it, the
    /// one whose height is nearest `z`. The vertex stage displaces a
    /// vertex by `n * up + side * across + t * forward`; a horizontal
    /// shift of the surface does not change a point's height to first
    /// order, so only the normal's share of the rise is taken.
    fn height_near(&self, index: Option<&Index>, x: f32, y: f32, z: f32, seconds: f32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let candidates = index.map_or(&self.triangles[..], |i| i.candidates(self, x, y));
        for t in candidates {
            let c = t.map(|k| &self.corners[k as usize]);
            let Some([l0, l1]) = barycentric(c, x, y) else { continue };
            let l2 = 1.0 - l0 - l1;
            if l0 < EDGE || l1 < EDGE || l2 < EDGE {
                continue;
            }
            let mix = |f: &dyn Fn(&Corner) -> f32| l0 * f(c[0]) + l1 * f(c[1]) + l2 * f(c[2]);
            let uv = [mix(&|k| k.uv[0]), mix(&|k| k.uv[1])];
            let shape = self.shape_at([mix(&|k| k.shape_uv[0]), mix(&|k| k.shape_uv[1])], mix(&|k| k.depth));
            let wave = self.look.displacement(&self.array, uv, mix(&|k| k.amplitude), shape, seconds);
            let n = [mix(&|k| k.normal[0]), mix(&|k| k.normal[1]), mix(&|k| k.normal[2])];
            let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
            let nz = if len > 1e-9 { n[2] / len } else { 1.0 };
            let height = mix(&|k| k.position[2]) + wave[2] * nz;
            if best.is_none_or(|h| (height - z).abs() < (h - z).abs()) {
                best = Some(height);
            }
        }
        best
    }
}

/// A body of water: its surfaces, which answer the height and normal of
/// the waves at a point and a tick, and the volumes under them. A body with
/// volumes has water inside them only; one with none has still water under
/// all of its surfaces, however deep.
#[derive(Clone, Debug, Default)]
pub struct WaveBody {
    pub surfaces: Vec<WaveSurface>,
    pub volumes: Vec<Volume>,
}

/// Something the simulation asks for the water surface at a point.
pub trait WaveSurfaces: Send + Sync {
    /// The surface over or under `position` (world, z up) at game tick
    /// `tick`: of the surfaces holding its x and y, the one whose height
    /// is nearest its z. `None` where no surface holds the point.
    fn sample(&self, position: [f32; 3], tick: u32) -> Option<Sample>;

    /// [`WaveSurfaces::sample`] for a point under the surface only: `None`
    /// also where the surface found is not above `position`, and then no
    /// normal is worked out (a buoyancy corner out of the water, the
    /// common case, costs one height query, not five).
    fn sample_under(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        self.sample(position, tick).filter(|s| under(s.height, position))
    }
}

/// Whether a surface at `height` is above `position`: a finite, positive
/// depth, the test a buoyancy point takes.
fn under(height: f32, position: [f32; 3]) -> bool {
    let depth = height - position[2];
    depth.is_finite() && depth > 0.0
}

struct IndexedBody {
    body: WaveBody,
    index: Vec<Index>,
}

impl WaveSurfaces for IndexedBody {
    fn sample(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        self.body.query(&self.index, position, tick, false)
    }

    fn sample_under(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        self.body.query(&self.index, position, tick, true)
    }
}

impl WaveSurfaces for WaveBody {
    fn sample(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        self.query(&[], position, tick, false)
    }

    fn sample_under(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        self.query(&[], position, tick, true)
    }
}

impl WaveBody {
    /// Index the level's immutable surfaces once. Taking ownership prevents
    /// subsequent mesh edits from leaving the triangle lists stale.
    pub fn indexed(self) -> impl WaveSurfaces {
        let index = self.surfaces.iter().map(Index::new).collect();
        IndexedBody { body: self, index }
    }

    /// `under_only`: [`WaveSurfaces::sample_under`], `None` before the
    /// normal's four taps when the surface is not above the point.
    fn query(&self, index: &[Index], position: [f32; 3], tick: u32, under_only: bool) -> Option<Sample> {
        let seconds = game_seconds(tick);
        let [x, y, z] = position;
        let height = |px: f32, py: f32| -> Option<f32> {
            self.surfaces
                .iter()
                .enumerate()
                .filter_map(|(i, s)| s.height_near(index.get(i), px, py, z, seconds))
                .min_by(|a, b| (a - z).abs().total_cmp(&(b - z).abs()))
        };
        let h = height(x, y)?;
        if under_only && !under(h, position) {
            return None;
        }
        let flow = match self.volumes.iter().find(|v| v.holds(position)) {
            Some(volume) => volume.flow,
            None if self.volumes.is_empty() => [0.0; 3],
            None => return None,
        };
        let e = NORMAL_STEP;
        // A slope the edge of the water cannot give is flat on that axis.
        let slope = |lo: Option<f32>, hi: Option<f32>| match (lo, hi) {
            (Some(lo), Some(hi)) => (hi - lo) / (2.0 * e),
            _ => 0.0,
        };
        let sx = slope(height(x - e, y), height(x + e, y));
        let sy = slope(height(x, y - e), height(x, y + e));
        let len = (sx * sx + sy * sy + 1.0).sqrt();
        Some(Sample { height: h, normal: [-sx / len, -sy / len, 1.0 / len], flow })
    }
}

/// The bodies of water the level holds, for the simulation.
#[derive(Default)]
pub struct Bodies {
    held: RwLock<Vec<Arc<dyn WaveSurfaces>>>,
}

impl Bodies {
    /// Adds a body (a game's loader, with its level).
    pub fn register(&self, body: Arc<dyn WaveSurfaces>) {
        self.held.write().unwrap_or_else(|e| e.into_inner()).push(body);
    }

    /// Drops every body (a map change).
    pub fn clear(&self) {
        self.held.write().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// How many bodies are held.
    pub fn len(&self) -> usize {
        self.held.read().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The surface at `position` at `tick`: of the bodies that hold the
    /// point, the one whose height is nearest its z.
    pub fn sample(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        self.held
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter_map(|b| b.sample(position, tick))
            .min_by(|a, b| (a.height - position[2]).abs().total_cmp(&(b.height - position[2]).abs()))
    }

    /// [`Bodies::sample`] for a point under the surface only (what a
    /// buoyancy point reads): the same answer filtered to a surface above
    /// `position`. With one body, as a level has, the body skips the
    /// normal of a point out of the water ([`WaveSurfaces::sample_under`]);
    /// with more, the nearest body is chosen first, as `sample` chooses it.
    pub fn sample_under(&self, position: [f32; 3], tick: u32) -> Option<Sample> {
        let held = self.held.read().unwrap_or_else(|e| e.into_inner());
        if let [one] = held.as_slice() {
            return one.sample_under(position, tick);
        }
        drop(held);
        self.sample(position, tick).filter(|s| under(s.height, position))
    }

    /// How far `position` is below the surface at `tick` (positive under
    /// it): what a buoyancy or swim test reads. `None` over no water.
    pub fn depth(&self, position: [f32; 3], tick: u32) -> Option<f32> {
        self.sample(position, tick).map(|s| s.height - position[2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One slice, 2x2, every texel `v`.
    fn flat(v: [u8; 4]) -> Texels {
        Texels::new(2, 2, 1, v.repeat(4), true).unwrap()
    }

    fn look() -> WaveLook {
        WaveLook {
            displ_xform: [4.0, 4.0, 0.0, 0.0],
            displ_scroll: [0.0, 0.0],
            slope_xform: [2.0, 2.0, 0.25, 0.5],
            slope_scroll: [0.1, -0.2],
            range: [1.0, 1.0, 2.0],
            heights: [1.0, 0.5],
            chop: [1.0, 1.0, 1.0],
            periods: [4.0, 5.0],
        }
    }

    fn surface(array: Texels) -> WaveSurface {
        let corner = |x: f32, y: f32| Corner { position: [x, y, 10.0], normal: [0.0, 0.0, 1.0], uv: [x, y], amplitude: 3.0, depth: 1.0, shape_uv: [0.0; 2] };
        WaveSurface {
            look: look(),
            array: Arc::new(array),
            shape: Shape::None,
            corners: vec![corner(0.0, 0.0), corner(8.0, 0.0), corner(0.0, 8.0), corner(8.0, 8.0)],
            triangles: vec![[0, 1, 2], [3, 2, 1]],
        }
    }

    #[test]
    fn indexed_queries_keep_winding_edge_tolerance_ties_and_normal_taps() {
        let mut s = surface(Texels::new(1, 1, 2, vec![0, 0, 0, 255, 0, 0, 255, 255], true).unwrap());
        let mut v = s.corners[0];
        s.corners.clear();
        s.triangles.clear();
        for j in 0..=16 {
            for i in 0..=16 {
                v.position = [i as f32, j as f32, (i * j) as f32 * 0.1];
                s.corners.push(v);
                if i != 0 && j != 0 {
                    let k = j * 17 + i;
                    s.triangles.extend([[k - 18, k - 17, k - 1], [k, k - 17, k - 1]]);
                }
            }
        }
        s.triangles.push([0, 0, 0]);
        let g = Grid::new(&s).expect("index this sheet");
        assert!(g.candidates(7.0, 7.0).unwrap().len() < s.triangles.len() / 4);
        assert!(g.candidates(f32::MAX, 4.0).is_none());
        let mut upper = s.clone();
        for c in &mut upper.corners {
            c.position[2] += 10.0;
        }
        let direct = WaveBody { surfaces: vec![s, upper], ..Default::default() };
        let indexed = direct.clone().indexed();
        for x in [-1.0, -0.000005, 0.0, 1.99, 2.0, 2.01, 7.5, 8.0, 12.0, 16.0, 16.000005, 17.0] {
            for y in [0.0, 0.25, 4.0, 7.5, 8.01, 16.0] {
                for z in [-5.0, 5.0, 30.0] {
                    for tick in [0, 73] {
                        let p = [x, y, z];
                        assert_eq!(indexed.sample(p, tick), direct.sample(p, tick), "{p:?} at {tick}");
                    }
                }
            }
        }
        assert!(indexed.sample([-0.000005, 0.25, 0.0], 0).is_some());
        let i = Index::new(&direct.surfaces[0]);
        assert!(i.candidates(&direct.surfaces[0], 40.0, 4.0).is_empty(), "off the sheet, nothing to walk");
        assert!(!i.candidates(&direct.surfaces[0], 16.000005, 4.0).is_empty(), "within the margin, the walk decides");
    }

    /// `sample_under` is `sample` kept to points under the surface, from a
    /// body direct or indexed, and from the bodies with one or two held
    /// (with two, the nearest is chosen before the filter, as `sample` does).
    #[test]
    fn sampling_under_the_surface_is_the_sample_kept_to_points_under_it() {
        let mut s = surface(Texels::new(1, 1, 2, vec![0, 0, 0, 255, 0, 0, 255, 255], true).unwrap());
        for c in &mut s.corners {
            c.position[2] += 0.5 * c.position[0];
        }
        let mut upper = s.clone();
        for c in &mut upper.corners {
            c.position[2] += 3.0;
        }
        let direct = WaveBody { surfaces: vec![s.clone()], ..Default::default() };
        let indexed = direct.clone().indexed();
        let one = Bodies::default();
        one.register(Arc::new(direct.clone().indexed()));
        let two = Bodies::default();
        two.register(Arc::new(direct.clone()));
        two.register(Arc::new(WaveBody { surfaces: vec![upper], ..Default::default() }));
        let kept = |s: Option<Sample>, p: [f32; 3]| s.filter(|s| s.height - p[2] > 0.0);
        let mut wet = 0;
        for x in [-60.0, -1.0, -0.005, 0.5, 2.0, 4.0, 7.9, 8.005, 90.0] {
            for y in [-40.0, 0.5, 4.0, 7.5, 50.0] {
                for z in [-10.0, 0.0, 1.0, 2.5, 3.9, 6.0, 30.0] {
                    for tick in [0, 41] {
                        let p = [x, y, z];
                        assert_eq!(direct.sample_under(p, tick), kept(direct.sample(p, tick), p), "{p:?}");
                        assert_eq!(indexed.sample_under(p, tick), kept(indexed.sample(p, tick), p), "{p:?}");
                        assert_eq!(one.sample_under(p, tick), kept(one.sample(p, tick), p), "{p:?}");
                        assert_eq!(two.sample_under(p, tick), kept(two.sample(p, tick), p), "{p:?}");
                        wet += usize::from(one.sample_under(p, tick).is_some());
                    }
                }
            }
        }
        assert!(wet > 0, "some points are under the water");
    }

    /// Water with volumes is in them alone, its waves over their lids, and
    /// runs as the first that holds a point does.
    #[test]
    fn water_with_volumes_is_inside_them_and_runs_as_they_do() {
        let planes = |x: [f32; 2]| vec![[1.0, 0.0, 0.0, x[1]], [-1.0, 0.0, 0.0, -x[0]], [0.0, 0.0, 1.0, 10.0], [0.0, 0.0, -1.0, -6.0]];
        let still = Volume { planes: planes([0.0, 4.0]), flow: [0.0; 3] };
        let river = Volume { planes: planes([3.0, 6.0]), flow: [0.0, 2.0, 0.0] };
        // The waves' top, over the lid at 10.
        let body = WaveBody { surfaces: vec![surface(flat([0, 0, 255, 255]))], volumes: vec![still, river] };
        let at = |x: f32, z: f32| body.sample_under([x, 4.0, z], 0).map(|s| s.flow);
        assert_eq!(at(1.0, 8.0), Some([0.0; 3]));
        assert_eq!(at(3.5, 8.0), Some([0.0; 3]), "in both: the first's");
        assert_eq!(at(5.0, 8.0), Some([0.0, 2.0, 0.0]));
        assert_eq!(at(5.0, 10.5), Some([0.0, 2.0, 0.0]), "in a crest over the lid");
        assert_eq!(at(7.0, 8.0), None, "beside them");
        assert_eq!(at(5.0, 5.0), None, "under the bottom");
        let open = WaveBody { volumes: Vec::new(), ..body.clone() };
        assert_eq!(open.sample_under([7.0, 4.0, -90.0], 0).map(|s| s.flow), Some([0.0; 3]), "with none, all of it");
    }

    #[test]
    fn tiny_and_heavily_overlapping_sheets_keep_the_full_walk() {
        let mut s = surface(flat([0, 0, 0, 255]));
        assert!(Grid::new(&s).is_none());
        s.triangles = s.triangles.repeat(64);
        assert!(Grid::new(&s).is_none());
        let direct = WaveBody { surfaces: vec![s], ..Default::default() };
        let indexed = direct.clone().indexed();
        assert_eq!(indexed.sample([4.0, 4.0, 6.0], 9), direct.sample([4.0, 4.0, 6.0], 9));
    }

    #[test]
    fn the_same_tick_is_the_same_time_and_time_follows_ticks() {
        assert_eq!(game_seconds(0), 0.0);
        assert_eq!(game_seconds(30), 1.0);
        assert_eq!(game_seconds(45), 1.5);
        assert_eq!(game_seconds(123_456).to_bits(), game_seconds(123_456).to_bits());
        assert!(game_seconds(31) > game_seconds(30));
    }

    #[test]
    fn a_stack_mixes_its_two_nearest_slices_and_wraps() {
        // Two slices, 1x1: red 0 then red 255.
        let t = Texels::new(1, 1, 2, vec![0, 0, 0, 255, 255, 0, 0, 255], true).unwrap();
        assert!((t.fetch([0.5, 0.5], 0.0)[0] - 0.0).abs() < 1e-6);
        assert!((t.fetch([0.5, 0.5], 0.25)[0] - 0.5).abs() < 1e-6);
        assert!((t.fetch([0.5, 0.5], 0.5)[0] - 1.0).abs() < 1e-6);
        // Past the last slice it mixes back to the first.
        assert!((t.fetch([0.5, 0.5], 0.75)[0] - 0.5).abs() < 1e-6);
        assert!(Texels::new(1, 1, 2, vec![0; 4], true).is_none());
    }

    #[test]
    fn a_wave_height_is_the_surface_plus_the_displaced_rise() {
        // Every texel (0, 0, 255): up reads the range's top, +1.
        let body = WaveBody { surfaces: vec![surface(flat([0, 0, 255, 255]))], ..Default::default() };
        let s = body.sample([4.0, 4.0, 10.0], 0).unwrap();
        // Both axes scale by four, so the divisor is sqrt(4 * 4).
        assert!((s.height - (10.0 + 1.5 * 3.0 / 4.0)).abs() < 1e-4, "{}", s.height);
        // Constant texels make a flat surface.
        assert!((s.normal[2] - 1.0).abs() < 1e-5);
    }

    #[test]
    fn the_height_is_a_function_of_the_tick_alone() {
        let a = Texels::new(1, 1, 2, vec![0, 0, 0, 255, 0, 0, 255, 255], true).unwrap();
        let body = WaveBody { surfaces: vec![surface(a)], ..Default::default() };
        let p = [3.0, 2.0, 10.0];
        let h = |t| body.sample(p, t).unwrap().height;
        assert_eq!(h(77).to_bits(), h(77).to_bits());
        assert_ne!(h(0).to_bits(), h(60).to_bits(), "the slices step with the tick");
        // Off the surface there is none.
        assert!(body.sample([20.0, 2.0, 10.0], 0).is_none());
    }

    #[test]
    fn bodies_answer_depth_below_the_waved_surface_and_clear() {
        let set = Bodies::default();
        assert_eq!(set.depth([4.0, 4.0, 9.0], 0), None);
        set.register(Arc::new(WaveBody { surfaces: vec![surface(flat([0, 0, 128, 255]))], ..Default::default() }));
        let d = set.depth([4.0, 4.0, 9.0], 0).unwrap();
        assert!(d > 0.9 && d < 1.2, "{d}");
        assert_eq!(set.len(), 1);
        set.clear();
        assert!(set.is_empty());
    }
}
