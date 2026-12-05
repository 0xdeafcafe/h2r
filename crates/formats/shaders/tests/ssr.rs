//! Screen-space reflections for cube fetches (`PixelOptions::ssr`,
//! docs/rewrites/native-render/post/graphics-options.md, "Reflections"): the module of a
//! layer-8 style program with and without the bit, and a GPU run of an
//! invented mirror material over an invented scene.

mod common;

use shaders::psh::bits::*;
use shaders::psh::ssr::{self, March, View};
use shaders::psh::{self, PixelOptions, PixelShaderDef, PixelUniforms, TextureDim};
use wgpu::util::DeviceExt as _;

/// Stage 0 in `mode` fetching a cube, straight to the output (final
/// combiner `D = t0`, `G = t0.a`).
fn def(mode: u32) -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([mode, TEX_NONE, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T0),
        final_inputs_efg: final_efg(0, 0, REG_T0 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn options(ssr: u8, dim: TextureDim) -> PixelOptions {
    PixelOptions { texture_dims: [Some(dim), None, None, None], ssr, ..Default::default() }
}

/// The programs the golden files hold: a cube fetch as `CUBEMAP` and as a
/// projective mode with a cube bound.
fn golden_text(ssr: u8) -> String {
    let mut s = String::new();
    for (name, mode) in [("cubemap", TEX_CUBEMAP), ("project3d on a cube", TEX_PROJECT3D)] {
        let ps = psh::translate(&def(mode), &options(ssr, TextureDim::Cube));
        assert!(ps.warnings.is_empty(), "{name}: {:?}", ps.warnings);
        common::check(&ps.module());
        s.push_str(&format!("// ---- {name}\n{}\n", ps.module()));
    }
    s
}

/// Compares `text` with `tests/golden/<name>`. A file that does not exist
/// is written, and `SHADOW_GOLDEN_BLESS=1` writes over one that does.
fn golden(name: &str, text: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(name);
    if std::env::var_os("SHADOW_GOLDEN_BLESS").is_some() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        eprintln!("wrote {}: commit it", path.display());
        return;
    }
    let want = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(want == text, "{name} differs from the golden file");
}

#[test]
fn a_cube_fetch_without_the_bit_is_retails() {
    golden("ssr_retail.wgsl", &golden_text(0));
    let ps = psh::translate(&def(TEX_CUBEMAP), &options(0, TextureDim::Cube));
    assert!(!ps.ssr);
    for word in ["xps_ssr", "xps_frag", "@group(2)"] {
        assert!(!ps.module().contains(word), "{word} in a retail module");
    }
    // The bit on a stage that fetches no cube is no bit.
    let flat = psh::translate(&def(TEX_PROJECT2D), &options(1, TextureDim::D2));
    assert_eq!(flat.module(), psh::translate(&def(TEX_PROJECT2D), &options(0, TextureDim::D2)).module());
    assert!(!flat.ssr);
    // Left out of persisted keys at zero, so existing caches still match.
    let json = serde_json::to_string(&options(0, TextureDim::Cube)).unwrap();
    assert!(!json.contains("ssr"), "{json}");
}

#[test]
fn a_cube_fetch_with_the_bit_marches_the_screen_first() {
    golden("ssr_full.wgsl", &golden_text(1));
    for mode in [TEX_CUBEMAP, TEX_PROJECT3D] {
        let ps = psh::translate(&def(mode), &options(1, TextureDim::Cube));
        assert!(ps.ssr);
        let m = ps.module();
        assert!(m.contains("@group(2) @binding(0) var xps_ssr_colour: texture_2d<f32>;"), "{m}");
        assert!(m.contains("@group(2) @binding(1) var xps_ssr_depth: texture_depth_2d;"), "{m}");
        assert!(m.contains("@group(2) @binding(2) var<uniform> xps_ssr: XpsSsr;"), "{m}");
        assert!(m.contains("t0 = xps_ssr_fetch(textureSampleBias(xps_tex0, xps_samp0, i.t0.xyz"), "{m}");
        // The cube is still sampled in uniform control flow, before the march.
        assert!(m.contains("fn xps_ssr_fetch(cube: vec4f, r: vec3f)"), "{m}");
        // The ray starts at the fragment's depth in the copy's units: the
        // clip w is depth * zs / far, not the depth.
        assert!(m.contains("let w0 = xps_ssr_frag_depth();"), "{m}");
        assert!(m.contains("w / zs * xps_ssr.proj.z"), "{m}");
        assert!(!m.contains("let w0 = 1.0 / xps_frag.w;"), "{m}");
    }
    // The bit on stage 1 of a program whose cube is stage 0 marks nothing.
    let other = psh::translate(&def(TEX_CUBEMAP), &options(0b10, TextureDim::Cube));
    assert!(!other.ssr);
}

fn flat_view() -> View {
    View {
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        tangent: [1.0, 1.0],
        centre: [0.0, 0.0],
        depth_scale: 16.0,
        rect: [0.0, 0.0, 64.0, 64.0],
        near: 0.05,
        march: March::default(),
    }
}

/// A water pass: stage 0 the planar mirror (a plain projective 2D fetch of
/// target 0x15), stage 1 the cube, the output the cube's stage.
fn water_def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_CUBEMAP, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T1),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn water_options(ssr_planar: u8) -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), Some(TextureDim::Cube), None, None],
        ssr: 0b10,
        ssr_planar,
        ..Default::default()
    }
}

/// Under Full a water pass (a planar stage beside the cube) answers a miss
/// with the mirror's fetch; a layer-8 pass with no planar stage keeps the
/// cube.
#[test]
fn a_water_pass_falls_back_to_the_planar_mirror_and_another_to_the_cube() {
    let water = psh::translate(&water_def(), &water_options(0b01));
    assert!(water.warnings.is_empty(), "{:?}", water.warnings);
    common::check(&water.module());
    let m = water.module();
    assert!(m.contains("fn xps_ssr_fetch_planar(cube: vec4f, planar: vec4f, r: vec3f)"), "{m}");
    assert!(m.contains("t1 = xps_ssr_fetch_planar(textureSampleBias(xps_tex1, xps_samp1, i.t1.xyz"), "{m}");
    // The mirror is stage 0's own fetch, at stage 0's coordinates.
    assert!(m.contains("textureSampleBias(xps_tex0, xps_samp0, (i.t0.xy / i.t0.w) * xps.tex_scale[0].xy"), "{m}");
    // The march still runs first and a hit still wins.
    assert!(m.contains("let h = xps_ssr_trace(r);\n    var c = mix(select(cube.rgb, planar.rgb, xps_ssr.reach.w > 0.5), h.rgb, h.a);"), "{m}");
    // The mirror answers only where the view says it has one (`reach.w`).
    let on = View { march: March { planar: true, ..March::default() }, ..flat_view() }.to_bytes();
    let off = View { march: March::default(), ..flat_view() }.to_bytes();
    let w = |b: &[u8]| f32::from_le_bytes(b[108..112].try_into().unwrap());
    assert_eq!((w(&on), w(&off)), (1.0, 0.0), "reach.w is the planar gate, off by default");

    let other = psh::translate(&water_def(), &water_options(0));
    let m = other.module();
    assert!(!m.contains("xps_ssr_fetch_planar"), "{m}");
    assert!(m.contains("t1 = xps_ssr_fetch(textureSampleBias(xps_tex1, xps_samp1, i.t1.xyz"), "{m}");
    assert!(m.contains("mix(cube.rgb, h.rgb, h.a)"), "{m}");

    // A planar bit on a stage that is not a plain 2D fetch, or in a program
    // that marks no cube, is no bit.
    let on_cube = psh::translate(&water_def(), &water_options(0b10));
    assert!(!on_cube.module().contains("xps_ssr_fetch_planar"));
    let unmarked = PixelOptions { ssr: 0, ..water_options(0b01) };
    assert_eq!(
        psh::translate(&water_def(), &unmarked).module(),
        psh::translate(&water_def(), &PixelOptions { ssr_planar: 0, ..unmarked }).module()
    );
    // Left out of persisted keys at zero.
    assert!(!serde_json::to_string(&water_options(0)).unwrap().contains("ssr_planar"));
}

/// The stages a caller marks are the ones that fetch a cube reflection.
#[test]
fn the_reflection_stages_are_the_cube_fetches() {
    let cube = [Some(TextureDim::Cube), None, None, None];
    assert_eq!(ssr::reflection_stages(&def(TEX_CUBEMAP), cube), 0b0001);
    assert_eq!(ssr::reflection_stages(&def(TEX_PROJECT3D), cube), 0b0001, "a projective mode with a cube bound");
    assert_eq!(ssr::reflection_stages(&def(TEX_PROJECT2D), [Some(TextureDim::D2), None, None, None]), 0);
    assert_eq!(ssr::reflection_stages(&def(TEX_CUBEMAP), [None; 4]), 0, "no texture bound");
    // The bit a caller takes from it is the one the translation honours.
    let mask = ssr::reflection_stages(&def(TEX_CUBEMAP), cube);
    assert!(psh::translate(&def(TEX_CUBEMAP), &options(mask, TextureDim::Cube)).ssr);
}

#[test]
fn the_view_uniform_is_the_size_the_shader_declares() {
    let view = View {
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        tangent: [1.0, 1.0],
        centre: [0.0, 0.0],
        depth_scale: 16.0,
        rect: [0.0, 0.0, 64.0, 64.0],
        near: 0.05,
        march: March::default(),
    };
    let bytes = view.to_bytes();
    assert_eq!(bytes.len(), ssr::UNIFORM_SIZE);
    // XpsSsr: basis (3), proj, rect, march, reach, spare: eight vec4f.
    assert_eq!(bytes.len(), 8 * 16);
    let f = |at: usize| f32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().unwrap());
    assert_eq!([f(12), f(13), f(14), f(15)], [1.0, 1.0, 16.0, 0.05]);
    assert_eq!([f(20), f(21)], [32.0, 4.0], "steps and bisections");
    assert_eq!(f(24), March::default().distance);
    assert_eq!(f(26), 0.0, "glass is off in the default march (retail)");
    let glass = View { march: March { glass: 1.5, ..March::default() }, ..view }.to_bytes();
    assert_eq!(f32::from_le_bytes(glass[104..108].try_into().unwrap()), 1.5, "reach.z");
}

// --- The GPU run ---

const SIZE: u32 = 64;
/// The view-space depth of a full depth texel.
const SCALE: f32 = 16.0;
/// The mirror's own view-space depth.
const MIRROR_W: f32 = 4.0;
/// The depth full scale the pass's uniform holds (`PixelUniforms`'s
/// default `depth.x`, D24's).
const ZS: f32 = 16_777_215.0;
/// The mirror's clip w, as the vertex stage makes it: the view-space
/// depth in W-buffer units (`depth * zs / far`, `ViewInputs::from_camera`),
/// which the fragment's `position.w` is the reciprocal of and the depth
/// copy's texel is `w / zs` of.
const MIRROR_CLIP_W: f32 = MIRROR_W * ZS / SCALE;

const FULLSCREEN: &str = r#"
fn xt_corner(n: u32) -> vec2f {
    let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
    return p[n];
}
"#;

/// The scene, drawn once into a colour and a depth copy: a green wall at
/// depth 8 and, where `BOX` is, a red box at depth 6.
fn scene_source(box_ndc: [f32; 4]) -> String {
    format!(
        r#"{FULLSCREEN}
struct Out {{ @location(0) colour: vec4f, @builtin(frag_depth) depth: f32 }}
@vertex fn scene_vs(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {{
    return vec4f(xt_corner(n), 0.0, 1.0);
}}
@fragment fn scene_fs(@builtin(position) p: vec4f) -> Out {{
    let ndc = vec2f(p.x / {SIZE}.0 * 2.0 - 1.0, 1.0 - p.y / {SIZE}.0 * 2.0);
    let box = ndc.x > {:?} && ndc.x < {:?} && ndc.y > {:?} && ndc.y < {:?};
    let colour = select(vec4f(0.0, 1.0, 0.0, 1.0), vec4f(1.0, 0.0, 0.0, 1.0), box);
    return Out(colour, select(8.0, 6.0, box) / {SCALE:?});
}}
"#,
        box_ndc[0], box_ndc[1], box_ndc[2], box_ndc[3]
    )
}

/// The mirror: every fragment at view depth [`MIRROR_W`] fetching the cube
/// along `ray`.
fn mirror_source(module: &str, marks: bool, ray: [f32; 3]) -> String {
    let store = if marks { "xps_frag = p;" } else { "" };
    format!(
        r#"{module}{FULLSCREEN}
@vertex fn mirror_vs(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {{
    return vec4f(xt_corner(n) * {MIRROR_CLIP_W:?}, 0.5, {MIRROR_CLIP_W:?});
}}
@fragment fn mirror_fs(@builtin(position) p: vec4f) -> @location(0) vec4f {{
    {store}
    let z = vec4f(0.0);
    return xps_program(XpsInputs(z, z, z, z, vec4f({:?}, {:?}, {:?}, 1.0), z, z, z, 0.0, true)).color;
}}
"#,
        ray[0], ray[1], ray[2]
    )
}

struct Scene {
    colour: wgpu::TextureView,
    depth: wgpu::TextureView,
}

fn draw_scene(gpu: &common::Gpu, box_ndc: [f32; 4]) -> Scene {
    let d = &gpu.device;
    let src = scene_source(box_ndc);
    common::check(&src);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let size = wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let colour = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let depth = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("scene_vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("scene_fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let colour_view = colour.create_view(&Default::default());
    let depth_view = depth.create_view(&Default::default());
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit([enc.finish()]);
    Scene { colour: colour_view, depth: depth_view }
}

/// The mirror drawn over the scene's copies: the pixel at `(x, y)` as
/// RGBA8.
fn mirror_pixel(gpu: &common::Gpu, scene: &Scene, ssr_bit: u8, ray: [f32; 3], at: (u32, u32)) -> [u8; 4] {
    let d = &gpu.device;
    let ps = psh::translate(&def(TEX_CUBEMAP), &options(ssr_bit, TextureDim::Cube));
    let src = mirror_source(&ps.module(), ps.ssr, ray);
    common::check(&src);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("mirror_vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("mirror_fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let uniform = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &PixelUniforms::default().to_bytes(),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let group0 = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[wgpu::BindGroupEntry { binding: 1, resource: uniform.as_entire_binding() }],
    });
    // A blue cube on every face.
    let cube = gpu.texture(wgpu::TextureViewDimension::Cube, [1, 1, 6], &[[0, 0, 255, 255]; 6]);
    let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    let group1 = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cube) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
        ],
    });
    let view = View {
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        tangent: [1.0, 1.0],
        centre: [0.0, 0.0],
        depth_scale: SCALE,
        rect: [0.0, 0.0, SIZE as f32, SIZE as f32],
        near: 0.05,
        march: March::default(),
    };
    let view_buffer = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: &view.to_bytes(),
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let group2 = ps.ssr.then(|| {
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(ssr::GROUP),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: ssr::COLOUR_BINDING,
                    resource: wgpu::BindingResource::TextureView(&scene.colour),
                },
                wgpu::BindGroupEntry {
                    binding: ssr::DEPTH_BINDING,
                    resource: wgpu::BindingResource::TextureView(&scene.depth),
                },
                wgpu::BindGroupEntry { binding: ssr::VIEW_BINDING, resource: view_buffer.as_entire_binding() },
            ],
        })
    });
    let size = wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 };
    let target = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());
    let pitch = (4 * SIZE).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let readback = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(pitch * SIZE),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group0, &[]);
        pass.set_bind_group(1, &group1, &[]);
        if let Some(g) = &group2 {
            pass.set_bind_group(ssr::GROUP, g, &[]);
        }
        pass.draw(0..3, 0..1);
    }
    enc.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(pitch), rows_per_image: Some(SIZE) },
        },
        size,
    );
    gpu.queue.submit([enc.finish()]);
    let slice = readback.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("mapped");
    let o = (at.1 * pitch + at.0 * 4) as usize;
    [data[o], data[o + 1], data[o + 2], data[o + 3]]
}

/// A mirror fragment at ndc `(0.3, 0)`: pixel (41, 32) of the 64 by 64
/// target.
const MIRROR_AT: (u32, u32) = (41, 32);

/// A box in front of the mirror's ray shows in it; with the box off screen
/// the ray leaves the screen and the cube shows; with the bit off the cube
/// shows whatever the screen holds.
#[test]
fn a_box_in_front_of_a_mirror_shows_in_it_and_off_screen_the_cube_does() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const RED: [u8; 4] = [255, 0, 0, 255];
    // The box at ndc x 0.1 to 0.25, depth 6, ahead of the mirror at depth 4.
    let on_screen = draw_scene(&gpu, [0.1, 0.25, -0.2, 0.2]);
    // The same box beyond the right edge of the view.
    let off_screen = draw_scene(&gpu, [1.2, 1.4, -0.2, 0.2]);

    // Straight ahead, the ray meets the box.
    let ahead = [0.0, 0.0, 1.0];
    assert_eq!(mirror_pixel(&gpu, &on_screen, 1, ahead, MIRROR_AT), RED, "the box in the mirror");
    // Toward where the box is, with the box off screen: the ray leaves the
    // view on the right and the cube answers.
    let toward = [1.0, 0.0, 0.05];
    assert_eq!(mirror_pixel(&gpu, &off_screen, 1, toward, MIRROR_AT), BLUE, "the cube, the box off screen");
    // Away from the camera's view of anything: the ray leaves at once.
    let left = [-1.0, 0.0, 0.05];
    assert_eq!(mirror_pixel(&gpu, &on_screen, 1, left, MIRROR_AT), BLUE, "a ray that leaves the screen");
    // Pointing at the camera: the cube.
    let back = [0.0, 0.0, -1.0];
    assert_eq!(mirror_pixel(&gpu, &on_screen, 1, back, MIRROR_AT), BLUE, "a ray at the camera");
    // Retail: the bit off, the cube whatever the screen holds.
    assert_eq!(mirror_pixel(&gpu, &on_screen, 0, ahead, MIRROR_AT), BLUE, "retail ignores the screen");
    // A ray that passes the box meets the wall behind it, which is on screen.
    let wall = mirror_pixel(&gpu, &off_screen, 1, ahead, MIRROR_AT);
    assert_eq!(wall, [0, 255, 0, 255], "the wall the ray reaches");
}

/// The march's steps, bisections and stride are the uniform's, not the
/// shader's: a caller sets the cost per view.
#[test]
fn the_march_cost_is_in_the_uniform() {
    let one = March { steps: 1, ..March::default() };
    let view = View {
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        tangent: [1.0, 1.0],
        centre: [0.0, 0.0],
        depth_scale: SCALE,
        rect: [0.0, 0.0, SIZE as f32, SIZE as f32],
        near: 0.05,
        march: one,
    };
    let bytes = view.to_bytes();
    let f = |at: usize| f32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().unwrap());
    assert_eq!(f(20), 1.0);
    assert!(March::default().steps > 1);
    // The stride never drops below a pixel, whatever the caller asks.
    let fine = View { march: March { stride: 0.0, ..one }, ..view };
    let bytes = fine.to_bytes();
    assert_eq!(f32::from_le_bytes(bytes[88..92].try_into().unwrap()), 1.0);
}
