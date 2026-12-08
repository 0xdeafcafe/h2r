//! The passes on a headless device against their CPU reference
//! (`level_packs::live_bounce::Solver`): the same frames' work on a small
//! room, each received texel within the halves' and rgb9e5's rounding of
//! the CPU's. Skips without an adapter.

use super::*;
use content_hash::Sha256;
use file::{ClusterLight, Page, Solver, Surfel, link, normal_word, tap};

/// Four walls of a small room about a lit floor: the floor (0) sees every
/// wall, each wall sees the floor and the wall opposite. One page of 4 by
/// 2 grid texels over them, a texel with no gather among them, each
/// gather a blend of two surfels.
fn room() -> file::LiveBounce {
    let s = |position, normal, rho| Surfel { position, normal, rho, lit: true, cluster: 0, sky: file::sky_word([0.0, 0.0, 1.0], 0.5), glow: [0.0; 3] };
    let surfels = vec![
        s([0.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.6, 0.5, 0.4]),
        s([-1.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.5; 3]),
        s([1.0, 0.0, 1.0], [-1.0, 0.0, 0.0], [0.3, 0.6, 0.3]),
        s([0.0, -1.0, 1.0], [0.0, 1.0, 0.0], [0.7, 0.4, 0.2]),
        s([0.0, 1.0, 1.0], [0.0, -1.0, 0.0], [0.4; 3]),
    ];
    let links = vec![
        // The floor: a fifth of each wall.
        link(1, 51), link(2, 51), link(3, 51), link(4, 51),
        // Each wall: the floor and the wall opposite.
        link(0, 100), link(2, 60),
        link(0, 100), link(1, 60),
        link(0, 100), link(4, 60),
        link(0, 100), link(3, 60),
    ];
    let gather_words = vec![
        tap(0, 0.5), tap(1, 0.25),
        tap(2, 0.6), tap(0, 0.2),
        tap(3, 0.4), tap(4, 0.4),
        tap(1, 0.3), tap(2, 0.3), tap(0, 0.3),
        tap(4, 0.9),
        tap(0, 1.0),
        tap(3, 0.5), tap(1, 0.1),
    ];
    let gathers = vec![0, 2, 4, 6, 9, 10, 11, 13];
    let count = gathers.len() - 1;
    file::LiveBounce {
        state_hash: Sha256([3; 32]),
        to_sun: [0.0, 0.0, 1.0],
        k: [2.0, 1.5, 1.0],
        surfels,
        offsets: vec![0, 4, 6, 8, 10, 12],
        links,
        gathers,
        gather_words,
        pages: vec![Page { page: 5, grid: [4, 2], crop: [0, 0, 4, 2], texels: vec![0, 1, 2, 3, 4, 5, file::NO_GATHER, 6] }],
        lamps: Vec::new(),
        lamp_rows: vec![0; 6],
        lamp_words: Vec::new(),
        tap_rows: vec![0; count + 1],
        tap_words: Vec::new(),
        texel_sky: vec![file::sky_word([0.0, 0.0, 1.0], 0.25); count],
        texel_cluster: vec![0; count],
        texel_fill: vec![[0.05, 0.04, 0.03]; count],
        texel_normal: vec![normal_word([0.0, 0.0, 1.0]); count],
        clusters: vec![ClusterLight { sky: [0.2, 0.3, 0.5], key: 1.0 }],
        water: Vec::new(),
        water_rows: Vec::new(),
        water_words: Vec::new(),
        water_dirs: Vec::new(),
        tint: [0.4, 0.6, 1.0],
        meter_ref: 0.0,
    }
}

/// The bundle page's baked `ambient`: a ramp, rgb9e5.
fn baked(x: u32, y: u32) -> [f32; 3] {
    [0.1 + 0.05 * x as f32, 0.2 + 0.1 * y as f32, 0.15]
}

fn empty_world(device: &wgpu::Device) -> SunGeometry {
    let buffer = |usage| device.create_buffer(&wgpu::BufferDescriptor { label: None, size: 64, usage, mapped_at_creation: false });
    SunGeometry { vertices: buffer(wgpu::BufferUsages::VERTEX), indices: buffer(wgpu::BufferUsages::INDEX), ranges: Default::default(), cutouts: Default::default() }
}

/// Runs `work` on the device as `plan` and `record` would (no readback,
/// no attached lights).
fn run(ctx: &gfx::GfxContext, lb: &LiveBounce, world: &SunGeometry, work: Work) {
    let rows = map_rows(work.sun_map.unwrap_or(work.to_sun), lb.centre, lb.radius);
    let mut writes = vec![(lb.params.clone(), 0, params_bytes(&work, lb.k, &rows, lb.radius, lb.surfels, &lb.layout, lb.gather_list(work.receive)))];
    if work.sun_map.is_some() {
        lb.depth.face_writes(&lb.device, &[rows], &mut writes);
    }
    for (buffer, at, bytes) in writes {
        ctx.queue.write_buffer(&buffer, at, &bytes);
    }
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    lb.record(&mut encoder, &Planned { work, rows, faces: Vec::new(), readback: None }, world);
    ctx.queue.submit([encoder.finish()]);
}

/// The received words, decoded, a grid texel each (the page is the
/// grid's size).
fn received(ctx: &gfx::GfxContext, lb: &LiveBounce) -> Vec<[f32; 3]> {
    let read = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: lb.words.size(),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&lb.words, 0, &read, 0, lb.words.size());
    ctx.queue.submit([encoder.finish()]);
    read.slice(..).map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let bytes = read.slice(..).get_mapped_range().expect("mapped").to_vec();
    let words: Vec<u32> = bytes.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect();
    let (_, rect, first, row) = lb.placed[0];
    let mut out = Vec::new();
    for y in 0..rect[3] {
        for x in 0..rect[2] {
            out.push(level_packs::lightmap_bundle::rgb9e5_unpack(words[(first + y * row + x) as usize]));
        }
    }
    out
}

/// From the reference through a sun change to settled, in each mode, the
/// device draws each texel as the CPU reference does: within 1% of the
/// texel's brightest channel (the radiance's halves, the words' rgb9e5).
#[test]
fn the_passes_draw_what_the_cpu_reference_does() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return };
    let lb = room();
    let size = [4u32, 2];
    let ambient: Vec<u32> = (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| level_packs::lightmap_bundle::rgb9e5_pack(baked(x, y)))).collect();
    let texture = |label| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgb9e5Ufloat,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        })
    };
    let base = texture("baked");
    ctx.queue.write_texture(
        wgpu::TexelCopyTextureInfo { texture: &base, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &ambient.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<u8>>(),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(4 * size[0]), rows_per_image: Some(size[1]) },
        wgpu::Extent3d { width: size[0], height: size[1], depth_or_array_layers: 1 },
    );
    let page = PageInput { page: &lb.pages[0], baked: base.create_view(&Default::default()), live: texture("live"), size };
    let gpu = LiveBounce::new(&ctx.device, &lb, vec![page]).expect("install");
    let world = empty_world(&ctx.device);
    let mut cpu = Solver::new(&lb);
    // Every surfel lit (the sun map holds no geometry).
    let n = lb.surfels.len();
    let mut visible = |_: [f32; 3]| vec![1.0f32; n];
    let at = |_: u32, gx: u32, gy: u32| {
        let w = ambient[(gy * size[0] + gx) as usize];
        level_packs::lightmap_bundle::rgb9e5_unpack(w)
    };
    let moved = {
        let v = [0.4f32, -0.3, 0.85];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|c| c / l)
    };
    for mode in [Mode::Drawn, Mode::Live, Mode::Alone] {
        let mut frames = 0;
        for to_sun in [lb.to_sun, moved] {
            loop {
                let work = cpu.step(to_sun, 1.0, mode, &mut visible, &at);
                if work.is_idle() {
                    break;
                }
                run(&ctx, &gpu, &world, work);
                frames += 1;
                assert!(frames < 400, "{mode:?} settles");
            }
        }
        let drawn = received(&ctx, &gpu);
        for gy in 0..size[1] {
            for gx in 0..size[0] {
                let want = cpu.texel(0, gx, gy, at(5, gx, gy), mode);
                let got = drawn[(gy * size[0] + gx) as usize];
                let scale = want.iter().copied().fold(1e-3f32, f32::max);
                for c in 0..3 {
                    assert!((got[c] - want[c]).abs() <= 0.01 * scale, "{mode:?} texel ({gx}, {gy}) channel {c}: device {got:?}, CPU {want:?}");
                }
            }
        }
    }
}
