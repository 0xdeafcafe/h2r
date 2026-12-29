//! Per-edge tessellation by distance from the eye
//! (docs/engine/native-render/water.md, "Tessellation").
//!
//! Retail's `water_tessellation` pass gives each triangle edge a factor by
//! its length and distance, capped at [`MAX_LEVEL`]. This is that on the
//! CPU: [`edge_factor`] for an edge, [`tessellate_for`] for a surface at an
//! eye, [`detail_for`] for the scale that keeps a level under its
//! triangle budget.
//!
//! No cracks: an edge's factor depends only on the edge's two vertices (in
//! index order) and the eye, and its points are made from those two
//! vertices alone, so the triangles on both sides make the same points bit
//! for bit whatever their other edges' factors are. Inside a triangle the
//! ring of its edges' points is joined to a uniform inner grid by strips,
//! so every triangle edge is made of exactly the points of its factor.

use level_packs::water_pack::{Look, Surface};

use super::{GpuVertex, MAX_LEVEL, TRIANGLE_BUDGET, point};

/// How fast the factor fades with distance: `saturate(1 - FADE_RATE dist)²`
/// (retail's 0.025, **S**: in world units), so beyond [`REACH`] an edge is
/// not split.
pub const FADE_RATE: f32 = 0.025;

/// The distance past which every factor is 1.
pub const REACH: f32 = 1.0 / FADE_RATE;

/// A factor's scale on water with no waves of its own to shape (**S**).
pub const DETAIL: f32 = 25.0;

/// [`DETAIL`] on water with an array of waves: retail's `100 / diagonal`,
/// the diagonal being the sine of the half-angle to the view's corner, 0.63
/// for 70 degrees across at 16:9.
pub const WAVED_DETAIL: f32 = 160.0;

/// The nearest distance an edge counts as: a factor never grows past
/// this for an eye on the surface.
pub const MIN_DISTANCE: f32 = 0.5;

/// How far the eye moves before the near surfaces are made again.
pub const REBUILD_DISTANCE: f32 = 4.0;

/// How many times [`detail_under`] halves the detail before it gives up
/// (a level whose triangles alone are over the budget).
const MAX_HALVINGS: u32 = 24;

/// What `look`'s surfaces multiply the detail by: [`WAVED_DETAIL`] over
/// [`DETAIL`] with waves, 1 with none.
pub fn gain(look: &Look) -> f32 {
    if look.has_waves() { WAVED_DETAIL / DETAIL } else { 1.0 }
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// The factor of the edge `a`-`b` seen from `eye`: `detail * DETAIL *
/// (half length / dist) * saturate(1 - FADE_RATE * dist)²`, rounded up,
/// 1 to [`MAX_LEVEL`]. Symmetric in `a` and `b`.
pub fn edge_factor(a: [f32; 3], b: [f32; 3], eye: [f32; 3], detail: f32) -> u32 {
    let mid: [f32; 3] = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
    let dist = distance(mid, eye);
    let fade = (1.0 - FADE_RATE * dist).clamp(0.0, 1.0);
    let f = detail * DETAIL * (0.5 * distance(a, b)) / dist.max(MIN_DISTANCE) * fade * fade;
    (f.ceil() as u32).clamp(1, MAX_LEVEL)
}

/// The factors of triangle `t`'s three edges (corner 0 to 1, 1 to 2, 2 to
/// 0). An edge's factor is taken over its vertices in index order, so the
/// triangle on its other side gets the same.
pub fn triangle_factors(s: &Surface, t: [u32; 3], eye: [f32; 3], detail: f32) -> [u32; 3] {
    std::array::from_fn(|e| {
        let (a, b) = (t[e], t[(e + 1) % 3]);
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        edge_factor(s.vertices[lo as usize].position, s.vertices[hi as usize].position, eye, detail)
    })
}

/// The triangles a triangle of edge factors `f` is made of: itself when
/// every factor is 1; a fan from its middle over the ring when the
/// largest is 2; else `(n - 3)²` inner triangles and, per edge, the
/// strip of `f + n - 3` triangles from its ring to the inner grid, `n`
/// the largest factor.
pub fn triangles_in(f: [u32; 3]) -> usize {
    let n = f.into_iter().max().unwrap_or(1) as usize;
    let ring: usize = f.iter().map(|&x| x as usize).sum();
    match n {
        0 | 1 => 1,
        2 => ring,
        _ => (n - 3) * (n - 3) + ring + 3 * (n - 3),
    }
}

/// Whether any point of the box `lo`..`hi` is within [`REACH`] of `eye`
/// (else every edge in it has factor 1).
pub fn near(lo: [f32; 3], hi: [f32; 3], eye: [f32; 3]) -> bool {
    let d: [f32; 3] = std::array::from_fn(|i| (lo[i] - eye[i]).max(eye[i] - hi[i]).max(0.0));
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] < REACH * REACH
}

/// The triangles `s` is made of at `eye` and `detail`.
pub fn surface_triangles(s: &Surface, eye: [f32; 3], detail: f32) -> usize {
    match s.bounds() {
        Some((lo, hi)) if near(lo, hi, eye) => s.triangles.iter().map(|&t| triangles_in(triangle_factors(s, t, eye, detail))).sum(),
        _ => s.triangles.len(),
    }
}

/// The largest detail scale, 1 down by halves, that keeps `surfaces`
/// seen from `eye`, each at `gain` times it, under `budget` triangles; the
/// last tried when even the untessellated triangles are over it.
pub fn detail_under(surfaces: &[Surface], gain: &dyn Fn(&Surface) -> f32, eye: [f32; 3], budget: usize) -> f32 {
    let mut detail = 1.0;
    for _ in 0..MAX_HALVINGS {
        if surfaces.iter().map(|s| surface_triangles(s, eye, detail * gain(s))).sum::<usize>() <= budget {
            break;
        }
        detail *= 0.5;
    }
    detail
}

/// [`detail_under`] the level's budget ([`TRIANGLE_BUDGET`]).
pub fn detail_for(surfaces: &[Surface], gain: &dyn Fn(&Surface) -> f32, eye: [f32; 3]) -> f32 {
    detail_under(surfaces, gain, eye, TRIANGLE_BUDGET)
}

/// `s` tessellated per edge for `eye` at `detail`: vertices per triangle,
/// 32-bit indices, winding as the source triangle's.
pub fn tessellate_for(s: &Surface, eye: [f32; 3], detail: f32) -> (Vec<GpuVertex>, Vec<u32>) {
    let src: Vec<GpuVertex> = s.vertices.iter().map(GpuVertex::of).collect();
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for &t in &s.triangles {
        let f = triangle_factors(s, t, eye, detail);
        triangle(&src, t, f, &mut vertices, &mut indices);
    }
    (vertices, indices)
}

/// The point `k` of `f` along the edge `a` to `b`, `k` under `f`: a corner
/// as it is, else made from the edge's vertices in index order.
fn edge_point(src: &[GpuVertex], a: u32, b: u32, k: u32, f: u32) -> GpuVertex {
    if k == 0 {
        return src[a as usize];
    }
    let (lo, hi, j) = if a < b { (a, b, k) } else { (b, a, f - k) };
    GpuVertex::lerp(&src[lo as usize], &src[hi as usize], j as f32 / f as f32)
}

/// Adds triangle `t` of edge factors `f`.
pub(super) fn triangle(src: &[GpuVertex], t: [u32; 3], f: [u32; 3], vertices: &mut Vec<GpuVertex>, indices: &mut Vec<u32>) {
    let base = vertices.len() as u32;
    if f == [1, 1, 1] {
        vertices.extend(t.map(|k| src[k as usize]));
        indices.extend([base, base + 1, base + 2]);
        return;
    }
    // The ring: each edge's points from its start corner, not its end.
    let mut start = [0u32; 3];
    for e in 0..3 {
        start[e] = vertices.len() as u32 - base;
        for k in 0..f[e] {
            vertices.push(edge_point(src, t[e], t[(e + 1) % 3], k, f[e]));
        }
    }
    let ring_len = vertices.len() as u32 - base;
    let ring = |e: usize, k: u32| base + (start[e] + k) % ring_len;
    let n = f.into_iter().max().unwrap_or(1);
    if n < 3 {
        let ab = GpuVertex::lerp(&src[t[0] as usize], &src[t[1] as usize], 0.5);
        let middle = vertices.len() as u32;
        vertices.push(GpuVertex::lerp(&ab, &src[t[2] as usize], 1.0 / 3.0));
        for k in 0..ring_len {
            indices.extend([base + k, base + (k + 1) % ring_len, middle]);
        }
        return;
    }
    // The inner grid: the points with every weight at least 1, a level
    // m = n - 3 triangle. Row i (toward corner 2) holds m + 1 - i points.
    let m = n - 3;
    let first = vertices.len() as u32;
    for i in 0..=m {
        for j in 0..=(m - i) {
            vertices.push(point(src, t, [n - 2 - i - j, 1 + j, 1 + i], n));
        }
    }
    let row = |i: u32| (0..i).map(|r| m + 1 - r).sum::<u32>();
    let inner = |i: u32, j: u32| first + row(i) + j;
    for i in 0..m {
        for j in 0..(m - i) {
            indices.extend([inner(i, j), inner(i, j + 1), inner(i + 1, j)]);
            if j + 1 < m - i {
                indices.extend([inner(i, j + 1), inner(i + 1, j + 1), inner(i + 1, j)]);
            }
        }
    }
    // The strips between the ring and the inner grid's sides, advancing
    // whichever side's next point is nearer along the edge.
    for e in 0..3 {
        let q: Vec<u32> = match e {
            0 => (0..=m).map(|j| inner(0, j)).collect(),
            1 => (0..=m).map(|i| inner(i, m - i)).collect(),
            _ => (0..=m).rev().map(|i| inner(i, 0)).collect(),
        };
        let (mut i, mut j) = (0u32, 0u32);
        while i < f[e] || j < m {
            if j == m || (i < f[e] && (i + 1) * m <= (j + 1) * f[e]) {
                indices.extend([ring(e, i), ring(e, i + 1), q[j as usize]]);
                i += 1;
            } else {
                indices.extend([ring(e, i), q[j as usize + 1], q[j as usize]]);
                j += 1;
            }
        }
    }
}
