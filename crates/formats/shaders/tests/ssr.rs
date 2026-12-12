//! Screen-space reflections for cube fetches (`PixelOptions::ssr`,
//! docs/engine/native-render/post/graphics-options.md, "Reflections"): the module of a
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
    // XpsSsr: basis (3), proj, rect, march, reach, centre, the lake row
    // only a lake program's struct declares, and the probe's two rows only
    // a probe program's declares: eleven vec4f.
    assert_eq!(bytes.len(), 11 * 16);
    assert!(bytes[128..].iter().all(|b| *b == 0), "no lake mirrors and no probe by default");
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
    draw_scene_source(gpu, &scene_source(box_ndc))
}

/// A scene drawn by `src` (a `scene_vs`, a `scene_fs`) into a colour and
/// a depth copy.
fn draw_scene_source(gpu: &common::Gpu, src: &str) -> Scene {
    let d = &gpu.device;
    common::check(src);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.to_string().into()),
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
    let ps = psh::translate(&def(TEX_CUBEMAP), &options(ssr_bit, TextureDim::Cube));
    let view = View {
        basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        tangent: [1.0, 1.0],
        centre: [0.0, 0.0],
        depth_scale: SCALE,
        rect: [0.0, 0.0, SIZE as f32, SIZE as f32],
        near: 0.05,
        march: March::default(),
    };
    draw_mirror(gpu, scene, &ps, ray, &view.to_bytes(), None, at)
}

/// The program `ps` drawn as the mirror over the scene's copies with the
/// view uniform `view_bytes` and, for a lake program, the two lake mirrors:
/// the pixel at `(x, y)` as RGBA8.
fn draw_mirror(
    gpu: &common::Gpu,
    scene: &Scene,
    ps: &psh::PixelShader,
    ray: [f32; 3],
    view_bytes: &[u8],
    lakes: Option<[&wgpu::TextureView; 2]>,
    at: (u32, u32),
) -> [u8; 4] {
    draw_mirror_with(gpu, scene, ps, ray, view_bytes, lakes, None, at)
}

/// [`draw_mirror_full`] with no probe bound.
#[allow(clippy::too_many_arguments)]
fn draw_mirror_with(
    gpu: &common::Gpu,
    scene: &Scene,
    ps: &psh::PixelShader,
    ray: [f32; 3],
    view_bytes: &[u8],
    lakes: Option<[&wgpu::TextureView; 2]>,
    images: Option<[&wgpu::TextureView; 2]>,
    at: (u32, u32),
) -> [u8; 4] {
    draw_mirror_full(gpu, scene, ps, ray, view_bytes, lakes, images, None, at)
}

/// [`draw_mirror`] with stages 0 and 1 bound to the 2D `images` (a pool's
/// bump map and reflection image) in place of the blue cube at stage 0,
/// and, for a probe program, the probe's cube.
#[allow(clippy::too_many_arguments)]
fn draw_mirror_full(
    gpu: &common::Gpu,
    scene: &Scene,
    ps: &psh::PixelShader,
    ray: [f32; 3],
    view_bytes: &[u8],
    lakes: Option<[&wgpu::TextureView; 2]>,
    images: Option<[&wgpu::TextureView; 2]>,
    probe: Option<&wgpu::TextureView>,
    at: (u32, u32),
) -> [u8; 4] {
    let image = draw_mirror_image(gpu, scene, ps, &mirror_source(&ps.module(), ps.ssr, ray), view_bytes, lakes, images, probe);
    let o = ((at.1 * SIZE + at.0) * 4) as usize;
    [image[o], image[o + 1], image[o + 2], image[o + 3]]
}

/// The mirror `src` (a `mirror_vs`, a `mirror_fs`) drawn over the scene's
/// copies with `ps`'s bindings: the whole target as RGBA8 rows.
#[allow(clippy::too_many_arguments)]
fn draw_mirror_image(
    gpu: &common::Gpu,
    scene: &Scene,
    ps: &psh::PixelShader,
    src: &str,
    view_bytes: &[u8],
    lakes: Option<[&wgpu::TextureView; 2]>,
    images: Option<[&wgpu::TextureView; 2]>,
    probe: Option<&wgpu::TextureView>,
) -> Vec<u8> {
    let d = &gpu.device;
    common::check(src);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(src.to_string().into()),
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
    let group1 = match images {
        None => d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cube) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        }),
        Some([bump, image]) => d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(1),
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(bump) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(image) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&sampler) },
            ],
        }),
    };
    let view_buffer = d.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: None,
        contents: view_bytes,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let group2 = ps.ssr.then(|| {
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: ssr::COLOUR_BINDING,
                resource: wgpu::BindingResource::TextureView(&scene.colour),
            },
            wgpu::BindGroupEntry {
                binding: ssr::DEPTH_BINDING,
                resource: wgpu::BindingResource::TextureView(&scene.depth),
            },
            wgpu::BindGroupEntry { binding: ssr::VIEW_BINDING, resource: view_buffer.as_entire_binding() },
        ];
        for (binding, view) in ssr::LAKE_BINDINGS.into_iter().zip(lakes.into_iter().flatten()) {
            entries.push(wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(view) });
        }
        if let Some(probe) = probe {
            entries.push(wgpu::BindGroupEntry { binding: ssr::PROBE_BINDING, resource: wgpu::BindingResource::TextureView(probe) });
            entries.push(wgpu::BindGroupEntry { binding: ssr::PROBE_SAMPLER_BINDING, resource: wgpu::BindingResource::Sampler(&sampler) });
        }
        d.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &pipeline.get_bind_group_layout(ssr::GROUP),
            entries: &entries,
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
    let mut image = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for row in 0..SIZE {
        let o = (row * pitch) as usize;
        image.extend_from_slice(&data[o..o + (SIZE * 4) as usize]);
    }
    image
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

// --- The march against its reference ---

/// The march as it was before its walk was pipelined (a texel read at
/// each step's own test): the reference the new march must agree with on
/// every ray.
const REFERENCE_TRACE: &str = r#"
fn xps_ssr_trace(r: vec3f) -> vec4f {
    if (xps_ssr.march.x < 1.0) { return vec4f(0.0); }
    let rect = xps_ssr.rect;
    let w0 = xps_ssr_frag_depth();
    let ndc = vec2f((xps_frag.x - rect.x) / rect.z * 2.0 - 1.0, 1.0 - (xps_frag.y - rect.y) / rect.w * 2.0);
    let c = ndc + xps_ssr.centre.xy;
    let p0 = vec3f(c.x * xps_ssr.proj.x * w0, c.y * xps_ssr.proj.y * w0, w0);
    var d = vec3f(dot(xps_ssr.basis[0].xyz, r), dot(xps_ssr.basis[1].xyz, r), dot(xps_ssr.basis[2].xyz, r));
    let len = length(d);
    if (len < 1e-5 || w0 <= xps_ssr.proj.w) { return vec4f(0.0); }
    d = d / len;
    var reach = xps_ssr.reach.x;
    if (d.z < 0.0) { reach = min(reach, (p0.z - xps_ssr.proj.w) / -d.z); }
    if (reach <= 0.0) { return vec4f(0.0); }
    let p1 = p0 + d * reach;
    let s0 = xps_frag.xy;
    let s1 = xps_ssr_pixel(p1);
    let k0 = 1.0 / p0.z;
    let k1 = 1.0 / p1.z;
    let span = s1 - s0;
    let stride = xps_ssr.march.z;
    // The part of the ray the viewport holds, as a fraction of the segment.
    let far_edge = select(rect.xy, rect.xy + rect.zw, span >= vec2f(0.0));
    let leave = (far_edge - s0) / select(span, vec2f(1.0), abs(span) < vec2f(1e-6));
    let tmax = min(1.0, min(select(leave.x, 1.0, abs(span.x) < 1e-6), select(leave.y, 1.0, abs(span.y) < 1e-6)));
    let count = clamp(ceil(max(abs(span.x), abs(span.y)) * tmax / stride), 1.0, xps_ssr.march.x);
    let thickness = xps_ssr.march.w;
    var lo = 0.0;
    var front = true;
    var z_prev = p0.z;
    for (var i = 1.0; i <= count; i += 1.0) {
        let t = tmax * i / count;
        let s = s0 + span * t;
        if (s.x < rect.x || s.y < rect.y || s.x >= rect.x + rect.z || s.y >= rect.y + rect.w) {
            return vec4f(0.0);
        }
        let z = 1.0 / (k0 + (k1 - k0) * t);
        let behind = z - xps_ssr_scene(s);
        // A ray that was in front of the surface and is now behind it
        // crossed it within the step; one already behind it hits only a
        // surface it is close to.
        let reach_behind = select(thickness, max(thickness, abs(z - z_prev)), front);
        if (behind > 0.01 + 0.001 * z && behind < reach_behind) {
            var a = lo;
            var b = t;
            for (var j = 0.0; j < xps_ssr.march.y; j += 1.0) {
                let m = 0.5 * (a + b);
                let zm = 1.0 / (k0 + (k1 - k0) * m);
                if (zm - xps_ssr_scene(s0 + span * m) > 0.0) { b = m; } else { a = m; }
            }
            let hit = s0 + span * b;
            let edge = min(min(hit.x - rect.x, rect.x + rect.z - hit.x), min(hit.y - rect.y, rect.y + rect.w - hit.y));
            let size = vec2i(textureDimensions(xps_ssr_colour, 0));
            let c = textureLoad(xps_ssr_colour, clamp(vec2i(floor(hit)), vec2i(0), size - 1), 0);
            return vec4f(c.rgb, clamp(edge / max(xps_ssr.reach.y, 1.0), 0.0, 1.0));
        }
        front = behind <= 0.0;
        if (front) { lo = t; }
        z_prev = z;
    }
    return vec4f(0.0);
}
"#;

/// The module with its `xps_ssr_trace` replaced by [`REFERENCE_TRACE`].
fn with_reference_trace(module: &str) -> String {
    let from = module.find("fn xps_ssr_trace(").expect("the march");
    let to = module.find("// The Fresnel term").expect("the march's end");
    format!("{}{}\n\n{}", &module[..from], REFERENCE_TRACE.trim(), &module[to..])
}

/// A floor under the camera (y = -1, depth 1 / -ndc.y, nearer than the
/// wall's 8), a wall at depth 8 and a pillar at depth 5 across the middle
/// right: the colour holds the texel (red x, green y) and the surface
/// (blue 255 floor, 160 wall, 64 pillar), so two marches that hit the
/// same texel draw the same pixel.
fn world_scene_source() -> String {
    format!(
        r#"{FULLSCREEN}
struct Out {{ @location(0) colour: vec4f, @builtin(frag_depth) depth: f32 }}
@vertex fn scene_vs(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {{
    return vec4f(xt_corner(n), 0.0, 1.0);
}}
@fragment fn scene_fs(@builtin(position) p: vec4f) -> Out {{
    let ndc = vec2f(p.x / {SIZE}.0 * 2.0 - 1.0, 1.0 - p.y / {SIZE}.0 * 2.0);
    var depth = 8.0;
    var kind = 160.0 / 255.0;
    let floor_depth = 1.0 / max(-ndc.y, 1e-3);
    if (ndc.y < 0.0 && floor_depth < depth) {{ depth = floor_depth; kind = 1.0; }}
    if (ndc.x > 0.2 && ndc.x < 0.5 && ndc.y > -0.5 && ndc.y < 0.6) {{ depth = 5.0; kind = 64.0 / 255.0; }}
    return Out(vec4f(floor(p.x) / {SIZE}.0, floor(p.y) / {SIZE}.0, kind, 1.0), depth / {SCALE:?});
}}
"#
    )
}

/// The mirror with a ray of its own at every pixel (`mode` 0 sweeps the
/// front and the sides, 1 the forward cone steeply up and down).
fn ray_grid_source(module: &str, mode: u32) -> String {
    format!(
        r#"{module}{FULLSCREEN}
@vertex fn mirror_vs(@builtin(vertex_index) n: u32) -> @builtin(position) vec4f {{
    return vec4f(xt_corner(n) * {MIRROR_CLIP_W:?}, 0.5, {MIRROR_CLIP_W:?});
}}
@fragment fn mirror_fs(@builtin(position) p: vec4f) -> @location(0) vec4f {{
    xps_frag = p;
    let u = floor(p.x) / {SIZE}.0 - 0.5;
    let v = floor(p.y) / {SIZE}.0 - 0.5;
    let wide = {mode}u == 0u;
    let a = u * select(1.0, 3.8, wide);
    let e = v * select(2.6, 2.4, wide);
    let ray = vec3f(sin(a) * cos(e), sin(e), cos(a) * cos(e));
    let z = vec4f(0.0);
    return xps_program(XpsInputs(z, z, z, z, vec4f(ray, 1.0), z, z, z, 0.0, true)).color;
}}
"#
    )
}

/// The march finds the same hit as the reference for a grid of rays from
/// every mirror pixel over a floor, a wall and a pillar: the same texel of
/// the same surface, or none, at every pixel; under the default cost and
/// under a coarse one.
#[test]
fn the_march_finds_the_hits_its_reference_does() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let scene = draw_scene_source(&gpu, &world_scene_source());
    let ps = psh::translate(&def(TEX_CUBEMAP), &options(1, TextureDim::Cube));
    let new = ps.module();
    let old = with_reference_trace(&new);
    assert_ne!(old, new, "the reference replaced the march");
    for march in [March::default(), March { steps: 12, refine: 2, stride: 3.0, thickness: 0.5, ..March::default() }] {
        let view = View {
            basis: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            tangent: [1.0, 1.0],
            centre: [0.0, 0.0],
            depth_scale: SCALE,
            rect: [0.0, 0.0, SIZE as f32, SIZE as f32],
            near: 0.05,
            march,
        };
        let bytes = view.to_bytes();
        for mode in [0, 1] {
            let want = draw_mirror_image(&gpu, &scene, &ps, &ray_grid_source(&old, mode), &bytes, None, None, None);
            let got = draw_mirror_image(&gpu, &scene, &ps, &ray_grid_source(&new, mode), &bytes, None, None, None);
            let differing = want.chunks(4).zip(got.chunks(4)).filter(|(a, b)| a != b).count();
            assert_eq!(differing, 0, "{march:?} mode {mode}: pixels whose hit differs from the reference");
            // The grid is not all hits or all misses.
            let cube = want.chunks(4).filter(|p| p[..3] == [0, 0, 255]).count();
            if march == March::default() {
                let hits = want.len() / 4 - cube;
                assert!(hits > 100 && cube > 100, "mode {mode}: {hits} rays hit, {cube} miss");
            }
        }
    }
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

// --- The lake mirrors (`PixelOptions::ssr_mirror`) ---

fn lake_options(ssr: u8, ssr_mirror: bool) -> PixelOptions {
    PixelOptions { ssr_mirror, ..options(ssr, TextureDim::Cube) }
}

/// Without the bit a marked program is the one it always was: the goldens
/// of the march hold, the module declares no mirror, and the bit is left
/// out of persisted keys. The bit on a program that marks no cube is no
/// bit.
#[test]
fn a_program_without_the_lake_bit_is_unchanged() {
    for ssr in [0, 1] {
        let plain = psh::translate(&def(TEX_CUBEMAP), &options(ssr, TextureDim::Cube)).module();
        assert_eq!(plain, psh::translate(&def(TEX_CUBEMAP), &lake_options(ssr, false)).module());
        assert!(!plain.contains("xps_ssr_lake"), "{plain}");
        assert!(!plain.contains("lake: vec4f"), "{plain}");
    }
    let unmarked = psh::translate(&def(TEX_CUBEMAP), &lake_options(0, true)).module();
    assert_eq!(unmarked, psh::translate(&def(TEX_CUBEMAP), &options(0, TextureDim::Cube)).module());
    assert!(!serde_json::to_string(&lake_options(1, false)).unwrap().contains("ssr_mirror"));
    assert!(serde_json::to_string(&lake_options(1, true)).unwrap().contains("ssr_mirror"));
}

/// With the bit the marked fetch is the lake's: the march first, then the
/// view's mirror, then the cube; the struct gains its lake row and the
/// group its two mirrors. A water pass with the ocean's planar stage keeps
/// that stage's fallback.
#[test]
fn a_lake_pass_falls_back_to_the_views_mirror() {
    golden("ssr_lake.wgsl", &{
        let ps = psh::translate(&def(TEX_CUBEMAP), &lake_options(1, true));
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        common::check(&ps.module());
        ps.module()
    });
    let ps = psh::translate(&def(TEX_CUBEMAP), &lake_options(1, true));
    assert!(ps.ssr);
    let m = ps.module();
    assert!(m.contains("    centre: vec4f,\n    lake: vec4f,\n}"), "{m}");
    assert!(m.contains("@group(2) @binding(3) var xps_ssr_lake0: texture_2d<f32>;"), "{m}");
    assert!(m.contains("@group(2) @binding(4) var xps_ssr_lake1: texture_2d<f32>;"), "{m}");
    assert!(m.contains("t0 = xps_ssr_fetch_lake(textureSampleBias(xps_tex0, xps_samp0, i.t0.xyz"), "{m}");
    assert!(m.contains("if (lake.z > 0.5 && h.a < 1.0) {") && m.contains("    c = mix(c, h.rgb, h.a);"), "{m}");
    let ocean = psh::translate(&water_def(), &PixelOptions { ssr_mirror: true, ..water_options(0b01) }).module();
    assert!(ocean.contains("xps_ssr_fetch_planar(") && !ocean.contains("xps_ssr_lake"), "{ocean}");
    // The lake row: the heights, the count, the distortion; the camera's
    // height in `centre.z`.
    let lakes = ssr::Lakes { heights: [2.0, -1.0], count: 2, eye_z: 9.0, distortion: ssr::LAKE_DISTORTION };
    let bytes = flat_view().to_bytes_with(&lakes);
    let f = |at: usize| f32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().unwrap());
    assert_eq!(f(30), 9.0, "centre.z");
    assert_eq!([f(32), f(33), f(34), f(35)], [2.0, -1.0, 2.0, ssr::LAKE_DISTORTION]);
    let too_many = flat_view().to_bytes_with(&ssr::Lakes { count: 7, ..lakes });
    assert_eq!(f32::from_le_bytes(too_many[136..140].try_into().unwrap()), 2.0, "at most two");
}

/// A pixel of the far side of a lake seen from above: the camera looks
/// down at the water, a tall box stands above and behind the top of the
/// screen, so it is off screen and the march cannot find it, but the
/// view's lake mirror (drawn from the camera reflected about the water)
/// holds it at that pixel. Planar (no march steps) and Full (a march that
/// misses) take the box's colour; Retail (no mirror) the cube.
#[test]
fn a_lakes_far_side_shows_the_box_above_the_screen_and_retail_the_cube() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const BOX: [u8; 4] = [255, 255, 0, 255];
    const WATER: [u8; 4] = [40, 40, 40, 255];
    // The far side of the water is the top of the screen.
    const FAR: (u32, u32) = (41, 6);
    // The mirror target as the frame graph draws it: the box's reflection
    // over the top rows of the view, the rest the water's own clear.
    let texels: Vec<[u8; 4]> = (0..SIZE * SIZE).map(|n| if n / SIZE < 20 { BOX } else { WATER }).collect();
    let mirror = gpu.texture(wgpu::TextureViewDimension::D2, [SIZE, SIZE, 1], &texels);
    let other = gpu.texture(wgpu::TextureViewDimension::D2, [1, 1, 1], &[WATER]);
    // The flat water's reflection of the view ray through that pixel: no
    // lean, so the mirror is read at the pixel itself. World up is the
    // basis' third column, (0, 0, 1).
    let ndc = [(FAR.0 as f32 + 0.5) / SIZE as f32 * 2.0 - 1.0, 1.0 - (FAR.1 as f32 + 0.5) / SIZE as f32 * 2.0];
    let n = (ndc[0] * ndc[0] + ndc[1] * ndc[1] + 1.0).sqrt();
    let ray = [ndc[0] / n, ndc[1] / n, -1.0 / n];
    let lake = psh::translate(&def(TEX_CUBEMAP), &lake_options(1, true));
    let scene = draw_scene(&gpu, [1.2, 1.4, -0.2, 0.2]);
    let view = |march: March, count: u32| {
        let lakes = ssr::Lakes { heights: [MIRROR_W, 1000.0], count, eye_z: 0.0, distortion: ssr::LAKE_DISTORTION };
        View { march, ..flat_view_at(SCALE) }.to_bytes_with(&lakes)
    };
    let planar = view(March { steps: 0, ..March::default() }, 1);
    let full = view(March::default(), 1);
    let retail = view(March { steps: 0, ..March::default() }, 0);
    assert_eq!(draw_mirror(&gpu, &scene, &lake, ray, &planar, Some([&mirror, &other]), FAR), BOX, "Planar: the box");
    assert_eq!(draw_mirror(&gpu, &scene, &lake, ray, &full, Some([&mirror, &other]), FAR), BOX, "Full: the march misses, the box");
    assert_eq!(draw_mirror(&gpu, &scene, &lake, ray, &retail, Some([&mirror, &other]), FAR), BLUE, "Retail: the cube");
    // The second mirror answers for a fragment nearer its height.
    let second = {
        let lakes = ssr::Lakes { heights: [1000.0, MIRROR_W], count: 2, eye_z: 0.0, distortion: ssr::LAKE_DISTORTION };
        View { march: March { steps: 0, ..March::default() }, ..flat_view_at(SCALE) }.to_bytes_with(&lakes)
    };
    assert_eq!(draw_mirror(&gpu, &scene, &lake, ray, &second, Some([&other, &mirror]), FAR), BOX, "the nearer plane's mirror");
}

/// [`flat_view`] over the GPU run's target, with `scale` its depth scale.
fn flat_view_at(scale: f32) -> View {
    View { depth_scale: scale, rect: [0.0, 0.0, SIZE as f32, SIZE as f32], ..flat_view() }
}

// --- The pools (`PixelOptions::ssr_pool`) ---

/// A pool's pass as `water_pool` has it: stage 0 the bump map, stage 1 the
/// reflection image read through the bump, the output stage 1.
fn pool_def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_BUMPENVMAP, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T1),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn pool_options(ssr_pool: u8) -> PixelOptions {
    PixelOptions { texture_dims: [Some(TextureDim::D2), Some(TextureDim::D2), None, None], ssr_pool, ..Default::default() }
}

/// Without the bit a pool's program is the one it always was; with it the
/// bump-mapped image takes the march and the lake mirror first, and the
/// module reads the march's group with the mirrors. The bit on a stage
/// that is not bump-mapped (the bump map's own) is no bit.
#[test]
fn a_pools_reflection_image_falls_back_from_the_views_mirror() {
    let plain = psh::translate(&pool_def(), &pool_options(0));
    assert!(!plain.ssr);
    assert!(!plain.module().contains("xps_ssr"), "{}", plain.module());
    assert_eq!(psh::translate(&pool_def(), &pool_options(0b01)).module(), plain.module(), "stage 0 is not bump-mapped");
    assert!(!serde_json::to_string(&pool_options(0)).unwrap().contains("ssr_pool"));
    golden("ssr_pool.wgsl", &{
        let ps = psh::translate(&pool_def(), &pool_options(0b10));
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        common::check(&ps.module());
        ps.module()
    });
    let ps = psh::translate(&pool_def(), &pool_options(0b10));
    assert!(ps.ssr, "the module reads group 2");
    let m = ps.module();
    assert!(m.contains("@group(2) @binding(3) var xps_ssr_lake0: texture_2d<f32>;"), "{m}");
    assert!(m.contains("t1 = xps_ssr_fetch_pool(textureSampleBias(xps_tex1, xps_samp1, (uv)"), "{m}");
    assert!(m.contains("xps_frag = v.position;"), "{m}");
    assert_eq!(ssr::pool_stage(&pool_def(), [Some(TextureDim::D2); 4], 0b1110), 0b10, "the first bump-mapped candidate");
    assert_eq!(ssr::pool_stage(&pool_def(), [Some(TextureDim::D2); 4], 0b0001), 0);
}

/// A pixel of the far side of a layer-15 pool seen from above, as the lake
/// test has it: a box above and behind the top of the screen is in the
/// view's lake mirror only. Planar (no march steps) and Full (a march that
/// misses) take the box's colour; Retail (no mirror) the pool's own
/// reflection image.
#[test]
fn a_pools_far_side_shows_the_box_above_the_screen_and_retail_its_image() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    const IMAGE: [u8; 4] = [255, 128, 0, 255];
    const BOX: [u8; 4] = [255, 255, 0, 255];
    const WATER: [u8; 4] = [40, 40, 40, 255];
    const FAR: (u32, u32) = (41, 6);
    let texels: Vec<[u8; 4]> = (0..SIZE * SIZE).map(|n| if n / SIZE < 20 { BOX } else { WATER }).collect();
    let mirror = gpu.texture(wgpu::TextureViewDimension::D2, [SIZE, SIZE, 1], &texels);
    let other = gpu.texture(wgpu::TextureViewDimension::D2, [1, 1, 1], &[WATER]);
    let bump = gpu.texture(wgpu::TextureViewDimension::D2, [1, 1, 1], &[[0, 0, 0, 255]]);
    let image = gpu.texture(wgpu::TextureViewDimension::D2, [1, 1, 1], &[IMAGE]);
    let pool = psh::translate(&pool_def(), &pool_options(0b10));
    let scene = draw_scene(&gpu, [1.2, 1.4, -0.2, 0.2]);
    let view = |march: March, count: u32| {
        let lakes = ssr::Lakes { heights: [MIRROR_W, 1000.0], count, eye_z: 0.0, distortion: ssr::LAKE_DISTORTION };
        View { march, ..flat_view_at(SCALE) }.to_bytes_with(&lakes)
    };
    let planar = view(March { steps: 0, ..March::default() }, 1);
    let full = view(March::default(), 1);
    let retail = view(March { steps: 0, ..March::default() }, 0);
    let images = Some([&bump, &image]);
    let lakes = Some([&mirror, &other]);
    let z = [0.0; 3];
    assert_eq!(draw_mirror_with(&gpu, &scene, &pool, z, &planar, lakes, images, FAR), BOX, "Planar: the box");
    assert_eq!(draw_mirror_with(&gpu, &scene, &pool, z, &full, lakes, images, FAR), BOX, "Full: the march misses, the box");
    assert_eq!(draw_mirror_with(&gpu, &scene, &pool, z, &retail, lakes, images, FAR), IMAGE, "Retail: the image");
}

/// A pool whose bump stage has a cube bound (Delta's `temple_pool_water`
/// on `cubemap_temple`): with the bit the cube is read along the view's
/// reflection off the water, rebuilt from the fresnel stage's coordinate
/// (`oT3`), and is the fallback after the march; the lake mirror is not
/// read. Without the bit the cube is read along the stage's bumped s and t
/// and its r.
#[test]
fn a_pools_cube_on_the_bump_stage_falls_back_last() {
    let cube_options = |ssr_pool: u8| PixelOptions {
        texture_dims: [Some(TextureDim::D2), Some(TextureDim::Cube), None, None],
        ssr_pool,
        ..Default::default()
    };
    let plain_ps = psh::translate(&pool_def(), &cube_options(0));
    assert!(plain_ps.warnings.is_empty(), "the cube is bound as it is: {:?}", plain_ps.warnings);
    let plain = plain_ps.module();
    assert!(!plain.contains("xps_ssr"), "{plain}");
    common::check(&plain);
    // Retail: the cube read along the stage's bumped s and t and its r
    // (`water_pool`'s `oT1` is the screen position, r the default 0).
    assert!(plain.contains("t1 = textureSampleBias(xps_tex1, xps_samp1, vec3f(uv, i.t1.z),"), "{plain}");
    assert_eq!(psh::translate(&pool_def(), &cube_options(0b01)).module(), plain, "stage 0 is not bump-mapped");
    let ps = psh::translate(&pool_def(), &cube_options(0b10));
    assert!(ps.ssr && ps.warnings.is_empty(), "{:?}", ps.warnings);
    let m = ps.module();
    common::check(&m);
    assert!(m.contains("let r = xps_ssr_pool_r(i.t3, bump);"), "the view from oT3: {m}");
    assert!(m.contains("t1 = xps_ssr_fetch_pool_cube(textureSampleBias(xps_tex1, xps_samp1, r,"), "{m}");
    // A 2D image keeps its own text: no cube helper.
    assert!(!psh::translate(&pool_def(), &pool_options(0b10)).module().contains("xps_ssr_pool_r"));
    assert_eq!(ssr::pool_stage(&pool_def(), [Some(TextureDim::D2), Some(TextureDim::Cube), None, None], 0b10), 0b10);

    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const FAR: (u32, u32) = (41, 6);
    let bump = gpu.texture(wgpu::TextureViewDimension::D2, [1, 1, 1], &[[0, 0, 0, 255]]);
    let cube = gpu.texture(wgpu::TextureViewDimension::Cube, [1, 1, 6], &[BLUE; 6]);
    let scene = draw_scene(&gpu, [1.2, 1.4, -0.2, 0.2]);
    let view = |march: March, count: u32| {
        let lakes = ssr::Lakes { heights: [MIRROR_W, 1000.0], count, eye_z: 0.0, distortion: ssr::LAKE_DISTORTION };
        View { march, ..flat_view_at(SCALE) }.to_bytes_with(&lakes)
    };
    let planar = view(March { steps: 0, ..March::default() }, 1);
    let full = view(March::default(), 1);
    let no_mirror = view(March { steps: 0, ..March::default() }, 0);
    let retail = [0u8; ssr::UNIFORM_SIZE];
    let images = Some([&bump, &cube]);
    // The cube pool's module reads no lake mirror, so the layout this
    // harness derives from it has no mirror bindings (the renderer's group
    // 2 layout is explicit and binds them all, `frame_graph::reflections`):
    // the views that count a mirror still answer the cube.
    let lakes: Option<[&wgpu::TextureView; 2]> = None;
    let z = [0.0; 3];
    assert_eq!(draw_mirror_with(&gpu, &scene, &ps, z, &planar, lakes, images, FAR), BLUE, "Planar: the cube, not the mirror's box");
    assert_eq!(draw_mirror_with(&gpu, &scene, &ps, z, &full, lakes, images, FAR), BLUE, "Full: the march misses, the cube");
    assert_eq!(draw_mirror_with(&gpu, &scene, &ps, z, &no_mirror, lakes, images, FAR), BLUE, "no mirror: the cube");
    assert_eq!(draw_mirror_with(&gpu, &scene, &ps, z, &retail, lakes, images, FAR), BLUE, "Retail's empty group: the cube");
}

// --- The live environment probe (`PixelOptions::ssr_probe`) ---

fn probe_options(ssr: u8, ssr_probe: bool) -> PixelOptions {
    PixelOptions { ssr_probe, ..options(ssr, TextureDim::Cube) }
}

/// Without the bit a marked program is the one it always was (the
/// goldens of the march hold), the default translation is untouched by it,
/// and the bit is left out of persisted keys. The bit on a program that
/// marks no cube is no bit; a lake's or the ocean's program keeps its own
/// fallback.
#[test]
fn a_program_without_the_probe_bit_is_unchanged() {
    for mode in [TEX_CUBEMAP, TEX_PROJECT3D] {
        for ssr in [0, 1] {
            let plain = psh::translate(&def(mode), &options(ssr, TextureDim::Cube)).module();
            assert_eq!(plain, psh::translate(&def(mode), &probe_options(ssr, false)).module());
            assert!(!plain.contains("xps_ssr_probe"), "{plain}");
        }
        let unmarked = psh::translate(&def(mode), &probe_options(0, true)).module();
        assert_eq!(unmarked, psh::translate(&def(mode), &PixelOptions { texture_dims: [Some(TextureDim::Cube), None, None, None], ..Default::default() }).module());
    }
    assert_eq!(
        psh::translate(&def(TEX_CUBEMAP), &PixelOptions { ssr_probe: true, ..Default::default() }).module(),
        psh::translate(&def(TEX_CUBEMAP), &PixelOptions::default()).module(),
        "the default translation"
    );
    assert!(!serde_json::to_string(&probe_options(1, false)).unwrap().contains("ssr_probe"));
    assert!(serde_json::to_string(&probe_options(1, true)).unwrap().contains("ssr_probe"));
    let lake = psh::translate(&def(TEX_CUBEMAP), &PixelOptions { ssr_mirror: true, ..probe_options(1, true) }).module();
    assert!(lake.contains("xps_ssr_fetch_lake(") && !lake.contains("xps_ssr_probe"), "{lake}");
    let ocean = psh::translate(&water_def(), &PixelOptions { ssr_probe: true, ..water_options(0b01) }).module();
    assert!(ocean.contains("xps_ssr_fetch_planar(") && !ocean.contains("xps_ssr_probe"), "{ocean}");
}

/// With the bit the marked fetch reads the probe where the march misses:
/// the struct gains the lake row and the probe's two rows, the group the
/// probe's cube and sampler, and the probe is sampled where the cube is.
#[test]
fn an_objects_reflection_falls_back_to_the_probe() {
    for mode in [TEX_CUBEMAP, TEX_PROJECT3D] {
        let ps = psh::translate(&def(mode), &probe_options(1, true));
        assert!(ps.ssr && ps.warnings.is_empty(), "{:?}", ps.warnings);
        let m = ps.module();
        common::check(&m);
        assert!(m.contains("    centre: vec4f,\n    lake: vec4f,\n    eye: vec4f,\n    probe: vec4f,\n}"), "{m}");
        assert!(m.contains("@group(2) @binding(5) var xps_ssr_probe: texture_cube<f32>;"), "{m}");
        assert!(m.contains("@group(2) @binding(6) var xps_ssr_probe_samp: sampler;"), "{m}");
        assert!(m.contains("t0 = xps_ssr_fetch_probe(textureSampleBias(xps_tex0, xps_samp0, i.t0.xyz"), "{m}");
        assert!(m.contains("textureSampleBias(xps_ssr_probe, xps_ssr_probe_samp, xps_ssr_probe_dir(i.t0.xyz), 0.0)"), "{m}");
    }
    let level = psh::translate(&def(TEX_CUBEMAP), &PixelOptions { explicit_lod: true, ..probe_options(1, true) });
    common::check(&level.module());
    assert!(level.module().contains("textureSampleLevel(xps_ssr_probe, xps_ssr_probe_samp,"), "{}", level.module());
    // The probe's rows: the camera with whether it is drawn, the centre
    // and the radius.
    let probe = ssr::Probe { eye: [1.0, 2.0, 3.0], drawn: true, centre: [4.0, 5.0, 6.0], radius: 7.0 };
    let bytes = flat_view().to_bytes_all(&ssr::Lakes::default(), &probe);
    let f = |at: usize| f32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().unwrap());
    assert_eq!([f(36), f(37), f(38), f(39)], [1.0, 2.0, 3.0, 1.0]);
    assert_eq!([f(40), f(41), f(42), f(43)], [4.0, 5.0, 6.0, 7.0]);
    assert_eq!(ssr::probe_direction([1.0, -2.0, 3.0]), [1.0, -2.0, -3.0]);
}

/// A live-cube level's layer-3 pass (`lightmap_env`'s shape: the
/// base map at stage 0, the reflection cube at stage 1, the normalisation
/// cube at stage 2): the native renderer marks stage 1 alone for the probe
/// (`program::probe3_scope`), so stage 2's fetch is the text it was and
/// the unmarked program is retail's.
fn lightmap_env_def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_CUBEMAP, TEX_CUBEMAP, TEX_NONE]),
        final_inputs_abcd: inputs(REG_T1, REG_T0, 0, REG_T2),
        final_inputs_efg: final_efg(0, 0, REG_T0 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn lightmap_env_options(ssr: u8, ssr_probe: bool) -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), Some(TextureDim::Cube), Some(TextureDim::Cube), None],
        ssr,
        ssr_probe,
        ..Default::default()
    }
}

#[test]
fn a_layer3_reflection_reads_the_probe_and_the_normalisation_cube_stays() {
    let text = |ssr: u8, probe: bool| {
        let ps = psh::translate(&lightmap_env_def(), &lightmap_env_options(ssr, probe));
        assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
        common::check(&ps.module());
        ps.module()
    };
    let (retail, marked) = (text(0, false), text(0b0010, true));
    golden("ssr_probe3.wgsl", &format!("// ---- lightmap_env, retail\n{retail}\n// ---- lightmap_env, stage 1 on the probe\n{marked}\n"));
    assert!(!retail.contains("xps_ssr"), "{retail}");
    assert!(marked.contains("t1 = xps_ssr_fetch_probe(textureSampleBias(xps_tex1, xps_samp1,"), "{marked}");
    assert!(!marked.contains("t2 = xps_ssr_fetch"), "the normalisation cube is not a reflection: {marked}");
    assert_eq!(marked.matches("xps_ssr_fetch_probe(").count(), 2, "one call, and its definition: {marked}");
    // Both cubes are reflection stages by their modes; the mask is what
    // leaves the engine's out.
    assert_eq!(ssr::reflection_stages(&lightmap_env_def(), [Some(TextureDim::D2), Some(TextureDim::Cube), Some(TextureDim::Cube), None]), 0b0110);
}

/// The live path equals Retail where the live image equals the cube: under
/// a level's early rows (no march steps, the probe drawn, radius 0)
/// a probe holding the material's own cube (z turned: here a blue cube, so
/// every face blue) reads what the cube does, whichever way the ray goes;
/// straight at the box on screen too, since the early rows never march.
#[test]
fn under_the_early_rows_a_probe_holding_the_cube_draws_retails_pixels() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    let faces: Vec<[u8; 4]> = [BLUE; 6].iter().flat_map(|&c| [c; 256]).collect();
    let probe = gpu.texture(wgpu::TextureViewDimension::Cube, [16, 16, 6], &faces);
    let ps = psh::translate(&def(TEX_CUBEMAP), &probe_options(1, true));
    let scene = draw_scene(&gpu, [0.1, 0.25, -0.2, 0.2]);
    let early = View { march: March { steps: 0, ..March::default() }, ..flat_view_at(SCALE) }
        .to_bytes_all(&ssr::Lakes::default(), &ssr::Probe { eye: [0.0; 3], drawn: true, centre: [0.0; 3], radius: 0.0 });
    for ray in [[0.0, 0.0, 1.0], [0.0, 0.0, -1.0], [-1.0, 0.0, 0.05], [0.3, 0.9, 0.2]] {
        let live = draw_mirror_full(&gpu, &scene, &ps, ray, &early, None, None, Some(&probe), MIRROR_AT);
        let retail = draw_mirror_full(&gpu, &scene, &ps, ray, &[0u8; ssr::UNIFORM_SIZE], None, None, Some(&probe), MIRROR_AT);
        assert_eq!(retail, BLUE, "{ray:?}: Retail's empty group reads the cube");
        for k in 0..4 {
            assert!(live[k].abs_diff(retail[k]) <= 1, "{ray:?}: live {live:?} against Retail {retail:?}");
        }
    }
}

/// A mirror fragment whose ray the march cannot follow (back at the
/// camera, or off the screen) reads the probe where the view has one
/// drawn: the box behind the camera, which the probe's face holds; moved
/// onto the probe's sphere, the ray reads the face the sphere's point is
/// on. With no probe drawn (Retail, a multiplayer game) the material's
/// cube answers, as with Retail's empty group.
#[test]
fn a_box_behind_the_camera_shows_in_the_probe_and_retail_keeps_the_cube() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    const BLUE: [u8; 4] = [0, 0, 255, 255];
    const GREY: [u8; 4] = [90, 90, 90, 255];
    const BOX: [u8; 4] = [255, 0, 255, 255];
    const LEFT: [u8; 4] = [255, 0, 0, 255];
    const BELOW: [u8; 4] = [255, 255, 0, 255];
    // The probe's faces (+x, -x, +y, -y, +z, -z), as the frame graph draws
    // them z-turned: the box behind the camera (view -z, here world -z) is
    // on face +z.
    // 16x16 solid faces: a ray off a face's centre still reads only that
    // face (a 1x1 face blends in its neighbours under seamless filtering).
    let faces: Vec<[u8; 4]> = [GREY, LEFT, GREY, GREY, BOX, BELOW].iter().flat_map(|&c| [c; 256]).collect();
    let probe = gpu.texture(wgpu::TextureViewDimension::Cube, [16, 16, 6], &faces);
    let ps = psh::translate(&def(TEX_CUBEMAP), &probe_options(1, true));
    let scene = draw_scene(&gpu, [0.1, 0.25, -0.2, 0.2]);
    let view = |probe: ssr::Probe| flat_view_at(SCALE).to_bytes_all(&ssr::Lakes::default(), &probe);
    let drawn = ssr::Probe { eye: [0.0; 3], drawn: true, centre: [0.0; 3], radius: 0.0 };
    let draw = |ray: [f32; 3], bytes: &[u8]| draw_mirror_full(&gpu, &scene, &ps, ray, bytes, None, None, Some(&probe), MIRROR_AT);
    let back = [0.0, 0.0, -1.0];
    assert_eq!(draw(back, &view(drawn)), BOX, "Full: the box behind the camera");
    assert_eq!(draw(back, &view(ssr::Probe { drawn: false, ..drawn })), BLUE, "no probe drawn: the cube");
    assert_eq!(draw(back, &[0u8; ssr::UNIFORM_SIZE]), BLUE, "Retail's empty group: the cube");
    // A ray that leaves the screen on the left reads the probe's -x face;
    // moved onto a sphere about a centre 8 units nearer the camera (the
    // fragment at view depth 4, x 1.1875), it reads the face its point is
    // on, the -z face's colour.
    let left = [-1.0, 0.0, 0.05];
    assert_eq!(draw(left, &view(drawn)), LEFT, "along R alone");
    let moved = ssr::Probe { centre: [1.1875, 0.0, -4.0], radius: 10.0, ..drawn };
    assert_eq!(draw(left, &view(moved)), BELOW, "moved onto the probe's sphere");
    // The march still answers first: straight ahead the box on screen.
    assert_eq!(draw([0.0, 0.0, 1.0], &view(drawn)), [255, 0, 0, 255], "the march's hit");
}

/// The pool cube's direction (`ssr::pool_reflection`, the CPU twin of
/// `xps_ssr_pool_r`): the view towards the eye reflected off flat water.
/// An eye straight above looks straight up the cube; an eye to the south
/// (-y) of the pool, looking north and down, reads the cube northward and
/// up, the far side's walls and canopy, at the angle it looks down; the
/// bump leans it along world x and y; it is a unit vector.
#[test]
fn a_pools_cube_reads_the_views_reflection_off_the_water() {
    let close = |a: [f32; 3], b: [f32; 3]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-5);
    // oT3 = 0.5 + 0.5 * v.xy, v the unit vector from the water to the eye.
    let coord = |v: [f32; 3]| [0.5 + 0.5 * v[0], 0.5 + 0.5 * v[1]];
    assert!(close(ssr::pool_reflection(coord([0.0, 0.0, 1.0]), [0.0, 0.0]), [0.0, 0.0, 1.0]), "from above: up");
    let pitch = 0.4f32;
    let v = [0.0, -pitch.cos(), pitch.sin()];
    let r = ssr::pool_reflection(coord(v), [0.0, 0.0]);
    assert!(close(r, [0.0, pitch.cos(), pitch.sin()]), "the far side, as high as the eye looks down: {r:?}");
    let leaned = ssr::pool_reflection(coord(v), [0.1, 0.0]);
    assert!(leaned[0] > 0.05 && leaned[2] > 0.0, "the bump leans it along +x: {leaned:?}");
    let len = leaned.iter().map(|c| c * c).sum::<f32>().sqrt();
    assert!((len - 1.0).abs() < 1e-5);
    // A grazing view (interpolation can push the horizontal part past 1)
    // stays a unit vector on the horizon, never NaN.
    let r = ssr::pool_reflection([1.0, 0.5], [0.0, 0.0]);
    assert!(close(r, [-1.0, 0.0, 0.0]), "{r:?}");
}
