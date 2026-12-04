//! Synthetic only: single-pass stereo (`native_render::stereo::single_pass`)
//! on the headless target. One multiview pass on a two-layer target
//! against each eye drawn alone by a pipeline of the same module.
#![cfg(feature = "gpu")]
use native_render::program::VIEW_CONSTANTS;
use native_render::stereo::single_pass::{EyeViews, Layered, MULTIVIEW_MASK, eye_views_wgsl, multiview};

const SIZE: u32 = 32;
const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// A triangle through eye `eye`'s rows: registers 0 to 3 the clip rows, 4
/// the colour. Every entry point reads its camera through `eye_row`.
fn shader() -> String {
    eye_views_wgsl(0, 0)
        + r#"
struct Out {
    @builtin(position) pos: vec4f,
    @location(0) colour: vec4f,
}
fn body(eye: u32, vi: u32) -> Out {
    var corners = array<vec2f, 3>(vec2f(-0.4, -0.6), vec2f(0.4, -0.6), vec2f(0.0, 0.6));
    let p = vec4f(corners[vi], 0.0, 1.0);
    var out: Out;
    out.pos = vec4f(dot(eye_row(eye, 0u), p), dot(eye_row(eye, 1u), p), dot(eye_row(eye, 2u), p), dot(eye_row(eye, 3u), p));
    out.colour = eye_row(eye, 4u);
    return out;
}
@vertex fn vs_stereo(@builtin(view_index) view: u32, @builtin(vertex_index) vi: u32) -> Out {
    return body(view, vi);
}
@vertex fn vs_mono(@builtin(vertex_index) vi: u32) -> Out {
    return body(mono_eye(), vi);
}
@fragment fn fs(in: Out) -> @location(0) vec4f {
    return in.colour;
}
"#
}

/// Each eye's rows: the triangle moved half a unit left for the left eye
/// and right for the right, red on the left and green on the right.
fn eyes() -> EyeViews {
    let eye = |shift: f32, colour: [f32; 4]| {
        let mut rows = [[0.0f32; 4]; VIEW_CONSTANTS];
        rows[0] = [1.0, 0.0, 0.0, shift];
        rows[1] = [0.0, 1.0, 0.0, 0.0];
        rows[2] = [0.0, 0.0, 1.0, 0.5];
        rows[3] = [0.0, 0.0, 0.0, 1.0];
        rows[4] = colour;
        rows
    };
    EyeViews([eye(-0.5, [1.0, 0.0, 0.0, 1.0]), eye(0.5, [0.0, 1.0, 0.0, 1.0])])
}

struct Rig {
    module: wgpu::ShaderModule,
    layout: wgpu::PipelineLayout,
    group: wgpu::BindGroup,
}

fn rig(ctx: &gfx::GfxContext) -> Rig {
    use wgpu::util::DeviceExt;
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("stereo test"),
        source: wgpu::ShaderSource::Wgsl(shader().into()),
    });
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("eye views"),
        contents: eyes().as_bytes(),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &bgl,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&bgl)],
        immediate_size: 0,
    });
    Rig { module, layout, group }
}

/// The pipeline: multiview through `vs_stereo`, or one eye's through
/// `vs_mono` with `STEREO_EYE` set.
fn pipeline(ctx: &gfx::GfxContext, rig: &Rig, eye: Option<u32>) -> wgpu::RenderPipeline {
    let constants = eye.map(|e| [("STEREO_EYE", f64::from(e))]);
    let constants: &[(&str, f64)] = constants.as_ref().map_or(&[], |c| c.as_slice());
    ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&rig.layout),
        vertex: wgpu::VertexState {
            module: &rig.module,
            entry_point: Some(if eye.is_some() { "vs_mono" } else { "vs_stereo" }),
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &rig.module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(COLOR.into())],
        }),
        multiview_mask: eye.is_none().then_some(MULTIVIEW_MASK),
        cache: None,
    })
}

fn draw(ctx: &gfx::GfxContext, rig: &Rig, pipeline: &wgpu::RenderPipeline, view: &wgpu::TextureView, stereo: bool) {
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: stereo.then_some(MULTIVIEW_MASK),
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &rig.group, &[]);
        pass.draw(0..3, 0..1);
    }
    ctx.queue.submit([encoder.finish()]);
}

fn single(ctx: &gfx::GfxContext) -> wgpu::Texture {
    ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn read(ctx: &gfx::GfxContext, texture: &wgpu::Texture) -> Vec<u8> {
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    gfx::readback::read_texture(ctx, texture, wgpu::TextureAspect::All, 4, (SIZE, SIZE))
}

/// Layer `eye` of `layered`, copied out and read.
fn read_layer(ctx: &gfx::GfxContext, layered: &Layered, eye: u32) -> Vec<u8> {
    let out = single(ctx);
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_texture(
        layered.layer_copy(eye),
        out.as_image_copy(),
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
    ctx.queue.submit([encoder.finish()]);
    read(ctx, &out)
}

fn pixel(rgba: &[u8], x: u32, y: u32) -> [u8; 4] {
    let at = ((y * SIZE + x) * 4) as usize;
    rgba[at..at + 4].try_into().unwrap()
}

/// The stereo pass and two mono draws of the same module and rows.
fn stereo_and_mono(ctx: &gfx::GfxContext) -> ([Vec<u8>; 2], [Vec<u8>; 2]) {
    let rig = rig(ctx);
    let layered = Layered::new(&ctx.device, "stereo test", (SIZE, SIZE), COLOR);
    draw(ctx, &rig, &pipeline(ctx, &rig, None), &layered.array, true);
    let stereo = [read_layer(ctx, &layered, 0), read_layer(ctx, &layered, 1)];
    let mono = [0, 1].map(|eye| {
        let target = single(ctx);
        let view = target.create_view(&Default::default());
        draw(ctx, &rig, &pipeline(ctx, &rig, Some(eye)), &view, false);
        read(ctx, &target)
    });
    (stereo, mono)
}

fn context() -> Option<gfx::GfxContext> {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no GPU adapter; skipped");
        return None;
    };
    if !multiview(&ctx.device) {
        eprintln!("the adapter draws no two-view pass; skipped");
        return None;
    }
    Some(ctx)
}

/// Each layer of the multiview pass is drawn with its own eye's camera
/// and colour: the left eye's triangle left of centre in red, the right
/// eye's right of centre in green.
#[test]
fn each_layer_draws_with_the_camera_its_view_index_picks() {
    let Some(ctx) = context() else { return };
    let (stereo, _) = stereo_and_mono(&ctx);
    // Clip x -0.5 and +0.5 are texels 8 and 24; the triangle's middle
    // row is y 16.
    let (left_x, right_x, y) = (SIZE / 4, 3 * SIZE / 4, SIZE / 2);
    assert_eq!(pixel(&stereo[0], left_x, y), [255, 0, 0, 255], "left layer: the left eye's triangle, red");
    assert_eq!(pixel(&stereo[0], right_x, y), [0, 0, 0, 255], "left layer: nothing where the right eye's is");
    assert_eq!(pixel(&stereo[1], right_x, y), [0, 255, 0, 255], "right layer: the right eye's triangle, green");
    assert_eq!(pixel(&stereo[1], left_x, y), [0, 0, 0, 255], "right layer: nothing where the left eye's is");
}

/// The one pass draws what two mono draws of the eyes do, texel for texel.
#[test]
fn the_stereo_pass_equals_two_mono_eye_draws() {
    let Some(ctx) = context() else { return };
    let (stereo, mono) = stereo_and_mono(&ctx);
    for eye in 0..2 {
        assert!(stereo[eye] == mono[eye], "eye {eye}: the stereo layer differs from the eye drawn alone");
    }
}
