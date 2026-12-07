//! The GPU's paths against the CPU's (`paths::bake_page`, the oracle) on
//! `rooms` levels, and against the closed form in a white box. Each test
//! skips with no GPU device.
use super::*;
use crate::accumulate::SH_SCALE;
use crate::bsp::{self, BspInput, PageSpec, SunBake, Tier};
use crate::cache;
use crate::flat;
use crate::mask::Masks;
use crate::paths::{Scene, SolvedTail};
use crate::receivers::{MeshTri, Texel, Vertex};
use crate::transport::{CELL, Links, SKY_BINS, Surfel, fibonacci, hash01};
use crate::{Cone, Material, PointLight, SunLight, Tri, add, length, rooms, scale, sub};
use level_packs::lightmap_bundle::rgb9e5_unpack;
use std::collections::HashSet;

fn device() -> Option<gfx::GfxContext> {
    let ctx = gfx::GfxContext::headless().ok();
    if ctx.is_none() {
        eprintln!("skipped: no GPU device");
    }
    ctx
}

/// The level's triangles less those on the plane `z = 3`: the rooms'
/// ceilings, so the sun and the sky come in.
fn open_top(level: &rooms::Level) -> Vec<Tri> {
    level
        .tris
        .iter()
        .filter(|t| !t.p.iter().all(|p| (p[2] - 3.0).abs() < 1e-4))
        .copied()
        .collect()
}

/// The closed shell of a one-room level: the triangles on its six planes.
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

/// A transport whose surfels sit on a grid `step` apart over every
/// triangle, one a cell, of which `keep(i)` are kept; surfel `i` of those
/// kept is solved to `radiance(i)`. Links are empty: only the tail reads it.
fn surfels(
    tris: &[Tri],
    step: f32,
    keep: impl Fn(usize) -> bool,
    radiance: impl Fn(usize) -> V3,
) -> (Transport, Solved) {
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for t in tris {
        let Some(n) = t.normal() else { continue };
        let longest = (0..3)
            .map(|i| length(sub(t.p[(i + 1) % 3], t.p[i])))
            .fold(0.0f32, f32::max);
        let m = ((longest / step).ceil() as u32).max(1);
        for a in 0..=m {
            for b in 0..=m - a {
                let (s, r) = (a as f32 / m as f32, b as f32 / m as f32);
                let p = add(
                    t.p[0],
                    add(scale(sub(t.p[1], t.p[0]), s), scale(sub(t.p[2], t.p[0]), r)),
                );
                let cell = Cell::of(t.cluster, n, p, CELL);
                if seen.insert(cell) {
                    all.push(Surfel {
                        position: p,
                        normal: n,
                        area: step * step,
                        albedo: [0.0; 3],
                        emission: [0.0; 3],
                        glow: None,
                        cluster: t.cluster,
                        cell,
                    });
                }
            }
        }
    }
    let surfels: Vec<Surfel> = all
        .into_iter()
        .enumerate()
        .filter(|(i, _)| keep(*i))
        .map(|(_, s)| s)
        .collect();
    let solved = Solved {
        surfel: (0..surfels.len()).map(radiance).collect(),
        ..Solved::default()
    };
    let transport = Transport {
        surfels,
        surfel_links: Links::default(),
        receivers: Vec::new(),
        receiver_links: Links::default(),
        probes: Vec::new(),
        probe_links: Links::default(),
        probe_dirs: Vec::new(),
        skies: 1,
        sky_dirs: fibonacci(SKY_BINS),
        footprints: Vec::new(),
        back_rays: 0,
        back_by_origin: [0; 3],
        lost_rays: 0,
        cell: CELL,
    };
    (transport, solved)
}

/// Two triangles of page `page` over the parallelogram at `corner`
/// spanned by `du` and `dv`, the page's UVs along them.
fn sheet(page: u32, corner: V3, du: V3, dv: V3, normal: V3) -> [MeshTri; 2] {
    let t = unit(du).expect("an edge");
    let tangent = [t[0], t[1], t[2], 1.0];
    let v = |s: f32, r: f32| Vertex {
        position: add(corner, add(scale(du, s), scale(dv, r))),
        normal,
        tangent,
        uv: [s, r],
    };
    [
        MeshTri {
            v: [v(0.0, 0.0), v(1.0, 0.0), v(1.0, 1.0)],
            page,
            chart: 0,
        },
        MeshTri {
            v: [v(0.0, 0.0), v(1.0, 1.0), v(0.0, 1.0)],
            page,
            chart: 0,
        },
    ]
}

/// `sum |gpu - cpu| / sum |cpu|`.
fn relative(gpu: impl Iterator<Item = f32>, cpu: impl Iterator<Item = f32>) -> f32 {
    let (mut d, mut s) = (0.0f64, 0.0f64);
    for (g, c) in gpu.zip(cpu) {
        d += f64::from((g - c).abs());
        s += f64::from(c.abs());
    }
    (d / s.max(1e-12)) as f32
}

fn no_sky(_: V3) -> Option<u32> {
    None
}

/// Every source the paths read, on the GPU and on the CPU with the same
/// seeds: a sun through the open top, a point light and a cone, a glowing
/// grate, the sky's bins and the surfel tail with holes in it. Over two
/// pages (the floor and a wall) the GPU's ambient and SH gradients are
/// within 3% of the CPU's, summed over the texels. Metal compiles with
/// fast math, so a ray that grazes an edge may part; the rest are the
/// same paths.
#[test]
fn the_gpu_paths_match_the_cpu_on_rooms() {
    let Some(ctx) = device() else { return };
    let level = rooms::level([2, 2], 2, 13);
    let masks = Masks::new(&level.coverage);
    let materials = vec![
        Material {
            albedo: [0.7, 0.6, 0.5],
            ..Material::default()
        },
        Material {
            albedo: [0.4; 3],
            emission: [0.3, 0.2, 0.1],
            glow: Some(0),
        },
        Material {
            albedo: [0.2, 0.6, 0.2],
            ..Material::default()
        },
        Material::default(),
    ];
    let world = World::new(open_top(&level), materials, &masks);
    let looks = Look::from_materials(&world.materials);
    let sources = Sources {
        suns: vec![SunLight {
            direction: [0.3, 0.2, 0.9],
            sky: 0,
        }],
        cluster_sky: vec![Some(0)],
        skies: 1,
        lights: vec![
            PointLight {
                position: [2.0, 2.0, 2.5],
                radius: 6.0,
                definition: 0,
                cone: None,
            },
            PointLight {
                position: [6.0, 6.0, 2.5],
                radius: 8.0,
                definition: 1,
                cone: Some(Cone {
                    axis: [0.0, 0.0, -1.0],
                    right: [1.0, 0.0, 0.0],
                    up: [0.0, 1.0, 0.0],
                    slopes: [0.8, 0.8],
                    near_extent: [0.1, 0.1],
                    falloff: 1.5,
                    cutoff: 3.5,
                    gel: None,
                }),
            },
        ],
        definitions: 2,
        ..Sources::default()
    };
    let lights = Lights {
        suns: vec![[2.0, 1.8, 1.5]],
        lights: vec![[3.0; 3], [1.0, 2.0, 3.0]],
    };
    let dirs = fibonacci(SKY_BINS);
    let table: Vec<V3> = dirs
        .iter()
        .map(|d| [0.2 + 0.3 * d[2].max(0.0), 0.3, 0.4 + 0.1 * d[0]])
        .collect();
    let sky = |_: V3, d: V3| cache::sky_radiance(&dirs, &table, 0, d);
    let texel_sky = |_: V3| Some(0u32);
    let sky_table = SkyTable {
        dirs: &dirs,
        radiance: &table,
        cluster_sky: &sources.cluster_sky,
        texel_sky: &texel_sky,
    };
    // Two of three cells hold a surfel, so the tail also searches about.
    let (transport, solved) = surfels(
        &world.tris,
        0.1,
        |i| hash01(i as u32 ^ 0x51ed_270b) < 0.67,
        |i| {
            let h = hash01(i as u32);
            [0.1 + 0.3 * h, 0.2, 0.3 - 0.2 * h]
        },
    );
    let tail = SolvedTail::new(&transport, &solved);
    let scene = Scene {
        world: &world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: &tail,
        sky: &sky,
    };
    let mut tris = sheet(0, [0.02, 0.02, 0.0], [7.96, 0.0, 0.0], [0.0, 7.96, 0.0], [0.0, 0.0, 1.0]).to_vec();
    tris.extend(sheet(1, [0.0, 0.02, 0.02], [0.0, 7.96, 0.0], [0.0, 0.0, 2.96], [1.0, 0.0, 0.0]));
    let mesh = Mesh { tris };
    let flat_scene = flat::Scene::new(&world.tris, &world.bvh, &masks);
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &flat_scene);
    let gpu = PathTracer::new(
        &tracer,
        &Inputs {
            world: &world,
            sources: &sources,
            lights: &lights,
            looks: &looks,
            tail: Some((&transport, &solved)),
            sky: &sky_table,
        },
    )
    .unwrap()
    // The CPU's sums of the GPU's samples, unfiltered, against the CPU's.
    .on_device(false);
    let plan = Plan {
        passes: 24,
        bar: -1.0,
        min: 0,
        relative: false,
    };
    for (index, size) in [(0, [16, 16]), (1, [16, 6])] {
        let page = receivers::reference(&mesh, index, size);
        assert!(page.covered() > 0);
        let cpu = paths::bake_page(&scene, &mesh, &page, plan, None);
        let got = gpu.bake_page(&mesh, &page, plan, None).unwrap();
        assert_eq!(got.samples, cpu.samples);
        assert_eq!(got.samples, page.covered() as u64 * 24);
        let mean = cpu.ambient.iter().map(|a| crate::luminance(*a)).sum::<f32>() / page.covered() as f32;
        assert!(mean > 0.01, "page {index} is dark: {mean}");
        let ambient = relative(
            got.ambient.iter().flatten().copied(),
            cpu.ambient.iter().flatten().copied(),
        );
        // The gradient, `vec * ambient * SH_SCALE`, per texel and channel.
        let gradient = |b: &BakedPage| -> Vec<f32> {
            (0..b.ambient.len())
                .flat_map(|i| {
                    (0..3).flat_map(move |c| (0..3).map(move |k| (i, c, k)))
                })
                .map(|(i, c, k)| b.sh[c][i][k] * b.ambient[i][c] * SH_SCALE)
                .collect()
        };
        let sh = relative(gradient(&got).into_iter(), gradient(&cpu).into_iter());
        let buried = relative(got.buried.iter().copied(), cpu.buried.iter().copied());
        eprintln!("page {index}: ambient {ambient:.5}, SH {sh:.5}, buried {buried:.5}");
        assert!(ambient <= 0.03, "page {index}: ambient parts by {ambient}");
        assert!(sh <= 0.03, "page {index}: SH parts by {sh}");
        // The same seeds give the same samples on the GPU every time.
        assert_eq!(gpu.bake_page(&mesh, &page, plan, None).unwrap(), got);
    }
    // The sums and the denoiser on the device give the CPU's sums of the
    // same samples filtered by `denoise::filter`, the oracle.
    let on_device = PathTracer::new(
        &tracer,
        &Inputs {
            world: &world,
            sources: &sources,
            lights: &lights,
            looks: &looks,
            tail: Some((&transport, &solved)),
            sky: &sky_table,
        },
    )
    .unwrap();
    for (index, size) in [(0, [16, 16]), (1, [16, 6])] {
        let page = receivers::reference(&mesh, index, size);
        let mut want = gpu.bake_page(&mesh, &page, plan, None).unwrap();
        crate::denoise::filter(&page, &mut want);
        let got = on_device.bake_page(&mesh, &page, plan, None).unwrap();
        assert!(got.denoised);
        assert_eq!(got.samples, want.samples);
        let ambient = relative(
            got.ambient.iter().flatten().copied(),
            want.ambient.iter().flatten().copied(),
        );
        let vectors = relative(
            got.sh.iter().flatten().flatten().copied(),
            want.sh.iter().flatten().flatten().copied(),
        );
        eprintln!("page {index} on the device: ambient {ambient:.5}, vectors {vectors:.5}");
        assert!(ambient <= 0.01, "page {index}: the device's filter parts by {ambient}");
        assert!(vectors <= 0.02, "page {index}: the device's vectors part by {vectors}");
        assert_eq!(on_device.bake_page(&mesh, &page, plan, None).unwrap(), got);
    }
    // Pages baked together (`bake_pages`, as `bake_bsp` groups them) take
    // the samples each takes alone, at a fixed count and with the done
    // test stopping texels at different passes.
    let pages: Vec<Page> = [(0, [16, 16]), (1, [16, 6])]
        .iter()
        .map(|&(index, size)| receivers::reference(&mesh, index, size))
        .collect();
    let refs: Vec<&Page> = pages.iter().collect();
    let adaptive = Plan {
        passes: 24,
        bar: 0.05,
        min: 6,
        relative: true,
    };
    for plan in [plan, adaptive] {
        let together = gpu.bake_pages(&mesh, &refs, plan).unwrap();
        assert_eq!(together.len(), pages.len());
        for (page, got) in pages.iter().zip(&together) {
            assert_eq!(*got, gpu.bake_page(&mesh, page, plan, None).unwrap());
        }
    }
    // The compaction, the passes in flight and chunks smaller than a page
    // change no sample: every profile, and chunks of three workgroups,
    // bake what passes over every slot bake.
    let inputs = Inputs {
        world: &world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: Some((&transport, &solved)),
        sky: &sky_table,
    };
    let every_slot = PathTracer::new(&tracer, &inputs).unwrap().compacting(false);
    for plan in [plan, adaptive] {
        let want = every_slot.bake_pages(&mesh, &refs, plan).unwrap();
        for memory in Memory::ALL {
            let p = PathTracer::new(&tracer, &inputs).unwrap().with_memory(memory);
            assert_eq!(p.passes_in_flight(), memory.passes_in_flight());
            assert_eq!(p.bake_pages(&mesh, &refs, plan).unwrap(), want, "{memory}");
        }
        let mut small = PathTracer::new(&tracer, &inputs).unwrap().with_memory(Memory::High);
        small.chunk = 3 * GROUP as usize;
        assert!(pages.iter().map(|p| p.covered()).sum::<usize>() > small.chunk);
        assert_eq!(small.bake_pages(&mesh, &refs, plan).unwrap(), want, "chunks of {}", small.chunk);
    }
}

/// The profiles' paths in flight: `low` keeps `CHUNK`, the others take
/// more up to what the device's largest binding holds (128 MiB by
/// default), in whole workgroups.
#[test]
fn the_paths_in_flight_fit_the_device() {
    let limit = 128u64 << 20;
    assert_eq!(chunk_within(Memory::Low.chunk(), 1, limit), CHUNK);
    assert_eq!(chunk_within(Memory::Balanced.chunk(), 1, limit), 1 << 20);
    let high = chunk_within(Memory::High.chunk(), 1, limit);
    assert!(high > 1 << 20 && high < Memory::High.chunk() && high % GROUP as usize == 0);
    assert!(high * PATH_BYTES as usize <= limit as usize);
    // Four suns' shadow rays a path: 32 bytes each.
    let four = chunk_within(Memory::High.chunk(), 4, limit);
    assert!(four * 4 * 32 <= limit as usize && four >= CHUNK / 2);
}

/// Every memory profile bakes the same bundle, bit for bit, and so do
/// groups of a page each, with a group's shade and finish beside the next
/// group's paths: three pages of a room open to a sun, at Standard.
#[test]
fn every_memory_profile_bakes_the_same_bundle() {
    let Some(ctx) = device() else { return };
    let level = rooms::level([2, 2], 2, 13);
    let masks = Masks::new(&level.coverage);
    let materials = vec![
        Material {
            albedo: [0.7, 0.6, 0.5],
            ..Material::default()
        };
        level.coverage.len()
    ];
    let world = World::new(open_top(&level), materials, &masks);
    let (transport, solved) = surfels(&world.tris, 0.1, |_| true, |i| [0.1 + 0.2 * hash01(i as u32), 0.2, 0.3]);
    let mut tris = sheet(0, [0.02, 0.02, 0.0], [7.96, 0.0, 0.0], [0.0, 7.96, 0.0], [0.0, 0.0, 1.0]).to_vec();
    tris.extend(sheet(1, [0.0, 0.02, 0.02], [0.0, 7.96, 0.0], [0.0, 0.0, 2.96], [1.0, 0.0, 0.0]));
    tris.extend(sheet(2, [0.02, 0.0, 0.02], [7.96, 0.0, 0.0], [0.0, 0.0, 2.96], [0.0, 1.0, 0.0]));
    let mesh = Mesh { tris };
    let pages = [
        PageSpec {
            index: 0,
            size: [16, 16],
        },
        PageSpec {
            index: 1,
            size: [16, 6],
        },
        PageSpec {
            index: 2,
            size: [16, 6],
        },
    ];
    let suns = [SunBake {
        sky: 0,
        light: 0,
        direction: [0.3, 0.2, 0.9],
        colour: [2.0, 1.8, 1.5],
    }];
    let dirs = fibonacci(SKY_BINS);
    let table: Vec<V3> = dirs
        .iter()
        .map(|d| [0.2 + 0.3 * d[2].max(0.0), 0.3, 0.4 + 0.1 * d[0]])
        .collect();
    let sky = |_: V3, d: V3| cache::sky_radiance(&dirs, &table, 0, d);
    let texel_sky = |_: V3| Some(0u32);
    let cluster_sky = vec![Some(0u32)];
    let recipe = level_packs::lightmap_recipe::Recipe::default();
    let input = BspInput {
        map: "invented",
        map_checksum: 7,
        structure_checksum: 9,
        bsp: 0,
        recipe: &recipe,
        state_hash: content_hash::Sha256::of(b"invented state"),
        world: &world,
        masks: &masks,
        mesh: &mesh,
        pages: &pages,
        suns: &suns,
        lights: &[],
        transfer: level_packs::lightmap_bundle::Transfer::Linear,
        sky: &sky,
        sky_table: Some(SkyTable {
            dirs: &dirs,
            radiance: &table,
            cluster_sky: &cluster_sky,
            texel_sky: &texel_sky,
        }),
        fill: None,
        receivers_cache: None,
    };
    let bake = |memory: Memory, bounds: Option<bsp::Bounds>| {
        bsp::bake_bsp_within(
            &input,
            Tier::Standard,
            memory,
            bounds,
            &ctx.device,
            &ctx.queue,
            Some((&transport, &solved)),
        )
        .unwrap()
    };
    let low = bake(Memory::Low, None);
    assert_eq!((low.pages, low.gpu_pages, low.phases.groups), (3, 3, 1));
    assert!(low.bundle.pages.iter().any(|p| p.shade.is_some()), "the sun's shade is baked");
    let bytes = low.bundle.to_bytes().unwrap();
    let a_page_each = bsp::Bounds {
        covered: 1,
        ..bsp::Bounds::LOW
    };
    for (memory, bounds, groups) in [
        (Memory::Balanced, None, 1),
        (Memory::High, None, 1),
        (Memory::Low, Some(a_page_each), 3),
        (Memory::Balanced, Some(a_page_each), 3),
        (Memory::High, Some(a_page_each), 3),
    ] {
        let b = bake(memory, bounds);
        assert_eq!((b.memory, b.phases.groups), (memory, groups));
        assert_eq!((b.texels, b.samples, b.skyless_texels), (low.texels, low.samples, low.skyless_texels));
        assert!(b.bundle == low.bundle, "{memory} in {groups} groups");
        assert!(b.bundle.to_bytes().unwrap() == bytes, "{memory} in {groups} groups: other bytes");
    }
}

/// Albedo and the tail's radiance of the white box.
const RHO: f32 = 0.8;
const RADIANCE: f32 = 0.4;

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
                v(add(position, scale(tangent, 0.01)), [1.0, 0.0]),
                v(add(position, scale(bit, 0.01)), [0.0, 1.0]),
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

/// The closed white box: every surface reflects RHO and every surfel is
/// solved to RADIANCE, so each path brings `RHO^2 * RADIANCE` and the
/// irradiance is pi times it, within 1%.
#[test]
fn a_closed_white_box_bakes_the_closed_form_on_the_gpu() {
    let Some(ctx) = device() else { return };
    let level = rooms::level([1, 1], 2, 5);
    let masks = Masks::new(&level.coverage);
    let materials = vec![
        Material {
            albedo: [RHO; 3],
            ..Material::default()
        };
        level.coverage.len()
    ];
    let world = World::new(shell(&level), materials, &masks);
    let looks = Look::from_materials(&world.materials);
    let (sources, lights) = (Sources::default(), Lights::default());
    let (transport, solved) = surfels(&world.tris, 0.1, |_| true, |_| [RADIANCE; 3]);
    let sky_table = SkyTable {
        dirs: &[],
        radiance: &[],
        cluster_sky: &[],
        texel_sky: &no_sky,
    };
    let flat_scene = flat::Scene::new(&world.tris, &world.bvh, &masks);
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &flat_scene);
    let gpu = PathTracer::new(
        &tracer,
        &Inputs {
            world: &world,
            sources: &sources,
            lights: &lights,
            looks: &looks,
            tail: Some((&transport, &solved)),
            sky: &sky_table,
        },
    )
    .unwrap();
    let (mesh, page) = one_texel([1.7, 2.3, 3.0], [0.0, 0.0, -1.0], [1.0, 0.0, 0.0]);
    let plan = Plan {
        passes: 64,
        bar: -1.0,
        min: 0,
        relative: false,
    };
    let baked = gpu.bake_page(&mesh, &page, plan, None).unwrap();
    assert_eq!(baked.samples, 64);
    let want = std::f32::consts::PI * RHO * RHO * RADIANCE;
    for c in 0..3 {
        assert!(
            (baked.ambient[0][c] - want).abs() < 0.01 * want,
            "{:?} against {want}",
            baked.ambient
        );
    }
    assert_eq!(baked.buried[0], 0.0);
}

/// `bake_bsp` with a sky table runs the paths on the GPU and ends them in
/// the cache's solve: the white box's ceiling page through the finish.
#[test]
fn bake_bsp_runs_the_paths_on_the_gpu() {
    let Some(ctx) = device() else { return };
    let level = rooms::level([1, 1], 2, 5);
    let masks = Masks::new(&level.coverage);
    let materials = vec![
        Material {
            albedo: [RHO; 3],
            ..Material::default()
        };
        level.coverage.len()
    ];
    let world = World::new(shell(&level), materials, &masks);
    let (transport, solved) = surfels(&world.tris, 0.1, |_| true, |_| [RADIANCE; 3]);
    let mesh = Mesh {
        tris: sheet(0, [0.5, 0.5, 3.0], [3.0, 0.0, 0.0], [0.0, 3.0, 0.0], [0.0, 0.0, -1.0]).to_vec(),
    };
    let pages = [PageSpec {
        index: 0,
        size: [4, 4],
    }];
    let suns = [SunBake {
        sky: 0,
        light: 0,
        direction: [0.0, 0.0, 1.0],
        colour: [0.0; 3],
    }];
    let dark = |_: V3, _: V3| [0.0f32; 3];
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
        transfer: level_packs::lightmap_bundle::Transfer::Linear,
        sky: &dark,
        sky_table: Some(SkyTable {
            dirs: &[],
            radiance: &[],
            cluster_sky: &[],
            texel_sky: &no_sky,
        }),
        fill: None,
        receivers_cache: None,
    };
    let baked = bsp::bake_bsp(
        &input,
        Tier::Draft,
        crate::Memory::default(),
        &ctx.device,
        &ctx.queue,
        Some((&transport, &solved)),
    )
    .unwrap();
    assert_eq!((baked.pages, baked.gpu_pages, baked.tail), (1, 1, "solved"));
    assert_eq!(baked.samples, 16 * 8);
    let want = std::f32::consts::PI * RHO * RHO * RADIANCE;
    let got = rgb9e5_unpack(baked.bundle.pages[0].mips[0].ambient[5])[0];
    assert!((got - want).abs() < 0.01 * want, "{got} against {want}");
}

/// A sunless open plane under a uniform sky bakes ambient `pi * sky` at
/// every texel: each first ray leaves the level. The texel sky is a BSP's
/// as `cmd-live` looks it up (`lightmaps.rs`'s `texel_sky`): the ground's
/// plane is a node plane with the solid behind it, so a point on the
/// surface itself is in no cluster and only one off it has the sky. With
/// the lookup at the texel's centre, on the surface, every texel took no
/// sky and baked black: the large dark blotches of the rebaked ambient on
/// coagulation's grass, where rounding put the centre on the solid side.
#[test]
fn an_open_plane_under_a_uniform_sky_bakes_the_sky_everywhere() {
    let Some(ctx) = device() else { return };
    const SKY: V3 = [0.3, 0.4, 0.5];
    let ground = Tri {
        p: [[-50.0, -50.0, 0.0], [50.0, -50.0, 0.0], [50.0, 50.0, 0.0]],
        uv: [[0.0; 2]; 3],
        material: 0,
        cluster: 0,
    };
    let ground2 = Tri {
        p: [[-50.0, -50.0, 0.0], [50.0, 50.0, 0.0], [-50.0, 50.0, 0.0]],
        ..ground
    };
    let masks = Masks::solid(1);
    let materials = vec![Material {
        albedo: [0.5; 3],
        ..Material::default()
    }];
    let world = World::new(vec![ground, ground2], materials, &masks);
    let looks = Look::from_materials(&world.materials);
    let sources = Sources {
        cluster_sky: vec![Some(0)],
        skies: 1,
        ..Sources::default()
    };
    let lights = Lights::default();
    let dirs = fibonacci(SKY_BINS);
    let table = vec![SKY; SKY_BINS];
    // The BSP: in front of the ground's plane is cluster 0, with sky 0;
    // the plane itself and behind it are solid.
    let cluster = |p: V3| (p[2] > 0.0).then_some(0u32);
    let texel_sky = |p: V3| cluster(p);
    let sky_table = SkyTable {
        dirs: &dirs,
        radiance: &table,
        cluster_sky: &sources.cluster_sky,
        texel_sky: &texel_sky,
    };
    let flat_scene = flat::Scene::new(&world.tris, &world.bvh, &masks);
    let tracer = Tracer::new(&ctx.device, &ctx.queue, &flat_scene);
    let gpu = PathTracer::new(
        &tracer,
        &Inputs {
            world: &world,
            sources: &sources,
            lights: &lights,
            looks: &looks,
            tail: None,
            sky: &sky_table,
        },
    )
    .unwrap();
    // The CPU's paths, the oracle, look the sky up where the ray leaves.
    let sky = |o: V3, d: V3| match cluster(o) {
        Some(k) => cache::sky_radiance(&dirs, &table, k, d),
        None => [0.0; 3],
    };
    let scene = Scene {
        world: &world,
        sources: &sources,
        lights: &lights,
        looks: &looks,
        tail: &paths::Dark,
        sky: &sky,
    };
    let mesh = Mesh {
        tris: sheet(0, [-4.0, -4.0, 0.0], [8.0, 0.0, 0.0], [0.0, 8.0, 0.0], [0.0, 0.0, 1.0]).to_vec(),
    };
    let page = receivers::reference(&mesh, 0, [8, 8]);
    assert_eq!(page.covered(), 64);
    let plan = Plan {
        passes: 16,
        bar: -1.0,
        min: 0,
        relative: false,
    };
    let want = scale(SKY, std::f32::consts::PI);
    let cpu = paths::bake_page(&scene, &mesh, &page, plan, None);
    let got = gpu.bake_page(&mesh, &page, plan, None).unwrap();
    for (what, baked) in [("cpu", &cpu), ("gpu", &got)] {
        for (i, a) in baked.ambient.iter().enumerate() {
            for c in 0..3 {
                assert!(
                    a[c] >= 0.8 * want[c] && a[c] <= 1.01 * want[c],
                    "{what} texel {i}: ambient {a:?}, the sky gives {want:?}"
                );
            }
        }
    }
    assert_eq!(gpu.skyless(), 0);
}

#[test]
fn the_main_sky_is_the_one_most_clusters_have() {
    use super::main_sky;
    assert_eq!(main_sky(&[]), None);
    assert_eq!(main_sky(&[None, None]), None);
    assert_eq!(main_sky(&[Some(2), None, Some(1), Some(2)]), Some(2));
    // A tie goes to the lower sky, whatever the clusters' order.
    assert_eq!(main_sky(&[Some(3), Some(1)]), Some(1));
}
