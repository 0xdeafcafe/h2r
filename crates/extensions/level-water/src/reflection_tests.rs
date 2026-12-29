//! Render an authored lake through the Halo 1/2 lighting adapter. Changing
//! only the mirror texels must change the water, except in Retail mode.
use crate::{h2, surfaces};
use gfx::external::{ExternalAttachments, Lighting, ReflectionCopies, TargetCopy};
use level_packs::water_authored as authored;
use level_packs::water_pack::Pack;
use native_render::{camera::RenderCamera, frame_graph::reflections, program::ViewInputs, water::{self, Mode}};
use shaders::psh::ssr::{Lakes, March};
use wgpu::{TextureFormat as Format, TextureUsages as Usage, util::DeviceExt};

#[test]
fn halo3_water_on_a_dry_level_reads_the_lake_mirror_on_the_gpu() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let (device, queue) = (&ctx.device, &ctx.queue);
    let (mut doc, id) = authored::Doc::default().add(None, [-12., 0., 12., 20.], 0., "plain").unwrap();
    doc.styles.insert(format!("placed:{id}"), "halo3".into());
    let mut pack = Pack::default();
    let (done, _, extra) = surfaces::apply(&mut pack, &doc, &h2::plain_look, None);
    assert_eq!(done.added, 1);
    let built = h2::Built {
        pack,
        textures: level_packs::texture_pack::Pack { textures: extra, ..Default::default() },
        parts: Default::default(),
        dropped: 0,
        lights: Vec::new(),
        sea: None,
    };
    let lake = h2::new(device, queue, &built, &|_| None).unwrap();
    assert_eq!(lake.planes().len(), 1);
    let camera = RenderCamera {
        position: [0., -2., 1.], forward: [0., 1., -0.18], up: [0., 0., 1.],
        fov: 1.1, projection_xy: None, viewport: [0, 0, 64, 64], near: 0.1, far: 100.,
    };
    let size = (64, 64);
    let view = ViewInputs::from_camera(&camera, size).with_game_view_block(&camera);
    lake.retessellate(device, camera.position);
    // Force a screen-space miss so both paths must reach the mirror.
    let rows = reflections::view_of(&camera, [0., 0., 64., 64.], March { steps: 0, ..Default::default() })
        .to_bytes_with(&Lakes { count: 1, eye_z: camera.position[2], ..Default::default() });
    let texture = |format, layers| device.create_texture(&wgpu::TextureDescriptor {
        label: None, size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: layers },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format, usage: Usage::RENDER_ATTACHMENT | Usage::COPY_SRC | Usage::TEXTURE_BINDING | Usage::COPY_DST,
        view_formats: &[],
    });
    let color_format = Format::Rgba8Unorm;
    let depth_format = Format::Depth32Float;
    let colour_texture = texture(color_format, 1);
    let depth_texture = texture(depth_format, 1);
    let mirror = texture(color_format, 1);
    let targets = ExternalAttachments {
        uploads: gfx::ring::UploadPool::default().begin(),
        device: device.clone(), queue: queue.clone(), size, color_format, depth_format,
        color: texture(color_format, 1).create_view(&Default::default()),
        depth: texture(depth_format, 1).create_view(&Default::default()),
        sampled: vec![], slots: vec![], stages: Default::default(), single_display: true,
        lighting: Lighting::Dynamic, sharp_shadows: false, full_reflections: false, copy: TargetCopy::Display, window: None,
        reflections: Some(ReflectionCopies {
            colour: colour_texture.create_view(&Default::default()), depth: depth_texture.create_view(&Default::default()),
            colour_texture, depth_texture,
            mirrors: std::array::from_fn(|_| mirror.create_view(&Default::default())),
            probe: texture(color_format, 6).create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default()
            }),
            view: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents: &rows, usage: wgpu::BufferUsages::UNIFORM }),
        }),
    };
    let draw = |mode, red: u8| {
        queue.write_texture(mirror.as_image_copy(), &[red, 0, 0, 255].repeat(64 * 64),
            wgpu::TexelCopyBufferLayout { bytes_per_row: Some(256), ..Default::default() }, mirror.size());
        let frame = native_render::family::frame_bytes(&view).into_iter().flat_map(f32::to_ne_bytes).collect();
        let blocks = lake.looks().map(|(l, curves)| water::look_block(l, 0., h2::EXPOSURE, mode, camera.position, curves)).collect();
        let (_, commands) = lake.encode(&targets, frame, vec![], blocks, water::ripple::Eye::of(&view.constants), &|_| true).unwrap();
        let mut encoder = device.create_command_encoder(&Default::default());
        drop(encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &targets.color, depth_slice: None, resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth, stencil_ops: None,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.), store: wgpu::StoreOp::Store }),
            }),
            ..Default::default()
        }));
        commands(&mut encoder);
        queue.submit([encoder.finish()]);
        gfx::readback::read_texture(&ctx, targets.color.texture(), wgpu::TextureAspect::All, 4, size)
    };
    for mode in [Mode::Planar, Mode::Full, Mode::Retail] {
        let (black, red) = (draw(mode, 0), draw(mode, 220));
        let changed = black.chunks_exact(4).zip(red.chunks_exact(4)).filter(|(a, b)| b[0].saturating_sub(a[0]) > 10).count();
        if mode == Mode::Retail {
            assert_eq!(black, red);
        } else {
            assert!(changed > 256, "{mode:?}: only {changed} pixels reflected the red mirror");
        }
    }
}
