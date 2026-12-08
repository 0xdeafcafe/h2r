//! The shade layer (lighting-tiers.md, "Retail: the shade layer"): the
//! "Proofs" rows on invented rooms, read back through the arm's CPU
//! reference (`Bundle::drawn_shade`), and the density picker. The proofs
//! trace on the GPU and skip with no device.
use crate::flat::Ray;
use crate::gpu::Tracer;
use crate::receivers::{self, Mesh, MeshTri, Page, Texel, Vertex};
use crate::rooms::walls;
use crate::shade::{self, Frame, Want};
use crate::sun::{self, DISC_DEGREES, FINAL, SunParams};
use crate::{Tri, V3};
use content_hash::Sha256;
use level_packs::lightmap_bundle::irradiance::{shade_of, smoothstep, soft_texel, unorm_pack, unorm_pair};
use level_packs::lightmap_bundle::{Bundle, Manifest, Page as BundlePage, Shade, Sun};

/// A floor at `z = 0` over `lo..hi` in x and y, one chart whose UVs fill
/// the page: its tracer triangles and its receivers.
fn floor(lo: [f32; 2], hi: [f32; 2]) -> (Vec<Tri>, Mesh) {
    let p = [[lo[0], lo[1], 0.0], [hi[0], lo[1], 0.0], [hi[0], hi[1], 0.0], [lo[0], hi[1], 0.0]];
    let v = |p: V3| Vertex {
        position: p,
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv: [(p[0] - lo[0]) / (hi[0] - lo[0]), (p[1] - lo[1]) / (hi[1] - lo[1])],
    };
    let tri = |a: usize, b: usize, c: usize| MeshTri {
        v: [v(p[a]), v(p[b]), v(p[c])],
        page: 0,
        chart: 0,
    };
    (walls::quad(p).to_vec(), Mesh { tris: vec![tri(0, 1, 2), tri(0, 2, 3)] })
}

/// `sun.rs`'s floor: 12 by 8 metres over x in -4..8, y in -4..4, at
/// 192 by 128 texels of 1/16 m.
const LO: [f32; 2] = [-4.0, -4.0];
const HI: [f32; 2] = [8.0, 4.0];
const SIZE: [u32; 2] = [192, 128];
const TEXEL: f32 = 1.0 / 16.0;

/// A wall in the plane x = 0, 3 m tall and 40 m long, facing +x
/// (`sun.rs`'s).
fn wall() -> Vec<Tri> {
    walls::quad([[0.0, -20.0, 0.0], [0.0, 20.0, 0.0], [0.0, 20.0, 3.0], [0.0, -20.0, 3.0]]).to_vec()
}

/// 45 degrees up, towards -x: a caster's shadow falls on +x.
const SUN: V3 = [-1.0, 0.0, 1.0];

struct Run {
    page: Page,
    v: Vec<f32>,
    baked: shade::Baked,
    bundle: Bundle,
}

/// The floor of `lo..hi` at `size` under `extra`, its page resolved, `V`
/// at the Final tier and its shade layer at `density` (or the one
/// `bake_page` picks under a cap of 4), wrapped in a bundle.
fn run(lo: [f32; 2], hi: [f32; 2], size: [u32; 2], extra: Vec<Tri>, sun: V3, density: Option<u32>) -> Option<Run> {
    let ctx = gfx::GfxContext::headless().ok()?;
    let (mut tris, mesh) = floor(lo, hi);
    tris.extend(extra);
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &walls::scene(&tris));
    let mut page = receivers::reference(&mesh, 0, size);
    receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
    let params = SunParams {
        radius_degrees: DISC_DEGREES,
        ..SunParams::new(sun, FINAL)
    };
    let v = sun::visibility(&tracer, &mesh, &page, &params);
    let trace = |r: &[Ray]| tracer.trace(r);
    let baked = match density {
        Some(density) => {
            let crop = shade::crop(&page)?;
            shade::bake_at(&trace, &mesh, &page, &[v.as_slice()], &[params], Frame { crop, density })
        }
        None => shade::bake_page(&trace, &mesh, &page, &[v.as_slice()], &[params], 4)?,
    };
    let bundle = wrap(&baked.shade, size);
    Some(Run { page, v, baked, bundle })
}

/// A bundle of one page of `size` holding `shade` and no base layers: what
/// `Bundle::drawn_shade` reads.
fn wrap(shade: &Shade, size: [u32; 2]) -> Bundle {
    let sun = Sun {
        sky: 0,
        light: 0,
        direction: [0.0, 0.0, 1.0],
        colour: [1.0; 3],
    };
    let manifest = Manifest::new("invented", 0, 0, 0, Sha256::of(b"shade"), "final", 1, vec![sun]);
    let page = BundlePage {
        index: 0,
        width: size[0],
        height: size[1],
        mips: Vec::new(),
        shade: Some(shade.clone()),
    };
    Bundle::halo2(manifest, vec![page])
}

impl Run {
    /// The drawn shade at world point `(x, y)` of the floor `lo..hi`, at the
    /// Retail tier with no pixel floor.
    fn at(&self, lo: [f32; 2], hi: [f32; 2], x: f32, y: f32) -> f32 {
        let uv = [(x - lo[0]) / (hi[0] - lo[0]), (y - lo[1]) / (hi[1] - lo[1])];
        self.bundle.drawn_shade(0, 0, uv, 1.0, 0.0).expect("the page's shade")
    }

    /// The world points of the shade texels' centres, with the page texel
    /// each is in.
    fn centres(&self, lo: [f32; 2], hi: [f32; 2]) -> Vec<([f32; 2], usize)> {
        let s = &self.baked.shade;
        let d = self.baked.density as f32;
        let [w, h] = self.page.size;
        let mut out = Vec::new();
        for sy in 0..s.height {
            for sx in 0..s.width {
                let px = s.crop[0] as f32 + (sx as f32 + 0.5) / d;
                let py = s.crop[1] as f32 + (sy as f32 + 0.5) / d;
                let world = [
                    lo[0] + px / w as f32 * (hi[0] - lo[0]),
                    lo[1] + py / h as f32 * (hi[1] - lo[1]),
                ];
                out.push((world, (py as u32 * w + px as u32) as usize));
            }
        }
        out
    }
}

/// Where a rising run of samples crosses `level`, by linear interpolation.
fn crossing(samples: &[(f32, f32)], level: f32) -> f32 {
    for w in samples.windows(2) {
        let ((a, sa), (b, sb)) = (w[0], w[1]);
        if sa < level && sb >= level {
            return a + (b - a) * (level - sa) / (sb - sa);
        }
    }
    panic!("the samples never cross {level}");
}

/// "Proofs", Sharp at contact: a box stands on the floor; along its
/// shadow's side, 0.1 units from its foot, the drawn edge at 4x is under
/// 1/8 of a retail texel wide (10% to 90%), and sits on the box's side.
#[test]
fn the_edge_is_sharp_at_contact() {
    let caster = walls::open_box([1.0, -0.5, 0.0], [2.0, 0.5, 2.0]);
    let Some(r) = run(LO, HI, SIZE, caster, SUN, None) else {
        eprintln!("skipped: no GPU device");
        return;
    };
    assert_eq!(r.baked.density, 4, "a texel of 1/16 m takes 4x to come under 0.02");
    // Across the shadow's side at y = 0.5: shaded below, lit above.
    let samples: Vec<(f32, f32)> = (0..=2000)
        .map(|k| {
            let y = 0.45 + k as f32 * 5e-5;
            (y, r.at(LO, HI, 2.1, y))
        })
        .collect();
    assert!(samples[0].1 < 0.01 && samples[2000].1 > 0.99, "{:?} {:?}", samples[0], samples[2000]);
    let (y10, y50, y90) = (crossing(&samples, 0.1), crossing(&samples, 0.5), crossing(&samples, 0.9));
    let width = y90 - y10;
    eprintln!("contact edge: 10-90% over {width:.5} m, centred at {y50:.5}");
    assert!(width < TEXEL / 8.0, "the contact edge is {width} m wide");
    assert!((y50 - 0.5).abs() < 0.1 * TEXEL / 4.0, "the edge is at {y50}, the box's side at 0.5");
}

/// "Proofs", Soft with distance: at the shadow of the wall's top, the
/// drawn penumbra's width is the disc's, `2 t tan(radius) / cos` on the
/// floor (the wall's height times the spread of the two tangents), within
/// 20%.
#[test]
fn the_edge_is_soft_with_distance() {
    let Some(r) = run(LO, HI, SIZE, wall(), SUN, None) else {
        eprintln!("skipped: no GPU device");
        return;
    };
    assert_eq!(r.baked.density, 4);
    let samples: Vec<(f32, f32)> = (0..=6000)
        .map(|k| {
            let x = 2.85 + k as f32 * 5e-5;
            (x, r.at(LO, HI, x, 0.0))
        })
        .collect();
    assert!(samples[0].1 < 0.01 && samples[6000].1 > 0.99);
    // smoothstep's 10% to 90% is 0.608 of its whole span.
    let t10 = level_packs::lightmap_bundle::irradiance::inverse_smoothstep(0.1);
    let fraction = 1.0 - 2.0 * t10;
    let width = (crossing(&samples, 0.9) - crossing(&samples, 0.1)) / fraction;
    let rho = DISC_DEGREES.to_radians();
    let zenith = std::f32::consts::FRAC_PI_4;
    let expect = 3.0 * ((zenith + rho).tan() - (zenith - rho).tan());
    eprintln!("penumbra {width:.4} m drawn, the disc gives {expect:.4} m");
    assert!((width - expect).abs() <= 0.2 * expect, "penumbra {width} against {expect}");
}

/// "Proofs", No blobs: a pole a quarter of a shade texel wide, which the
/// hard rays from the shade texels' centres all miss. Its shadow is in
/// `V`, so the thin-caster rule makes its page texels soft: the drawn
/// shade along the shadow, at the shade texels' centres, averages to the
/// 64-ray `V` within 0.02, and the rows beside it stay lit (no blob, no
/// lost shadow).
#[test]
fn a_thin_pole_keeps_its_mean_shade() {
    // At 2x a shade texel is 1/32 m: the pole is 1/128 m wide, its shadow
    // on the floor a stripe in y from 0.01875 to 0.02656, between the
    // shade rows' centres at 0.015625 and 0.046875.
    let w = 1.0 / 128.0;
    let y0 = (128.0 + 0.6) / 32.0 - 4.0;
    let pole = walls::open_box([1.0, y0, 0.0], [1.0 + w, y0 + w, 0.5]);
    let Some(r) = run(LO, HI, SIZE, pole, SUN, Some(2)) else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let (mut drawn, mut v, mut n) = (0.0f32, 0.0f32, 0);
    let (mut beside, mut beside_n) = (0.0f32, 0);
    for ([x, y], b) in r.centres(LO, HI) {
        if !(1.05..1.45).contains(&x) {
            continue;
        }
        let row = ((y - LO[1]) / TEXEL).floor() as i32;
        if row == 64 {
            assert!(r.v[b] < 0.9, "the pole's shadow is in V at ({x}, {y}): {}", r.v[b]);
            drawn += r.at(LO, HI, x, y);
            v += r.v[b];
            n += 1;
        } else if row == 63 || row == 65 {
            beside += r.at(LO, HI, x, y);
            beside_n += 1;
        }
    }
    assert_eq!(n, 2 * 2 * 6, "six page texels of four shade texels");
    let (drawn, v) = (drawn / n as f32, v / n as f32);
    eprintln!("along the pole's shadow: drawn {drawn:.4}, V {v:.4}");
    assert!((drawn - v).abs() <= 0.02, "drawn {drawn} against V {v}");
    assert!(drawn < 0.95, "the shadow is lost: {drawn}");
    assert!(beside / beside_n as f32 > 0.99, "a blob beside the shadow: {}", beside / beside_n as f32);
}

/// "Proofs", No leaks: a floor chart that runs under a thick wall, lit
/// from the front low enough that the wall shades all the floor behind
/// it (`sun.rs`'s no-leak room). No shade texel behind the wall is drawn
/// lit over 2 of 255, and none in front is darkened.
#[test]
fn the_shade_layer_does_not_leak() {
    let (back, front) = (3.9, 5.1);
    let wall = walls::open_box([back, -10.0, 0.0], [front, 10.0, 4.0]);
    let (lo, hi) = ([0.0, -2.0], [10.0, 2.0]);
    let Some(r) = run(lo, hi, walls::SIZE, wall, [1.0, 0.0, 0.5], None) else {
        eprintln!("skipped: no GPU device");
        return;
    };
    assert_eq!(r.baked.density, 4, "a quarter-unit texel takes the cap");
    let bar = 2.0 / 255.0;
    let (mut behind, mut ahead) = (0, 0);
    for ([x, y], _) in r.centres(lo, hi) {
        let s = r.at(lo, hi, x, y);
        if x < back {
            assert!(s <= bar, "behind the wall at ({x}, {y}): {s}");
            behind += 1;
        } else if x > front {
            assert!(s >= 1.0 - bar, "in front of the wall at ({x}, {y}): {s}");
            ahead += 1;
        }
    }
    // 3.9 m and 4.9 m of the 10 m floor at 16 shade texels a metre, 64 rows.
    assert_eq!((behind, ahead), (62 * 64, 78 * 64));
}

/// "Proofs", Faithful: the shade step reads `V` and leaves it the page's
/// light. Over the floor and wall the drawn shade, averaged over every
/// covered texel's 16 footprint points, is the mean `V` within 1%, so the
/// page's mean `k * V` moves by under 1% from the version 2 bundle's.
#[test]
fn the_shade_keeps_the_pages_mean_light() {
    let Some(r) = run(LO, HI, SIZE, wall(), SUN, None) else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let [w, _] = r.page.size;
    let (mut drawn, mut v, mut n) = (0.0f64, 0.0f64, 0u32);
    for (i, t) in r.page.texels.iter().enumerate() {
        if !t.covered() {
            continue;
        }
        let (x, y) = ((i as u32 % w) as f32, (i as u32 / w) as f32);
        for k in 0..16 {
            let px = x + ((k % 4) as f32 + 0.5) / 4.0;
            let py = y + ((k / 4) as f32 + 0.5) / 4.0;
            let uv = [px / SIZE[0] as f32, py / SIZE[1] as f32];
            drawn += f64::from(r.bundle.drawn_shade(0, 0, uv, 1.0, 0.0).unwrap()) / 16.0;
        }
        v += f64::from(r.v[i]);
        n += 1;
    }
    let (drawn, v) = (drawn / f64::from(n), v / f64::from(n));
    eprintln!("page mean: drawn {drawn:.5}, V {v:.5}");
    assert!((drawn - v).abs() <= 0.01 * v, "drawn {drawn} against V {v}");
}

/// A page whose `V` is one value takes one soft texel that draws it.
#[test]
fn a_page_of_one_visibility_takes_one_texel() {
    let Some(r) = run(LO, HI, [24, 16], Vec::new(), SUN, None) else {
        eprintln!("skipped: no GPU device");
        return;
    };
    assert_eq!((r.baked.density, r.baked.shade.width, r.baked.shade.height), (0, 1, 1));
    assert_eq!(r.baked.shade.mips[0], vec![vec![unorm_pack(soft_texel(1.0))]]);
    assert_eq!(r.at(LO, HI, 3.0, 1.0), 1.0);
}

/// "Density per page", rule 2: the least density that brings a shade
/// texel under 0.02 units, within the cap and the 4096 edge.
#[test]
fn each_page_takes_the_least_density_under_the_target() {
    let crop = [0, 0, 128, 64];
    assert_eq!(shade::wanted_density(1.0 / 16.0, 4, crop), 4);
    assert_eq!(shade::wanted_density(1.0 / 16.0, 2, crop), 2);
    assert_eq!(shade::wanted_density(1.0 / 32.0, 4, crop), 2);
    assert_eq!(shade::wanted_density(0.01, 4, crop), 1);
    assert_eq!(shade::wanted_density(0.25, 8, crop), 8);
    assert_eq!(shade::wanted_density(0.25, 8, [0, 0, 1024, 16]), 4, "4096 texels an edge");
    assert_eq!(shade::wanted_density(0.25, 8, [0, 0, 4096, 16]), 1);
}

/// "Density per page", rule 3: over the byte limit the page with the least
/// edge a byte drops a step at a time, the total then holds the limit, a
/// one-texel page never moves and no page drops under 1x.
#[test]
fn the_picker_holds_a_byte_limit() {
    let wants = [
        Want {
            crop: [0, 0, 64, 64],
            density: 4,
            edge: 100.0,
        },
        Want {
            crop: [0, 0, 64, 64],
            density: 4,
            edge: 10.0,
        },
        Want {
            crop: [0, 0, 32, 32],
            density: 0,
            edge: 0.0,
        },
    ];
    let bytes = |d: &[u32]| -> u64 { wants.iter().zip(d).map(|(w, &d)| shade::layer_bytes(w.crop, d, 1)).sum() };
    // 256 by 256 down to 8 by 8 at two bytes a texel.
    assert_eq!(shade::layer_bytes([0, 0, 64, 64], 4, 1), 2 * 87_360);
    assert_eq!(shade::layer_bytes([0, 0, 64, 64], 4, 2), 4 * 87_360);
    assert_eq!(shade::layer_bytes([0, 0, 32, 32], 0, 1), 2);
    let full = bytes(&[4, 4, 0]);
    assert_eq!(shade::pick(&wants, 1, full), [4, 4, 0]);
    assert_eq!(shade::pick(&wants, 1, full - 1), [4, 2, 0], "the page with less edge a byte drops");
    assert_eq!(shade::pick(&wants, 1, 100_000), [2, 1, 0]);
    assert_eq!(shade::pick(&wants, 1, 0), [1, 1, 0], "nothing drops under 1x");
    for limit in [0, 1_000, 20_000, 50_000, 100_000, 200_000, 300_000, full] {
        let d = shade::pick(&wants, 1, limit);
        assert!(bytes(&d) <= limit || d[..2] == [1, 1], "{limit}: {d:?} holds {}", bytes(&d));
    }
}

/// A page's shade layer halved keeps its edge where it was, and a soft
/// texel stays soft at the four's mean.
#[test]
fn a_halved_layer_keeps_its_edge() {
    // An edge at page x = 1 over a crop of two texels at 4x: shade texel x
    // has its centre `x + 0.5 - 4` shade texels from it.
    let sd = |x: f32| x + 0.5 - 4.0;
    let pack = |sd: f32| unorm_pack([0.5 + sd / (2.0 * shade::SPREAD), 0.0]);
    let layer: Vec<[u8; 2]> = (0..4).flat_map(|_| (0..8).map(|x| pack(sd(x as f32)))).collect();
    let mut s = Shade {
        crop: [0, 0, 2, 1],
        width: 8,
        height: 4,
        mips: vec![vec![layer]],
    };
    shade::halve(&mut s);
    assert_eq!((s.width, s.height), (4, 2));
    for x in 0..4 {
        let [r, g] = unorm_pair(s.mips[0][0][x]);
        let got = (r - 0.5) * 2.0 * shade::SPREAD;
        let want = x as f32 + 0.5 - 2.0;
        assert!((got - want).abs() <= 0.05, "{x}: {got} against {want}");
        assert_eq!(g, 0.0);
    }
    // One soft texel among four makes a soft texel of their mean.
    let mut s = Shade {
        crop: [0, 0, 1, 1],
        width: 2,
        height: 2,
        mips: vec![vec![vec![
            unorm_pack(soft_texel(0.2)),
            pack(4.0),
            pack(4.0),
            pack(4.0),
        ]]],
    };
    shade::halve(&mut s);
    let t = s.mips[0][0][0];
    assert_eq!(t[1], 255);
    assert!((shade_of(unorm_pair(t), 1.0, 0.0) - 0.8).abs() < 0.01, "{t:?}");
    assert!((smoothstep(0.0, 1.0, unorm_pair(t)[0]) - 0.8).abs() < 0.01);
}

/// The crop is the covered texels' rectangle and the gutter, and a layer's
/// mips stop at the base layers' floor.
#[test]
fn the_crop_and_the_mips() {
    let mut texels = vec![Texel::EMPTY; 16 * 16];
    for y in 3..=4 {
        for x in 5..=8 {
            texels[y * 16 + x].tri = 0;
        }
    }
    let page = Page {
        index: 0,
        size: [16, 16],
        texels,
        footprints: None,
    };
    assert_eq!(shade::crop(&page), Some([1, 0, 12, 9]));
    let empty = Page {
        texels: vec![Texel::EMPTY; 256],
        ..page
    };
    assert_eq!(shade::crop(&empty), None);
    let mut s = Shade {
        crop: [0, 0, 16, 16],
        width: 64,
        height: 64,
        mips: vec![vec![vec![[128, 0]; 64 * 64]]],
    };
    shade::with_mips(&mut s);
    let sizes: Vec<usize> = s.mips.iter().map(|m| m[0].len()).collect();
    assert_eq!(sizes, [64 * 64, 32 * 32, 16 * 16, 8 * 8]);
    assert!(s.mips.iter().flatten().flatten().all(|&t| t == [128, 0]));
    assert_eq!(s.bytes(), 2 * (64 * 64 + 32 * 32 + 16 * 16 + 8 * 8));
}

/// A page worked in strips is the page worked whole: a wall, a box and a
/// pole under a sun across the rows and columns, so edges, contact,
/// penumbrae, soft and thin texels and the gutter all cross the strips'
/// seams, at 2x and 4x and strips of 1, 7 and 50 rows.
#[test]
fn strips_give_the_whole_page() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let (mut tris, mesh) = floor(LO, HI);
    tris.extend(wall());
    tris.extend(walls::open_box([1.0, -0.5, 0.0], [2.0, 0.5, 2.0]));
    let y0 = (128.0 + 0.6) / 32.0 - 4.0;
    tris.extend(walls::open_box([4.0, y0, 0.0], [4.0 + 1.0 / 128.0, y0 + 1.0 / 128.0, 0.5]));
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &walls::scene(&tris));
    let mut page = receivers::reference(&mesh, 0, SIZE);
    receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
    let params = SunParams {
        radius_degrees: DISC_DEGREES,
        ..SunParams::new([-1.0, -0.6, 1.0], FINAL)
    };
    let v = sun::visibility(&tracer, &mesh, &page, &params);
    let trace = |r: &[Ray]| tracer.trace(r);
    let crop = shade::crop(&page).expect("a covered page");
    for (density, rows) in [(2, 1), (2, 7), (4, 50)] {
        let frame = Frame { crop, density };
        let bake = |rows: usize| shade::bake_in_strips(&trace, &mesh, &page, &[v.as_slice()], &[params], frame, rows);
        let whole = bake(frame.size()[1] as usize);
        assert!(whole.edge > 0.0);
        assert_eq!(bake(rows), whole, "{density}x in strips of {rows}");
    }
}

/// A 4096 by 4096 layer, the largest the picker makes, is worked within
/// `shade::WORK_BYTES` at every density, where whole it would take
/// gigabytes; and a page group's bound, its shade step in it, stays
/// within `bsp::GROUP_BYTES`.
#[test]
fn a_layer_at_the_edge_cap_is_worked_within_its_bytes() {
    use crate::bsp::{Bounds, GROUP_BYTES, group_bytes};
    use crate::gpu_paths::CHUNK;
    let edge = level_packs::lightmap_bundle::MAX_EDGE as usize;
    for density in level_packs::lightmap_bundle::SHADE_DENSITIES.map(|d| d as usize) {
        let rows = shade::strip_rows(edge, density);
        assert!(rows >= 16, "{density}x: strips of {rows} rows");
        let bytes = shade::strip_bytes(edge, rows, density);
        assert!(bytes <= shade::WORK_BYTES, "{density}x: {} MiB", bytes >> 20);
        assert!(shade::strip_bytes(edge, edge, density) > 8 * shade::WORK_BYTES);
        // The rows a strip works are its own and an apron each side.
        let spans = shade::Spans::new(2048, 2048 + rows, edge, density);
        assert!(spans.raw.hi - spans.raw.lo <= rows + 2 * shade::apron(density));
        assert!(spans.raw.lo <= spans.seeds.lo && spans.seeds.lo <= spans.thin.lo);
        assert!(spans.thin.lo <= spans.gutter.lo && spans.gutter.lo <= spans.own.lo);
    }
    let two = group_bytes(2 * CHUNK, CHUNK, 4, &Bounds::LOW);
    assert!(two <= GROUP_BYTES, "{} MiB over {} MiB", two >> 20, GROUP_BYTES >> 20);
    let baked = std::mem::size_of::<[f32; 3]>() + 4 * std::mem::size_of::<[f32; 4]>() + 4;
    assert!(two >= 2 * CHUNK * baked + shade::WORK_BYTES, "the shade step is in the bound");
}

/// The shade step's workers give the layer one thread gives, bit for bit:
/// the `strips_give_the_whole_page` scene (a wall, a box and a pole, so
/// edges, contact, penumbrae, soft and thin texels and the gutter) at 2x
/// and 4x, whole and in strips, on one worker, three and the machine's.
#[test]
fn the_workers_give_one_threads_layer() {
    use std::sync::atomic::Ordering;
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let (mut tris, mesh) = floor(LO, HI);
    tris.extend(wall());
    tris.extend(walls::open_box([1.0, -0.5, 0.0], [2.0, 0.5, 2.0]));
    let y0 = (128.0 + 0.6) / 32.0 - 4.0;
    tris.extend(walls::open_box([4.0, y0, 0.0], [4.0 + 1.0 / 128.0, y0 + 1.0 / 128.0, 0.5]));
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &walls::scene(&tris));
    let mut page = receivers::reference(&mesh, 0, SIZE);
    receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
    let params = SunParams {
        radius_degrees: DISC_DEGREES,
        ..SunParams::new([-1.0, -0.6, 1.0], FINAL)
    };
    let v = sun::visibility(&tracer, &mesh, &page, &params);
    let trace = |r: &[Ray]| tracer.trace(r);
    let crop = shade::crop(&page).expect("a covered page");
    for (density, rows) in [(2, 7), (4, 50), (4, 4096)] {
        let frame = Frame { crop, density };
        let bake = |workers: usize| {
            shade::FORCE_WORKERS.store(workers, Ordering::Relaxed);
            let b = shade::bake_in_strips(&trace, &mesh, &page, &[v.as_slice()], &[params], frame, rows);
            shade::FORCE_WORKERS.store(0, Ordering::Relaxed);
            b
        };
        let one = bake(1);
        assert!(one.edge > 0.0);
        assert_eq!(bake(0), one, "{density}x in strips of {rows}, the machine's workers");
        assert_eq!(bake(3), one, "{density}x in strips of {rows}, three workers");
    }
}

/// A xorshift stream for the shade's invented layers.
fn stream(mut seed: u32) -> impl FnMut() -> u32 {
    move || {
        seed ^= seed << 13;
        seed ^= seed >> 17;
        seed ^= seed << 5;
        seed
    }
}

/// The gutter fill that grows a ring a pass gives the full scan's layer
/// bit for bit: holes of every size, rows from a strip's middle, and pass
/// counts from none to past the largest hole.
#[test]
fn the_gutter_ring_fill_is_the_full_scan() {
    let (w, raw) = (97usize, 61usize);
    let mut next = stream(0x2545_f491);
    // Covered blobs over a field of holes, values anywhere.
    let mut rg = vec![[0.0f32; 2]; w * raw];
    let mut have = vec![false; w * raw];
    for _ in 0..40 {
        let (cx, cy, r) = (next() as usize % w, next() as usize % raw, 1 + next() as usize % 6);
        for y in cy.saturating_sub(r)..(cy + r).min(raw) {
            for x in cx.saturating_sub(r)..(cx + r).min(w) {
                have[y * w + x] = true;
            }
        }
    }
    for (x, h) in rg.iter_mut().zip(&have) {
        if *h {
            *x = [(next() % 1000) as f32 / 999.0, (next() % 1000) as f32 / 999.0];
        }
    }
    let r0 = 20;
    let bits = |l: &[[f32; 2]]| l.iter().map(|x| x.map(f32::to_bits)).collect::<Vec<_>>();
    for (lo, hi) in [(20, 81), (23, 70), (40, 41), (50, 50)] {
        let rows = shade::Rows { lo, hi };
        for passes in [0, 1, 2, 5, 9, 17, 60] {
            let (mut ring, mut scan) = (rg.clone(), rg.clone());
            shade::fill_gutter(&mut ring, have.clone(), w, r0, rows, passes);
            shade::fill_gutter_scan(&mut scan, have.clone(), w, r0, rows, passes);
            assert_eq!(bits(&ring), bits(&scan), "rows {lo}..{hi}, {passes} passes");
        }
    }
}

/// The distance search's row of buckets is the buckets one by one, in
/// order, for edge points inside a strip's rows, on its edges and past
/// them (clamped in).
#[test]
fn a_row_of_buckets_is_its_buckets_in_order() {
    let (w, h) = (23usize, 40usize);
    let mut next = stream(0x9e37_79b9);
    let seeds: Vec<([f32; 2], f32, u32)> = (0..400)
        .map(|k| {
            let x = (next() % 2600) as f32 / 100.0 - 1.0;
            let y = (next() % 4400) as f32 / 100.0 - 2.0;
            ([x, y], k as f32, next() % 3)
        })
        .collect();
    shade::buckets_rows_match(&seeds, w, h, (5, 31));
    shade::buckets_rows_match(&seeds, w, h, (0, h));
}

/// The terminator on a faceted shallow curve (lighting-tiers.md, "Retail:
/// the shade layer"): a cylinder of 8 m cut into 5-degree facets, lit 22
/// degrees up from +x, so the facet from -25 to -20 degrees faces away by
/// its plane while its smooth normal faces the sun over its upper 2
/// degrees. Its hard rays there leave the smooth surface as `V`'s do: no
/// facet's mean drawn shade parts from its mean `V` by over 0.15 (a facet
/// whose interior went to contact shade parts by its lit share), and the
/// facets well inside the light draw lit, so no edge between them steps.
#[test]
fn a_faceted_curve_draws_the_shade_its_visibility_has() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let (radius, from, to, facets) = (8.0f32, -40.0f32, 40.0f32, 16usize);
    let mesh = receivers::fixtures::arc(radius, from, to, facets);
    let tris: Vec<Tri> = mesh
        .tris
        .iter()
        .map(|t| Tri {
            p: t.v.map(|v| v.position),
            uv: [[0.0; 2]; 3],
            material: 0,
            cluster: 0,
        })
        .collect();
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &walls::scene(&tris));
    let size = [256, 128];
    let mut page = receivers::reference(&mesh, 0, size);
    receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
    let e = 22f32.to_radians();
    let params = SunParams::new([e.cos(), 0.0, e.sin()], FINAL);
    let v = sun::visibility(&tracer, &mesh, &page, &params);
    let trace = |r: &[Ray]| tracer.trace(r);
    let baked = shade::bake_page(&trace, &mesh, &page, &[v.as_slice()], &[params], 4).expect("a layer");
    let bundle = wrap(&baked.shade, size);
    // Per facet, over the middle rows: mean drawn shade and mean `V`.
    let step = (to - from) / facets as f32;
    let mut sums = vec![(0.0f32, 0.0f32, 0u32); facets];
    for y in 32..96u32 {
        for x in 0..size[0] {
            let i = (y * size[0] + x) as usize;
            let t = &page.texels[i];
            if !t.covered() {
                continue;
            }
            let [px, _, pz] = t.position;
            let a = px.atan2(pz + radius).to_degrees();
            let f = (((a - from) / step).floor().max(0.0) as usize).min(facets - 1);
            let uv = [(x as f32 + 0.5) / size[0] as f32, (y as f32 + 0.5) / size[1] as f32];
            let drawn = bundle.drawn_shade(0, 0, uv, 1.0, 0.0).expect("the page's shade");
            let s = &mut sums[f];
            (s.0, s.1, s.2) = (s.0 + drawn, s.1 + v[i], s.2 + 1);
        }
    }
    let means: Vec<(f32, f32)> = sums
        .iter()
        .map(|&(d, v, n)| (d / n.max(1) as f32, v / n.max(1) as f32))
        .collect();
    eprintln!("per facet (drawn, V): {means:?}");
    for (f, &(drawn, vis)) in means.iter().enumerate() {
        assert!((drawn - vis).abs() <= 0.15, "facet {f}: drawn {drawn} against V {vis}");
        // From -10 degrees up the facets face the sun by over 12 degrees.
        if from + step * f as f32 >= -10.0 {
            assert!(drawn >= 0.95, "facet {f} in the light draws {drawn}");
        }
    }
    // The facet the terminator crosses is partly lit, not contact shade.
    let cut = ((-25.0 - from) / step) as usize;
    assert!(means[cut].1 > 0.0, "V lights the smooth side of facet {cut}: {:?}", means[cut]);
    assert!(means[cut].0 > 0.0, "facet {cut} drawn as contact shade: {:?}", means[cut]);
}

/// A floor 0..8 by 0..4 at `z = 0` cut at `x = 4` into two charts, the
/// left (chart 0) at u 0.1..0.4 and the right (chart 1) at u 0.6..0.9 of
/// the page, both at v 0.1..0.9: the cut is a seam, drawn at one scale on
/// both sides.
fn cut_floor() -> Mesh {
    let v = |x: f32, y: f32, uv: [f32; 2]| Vertex {
        position: [x, y, 0.0],
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
    };
    let mut tris = Vec::new();
    for (x0, u0, chart) in [(0.0, 0.1, 0), (4.0, 0.6, 1)] {
        let uv = |x: f32, y: f32| [u0 + (x - x0) / 4.0 * 0.3, 0.1 + y / 4.0 * 0.8];
        let a = v(x0, 0.0, uv(x0, 0.0));
        let b = v(x0 + 4.0, 0.0, uv(x0 + 4.0, 0.0));
        let c = v(x0 + 4.0, 4.0, uv(x0 + 4.0, 4.0));
        let d = v(x0, 4.0, uv(x0, 4.0));
        tris.push(MeshTri { v: [a, b, c], page: 0, chart });
        tris.push(MeshTri { v: [a, c, d], page: 0, chart });
    }
    Mesh { tris }
}

/// The world point of page UV `uv` on `cut_floor`'s chart `chart`.
fn cut_world(chart: u32, uv: [f32; 2]) -> [f32; 2] {
    let x0 = if chart == 0 { 0.0 } else { 4.0 };
    let u0 = if chart == 0 { 0.1 } else { 0.6 };
    [x0 + (uv[0] - u0) / 0.075, (uv[1] - 0.1) / 0.2]
}

/// The sun for the seam proofs, and the box that casts a shadow across the
/// cut: the box stands over x 2..2.5, y -1..1, 2 high, so the shadow's edge
/// along its +y side is the line `y = 2.25 - x / 2` on the floor, and
/// crosses the cut at (4, 0.25).
const SEAM_SUN: V3 = [-1.0, 0.5, 1.0];

fn shadow_line(x: f32) -> f32 {
    2.25 - 0.5 * x
}

/// "No seams": the shade edge across a seam is one edge in both charts.
/// The edge points of the seam's lattice (`shade::seam_seeds`) come in
/// pairs, one in each chart's UV, which are one world point on the
/// shadow's edge.
#[test]
fn a_shade_edge_across_a_seam_is_one_edge_in_both_charts() {
    let mesh = cut_floor();
    let size = [256u32, 128];
    let page = receivers::reference(&mesh, 0, size);
    let scene = walls::scene(&walls::open_box([2.0, -1.0, 0.0], [2.5, 1.0, 2.0]));
    let trace = |r: &[Ray]| walls::cpu_trace(&scene, r);
    let params = SunParams {
        radius_degrees: DISC_DEGREES,
        ..SunParams::new(SEAM_SUN, FINAL)
    };
    let frame = Frame {
        crop: [0, 0, size[0], size[1]],
        density: 4,
    };
    let lattices = shade::seam_lattices(&mesh, &page, &frame);
    assert_eq!(lattices.len(), 1, "one seam: the cut");
    let seeds = shade::seam_seeds(&trace, &mesh, &page, &frame, &params, &lattices);
    assert!(seeds.len() >= 12 && seeds.len() % 2 == 0, "{} seeds", seeds.len());
    let world = |s: &([f32; 2], f32, u32)| {
        let d = frame.density as f32;
        let uv = [
            (s.0[0] / d + frame.crop[0] as f32) / size[0] as f32,
            (s.0[1] / d + frame.crop[1] as f32) / size[1] as f32,
        ];
        cut_world(s.2, uv)
    };
    for pair in seeds.chunks(2) {
        assert_eq!((pair[0].2, pair[1].2), (0, 1), "one seed in each chart");
        let (a, b) = (world(&pair[0]), world(&pair[1]));
        assert!((a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3, "{a:?} against {b:?}");
        assert!((a[1] - shadow_line(a[0])).abs() < 5e-3, "{a:?} is off the shadow's edge");
        assert!((a[0] - 4.0).abs() < 0.1, "{a:?} is far from the cut");
        assert!(pair[0].1 == pair[1].1, "the blocker's distance is one value");
    }
}

/// "No seams": a point `off` from the shadow's edge on either side of the
/// cut, at the same distance from it, draws the same shade. Traces on the
/// GPU and skips with no device.
#[test]
fn the_shade_either_side_of_a_seam_matches() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let mesh = cut_floor();
    let size = [256u32, 128];
    let tris = walls::open_box([2.0, -1.0, 0.0], [2.5, 1.0, 2.0]);
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &walls::scene(&tris));
    let mut page = receivers::reference(&mesh, 0, size);
    receivers::resolve(&mesh, &mut page, &|r: &[Ray]| tracer.trace(r));
    let params = SunParams {
        radius_degrees: DISC_DEGREES,
        ..SunParams::new(SEAM_SUN, FINAL)
    };
    let v = sun::visibility(&tracer, &mesh, &page, &params);
    let trace = |r: &[Ray]| tracer.trace(r);
    let crop = shade::crop(&page).expect("covered texels");
    let baked = shade::bake_at(&trace, &mesh, &page, &[v.as_slice()], &[params], Frame { crop, density: 4 });
    let bundle = wrap(&baked.shade, size);
    let drawn = |chart: u32, x: f32, y: f32| {
        let (x0, u0) = if chart == 0 { (0.0, 0.1) } else { (4.0, 0.6) };
        let uv = [u0 + (x - x0) * 0.075, 0.1 + y * 0.2];
        bundle.drawn_shade(0, 0, uv, 1.0, 0.0).expect("the page's shade")
    };
    // 0.46 of a shade texel (1/76.8 m) off the line, 0.3 of one from the cut.
    // Only near the cut: the penumbra widens away from the box, so points
    // 0.4 m apart along the edge rightly draw different shade.
    let (off, near) = (0.006f32, 0.004f32);
    for k in 0..2 {
        let along = 0.1 * k as f32;
        let (xl, xr) = (4.0 - near - along, 4.0 + near + along);
        for sign in [1.0f32, -1.0] {
            let left = drawn(0, xl, shadow_line(xl) + sign * off);
            let right = drawn(1, xr, shadow_line(xr) + sign * off);
            assert!((left - right).abs() < 0.08, "{along}: {left} against {right}");
        }
    }
}
