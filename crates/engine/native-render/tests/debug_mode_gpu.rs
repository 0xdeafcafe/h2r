//! The view's debug modes on the native objects' pass, on a headless device
//! (skips without an adapter): `wireframe` over one triangle lights its
//! edges only, and `overdraw` of two stacked quads reads 2
//! (docs/apps/studio/inspect.md, "Views"; `native_render::debug_mode`).

use native_render::camera::RenderCamera;
use native_render::debug_mode::DebugMode;
use native_render::gpu::{DepthRule, Image, PassViewport};
use native_render::instances::ObjectInput;
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use native_render::model_gpu::GpuModels;

const SIZE: u32 = 64;

/// A square on node 1, in the plane y = 0, 4 wide, around the origin.
fn square() -> Model {
    build(
        vec![[-2.0, 0.0, -2.0], [2.0, 0.0, -2.0], [-2.0, 0.0, 2.0], [2.0, 0.0, 2.0]],
        vec![[0, 1, 2], [1, 3, 2]],
    )
}

/// One triangle (one index triple, so its corners are the triangle's).
fn triangle() -> Model {
    build(vec![[-3.0, 0.0, -3.0], [3.0, 0.0, -3.0], [-3.0, 0.0, 3.0]], vec![[0, 1, 2]])
}

fn build(positions: Vec<[f32; 3]>, triangles: Vec<[u16; 3]>) -> Model {
    let n = positions.len();
    Model::build(&ModelInput {
        inverse_binds: vec![NodeMatrix::IDENTITY; 2],
        sections: vec![ModelSectionInput {
            positions,
            uvs: vec![[0.5; 2]; n],
            normals: vec![[0.0, 1.0, 0.0]; n],
            node_indices: vec![[1, 0, 0, 0]; n],
            node_weights: vec![[1.0, 0.0, 0.0, 0.0]; n],
            node_map: vec![],
            parts: vec![ModelPartInput { material: 0, transparent: false, triangles }],
        }],
    })
}

/// A quarter turn about z (x goes to y, y to -x), at `position`.
fn turned(position: [f32; 3]) -> NodeMatrix {
    NodeMatrix {
        scale: 1.0,
        forward: [0.0, 1.0, 0.0],
        left: [-1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        position,
    }
}

fn camera() -> RenderCamera {
    RenderCamera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 60f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, SIZE as i16, SIZE as i16],
        near: 0.0625,
        far: 1024.0,
    }
}

fn read(ctx: &gfx::GfxContext, texture: &wgpu::Texture) -> Vec<u8> {
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(SIZE * SIZE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 4),
                rows_per_image: Some(SIZE),
            },
        },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    buffer.slice(..).get_mapped_range().unwrap().to_vec()
}

/// Objects of model `m` at each `x` along the view axis, drawn in `mode`
/// into a cleared target: its pixels.
fn draw_in_mode(ctx: &gfx::GfxContext, gpu: &mut GpuModels, m: u32, xs: &[f32], mode: DebugMode) -> Vec<u8> {
    let target = |format| {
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
    };
    let color = target(wgpu::TextureFormat::Rgba8Unorm);
    let depth = target(wgpu::TextureFormat::Depth32Float);
    let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &cv,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &dv,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    let poses: Vec<[NodeMatrix; 2]> = xs.iter().map(|&x| [NodeMatrix::IDENTITY, turned([x, 0.0, 0.0])]).collect();
    // A sphere around every object, so the cull keeps each.
    let objects: Vec<ObjectInput> = poses
        .iter()
        .map(|p| ObjectInput { model: m, nodes: p, sphere: ([10.0, 0.0, 0.0], 12.0), highlight: [0; 4] })
        .collect();
    gpu.debug_mode = Some(mode);
    let arena = gfx::ring::UploadPool::default().begin();
    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
    gpu.prepare(&ctx.device, &mut uploads, &camera(), DepthRule::D24, &objects);
    gpu.encode(
        &ctx.device,
        &mut enc,
        &cv,
        wgpu::TextureFormat::Rgba8Unorm,
        &dv,
        wgpu::TextureFormat::Depth32Float,
        PassViewport { x: 0.0, y: 0.0, width: SIZE as f32, height: SIZE as f32 },
    );
    arena.flush(&ctx.queue);
    ctx.queue.submit([enc.finish()]);
    read(ctx, &color)
}

fn base(_: u16) -> Option<Image> {
    Some(Image::solid([200, 100, 50, 255]))
}

/// `wireframe` over one triangle lights its edges only: pixels in the
/// edge colour exist, the interior is the dimmed frame, and the triangle
/// covers what it covers lit.
#[test]
fn wireframe_lights_a_triangles_edges_only() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    let m = gpu.add_model(&ctx.device, &ctx.queue, triangle(), &mut base);
    let px = draw_in_mode(&ctx, &mut gpu, m, &[10.0], DebugMode::Wireframe);
    let covered: Vec<&[u8]> = px.chunks(4).filter(|p| p[..3] != [0, 0, 0]).collect();
    assert!(!covered.is_empty(), "the triangle draws");
    let edges = covered.iter().filter(|p| p[0] >= 200 && p[1] >= 150 && p[2] < 120).count();
    let interior = covered.iter().filter(|p| p[0] <= 60).count();
    assert!(edges >= 10, "edge pixels: {edges}");
    assert!(interior >= 20, "dimmed interior pixels: {interior}");
    assert!(edges < covered.len() / 2, "edges only: {edges} of {} covered pixels", covered.len());
    let lit = draw_in_mode(&ctx, &mut gpu, m, &[10.0], DebugMode::Lit);
    let lit_covered = lit.chunks(4).filter(|p| p[..3] != [0, 0, 0]).count();
    assert!(lit_covered.abs_diff(covered.len()) <= covered.len() / 20, "the same coverage as lit");
}

/// The same triangle by the corners 0, 1 and 3, as in a mesh whose triangles
/// share vertices: two of them are the same by their index alone, which
/// filled the triangle. Where the GPU says a pixel's place in its triangle
/// the edges are the only thing lit here too.
#[test]
fn wireframe_lights_the_edges_only_where_triangles_share_vertices() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    if !ctx.device.features().contains(wgpu::Features::SHADER_BARYCENTRICS) {
        eprintln!("the GPU gives no place in a triangle; skipping");
        return;
    }
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    let shared = build(vec![[-3.0, 0.0, -3.0], [3.0, 0.0, -3.0], [0.0; 3], [-3.0, 0.0, 3.0]], vec![[0, 1, 3]]);
    let of = |gpu: &mut GpuModels, model| {
        let m = gpu.add_model(&ctx.device, &ctx.queue, model, &mut base);
        draw_in_mode(&ctx, gpu, m, &[10.0], DebugMode::Wireframe)
    };
    let alone = of(&mut gpu, triangle());
    assert!(alone.chunks(4).any(|p| p[0] >= 200), "it has edges");
    assert_eq!(of(&mut gpu, shared), alone);
}

/// `overdraw` of two stacked quads reads 2 where both cover, 1 where one
/// does, and nothing past them: the red channel is the count in steps of
/// 16.
#[test]
fn overdraw_of_two_stacked_quads_reads_two() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    let m = gpu.add_model(&ctx.device, &ctx.queue, square(), &mut base);
    let px = draw_in_mode(&ctx, &mut gpu, m, &[10.0, 12.0], DebugMode::Overdraw);
    let red = |x: u32, y: u32| px[((y * SIZE + x) * 4) as usize];
    assert_eq!(red(SIZE / 2, SIZE / 2), 32, "both quads cover the centre");
    assert_eq!(red(0, 0), 0, "the corner is clear");
    assert!(px.chunks(4).any(|p| p[0] == 16), "the nearer, larger quad alone reads 1");
    assert!(px.chunks(4).all(|p| p[0] <= 32), "no pixel reads past 2");
}
