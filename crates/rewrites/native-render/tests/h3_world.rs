//! Halo 3's standard family bound to the world pass
//! (docs/tools/h3/materials.md, "The standard family"): its WGSL
//! validates, a part draws what the CPU reference computes from the same
//! texels and SH texel, and a part with no chart reads the bundle's mean
//! light, each map read through its curve. Invented texels and lighting
//! only.

use std::collections::HashMap;

use content::Sha256;
use content::lightmap_bundle::{Basis, Bundle, Manifest, Sample, ShLevel, ShPage, f16_pack, f16_unpack};
use content::texture_pack::Curve;
use map::TagId;
use native_render::gpu::Image;
use native_render::h3::reference::{self, Pixel};
use native_render::h3::world::{H3Look, H3World, mean_texel};
use tags::h3_shader::{Family, Halo3Shader};

#[test]
fn h3_world_wgsl_validates() {
    let source = native_render::h3::world::source(Family::Standard);
    let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
}

/// One SH texel: coefficients `k` of red, green, blue, the dominant light
/// in `w` of 0..2.
const SH: [[f32; 4]; 4] = [
    [0.9, 0.8, 0.7, 0.3],
    [0.1, 0.05, 0.0, 0.25],
    [0.3, 0.25, 0.2, 0.2],
    [-0.1, -0.05, 0.0, 0.0],
];

fn bundle(texels: &[[[f32; 4]; 4]], width: u32) -> Bundle {
    let mut manifest = Manifest::new("test", 0, 0x1234, 0, Sha256::of(b"h3 world"), "import", 1, Vec::new());
    manifest.basis = Basis::Halo3;
    let sh = std::array::from_fn(|k| texels.iter().map(|t| t[k].map(f16_pack)).collect());
    Bundle {
        manifest,
        pages: Vec::new(),
        sh_pages: vec![ShPage { index: 0, width, height: (texels.len() as u32).div_ceil(width), mips: vec![ShLevel { sh }] }],
        streams: Vec::new(),
    }
}

/// The SH texel as the GPU reads it (through f16).
fn sample(t: &[[f32; 4]; 4]) -> Sample {
    let t = t.map(|v| v.map(|x| f16_unpack(f16_pack(x))));
    Sample::Halo3 { sh: t.map(|v| [v[0], v[1], v[2]]), dominant: [t[0][3], t[1][3], t[2][3]] }
}

const BASE: [u8; 4] = [200, 150, 100, 255];
const DETAIL: [u8; 4] = [140, 128, 120, 255];
const BUMP: [u8; 4] = [160, 110, 255, 255];

/// The maps' pack keys.
const KEYS: [u64; 3] = [10, 11, 12];

/// A triangle covering an 8 x 8 target drawn by one look of the family,
/// its normal up the view's z, its base and detail maps read through
/// `curves`; the centre pixel.
fn draw(shader: Halo3Shader, bundle: Option<&Bundle>, curves: [Curve; 2]) -> Option<[u8; 4]> {
    use native_render::program::{VIEW_CONSTANTS, ViewInputs};
    use native_render::world::{Batch, World, WorldVertex};
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return None;
    };
    const SIZE: u32 = 8;
    let vertex = |x: f32, y: f32| WorldVertex {
        position: [x, y, 0.0],
        uv: [0.5, 0.5],
        lightmap_uv: [0.5, 0.5],
        normal: [0.0, 0.0, 1.0],
        binormal: [0.0, 1.0, 0.0],
        tangent: [1.0, 0.0, 0.0],
        ..Default::default()
    };
    let world = World { batches: vec![Batch { material: 3, lightmap: None, first_draw: 0, draw_count: 1 }], ..Default::default() };
    let looks = HashMap::from([(3, H3Look { tag: TagId(1), shader })]);
    let mut images = |key: u64| match key {
        10 => Some((Image::solid(BASE), curves[0])),
        11 => Some((Image::solid(DETAIL), curves[1])),
        12 => Some((Image::solid(BUMP), Curve::Linear)),
        _ => None,
    };
    let mut h3 = H3World::new(&ctx.device, &ctx.queue, &world, looks, &mut images, bundle, 1.0).expect("a batch of the look");
    let (color_format, depth_format) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
    assert!(h3.pipelines(&ctx.device, color_format, depth_format, &wgpu::StencilState::default()));
    let half = SIZE as f32 / 2.0;
    let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
    constants[0] = [1.0, 0.0, 0.0, 0.0];
    constants[1] = [0.0, 1.0, 0.0, 0.0];
    constants[3] = [0.0, 0.0, 0.0, 1.0];
    constants[10] = [half, -half, 0.0, 0.0];
    constants[11] = [half, half, 0.0, 0.0];
    let z = 16_777_215.0;
    let view = ViewInputs { eye_view: false, constants, guest_size: (SIZE, SIZE), size: (SIZE, SIZE), z_scale: z, w_clip: Some(([0.0, z], false)) };
    let (buffer, offset, bytes) = h3.frame_write(&view);
    ctx.queue.write_buffer(&buffer, offset, &bytes);
    let vertices = [vertex(-1.0, -1.0), vertex(3.0, -1.0), vertex(-1.0, 3.0)];
    let vbuf = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: std::mem::size_of_val(&vertices) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    ctx.queue.write_buffer(&vbuf, 0, bytemuck::cast_slice(&vertices));
    let target = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let color = target(color_format, wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC);
    let depth = target(depth_format, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let (color_view, depth_view) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &depth_view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        let (pipeline, frame, bound) = h3.batch(0, 3, color_format, depth_format, &wgpu::StencilState::default()).expect("the batch binds");
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, bound, &[]);
        pass.set_vertex_buffer(0, vbuf.slice(..));
        pass.draw(0..3, 0..1);
    }
    ctx.queue.submit([encoder.finish()]);
    let pixels = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    Some(pixels[at..at + 4].try_into().unwrap())
}

fn unit(c: [u8; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]].map(|v| f32::from(v) / 255.0)
}

fn expected(shader: &Halo3Shader, light: Sample, curves: [Curve; 2]) -> [u8; 3] {
    let p = Pixel {
        base: unit(BASE),
        detail: unit(DETAIL),
        curves,
        bump: shader.bump.then(|| [f32::from(BUMP[0]) / 255.0, f32::from(BUMP[1]) / 255.0]),
        frame: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        light,
        albedo_color: [shader.albedo_color[0], shader.albedo_color[1], shader.albedo_color[2]],
        diffuse_coefficient: shader.diffuse_coefficient,
        exposure: 1.0,
    };
    reference::shade(&p).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn close(got: [u8; 4], want: [u8; 3], what: &str) {
    for c in 0..3 {
        assert!(got[c].abs_diff(want[c]) <= 3, "{what}: drew {got:?}, the reference {want:?}");
    }
    assert_eq!(got[3], 255, "{what}: opaque");
}

#[test]
fn h3_world_a_lit_part_draws_the_reference() {
    let maps = KEYS.map(Some);
    let g2 = [Curve::Gamma2; 2];
    let b = bundle(&[SH], 1);
    for bump in [false, true] {
        let shader = Halo3Shader {
            bump,
            page: Some(0),
            albedo_color: [0.9, 1.0, 0.8, 1.0],
            diffuse_coefficient: 0.85,
            maps,
            ..Default::default()
        };
        let Some(got) = draw(shader.clone(), Some(&b), g2) else { return };
        close(got, expected(&shader, sample(&SH), g2), if bump { "bumped" } else { "flat" });
    }
}

#[test]
fn h3_world_each_map_reads_through_its_curve() {
    let b = bundle(&[SH], 1);
    let shader = Halo3Shader { page: Some(0), maps: KEYS.map(Some), ..Default::default() };
    let mut seen = Vec::new();
    for curves in [[Curve::Linear, Curve::Srgb], [Curve::Srgb, Curve::Gamma2], [Curve::Gamma2, Curve::Linear]] {
        let Some(got) = draw(shader.clone(), Some(&b), curves) else { return };
        close(got, expected(&shader, sample(&SH), curves), &format!("{curves:?}"));
        seen.push(got);
    }
    assert!(seen[0] != seen[1] && seen[1] != seen[2], "the curves draw differently: {seen:?}");
}

#[test]
fn h3_world_a_part_with_no_chart_reads_the_mean_light() {
    // Two lit texels and an unlit one: the mean is over the lit two.
    let other = SH.map(|v| v.map(|x| x * 0.5));
    let b = bundle(&[SH, other, [[0.0; 4]; 4]], 3);
    let levels: Vec<&ShLevel> = b.sh_pages.iter().map(|p| &p.mips[0]).collect();
    let mean = mean_texel(&levels);
    let want = sample(&SH).irradiance([0.0, 0.0, 1.0], &[]);
    let got = Sample::Halo3 { sh: mean.map(|v| [v[0], v[1], v[2]]), dominant: [mean[0][3], mean[1][3], mean[2][3]] }
        .irradiance([0.0, 0.0, 1.0], &[]);
    // The mean of SH and SH / 2 is 3/4 SH: the evaluator is linear in it.
    for c in 0..3 {
        assert!((got[c] - 0.75 * want[c]).abs() < 0.01, "{got:?} against 3/4 of {want:?}");
    }
    let shader = Halo3Shader { page: None, maps: [Some(10), Some(11), None], ..Default::default() };
    let g2 = [Curve::Gamma2; 2];
    let Some(px) = draw(shader.clone(), Some(&b), g2) else { return };
    close(px, expected(&shader, sample(&mean), g2), "no chart");
    // No bundle: white light, L00 alone (E = 1 on every normal).
    let Some(white) = draw(shader.clone(), None, g2) else { return };
    let ones = [[1.0 / 0.886_227, 1.0 / 0.886_227, 1.0 / 0.886_227, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    close(white, expected(&shader, sample(&ones), g2), "no bundle");
}

#[test]
fn h3_world_the_uniform_block_carries_the_material() {
    let s = Halo3Shader {
        bump: true,
        albedo_color: [0.1, 0.2, 0.3, 0.4],
        transforms: [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0]],
        diffuse_coefficient: 0.5,
        maps: [None, None, Some(3)],
        ..Default::default()
    };
    let u = native_render::h3::world::batch_uniform(&s, true, 2.0, [Curve::Srgb, Curve::Linear]);
    assert_eq!(&u[0..4], &[0.1, 0.2, 0.3, 0.4]);
    assert_eq!(&u[4..16], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
    assert_eq!(&u[16..20], &[0.5, 2.0, 1.0, 1.0]);
    assert_eq!(&u[20..24], &[2.0, 0.0, 0.0, 0.0]);
    // A bump flag with no bump map draws flat.
    let flat = native_render::h3::world::batch_uniform(&Halo3Shader { maps: [None; 3], ..s }, false, 1.0, [Curve::Gamma2; 2]);
    assert_eq!(&flat[18..20], &[0.0, 0.0]);
}

#[test]
fn h3_world_the_level_exposure_draws_an_albedo_under_the_mean_light_at_itself() {
    use native_render::h3::world::{EXPOSURE, auto_exposure};
    // L00 alone at 1 / 0.886227: irradiance 1 on every normal.
    let white = [[1.0 / 0.886_227, 1.0 / 0.886_227, 1.0 / 0.886_227, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    let e = auto_exposure(Some(&bundle(&[white], 1)));
    assert!((e - std::f32::consts::PI).abs() < 0.01, "{e}");
    let twice = white.map(|v| v.map(|x| x * 2.0));
    let e2 = auto_exposure(Some(&bundle(&[twice], 1)));
    assert!((e2 - std::f32::consts::FRAC_PI_2).abs() < 0.01, "{e2}");
    assert_eq!(auto_exposure(None), EXPOSURE);
    // No lit texel: the white-light stand-in's exposure.
    let dark = auto_exposure(Some(&bundle(&[[[0.0; 4]; 4]], 1)));
    assert!((dark - std::f32::consts::PI).abs() < 0.01, "{dark}");
}
