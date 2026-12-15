//! Synthetic only: single-pass stereo (`native_render::stereo::single_pass`)
//! on the headless target. One multiview pass on a two-layer target
//! against each eye drawn alone by a pipeline of the same module.
#![cfg(feature = "gpu")]
use native_render::program::VIEW_CONSTANTS;
use native_render::stereo::single_pass::{EyeViews, Layered, MULTIVIEW_MASK, eye_views_wgsl, multiview};

#[path = "stereo_gpu/peek.rs"]
mod peek;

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

// A world draw and an object draw: the programs as the world's layer-3
// sections and the objects compile them (`program::stereo_scope`), each
// drawn for both eyes by its multiview pipeline (`PipelineKey::multiview`,
// `vs_stereo` reading the eye block) and against each eye drawn alone by
// its mono pipeline with the eye's view rows staged in `c[0..18]`, as the
// per-eye walk draws them.

const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
/// What the targets are cleared to: blue, which the default combiners
/// never write.
const CLEAR: wgpu::Color = wgpu::Color { r: 0.0, g: 0.0, b: 1.0, a: 1.0 };

/// A pass with no textures and the default combiners.
fn plain_look() -> native_render::look::PassLook {
    native_render::look::PassLook {
        pass: map::TagId(0xe000_0001),
        implementation: 0,
        vertex_shader: map::TagId(0xe000_0002),
        textures: [native_render::look::Stage::Empty; 4],
        stage_states: Vec::new(),
        pixel_shader: shaders::PixelShaderDef::default().to_bytes(),
        vertex_constants: Vec::new(),
        vertex_defaults: Vec::new(),
        per_draw_inputs: false,
    }
}

/// `dp4 oPos, v0, c[0..3]`: the view's rows place the vertex.
fn placing_program() -> Vec<u8> {
    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{MacOp, OutReg};
    let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask);
    program(&[row(0, 8), row(1, 4), row(2, 2), row(3, 1)])
}

/// Each eye's view registers: `c[0..3]` the rows into the guest's
/// 640x480 window, the triangle half the screen left for the left eye and
/// right for the right; the rest zero.
fn program_eyes() -> EyeViews {
    let eye = |shift: f32| {
        let mut rows = [[0.0f32; 4]; VIEW_CONSTANTS];
        rows[0] = [320.0, 0.0, 0.0, 320.0 + shift];
        rows[1] = [0.0, -240.0, 0.0, 240.0];
        rows[2] = [0.0, 0.0, 0.0, 0.5 * 16_777_215.0];
        rows[3] = [0.0, 0.0, 0.0, 1.0];
        rows
    };
    EyeViews([eye(-160.0), eye(160.0)])
}

/// `program` drawn for both eyes on a two-layer target, and for each eye
/// alone; each read back by layer.
fn program_stereo_and_mono(ctx: &gfx::GfxContext, program: &native_render::program::MaterialProgram) -> ([Vec<u8>; 2], [Vec<u8>; 2]) {
    drawn_stereo_and_mono(ctx, &program.wgsl, program.stereo_entry.as_deref(), &program.vertex, &program.pixel)
}

/// [`program_stereo_and_mono`] of a translated program's module and
/// uniform blocks, whichever pass compiled it.
fn drawn_stereo_and_mono(
    ctx: &gfx::GfxContext,
    wgsl: &str,
    stereo_entry: Option<&str>,
    vertex_block: &shaders::vsh::VertexUniforms,
    pixel_block: &shaders::psh::PixelUniforms,
) -> ([Vec<u8>; 2], [Vec<u8>; 2]) {
    drawn_stereo_and_mono_peeking(ctx, wgsl, stereo_entry, vertex_block, pixel_block, None)
}

/// What a program's stage 0 peeks, as the `D2Array` views its layout
/// declares: both eyes' pictures in one two-layer texture for the multiview
/// pass, each eye's own one-layer array for the eye drawn alone.
struct Peeked {
    stereo: wgpu::TextureView,
    mono: [wgpu::TextureView; 2],
}

/// [`drawn_stereo_and_mono`] for a program whose stage 0 is a layered peek
/// (`peeked`): its texture group is group 1, the stage's texture at binding
/// 0 and sampler at 1.
fn drawn_stereo_and_mono_peeking(
    ctx: &gfx::GfxContext,
    wgsl: &str,
    stereo_entry: Option<&str>,
    vertex_block: &shaders::vsh::VertexUniforms,
    pixel_block: &shaders::psh::PixelUniforms,
    peeked: Option<&Peeked>,
) -> ([Vec<u8>; 2], [Vec<u8>; 2]) {
    use native_render::stereo::single_pass::{eye_buffer, eye_layout_entry, program_source, write_eyes};
    use wgpu::util::DeviceExt;
    let device = &ctx.device;
    assert!(stereo_entry.is_some(), "compiled in a stereo scope, the program has its stereo entry");
    let source = program_source(device, wgsl, stereo_entry);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("stereo program test"),
        source: wgpu::ShaderSource::Wgsl(source.as_ref().into()),
    });
    let uniform = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
        ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
        count: None,
    };
    let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[uniform(0), uniform(1), eye_layout_entry()],
    });
    let textures_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
        ],
    });
    let layouts: Vec<Option<&wgpu::BindGroupLayout>> = if peeked.is_some() { vec![Some(&bgl), Some(&textures_bgl)] } else { vec![Some(&bgl)] };
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
    let textures = |view: &wgpu::TextureView| {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &textures_bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        })
    };
    let shader = gfx::pipeline::ShaderProgram { module, layout, vs_entry: "vs_main".into(), fs_entry: "fs_main".into() };
    let pipeline = |multiview: bool| {
        let key = gfx::pipeline::PipelineKey {
            shader: gfx::pipeline::ShaderId(1),
            vertex_buffers: vec![gfx::vertex::OwnedVertexBufferLayout {
                stride: 12,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: vec![wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }],
            }],
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            color_target: wgpu::ColorTargetState { format: COLOR, blend: None, write_mask: wgpu::ColorWrites::ALL },
            samples: 1,
            multiview,
        };
        gfx::pipeline::create_render_pipeline(device, &key, &shader, "stereo program test")
    };
    let positions: [f32; 9] = [-0.4, -0.6, 0.0, 0.4, -0.6, 0.0, 0.0, 0.6, 0.0];
    let vertices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&positions),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let eyes = program_eyes();
    write_eyes(device, &ctx.queue, &eyes);
    let pixel = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &pixel_block.to_bytes(),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let eye_block = eye_buffer(device);
    // The vertex block with eye `eye`'s rows in the view's registers, as
    // its walk stages them (the stereo pass stages the left eye's).
    let group = |eye: usize| {
        let mut vertex = vertex_block.clone();
        vertex.constants[..VIEW_CONSTANTS].copy_from_slice(&eyes.0[eye]);
        vertex.surface = [640.0, 480.0];
        vertex.z_max = 16_777_215.0;
        vertex.w_clip = None;
        vertex.shift = [0.0, 0.0];
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: None,
            contents: &vertex.to_bytes(),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: pixel.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: eye_block.as_entire_binding() },
            ],
        })
    };
    let draw = |pipeline: &wgpu::RenderPipeline,
                group: &wgpu::BindGroup,
                peek: Option<&wgpu::BindGroup>,
                colour: &wgpu::TextureView,
                depth: &wgpu::TextureView,
                stereo: bool| {
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: colour,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(CLEAR), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: depth,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: stereo.then_some(MULTIVIEW_MASK),
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            if let Some(peek) = peek {
                pass.set_bind_group(1, peek, &[]);
            }
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.draw(0..3, 0..1);
        }
        ctx.queue.submit([encoder.finish()]);
    };
    let colour = Layered::new(device, "stereo program colour", (SIZE, SIZE), COLOR);
    let depth = Layered::new(device, "stereo program depth", (SIZE, SIZE), DEPTH);
    let stereo_peek = peeked.map(|p| textures(&p.stereo));
    draw(&pipeline(true), &group(0), stereo_peek.as_ref(), &colour.array, &depth.array, true);
    let stereo = [read_layer(ctx, &colour, 0), read_layer(ctx, &colour, 1)];
    let mono_pipeline = pipeline(false);
    let mono = [0, 1].map(|eye| {
        let target = single(ctx);
        let depth = Layered::new(device, "mono program depth", (SIZE, SIZE), DEPTH);
        let peek = peeked.map(|p| textures(&p.mono[eye]));
        draw(&mono_pipeline, &group(eye), peek.as_ref(), &target.create_view(&Default::default()), &depth.layers[0], false);
        read(ctx, &target)
    });
    (stereo, mono)
}

/// Each eye's layer is texel for texel its mono draw, and the eyes differ
/// where the triangles stand: the left eye's left of centre, the right
/// eye's right.
fn assert_stereo_equals_mono(what: &str, (stereo, mono): ([Vec<u8>; 2], [Vec<u8>; 2])) {
    for eye in 0..2 {
        assert!(stereo[eye] == mono[eye], "{what}, eye {eye}: the stereo layer differs from the eye drawn alone");
    }
    let (left_x, right_x, y) = (SIZE / 4, 3 * SIZE / 4, SIZE / 2);
    let blue = [0, 0, 255, 255];
    assert_ne!(pixel(&stereo[0], left_x, y), blue, "{what}: the left eye's triangle is left of centre");
    assert_eq!(pixel(&stereo[0], right_x, y), blue, "{what}: nothing right of centre in the left eye");
    assert_ne!(pixel(&stereo[1], right_x, y), blue, "{what}: the right eye's triangle is right of centre");
    assert_eq!(pixel(&stereo[1], left_x, y), blue, "{what}: nothing left of centre in the right eye");
}

/// A world draw: the program as layer 3's sections compile it.
#[test]
fn a_world_draw_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    let program = {
        let _stereo = native_render::program::stereo_scope();
        native_render::program::compile(&plain_look(), &placing_program()).expect("the world program compiles")
    };
    assert_stereo_equals_mono("world", program_stereo_and_mono(&ctx, &program));
}

/// An object draw: the program as the objects compile it.
#[test]
fn an_object_draw_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    let program = {
        let _stereo = native_render::program::stereo_scope();
        native_render::object_program::compile_object(&plain_look(), &placing_program(), None, native_render::program::INPUT_MASK)
            .expect("the object program compiles")
    };
    assert_stereo_equals_mono("objects", program_stereo_and_mono(&ctx, &program));
}

/// A program compiled outside a stereo scope has no stereo entry and its
/// module reads no eye block: the per-eye walk's programs are as they were.
#[test]
fn a_program_outside_a_stereo_scope_is_mono() {
    let program = native_render::program::compile(&plain_look(), &placing_program()).expect("compiles");
    assert!(program.stereo_entry.is_none());
    assert!(!program.wgsl.contains("eye_views"));
    let stereo = {
        let _stereo = native_render::program::stereo_scope();
        native_render::program::compile(&plain_look(), &placing_program()).expect("compiles")
    };
    assert!(!stereo.wgsl.contains("eye_views"), "the mono text never names the eye block");
    assert!(stereo.stereo_entry.as_deref().is_some_and(|e| e.contains("fn vs_stereo(") && e.contains("eye_views")));
    // The fragment reads its eye too (the sun's block): `fs_main` is the
    // thin entry over `xps_fragment`, `fs_stereo` the multiview one.
    assert!(stereo.wgsl.contains("fn xps_fragment(") && stereo.wgsl.contains("fn fs_main("));
    assert!(stereo.stereo_entry.as_deref().is_some_and(|e| e.contains("fn fs_stereo(") && e.contains("@builtin(view_index)")));
    assert!(!program.wgsl.contains("xps_fragment"), "a mono program's fragment is as it was");
}

/// A light pass at layer 12 with no textures and the default combiners.
fn plain_light() -> native_render::light_look::LightLook {
    use native_render::light_look::{LightLook, LightStage};
    LightLook {
        layer: 12,
        pass: map::TagId(0xe000_0001),
        implementation: 1,
        vertex_shader: map::TagId(0xe000_0002),
        textures: [LightStage::Empty; 4],
        stage_states: Vec::new(),
        pixel_shader: shaders::psh::PixelShaderDef {
            final_inputs_abcd: shaders::psh::bits::REG_V0 as u32,
            final_inputs_efg: ((shaders::psh::bits::REG_V0 | shaders::psh::bits::CHAN_ALPHA) as u32) << 8,
            ..Default::default()
        }
        .to_bytes(),
        vertex_constants: Vec::new(),
        vertex_defaults: Vec::new(),
        vector_bindings: Vec::new(),
        state: native_render::base_look::state(),
        inherits_cull: false,
        copies_target: false,
        fog: Default::default(),
    }
}

/// A light draw (`RunPass`, docs/engine/native-render/stereo-single-pass.md):
/// the pass as `light_look::compile_light` translates it, which compiles
/// in a stereo scope, drawn for both eyes by its multiview pipeline and
/// against each eye drawn alone, as the light passes' draws are.
#[test]
fn a_light_draw_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    let program = native_render::light_look::compile_light(&plain_light(), &placing_program()).expect("the light pass compiles");
    assert!(
        program.stereo_entry.as_deref().is_some_and(|e| e.contains("fn vs_stereo(") && e.contains("fn fs_stereo(")),
        "a light pass compiled for the run has both stereo entries"
    );
    assert!(!program.wgsl.contains("eye_views"), "the mono text never names the eye block");
    assert_stereo_equals_mono("lights", drawn_stereo_and_mono(&ctx, &program.wgsl, program.stereo_entry.as_deref(), &program.vertex, &program.pixel));
}

// A Dynamic-lit world draw (docs/engine/native-render/lighting/dynamic-lighting.md):
// the fragment's lit fraction of the sun (`shaders::psh::SUN_WGSL`) on a
// ground under a wall's shadow, each eye seen from its own camera. The
// multiview pass reads the sun's block by `view_index` (`fs_stereo` sets
// `xps_eye`; the block holds the left eye's rows, then the right's); the
// single-eye draws read a block of that eye's rows alone, as the per-eye
// walk writes it.

/// The ground and a wall's quads, as the sun maps' depth pass reads them.
fn lit_world(ctx: &gfx::GfxContext) -> native_render::sun_world::SunGeometry {
    let mut p: Vec<[f32; 3]> = vec![[-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 0.0], [-20.0, 20.0, 0.0]];
    let mut i: Vec<u32> = vec![0, 1, 2, 0, 2, 3];
    // A 4 by 4 by 3 block: its top and four sides.
    let (lo, hi) = ([-2.0f32, -2.0, 0.0], [2.0f32, 2.0, 3.0]);
    let quads = [
        [[lo[0], lo[1], hi[2]], [hi[0], lo[1], hi[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]]],
        [[hi[0], lo[1], lo[2]], [hi[0], hi[1], lo[2]], [hi[0], hi[1], hi[2]], [hi[0], lo[1], hi[2]]],
        [[lo[0], lo[1], lo[2]], [lo[0], hi[1], lo[2]], [lo[0], hi[1], hi[2]], [lo[0], lo[1], hi[2]]],
        [[lo[0], hi[1], lo[2]], [hi[0], hi[1], lo[2]], [hi[0], hi[1], hi[2]], [lo[0], hi[1], hi[2]]],
        [[lo[0], lo[1], lo[2]], [hi[0], lo[1], lo[2]], [hi[0], lo[1], hi[2]], [lo[0], lo[1], hi[2]]],
    ];
    for quad in quads {
        let first = p.len() as u32;
        p.extend(quad);
        i.extend([0, 1, 2, 0, 2, 3].map(|k| first + k));
    }
    let vertices: Vec<native_render::world::WorldVertex> =
        p.iter().map(|&position| native_render::world::WorldVertex { position, ..Default::default() }).collect();
    let device = &ctx.device;
    let buffer = |contents: &[u8], usage| {
        wgpu::util::DeviceExt::create_buffer_init(device, &wgpu::util::BufferInitDescriptor { label: None, contents, usage })
    };
    native_render::sun_world::SunGeometry {
        vertices: buffer(bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
        indices: buffer(bytemuck::cast_slice(&i), wgpu::BufferUsages::INDEX),
        ranges: std::sync::Arc::new(native_render::sun_world::coalesce([(0, i.len() as u32)])),
        cutouts: Default::default(),
    }
}

/// A top-down camera 30 units above the ground at `x`, 16 units across.
fn lit_camera(x: f32) -> native_render::camera::RenderCamera {
    native_render::camera::RenderCamera {
        position: [x, 0.0, 30.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        fov: 2.0 * (8.0f32 / 30.0).atan(),
        projection_xy: None,
        viewport: [0, 0, SIZE as i16, SIZE as i16],
        near: 1.0,
        far: 100.0,
    }
}

const LIT_SHADER: &str = r#"
struct V { @builtin(position) pos: vec4f }
var<private> xps_frag: vec4f;
fn place(eye: u32, p: vec3f) -> V {
    let q = vec4f(p, 1.0);
    let w = dot(eye_row(eye, 3u), q);
    return V(vec4f(dot(eye_row(eye, 0u), q), dot(eye_row(eye, 1u), q), 0.5 * w, w));
}
@vertex fn vs_stereo(@builtin(view_index) view: u32, @location(0) p: vec3f) -> V { return place(view, p); }
@vertex fn vs_mono(@location(0) p: vec3f) -> V { return place(mono_eye(), p); }
fn shade(pos: vec4f) -> vec4f {
    xps_frag = pos;
    let lit = xps_sun_lit(pos, vec3f(0.0, 0.0, 1.0));
    return vec4f(lit, lit, lit, 1.0);
}
@fragment fn fs_stereo(v: V, @builtin(view_index) view: u32) -> @location(0) vec4f {
    xps_eye = view;
    return shade(v.pos);
}
@fragment fn fs_mono(v: V) -> @location(0) vec4f { return shade(v.pos); }
"#;

/// The sun-lit ground drawn for both eyes by one multiview pass and for
/// each eye alone; each read back by layer.
fn lit_stereo_and_mono(ctx: &gfx::GfxContext) -> ([Vec<u8>; 2], [Vec<u8>; 2]) {
    use native_render::program::ViewInputs;
    use native_render::sun_world::{self, SunBlock, SunDepth, SunShared};
    use wgpu::util::DeviceExt;
    const SUN: [f32; 3] = [std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2];
    let device = &ctx.device;
    let cover = lit_camera(0.0);
    let views = [lit_camera(-1.0), lit_camera(1.0)].map(|c| ViewInputs::from_camera(&c, (SIZE, SIZE)));
    // Fitted over the ground the eyes look at, 30 units below them.
    let plan = sun_world::SunPlan::whole(sun_world::fit(&native_render::camera::RenderCamera { position: [0.0; 3], ..cover }, SUN, 100.0));
    let shared = SunShared::new(device, &ctx.queue);
    let depth = SunDepth::new(device);
    for (buffer, offset, bytes) in depth.writes(&plan) {
        ctx.queue.write_buffer(&buffer, offset, &bytes);
    }
    let blocks = views.each_ref().map(|v| SunBlock::new(v, &cover, &plan.maps, SUN).expect("the view's rows invert").static_layer(plan.layer));
    let mut encoder = device.create_command_encoder(&Default::default());
    depth.record(&mut encoder, &shared, &plan, &lit_world(ctx), &[]);
    ctx.queue.submit([encoder.finish()]);

    let source = format!("{}{}{LIT_SHADER}", shaders::psh::SUN_WGSL, eye_views_wgsl(0, 0));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sun stereo test"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let eye_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
    });
    let sun_entries = SunShared::layout_entries();
    let sun_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: None, entries: &sun_entries[1..] });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&eye_layout), Some(&sun_layout)],
        immediate_size: 0,
    });
    let attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
    let pipeline = |eye: Option<u32>| {
        let constants = eye.map(|e| [("STEREO_EYE", f64::from(e))]);
        let constants: &[(&str, f64)] = constants.as_ref().map_or(&[], |c| c.as_slice());
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some(if eye.is_some() { "vs_mono" } else { "vs_stereo" }),
                compilation_options: wgpu::PipelineCompilationOptions { constants, ..Default::default() },
                buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes })],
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
        })
    };
    let eye_block = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: EyeViews::of([&views[0], &views[1]]).as_bytes(),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let eye_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &eye_layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: eye_block.as_entire_binding() }],
    });
    let sun_group_entries = shared.entries(None);
    let sun_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &sun_layout,
        entries: &sun_group_entries[1..],
    });
    let ground: [[f32; 3]; 4] = [[-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 0.0], [-20.0, 20.0, 0.0]];
    let indices: [u32; 6] = [0, 1, 2, 0, 2, 3];
    let positions = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&ground),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: bytemuck::cast_slice(&indices),
        usage: wgpu::BufferUsages::INDEX,
    });
    let draw = |pipeline: &wgpu::RenderPipeline, view: &wgpu::TextureView, stereo: bool| {
        let mut encoder = device.create_command_encoder(&Default::default());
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
            pass.set_bind_group(0, &eye_group, &[]);
            pass.set_bind_group(1, &sun_group, &[]);
            pass.set_vertex_buffer(0, positions.slice(..));
            pass.set_index_buffer(index_buffer.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..6, 0, 0..1);
        }
        ctx.queue.submit([encoder.finish()]);
    };
    // The multiview pass: the block holds the left eye's rows, then the right's.
    ctx.queue.write_buffer(&shared.block, 0, bytemuck::bytes_of(&blocks[0].with_right(&blocks[1])));
    let layered = Layered::new(device, "sun stereo test", (SIZE, SIZE), COLOR);
    draw(&pipeline(None), &layered.array, true);
    let stereo = [read_layer(ctx, &layered, 0), read_layer(ctx, &layered, 1)];
    // Each eye alone: the block of that eye's rows.
    let mono = [0usize, 1].map(|eye| {
        ctx.queue.write_buffer(&shared.block, 0, bytemuck::bytes_of(&blocks[eye]));
        let target = single(ctx);
        draw(&pipeline(Some(eye as u32)), &target.create_view(&Default::default()), false);
        read(ctx, &target)
    });
    (stereo, mono)
}

/// The Dynamic sun's world draw in one multiview pass is each eye's draw
/// alone, texel for texel: the wall's shadow falls where each eye's own
/// rows put it.
#[test]
fn a_dynamic_lit_world_draw_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    let (stereo, mono) = lit_stereo_and_mono(&ctx);
    for eye in 0..2 {
        assert!(stereo[eye] == mono[eye], "eye {eye}: the stereo layer differs from the eye drawn alone");
        let red: Vec<u8> = stereo[eye].chunks_exact(4).map(|p| p[0]).collect();
        assert!(red.iter().any(|&v| v < 5), "eye {eye}: the wall's shadow is drawn");
        assert!(red.iter().any(|&v| v > 250), "eye {eye}: the sun-lit ground is drawn");
    }
    assert!(stereo[0] != stereo[1], "the eyes are 2 units apart: the shadow stands on different texels");
}

// A decal and a fog draw (`native_decals_glue::DecalPass`, `FogViewPass`):
// each recorded as the frame graph records it, its packets drawn for both
// eyes by one multiview pass on a two-layer target (`program::multiview_scope`
// held as the packets are made, the eye block holding both eyes' rows) and
// for each eye alone as the per-eye walk draws them (that eye's rows in the
// view registers).

const PACKET_DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// `packets` drawn in one pass over cleared `colour` and `depth` (both eyes'
/// layers when `multiview`), the arena's front writes submitted first.
fn draw_packets(
    ctx: &gfx::GfxContext,
    arena: &gfx::ring::SubmissionUploads,
    packets: &[gfx::RecordedDraw],
    colour: &wgpu::TextureView,
    depth: &wgpu::TextureView,
    multiview: bool,
) {
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: colour,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: multiview.then_some(MULTIVIEW_MASK),
        });
        gfx::renderer::encode_in_pass(&mut pass, packets).expect("the packets draw");
    }
    let front = arena.upload_commands(&ctx.queue);
    ctx.queue.submit(front.into_iter().chain([encoder.finish()]));
}

/// Each eye's layer is texel for texel its mono draw, drew something, and
/// the eyes differ.
fn assert_packets_stereo_equals_mono(what: &str, (stereo, mono): ([Vec<u8>; 2], [Vec<u8>; 2])) {
    let black = [0u8, 0, 0, 255];
    for eye in 0..2 {
        assert!(stereo[eye] == mono[eye], "{what}, eye {eye}: the stereo layer differs from the eye drawn alone");
        assert!(stereo[eye].chunks_exact(4).any(|p| p != black), "{what}, eye {eye}: something is drawn");
    }
    assert!(stereo[0] != stereo[1], "{what}: each eye's rows place the draw apart");
}

/// Both eyes' view registers for the decal: `c[0]` the shift the decal's
/// vertex program adds to its window position, in guest pixels, the left
/// eye's left and the right's right.
fn decal_eyes() -> EyeViews {
    let eye = |shift: f32| {
        let mut rows = [[0.0f32; 4]; VIEW_CONSTANTS];
        rows[0] = [shift, 0.0, 0.0, 0.0];
        rows
    };
    EyeViews([eye(-6.0), eye(6.0)])
}

/// An opaque decal over `[10, 22] x [8, 24]`, its vertex program placing
/// `v0 + c[0]`.
fn shifted_decal() -> native_render::decal_gpu::Prepared {
    use gfx::state::{ColorWriteMask, DepthBufferMode, RenderState, TextureStageState};
    use native_render::decal::{Mode, Vertex};
    use native_render::decal_gpu::{ClipRect, Prepared, ShaderSnapshot, StageExtras};
    use shaders::psh;
    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{self, VertexUniforms};
    let render = RenderState {
        color_write: ColorWriteMask::from_xbox(0x0001_0101),
        depth_mode: DepthBufferMode::Disabled,
        cull_mode: gfx::state::CullMode::None,
        ..Default::default()
    };
    let combiner = psh::PixelShaderDef {
        final_inputs_abcd: psh::bits::REG_V0 as u32,
        final_inputs_efg: ((psh::bits::REG_V0 | psh::bits::CHAN_ALPHA) as u32) << 8,
        ..Default::default()
    };
    let insts = [
        Inst::mac(vsh::MacOp::Add, Some(O::v(0)), None, Some(O::c(0))).to_out(false, vsh::OutReg::Pos, 15),
        Inst::mac(vsh::MacOp::Mov, Some(O::v(9)), None, None).to_out(false, vsh::OutReg::D0, 15),
    ];
    let vertex = VertexUniforms { surface: [SIZE as f32; 2], z_max: 1.0, ..Default::default() };
    let corners = [[10.0, 8.0], [22.0, 8.0], [22.0, 24.0], [10.0, 24.0]];
    Prepared {
        mode: Mode::Opaque,
        vertices: corners.map(|[x, y]| Vertex { position: [x, y, 0.5], diffuse: [1.0, 0.5, 0.25] }).to_vec(),
        shader: ShaderSnapshot {
            render,
            stages: std::array::from_fn(|n| TextureStageState::default_for_stage(n as u32)),
            extras: [StageExtras::default(); 4],
            combiner,
            microcode: program(&insts),
            provided_inputs: 1 | (1 << 9),
            two_sided_lighting: false,
            stipple: None,
            vertex,
            w_buffered: false,
            integer_depth: true,
            tex_scale: None,
        },
        clips: vec![ClipRect { x: 0, y: 0, width: SIZE, height: SIZE }],
        reference: None,
    }
}

/// A decal draw: the program as the decal cache translates it for a device
/// that draws multiview, drawn for both eyes by its multiview pipeline
/// (`vs_stereo` reading `c[0]` from the eye block) and for each eye alone
/// with that eye's `c[0]` in its vertex uniforms.
#[test]
fn a_decal_draw_in_stereo_equals_two_single_eye_draws() {
    use gfx::external::TargetCopy;
    use native_render::decal_gpu::{DecalCache, DecalClip, PacketTarget};
    use native_render::stereo::single_pass::write_eyes;
    let Some(ctx) = context() else { return };
    let eyes = decal_eyes();
    let pool = gfx::ring::UploadPool::default();
    let mut cache = DecalCache::default();
    let clip = DecalClip { range: [0.0, 1.0], clamp: false, w_buffered: Some(false) };
    let target = PacketTarget {
        color_format: COLOR,
        depth_format: PACKET_DEPTH,
        guest_size: (SIZE, SIZE),
        size: (SIZE, SIZE),
        z_scale: 1.0,
        stage0: None,
        copy: TargetCopy::Display,
    };
    let prepared = shifted_decal();
    assert!(cache.stereo_ready(&ctx.device, &prepared.shader), "a decal program has its stereo entry on a multiview device");

    // The multiview pass.
    let arena = pool.begin();
    let packets = {
        let _multiview = native_render::program::multiview_scope();
        cache
            .draws(&ctx.device, &ctx.queue, &arena, &prepared, clip, &target)
            .expect("the decal draws")
            .expect("something to draw")
            .0
    };
    write_eyes(&ctx.device, &ctx.queue, &eyes);
    let colour = Layered::new(&ctx.device, "stereo decal colour", (SIZE, SIZE), COLOR);
    let depth = Layered::new(&ctx.device, "stereo decal depth", (SIZE, SIZE), PACKET_DEPTH);
    draw_packets(&ctx, &arena, &packets, &colour.array, &depth.array, true);
    let stereo = [read_layer(&ctx, &colour, 0), read_layer(&ctx, &colour, 1)];

    // Each eye alone: its row in the view registers, as the walk stages them.
    let mono = [0usize, 1].map(|eye| {
        let mut prepared = shifted_decal();
        prepared.shader.vertex.constants[0] = eyes.0[eye][0];
        let arena = pool.begin();
        let packets = cache
            .draws(&ctx.device, &ctx.queue, &arena, &prepared, clip, &target)
            .expect("the decal draws")
            .expect("something to draw")
            .0;
        let target = single(&ctx);
        let depth = Layered::new(&ctx.device, "mono decal depth", (SIZE, SIZE), PACKET_DEPTH);
        draw_packets(&ctx, &arena, &packets, &target.create_view(&Default::default()), &depth.layers[0], false);
        read(&ctx, &target)
    });
    // The left eye's decal spans x 4..16 and the right's 16..28.
    let (left_x, right_x, y) = (8, 24, SIZE / 2);
    let black = [0, 0, 0, 255];
    assert_ne!(pixel(&stereo[0], left_x, y), black, "the left eye's decal is left of centre");
    assert_eq!(pixel(&stereo[0], right_x, y), black, "nothing right of centre in the left eye");
    assert_ne!(pixel(&stereo[1], right_x, y), black, "the right eye's decal is right of centre");
    assert_eq!(pixel(&stereo[1], left_x, y), black, "nothing left of centre in the right eye");
    assert_packets_stereo_equals_mono("decal", (stereo, mono));
}

/// Both eyes' view registers for the fog: `c[0..3]` the rows into a 32
/// pixel window, the wall at x = 10 a 10 pixel square centred 5 pixels
/// left of centre for the left eye and 5 right for the right.
fn fog_eyes() -> EyeViews {
    let eye = |shift: f32| {
        let mut rows = [[0.0f32; 4]; VIEW_CONSTANTS];
        // x and y are window pixels (the vertex program's oPos is
        // post-divide, `fixup` multiplies by w); w = x = 10 is the depth.
        rows[0] = [0.0, -2.5, 0.0, 16.0 + shift];
        rows[1] = [0.0, 0.0, -2.5, 16.0];
        rows[2] = [0.5, 0.0, 0.0, 0.0];
        rows[3] = [1.0, 0.0, 0.0, 0.0];
        rows
    };
    EyeViews([eye(-5.0), eye(5.0)])
}

/// A world with one wall at x = 10 facing the camera and a pass that shows
/// its stage 0 (`stage`) over it, compiled as `FogProgram::compile` makes
/// the layer set's passes (a stereo scope held): in the fog set
/// (`layer` `None`) or as layer `layer`'s.
fn fog_wall(ctx: &gfx::GfxContext, stage: native_render::look::Stage, layer: Option<u8>) -> native_render::gpu::GpuWorld {
    use native_render::fog_gpu::{FogPass, FogProgram, FogSet, FogWords};
    use native_render::gpu::{GpuWorld, Image};
    use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{MacOp, OutReg};
    // `dp4 oPos, v0, c[0..3]; mov oT0, v1`.
    let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask);
    let code = program(&[
        row(0, 8),
        row(1, 4),
        row(2, 2),
        row(3, 1),
        Inst::mac(MacOp::Mov, Some(O::v(1)), None, None).to_out(false, OutReg::T(0), 0xf),
    ]);
    let mut look = plain_look();
    look.textures[0] = stage;
    // The final combiner shows t0, so the pass draws the texture's colour.
    look.pixel_shader = shaders::psh::PixelShaderDef {
        final_inputs_abcd: shaders::psh::bits::REG_T0 as u32,
        final_inputs_efg: ((shaders::psh::bits::REG_T0 | shaders::psh::bits::CHAN_ALPHA) as u32) << 8,
        texture_modes: shaders::psh::bits::texture_modes([shaders::psh::bits::TEX_PROJECT2D, 0, 0, 0]),
        ..Default::default()
    }
    .to_bytes();
    let state = native_render::base_look::state();
    let pass = FogPass { look, state, fog: FogWords::default(), planar: None, frames: [None; 4], inherits_cull: false };
    let fog = FogProgram::compile(&pass, &code).expect("the fog pass compiles");
    assert!(fog.program.stereo_entry.is_some(), "a fog pass compiles with its stereo entry");

    // A wall at x = 10 facing the camera.
    let wall = SectionInput {
        positions: vec![[10.0, 2.0, -2.0], [10.0, -2.0, -2.0], [10.0, 2.0, 2.0], [10.0, -2.0, 2.0]],
        uvs: vec![[0.5; 2]; 4],
        normals: vec![[-1.0, 0.0, 0.0]; 4],
        parts: vec![PartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [1, 3, 2]] }],
        ..Default::default()
    };
    let mut builder = WorldBuilder::new();
    builder.add_section(Owner::Cluster(0), &wall, &Placement::IDENTITY, None);
    let world = builder.finish();
    let parts: Vec<_> = world
        .draws
        .iter()
        .map(|d| ((d.owner, d.part), (d.first_index, d.index_count, d.lightmap, d.material)))
        .collect();
    let mut gpu = GpuWorld::new(&ctx.device, &ctx.queue, world, &mut |_| None, &mut |_| None);
    let set = FogSet::new(
        &ctx.device,
        &ctx.queue,
        gpu.world(),
        parts,
        [(0, vec![fog])].into(),
        &mut |_| Some(Image::solid([200, 100, 50, 255])),
        &mut |_| None,
    );
    assert_eq!(set.len(), 1);
    match layer {
        None => gpu.set_fog(set),
        Some(layer) => gpu.set_layer(layer, set),
    }
    gpu
}

/// The view `eye` of [`fog_eyes`] draws a [`fog_wall`] with.
fn fog_view(eyes: &EyeViews, eye: usize) -> native_render::program::ViewInputs {
    native_render::program::ViewInputs {
        eye_view: false,
        constants: eyes.0[eye],
        guest_size: (SIZE, SIZE),
        size: (SIZE, SIZE),
        z_scale: 16_777_215.0,
        // The clip range the game's views carry (`ViewInputs::from_camera`: the
        // near plane to the scale). `None` is frame_vertex's `[0, z_scale]`,
        // which `fixup_w_buffer` turns into z = w, a wall on the far plane.
        w_clip: Some(([0.5, 16_777_215.0], false)),
    }
}

/// A fog draw: the layer set's passes as `FogProgram::compile` makes them
/// (a stereo scope held), drawn for both eyes by the multiview pipelines of
/// `GpuWorld::fog_draws` and for each eye alone.
#[test]
fn a_fog_draw_in_stereo_equals_two_single_eye_draws() {
    use native_render::fog_gpu::LayerSamples;
    use native_render::look::Stage;
    use native_render::stereo::single_pass::write_eyes;
    use native_render::world::Owner;
    let Some(ctx) = context() else { return };
    let mut gpu = fog_wall(&ctx, Stage::Bitmap { bitmap: map::TagId(7), image: 1 }, None);

    let eyes = fog_eyes();
    let view = |eye: usize| fog_view(&eyes, eye);
    let selected = [(Owner::Cluster(0), 0u32)];
    let fogs: std::collections::HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])> =
        [(0, (shaders::psh::fog::Fog::OFF, [0.2, 0.4, 0.6, 1.0]))].into();
    let viewport = gfx::external::external_viewport((0, 0, SIZE, SIZE), (SIZE, SIZE), (SIZE, SIZE));
    let pool = gfx::ring::UploadPool::default();
    let packets_of = |gpu: &mut native_render::gpu::GpuWorld, eye: usize| {
        let arena = pool.begin();
        let draws = gpu
            .fog_draws(&ctx.device, COLOR, PACKET_DEPTH, (SIZE, SIZE), viewport, &selected, &view(eye), &fogs, &LayerSamples::new())
            .expect("the fog draws");
        for (buffer, offset, bytes) in &draws.writes {
            arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
        }
        (arena, draws.packets)
    };

    // The multiview pass: the eye block holds both eyes' rows.
    let (arena, packets) = {
        let _multiview = native_render::program::multiview_scope();
        packets_of(&mut gpu, 0)
    };
    write_eyes(&ctx.device, &ctx.queue, &eyes);
    let colour = Layered::new(&ctx.device, "stereo fog colour", (SIZE, SIZE), COLOR);
    let depth = Layered::new(&ctx.device, "stereo fog depth", (SIZE, SIZE), PACKET_DEPTH);
    draw_packets(&ctx, &arena, &packets, &colour.array, &depth.array, true);
    let stereo = [read_layer(&ctx, &colour, 0), read_layer(&ctx, &colour, 1)];

    // Each eye alone: its rows in the view registers.
    let mono = [0usize, 1].map(|eye| {
        let (arena, packets) = packets_of(&mut gpu, eye);
        let target = single(&ctx);
        let depth = Layered::new(&ctx.device, "mono fog depth", (SIZE, SIZE), PACKET_DEPTH);
        draw_packets(&ctx, &arena, &packets, &target.create_view(&Default::default()), &depth.layers[0], false);
        read(&ctx, &target)
    });
    assert_packets_stereo_equals_mono("fog", (stereo, mono));
}

/// A structure pass whose stage 0 is a render target (engine texture 20,
/// which `FogProgram::compile` declares a layered peek,
/// `fog_gpu::peeked_stages`: the water's and the layers' targets): the
/// multiview pass reads the two-layer copy of both eyes' target, each eye
/// drawn alone its own one-layer array view. The eyes' targets are a solid
/// each, so a draw that read the wrong layer shows it.
#[test]
fn a_structure_pass_peeking_a_target_in_stereo_equals_two_single_eye_draws() {
    use native_render::fog_gpu::LayerSamples;
    use native_render::look::Stage;
    use native_render::stereo::single_pass::write_eyes;
    use native_render::world::Owner;
    use std::collections::HashMap;
    let Some(ctx) = context() else { return };
    const LAYER: u8 = 15;
    let mut gpu = fog_wall(&ctx, Stage::Engine(20), Some(LAYER));

    let eyes = fog_eyes();
    let view = |eye: usize| fog_view(&eyes, eye);
    let selected = [(Owner::Cluster(0), 0u32)];
    let fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])> =
        [(0, (shaders::psh::fog::Fog::OFF, [0.2, 0.4, 0.6, 1.0]))].into();
    // Each eye's target: a solid, red for the left eye and blue for the right.
    let solid = |eye: usize| -> Vec<u8> {
        let texel = if eye == 0 { [220, 30, 30, 255] } else { [30, 30, 220, 255] };
        (0..SIZE * SIZE).flat_map(|_| texel).collect()
    };
    let rows = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: Some(SIZE) };
    let one_layer = wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let peeked = Layered::new(&ctx.device, "stereo peeked target", (SIZE, SIZE), COLOR);
    for eye in 0..2usize {
        ctx.queue.write_texture(peeked.layer_copy(eye as u32), &solid(eye), rows, one_layer);
    }
    let pool = gfx::ring::UploadPool::default();
    let packets_of = |gpu: &mut native_render::gpu::GpuWorld, eye: usize, sampled: &wgpu::TextureView| {
        let arena = pool.begin();
        let mut cull = native_render::fog_gpu::RunningCull::layer_start();
        let draws = gpu
            .layer_draws_from(
                LAYER, &ctx.device, COLOR, PACKET_DEPTH, (SIZE, SIZE), &selected, &view(eye), &fogs,
                &gfx::state::StencilState::default(), &LayerSamples::new(), &HashMap::from([(20u8, sampled.clone())]), &mut cull,
            )
            .expect("the layer draws");
        for (buffer, offset, bytes) in &draws.writes {
            arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
        }
        (arena, draws.packets)
    };

    // The multiview pass: the eye block holds both eyes' rows.
    let (arena, packets) = {
        let _multiview = native_render::program::multiview_scope();
        packets_of(&mut gpu, 0, &peeked.array)
    };
    write_eyes(&ctx.device, &ctx.queue, &eyes);
    let colour = Layered::new(&ctx.device, "stereo layer colour", (SIZE, SIZE), COLOR);
    let depth = Layered::new(&ctx.device, "stereo layer depth", (SIZE, SIZE), PACKET_DEPTH);
    draw_packets(&ctx, &arena, &packets, &colour.array, &depth.array, true);
    let stereo = [read_layer(&ctx, &colour, 0), read_layer(&ctx, &colour, 1)];

    // Each eye alone: its rows in the view registers, its own target as
    // the one-layer array view `Target::layers` is.
    let mono = [0usize, 1].map(|eye| {
        let own = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mono peeked target"),
            size: one_layer,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        ctx.queue.write_texture(own.as_image_copy(), &solid(eye), rows, one_layer);
        let layers = own.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let (arena, packets) = packets_of(&mut gpu, eye, &layers);
        let target = single(&ctx);
        let depth = Layered::new(&ctx.device, "mono layer depth", (SIZE, SIZE), PACKET_DEPTH);
        draw_packets(&ctx, &arena, &packets, &target.create_view(&Default::default()), &depth.layers[0], false);
        read(&ctx, &target)
    });
    // Each eye's wall shows its own target: red on the left, blue on the right.
    let shown = |rgba: &[u8], channel: usize| rgba.chunks_exact(4).any(|p| p[channel] > 150);
    let reads_own_layer = shown(&stereo[0], 0) && !shown(&stereo[0], 2) && shown(&stereo[1], 2) && !shown(&stereo[1], 0);
    assert_packets_stereo_equals_mono("a peeked target", (stereo, mono));
    assert!(reads_own_layer, "each eye reads its own layer of the peeked target");
}

/// A solid picture per eye, red for the left eye and blue for the right, so
/// a draw that read the wrong layer shows it.
fn solid_eye(eye: usize) -> Vec<u8> {
    let texel = if eye == 0 { [220, 30, 30, 255] } else { [30, 30, 220, 255] };
    (0..SIZE * SIZE).flat_map(|_| texel).collect()
}

/// `solid_eye(eye)` written into `target`, a texture or a layer of one.
fn write_eye(ctx: &gfx::GfxContext, target: wgpu::TexelCopyTextureInfo<'_>, eye: usize) {
    ctx.queue.write_texture(
        target,
        &solid_eye(eye),
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(SIZE * 4), rows_per_image: Some(SIZE) },
        wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
    );
}

/// Eye `eye`'s picture alone: one layer, which a copy or a sample may read.
fn eye_picture(ctx: &gfx::GfxContext, eye: usize) -> wgpu::Texture {
    let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("eye picture"),
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOR,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    write_eye(ctx, texture.as_image_copy(), eye);
    texture
}

/// Both eyes' pictures, each in its layer of one texture: a stereo run's
/// two-layer target.
fn eyes_picture(ctx: &gfx::GfxContext) -> Layered {
    let layered = Layered::new(&ctx.device, "eyes picture", (SIZE, SIZE), COLOR);
    for eye in 0..2usize {
        write_eye(ctx, layered.layer_copy(eye as u32), eye);
    }
    layered
}

/// Each eye's layer shows its own picture: red in the left, blue in the
/// right, where the draw is.
fn assert_reads_own_layer(what: &str, stereo: &[Vec<u8>; 2]) {
    let (left_x, right_x, y) = (SIZE / 4, 3 * SIZE / 4, SIZE / 2);
    let left = pixel(&stereo[0], left_x, y);
    let right = pixel(&stereo[1], right_x, y);
    assert!(left[0] > 150 && left[2] < 100, "{what}: the left eye reads its own (red) layer, got {left:?}");
    assert!(right[2] > 150 && right[0] < 100, "{what}: the right eye reads its own (blue) layer, got {right:?}");
}

/// An object pass whose stage 0 is the engine texture `engine` binds (the
/// texture accumulation target, the view's copy), a layered peek that
/// `compile_with_layer_constants` declares, drawn for both eyes by one
/// multiview pass and for each eye alone from `peeked`.
fn object_drawn_peeking(
    ctx: &gfx::GfxContext,
    engine: native_render::object_program::EngineBound,
    peeked: &Peeked,
) -> ([Vec<u8>; 2], [Vec<u8>; 2]) {
    use native_render::object_program::compile_object_stages;
    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{MacOp, OutReg};
    // `dp4 oPos, v0, c[0..3]; mov oT0, v0`.
    let row = |c, mask| Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask);
    let code = program(&[
        row(0, 8),
        row(1, 4),
        row(2, 2),
        row(3, 1),
        Inst::mac(MacOp::Mov, Some(O::v(0)), None, None).to_out(false, OutReg::T(0), 0xf),
    ]);
    let mut look = plain_look();
    // The final combiner shows t0: the pass draws the texture's colour.
    look.pixel_shader = shaders::psh::PixelShaderDef {
        final_inputs_abcd: shaders::psh::bits::REG_T0 as u32,
        final_inputs_efg: ((shaders::psh::bits::REG_T0 | shaders::psh::bits::CHAN_ALPHA) as u32) << 8,
        texture_modes: shaders::psh::bits::texture_modes([shaders::psh::bits::TEX_PROJECT2D, 0, 0, 0]),
        ..Default::default()
    }
    .to_bytes();
    let program = {
        let _stereo = native_render::program::stereo_scope();
        compile_object_stages(
            &look,
            engine,
            &code,
            None,
            native_render::program::INPUT_MASK,
            [shaders::vsh::InputFetch::Float; 16],
        )
        .expect("the object program compiles")
    };
    assert_eq!(program.pixel_options.layered, 1, "the engine texture's stage is a layered peek");
    drawn_stereo_and_mono_peeking(
        ctx, &program.wgsl, program.stereo_entry.as_deref(), &program.vertex, &program.pixel, Some(peeked),
    )
}

/// An object pass whose stage 0 is the texture accumulation target (engine
/// texture 3, `EngineBound::texaccum`), which `compile_with_layer_constants`
/// declares a layered peek: the multiview pass reads the two-layer copy of
/// both eyes' target, each eye drawn alone its own one-layer array view
/// (`SampledLevel::layers`).
#[test]
fn an_object_draw_peeking_the_accumulation_target_in_stereo_equals_two_single_eye_draws() {
    use native_render::object_program::EngineBound;
    let Some(ctx) = context() else { return };
    let array = |texture: &wgpu::Texture| {
        texture.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() })
    };
    let peeked = Peeked {
        stereo: eyes_picture(&ctx).array,
        mono: [array(&eye_picture(&ctx, 0)), array(&eye_picture(&ctx, 1))],
    };
    let drawn = object_drawn_peeking(&ctx, EngineBound { texaccum: [true, false, false, false], ..Default::default() }, &peeked);
    assert_reads_own_layer("an accumulation target", &drawn.0);
    assert_stereo_equals_mono("an accumulation target", drawn);
}

/// The colour copied as the stage's commands copy it
/// (`ColourCopies::take`, recorded ahead of the pass).
fn copy_of(
    ctx: &gfx::GfxContext,
    copies: &mut native_render::snapshot_gpu::ColourCopies,
    colour: &wgpu::TextureView,
) -> native_render::snapshot_gpu::ColourCopy {
    let copy = copies.take(&ctx.device, colour, gfx::external::TargetCopy::Display);
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    copy.record(&mut encoder);
    ctx.queue.submit([encoder.finish()]);
    copy
}

/// An object pass peeking a copy of the colour (`engine` names the stage):
/// the copy of the two-layer colour in the
/// multiview pass, a copy of each eye's one-layer colour in the per-eye draws.
fn object_drawn_peeking_a_copy(
    ctx: &gfx::GfxContext,
    engine: native_render::object_program::EngineBound,
    what: &str,
) {
    use native_render::snapshot_gpu::ColourCopies;
    let both = copy_of(ctx, &mut ColourCopies::default(), &eyes_picture(ctx).array);
    assert_eq!(both.extent.depth_or_array_layers, 2, "the copy of a two-layer colour has two layers");
    let own = [0usize, 1].map(|eye| {
        let copy = copy_of(ctx, &mut ColourCopies::default(), &eye_picture(ctx, eye).create_view(&Default::default()));
        assert_eq!(copy.extent.depth_or_array_layers, 1);
        copy
    });
    let peeked = Peeked { stereo: both.layers.clone(), mono: [own[0].layers.clone(), own[1].layers.clone()] };
    let drawn = object_drawn_peeking(ctx, engine, &peeked);
    assert_reads_own_layer(what, &drawn.0);
    assert_stereo_equals_mono(what, drawn);
}

/// An object pass whose stage 0 is the view's copy (engine texture 5,
/// `EngineBound::view`, a layered peek like the accumulation target): the
/// layers' draws bind `ColourCopy::layers`, the two-layer colour copied
/// whole in a stereo run, a copy of the eye's one-layer colour otherwise.
#[test]
fn an_object_draw_peeking_a_copy_of_the_view_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    object_drawn_peeking_a_copy(
        &ctx,
        native_render::object_program::EngineBound { view: [true, false, false, false], ..Default::default() },
        "the view's copy",
    );
}

/// Layer 1's accumulation copies: a draw that samples the accumulation target
/// it draws into reads a copy of the bound colour made just before its
/// segment (`layer_segments`), bound as the texture accumulation stage. Each
/// copy is the colour copied whole, so a stereo run's is two layers, each
/// eye's.
#[test]
fn an_object_draw_peeking_an_accumulation_copy_in_stereo_equals_two_single_eye_draws() {
    let Some(ctx) = context() else { return };
    object_drawn_peeking_a_copy(
        &ctx,
        native_render::object_program::EngineBound { texaccum: [true, false, false, false], ..Default::default() },
        "an accumulation copy",
    );
}

/// A structure pass whose stage 0 is the view's own colour (engine texture
/// 5, a layered peek by `fog_gpu::peeked_stages`) reads a copy of the
/// colour: in a stereo run the two-layer colour copied whole
/// (`ColourCopies::take`, `ColourCopy::layers`), each eye drawn alone a copy
/// of its own one-layer colour. The water's `WaterSet::make_copy` is the same
/// copy.
#[test]
fn a_structure_pass_peeking_a_copy_of_the_colour_in_stereo_equals_two_single_eye_draws() {
    use native_render::fog_gpu::LayerSamples;
    use native_render::look::Stage;
    use native_render::snapshot_gpu::ColourCopies;
    use native_render::stereo::single_pass::write_eyes;
    use native_render::world::Owner;
    use std::collections::HashMap;
    let Some(ctx) = context() else { return };
    const LAYER: u8 = 15;
    let mut gpu = fog_wall(&ctx, Stage::Engine(5), Some(LAYER));

    let eyes = fog_eyes();
    let view = |eye: usize| fog_view(&eyes, eye);
    let selected = [(Owner::Cluster(0), 0u32)];
    let fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])> =
        [(0, (shaders::psh::fog::Fog::OFF, [0.2, 0.4, 0.6, 1.0]))].into();
    let pool = gfx::ring::UploadPool::default();
    let packets_of = |gpu: &mut native_render::gpu::GpuWorld, eye: usize, copy: &wgpu::TextureView| {
        let arena = pool.begin();
        let mut cull = native_render::fog_gpu::RunningCull::layer_start();
        let draws = gpu
            .layer_draws_from(
                LAYER, &ctx.device, COLOR, PACKET_DEPTH, (SIZE, SIZE), &selected, &view(eye), &fogs,
                &gfx::state::StencilState::default(), &LayerSamples::new(), &HashMap::from([(5u8, copy.clone())]), &mut cull,
            )
            .expect("the layer draws");
        for (buffer, offset, bytes) in &draws.writes {
            arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
        }
        (arena, draws.packets)
    };
    // The colour copied before the pass, as the stage's commands do.
    let copied = |copies: &mut ColourCopies, colour: &wgpu::TextureView| {
        let copy = copies.take(&ctx.device, colour, gfx::external::TargetCopy::Display);
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        copy.record(&mut encoder);
        ctx.queue.submit([encoder.finish()]);
        copy
    };

    // The multiview pass: the run's two-layer colour, copied as two layers.
    let scene = eyes_picture(&ctx);
    let copy = copied(&mut ColourCopies::default(), &scene.array);
    assert_eq!(copy.extent.depth_or_array_layers, 2, "the copy of a two-layer colour has two layers");
    let (arena, packets) = {
        let _multiview = native_render::program::multiview_scope();
        packets_of(&mut gpu, 0, &copy.layers)
    };
    write_eyes(&ctx.device, &ctx.queue, &eyes);
    let colour = Layered::new(&ctx.device, "stereo copy colour", (SIZE, SIZE), COLOR);
    let depth = Layered::new(&ctx.device, "stereo copy depth", (SIZE, SIZE), PACKET_DEPTH);
    draw_packets(&ctx, &arena, &packets, &colour.array, &depth.array, true);
    let stereo = [read_layer(&ctx, &colour, 0), read_layer(&ctx, &colour, 1)];

    // Each eye alone: a copy of its own one-layer colour.
    let mono = [0usize, 1].map(|eye| {
        let own = eye_picture(&ctx, eye);
        let copy = copied(&mut ColourCopies::default(), &own.create_view(&Default::default()));
        assert_eq!(copy.extent.depth_or_array_layers, 1);
        let (arena, packets) = packets_of(&mut gpu, eye, &copy.layers);
        let target = single(&ctx);
        let depth = Layered::new(&ctx.device, "mono copy depth", (SIZE, SIZE), PACKET_DEPTH);
        draw_packets(&ctx, &arena, &packets, &target.create_view(&Default::default()), &depth.layers[0], false);
        read(&ctx, &target)
    });
    assert_reads_own_layer("a copy of the colour", &stereo);
    assert_packets_stereo_equals_mono("a copy of the colour", (stereo, mono));
}

/// The frame's structure target copy (`0x0003bea0`'s `0x000352e0` into the
/// refraction target `0x16`, `Snapshots::into_target`) is what a structure
/// pass's render-target stage (engine texture 20) reads: in a stereo run the
/// two-layer colour downsampled layer by layer into the target's two layers,
/// each eye drawn alone the copy of its own colour into its own target.
#[test]
fn a_structure_pass_peeking_the_structure_copy_in_stereo_equals_two_single_eye_draws() {
    use native_render::fog_gpu::LayerSamples;
    use native_render::look::Stage;
    use native_render::snapshot_gpu::Snapshots;
    use native_render::stereo::single_pass::write_eyes;
    use native_render::world::Owner;
    use std::collections::HashMap;
    let Some(ctx) = context() else { return };
    const LAYER: u8 = 15;
    let mut gpu = fog_wall(&ctx, Stage::Engine(20), Some(LAYER));

    let eyes = fog_eyes();
    let view = |eye: usize| fog_view(&eyes, eye);
    let selected = [(Owner::Cluster(0), 0u32)];
    let fogs: HashMap<u16, (shaders::psh::fog::Fog, [f32; 4])> =
        [(0, (shaders::psh::fog::Fog::OFF, [0.2, 0.4, 0.6, 1.0]))].into();
    let pool = gfx::ring::UploadPool::default();
    let packets_of = |gpu: &mut native_render::gpu::GpuWorld, eye: usize, target: &wgpu::TextureView| {
        let arena = pool.begin();
        let mut cull = native_render::fog_gpu::RunningCull::layer_start();
        let draws = gpu
            .layer_draws_from(
                LAYER, &ctx.device, COLOR, PACKET_DEPTH, (SIZE, SIZE), &selected, &view(eye), &fogs,
                &gfx::state::StencilState::default(), &LayerSamples::new(), &HashMap::from([(20u8, target.clone())]), &mut cull,
            )
            .expect("the layer draws");
        for (buffer, offset, bytes) in &draws.writes {
            arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
        }
        (arena, draws.packets)
    };
    // The colour downsampled into the target, as the stage's commands do.
    let into = |colour: &wgpu::TextureView, target: &wgpu::TextureView| {
        let snapshot = Snapshots::default().into_target(colour, target, COLOR);
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        snapshot.record(&ctx.device, &mut encoder);
        ctx.queue.submit([encoder.finish()]);
        snapshot.layers
    };

    // The multiview pass: both eyes' colour into the two-layer target.
    let scene = eyes_picture(&ctx);
    let target = Layered::new(&ctx.device, "stereo structure target", (SIZE, SIZE), COLOR);
    let peek = into(&scene.array, &target.array);
    let (arena, packets) = {
        let _multiview = native_render::program::multiview_scope();
        packets_of(&mut gpu, 0, &peek)
    };
    write_eyes(&ctx.device, &ctx.queue, &eyes);
    let colour = Layered::new(&ctx.device, "stereo structure colour", (SIZE, SIZE), COLOR);
    let depth = Layered::new(&ctx.device, "stereo structure depth", (SIZE, SIZE), PACKET_DEPTH);
    draw_packets(&ctx, &arena, &packets, &colour.array, &depth.array, true);
    let stereo = [read_layer(&ctx, &colour, 0), read_layer(&ctx, &colour, 1)];

    // Each eye alone: its own colour into its own one-layer target.
    let mono = [0usize, 1].map(|eye| {
        let own = eye_picture(&ctx, eye);
        let one = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("mono structure target"),
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let peek = into(&own.create_view(&Default::default()), &one.create_view(&Default::default()));
        let (arena, packets) = packets_of(&mut gpu, eye, &peek);
        let out = single(&ctx);
        let depth = Layered::new(&ctx.device, "mono structure depth", (SIZE, SIZE), PACKET_DEPTH);
        draw_packets(&ctx, &arena, &packets, &out.create_view(&Default::default()), &depth.layers[0], false);
        read(&ctx, &out)
    });
    assert_reads_own_layer("the structure copy", &stereo);
    assert_packets_stereo_equals_mono("the structure copy", (stereo, mono));
}
