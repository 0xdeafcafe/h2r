//! The native objects' pass on a headless device (skips without an
//! adapter): an invented two-node model whose square hangs on a turned
//! node, posed by node matrices as the game would hand them over, drawn
//! into an offscreen target. The square lands where the node puts it, lit
//! by its skinned normal, at the game's W depth; an object behind the
//! camera is culled, and one whose node count disagrees is not drawn.

use native_render::camera::{D24_SCALE, RenderCamera, w_depth};
use native_render::gpu::{DepthRule, Image, PassViewport};
use native_render::instances::ObjectInput;
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use native_render::model_gpu::{GpuModels, Lighting};

const SIZE: u32 = 64;

/// Node 1's square: in rest space the plane y = 0, facing +y, 4 wide,
/// around the origin.
fn model() -> Model {
    Model::build(&ModelInput {
        inverse_binds: vec![NodeMatrix::IDENTITY; 2],
        sections: vec![ModelSectionInput {
            positions: vec![[-2.0, 0.0, -2.0], [2.0, 0.0, -2.0], [-2.0, 0.0, 2.0], [2.0, 0.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            node_indices: vec![[1, 0, 0, 0]; 4],
            node_weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            node_map: vec![],
            parts: vec![ModelPartInput {
                material: 0,
                transparent: false,
                triangles: vec![[0, 1, 2], [1, 3, 2]],
            }],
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

fn read(ctx: &gfx::GfxContext, texture: &wgpu::Texture, aspect: wgpu::TextureAspect) -> Vec<u8> {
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
            aspect,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(SIZE * 4),
                rows_per_image: Some(SIZE),
            },
        },
        wgpu::Extent3d {
            width: SIZE,
            height: SIZE,
            depth_or_array_layers: 1,
        },
    );
    ctx.queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    buffer.slice(..).get_mapped_range().unwrap().to_vec()
}

#[test]
fn a_posed_object_draws_skinned_and_lit_with_the_games_w_depth() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    // Half ambient, half from straight behind the camera: a square facing
    // the camera is lit 1.0, one facing away 0.5.
    gpu.lighting = Lighting {
        ambient: [0.5; 3],
        direction: [-1.0, 0.0, 0.0],
        diffuse: 0.5,
    };
    let m = gpu.add_model(&ctx.device, &ctx.queue, model(), &mut |_| Some(Image::solid([200, 100, 50, 255])));
    let target = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d {
                width: SIZE,
                height: SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let color = target(wgpu::TextureFormat::Rgba8Unorm, usage);
    let depth = target(wgpu::TextureFormat::Depth32Float, usage);
    let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &cv,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations {
                load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                store: wgpu::StoreOp::Store,
            },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &dv,
            depth_ops: Some(wgpu::Operations {
                load: wgpu::LoadOp::Clear(1.0),
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    // Node 0 somewhere irrelevant; node 1 turned and 10 ahead: the square
    // stands in the plane x = 10 facing -x, towards the camera.
    let posed = [NodeMatrix { position: [50.0, 50.0, 50.0], ..NodeMatrix::IDENTITY }, turned([10.0, 0.0, 0.0])];
    let behind = [NodeMatrix::IDENTITY, turned([-10.0, 0.0, 0.0])];
    let one = [NodeMatrix::IDENTITY];
    let objects = [
        ObjectInput { model: m, nodes: &posed, sphere: ([10.0, 0.0, 0.0], 3.0), highlight: [0; 4] },
        ObjectInput { model: m, nodes: &behind, sphere: ([-10.0, 0.0, 0.0], 3.0), highlight: [0; 4] },
        ObjectInput { model: m, nodes: &one, sphere: ([10.0, 0.0, 0.0], 3.0), highlight: [0; 4] },
    ];
    let arena = gfx::ring::UploadPool::default().begin();
    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
    let f = gpu.prepare(&ctx.device, &mut uploads, &camera(), DepthRule::D24, &objects);
    assert_eq!((f.instances.len(), f.culled, f.mismatched, f.draws.len()), (1, 1, 1, 1));
    gpu.encode(
        &ctx.device,
        &mut enc,
        &cv,
        wgpu::TextureFormat::Rgba8Unorm,
        &dv,
        wgpu::TextureFormat::Depth32Float,
        PassViewport {
            x: 0.0,
            y: 0.0,
            width: SIZE as f32,
            height: SIZE as f32,
        },
    );
    arena.flush(&ctx.queue);
    ctx.queue.submit([enc.finish()]);

    let px = read(&ctx, &color, wgpu::TextureAspect::All);
    let at = |x: u32, y: u32| {
        let i = ((y * SIZE + x) * 4) as usize;
        [px[i], px[i + 1], px[i + 2], px[i + 3]]
    };
    let c = at(SIZE / 2, SIZE / 2);
    for (k, want) in [200i32, 100, 50].into_iter().enumerate() {
        assert!((i32::from(c[k]) - want).abs() <= 1, "centre {c:?}: the base map lit 1.0 by the turned normal");
    }
    assert_eq!(at(0, 0), [0, 0, 0, 255], "corner clear: the square is 0.35 of the half-width");

    let d = read(&ctx, &depth, wgpu::TextureAspect::DepthOnly);
    let i = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    let got = f32::from_le_bytes([d[i], d[i + 1], d[i + 2], d[i + 3]]);
    let want = w_depth(10.0, 1024.0, D24_SCALE);
    assert!((got - want).abs() <= 1.0 / D24_SCALE, "depth {got} want {want}");
}

/// `model()` with its square moved 6 along rest-space x (after node 1's
/// turn, 6 to the side of the camera's centre).
fn moved_model() -> Model {
    Model::build(&ModelInput {
        inverse_binds: vec![NodeMatrix::IDENTITY; 2],
        sections: vec![ModelSectionInput {
            positions: vec![[4.0, 0.0, -2.0], [8.0, 0.0, -2.0], [4.0, 0.0, 2.0], [8.0, 0.0, 2.0]],
            uvs: vec![[0.5; 2]; 4],
            normals: vec![[0.0, 1.0, 0.0]; 4],
            node_indices: vec![[1, 0, 0, 0]; 4],
            node_weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            node_map: vec![],
            parts: vec![ModelPartInput {
                material: 0,
                transparent: false,
                triangles: vec![[0, 1, 2], [1, 3, 2]],
            }],
        }],
    })
}

/// One posed object of model `m` drawn into a cleared target: its pixels.
fn draw_posed(ctx: &gfx::GfxContext, gpu: &mut GpuModels, m: u32) -> Vec<u8> {
    let (colour, _) = posed_targets(ctx, gpu, m);
    read(ctx, &colour, wgpu::TextureAspect::All)
}

fn posed_targets(ctx: &gfx::GfxContext, gpu: &mut GpuModels, m: u32) -> (wgpu::Texture, wgpu::Texture) {
    posed_with_mask(ctx, gpu, m, [0; 4])
}

fn posed_with_mask(ctx: &gfx::GfxContext, gpu: &mut GpuModels, m: u32, highlight: [u8; 4]) -> (wgpu::Texture, wgpu::Texture) {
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
    let posed = [NodeMatrix::IDENTITY, turned([10.0, 0.0, 0.0])];
    // A sphere around both squares, so the cull keeps either.
    let objects = [ObjectInput { model: m, nodes: &posed, sphere: ([10.0, 0.0, 0.0], 12.0), highlight }];
    let arena = gfx::ring::UploadPool::default().begin();
    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
    let f = gpu.prepare(&ctx.device, &mut uploads, &camera(), DepthRule::D24, &objects);
    assert_eq!(f.draws.len(), 1);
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
    (color, depth)
}

#[test]
fn shelter_mesh_leaves_depth_open_and_converges_to_opaque_at_distance() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    gpu.debug_mode = Some(native_render::debug_mode::DebugMode::Lit);
    gpu.lighting = Lighting { ambient: [1.0; 3], diffuse: 0.0, ..Lighting::DEFAULT };
    let mut sample = |channel: u8, span: f32| {
        let mut sheet = model();
        for v in &mut sheet.vertices {
            v.uv = [v.position[0], v.position[2]].map(|x| (x + 2.0) * span / 4.0);
        }
        // Offset the opposite skin by half a cell in both axes. If both
        // contribute, the second weave fills almost all the openings.
        sheet.vertices.extend_from_within(..);
        for v in &mut sheet.vertices[4..] {
            v.uv = v.uv.map(|x| x + 0.0125);
        }
        sheet.indices.extend([4, 6, 5, 5, 6, 7]);
        sheet.draws[0].index_count = 12;
        let m = gpu.add_model(&ctx.device, &ctx.queue, sheet, &mut |_| None);
        assert!(gpu.set_vertex_light(&ctx.device, m, &[[255, 255, channel, 255]; 8]));
        let (color, depth) = posed_targets(&ctx, &mut gpu, m);
        let rgba = read(&ctx, &color, wgpu::TextureAspect::All);
        let z = read(&ctx, &depth, wgpu::TextureAspect::DepthOnly);
        let mut count = 0;
        for (pixel, bytes) in rgba.chunks_exact(4).zip(z.chunks_exact(4)) {
            let covered = pixel[0] != 0;
            assert_eq!(covered, f32::from_le_bytes(bytes.try_into().unwrap()) < 1.0);
            if covered {
                assert!(pixel[1] > pixel[2] && pixel[1] < 180, "olive fabric {pixel:?}");
                count += 1;
            }
        }
        count
    };
    let canvas = sample(9, 0.04);
    let mesh = sample(10, 0.04);
    assert!(mesh > canvas / 4 && mesh < canvas * 4 / 5);
    assert_eq!(sample(10, 1.0), canvas);
}

#[test]
fn ground_variation_uses_each_triangles_first_vertex_and_leaves_depth_unchanged() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    gpu.debug_mode = Some(native_render::debug_mode::DebugMode::Lit);
    gpu.lighting = Lighting { ambient: [1.0; 3], diffuse: 0.0, ..Lighting::DEFAULT };
    // A freestanding rock uses its face UVs and vertex-light channel 11.
    // Only the heightfield uses the per-instance material mask.
    let mut hull = model();
    for v in &mut hull.vertices {
        v.uv = [v.position[0], -v.position[2]].map(|x| x / native_render::instance_models::UNITS_PER_REPEAT);
    }
    let m = gpu.add_model(&ctx.device, &ctx.queue, hull, &mut |_| {
        Some(Image::from_rgba(1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255], Vec::new()))
    });
    let mut sample = |channels: [u8; 4]| {
        let light = channels.map(|c| [255, 255, c, 255]);
        assert!(gpu.set_vertex_light(&ctx.device, m, &light));
        let (color, depth) = posed_targets(&ctx, &mut gpu, m);
        (read(&ctx, &color, wgpu::TextureAspect::All), read(&ctx, &depth, wgpu::TextureAspect::DepthOnly))
    };
    let plain = sample([0; 4]);
    let natural = sample([11; 4]);
    let mixed = sample([0, 11, 0, 0]);
    assert_eq!(plain.1, natural.1);
    assert_eq!(plain.1, mixed.1);
    // Vertices 2 and 3 never lead either triangle.
    assert_eq!(mixed, sample([0, 11, 11, 11]));
    let mut changed = [0; 2];
    for ((a, b), c) in plain.0.chunks_exact(4).zip(natural.0.chunks_exact(4)).zip(mixed.0.chunks_exact(4)) {
        if a != b {
            assert!(c == a || c == b);
            changed[usize::from(c == b)] += 1;
        }
    }
    assert!(changed.iter().all(|&count| count > 100), "{changed:?}");
}

#[test]
fn terrain_variation_and_bedding_follow_the_painted_layer_without_moving_depth() {
    let Ok(ctx) = gfx::GfxContext::headless() else { return };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    gpu.debug_mode = Some(native_render::debug_mode::DebugMode::Lit);
    gpu.lighting = Lighting { ambient: [1.0; 3], diffuse: 0.0, ..Lighting::DEFAULT };
    let frequency = 1.0 / native_render::instance_models::UNITS_PER_REPEAT;
    gpu.terrain_frequency = Some(frequency);
    // The posed wall faces -X. Project along Y, with mesh Z supplied
    // by the vertex shader. All four vertices carry layer zero only.
    let mut wall = model();
    for v in &mut wall.vertices {
        v.uv = [0.0, -v.position[0] * frequency];
    }
    let m = gpu.add_model(&ctx.device, &ctx.queue, wall, &mut |_| {
        Some(Image::from_rgba(2, 2, vec![
            255, 0, 0, 255, 0, 255, 0, 255,
            0, 0, 255, 255, 255, 255, 255, 255,
        ], Vec::new()))
    });
    let mut sample = |variation, bedding| {
        let (color, depth) = posed_with_mask(&ctx, &mut gpu, m, [variation, 0, bedding, 0]);
        (read(&ctx, &color, wgpu::TextureAspect::All), read(&ctx, &depth, wgpu::TextureAspect::DepthOnly))
    };
    let plain = sample(0, 0);
    // Bits for an unpainted layer must not leak into the active one.
    assert_eq!(plain, sample(2, 0x22));
    let varied = sample(1, 0);
    let rock = sample(1, 1);
    let cliff = sample(1, 16);
    for (a, b) in [(&plain, &varied), (&varied, &rock), (&varied, &cliff), (&rock, &cliff)] {
        assert_eq!(a.1, b.1);
        let changed = a.0.chunks_exact(4).zip(b.0.chunks_exact(4)).filter(|(x, y)| x != y).count();
        assert!(changed > 200, "only {changed} pixels changed");
    }
}

#[test]
fn submerged_sand_matches_the_painted_beach_at_the_shoal_join() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let frequency = 1.0 / native_render::instance_models::UNITS_PER_REPEAT;
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    gpu.lighting = Lighting { ambient: [1.0; 3], diffuse: 0.0, ..Lighting::DEFAULT };
    // At the real join both draws use world XY and sit 0.125 below
    // the water. Position this sample 0.5..2.5 in front of the camera.
    let mut beach = model();
    for v in &mut beach.vertices {
        let [x, _, z] = v.position;
        v.position = [x, 8.5 - z * 0.5, -0.125];
        v.normal = [0., 0., 1.];
        v.uv = [x * frequency, -v.position[1] * frequency];
    }
    let m = gpu.add_model(&ctx.device, &ctx.queue, beach, &mut |_| {
        Some(Image::from_rgba(2, 2, vec![
            180, 145, 114, 255, 115, 92, 83, 255,
            156, 138, 106, 255, 209, 195, 164, 255,
        ], Vec::new()))
    });
    gpu.terrain_frequency = Some(frequency);
    let sample = |gpu: &mut GpuModels, level| {
        let (target, _) = posed_with_mask(&ctx, gpu, m, [0x11, level, 0, 0]);
        read(&ctx, &target, wgpu::TextureAspect::All)
    };
    let dry = sample(&mut gpu, 0);
    let wet = sample(&mut gpu, 128);
    gpu.terrain_frequency = None;
    assert!(gpu.set_vertex_light(&ctx.device, m, &[[255, 255, 15, 255]; 4]));
    let shelf = draw_posed(&ctx, &mut gpu, m);
    let mut covered = 0;
    for ((a, b), c) in dry.chunks_exact(4).zip(wet.chunks_exact(4)).zip(shelf.chunks_exact(4)) {
        if a[0] != 0 {
            covered += 1;
            assert!(a[0] > b[0] + 25, "missing sand film: {a:?} {b:?}");
            assert!(b.iter().zip(c).all(|(&x, &y)| x.abs_diff(y) <= 1), "visible seam: {b:?} {c:?}");
        }
    }
    assert!(covered > 200, "only {covered} seabed samples");
}

#[test]
fn terrain_projects_by_height_on_a_cliff_and_regular_models_keep_their_uvs() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut gpu = GpuModels::new(&ctx.device, &ctx.queue);
    gpu.lighting = Lighting { ambient: [1.0; 3], diffuse: 0.0, ..Lighting::DEFAULT };
    // The posed square faces -X. Its authored UVs all land between
    // the two rows. A cliff spans a full repeat from z=-2 to z=2.
    let m = gpu.add_model(&ctx.device, &ctx.queue, model(), &mut |_| {
        Some(Image::from_rgba(1, 2, vec![255, 0, 0, 255, 0, 0, 255, 255], Vec::new()))
    });
    let contrast = |px: &[u8]| {
        let red = |y: u32| px[((y * SIZE + SIZE / 2) * 4) as usize];
        red(SIZE / 2 - 6).abs_diff(red(SIZE / 2 + 5))
    };
    assert_eq!(contrast(&draw_posed(&ctx, &mut gpu, m)), 0);
    gpu.terrain_frequency = Some(0.25);
    assert!(contrast(&draw_posed(&ctx, &mut gpu, m)) > 230);

    // The projected Z coordinate spans 256 texels in less than 64
    // pixels. Only the smaller level is green. The flat authored UV
    // channel has zero derivatives and would incorrectly select red.
    let cliff = Image::from_rgba(1, 256, [255, 0, 0, 255].repeat(256), vec![[0, 255, 0, 255].repeat(128)]);
    let m = gpu.add_model(&ctx.device, &ctx.queue, model(), &mut |_| Some(cliff.clone()));
    let centre = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    gpu.terrain_frequency = None;
    let authored = draw_posed(&ctx, &mut gpu, m);
    assert_eq!(authored[centre..centre + 3], [255, 0, 0]);
    gpu.terrain_frequency = Some(0.25);
    let rgba = draw_posed(&ctx, &mut gpu, m);
    assert_eq!(rgba[centre..centre + 3], [0, 255, 0]);
    // A replacement may reuse the material number for another image.
    assert!(gpu.replace_model(&ctx.device, &ctx.queue, m, model(), &mut |_| Some(Image::solid([0, 0, 255, 255]))));
    let rgba = draw_posed(&ctx, &mut gpu, m);
    assert_eq!(rgba[centre..centre + 3], [0, 0, 255]);
}

/// A live edit's model replaces the uploaded one under the same index
/// (docs/apps/studio/realtime-edits.md, "The native refresh"): the object draws
/// the new vertices, exactly as a model uploaded from them, and the old
/// square is gone.
#[test]
fn a_replaced_model_draws_its_new_vertices() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    fn base(_: u16) -> Option<Image> {
        Some(Image::solid([200, 100, 50, 255]))
    }
    let mut live = GpuModels::new(&ctx.device, &ctx.queue);
    let m = live.add_model(&ctx.device, &ctx.queue, model(), &mut base);
    let before = draw_posed(&ctx, &mut live, m);
    let centre = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    assert_ne!(before[centre..centre + 3], [0, 0, 0], "before: the square covers the centre");

    assert!(live.replace_model(&ctx.device, &ctx.queue, m, moved_model(), &mut base));
    assert!(!live.replace_model(&ctx.device, &ctx.queue, m + 1, moved_model(), &mut base), "no such model");
    assert_eq!(live.model_count(), 1);
    let after = draw_posed(&ctx, &mut live, m);
    assert_eq!(after[centre..centre + 4], [0, 0, 0, 255], "after: the centre is clear");
    assert!(after.chunks(4).any(|p| p[..3] != [0, 0, 0]), "the moved square draws");

    let mut loaded = GpuModels::new(&ctx.device, &ctx.queue);
    let n = loaded.add_model(&ctx.device, &ctx.queue, moved_model(), &mut base);
    assert!(after == draw_posed(&ctx, &mut loaded, n), "as a model uploaded from the edited bytes");
}
