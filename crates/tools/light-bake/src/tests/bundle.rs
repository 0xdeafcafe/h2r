//! Step 7 and the bundle: the finish, the bake of a BSP and the file, on
//! `rooms` levels and pages built by hand.
use crate::accumulate::BakedPage;
use crate::bsp::{self, BspInput, PageSpec, SunBake, Tier};
use crate::finish::{self, Options};
use crate::mask::Masks;
use crate::paths::{self, Lights, Look, Plan, Scene, Tail};
use crate::receivers::{Mesh, MeshTri, Page, Texel, Vertex};
use crate::{Material, Sources, Tri, V3, World, rooms};
use content_hash::Sha256;
use level_packs::lightmap_bundle::{self, Bundle, Manifest, Sun, rgb9e5_unpack};

struct Const(V3);
impl Tail for Const {
    fn radiance(&self, _: u32, _: V3, _: V3) -> V3 {
        self.0
    }
}

fn dark_sky(_: V3, _: V3) -> V3 {
    [0.0; 3]
}

/// The level's closed shell: the triangles on the room's six planes.
fn shell(level: &rooms::Level) -> Vec<Tri> {
    let on = |t: &Tri, axis: usize, at: f32| t.p.iter().all(|p| (p[axis] - at).abs() < 1e-4);
    level
        .tris
        .iter()
        .filter(|t| {
            [0.0, 4.0].iter().any(|&a| on(t, 0, a) || on(t, 1, a))
                || [0.0, 3.0].iter().any(|&a| on(t, 2, a))
        })
        .copied()
        .collect()
}

/// A page of one texel at `position`, with a mesh triangle for its
/// footprint.
fn one_texel(position: V3, normal: V3, tangent: V3) -> (Mesh, Page) {
    let bit = crate::cross(normal, tangent);
    let t4 = [tangent[0], tangent[1], tangent[2], 1.0];
    let v = |p: V3, uv: [f32; 2]| Vertex {
        position: p,
        normal,
        tangent: t4,
        uv,
    };
    let mesh = Mesh {
        tris: vec![MeshTri {
            v: [
                v(position, [0.0, 0.0]),
                v(crate::add(position, crate::scale(tangent, 0.01)), [1.0, 0.0]),
                v(crate::add(position, crate::scale(bit, 0.01)), [0.0, 1.0]),
            ],
            page: 0,
            chart: 0,
        }],
    };
    let page = Page {
        index: 0,
        size: [1, 1],
        texels: vec![Texel {
            tri: 0,
            chart: 0,
            position,
            normal,
            flat: normal,
            tangent: t4,
        }],
        footprints: None,
    };
    (mesh, page)
}

/// Albedo and the tail's radiance of the white box.
const RHO: f32 = 0.8;
const RADIANCE: f32 = 0.4;

fn box_world<'a>(level: &rooms::Level, masks: &'a Masks) -> World<'a> {
    let materials = vec![
        Material {
            albedo: [RHO; 3],
            ..Material::default()
        };
        level.coverage.len()
    ];
    World::new(shell(level), materials, masks)
}

#[test]
fn a_closed_white_box_bakes_the_closed_form_irradiance() {
    // Every surface reflects RHO and the third hit's radiance is RADIANCE,
    // so each path brings rho^2 * l and the irradiance is pi times it.
    let level = rooms::level([1, 1], 2, 5);
    let masks = Masks::new(&level.coverage);
    let world = box_world(&level, &masks);
    assert!(world.tris.len() >= 12);
    let looks = Look::from_materials(&world.materials);
    let (sources, lights) = (Sources::default(), Lights::default());
    let tail = Const([RADIANCE; 3]);
    let scene = Scene {
        world: &world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: &tail,
        sky: &dark_sky,
    };
    let (mesh, page) = one_texel([1.7, 2.3, 3.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
    let plan = Plan {
        passes: 64,
        bar: -1.0,
        min: 0,
        relative: false,
    };
    let baked = paths::bake_page(&scene, &mesh, &page, plan, None);
    let want = std::f32::consts::PI * RHO * RHO * RADIANCE;
    for c in 0..3 {
        assert!(
            (baked.ambient[0][c] - want).abs() < 0.01 * want,
            "{:?} against {want}",
            baked.ambient
        );
    }
    assert_eq!(baked.buried[0], 0.0);
    // Through the finish and the encoding.
    let out = finish::finish(&page, &baked, &[], Options::default());
    assert_eq!(out.mips.len(), 1);
    let got = rgb9e5_unpack(out.mips[0].ambient[0]);
    for c in 0..3 {
        assert!((got[c] - want).abs() < 0.01 * want, "{got:?} against {want}");
    }
}

const W: usize = 12;
const H: usize = 4;

/// A page of 12 by 4 whose chart 0 covers x in 3..=6, y in 1..=2; the
/// texel (4, 1) is buried and holds 99 where the rest hold 1.
fn fill_page() -> (Page, BakedPage, Vec<Vec<[f32; 4]>>) {
    let in_chart = |x: usize, y: usize| (3..=6).contains(&x) && (1..=2).contains(&y);
    let texels: Vec<Texel> = (0..W * H)
        .map(|i| {
            let (x, y) = (i % W, i / W);
            if in_chart(x, y) {
                Texel {
                    tri: 0,
                    chart: 0,
                    position: [x as f32, y as f32, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    flat: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                }
            } else {
                Texel::EMPTY
            }
        })
        .collect();
    let covered: Vec<bool> = texels.iter().map(|t| t.covered()).collect();
    let mut baked = BakedPage {
        ambient: (0..W * H)
            .map(|i| if covered[i] { [1.0; 3] } else { [0.0; 3] })
            .collect(),
        sh: std::array::from_fn(|_| vec![[0.0; 4]; W * H]),
        sun: vec![[0.0; 4]; W * H],
        buried: vec![0.0; W * H],
        variance: vec![-1.0; W * H],
        samples: 0,
        denoised: false,
    };
    baked.ambient[W + 4] = [99.0; 3];
    baked.buried[W + 4] = 1.0;
    let sun = (0..W * H)
        .map(|i| {
            if covered[i] {
                [0.0, 0.0, 1.0, 1.0]
            } else {
                [0.0; 4]
            }
        })
        .collect();
    let page = Page {
        index: 3,
        size: [W as u32, H as u32],
        texels,
        footprints: None,
    };
    (page, baked, vec![sun])
}

fn no_denoise() -> Options {
    Options { denoise: false }
}

#[test]
fn gutter_texels_are_filled_and_a_buried_texel_takes_its_neighbours() {
    let (page, baked, sun) = fill_page();
    let out = finish::finish(&page, &baked, &sun, no_denoise());
    let m0 = &out.mips[0];
    let amb = |x: usize, y: usize| rgb9e5_unpack(m0.ambient[y * W + x])[0];
    let vis = |x: usize, y: usize| m0.suns[0][y * W + x][3];
    // The buried texel is its neighbours' value, not its own.
    assert!((amb(4, 1) - 1.0).abs() < 0.01, "{}", amb(4, 1));
    // The gutter: next to the chart and out to its width, in the
    // visibility too; past it nothing.
    for (x, y) in [(2, 1), (0, 1), (7, 2), (10, 2), (4, 0), (5, 3)] {
        assert!((amb(x, y) - 1.0).abs() < 0.01, "({x}, {y}) is {}", amb(x, y));
        assert!(vis(x, y) > 0, "({x}, {y}) has no visibility");
    }
    assert_eq!(amb(11, 1), 0.0);
    assert_eq!(m0.suns[0][11 + W], [0, 0, 0, 0]);
    // The buried texel keeps its own sun direction.
    assert_eq!(m0.suns[0][W + 4][..3], [0, 0, 127]);
}

/// Texel validity: a texel half inside a wall, with over half its rays
/// on back faces, is invalid and takes its valid neighbours' value; one
/// with under half keeps its own (the mean of its valid rays,
/// `accumulate`).
#[test]
fn a_texel_mostly_inside_a_wall_is_filled_and_one_mostly_outside_is_kept() {
    let (page, mut baked, sun) = fill_page();
    baked.buried[W + 4] = 0.6;
    baked.ambient[W + 5] = [5.0; 3];
    baked.buried[W + 5] = 0.4;
    let out = finish::finish(&page, &baked, &sun, no_denoise());
    let amb = |x: usize, y: usize| rgb9e5_unpack(out.mips[0].ambient[y * W + x])[0];
    assert!(amb(4, 1) < 5.0, "the invalid texel kept its own 99: {}", amb(4, 1));
    assert!(amb(4, 1) >= 1.0 - 0.01, "{}", amb(4, 1));
    assert!((amb(5, 1) - 5.0).abs() < 0.05, "the valid texel: {}", amb(5, 1));
}

/// Seams: two charts on one floor, cut at x = 4, baked 1 on the left and
/// 3 on the right. After the stitch a bilinear read at each stitch point
/// gives the same light on both sides of the cut; a texel away from the
/// cut keeps its own.
#[test]
fn texels_either_side_of_a_uv_seam_match_after_the_stitch() {
    let mesh = crate::receivers::fixtures::two_charts();
    let size = [32u32, 16u32];
    let mut page = crate::receivers::reference(&mesh, 0, size);
    crate::receivers::edge_receivers(&mesh, &mut page);
    let (w, h) = (size[0] as usize, size[1] as usize);
    let baked = BakedPage {
        ambient: page
            .texels
            .iter()
            .map(|t| match (t.covered(), t.chart) {
                (false, _) => [0.0; 3],
                (true, 0) => [1.0; 3],
                (true, _) => [3.0; 3],
            })
            .collect(),
        sh: std::array::from_fn(|_| vec![[0.0; 4]; w * h]),
        sun: vec![[0.0; 4]; w * h],
        buried: vec![0.0; w * h],
        variance: vec![-1.0; w * h],
        samples: 0,
        denoised: false,
    };
    let stitches = crate::receivers::seams(&mesh, 0, size);
    assert!(!stitches.is_empty());
    let out = finish::finish_stitched(&page, &baked, &[], no_denoise(), &stitches);
    let amb = |x: usize, y: usize| rgb9e5_unpack(out.mips[0].ambient[y * w + x])[0];
    let read = |p: [f32; 2]| {
        let (fx, fy) = (p[0] - 0.5, p[1] - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as usize, y0 as usize);
        (1.0 - tx) * (1.0 - ty) * amb(x0, y0)
            + tx * (1.0 - ty) * amb(x0 + 1, y0)
            + (1.0 - tx) * ty * amb(x0, y0 + 1)
            + tx * ty * amb(x0 + 1, y0 + 1)
    };
    for s in &stitches {
        let (a, b) = (read(s.a), read(s.b));
        assert!((a - b).abs() < 0.05 * a.max(b), "{s:?}: {a} against {b}");
    }
    // Before it, the two sides read 1 and 3.
    let plain = finish::finish(&page, &baked, &[], no_denoise());
    let before = |x: usize, y: usize| rgb9e5_unpack(plain.mips[0].ambient[y * w + x])[0];
    assert!((before(12, 8) - 1.0).abs() < 0.01 && (before(19, 8) - 3.0).abs() < 0.02);
    // Away from the cut, each chart keeps its own light.
    assert!((amb(6, 8) - 1.0).abs() < 0.01 && (amb(25, 8) - 3.0).abs() < 0.02);
}

#[test]
fn the_denoiser_stays_within_a_chart_and_keeps_a_flat_value() {
    let (mut page, mut baked, sun) = fill_page();
    baked.buried[W + 4] = 0.0;
    baked.ambient[W + 4] = [1.0; 3];
    // A texel of another chart beside the first, far brighter.
    page.texels[W + 7] = Texel {
        chart: 1,
        ..page.texels[W + 6]
    };
    baked.ambient[W + 7] = [50.0; 3];
    let out = finish::finish(&page, &baked, &sun, Options::default());
    let got = rgb9e5_unpack(out.mips[0].ambient[W + 6])[0];
    assert!((got - 1.0).abs() < 0.01, "chart 1 leaked into chart 0: {got}");
    let other = rgb9e5_unpack(out.mips[0].ambient[W + 7])[0];
    assert!((other - 50.0).abs() < 0.5, "{other}");
}

/// The mip row of lighting-tiers.md's "No leaks, no seams": every mip has
/// a gutter of its own, and the chain ends where the shorter edge is
/// `MIP_FLOOR` texels.
#[test]
fn every_mip_has_a_gutter_and_the_chain_ends_at_eight_texels() {
    let (w, h) = (64usize, 32usize);
    // One chart, x in 24..40 and y in 8..24 at mip 0.
    let in_chart = |x: usize, y: usize| (24..40).contains(&x) && (8..24).contains(&y);
    let texels: Vec<Texel> = (0..w * h)
        .map(|i| {
            let (x, y) = (i % w, i / w);
            if in_chart(x, y) {
                Texel {
                    tri: 0,
                    chart: 0,
                    position: [x as f32, y as f32, 0.0],
                    normal: [0.0, 0.0, 1.0],
                    flat: [0.0, 0.0, 1.0],
                    tangent: [1.0, 0.0, 0.0, 1.0],
                }
            } else {
                Texel::EMPTY
            }
        })
        .collect();
    let covered: Vec<bool> = texels.iter().map(|t| t.covered()).collect();
    let baked = BakedPage {
        ambient: (0..w * h).map(|i| if covered[i] { [1.0; 3] } else { [0.0; 3] }).collect(),
        sh: std::array::from_fn(|_| vec![[0.0; 4]; w * h]),
        sun: vec![[0.0; 4]; w * h],
        buried: vec![0.0; w * h],
        variance: vec![-1.0; w * h],
        samples: 0,
        denoised: false,
    };
    let sun = vec![(0..w * h).map(|i| if covered[i] { [0.0, 0.0, 1.0, 1.0] } else { [0.0; 4] }).collect()];
    let page = Page {
        index: 3,
        size: [w as u32, h as u32],
        texels,
        footprints: None,
    };
    let out = finish::finish(&page, &baked, &sun, no_denoise());
    let dims: Vec<usize> = out.mips.iter().map(|m| m.ambient.len()).collect();
    assert_eq!(dims, [64 * 32, 32 * 16, 16 * 8], "64x32, 32x16, 16x8, then no 8x4");
    for m in &out.mips {
        assert_eq!(m.suns.len(), 1);
        assert!(m.sh.iter().all(|c| c.len() == m.ambient.len()));
        assert_eq!(m.suns[0].len(), m.ambient.len());
    }
    let at = |mip: usize, x: usize, y: usize| {
        let width = w >> mip;
        rgb9e5_unpack(out.mips[mip].ambient[y * width + x])[0]
    };
    // Mip 0's gutter is 4 texels: x 20..44. Halved, that is x 10..22 at
    // mip 1, whose own gutter reaches x 6.
    assert!((at(0, 20, 12) - 1.0).abs() < 0.02 && at(0, 19, 12) == 0.0);
    assert!((at(1, 6, 8) - 1.0).abs() < 0.02, "mip 1's gutter: {}", at(1, 6, 8));
    assert_eq!(at(1, 5, 8), 0.0);
    // The mean runs over texels that hold data, so a far mip is not
    // dimmed by the empty page.
    assert!((at(2, 8, 4) - 1.0).abs() < 0.02, "{}", at(2, 8, 4));
    assert!((at(2, 1, 4) - 1.0).abs() < 0.02, "mip 2's gutter: {}", at(2, 1, 4));
}

fn suns() -> Vec<SunBake> {
    vec![SunBake {
        sky: 0,
        light: 1,
        direction: [0.0, 0.0, 1.0],
        colour: [1.0; 3],
    }]
}

#[test]
fn a_bundle_round_trips_through_the_file() {
    let (page, baked, sun) = fill_page();
    let page = finish::finish(&page, &baked, &sun, Options::default());
    let manifest = Manifest::new(
        "invented",
        7,
        9,
        0,
        Sha256::of(b"invented state"),
        "draft",
        1,
        vec![Sun {
            sky: 0,
            light: 1,
            direction: [0.0, 0.0, 1.0],
            colour: [1.0, 0.9, 0.8],
        }],
    );
    let bundle = Bundle::halo2(manifest, vec![page]);
    let path = std::env::temp_dir().join(format!("light-bake-{}.h2lm", std::process::id()));
    bundle.write(&path).unwrap();
    let back = Bundle::read(&path);
    let _ = std::fs::remove_file(&path);
    let back = back.unwrap();
    assert_eq!(back.pages, bundle.pages);
    assert_eq!(back.manifest.version, lightmap_bundle::VERSION);
    assert_eq!(back.manifest.state_hash, bundle.manifest.state_hash);
    assert_eq!(back.manifest.map_checksum, 7);
    assert_eq!(back.manifest.structure_checksum, 9);
    assert_eq!(back.manifest.pages.len(), 1);
    assert_eq!(back.manifest.pages[0].mips, 1);
    assert_eq!(back.manifest.suns, bundle.manifest.suns);
}

#[test]
fn a_closed_box_bakes_a_bundle_on_the_gpu() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let level = rooms::level([1, 1], 2, 5);
    let masks = Masks::new(&level.coverage);
    let world = box_world(&level, &masks);
    // The ceiling's underside as one page.
    let v = |p: V3, uv: [f32; 2]| Vertex {
        position: p,
        normal: [0.0, 0.0, -1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
    };
    let (a, b, c, d) = (
        v([0.5, 0.5, 3.0], [0.0, 0.0]),
        v([3.5, 0.5, 3.0], [1.0, 0.0]),
        v([3.5, 3.5, 3.0], [1.0, 1.0]),
        v([0.5, 3.5, 3.0], [0.0, 1.0]),
    );
    let mesh = Mesh {
        tris: vec![
            MeshTri {
                v: [a, c, b],
                page: 0,
                chart: 0,
            },
            MeshTri {
                v: [a, d, c],
                page: 0,
                chart: 0,
            },
        ],
    };
    let pages = [PageSpec {
        index: 0,
        size: [4, 4],
    }];
    let suns = [SunBake {
        colour: [0.0; 3],
        ..suns()[0]
    }];
    let input = BspInput {
        map: "invented",
        map_checksum: 7,
        structure_checksum: 9,
        bsp: 0,
        recipe: &level_packs::lightmap_recipe::Recipe::default(),
        state_hash: content_hash::Sha256::of(b"invented state"),
        world: &world,
        masks: &masks,
        mesh: &mesh,
        pages: &pages,
        suns: &suns,
        lights: &[],
        transfer: level_packs::lightmap_bundle::Transfer::Gamma22,
        sky: &dark_sky,
        sky_table: None,
        fill: None,
        receivers_cache: None,
    };
    let tail = Const([RADIANCE; 3]);
    let baked = bsp::bake_with_tail(&input, Tier::Draft, &ctx.device, &ctx.queue, &tail, "test").unwrap();
    assert_eq!((baked.pages, baked.texels), (1, 16));
    assert_eq!(baked.samples, 16 * 8);
    let m = &baked.bundle.manifest;
    assert_eq!((m.tier.as_str(), m.scale, m.suns.len()), ("draft", 1, 1));
    assert_eq!((m.map_checksum, m.structure_checksum), (7, 9));
    assert_eq!(m.state_hash, Sha256::of(b"invented state"), "named by the state it was given");
    assert_eq!(m.transfer, Some(level_packs::lightmap_bundle::Transfer::Gamma22), "the transfer it was given");
    let page = &baked.bundle.pages[0];
    assert_eq!(page.mips.len(), 1, "a 4 by 4 page is under the mip floor");
    let want = std::f32::consts::PI * RHO * RHO * RADIANCE;
    let got = rgb9e5_unpack(page.mips[0].ambient[5])[0];
    assert!((got - want).abs() < 0.01 * want, "{got} against {want}");
    // The sun is overhead and the ceiling faces down: `V` is 0 over the
    // page, so its shade layer is one soft texel that draws 0.
    let shade = page.shade.as_ref().expect("a shade layer for the sun");
    assert_eq!((shade.width, shade.height, shade.mips.len()), (1, 1, 1));
    assert_eq!(shade.mips[0], vec![vec![[0, 255]]]);
    assert_eq!(baked.shade_bytes, 2);
    // The writer accepts these pages and suns.
    baked.bundle.to_bytes().unwrap();
}

/// Coagulation's base interiors baked near black where retail is lit
/// (frames 2026-12-06): their light is placed `mp_sphere_blue` fixtures,
/// which the fit counts and the bake left out, so a texel took a placed
/// light only after three bounces, through the solve's tail. Here a
/// closed room of black walls and no sky is lit by one placed sphere over
/// the middle of its floor: the floor's texels take its direct light, the
/// strength times facing times the linear falloff, as retail baked it.
/// The patch of floor the page covers is small beside the light's height,
/// so the light is even over it and the finish's denoiser keeps it. With
/// no placed light the room is black.
#[test]
fn a_closed_room_lit_only_by_a_placed_light_bakes_its_direct_light() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("skipped: no GPU device");
        return;
    };
    let level = rooms::level([1, 1], 2, 5);
    let masks = Masks::new(&level.coverage);
    let materials = vec![Material::default(); level.coverage.len()];
    let world = World::new(shell(&level), materials, &masks);
    // A patch of the floor under the light as one 4 by 4 page, texels
    // 0.05 across.
    let v = |p: V3, uv: [f32; 2]| Vertex {
        position: p,
        normal: [0.0, 0.0, 1.0],
        tangent: [1.0, 0.0, 0.0, 1.0],
        uv,
    };
    let (a, b, c, d) = (
        v([1.9, 1.9, 0.0], [0.0, 0.0]),
        v([2.1, 1.9, 0.0], [1.0, 0.0]),
        v([2.1, 2.1, 0.0], [1.0, 1.0]),
        v([1.9, 2.1, 0.0], [0.0, 1.0]),
    );
    let mesh = Mesh {
        tris: vec![
            MeshTri { v: [a, b, c], page: 0, chart: 0 },
            MeshTri { v: [a, c, d], page: 0, chart: 0 },
        ],
    };
    let pages = [PageSpec { index: 0, size: [4, 4] }];
    let suns = [SunBake {
        colour: [0.0; 3],
        ..suns()[0]
    }];
    let (at, radius, strength) = ([2.0, 2.0, 2.5], 5.0f32, [0.6f32, 0.5, 0.4]);
    let lamp = crate::bsp::LightBake {
        light: crate::PointLight {
            position: at,
            radius,
            definition: 0,
            cone: None,
        },
        colour: strength,
    };
    let recipe = level_packs::lightmap_recipe::Recipe::default();
    let bake = |lights: &[crate::bsp::LightBake]| {
        let input = BspInput {
            map: "invented",
            map_checksum: 7,
            structure_checksum: 9,
            bsp: 0,
            recipe: &recipe,
            state_hash: Sha256::of(b"invented state"),
            world: &world,
            masks: &masks,
            mesh: &mesh,
            pages: &pages,
            suns: &suns,
            lights,
            transfer: level_packs::lightmap_bundle::Transfer::Linear,
            sky: &dark_sky,
            sky_table: None,
            fill: None,
            receivers_cache: None,
        };
        bsp::bake_with_tail(&input, Tier::Draft, &ctx.device, &ctx.queue, &paths::Dark, "dark").unwrap()
    };
    // The share over the patch: facing about 1, the falloff about a half
    // (2.5 of a reach of 5); the mean of a fine grid over it.
    let share = |p: V3| {
        let dv = crate::sub(at, p);
        let dist = crate::length(dv);
        (dv[2] / dist) * (1.0 - dist / radius)
    };
    let mut mean = 0.0;
    for k in 0..64 {
        let o = |i: usize| 1.9 + 0.2 * ((i as f32 + 0.5) / 8.0);
        mean += share([o(k % 8), o(k / 8), 0.0]) / 64.0;
    }
    assert!((mean - 0.5).abs() < 0.01);
    let lit = bake(std::slice::from_ref(&lamp));
    let page = &lit.bundle.pages[0];
    for i in 0..16 {
        let got = rgb9e5_unpack(page.mips[0].ambient[i]);
        for ch in 0..3 {
            let want = strength[ch] * mean;
            assert!((got[ch] - want).abs() < 0.02 * want, "texel {i}: {got:?} against {want}");
        }
    }
    // Without the placed light, nothing lights the room.
    let dark = bake(&[]);
    for i in 0..16 {
        assert_eq!(rgb9e5_unpack(dark.bundle.pages[0].mips[0].ambient[i]), [0.0; 3], "texel {i}");
    }
}

#[test]
fn a_box_open_at_the_top_under_a_constant_sky_gets_the_openings_solid_angle() {
    // Black walls and floor: the floor's centre sees the sky through the
    // opening alone, so its irradiance is pi times the sky's radiance times
    // the opening's form factor (four corner rectangles of half-sides 2 at
    // height 3).
    let level = rooms::level([1, 1], 2, 5);
    let masks = Masks::new(&level.coverage);
    let tris: Vec<Tri> = shell(&level)
        .into_iter()
        .filter(|t| !t.p.iter().all(|p| (p[2] - 3.0).abs() < 1e-4))
        .collect();
    let world = World::new(tris, vec![Material::default(); level.coverage.len()], &masks);
    let looks = vec![Look::default(); level.coverage.len()];
    let (sources, lights) = (Sources::default(), Lights::default());
    let sky = |_: V3, _: V3| [0.5f32; 3];
    let scene = Scene {
        world: &world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: &crate::paths::Dark,
        sky: &sky,
    };
    let (mesh, page) = one_texel([2.0, 2.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]);
    let plan = Plan {
        passes: 40_000,
        bar: -1.0,
        min: 0,
        relative: false,
    };
    let baked = paths::bake_page(&scene, &mesh, &page, plan, None);
    let k = 2.0f32 / 3.0;
    let a = k / (1.0 + k * k).sqrt();
    let f = 4.0 * (2.0 * a * (k / (1.0 + k * k).sqrt()).atan()) / std::f32::consts::TAU;
    let want = std::f32::consts::PI * 0.5 * f;
    let got = baked.ambient[0][0];
    assert!((got - want).abs() < 0.02 * want, "{got} against the closed form {want}");
}

/// The fit's receiver value and the bundle's `ambient` are one light: a
/// texel open to the fitted sky bakes the solve's value there over 255,
/// not pi times it. The solve's sky is exitance (a receiver open to a sky
/// of `S` gathers `S`), the paths' radiance; `page_light` takes the one to
/// the other (gpu-lightmaps.md, "Units"). Converted Blood Gulch's sunlit
/// ground drew near white when the paths took the solve's sky and surfels
/// as radiance.
#[test]
fn a_texel_open_to_the_fitted_sky_bakes_the_fits_value() {
    use crate::transport::{At, Receiver, SKY_BINS};
    let tris = super::face(2, 0.0, [-50.0, -50.0], [50.0, 50.0], true, 0, 0).to_vec();
    let world = World::new(tris, vec![super::GREY], &crate::Solid);
    let sources = super::sky(1);
    let up = [0.0, 0.0, 1.0];
    let receiver = Receiver {
        position: [0.0; 3],
        normal: up,
        geometric: up,
        cluster: 0,
        chart: 0,
        at: At::Vertex { run: 0, index: 0 },
    };
    let t = super::bake(&world, &sources, vec![receiver]);
    let unit = super::solved(&world, &t, &sources, crate::Group::Sky(0), 1.0);
    // The fitted sky, in stored units, and the fit's value at the texel.
    let s = [40.0f32, 50.0, 70.0];
    let fitted: V3 = std::array::from_fn(|c| unit.receiver(0)[c] * s[c]);
    assert!((0..3).all(|c| (fitted[c] - s[c]).abs() < 1e-3 * s[c]), "every ray escapes: {fitted:?}");
    let base = crate::cache::Baseline { sky: vec![s; SKY_BINS], ..Default::default() };
    let light = base.page_light(1.0);
    let radiance = light.sky[0];
    let sky = move |_: V3, _: V3| radiance;
    let looks = vec![Look::default()];
    let (sources, lights) = (Sources::default(), Lights::default());
    let scene = Scene {
        world: &world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: &crate::paths::Dark,
        sky: &sky,
    };
    let (mesh, page) = one_texel([0.0; 3], up, [1.0, 0.0, 0.0]);
    let plan = Plan {
        passes: 256,
        bar: -1.0,
        min: 0,
        relative: false,
    };
    let baked = paths::bake_page(&scene, &mesh, &page, plan, None);
    for c in 0..3 {
        let want = fitted[c] / 255.0;
        let got = baked.ambient[0][c];
        assert!((got - want).abs() < 0.01 * want, "channel {c}: ambient {got}, the fit's {want}");
    }
}

#[test]
fn an_escaping_ray_takes_the_nearest_bin_of_its_sky() {
    use crate::cache::sky_radiance;
    let dirs = [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
    // Two skies, two bins each.
    let fitted = [[1.0; 3], [2.0; 3], [3.0; 3], [4.0; 3]];
    assert_eq!(sky_radiance(&dirs, &fitted, 0, [0.0, 0.1, 0.9]), [1.0; 3]);
    assert_eq!(sky_radiance(&dirs, &fitted, 0, [0.0, 0.1, -0.9]), [2.0; 3]);
    assert_eq!(sky_radiance(&dirs, &fitted, 1, [0.0, 0.1, 0.9]), [3.0; 3]);
    assert_eq!(sky_radiance(&dirs, &fitted, 2, [0.0, 0.0, 1.0]), [0.0; 3]);
}
