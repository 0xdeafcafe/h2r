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
    let (colour, depth) = (attachment(ctx, COLOR), attachment(ctx, DEPTH));
    let (cv, dv) = (colour.create_view(&Default::default()), depth.create_view(&Default::default()));
    let draw = RibbonDraw::new(&ctx.device, COLOR, DEPTH, material.blend, RIBBON_STRIDE, true).unwrap();
    let init = |label, contents: &[u8], usage| {
        ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    let view = init("view", native_render::particle_set::view(&camera()).as_bytes(), wgpu::BufferUsages::UNIFORM);
    let uniform = init("draw", bytemuck::bytes_of(&ribbon_draw::draw_uniform(material, None)), wgpu::BufferUsages::UNIFORM);
    let buffer = init("vertices", vertices, wgpu::BufferUsages::VERTEX);
    let texture = bitmap(ctx, texel);
    let sampler = ribbon_draw::sampler(&ctx.device, material);
    let group = draw.bind(&ctx.device, &view, &uniform, &texture, &sampler);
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
        draw.draw(&mut pass, &group, &buffer, (vertices.len() / RIBBON_STRIDE as usize) as u32);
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
