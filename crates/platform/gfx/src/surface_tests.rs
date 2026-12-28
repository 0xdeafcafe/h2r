//! A shared surface over two processes, as the game and Studio use one: this
//! one writes it, and a second run of the test program opens it by its id,
//! draws it and reads it. Skipped with no GPU adapter that shares one
//! (`H2_REQUIRE_GPU` makes that a failure).

use crate::GfxContext;
use crate::surface::SharedSurface;

const SIZE: (u32, u32) = (5, 3);
/// The surface's id, for the second process.
const ID: &str = "H2_TEST_SHARED_SURFACE";

const SHADER: &str = "
@group(0) @binding(0) var shared_picture: texture_2d<f32>;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = array<vec2<f32>, 3>(vec2(-1.0, -1.0), vec2(3.0, -1.0), vec2(-1.0, 3.0));
    return vec4<f32>(p[i], 0.0, 1.0);
}
@fragment fn fs(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(shared_picture, vec2<i32>(p.xy), 0);
}";

fn pixels() -> Vec<u8> {
    (0..SIZE.0 * SIZE.1 * 4).map(|n| (n * 4) as u8).collect()
}

fn context() -> Option<GfxContext> {
    let ctx = GfxContext::headless().map_err(|e| e.to_string());
    let ctx = ctx.and_then(|ctx| SharedSurface::supported(&ctx.device).map(|()| ctx));
    match ctx {
        Ok(ctx) => Some(ctx),
        Err(why) => {
            assert!(std::env::var_os("H2_REQUIRE_GPU").is_none(), "H2_REQUIRE_GPU is set and no surface can be shared: {why}");
            eprintln!("skipped: {why}");
            None
        }
    }
}

fn whole() -> wgpu::Extent3d {
    wgpu::Extent3d { width: SIZE.0, height: SIZE.1, depth_or_array_layers: 1 }
}

#[test]
fn another_process_draws_and_reads_what_this_one_wrote() {
    let Some(ctx) = context() else { return };
    let made = SharedSurface::create(SIZE).unwrap();
    let texture = made.texture(&ctx.device, "shared, written", wgpu::TextureUsages::COPY_DST).unwrap();
    // Twice: the second write finds the texture as the first left it.
    for bytes in [vec![0x55; pixels().len()], pixels()] {
        ctx.queue.write_texture(
            texture.as_image_copy(),
            &bytes,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE.0 * 4), rows_per_image: Some(SIZE.1) },
            whole(),
        );
        ctx.queue.submit([]);
        let (tx, written) = std::sync::mpsc::channel();
        ctx.queue.on_submitted_work_done(move || {
            let _ = tx.send(());
        });
        crate::readback::wait_for_callback(&ctx.device, &written, None).unwrap();
        assert_eq!(made.read_rgba().unwrap(), bytes);
    }
    let reader = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["surface_tests::the_other_process", "--exact", "--nocapture"])
        .env(ID, made.id().to_string())
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&reader.stdout), String::from_utf8_lossy(&reader.stderr));
    assert!(reader.status.success() && said.contains("1 passed"), "{said}");
    drop(texture);
}

/// The reader's half: nothing on its own.
#[test]
fn the_other_process() {
    let Ok(id) = std::env::var(ID) else { return };
    let ctx = context().expect("the writer has a device that shares surfaces");
    let id: u32 = id.parse().unwrap();
    let opened = SharedSurface::lookup(id, SIZE).unwrap();
    let texture = opened.texture(&ctx.device, "shared, read", wgpu::TextureUsages::TEXTURE_BINDING).unwrap();
    assert_eq!(opened.read_rgba().unwrap(), pixels(), "read on the CPU");
    // Twice: the second draw finds the texture as the first left it.
    for _ in 0..2 {
        assert_eq!(drawn(&ctx, &texture), pixels(), "drawn as a texture");
    }
    // A size it does not have, and one nobody made.
    let wrong = |id, size| {
        SharedSurface::lookup(id, size).and_then(|s| s.texture(&ctx.device, "shared, refused", wgpu::TextureUsages::TEXTURE_BINDING))
    };
    assert!(wrong(id, (SIZE.1, SIZE.0)).is_err());
    assert!(wrong(u32::MAX, SIZE).is_err());
}

/// `from` drawn over a target of its own size, and that read back.
fn drawn(ctx: &GfxContext, from: &wgpu::Texture) -> Vec<u8> {
    let module = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor { label: None, source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shared surface draw"),
        layout: None,
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&from.create_view(&Default::default())),
        }],
    });
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("shared surface target"),
        size: whole(),
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.draw(0..3, 0..1);
    }
    ctx.queue.submit([encoder.finish()]);
    crate::readback::read_texture(ctx, &target, wgpu::TextureAspect::All, 4, SIZE)
}
