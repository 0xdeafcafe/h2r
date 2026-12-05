//! The layer-3 arm (docs/rewrites/native-render/lighting/gpu-lightmaps.md,
//! "What layer 3 draws"): `PixelOptions::lightmap_arm` puts the bundle's
//! light where the lightmap stage's plain fetch was. On an invented wall
//! with a bump map, half of it under an occluder: the draw is the layers'
//! sum, Dynamic with the cascades' `S` equal to the baked `V` draws what
//! Retail draws, the arm's block at 0 draws the retail page, and a program
//! without the option is retail's, byte for byte.

mod common;

use content::lightmap_bundle::{
    HALO2_VECTOR_SCALE, Sample, rgb9e5_pack, rgb9e5_unpack, snorm8_pack, snorm8_unpack,
};
use shaders::psh::bits::*;
use shaders::psh::{
    self, LIGHTMAP_ARM_BINDINGS, LightmapArm, LightmapArmBlock, PixelOptions, PixelShaderDef,
    PixelUniforms, SUN_BINDINGS, TextureDim,
};

/// Stage 0 the bump map, stage 1 the lightmap, the lightmap's texel out.
fn def() -> PixelShaderDef {
    PixelShaderDef {
        texture_modes: texture_modes([TEX_PROJECT2D, TEX_PROJECT2D, TEX_NONE, TEX_NONE]),
        final_inputs_abcd: inputs(0, 0, 0, REG_T1),
        final_inputs_efg: final_efg(0, 0, REG_T1 | CHAN_ALPHA, 0),
        ..Default::default()
    }
}

fn options(arm: Option<LightmapArm>) -> PixelOptions {
    PixelOptions {
        texture_dims: [Some(TextureDim::D2), Some(TextureDim::D2), None, None],
        lightmap_arm: arm,
        ..Default::default()
    }
}

const ARM: LightmapArm = LightmapArm { stage: 1, bump: Some(0) };

#[test]
fn the_arm_declares_the_layers_and_validates_with_and_without_a_bump() {
    for arm in [ARM, LightmapArm { stage: 1, bump: None }] {
        for explicit_lod in [false, true] {
            let o = PixelOptions { explicit_lod, ..options(Some(arm)) };
            let ps = psh::translate(&def(), &o);
            assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
            common::check(&ps.module());
            for binding in LIGHTMAP_ARM_BINDINGS.into_iter().chain(SUN_BINDINGS[1..].iter().copied()) {
                assert!(ps.body.contains(&format!("@group(1) @binding({binding})")), "binding {binding}");
            }
            assert!(!ps.body.contains("xps_sun_d"), "the arm reads no direct page");
            assert!(ps.body.contains("xps_lightmap_irradiance(XPS_LM_HALO2"));
            assert!(ps.body.contains("xps_sun_lit(xps_frag"), "the native compile's check finds the lookup");
            assert_eq!(ps.body.contains("xps_lm_normal(t0.xyz * 2.0 - 1.0)"), arm.bump.is_some());
            assert_eq!(ps.body.contains("dpdx(wpos)"), !explicit_lod);
        }
    }
}

#[test]
fn the_arm_takes_the_sun_stages_place_and_names_a_bad_bump() {
    let both = psh::translate(&def(), &PixelOptions { sun_stage: Some(1), ..options(Some(ARM)) });
    assert!(!both.body.contains("indirect.rgb + direct.rgb * lit"));
    assert!(both.body.contains("xps_lightmap_irradiance("));
    common::check(&both.module());
    // A bump stage after the lightmap's has no texel yet.
    let late = psh::translate(&def(), &options(Some(LightmapArm { stage: 0, bump: Some(1) })));
    assert!(late.warnings.iter().any(|w| w.contains("bump stage 1")), "{:?}", late.warnings);
    let out_of_range = psh::translate(&def(), &options(Some(LightmapArm { stage: 7, bump: None })));
    assert!(out_of_range.warnings.iter().any(|w| w.contains("not a texture stage")));
}

#[test]
fn no_arm_is_retails_program_byte_for_byte() {
    let retail = psh::translate(&def(), &PixelOptions { texture_dims: options(None).texture_dims, ..Default::default() });
    assert_eq!(retail.body, psh::translate(&def(), &options(None)).body);
    assert!(!retail.body.contains("xps_lm"));
    assert!(!retail.body.contains("xps_sun"));
    assert!(!retail.body.contains("xps_frag"));
    let json = serde_json::to_string(&options(None)).unwrap();
    assert!(!json.contains("lightmap_arm"), "{json}");
    assert!(serde_json::to_string(&options(Some(ARM))).unwrap().contains("lightmap_arm"));
}

#[test]
fn the_blocks_bytes_are_the_wgsl_layout() {
    let b = LightmapArmBlock::bundle([0.5, 0.25, 0.125], 4.0, true).to_bytes();
    assert_eq!(b.len(), LightmapArmBlock::SIZE);
    let f = |i: usize| f32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    assert_eq!([f(0), f(1), f(2), f(3), f(4), f(5)], [0.5, 0.25, 0.125, 1.0, 4.0, 1.0]);
    assert_eq!(LightmapArmBlock::bundle([0.5; 3], 4.0, false).p[1], 0.0);
    assert_eq!(LightmapArmBlock::retail().to_bytes(), vec![0; 32]);
}

const HARNESS: &str = r#"
@group(1) @binding(30) var<storage, read> hin: array<vec4f>;
@group(1) @binding(31) var<storage, read_write> hout: array<vec4f>;
@compute @workgroup_size(1)
fn harness(@builtin(global_invocation_id) id: vec3u) {
    let z = vec4f(0.0);
    let b = 2u * id.x;
    xps_frag = hin[b + 1u];
    let r = xps_program(XpsInputs(z, z, z, z, hin[b], hin[b], z, z, 0.0, true));
    hout[id.x] = r.color;
}
"#;

/// The invented wall: four texels in a row, the last two under the
/// occluder (`V` 0), each with its own bump normal and layers.
struct Wall {
    bump: Vec<[u8; 4]>,
    page: Vec<[u8; 4]>,
    ambient: Vec<u32>,
    vectors: [Vec<[i8; 4]>; 3],
    sun: Vec<[i8; 4]>,
    k: [f32; 3],
}

const TEXELS: usize = 4;

fn wall() -> Wall {
    let mut rng = common::Rng(0x0a11_ba5e);
    let to_sun = {
        let d = [0.35f32, 0.2, 0.9];
        let l = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        d.map(|v| v / l)
    };
    let mut w = Wall {
        bump: Vec::new(),
        page: Vec::new(),
        ambient: Vec::new(),
        vectors: [Vec::new(), Vec::new(), Vec::new()],
        sun: Vec::new(),
        k: [0.35, 0.3, 0.25],
    };
    for x in 0..TEXELS {
        let n = [rng.f(-0.4, 0.4), rng.f(-0.4, 0.4), 1.0];
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let byte = |v: f32| ((v / l * 0.5 + 0.5) * 255.0).round() as u8;
        w.bump.push([byte(n[0]), byte(n[1]), byte(n[2]), 255]);
        w.page.push([rng.below(256) as u8, rng.below(256) as u8, rng.below(256) as u8, 200]);
        w.ambient.push(rgb9e5_pack([rng.f(0.05, 0.3), rng.f(0.05, 0.3), rng.f(0.05, 0.3)]));
        for c in &mut w.vectors {
            c.push([snorm8_pack(rng.f(-0.2, 0.2)), snorm8_pack(rng.f(-0.2, 0.2)), snorm8_pack(rng.f(-0.2, 0.2)), 0]);
        }
        let v = if x < 2 { 1.0 } else { 0.0 };
        w.sun.push([snorm8_pack(to_sun[0]), snorm8_pack(to_sun[1]), snorm8_pack(to_sun[2]), snorm8_pack(v)]);
    }
    w
}

impl Wall {
    /// The bump texel's unit normal as the shader reads it.
    fn normal(&self, x: usize) -> [f32; 3] {
        let n = [0, 1, 2].map(|c| f32::from(self.bump[x][c]) / 255.0 * 2.0 - 1.0);
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        n.map(|v| v / l)
    }

    /// The layers' sum at texel `x`: the ambient with its vectors on the
    /// bump normal, plus the sun's facing under its baked `V`.
    fn sum(&self, x: usize) -> [f32; 3] {
        let n = self.normal(x);
        let a = rgb9e5_unpack(self.ambient[x]);
        let sun = self.sun[x].map(snorm8_unpack);
        let facing = (sun[0] * n[0] + sun[1] * n[1] + sun[2] * n[2]).max(0.0);
        let d = [n[0], n[1], n[2] - 1.0];
        let got = std::array::from_fn(|c| {
            let v = self.vectors[c][x].map(snorm8_unpack);
            let vd = v[0] * d[0] + v[1] * d[1] + v[2] * d[2];
            a[c] * (1.0 + HALO2_VECTOR_SCALE * vd) + self.k[c] * facing * sun[3]
        });
        // The evaluator's CPU reference agrees.
        let sample = Sample::Halo2 {
            ambient: a,
            vectors: [0, 1, 2].map(|c| {
                let v = self.vectors[c][x].map(snorm8_unpack);
                [v[0], v[1], v[2]]
            }),
            suns: vec![sun],
        };
        let reference = sample.irradiance(n, &[self.k]);
        for c in 0..3 {
            assert!(common::close(got[c], reference[c], 1e-5), "texel {x}: {got:?} {reference:?}");
        }
        got
    }
}

/// The sun's block (`XpsSun`, 27 vectors): live or not, with cascade 0
/// mapping world x in -1..1 across the depth row at depth 0.5. Rows of
/// the inverse are the identity and `pix` passes the fragment's x through,
/// so a fragment at (x, 0, 0, 1) is at world (x, 0, 1).
fn sun_block(live: bool) -> Vec<u8> {
    let mut v = [[0.0f32; 4]; 27];
    v[0] = [1.0, 0.0, 0.0, 0.0];
    v[1] = [0.0, 1.0, 0.0, 0.0];
    v[2] = [0.0, 0.0, 1.0, 0.0];
    v[3] = [0.0, 0.0, 0.0, if live { 1.0 } else { 0.0 }];
    v[4] = [1.0, 1.0, 0.0, 0.0];
    v[5] = [100.0, 200.0, 300.0, 0.0];
    v[6] = [0.0, 0.0, 1.0, 0.0];
    // info: no normal offset, no bias. cascade 0: x, y = 0, depth 0.5.
    v[10] = [1.0, 0.0, 0.0, 0.0];
    v[12] = [0.0, 0.0, 0.0, 0.5];
    v[13] = [0.0, 0.0, 0.0, 1.0];
    v.iter().flatten().flat_map(|f| f.to_le_bytes()).collect()
}

fn texture(gpu: &common::Gpu, format: wgpu::TextureFormat, layers: u32, bytes: &[u8]) -> wgpu::TextureView {
    use wgpu::util::DeviceExt;
    let t = gpu.device.create_texture_with_data(
        &gpu.queue,
        &wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: TEXELS as u32, height: 1, depth_or_array_layers: layers },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        bytes,
    );
    let dimension = if format == wgpu::TextureFormat::Depth16Unorm {
        wgpu::TextureViewDimension::D2Array
    } else {
        wgpu::TextureViewDimension::D2
    };
    t.create_view(&wgpu::TextureViewDescriptor { dimension: Some(dimension), ..Default::default() })
}

/// Draws the wall's four texels with the arm's block `arm` and the sun's
/// block live or not; the rgba of each.
fn draw(gpu: &common::Gpu, w: &Wall, arm: LightmapArmBlock, live: bool) -> Vec<[f32; 4]> {
    use wgpu::util::DeviceExt;
    let d = &gpu.device;
    let ps = psh::translate(&def(), &PixelOptions { explicit_lod: true, ..options(Some(ARM)) });
    assert!(ps.warnings.is_empty(), "{:?}", ps.warnings);
    let source = format!("{}{HARNESS}", ps.module());
    common::check(&source);
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("lightmap arm"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let flat = |v: &[[u8; 4]]| v.iter().flatten().copied().collect::<Vec<u8>>();
    let snorm = |v: &[[i8; 4]]| v.iter().flatten().map(|b| *b as u8).collect::<Vec<u8>>();
    use wgpu::TextureFormat as F;
    let bump = texture(gpu, F::Rgba8Unorm, 1, &flat(&w.bump));
    let page = texture(gpu, F::Rgba8Unorm, 1, &flat(&w.page));
    let ambient = texture(gpu, F::Rgb9e5Ufloat, 1, &w.ambient.iter().flat_map(|a| a.to_le_bytes()).collect::<Vec<u8>>());
    let red = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.vectors[0]));
    let green = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.vectors[1]));
    let blue = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.vectors[2]));
    let sun = texture(gpu, F::Rgba8Snorm, 1, &snorm(&w.sun));
    // The cascades: the occluder over the last two texels (depth 0.25
    // against the wall's 0.5), open sky over the first two, in every layer.
    let depth: Vec<u8> = (0..3)
        .flat_map(|_| (0..TEXELS).flat_map(|x| if x < 2 { u16::MAX } else { u16::MAX / 4 }.to_le_bytes()))
        .collect();
    let cascades = texture(gpu, F::Depth16Unorm, 3, &depth);
    let nearest = d.create_sampler(&wgpu::SamplerDescriptor::default());
    let compare = d.create_sampler(&wgpu::SamplerDescriptor {
        compare: Some(wgpu::CompareFunction::LessEqual),
        ..Default::default()
    });
    let buffer = |contents: &[u8], usage| d.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: None, contents, usage });
    let pixel = buffer(&PixelUniforms::default().to_bytes(), wgpu::BufferUsages::UNIFORM);
    let sun_buf = buffer(&sun_block(live), wgpu::BufferUsages::UNIFORM);
    let arm_buf = buffer(&arm.to_bytes(), wgpu::BufferUsages::UNIFORM);
    // Per fragment: the coordinates of both stages at the texel's centre,
    // then the fragment's position (world x at the same texel).
    let input: Vec<f32> = (0..TEXELS)
        .flat_map(|x| {
            let u = (x as f32 + 0.5) / TEXELS as f32;
            [u, 0.5, 0.0, 1.0, 2.0 * u - 1.0, 0.0, 0.0, 1.0]
        })
        .collect();
    let input = buffer(&input.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>(), wgpu::BufferUsages::STORAGE);
    let size = (TEXELS * 16) as u64;
    let out = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = d.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let pipeline = d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("harness"),
        compilation_options: Default::default(),
        cache: None,
    });
    fn view(binding: u32, v: &wgpu::TextureView) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::TextureView(v) }
    }
    fn samp(binding: u32, s: &wgpu::Sampler) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: wgpu::BindingResource::Sampler(s) }
    }
    fn buf(binding: u32, b: &wgpu::Buffer) -> wgpu::BindGroupEntry<'_> {
        wgpu::BindGroupEntry { binding, resource: b.as_entire_binding() }
    }
    let g0 = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[buf(1, &pixel)],
    });
    let [_, block, map, cmp] = SUN_BINDINGS;
    let [la, lr, lg, lb, ls, lblock] = LIGHTMAP_ARM_BINDINGS;
    let g1 = d.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(1),
        entries: &[
            view(0, &bump),
            samp(1, &nearest),
            view(2, &page),
            samp(3, &nearest),
            buf(block, &sun_buf),
            view(map, &cascades),
            samp(cmp, &compare),
            view(la, &ambient),
            view(lr, &red),
            view(lg, &green),
            view(lb, &blue),
            view(ls, &sun),
            buf(lblock, &arm_buf),
            buf(30, &input),
            buf(31, &out),
        ],
    });
    let mut enc = d.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&wgpu::ComputePassDescriptor { label: None, timestamp_writes: None });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &g0, &[]);
        pass.set_bind_group(1, &g1, &[]);
        pass.dispatch_workgroups(TEXELS as u32, 1, 1);
    }
    enc.copy_buffer_to_buffer(&out, 0, &read, 0, size);
    gpu.queue.submit([enc.finish()]);
    let slice = read.slice(..);
    slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    d.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
    let data = slice.get_mapped_range().expect("mapped range");
    data.as_chunks::<16>()
        .0
        .iter()
        .map(|c| std::array::from_fn(|k| f32::from_le_bytes(c[4 * k..4 * k + 4].try_into().unwrap())))
        .collect()
}

#[test]
fn gpu_the_draw_is_the_layers_sum_and_dynamic_with_s_equal_v_is_retail() {
    let Some(gpu) = common::gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let w = wall();
    let retail = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false), false);
    let dynamic = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, true), true);
    // A sun block left live by an earlier Dynamic frame does not reach
    // the baked shade.
    let stale = draw(&gpu, &w, LightmapArmBlock::bundle(w.k, HALO2_VECTOR_SCALE, false), true);
    assert_eq!(stale, retail);
    for x in 0..TEXELS {
        let want = w.sum(x);
        let alpha = f32::from(w.page[x][3]) / 255.0;
        for c in 0..3 {
            assert!(common::close(retail[x][c], want[c], 1e-4), "texel {x} channel {c}: gpu {} sum {}", retail[x][c], want[c]);
            assert!(
                common::close(dynamic[x][c], retail[x][c], 1e-5),
                "texel {x} channel {c}: Dynamic {} Retail {}",
                dynamic[x][c],
                retail[x][c]
            );
        }
        assert!(common::close(retail[x][3], alpha, 1e-4), "the page's alpha stays");
    }
    // The occluder's texels have no sun term: lighter in the open.
    let sun_term = |x: usize| {
        let n = w.normal(x);
        let s = w.sun[x].map(snorm8_unpack);
        (s[0] * n[0] + s[1] * n[1] + s[2] * n[2]).max(0.0)
    };
    assert!(sun_term(0) > 0.1 && sun_term(3) > 0.1, "the sun faces the wall everywhere");
    // The arm's block at 0: the retail page, as the Lightmaps row's Retail draws it.
    let page = draw(&gpu, &w, LightmapArmBlock::retail(), true);
    for x in 0..TEXELS {
        for c in 0..4 {
            let want = f32::from(w.page[x][c]) / 255.0;
            assert!(common::close(page[x][c], want, 1e-4), "texel {x} channel {c}: {} {want}", page[x][c]);
        }
    }
}
