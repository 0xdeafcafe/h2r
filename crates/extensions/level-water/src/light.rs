//! The light on water somebody lays (docs/engine/native-render/water.md, "The
//! light on it"), measured from the baked light of what stands round it. No
//! lightmap was baked for such water, and a level's own water has no
//! coordinates on one that are meant to be read.
//!
//! ```text
//!  the level's faces, their pages ─> Baked: samples ─┐
//!  a body of water ──────────────────────────────────┴─> LightMap ─> h2::new
//! ```

use std::collections::HashMap;

use level_packs::water_pack::{Layout, Surface, map};
use native_render::gpu::Image;
use native_render::world::{LightmapKey, WorldVertex};

use crate::h2::Built;
use crate::sea;

type Point = [f32; 3];
type Bounds = (Point, Point);

/// World units between two samples of a face, and how many a level has before
/// they lie further apart.
const STEP: f32 = 1.0;
const SAMPLES: f32 = 65_536.0;
/// World units between two texels of a map, and the most of them a side.
const CELL: f32 = 1.0;
const SIDE: usize = 48;
/// A sample nearer than this counts little more than one this far off, so no
/// texel is one sample's own.
const SOFT: f64 = 0.75;
/// How far round water its light is looked for: the first of these with any.
const NEAR: [f32; 4] = [8.0, 32.0, 128.0, f32::INFINITY];
/// The cosine past which a face is turned away from the water: the far side of
/// a wall, or the hill on top of a cave.
const AWAY: f64 = -0.5;
/// What the game multiplies a surface by for a whole texel.
const DOUBLE: f32 = 2.0;
/// Two waters this near are one body.
const TOUCH: f32 = 0.02;
/// The page number of a built water's first [`LightMap`]; the next is one less.
const FIRST: i32 = -2;

/// The baked light at a place on a face.
#[derive(Clone, Copy, Debug)]
struct Sample {
    at: Point,
    facing: Point,
    /// Linear: 1 draws a face as bright as its own picture.
    light: [f32; 3],
    area: f32,
}

/// The baked light on what a level draws whole.
#[derive(Clone, Debug, Default)]
pub struct Baked {
    samples: Vec<Sample>,
}

struct Face<'a> {
    corners: [&'a WorldVertex; 3],
    page: LightmapKey,
    facing: Point,
    area: f32,
}

impl Baked {
    /// Of the ranges `parts` (their page, first index and count) of a world. A
    /// part with no page, or one `pages` has not, has no light to give.
    pub fn of(
        vertices: &[WorldVertex],
        indices: &[u32],
        parts: impl IntoIterator<Item = (Option<LightmapKey>, u32, u32)>,
        pages: &dyn Fn(LightmapKey) -> Option<Image>,
    ) -> Self {
        let mut read: HashMap<LightmapKey, Option<Image>> = HashMap::new();
        let mut faces = Vec::new();
        for (page, first, count) in parts {
            let Some(page) = page else { continue };
            if read.entry(page).or_insert_with(|| pages(page).filter(is_whole)).is_none() {
                continue;
            }
            let range = first as usize..(first as usize).saturating_add(count as usize);
            for t in indices.get(range).unwrap_or_default().chunks_exact(3) {
                let [Some(a), Some(b), Some(c)] = [t[0], t[1], t[2]].map(|i| vertices.get(i as usize)) else { continue };
                faces.extend(Face::of([a, b, c], page));
            }
        }
        let whole: f32 = faces.iter().map(|f| f.area).sum();
        let step = STEP.max((whole / SAMPLES).sqrt());
        let mut samples = Vec::new();
        for face in &faces {
            if let Some(Some(page)) = read.get(&face.page) {
                face.sample(page, step, &mut samples);
            }
        }
        Self { samples }
    }

    /// Whether the level has no baked light at all.
    pub fn is_empty(&self) -> bool {
        self.samples.is_empty()
    }
}

impl<'a> Face<'a> {
    fn of(corners: [&'a WorldVertex; 3], page: LightmapKey) -> Option<Self> {
        let [a, b, c] = corners.map(|v| v.position);
        let n = cross(sub(b, a), sub(c, a));
        let long = dot(n, n).sqrt();
        if !long.is_finite() || long <= 0.0 {
            return None;
        }
        let told = std::array::from_fn(|k| corners.iter().map(|v| v.normal[k]).sum::<f32>());
        let side = if dot(n, told) < 0.0 { -1.0 } else { 1.0 };
        Some(Self { corners, page, facing: n.map(|v| side * v / long), area: long / 2.0 })
    }

    /// Cuts the face in equal triangles about `step` across, and reads the page
    /// in the middle of each.
    fn sample(&self, page: &Image, step: f32, out: &mut Vec<Sample>) {
        let n = ((self.area.sqrt() / step).ceil() as usize).max(1);
        let part = 1.0 / n as f32;
        let mut read = |b: f32, c: f32| {
            let shares = [1.0 - b - c, b, c];
            let mix = |of: &dyn Fn(&WorldVertex) -> f32| self.corners.iter().zip(shares).map(|(v, s)| of(v) * s).sum::<f32>();
            out.push(Sample {
                at: [0, 1, 2].map(|k| mix(&|v| v.position[k])),
                facing: self.facing,
                light: texel(page, [0, 1].map(|k| mix(&|v| v.lightmap_uv[k]))).map(light_of),
                area: self.area * part * part,
            });
        };
        for i in 0..n {
            for j in 0..n - i {
                let (b, c) = (i as f32 * part, j as f32 * part);
                read(b + part / 3.0, c + part / 3.0);
                if i + j + 1 < n {
                    read(b + part * 2.0 / 3.0, c + part * 2.0 / 3.0);
                }
            }
        }
    }
}

/// The light of a page's value, 0 to 1. The game draws a surface at twice the
/// page times its picture, in the screen's values, and the water's shader takes
/// its light to the screen by a root: so water is as much darker for it as the
/// ground is.
fn light_of(value: f32) -> f32 {
    (DOUBLE * value).powi(2)
}

fn is_whole(page: &Image) -> bool {
    let (w, h) = (page.width as usize, page.height as usize);
    w > 0 && h > 0 && page.rgba.len() >= w * h * 4
}

/// The page at `uv`, between its texels.
fn texel(page: &Image, uv: [f32; 2]) -> [f32; 3] {
    let (w, h) = (page.width as usize, page.height as usize);
    let ([x0, x1], x) = beside(uv[0], w);
    let ([y0, y1], y) = beside(uv[1], h);
    let at = |x: usize, y: usize, c: usize| f32::from(page.rgba[(y * w + x) * 4 + c]) / 255.0;
    [0, 1, 2].map(|c| {
        let top = at(x0, y0, c) * (1.0 - x) + at(x1, y0, c) * x;
        let bottom = at(x0, y1, c) * (1.0 - x) + at(x1, y1, c) * x;
        top * (1.0 - y) + bottom * y
    })
}

/// The two texels of `n` that `t`, 0 to 1, is between, and how far on to the
/// second.
fn beside(t: f32, n: usize) -> ([usize; 2], f32) {
    let on = (t.clamp(0.0, 1.0) * n as f32 - 0.5).clamp(0.0, (n - 1) as f32);
    let first = on as usize;
    ([first, (first + 1).min(n - 1)], on - first as f32)
}

/// The light over a body of water, from above.
#[derive(Clone, Debug, PartialEq)]
pub struct LightMap {
    lo: [f32; 2],
    hi: [f32; 2],
    size: [usize; 2],
    /// Linear, rows from `lo`. The first and the last of a row are at its ends.
    texels: Vec<[f32; 3]>,
}

impl LightMap {
    /// Over the box of `water`, the places it has corners at. None where there
    /// is no baked light, or no water.
    pub fn over(baked: &[&Baked], water: &[Point]) -> Option<Self> {
        let (lo, hi) = bounds(water.iter().copied())?;
        let samples = NEAR.iter().map(|&far| near(baked, (lo, hi), far)).find(|found| !found.is_empty())?;
        let size = [0, 1].map(|k| (((hi[k] - lo[k]) / CELL).ceil() as usize + 1).clamp(2, SIDE));
        let is_flat = hi[2] - lo[2] <= native_render::world::WATER_FLAT;
        let top = |p: [f32; 2]| {
            if is_flat {
                return hi[2];
            }
            let far = |w: &Point| (w[0] - p[0]).powi(2) + (w[1] - p[1]).powi(2);
            water.iter().min_by(|a, b| far(a).total_cmp(&far(b))).map_or(hi[2], |w| w[2])
        };
        let place = |k: usize, i: usize| lo[k] + (hi[k] - lo[k]) * i as f32 / (size[k] - 1) as f32;
        let texels = (0..size[0] * size[1])
            .map(|i| {
                let p = [place(0, i % size[0]), place(1, i / size[0])];
                light_at(&samples, [p[0], p[1], top(p)])
            })
            .collect();
        Some(Self { lo: [lo[0], lo[1]], hi: [hi[0], hi[1]], size, texels })
    }

    /// Where a place is on the map, 0 to 1 over it, by its texels' middles.
    pub fn uv(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|k| {
            let long = self.hi[k] - self.lo[k];
            let part = if long > 0.0 { ((p[k] - self.lo[k]) / long).clamp(0.0, 1.0) } else { 0.5 };
            let n = self.size[k] as f32;
            (part * (n - 1.0) + 0.5) / n
        })
    }

    /// The light at a place, as the shader reads it.
    pub fn at(&self, p: [f32; 2]) -> [f32; 3] {
        let uv = self.uv(p);
        let ([x0, x1], x) = beside(uv[0], self.size[0]);
        let ([y0, y1], y) = beside(uv[1], self.size[1]);
        let of = |x: usize, y: usize| self.texels[y * self.size[0] + x];
        let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] { std::array::from_fn(|c| a[c] + (b[c] - a[c]) * t) };
        mix(mix(of(x0, y0), of(x1, y0), x), mix(of(x0, y1), of(x1, y1), x), y)
    }

    /// As a texture whose values are the light itself: it goes over 1.
    pub(crate) fn texture(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> wgpu::TextureView {
        let [width, height] = self.size.map(|n| n as u32);
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("water light"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let bytes: Vec<u8> = self.texels.iter().flat_map(|[r, g, b]| [*r, *g, *b, 1.0]).flat_map(|v| half(v).to_le_bytes()).collect();
        let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 8), rows_per_image: Some(height) };
        queue.write_texture(texture.as_image_copy(), &bytes, layout, size);
        texture.create_view(&wgpu::TextureViewDescriptor::default())
    }
}

/// The samples no further than `far` from the box `on`.
fn near(baked: &[&Baked], (lo, hi): Bounds, far: f32) -> Vec<Sample> {
    let there = |s: &&Sample| (0..3).all(|k| s.at[k] >= lo[k] - far && s.at[k] <= hi[k] + far);
    baked.iter().flat_map(|b| &b.samples).filter(there).copied().collect()
}

/// The light of what is round `p`, the nearest the most. What is turned away
/// gives none, unless all of it is.
fn light_at(samples: &[Sample], p: Point) -> [f32; 3] {
    let (mut seen, mut all) = ([0.0f64; 4], [0.0f64; 4]);
    for s in samples {
        let way = sub(p, s.at).map(f64::from);
        let apart = way.iter().map(|v| v * v).sum::<f64>();
        let weight = f64::from(s.area) / (apart + SOFT * SOFT).powi(2);
        let facing = way.iter().zip(s.facing).map(|(v, n)| v * f64::from(n)).sum::<f64>();
        let sum = |into: &mut [f64; 4]| {
            for (to, v) in into.iter_mut().zip([s.light[0], s.light[1], s.light[2], 1.0]) {
                *to += weight * f64::from(v);
            }
        };
        sum(&mut all);
        if facing >= AWAY * apart.sqrt() {
            sum(&mut seen);
        }
    }
    let [r, g, b, whole] = if seen[3] > 0.0 { seen } else { all };
    [r, g, b].map(|v| (v / whole.max(f64::MIN_POSITIVE)) as f32)
}

/// Whether some of the water of `built` is lit by [`lay`].
pub fn is_wanted(built: &Built, by_its_sky: bool) -> bool {
    !laid(built, by_its_sky).is_empty()
}

/// The surfaces somebody laid.
fn laid(built: &Built, by_its_sky: bool) -> Vec<usize> {
    let looks = &built.pack.looks;
    let ours = |s: &Surface| looks.get(usize::from(s.look)).is_some_and(|look| is_laid(look, by_its_sky));
    (0..).zip(&built.pack.surfaces).filter(|(_, s)| ours(s)).map(|(i, _)| i).collect()
}

/// Lights the water of `built` that somebody laid ([`is_laid`]) by `baked`, one
/// map for each body of it. `by_its_sky`: its sheets carry the light of the
/// level's own sky in their colour. The rest of the water is as it was.
pub fn lay(built: &mut Built, baked: &Baked, by_its_sky: bool) {
    let picked = laid(built, by_its_sky);
    if picked.is_empty() {
        return;
    }
    if baked.is_empty() {
        logging::info!(target: "native_render", "the level has no baked light: {} surfaces of the water laid on it are lit in white", picked.len());
        return;
    }
    let count = picked.len();
    let of = bodies(&built.pack.surfaces, picked);
    for body in &of {
        // The open sea past the level is lit as at the level's side.
        let looks = &built.pack.looks;
        let is_near = |i: &&usize| looks.get(usize::from(built.pack.surfaces[**i].look)).is_some_and(|look| !sea::is_far(look));
        let water: Vec<Point> = body.iter().filter(is_near).flat_map(|&i| &built.pack.surfaces[i].vertices).map(|v| v.position).collect();
        let Some(map) = LightMap::over(&[baked], &water) else { continue };
        let page = FIRST - built.lights.len() as i32;
        for &i in body {
            let surface = &mut built.pack.surfaces[i];
            surface.page = page;
            for v in &mut surface.vertices {
                v.lightmap = map.uv([v.position[0], v.position[1]]);
            }
        }
        built.lights.push(map);
    }
    logging::info!(target: "native_render", "{count} surfaces of water in {} bodies are lit by the baked light round them", of.len());
}

/// The map a surface's page number names.
pub(crate) fn named(built: &Built, page: i32) -> Option<&LightMap> {
    built.lights.get(usize::try_from(FIRST.checked_sub(page)?).ok()?)
}

/// Whether a look is one of ours whose body or foam takes the light: Halo 3's
/// water, Halo 1's as a style, and a sheet's.
fn is_laid(look: &level_packs::water_pack::Look, by_its_sky: bool) -> bool {
    if look.name.starts_with("sheet:") {
        return !by_its_sky;
    }
    look.maps[map::DISPLACEMENT].layout == Layout::Array || sea::preset_of(look) == "halo1"
}

/// Of the surfaces `of`, those that touch together: they share a map, so no
/// seam shows where one ends and the next begins.
fn bodies(surfaces: &[Surface], of: Vec<usize>) -> Vec<Vec<usize>> {
    let touch = |a: &Bounds, b: &Bounds| (0..3).all(|k| a.0[k] <= b.1[k] + TOUCH && b.0[k] <= a.1[k] + TOUCH);
    let mut out: Vec<(Vec<usize>, Bounds)> = Vec::new();
    for i in of {
        let Some(mut on) = surfaces[i].bounds() else { continue };
        let mut all = vec![i];
        while let Some(at) = out.iter().position(|(_, other)| touch(other, &on)) {
            let (more, other) = out.remove(at);
            all.extend(more);
            on = (std::array::from_fn(|k| on.0[k].min(other.0[k])), std::array::from_fn(|k| on.1[k].max(other.1[k])));
        }
        out.push((all, on));
    }
    out.into_iter().map(|(all, _)| all).collect()
}

/// `v` as a half float: 0 and up, and no more than one holds.
fn half(v: f32) -> u16 {
    let v = v.clamp(0.0, 65_000.0);
    if v < 6.103_515_6e-5 {
        return (v * 16_777_216.0).round() as u16;
    }
    (((v.to_bits() + 0x1000) >> 13) - (112 << 10)) as u16
}

fn bounds(points: impl Iterator<Item = Point>) -> Option<Bounds> {
    points.map(|p| (p, p)).reduce(|(lo, hi), (p, _)| (std::array::from_fn(|k| lo[k].min(p[k])), std::array::from_fn(|k| hi[k].max(p[k]))))
}

fn sub(a: Point, b: Point) -> Point {
    std::array::from_fn(|k| a[k] - b[k])
}

fn cross(a: Point, b: Point) -> Point {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: Point, b: Point) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

#[cfg(test)]
#[path = "light_tests.rs"]
mod tests;
