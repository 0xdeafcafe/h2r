//! Cuts the big triangles of Halo 3's water that somebody laid.
//!
//! Halo 3's tessellator puts at most fifteen points along an edge
//! (`native_render::water::edges::MAX_LEVEL`), and its own levels have small
//! triangles under it. A Halo 2 level's sea is a few triangles as wide as the
//! level, on which fifteen points miss every wave. So the triangles are cut
//! until an edge is short enough for its points to follow the waves.

use std::collections::HashMap;

use level_packs::water_pack::{Pack, Surface, Vertex};

use crate::sea::is_sea;
use crate::surfaces::{has_waves, made_by_halo3};

/// The longest edge, world units: fifteen points along it are 0.27 apart, and
/// Last Resort's waves are 0.94 from crest to crest.
const EDGE: f32 = 4.0;
/// Most triangles all of it is cut into. Over it the edges are twice as long,
/// and twice again.
const MOST: usize = 60_000;
/// The room there is always, whatever the open sea has.
const LEAST: usize = MOST / 3;

/// Cuts the triangles of `pack`'s Halo 3 water that no Halo 3 level came with.
/// An edge two triangles share is cut alike in both, so no crack opens. The
/// level's open sea is cut already (`water_shore::sea`), and what it has comes
/// out of what there is for the rest.
pub fn split(pack: &mut Pack) {
    let ours: Vec<usize> = (0..pack.surfaces.len())
        .filter(|&i| {
            let surface = &pack.surfaces[i];
            let of_a_level = pack.looks.get(usize::from(surface.look)).is_some_and(|look| made_by_halo3(&look.name) || is_sea(look));
            has_waves(pack, surface) && !of_a_level
        })
        .collect();
    let Some(widest) = ours.iter().filter_map(|&i| longest(&pack.surfaces[i])).reduce(f32::max) else { return };
    let is_open = |s: &&Surface| pack.looks.get(usize::from(s.look)).is_some_and(is_sea);
    let open: usize = pack.surfaces.iter().filter(is_open).map(|s| s.triangles.len()).sum();
    let most = MOST.saturating_sub(open).max(LEAST);
    let mut edge = EDGE;
    while edge < widest {
        let mut left = most;
        let cut: Option<Vec<Surface>> = ours
            .iter()
            .map(|&i| {
                let out = cut(&pack.surfaces[i], edge, left)?;
                left = left.saturating_sub(out.triangles.len());
                Some(out)
            })
            .collect();
        if let Some(cut) = cut {
            for (i, surface) in ours.into_iter().zip(cut) {
                pack.surfaces[i] = surface;
            }
            return;
        }
        edge *= 2.0;
    }
}

fn length(a: &Vertex, b: &Vertex) -> f32 {
    (0..3).map(|k| (a.position[k] - b.position[k]).powi(2)).sum::<f32>().sqrt()
}

/// The longest edge of `surface`; none when an edge has no length to compare.
fn longest(surface: &Surface) -> Option<f32> {
    let at = |i: u32| surface.vertices.get(i as usize);
    let edges = surface.triangles.iter().flat_map(|&[a, b, c]| [(a, b), (b, c), (c, a)]);
    edges.filter_map(|(a, b)| Some(length(at(a)?, at(b)?))).filter(|l| l.is_finite()).reduce(f32::max)
}

/// `surface` with no edge longer than `edge`; `None` when that takes more than
/// `most` triangles.
fn cut(surface: &Surface, edge: f32, most: usize) -> Option<Surface> {
    let mut out = surface.clone();
    loop {
        let mut middles: HashMap<(u32, u32), Option<u32>> = HashMap::new();
        let mut triangles = Vec::with_capacity(out.triangles.len() * 2);
        for &[a, b, c] in &out.triangles {
            let mut middle = |a: u32, b: u32| {
                *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                    let (p, q) = (out.vertices.get(a as usize)?, out.vertices.get(b as usize)?);
                    let long = length(p, q);
                    if long.is_nan() || long <= edge {
                        return None;
                    }
                    let half = between(p, q);
                    out.vertices.push(half);
                    Some(out.vertices.len() as u32 - 1)
                })
            };
            match (middle(a, b), middle(b, c), middle(c, a)) {
                (None, None, None) => triangles.push([a, b, c]),
                (Some(x), None, None) => triangles.extend([[a, x, c], [x, b, c]]),
                (None, Some(y), None) => triangles.extend([[a, b, y], [a, y, c]]),
                (None, None, Some(z)) => triangles.extend([[a, b, z], [z, b, c]]),
                (Some(x), Some(y), None) => triangles.extend([[x, b, y], [a, x, y], [a, y, c]]),
                (None, Some(y), Some(z)) => triangles.extend([[y, c, z], [a, b, y], [a, y, z]]),
                (Some(x), None, Some(z)) => triangles.extend([[a, x, z], [x, b, c], [x, c, z]]),
                (Some(x), Some(y), Some(z)) => triangles.extend([[a, x, z], [x, b, y], [z, y, c], [x, y, z]]),
            }
        }
        if triangles.len() > most {
            return None;
        }
        if triangles.len() == out.triangles.len() {
            return Some(out);
        }
        out.triangles = triangles;
    }
}

/// The point half way along an edge, the same whichever way it is walked.
fn between(p: &Vertex, q: &Vertex) -> Vertex {
    fn half<const N: usize>(p: [f32; N], q: [f32; N]) -> [f32; N] {
        std::array::from_fn(|k| (p[k] + q[k]) * 0.5)
    }
    fn way(p: [f32; 3], q: [f32; 3]) -> [f32; 3] {
        let sum = half(p, q);
        let long = (sum[0] * sum[0] + sum[1] * sum[1] + sum[2] * sum[2]).sqrt();
        if long > 1e-6 { sum.map(|v| v / long) } else { p }
    }
    Vertex {
        position: half(p.position, q.position),
        uv: half(p.uv, q.uv),
        normal: way(p.normal, q.normal),
        tangent: way(p.tangent, q.tangent),
        binormal: way(p.binormal, q.binormal),
        lightmap: half(p.lightmap, q.lightmap),
        water: half(p.water, q.water),
    }
}

#[cfg(all(test, feature = "gpu"))]
mod tests {
    use super::*;
    use crate::h2::plain_look;
    use crate::styles;
    use level_packs::water_authored::{Doc, surface_of};

    fn sea(side: f32, style: &str) -> Pack {
        let (doc, _) = Doc::default().add(None, [0.0, 0.0, side, side], 1.0, "plain").unwrap();
        let look = styles::make(style, 0).map_or_else(plain_look, |(look, ..)| look);
        Pack { looks: vec![look], surfaces: vec![surface_of(&doc.surfaces[0], 0)], ..Pack::default() }
    }

    fn area(s: &Surface) -> f32 {
        let at = |i: u32| s.vertices[i as usize].position;
        let twice = |[a, b, c]: [u32; 3]| {
            let (a, b, c) = (at(a), at(b), at(c));
            (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
        };
        s.triangles.iter().map(|&t| twice(t)).inspect(|v| assert!(*v > 0.0, "it still faces up")).sum::<f32>() / 2.0
    }

    #[test]
    fn a_sea_is_cut_until_the_points_on_an_edge_follow_the_waves() {
        let mut pack = sea(64.0, "halo3");
        split(&mut pack);
        let s = &pack.surfaces[0];
        assert!(longest(s).unwrap() <= EDGE);
        assert!((area(s) - 64.0 * 64.0).abs() < 1.0);
        // Every edge inside is of two triangles, so nothing cracks.
        let mut edges: HashMap<(u32, u32), usize> = HashMap::new();
        for &[a, b, c] in &s.triangles {
            for (a, b) in [(a, b), (b, c), (c, a)] {
                *edges.entry((a.min(b), a.max(b))).or_default() += 1;
            }
        }
        let on_rim = |a: u32, b: u32| {
            let (p, q) = (s.vertices[a as usize].position, s.vertices[b as usize].position);
            (0..2).any(|k| p[k] == q[k] && (p[k] == 0.0 || p[k] == 64.0))
        };
        for ((a, b), n) in edges {
            assert_eq!(n, if on_rim(a, b) { 1 } else { 2 }, "{a} {b}");
        }
    }

    #[test]
    fn a_sea_to_the_horizon_is_cut_no_finer_than_there_is_room_for() {
        let mut pack = sea(4_000.0, "halo3");
        split(&mut pack);
        let n = pack.surfaces[0].triangles.len();
        assert!((MOST / 5..=MOST).contains(&n), "{n}");
    }

    #[test]
    fn other_water_is_left_as_it_is() {
        let mut pack = sea(64.0, "halo2");
        let was = pack.clone();
        split(&mut pack);
        assert_eq!(pack, was);
        let mut own = sea(64.0, "halo3");
        own.looks[0].name = "halo3\\levels\\sea".into();
        let was = own.clone();
        split(&mut own);
        assert_eq!(own, was, "a Halo 3 level's own is cut as Bungie cut it");
    }
}
