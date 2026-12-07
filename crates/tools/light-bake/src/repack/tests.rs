use super::*;
use crate::V3;
use crate::receivers::{self, MeshTri, Vertex};

/// A quad as two triangles: corner `o`, sides `ex` and `ey` (world
/// units), drawn at retail texels `uv0` to `uv0 + duv` of a page of
/// `size`.
fn quad(page: u32, o: V3, ex: V3, ey: V3, uv0: [f32; 2], duv: [f32; 2], size: [u32; 2]) -> [MeshTri; 2] {
    let n = crate::unit(crate::cross(ex, ey)).unwrap();
    let t = crate::unit(ex).unwrap();
    let v = |a: f32, b: f32| Vertex {
        position: crate::add(o, crate::add(crate::scale(ex, a), crate::scale(ey, b))),
        normal: n,
        tangent: [t[0], t[1], t[2], 1.0],
        uv: [(uv0[0] + a * duv[0]) / size[0] as f32, (uv0[1] + b * duv[1]) / size[1] as f32],
    };
    let (a, b, c, d) = (v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0), v(0.0, 1.0));
    [MeshTri { v: [a, b, c], page, chart: 0 }, MeshTri { v: [a, c, d], page, chart: 0 }]
}

const X: V3 = [1.0, 0.0, 0.0];
const Y: V3 = [0.0, 1.0, 0.0];
const Z: V3 = [0.0, 0.0, 1.0];

/// On a 16 by 16 page: A, a quad over texels 1..4 by 1..3, 2 by 1 units;
/// B, a quad over 8..13 by 1..4; C, an L of two triangles whose
/// rectangles meet; D, a small quad inside C's rectangle but on none of
/// its triangles' texels; and a quad on another page.
fn invented() -> Mesh {
    let s = [16, 16];
    let mut tris = Vec::new();
    tris.extend(quad(0, [0.0; 3], crate::scale(X, 2.0), Y, [1.5, 1.5], [2.0, 1.0], s));
    tris.extend(quad(0, [5.0, 0.0, 0.0], X, Y, [8.5, 1.5], [4.0, 2.0], s));
    let v = |p: V3, uv: [f32; 2]| Vertex { position: p, normal: Z, tangent: [1.0, 0.0, 0.0, 1.0], uv: [uv[0] / 16.0, uv[1] / 16.0] };
    tris.push(MeshTri { v: [v([0.0, 5.0, 0.0], [1.5, 8.5]), v([5.0, 5.0, 0.0], [6.5, 8.5]), v([0.0, 6.0, 0.0], [1.5, 9.5])], page: 0, chart: 0 });
    tris.push(MeshTri { v: [v([0.0, 6.0, 0.0], [1.5, 9.5]), v([1.0, 6.0, 0.0], [2.5, 9.5]), v([0.0, 11.0, 0.0], [1.5, 14.5])], page: 0, chart: 0 });
    tris.extend(quad(0, [3.0, 9.0, 0.0], X, Y, [4.5, 12.5], [1.0, 1.0], s));
    tris.extend(quad(1, [0.0; 3], X, Y, [1.5, 1.5], [2.0, 2.0], s));
    Mesh { tris }
}

#[test]
fn islands_are_charts_whose_rectangles_share_no_texel() {
    let mesh = invented();
    let found = islands(&mesh, 0, [16, 16]);
    let rects: Vec<[u32; 4]> = found.iter().map(|i| i.rect).collect();
    assert_eq!(rects, vec![[1, 1, 4, 3], [8, 1, 13, 4], [1, 8, 7, 15]]);
    assert_eq!(found[0].tris, vec![0, 1]);
    assert_eq!(found[1].tris, vec![2, 3]);
    assert_eq!(found[2].tris, vec![4, 5, 6, 7], "the quad inside the L's rectangle joins it");
    // A: 2 texels over 2 square units.
    let a = &found[0];
    assert!((a.texel_area - 2.0).abs() < 1e-4, "{}", a.texel_area);
    assert!((a.world_area - 2.0 * METRES_PER_UNIT * METRES_PER_UNIT).abs() < 1e-3);
    assert!((a.texels_per_metre().unwrap() - 1.0 / METRES_PER_UNIT).abs() < 1e-4);
    for (i, p) in found.iter().enumerate() {
        for q in &found[i + 1..] {
            let apart = p.rect[2] <= q.rect[0] || q.rect[2] <= p.rect[0] || p.rect[3] <= q.rect[1] || q.rect[3] <= p.rect[1];
            assert!(apart, "{:?} {:?}", p.rect, q.rect);
        }
    }
    assert_eq!(islands(&mesh, 1, [16, 16]).len(), 1);
}

/// A small deterministic generator.
fn sizes(seed: u64, n: usize) -> Vec<[u32; 2]> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut next = |m: u64| {
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        (x.wrapping_mul(0x2545_f491_4f6c_dd1d) % m) as u32
    };
    (0..n).map(|_| [1 + next(24), 1 + next(12)]).collect()
}

#[test]
fn the_packer_places_every_box_apart_by_the_gutter_and_again_the_same() {
    let bin = [128, 128];
    let boxes = sizes(7, 60);
    let at = pack(&boxes, bin).expect("60 small boxes fit");
    assert_eq!(at, pack(&boxes, bin).unwrap(), "deterministic");
    let rects: Vec<[u32; 4]> = boxes.iter().zip(&at).map(|(s, p)| [p[0], p[1], p[0] + s[0], p[1] + s[1]]).collect();
    for (i, r) in rects.iter().enumerate() {
        assert!(r[0] >= GUTTER && r[1] >= GUTTER && r[2] + GUTTER <= bin[0] && r[3] + GUTTER <= bin[1], "box {i} {r:?} by the edge");
        for (j, q) in rects.iter().enumerate().skip(i + 1) {
            let apart = r[2] + GUTTER <= q[0] || q[2] + GUTTER <= r[0] || r[3] + GUTTER <= q[1] || q[3] + GUTTER <= r[1];
            assert!(apart, "boxes {i} {r:?} and {j} {q:?} within the gutter");
        }
    }
    assert_eq!(pack(&[[127, 4]], bin), None, "a box the gutters do not leave room for");
    assert_eq!(pack(&sizes(3, 400), [64, 64]), None, "more than the bin holds");
}

/// The invented rooms: a 4 by 4 grid of walls 4 m by 3 m, each drawn
/// at 5 by 4 texels of a 64 by 64 page, 16 texels apart (8% covered);
/// one wall drawn denser than the rest.
fn rooms() -> Mesh {
    let s = [64, 64];
    let m = 1.0 / METRES_PER_UNIT as f32;
    let mut tris = Vec::new();
    for j in 0..4 {
        for i in 0..4 {
            let o = [i as f32 * 2.0, j as f32 * 2.0, 0.0];
            let duv = if (i, j) == (3, 3) { [12.0, 10.0] } else { [5.0, 4.0] };
            tris.extend(quad(0, o, crate::scale(X, 4.0 * m), crate::scale(Z, 3.0 * m), [i as f32 * 16.0 + 1.5, j as f32 * 16.0 + 1.5], duv, s));
        }
    }
    Mesh { tris }
}

#[test]
fn repacked_charts_remap_their_coordinates_and_raise_the_coverage() {
    let mesh = rooms();
    let pages = [PageSpec { index: 0, size: [64, 64] }];
    let density = 2;
    let packed = repack(&mesh, &pages, density, None);
    assert!(packed.kept.is_empty());
    assert_eq!(packed.charts.len(), 16);
    // Each triangle's new coordinates are its chart's remap of the old,
    // and come back.
    let bundle = [128, 128];
    for (old, new) in mesh.tris.iter().zip(&packed.mesh.tris) {
        for (a, b) in old.v.iter().zip(&new.v) {
            let c = packed.charts.iter().find(|c| {
                let t = level_packs::lightmap_bundle::packed::retail_texel(a.uv, [64, 64]);
                c.holds(t[0], t[1])
            });
            let c = c.expect("every vertex is in a chart");
            let want = c.remap_uv(a.uv, [64, 64], bundle);
            assert!((b.uv[0] - want[0]).abs() < 1e-6 && (b.uv[1] - want[1]).abs() < 1e-6);
            let back = c.unmap_uv(b.uv, [64, 64], bundle);
            assert!((back[0] - a.uv[0]).abs() < 1e-5 && (back[1] - a.uv[1]).abs() < 1e-5);
        }
    }
    // Placed charts stay apart and inside the page.
    for (i, c) in packed.charts.iter().enumerate() {
        let r = c.placed();
        assert!(r[2] + GUTTER <= bundle[0] && r[3] + GUTTER <= bundle[1]);
        for q in packed.charts.iter().skip(i + 1).map(|q| q.placed()) {
            assert!(r[2] + GUTTER <= q[0] || q[2] + GUTTER <= r[0] || r[3] + GUTTER <= q[1] || q[3] + GUTTER <= r[1]);
        }
    }
    // The sparse walls are drawn denser than the page's 2x.
    let sparse = packed.charts[0].scale;
    assert!(sparse > density as f32, "sparse walls take more than the page's 2x: {sparse}");
    // Coverage at the bundle page's size.
    let before = receivers::raster(&mesh, 0, bundle).covered();
    let after = receivers::raster(&packed.mesh, 0, bundle).covered();
    assert!(after >= 2 * before, "covered texels {before} to {after}");
    // The same inputs, the same output.
    let again = repack(&mesh, &pages, density, None);
    assert_eq!(again.charts, packed.charts);
    assert_eq!(again.target, packed.target);
    // A target given is the charts' texels a metre over their own: a
    // sparse wall (20 texels over 12 square metres) and the dense one
    // (120 over 12) at 5 texels a metre.
    let given = repack(&mesh, &pages, density, Some(5.0));
    assert!(given.kept.is_empty());
    let want = |texels: f64| (5.0 / (texels / 12.0).sqrt()) as f32;
    assert!((given.charts[0].scale - want(20.0)).abs() < 1e-3, "{}", given.charts[0].scale);
    assert!((given.charts[15].scale - want(120.0)).abs() < 1e-3, "{}", given.charts[15].scale);
    assert!(given.charts[15].scale < given.charts[0].scale, "the denser wall needs less");
}

#[test]
fn a_page_whose_charts_cannot_gain_keeps_retails_layout() {
    // One chart filling its page: no packing holds more than the page
    // scaled whole, so the page keeps it and the mesh is unchanged.
    let s = [8, 8];
    let mesh = Mesh { tris: quad(0, [0.0; 3], X, Y, [0.0, 0.0], [8.0, 8.0], s).to_vec() };
    let packed = repack(&mesh, &[PageSpec { index: 0, size: s }], 2, None);
    assert_eq!(packed.kept, vec![0]);
    assert!(packed.charts.is_empty());
    for (a, b) in mesh.tris.iter().zip(&packed.mesh.tris) {
        assert_eq!(a.v.map(|v| v.uv), b.v.map(|v| v.uv));
    }
}
