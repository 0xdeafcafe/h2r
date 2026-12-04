//! A draw that peeks a target (docs/rewrites/native-render/stereo-single-pass.md,
//! "Texture peeks"): the fragment reads a `texture_2d_array` at layer
//! `xps_eye`, as `shaders::psh::PixelOptions::layered` makes a program do.
//! The multiview pass reads the two-layer copy of both eyes' scene colour
//! (`frame_graph::stereo_run::peek_layers`); each eye drawn alone reads a
//! one-layer array view of its own picture (`Target::layers`), layer 0.

use super::*;
use wgpu::util::DeviceExt;

/// The triangle of [`shader`], its fragment colour the peeked texel at the
/// corner-interpolated uv.
fn peek_shader() -> String {
    eye_views_wgsl(0, 0)
        + r#"
struct Out {
    @builtin(position) pos: vec4f,
    @location(0) uv: vec2f,
}
var<private> xps_eye: u32 = 0u;
@group(1) @binding(0) var peeked: texture_2d_array<f32>;
@group(1) @binding(1) var peeked_samp: sampler;
fn body(eye: u32, vi: u32) -> Out {
    var corners = array<vec2f, 3>(vec2f(-0.4, -0.6), vec2f(0.4, -0.6), vec2f(0.0, 0.6));
    let p = vec4f(corners[vi], 0.0, 1.0);
    var out: Out;
    out.pos = vec4f(dot(eye_row(eye, 0u), p), dot(eye_row(eye, 1u), p), dot(eye_row(eye, 2u), p), dot(eye_row(eye, 3u), p));
    out.uv = vec2f(corners[vi].x + 0.5, 0.5 - corners[vi].y * 0.5);
    return out;
}
@vertex fn vs_stereo(@builtin(view_index) view: u32, @builtin(vertex_index) vi: u32) -> Out {
    return body(view, vi);
}
@vertex fn vs_mono(@builtin(vertex_index) vi: u32) -> Out {
    return body(mono_eye(), vi);
}
fn peek(in: Out) -> vec4f {
    return textureSampleLevel(peeked, peeked_samp, in.uv, xps_eye, 0.0);
}
@fragment fn fs_stereo(in: Out, @builtin(view_index) view: u32) -> @location(0) vec4f {
    xps_eye = view;
    return peek(in);
}
@fragment fn fs_mono(in: Out) -> @location(0) vec4f {
    return peek(in);
}
"#
}

/// A scene colour per eye: texel `(x, y)` is `(8x, 8y, eye * 255, 255)`, so
/// the eyes' pictures differ in blue and every texel is its own.
fn scene_colour(ctx: &gfx::GfxContext, eye: u32) -> wgpu::Texture {
    let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("peeked scene colour"),
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let mut texels = Vec::new();
    for y in 0..SIZE {
        for x in 0..SIZE {
            texels.extend([(x * 8) as u8, (y * 8) as u8, (eye * 255) as u8, 255]);
        }
    }
    ctx.queue.write_texture(
        texture.as_image_copy(),
        &texels,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: Some(SIZE) },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
    texture
}

fn entry(binding: u32, visibility: wgpu::ShaderStages, ty: wgpu::BindingType) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry { binding, visibility, ty, count: None }
}

/// Draws the peeking triangle: multiview into `target` (both layers) when
/// `eye` is `None`, else eye `eye`'s mono pipeline into the one-layer
/// `target`, with `peeked` bound as the `D2Array` view.
fn draw_peek(ctx: &gfx::GfxContext, eye: Option<u32>, peeked: &wgpu::TextureView, target: &wgpu::TextureView) {
    let device = &ctx.device;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("stereo peek test"),
        source: wgpu::ShaderSource::Wgsl(peek_shader().into()),
    });
    let eyes_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[entry(
            0,
            wgpu::ShaderStages::VERTEX,
            wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        )],
    });
    let peek_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            entry(
                0,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
            ),
            entry(1, wgpu::ShaderStages::FRAGMENT, wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering)),
        ],
    });
    let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("eye views"),
        contents: eyes().as_bytes(),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let eyes_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &eyes_layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
    let peek_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &peek_layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(peeked) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
        ],
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&eyes_layout), Some(&peek_layout)],
        immediate_size: 0,
    });
    let constants = eye.map(|e| [("STEREO_EYE", f64::from(e))]);
    let constants: &[(&str, f64)] = constants.as_ref().map_or(&[], |c| c.as_slice());
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some(if eye.is_some() { "vs_mono" } else { "vs_stereo" }),
            compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(if eye.is_some() { "fs_mono" } else { "fs_stereo" }),
            compilation_options: Default::default(),
            targets: &[Some(COLOR.into())],
        }),
        multiview_mask: eye.is_none().then_some(MULTIVIEW_MASK),
        cache: None,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: eye.is_none().then_some(MULTIVIEW_MASK),
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &eyes_group, &[]);
        pass.set_bind_group(1, &peek_group, &[]);
        pass.draw(0..3, 0..1);
    }
    ctx.queue.submit([encoder.finish()]);
}

/// A draw that peeks the scene colour, drawn for both eyes by one multiview
/// pass reading the two-layer copy of the eyes' pictures, equals each eye
/// drawn alone reading its own picture: the layered stage takes the layer
/// by `view_index`.
#[test]
fn a_peeking_draw_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    let scenes = [0, 1].map(|eye| scene_colour(&ctx, eye));

    // The frame graph's copy: each eye's picture into its layer.
    let peeked = Layered::new(&ctx.device, "stereo peek", (SIZE, SIZE), COLOR);
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    for (eye, scene) in scenes.iter().enumerate() {
        encoder.copy_texture_to_texture(
            scene.as_image_copy(),
            peeked.layer_copy(eye as u32),
            wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        );
    }
    ctx.queue.submit([encoder.finish()]);

    let target = Layered::new(&ctx.device, "stereo peek target", (SIZE, SIZE), COLOR);
    draw_peek(&ctx, None, &peeked.array, &target.array);
    let stereo = [read_layer(&ctx, &target, 0), read_layer(&ctx, &target, 1)];

    for eye in 0..2u32 {
        // The eye's own one-layer array view, as `Target::layers`.
        let own = scenes[eye as usize].create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let out = single(&ctx);
        draw_peek(&ctx, Some(eye), &own, &out.create_view(&Default::default()));
        let mono = read(&ctx, &out);
        assert!(stereo[eye as usize] == mono, "eye {eye}: the stereo layer differs from the eye drawn alone");
    }
    // The eyes' pictures differ in blue: the layer is picked, not shared.
    let (left_x, right_x, y) = (SIZE / 4, 3 * SIZE / 4, SIZE / 2);
    assert_eq!(pixel(&stereo[0], left_x, y)[2], 0, "left eye reads its own layer");
    assert_eq!(pixel(&stereo[1], right_x, y)[2], 255, "right eye reads its own layer");
}
