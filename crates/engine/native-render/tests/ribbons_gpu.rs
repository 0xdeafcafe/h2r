//! Synthetic only: the ribbon stage's draws (contrails, light volume
//! billboards) over a grey target on the headless device.
#![cfg(feature = "gpu")]
use frame_scene::RenderCamera;
use frame_scene::effect::{Billboard, BillboardPass, EffectMaterial};
use native_render::ribbon_draw::{self, RIBBON_STRIDE, RibbonDraw};
use wgpu::util::DeviceExt;

const SIZE: u32 = 64;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const GREY: u8 = 128;

fn camera() -> RenderCamera {
    RenderCamera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 70f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, SIZE as i16, SIZE as i16],
        near: 0.0625,
        far: 1024.0,
    }
}

fn attachment(ctx: &gfx::GfxContext, format: wgpu::TextureFormat) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// A 4x4 bitmap of one RGBA texel.
fn bitmap(ctx: &gfx::GfxContext, rgba: [u8; 4]) -> wgpu::TextureView {
    let t = ctx.device.create_texture_with_data(
        &ctx.queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 4, height: 4, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &rgba.repeat(16),
    );
    t.create_view(&Default::default())
}

/// `vertices` (a strip of [`RIBBON_STRIDE`] vertices) drawn with
/// `material` over a grey target, as the ribbon stage draws an item; the
/// centre texel.
fn centre(ctx: &gfx::GfxContext, material: &EffectMaterial, vertices: &[u8], texel: [u8; 4]) -> [u8; 4] {
    centre_after(ctx, material, vertices, texel, false)
}

/// [`centre`], the draw's uniform and strip each a range of a buffer that
/// holds another item's bytes ahead of it (`behind`), as the stage packs
/// its items; or each a buffer of its own.
fn centre_after(ctx: &gfx::GfxContext, material: &EffectMaterial, vertices: &[u8], texel: [u8; 4], behind: bool) -> [u8; 4] {
    let (colour, depth) = (attachment(ctx, COLOR), attachment(ctx, DEPTH));
    let (cv, dv) = (colour.create_view(&Default::default()), depth.create_view(&Default::default()));
    let draw = RibbonDraw::new(&ctx.device, COLOR, DEPTH, material.blend, RIBBON_STRIDE, true).unwrap();
    let init = |label, contents: &[u8], usage| {
        ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    let view = init("view", native_render::particle_set::view(&camera()).as_bytes(), wgpu::BufferUsages::UNIFORM);
    let own = bytemuck::bytes_of(&ribbon_draw::draw_uniform(material, None)).to_vec();
    // Another item's bytes first: a uniform at the next aligned offset,
    // a strip right after the other's.
    let align = ctx.device.limits().min_uniform_buffer_offset_alignment as usize;
    let (uniform_at, strip_at) = if behind { (align, 7 * RIBBON_STRIDE as usize) } else { (0, 0) };
    let mut uniforms = vec![0x5a; uniform_at];
    uniforms.extend_from_slice(&own);
    let mut strips = vec![0xa5; strip_at];
    strips.extend_from_slice(vertices);
    let uniform = init("draw", &uniforms, wgpu::BufferUsages::UNIFORM);
    let buffer = init("vertices", &strips, wgpu::BufferUsages::VERTEX);
    let texture = bitmap(ctx, texel);
    let sampler = ribbon_draw::sampler(&ctx.device, material);
    let binding = wgpu::BufferBinding { buffer: &uniform, offset: uniform_at as u64, size: std::num::NonZeroU64::new(own.len() as u64) };
    let group = draw.bind(&ctx.device, &view, binding, &texture, &sampler);
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let grey = f64::from(GREY) / 255.0;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &cv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: grey, g: grey, b: grey, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &dv,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        draw.draw(&mut pass, &group, buffer.slice(strip_at as u64..), (vertices.len() / RIBBON_STRIDE as usize) as u32);
    }
    ctx.queue.submit([encoder.finish()]);
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = gfx::readback::read_texture(ctx, &colour, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    let i = (((SIZE / 2) * SIZE + SIZE / 2) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2], pixels[i + 3]]
}

/// A billboard 8 ahead of the camera, covering the centre.
fn billboard(material: EffectMaterial, colour: u32) -> Billboard {
    Billboard {
        position: [8.0, 0.0, 0.0],
        extent: [2.0, 2.0],
        turn: [1.0, 0.0],
        colour,
        depth_tested: true,
        pass: BillboardPass::LightVolume,
        material,
    }
}

fn strip(b: &Billboard) -> Vec<u8> {
    let v = native_render::particle_set::view(&camera());
    ribbon_draw::billboard_vertices(b, [v.right[0], v.right[1], v.right[2]], [v.up[0], v.up[1], v.up[2]])
}

/// A light volume's sample (blend mode 3, the rasterizer glow's white
/// texel) in the Phantom bolt's red adds red over grey: never darker.
#[test]
fn a_light_volume_sample_adds_its_colour_over_the_scene() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter; skipped");
        return;
    };
    let material = EffectMaterial { bitmap: 1, image: 0, blend: 3, flags: 0, map_flags: 0 };
    let px = centre(&ctx, &material, &strip(&billboard(material, 0x80ff_6262)), [255, 255, 255, 255]);
    assert!(px[..3].iter().all(|&c| c >= GREY), "additive never darkens: {px:?}");
    assert!(px[0] >= 250 && px[1] < 190, "red added at half alpha: {px:?}");
}

/// A contrail of the Phantom turret's material (blend mode 3, the
/// three-stage combiner) in its red adds red over grey.
#[test]
fn a_three_stage_contrail_adds_its_colour_over_the_scene() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter; skipped");
        return;
    };
    let material = EffectMaterial { bitmap: 1, image: 0, blend: 3, flags: 2, map_flags: 0 };
    let px = centre(&ctx, &material, &strip(&billboard(material, 0xffff_2025)), [200, 200, 200, 255]);
    assert!(px[..3].iter().all(|&c| c >= GREY), "additive never darkens: {px:?}");
    assert!(px[0] > 250, "red added: {px:?}");
}

/// An item packed behind another's bytes (the stage's one uniform buffer
/// and one vertex buffer) draws the texel it draws from buffers of its own.
#[test]
fn a_packed_draw_is_the_draw_of_its_own_buffers() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter; skipped");
        return;
    };
    for material in [
        EffectMaterial { bitmap: 1, image: 0, blend: 3, flags: 0, map_flags: 0 },
        EffectMaterial { bitmap: 1, image: 0, blend: 0, flags: 2, map_flags: 0 },
    ] {
        let vertices = strip(&billboard(material, 0xc040_80ff));
        let own = centre_after(&ctx, &material, &vertices, [220, 180, 90, 255], false);
        let packed = centre_after(&ctx, &material, &vertices, [220, 180, 90, 255], true);
        assert_eq!(packed, own, "blend {}", material.blend);
        assert_ne!(own, [GREY, GREY, GREY, 255], "the item drew");
    }
}

/// A weather plate's target: eight by six of Apple's 32-pixel tiles.
const PLATE_SIZE: (u32, u32) = (256, 192);
/// The mip bitmap's alpha at each level, 16x16 down to 1x1; rgb 0.
const LEVEL_ALPHA: [u8; 5] = [32, 80, 128, 176, 224];

fn plate_attachment(ctx: &gfx::GfxContext, format: wgpu::TextureFormat) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: PLATE_SIZE.0, height: PLATE_SIZE.1, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// A 16x16 bitmap whose every level is one flat texel ([`LEVEL_ALPHA`]):
/// what it samples depends on the mip alone, not on where.
fn levels_bitmap(ctx: &gfx::GfxContext) -> wgpu::TextureView {
    let mut data = Vec::new();
    for (level, a) in LEVEL_ALPHA.iter().enumerate() {
        let side = 16usize >> level;
        data.extend([0, 0, 0, *a].repeat(side * side));
    }
    let t = ctx.device.create_texture_with_data(
        &ctx.queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: 16, height: 16, depth_or_array_layers: 1 },
            mip_level_count: LEVEL_ALPHA.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &data,
    );
    t.create_view(&Default::default())
}

/// The scene's depth as target 3 over the plate's target: every pixel
/// the far plane's word (depth 1.0: `a`, `r` and `g` all 255).
fn far_words(ctx: &gfx::GfxContext) -> wgpu::TextureView {
    let (w, h) = PLATE_SIZE;
    let t = ctx.device.create_texture_with_data(
        &ctx.queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &[255, 255, 0, 255].repeat((w * h) as usize),
    );
    t.create_view(&Default::default())
}

/// A plate whose layers span `-size` to `size` over the sheet (layer 0
/// the levels bitmap, the others clear) drawn over grey on the whole
/// target as the ribbon stage draws it: each pixel's red. The scene is at
/// the far plane, past the plate's fade (near end 1 of 1024, full 8 units
/// on), and its fill is black, so a pixel is the grey under its cover.
fn plate_pixels(ctx: &gfx::GfxContext, size: f32, scroll: [f32; 2]) -> Vec<u8> {
    use native_render::ribbon_draw::{PLATE_BLEND, PLATE_STRIDE};
    let plate = frame_scene::effect::WeatherPlate {
        element: 0,
        player: 0,
        window: [0, 0, 640, 480],
        bitmaps: [1, 2, 3],
        layer_scale: [1.0; 3],
        scroll: [scroll; 3],
        extent: [1.0, 4.0],
        size: [size; 3],
        tint: [1.0; 3],
        fill: [0.0; 3],
        scale: 1024.0,
        limit: 0.0,
    };
    let placed = native_render::weather_scene::placed(&plate, 0.0625, 1024.0).expect("placed");
    let (colour, depth) = (plate_attachment(ctx, COLOR), plate_attachment(ctx, DEPTH));
    let (cv, dv) = (colour.create_view(&Default::default()), depth.create_view(&Default::default()));
    let draw = RibbonDraw::new(&ctx.device, COLOR, DEPTH, PLATE_BLEND, PLATE_STRIDE, true).unwrap();
    let init = |label, contents: &[u8], usage| {
        ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    let view = init("view", native_render::particle_set::view(&camera()).as_bytes(), wgpu::BufferUsages::UNIFORM);
    let viewport = [0.0, 0.0, PLATE_SIZE.0 as f32, PLATE_SIZE.1 as f32];
    let uniform = ribbon_draw::plate_uniform(&placed, viewport);
    let uniform = init("plate", bytemuck::cast_slice(&uniform), wgpu::BufferUsages::UNIFORM);
    let buffer = init("vertices", &placed.vertices, wgpu::BufferUsages::VERTEX);
    let (levels, clear) = (levels_bitmap(ctx), bitmap(ctx, [0, 0, 0, 0]));
    let material = EffectMaterial { bitmap: 1, image: 0, blend: PLATE_BLEND, flags: 0, map_flags: 0 };
    let sampler = ribbon_draw::sampler(&ctx.device, &material);
    let words = far_words(ctx);
    let group = draw.bind_plate(&ctx.device, &view, uniform.as_entire_buffer_binding(), [&levels, &clear, &clear], &sampler, &words);
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let grey = f64::from(GREY) / 255.0;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &cv,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: grey, g: grey, b: grey, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &dv,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let [x, y, w, h] = viewport;
        pass.set_viewport(x, y, w, h, 0.0, 1.0);
        draw.draw(&mut pass, &group, buffer.slice(..), 4);
    }
    ctx.queue.submit([encoder.finish()]);
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let pixels = gfx::readback::read_texture(ctx, &colour, wgpu::TextureAspect::All, 4, PLATE_SIZE);
    pixels.chunks_exact(4).map(|p| p[0]).collect()
}

/// Grey under a plate of level `level`'s alpha.
fn under_level(level: usize) -> u8 {
    (f32::from(GREY) * (1.0 - f32::from(LEVEL_ALPHA[level]) / 255.0)).round() as u8
}

/// A weather plate is affine, so every pixel of the sheet samples one mip
/// at any size of its coordinates. Delta Halo's plate (lab job 0024)
/// sampled another mip in 2-pixel stripes on Apple's 32-pixel tile grid
/// (each tile's first quad column and a diagonal from its corner) in one of
/// the strip's two triangles, and on the sheet's first quad row and column
/// in the other: the per-quad derivative of interpolated coordinates. A
/// pixel unlike the sheet's first is named with its place in its tile.
#[test]
fn a_weather_plate_samples_one_mip_over_the_whole_sheet() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter; skipped");
        return;
    };
    let (w, h) = PLATE_SIZE;
    for (size, scroll) in [
        (0.25, [0.0, 0.0]),
        (40.0, [0.25, 0.5]),
        (3.0e5, [6.1e-43, 1.5e-43]),
        (1.0e30, [0.0, 0.0]),
        (f32::MAX, [0.0, 0.0]),
    ] {
        let red = plate_pixels(&ctx, size, scroll);
        let first = red[0];
        let off: Vec<String> = (0..h)
            .flat_map(|y| (0..w).map(move |x| (x, y)))
            .filter(|&(x, y)| red[(y * w + x) as usize].abs_diff(first) > 1)
            .take(8)
            .map(|(x, y)| format!("({x},{y}) tile+({},{}) = {}", x % 32, y % 32, red[(y * w + x) as usize]))
            .collect();
        assert!(off.is_empty(), "size {size}: the sheet is {first} but {off:?}");
        assert_ne!(first, GREY, "size {size}: the plate drew");
    }
    // Magnified: level 0. A span past every level: the last.
    assert!(plate_pixels(&ctx, 0.25, [0.0; 2])[0].abs_diff(under_level(0)) <= 1);
    // A software rasteriser works the span out in a number too small for it.
    if ctx.adapter.get_info().device_type == wgpu::DeviceType::Cpu {
        return;
    }
    let far = plate_pixels(&ctx, f32::MAX, [0.0; 2])[0];
    assert!(far.abs_diff(under_level(4)) <= 1, "{far}, where the levels are {:?}", std::array::from_fn::<u8, 5, _>(under_level));
}
