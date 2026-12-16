//! Halo 3's standard family bound to the world pass
//! (docs/games/h3/materials.md, "The standard family"): its WGSL
//! validates, a part draws what the CPU reference computes from the same
//! texels and SH texel, and a part with no chart reads the bundle's mean
//! light, each map read through its curve. Invented texels and lighting
//! only.

use std::collections::HashMap;

use content_hash::Sha256;
use level_packs::lightmap_bundle::{AltExposure, Basis, Bundle, Exposure, Feedback, Manifest, Sample, ShLevel, ShPage, f16_pack, f16_unpack};
use level_packs::texture_pack::Curve;
use map::TagId;
use native_render::family::ShaderFamily;
use native_render::gpu::Image;
use h3_render::reference::{self, Pixel, PixelAlbedo, PixelLayer, PixelSelfIllum};
use h3_render::world::{Camera, H3Look, H3World, LevelFog, mean_texel};
use h3_tags::shader::{Albedo, Family, Halo3Shader, Layer, SelfIllum};

#[test]
fn h3_world_wgsl_validates() {
    let source = h3_render::world::source(Family::Standard);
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

/// Solid maps by key, each with its curve.
type Maps = HashMap<u64, ([u8; 4], Curve)>;

/// The standard test maps, base and detail read through `curves`.
fn maps(curves: [Curve; 2]) -> Maps {
    HashMap::from([(10, (BASE, curves[0])), (11, (DETAIL, curves[1])), (12, (BUMP, Curve::Linear))])
}

/// One layer over the standard test maps.
fn standard(bump: bool, diffuse_coefficient: f32, maps: [Option<u64>; 3]) -> Layer {
    Layer { bump, maps, diffuse_coefficient, ..Default::default() }
}

/// A triangle covering an 8 x 8 target drawn by one look of the family,
/// its normal up the view's z, its maps from `maps`; the centre pixel.
fn draw(shader: Halo3Shader, bundle: Option<&Bundle>, maps: &Maps) -> Option<[u8; 4]> {
    draw_at(shader, bundle, maps, 1.0)
}

/// [`draw`] at the exposure `exposure` (`g_exposure.x`).
fn draw_at(shader: Halo3Shader, bundle: Option<&Bundle>, maps: &Maps, exposure: f32) -> Option<[u8; 4]> {
    draw_with(shader, bundle, maps, exposure, [0.5, 0.5])
}

/// [`draw_at`] with every vertex's lightmap coordinates `lightmap_uv`.
fn draw_with(shader: Halo3Shader, bundle: Option<&Bundle>, maps: &Maps, exposure: f32, lightmap_uv: [f32; 2]) -> Option<[u8; 4]> {
    draw_in(shader, bundle, maps, exposure, lightmap_uv, LevelFog::Halo2)
}

/// [`draw_with`] on a level whose fog is `fog`. The triangle lies in the
/// plane `z = 0` around the origin, the eye at the origin.
fn draw_in(shader: Halo3Shader, bundle: Option<&Bundle>, maps: &Maps, exposure: f32, lightmap_uv: [f32; 2], fog: LevelFog) -> Option<[u8; 4]> {
    draw_packed(shader, bundle, maps, exposure, lightmap_uv, fog, None, [0, 1, 2], None, TestView::Normal)
}

/// A live cube with a single green face at the dam's last authored mip.
/// The wrong direction or any other level reads magenta.
fn panel_cube(ctx: &gfx::GfxContext) -> wgpu::TextureView {
    use wgpu::util::{DeviceExt, TextureDataOrder};
    let mut data = Vec::new();
    for face in 0..6 {
        for mip in 0..4 {
            let c = if (face, mip) == (5, 2) { [0, 128, 0, 255] } else { [255, 0, 255, 255] };
            data.extend(c.repeat((8usize >> mip) * (8usize >> mip)));
        }
    }
    let tex = ctx.device.create_texture_with_data(&ctx.queue, &wgpu::TextureDescriptor {
        label: Some("test live panel cube"),
        size: wgpu::Extent3d { width: 8, height: 8, depth_or_array_layers: 6 },
        mip_level_count: 4,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    }, TextureDataOrder::LayerMajor, &data);
    tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() })
}

#[derive(Clone, Copy)]
enum TestView {
    Normal,
    Live,
    Mirror(f32),
}

fn draw_packed(
    shader: Halo3Shader,
    bundle: Option<&Bundle>,
    maps: &Maps,
    exposure: f32,
    lightmap_uv: [f32; 2],
    fog: LevelFog,
    pack: Option<&level_packs::texture_pack::Pack>,
    order: [usize; 3],
    sky: Option<([f32; 3], f32)>,
    camera: TestView,
) -> Option<[u8; 4]> {
    let live = matches!(camera, TestView::Live);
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
        lightmap_uv,
        normal: [0.0, 0.0, 1.0],
        binormal: [0.0, 1.0, 0.0],
        tangent: [1.0, 0.0, 0.0],
        ..Default::default()
    };
    let mut world = World { batches: vec![Batch { material: 3, lightmap: None, first_draw: 0, draw_count: 1 }], ..Default::default() };
    if pack.is_some() {
        use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
        let mut builder = WorldBuilder::new();
        let section = SectionInput {
            positions: vec![[-1., -1., 0.], [3., -1., 0.], [-1., 3., 0.]],
            uvs: vec![[0.5; 2]; 3],
            normals: vec![[0., 0., 1.]; 3],
            parts: vec![PartInput { material: 3, transparent: false, triangles: vec![[0, 1, 2]] }],
            ..Default::default()
        };
        builder.add_section(Owner::Cluster(0), &section, &Placement::IDENTITY, None);
        world = builder.finish();
    }
    let looks = HashMap::from([(3, H3Look { tag: TagId(1), shader })]);
    let reflections = h3_render::world::split_reflections(&mut world, &looks, bundle, pack);
    let mut images = |key: u64| maps.get(&key).map(|&(c, curve)| (Image::solid(c), curve))
        .or_else(|| h3_render::world::pack_image(pack?, key, false));
    let mut h3 = H3World::with_reflections(&ctx.device, &ctx.queue, &world, looks, &mut images,
        bundle, None, Camera::at(exposure), fog, &reflections).expect("a batch of the look");
    let _probe = live.then(|| {
        assert!(h3.live_probe(3));
        native_render::frame_graph::probe::bind(Some(panel_cube(&ctx)))
    });
    let (color_format, depth_format) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
    assert!(h3.pipelines(&ctx.device, color_format, depth_format, &wgpu::StencilState::default()));
    let half = SIZE as f32 / 2.0;
    let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
    constants[0] = [1.0, 0.0, 0.0, 0.0];
    constants[1] = [0.0, 1.0, 0.0, 0.0];
    constants[3] = [0.0, 0.0, 0.0, 1.0];
    if live {
        constants[7][2] = 1.0;
    }
    constants[10] = [half, -half, 0.0, 0.0];
    constants[11] = [half, half, 0.0, 0.0];
    let z = sky.map_or(16_777_215.0, |(_, scale)| scale);
    let view = ViewInputs { eye_view: false, constants, guest_size: (SIZE, SIZE), size: (SIZE, SIZE), z_scale: z, w_clip: Some(([0.0, z], false)) };
    for (buffer, offset, bytes) in h3.frame_write(&view) {
        ctx.queue.write_buffer(&buffer, offset, &bytes);
    }
    if let TestView::Mirror(z) = camera {
        let mut reflected = view;
        reflected.constants[7][2] = z;
        for (buffer, offset, bytes) in h3.replay_write(&reflected) {
            ctx.queue.write_buffer(&buffer, offset, &bytes);
        }
    }
    if let Some((horizon, _)) = sky {
        // Exercise the sky view with the same standard fragment stage.
        let (buffer, offset, _) = h3.view_write(&view);
        let frame = h3_render::objects::object_frame(&h3_render::objects::sky_view(&view), Some(horizon));
        ctx.queue.write_buffer(&buffer, offset, bytemuck::cast_slice(&frame));
    }
    let triangle = [vertex(-1.0, -1.0), vertex(3.0, -1.0), vertex(-1.0, 3.0)];
    let vertices = order.map(|i| triangle[i]);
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

/// The two sides have identical normals and texels. Only winding can
/// suppress the second contribution from an additive sheet.
#[test]
fn h3_world_additive_sheet_lights_only_its_front() {
    let b = bundle(&[SH], 1);
    let m = maps([Curve::Linear; 2]);
    let shader = Halo3Shader {
        page: Some(0),
        blend_mode: h3_tags::shader::BlendMode::ADDITIVE,
        albedo_color: [1.0; 4],
        layers: vec![standard(false, 0.85, KEYS.map(Some))],
        ..Default::default()
    };
    let Some(front) = draw(shader.clone(), Some(&b), &m) else { return };
    assert!(front[..3].iter().any(|&v| v > 0), "front face should light the target");
    let back = draw_packed(shader, Some(&b), &m, 1., [0.5; 2], LevelFog::Halo2, None, [0, 2, 1], None, TestView::Normal).unwrap();
    assert_eq!(&back[..3], &[0; 3], "back face should leave the target clear");
}

fn unit(c: [u8; 4]) -> [f32; 3] {
    [c[0], c[1], c[2]].map(|v| f32::from(v) / 255.0)
}

fn expected(shader: &Halo3Shader, light: Sample, maps: &Maps) -> [u8; 3] {
    // A map the pack lacks reads the family's default (white base, grey
    // detail, flat), through gamma 2.
    let get = |k: Option<u64>, default: [u8; 4]| k.and_then(|k| maps.get(&k).copied()).unwrap_or((default, Curve::Gamma2));
    let layers = shader
        .layers
        .iter()
        .map(|l| {
            let (base, bc) = get(l.maps[0], [255; 4]);
            let (detail, dc) = get(l.maps[1], [128, 128, 128, 255]);
            let bump = l.maps[2].and_then(|k| maps.get(&k)).filter(|_| l.bump).map(|(c, _)| [f32::from(c[0]) / 255.0, f32::from(c[1]) / 255.0]);
            PixelLayer { base: unit(base), detail: unit(detail), curves: [bc, dc], bump, diffuse_coefficient: l.diffuse_coefficient, drawn: l.drawn }
        })
        .collect();
    let blend = (shader.family == Family::Terrain).then(|| get(shader.blend, [255; 4]).0.map(|v| f32::from(v) / 255.0));
    let self_illum = shader.self_illum.as_ref().map(|s| {
        let (map, mc) = get(s.maps[0], [255; 4]);
        let (detail, dc) = get(s.maps[1], [128, 128, 128, 255]);
        PixelSelfIllum {
            map: unit(map),
            detail: s.detail.then(|| unit(detail)),
            curves: [mc, dc],
            color: [s.color[0], s.color[1], s.color[2]],
            intensity: s.intensity,
            // A structure part has no object: its primary is white.
            times_diffuse: s.times_diffuse.map(|blend| (blend, reference::WHITE_CHANGE_COLOURS[0])),
        }
    });
    let second = |default| get(shader.second, default);
    let albedo = match shader.albedo {
        Albedo::Default => PixelAlbedo::Default,
        Albedo::ConstantColor => PixelAlbedo::ConstantColor,
        Albedo::TwoDetail => {
            let (d, curve) = second([128, 128, 128, 255]);
            PixelAlbedo::TwoDetail { detail2: unit(d), curve }
        }
        Albedo::ColorMask => {
            let (m, curve) = second([128, 128, 128, 255]);
            let c = |v: [f32; 4]| [v[0], v[1], v[2]];
            PixelAlbedo::ColorMask { mask: unit(m), curve, colors: shader.mask_colors.map(c) }
        }
        Albedo::TwoChangeColor => {
            let (m, curve) = second([128, 128, 128, 255]);
            let w = reference::WHITE_CHANGE_COLOURS;
            PixelAlbedo::TwoChangeColor { mask: unit(m), curve, colors: [w[0], w[1]] }
        }
        Albedo::FourChangeColor => {
            let (m, curve) = second([128, 128, 128, 255]);
            let [r, g, b] = unit(m);
            PixelAlbedo::FourChangeColor { mask: [r, g, b, f32::from(m[3]) / 255.0], curve, colors: reference::WHITE_CHANGE_COLOURS }
        }
        // The detail-mixing options are checked by `reference::detail_albedo`.
        other => panic!("{other:?}: no pixel reference here"),
    };
    let p = Pixel {
        albedo,
        self_illum,
        layers,
        blend,
        frame: [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
        light,
        albedo_color: [shader.albedo_color[0], shader.albedo_color[1], shader.albedo_color[2]],
        exposure: 1.0,
        alt_exposure: reference::ALT_EXPOSURE,
    };
    reference::shade(&p).map(|v| (v.clamp(0.0, 1.0) * 255.0).round() as u8)
}

fn close(got: [u8; 4], want: [u8; 3], what: &str) {
    for c in 0..3 {
        assert!(got[c].abs_diff(want[c]) <= 3, "{what}: drew {got:?}, the reference {want:?}");
    }
    assert_eq!(got[3], 255, "{what}: opaque");
}

/// A rough wall must sample both local cubes at their coarsest supplied
/// level. Both finer levels are green and the two final levels red and blue.
/// Neutral ambient light and zero diffuse isolate the reflection response.
#[test]
fn h3_world_phong_blends_two_probes_at_the_last_authored_mip() {
    use h3_tags::shader::TwoLobePhong;
    use level_packs::lightmap_bundle::ReflectionProbe;
    use level_packs::texture_pack::{Format, Pack, Texture};
    let mut ambient = [[0.; 4]; 4];
    ambient[0] = [1., 1., 1., 0.];
    let mut b = bundle(&[ambient], 1);
    let mut pack = Pack { structure_checksum: b.manifest.structure_checksum, textures: vec![] };
    for (key, z, colour) in [(28, -3., [255, 0, 0, 255]), (29, 3., [0, 0, 255, 255])] {
        b.manifest.reflection_probes.push(ReflectionProbe { cluster: 0, position: [0., 0., z], key });
        let green = [0, 255, 0, 255];
        pack.textures.push(Texture {
            key, width: 8, height: 48, format: Format::Rgba8, curve: Curve::Linear,
            levels: vec![green.repeat(6 * 64), green.repeat(6 * 16), colour.repeat(6 * 4)],
        });
    }
    let shader = Halo3Shader {
        page: Some(0),
        layers: vec![standard(false, 0., KEYS.map(Some))],
        phong: Some(TwoLobePhong {
            coefficient: 1. / 256., area: 0., analytical: 0., environment: 1.,
            normal_tint: [1.; 3], normal_power: 10.,
            glancing_tint: [1.; 3], glancing_power: 10.,
            fresnel_steepness: 5., albedo_blend: 0., anti_shadow: 0., dynamic: Some([1.; 4]),
        }),
        ..Default::default()
    };
    let m = maps([Curve::Linear; 2]);
    let Some([r, g, blue, _]) = draw_packed(shader.clone(), Some(&b), &m, 1., [0.5; 2], LevelFog::Halo2, Some(&pack), [0, 1, 2], None, TestView::Normal)
        else { return };
    assert!(r > 20 && blue > 20 && g <= 1 && r.abs_diff(blue) <= 1, "reflection RGB {r}, {g}, {blue}");

    // A live view replaces both red/blue probes. Half-alpha metal and a
    // half-green tint attenuate the captured light once, even with a
    // camera at quarter exposure and a non-unit baked SH response.
    let mut panel = shader;
    panel.albedo_color[3] = 0.5;
    let phong = panel.phong.as_mut().unwrap();
    phong.coefficient = 1.;
    phong.dynamic = Some([1., 0.5, 1., 1.]);
    let live = draw_packed(panel, Some(&b), &m, 0.25, [0.5; 2], LevelFog::Halo2, Some(&pack), [0, 1, 2], None, TestView::Live).unwrap();
    let captured = 2. * ((128.0_f32 / 255.).powi(2).asin() / 3.).sin();
    let green = (255. * reference::to_screen(captured * 0.25)).round() as u8;
    close(live, [0, green, 0], "masked live reflection");
}

/// Last Resort's water and islands are opaque sky parts. A dome at
/// W-depth 1 receives its tint in the fullscreen sky pass instead.
#[test]
fn sky_horizon_tints_only_the_opaque_depth_the_sky_pass_misses() {
    let maps = maps([Curve::Gamma2; 2]);
    let b = bundle(&[SH], 1);
    let shader = Halo3Shader {
        page: Some(0),
        layers: vec![standard(false, 0.85, KEYS.map(Some))],
        ..Default::default()
    };
    let Some(day) = draw(shader.clone(), Some(&b), &maps) else { return };
    assert!(day[..3].iter().all(|&c| c > 4 && c < 255), "unclipped reference {day:?}");
    let tint = [0.75, 0.5, 0.25];
    let sky = |colour, scale| {
        draw_packed(shader.clone(), Some(&b), &maps, 1.0, [0.5; 2], LevelFog::Halo2, None, [0, 1, 2], Some((colour, scale)), TestView::Normal).unwrap()
    };
    assert_eq!(sky(tint, 1.0), day, "the dome keeps its one fullscreen tint");
    assert_eq!(sky([1.0; 3], 4.0), day, "authored daylight is unchanged");
    let expected = std::array::from_fn(|c| (f32::from(day[c]) * tint[c]).round() as u8);
    close(sky(tint, 4.0), expected, "opaque horizon at one quarter of the far range");
}

#[test]
fn h3_world_a_lit_part_draws_the_reference() {
    let m = maps([Curve::Gamma2; 2]);
    let b = bundle(&[SH], 1);
    for bump in [false, true] {
        let shader = Halo3Shader {
            page: Some(0),
            albedo_color: [0.9, 1.0, 0.8, 1.0],
            layers: vec![standard(bump, 0.85, KEYS.map(Some))],
            ..Default::default()
        };
        let Some(got) = draw(shader.clone(), Some(&b), &m) else { return };
        close(got, expected(&shader, sample(&SH), &m), if bump { "bumped" } else { "flat" });
    }
}

/// A surface under an atmosphere whose path is clamped to its thickness
/// (bias and thickness 1000, every vertex at the eye's height, the sun
/// overhead): extinction and inscatter are the same at every vertex.
fn flat_haze() -> h3_tags::shader::Atmosphere {
    [
        [0.0, 0.0, 1.0, 1000.0],
        [0.2, 0.3, 0.4, 1000.0],
        [0.001, 0.0005, 0.0002, 1.1],
        [0.0005, 0.0005, 0.0005, 0.0],
        [0.5, 0.5, 0.5, 10.0],
        [0.25, 0.25, 0.25, 100.0],
        [0.2; 4],
    ]
}

/// On a level that takes Halo 3's atmosphere, a black surface draws its
/// inscatter (`h3::reference::atmosphere`) exposed and to the screen; on
/// one that takes Halo 2's authored fog it draws black, as does a
/// material with no atmosphere.
#[test]
fn h3_world_a_surface_takes_its_material_s_atmosphere_on_a_halo_3_fogged_level() {
    let m = maps([Curve::Gamma2; 2]);
    let b = bundle(&[SH], 1);
    let shader = Halo3Shader {
        page: Some(0),
        albedo_color: [0.0, 0.0, 0.0, 1.0],
        layers: vec![standard(false, 1.0, KEYS.map(Some))],
        atmosphere: Some(flat_haze()),
        ..Default::default()
    };
    let Some(got) = draw_in(shader.clone(), Some(&b), &m, 1.0, [0.5, 0.5], LevelFog::Halo3) else { return };
    let (extinction, inscatter) = reference::atmosphere(&flat_haze(), [0.5, 0.5, 0.0], [0.0; 3]);
    // tau (1.5, 1, 0.7) over the 1000 units: 2^-tau.
    for (e, want) in extinction.iter().zip([0.353_553, 0.5, 0.615_572]) {
        assert!((e - want).abs() < 1e-5, "{extinction:?}");
    }
    let want = inscatter.map(|v| (reference::to_screen(v).clamp(0.0, 1.0) * 255.0).round() as u8);
    assert!(want.iter().all(|&v| v > 60), "a visible haze: {want:?}");
    close(got, want, "halo 3 atmosphere");
    let Some(halo2) = draw_in(shader.clone(), Some(&b), &m, 1.0, [0.5, 0.5], LevelFog::Halo2) else { return };
    close(halo2, [0; 3], "halo 2's fog: none in the pass");
    let Some(none) = draw_in(Halo3Shader { atmosphere: None, ..shader }, Some(&b), &m, 1.0, [0.5, 0.5], LevelFog::Halo3) else { return };
    close(none, [0; 3], "no atmosphere");
}

#[test]
fn h3_world_each_map_reads_through_its_curve() {
    let b = bundle(&[SH], 1);
    let shader = Halo3Shader { page: Some(0), layers: vec![standard(false, 1.0, KEYS.map(Some))], ..Default::default() };
    let mut seen = Vec::new();
    for curves in [[Curve::Linear, Curve::Srgb], [Curve::Srgb, Curve::Gamma2], [Curve::Gamma2, Curve::Linear]] {
        let m = maps(curves);
        let Some(got) = draw(shader.clone(), Some(&b), &m) else { return };
        close(got, expected(&shader, sample(&SH), &m), &format!("{curves:?}"));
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
    let shader = Halo3Shader { page: None, layers: vec![standard(false, 1.0, [Some(10), Some(11), None])], ..Default::default() };
    let m = maps([Curve::Gamma2; 2]);
    let Some(px) = draw(shader.clone(), Some(&b), &m) else { return };
    close(px, expected(&shader, sample(&mean), &m), "no chart");
    // No bundle: white light, L00 alone (E = 1 on every normal).
    let Some(white) = draw(shader.clone(), None, &m) else { return };
    let ones = [[1.0 / 0.886_227, 1.0 / 0.886_227, 1.0 / 0.886_227, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    close(white, expected(&shader, sample(&ones), &m), "no bundle");
}

#[test]
fn h3_world_a_terrain_mixes_its_layers_by_the_blend_map() {
    // Three layers of different colours, the second bumped; the blend
    // texel weighs them 1 : 2 : 1.
    let m: Maps = HashMap::from([
        (20, ([200, 60, 60, 255], Curve::Gamma2)),
        (30, ([60, 200, 60, 255], Curve::Linear)),
        (31, (BUMP, Curve::Linear)),
        (40, ([60, 60, 200, 255], Curve::Srgb)),
        (50, ([64, 128, 64, 255], Curve::Linear)),
    ]);
    let layer = |base, bump: Option<u64>, d| Layer { bump: bump.is_some(), maps: [Some(base), None, bump], diffuse_coefficient: d, ..Default::default() };
    let b = bundle(&[SH], 1);
    let terrain = Halo3Shader {
        family: Family::Terrain,
        page: Some(0),
        albedo_color: [1.0, 0.9, 1.0, 1.0],
        layers: vec![layer(20, None, 1.0), layer(30, Some(31), 0.8), layer(40, None, 1.0)],
        blend: Some(50),
        ..Default::default()
    };
    let Some(got) = draw(terrain.clone(), Some(&b), &m) else { return };
    close(got, expected(&terrain, sample(&SH), &m), "three layers");
    // An off layer weighs nothing: the rest share its weight.
    let mut two = terrain.clone();
    two.layers[1] = Layer { drawn: false, ..Default::default() };
    let Some(got2) = draw(two.clone(), Some(&b), &m) else { return };
    close(got2, expected(&two, sample(&SH), &m), "an off layer");
    assert_ne!(got, got2);
    let layers = [false, true, true].map(|drawn| PixelLayer { base: [0.0; 3], detail: [0.0; 3], curves: [Curve::Linear; 2], bump: None, diffuse_coefficient: 1.0, drawn });
    // Alpha weighs nothing without a fourth layer.
    assert_eq!(reference::weights(&layers, Some([0.5, 0.25, 0.25, 1.0])), [0.0, 0.5, 0.5, 0.0]);
    // A blend texel of nothing skips every layer, as retail's NaN weights do.
    assert_eq!(reference::weights(&layers, Some([0.0; 4])), [0.0; 4]);
    // A fourth layer takes the alpha channel, over the sum of the drawn
    // four (`dp4` with 1; riverworld_ground's albedo).
    let four = [true; 4].map(|drawn| PixelLayer { base: [0.0; 3], detail: [0.0; 3], curves: [Curve::Linear; 2], bump: None, diffuse_coefficient: 1.0, drawn });
    assert_eq!(reference::weights(&four, Some([0.25, 0.25, 0.25, 0.25])), [0.25; 4]);
    // Three layers: alpha weighs nothing, and the three share the whole.
    let w = reference::weights(&four[1..], Some([0.5, 0.25, 0.125, 0.125]));
    for (got, want) in w.iter().zip([4.0 / 7.0, 2.0 / 7.0, 1.0 / 7.0, 0.0]) {
        assert!((got - want).abs() < 1e-6, "{w:?}");
    }
    let mut black = terrain.clone();
    black.blend = Some(60);
    let mut m0 = m.clone();
    m0.insert(60, ([0, 0, 0, 255], Curve::Linear));
    let Some(got3) = draw(black, Some(&b), &m0) else { return };
    assert_eq!(&got3[..3], &[0, 0, 0], "no weight draws black");
    // Four layers (Riverworld's ground), the first off: the blend map's
    // alpha weighs the fourth, bumped, with its own coefficient.
    let mut m4 = m.clone();
    m4.insert(70, ([200, 200, 60, 255], Curve::Gamma2));
    m4.insert(71, (BUMP, Curve::Linear));
    m4.insert(51, ([90, 60, 30, 120], Curve::Linear));
    let mut four = terrain.clone();
    four.layers[0] = Layer { drawn: false, ..Default::default() };
    four.layers.push(layer(70, Some(71), 0.6));
    four.blend = Some(51);
    let Some(got4) = draw(four.clone(), Some(&b), &m4) else { return };
    close(got4, expected(&four, sample(&SH), &m4), "four layers");
    // Only bit 2 is set. All three maps live in the slots that standard
    // materials use for the second albedo, alpha test and alpha multiplier.
    let mut sparse = four.clone();
    sparse.layers[1].drawn = false;
    sparse.layers[3].drawn = false;
    sparse.layers[2] = layer(40, Some(71), 0.8);
    sparse.layers[2].maps[1] = Some(70);
    let Some(only_third) = draw(sparse.clone(), Some(&b), &m4) else { return };
    close(only_third, expected(&sparse, sample(&SH), &m4), "only the third terrain layer");
    let mut three = four.clone();
    three.layers[3] = Layer { drawn: false, ..Default::default() };
    let Some(got5) = draw(three.clone(), Some(&b), &m4) else { return };
    close(got5, expected(&three, sample(&SH), &m4), "the fourth off");
    assert_ne!(got4, got5, "the fourth layer draws");
}

#[test]
fn opaque_fragments_match_the_general_entry_at_zero_and_partial_layer_weights() {
    let b = bundle(&[SH], 1);
    let mut m = maps([Curve::Gamma2; 2]);
    m.insert(90, ([0, 127, 0, 255], Curve::Linear));
    m.insert(91, ([173, 20, 32, 255], Curve::Srgb));
    let wall = Halo3Shader {
        page: Some(0),
        layers: vec![standard(true, 1.0, KEYS.map(Some))],
        ..Default::default()
    };
    let mut ground = Halo3Shader {
        family: Family::Terrain, blend: Some(90), page: Some(0),
        layers: vec![wall.layers[0].clone(); 4], ..Default::default()
    };
    ground.layers[1].maps[0] = Some(91);
    ground.layers[3].diffuse_coefficient = 0.3;
    for mut shader in [wall, ground] {
        let Some(fast) = draw(shader.clone(), Some(&b), &m) else { return };
        // A zero-period scrolling row leaves all coordinates unchanged
        // and routes this same material through the general program.
        shader.scroll = Some([[0.0; 3]; 6]);
        let full = draw(shader, Some(&b), &m).unwrap();
        close(fast, [full[0], full[1], full[2]], "opaque entry");
        assert_eq!(fast[3], full[3]);
    }
}

#[test]
fn reflected_terrain_uses_the_full_normal_nearby_and_mesh_normal_in_the_distance() {
    let b = bundle(&[SH], 1);
    let mut m = maps([Curve::Linear; 2]);
    m.insert(12, ([240, 160, 255, 255], Curve::Linear));
    m.insert(90, ([255, 0, 0, 0], Curve::Linear));
    let terrain = |bump| Halo3Shader {
        family: Family::Terrain, page: Some(0), blend: Some(90),
        layers: vec![standard(bump, 1.0, KEYS.map(Some))],
        ..Default::default()
    };
    let Some(full) = draw(terrain(true), Some(&b), &m) else { return };
    let flat = draw(terrain(false), Some(&b), &m).unwrap();
    assert_ne!(full, flat, "test lighting must distinguish the two normals");
    let reflected = |z| draw_packed(terrain(true), Some(&b), &m, 1.0, [0.5; 2], LevelFog::Halo2, None,
        [0, 1, 2], None, TestView::Mirror(z)).unwrap();
    assert_eq!(reflected(6.0), full);
    assert_eq!(reflected(40.0), flat);
}

#[test]
fn h3_world_terrain_detail_uses_the_spare_triplet_in_channel_order() {
    use h3_tags::shader::DetailBump;
    let b = bundle(&[SH], 1);
    let mut m = maps([Curve::Gamma2; 2]);
    m.insert(80, ([51, 102, 153, 204], Curve::Linear));
    for gap in 0..4 {
        let mut s = Halo3Shader {
            family: Family::Terrain,
            page: Some(0),
            layers: vec![standard(true, 1.0, KEYS.map(Some)); 4],
            blend: Some(80),
            ..Default::default()
        };
        s.layers[gap] = Layer { drawn: false, ..Default::default() };
        let mut baked = s.clone();
        for (i, xy) in [[198, 210], [102, 225], [194, 187], [210, 223]].into_iter().enumerate() {
            if i == gap {
                continue;
            }
            let map = 100 + i as u64;
            s.terrain_bumps[i] = Some(DetailBump { map: Some(map), transform: [1.0, 1.0, 0.0, 0.0] });
            m.insert(map, ([xy[0], xy[1], 0, 255], Curve::Linear));
            // The signed sum is one sample at base + detail - 0.5.
            // Half a byte of rounding fits the existing pixel tolerance.
            let combined = [BUMP[0] - 128 + xy[0], xy[1] - (128 - BUMP[1]), 0, 255];
            m.insert(map + 10, (combined, Curve::Linear));
            baked.layers[i].maps[2] = Some(map + 10);
        }
        let Some(got) = draw(s.clone(), Some(&b), &m) else { return };
        close(got, expected(&baked, sample(&SH), &m), "terrain detail normals");
        let mut absent = m.clone();
        absent.retain(|k, _| *k < 100);
        let Some(flat) = draw(s.clone(), Some(&b), &absent) else { return };
        close(flat, expected(&s, sample(&SH), &absent), "missing details keep the base normal");
        assert_ne!(got, flat, "gap {gap}");
    }
}

#[test]
fn h3_world_a_self_illuminated_part_adds_its_glow() {
    // A dim lit part: the glow is most of the colour.
    let mut m = maps([Curve::Gamma2; 2]);
    m.insert(60, ([90, 180, 240, 255], Curve::Srgb));
    m.insert(61, ([150, 120, 128, 255], Curve::Gamma2));
    let b = bundle(&[SH], 1);
    let dark = Halo3Shader { page: Some(0), albedo_color: [0.1, 0.1, 0.1, 1.0], layers: vec![standard(false, 1.0, KEYS.map(Some))], ..Default::default() };
    let Some(plain) = draw(dark.clone(), Some(&b), &m) else { return };
    let mut seen = vec![plain];
    for (detail, times_diffuse, what) in [(false, None, "simple"), (true, None, "illum_detail"), (false, Some(0.5), "self_illum_times_diffuse")] {
        let lit = Halo3Shader {
            self_illum: Some(SelfIllum {
                detail,
                maps: [Some(60), Some(61)],
                color: [0.9, 0.6, 0.3, 1.0],
                intensity: 0.4,
                times_diffuse,
                ..Default::default()
            }),
            ..dark.clone()
        };
        let Some(got) = draw(lit.clone(), Some(&b), &m) else { return };
        close(got, expected(&lit, sample(&SH), &m), what);
        seen.push(got);
    }
    assert!(seen[1] != seen[0] && seen[2] != seen[1], "the glow adds, the detail map changes it: {seen:?}");
}

#[test]
fn h3_world_each_albedo_option_draws_the_reference() {
    let mut m = maps([Curve::Gamma2; 2]);
    m.insert(70, ([200, 90, 160, 255], Curve::Gamma2));
    m.insert(71, ([255, 40, 120, 255], Curve::Linear));
    let b = bundle(&[SH], 1);
    let base = Halo3Shader { page: Some(0), albedo_color: [0.9, 0.7, 0.5, 1.0], layers: vec![standard(false, 1.0, KEYS.map(Some))], ..Default::default() };
    let mut seen = Vec::new();
    for (albedo, second) in [(Albedo::Default, None), (Albedo::ConstantColor, None), (Albedo::TwoDetail, Some(70)), (Albedo::ColorMask, Some(71)), (Albedo::TwoChangeColor, Some(71)), (Albedo::FourChangeColor, Some(71))] {
        let s = Halo3Shader { albedo, second, mask_colors: [[0.3, 0.6, 0.9, 1.0], [0.8, 0.2, 0.4, 1.0], [0.5, 0.5, 0.5, 1.0]], ..base.clone() };
        let Some(got) = draw(s.clone(), Some(&b), &m) else { return };
        close(got, expected(&s, sample(&SH), &m), &format!("{albedo:?}"));
        seen.push(got);
    }
    for i in 1..seen.len() {
        assert_ne!(seen[i], seen[0], "option {i} draws differently from default");
    }
}

/// two_change_color's albedo entry point (efp_mp_arms_metal's): base times
/// detail times 4.59479, each change colour mixed in by its channel of the
/// change colour map, no albedo_color.
#[test]
fn two_change_color_tints_by_the_change_colour_map() {
    let option = |mask: [f32; 3], colors| PixelAlbedo::TwoChangeColor { mask, curve: Curve::Linear, colors };
    let bd = [0.2, 0.1, 0.05];
    let colors = [[0.5, 1.0, 0.25], [1.0, 0.5, 0.0]];
    let m = reference::DETAIL_MULTIPLIER;
    // No mask: untinted, whatever the colours and albedo_color.
    let plain = reference::albedo(&option([0.0; 3], colors), bd, [0.1; 3]);
    let want = bd.map(|v| v * m);
    assert!(plain.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{plain:?}");
    // Red all primary, green all secondary: the product of the two.
    let both = reference::albedo(&option([1.0, 1.0, 0.0], colors), bd, [0.1; 3]);
    let want: [f32; 3] = std::array::from_fn(|c| bd[c] * m * colors[0][c] * colors[1][c]);
    assert!(both.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{both:?}");
    // Half red: halfway to the primary.
    let half = reference::albedo(&option([0.5, 0.0, 0.0], colors), bd, [0.1; 3]);
    let want: [f32; 3] = std::array::from_fn(|c| bd[c] * m * (0.5 * colors[0][c] + 0.5));
    assert!(half.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-6), "{half:?}");
    // White colours (a part with no object): no tint.
    let w = reference::WHITE_CHANGE_COLOURS;
    assert_eq!(reference::albedo(&option([1.0; 3], [w[0], w[1]]), bd, [0.1; 3]), want_plain(bd));
}

fn want_plain(bd: [f32; 3]) -> [f32; 3] {
    bd.map(|v| v * reference::DETAIL_MULTIPLIER)
}

#[test]
fn simple_cutouts_match_the_general_entry_either_side_of_the_alpha_reference() {
    let b = bundle(&[SH], 1);
    let mut m = maps([Curve::Srgb, Curve::Gamma2]);
    for alpha in [127, 128] {
        m.insert(80, ([0, 0, 0, alpha], Curve::Linear));
        let mut leaf = Halo3Shader {
            page: Some(0),
            layers: vec![standard(false, 0.73, KEYS.map(Some))],
            alpha_test: Some(Some(80)),
            albedo_color: [0.3, 0.8, 0.4, 1.0],
            ..Default::default()
        };
        let Some(fast) = draw(leaf.clone(), Some(&b), &m) else { return };
        // A stationary scrolling row selects the general entry.
        leaf.scroll = Some([[0.0; 3]; 6]);
        let full = draw(leaf, Some(&b), &m).unwrap();
        assert_eq!(fast == [0, 0, 0, 255], alpha == 127);
        close(fast, [full[0], full[1], full[2]], "simple cutout");
    }
}

#[test]
fn h3_world_an_alpha_tested_part_is_cut_where_the_map_is_clear() {
    let mut m = maps([Curve::Gamma2; 2]);
    m.insert(80, ([255, 255, 255, 0], Curve::Linear));
    m.insert(81, ([255, 255, 255, 200], Curve::Linear));
    let b = bundle(&[SH], 1);
    let s = |key| Halo3Shader { page: Some(0), layers: vec![standard(false, 1.0, KEYS.map(Some))], alpha_test: Some(Some(key)), ..Default::default() };
    let Some(cut) = draw(s(80), Some(&b), &m) else { return };
    assert_eq!(cut, [0, 0, 0, 255], "clear alpha: the clear colour stays");
    let Some(kept) = draw(s(81), Some(&b), &m) else { return };
    close(kept, expected(&s(81), sample(&SH), &m), "opaque alpha");
    // The opaque texel must still be cut by its second map, even though
    // there is no terrain layer or bump to request the shared slot.
    let multiplied = Halo3Shader { alpha_multiply: Some(80), ..s(81) };
    let Some(masked) = draw(multiplied, Some(&b), &m) else { return };
    assert_eq!(masked, cut, "clear alpha multiplier");
    assert!(reference::ALPHA_REFERENCE > 0.0 && 200.0 / 255.0 >= reference::ALPHA_REFERENCE);
}

#[test]
fn h3_world_the_uniform_block_carries_the_material() {
    use h3_render::world::batch_uniform;
    let s = Halo3Shader {
        albedo_color: [0.1, 0.2, 0.3, 0.4],
        layers: vec![Layer {
            drawn: true,
            bump: true,
            transforms: [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0]],
            diffuse_coefficient: 0.5,
            maps: [None, None, Some(3)],
        }],
        blend_transform: [2.0, 2.0, 0.5, 0.5],
        ..Default::default()
    };
    let curves = [[Curve::Srgb, Curve::Linear], [Curve::Gamma2; 2], [Curve::Gamma2; 2], [Curve::Gamma2; 2]];
    let u = batch_uniform(&s, true, curves, [true, false, false, false]);
    assert_eq!(&u[0..4], &[0.1, 0.2, 0.3, 0.4]);
    assert_eq!(&u[4..8], &[0.0, 1.0, 0.0, 1.0], "unused (the camera block's), lit, standard, layer 0 drawn");
    assert_eq!(&u[8..12], &[2.0, 2.0, 0.5, 0.5]);
    assert_eq!(&u[12..24], &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0, 11.0, 12.0]);
    assert_eq!(&u[48..52], &[0.5, 0.0, 0.0, 0.0], "diffuse; no layers 1 and 2");
    assert_eq!(&u[52..56], &[1.0, 0.0, 0.0, 0.0], "bump");
    assert_eq!((u[56], u[60]), (2.0, 0.0), "the curves");
    // A bump flag with no bump map bound draws flat; a terrain says so.
    let flat = batch_uniform(&Halo3Shader { family: Family::Terrain, ..s.clone() }, false, curves, [false; 4]);
    assert_eq!((flat[5], flat[6], flat[52]), (0.0, 1.0, 0.0));
    let mut gap = Halo3Shader { family: Family::Terrain, layers: vec![Layer::default(); 3], ..Default::default() };
    gap.layers[1].drawn = false;
    assert_eq!(batch_uniform(&gap, true, curves, [false; 4])[7], 5.0, "layers 0 and 2 drawn");
    // A fourth layer: drawn bit 3, its transforms after the block's other
    // fields (`xforms_3`, floats 100 to 111), its per-layer slots in w.
    gap.layers.push(Layer { transforms: [[13.0; 4], [14.0; 4], [15.0; 4]], diffuse_coefficient: 0.25, bump: true, ..Default::default() });
    let g4 = batch_uniform(&gap, true, curves, [false, false, false, true]);
    assert_eq!(g4[7], 13.0, "layers 0, 2 and 3 drawn");
    assert_eq!(&g4[100..112], &[13.0, 13.0, 13.0, 13.0, 14.0, 14.0, 14.0, 14.0, 15.0, 15.0, 15.0, 15.0]);
    assert_eq!((g4[51], g4[55], g4[59], g4[63]), (0.25, 1.0, 1.0, 1.0));
    // Self-illumination: its transforms in layer 1's base and detail slots.
    let glow = Halo3Shader {
        self_illum: Some(SelfIllum { detail: true, transforms: [[3.0; 4], [5.0; 4]], color: [0.5, 0.25, 0.125, 1.0], intensity: 2.0, ..Default::default() }),
        ..s.clone()
    };
    let g = batch_uniform(&glow, true, curves, [false; 4]);
    assert_eq!((&g[24..28], &g[28..32]), (&[3.0; 4][..], &[5.0; 4][..]));
    assert_eq!(&g[64..72], &[0.5, 0.25, 0.125, 1.0, 2.0, 4.59479, 1.0, 0.0], "g_alt_exposure.x is the camera block's");
    assert_eq!(Camera { exposure: 3.0, alt_exposure: 0.25, time: 7.5 }.bytes(), [3.0, 0.25, 7.5, 0.0], "g_exposure.x, g_alt_exposure.x and the animation clock");
    assert_eq!(&u[64..72], &[0.0; 8], "no glow");
    // plasma, 3-channel and multilayer: z 3, 4, 5; the extra colours and
    // scalars after the atmosphere; the plasma's detail slot is its second
    // noise map's, the multiply map's transform layer 2's bump slot's.
    use h3_tags::shader::Glow;
    for (glow, z) in [(Glow::Plasma, 3.0), (Glow::ThreeChannel, 4.0), (Glow::Multilayer, 5.0), (Glow::MapAlpha, 6.0), (Glow::Meter, 7.0), (Glow::FromDiffuse, 8.0)] {
        let shader = Halo3Shader {
            self_illum: Some(SelfIllum {
                glow,
                colors: [[0.1, 0.2, 0.3, 0.4], [0.5, 0.6, 0.7, 0.8]],
                scalars: [16.0, 4.0, 32.0, 1.0, 2.0, 3.0, 4.0, 5.0],
                ..Default::default()
            }),
            alpha_multiply_transform: [9.0; 4],
            ..s.clone()
        };
        let g = batch_uniform(&shader, true, curves, [false; 4]);
        assert_eq!(g[70], z);
        assert_eq!(&g[GLOW..GLOW + 8], &[0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8]);
        assert_eq!(&g[GLOW + 8..GLOW + 16], &[16.0, 4.0, 32.0, 1.0, 2.0, 3.0, 4.0, 5.0]);
        assert_eq!(&g[44..48], &[9.0; 4]);
    }
    // The animated parameters: five ramps (from, to, period) at ANIM.
    let moving = Halo3Shader {
        self_illum: Some(SelfIllum { animation: [[0.0, 1.0, 4.0], [0.0; 3], [0.0; 3], [0.0; 3], [0.5, 2.0, 3.0]], ..Default::default() }),
        ..s.clone()
    };
    let m = batch_uniform(&moving, true, curves, [false; 4]);
    assert_eq!(&m[ANIM..ANIM + 3], &[0.0, 1.0, 4.0]);
    assert_eq!(&m[ANIM + 16..ANIM + 19], &[0.5, 2.0, 3.0]);
    assert_eq!(m[ANIM + 3], 0.0);
    // self_illum_times_diffuse: z 2, its blend in w.
    let times = Halo3Shader { self_illum: Some(SelfIllum { times_diffuse: Some(0.25), ..Default::default() }), ..s.clone() };
    let t = batch_uniform(&times, true, curves, [false; 4]);
    assert_eq!((t[70], t[71]), (2.0, 0.25));
    // The change colours: white, alpha 1, past the block's other fields.
    use h3_render::world::{ANIM, ATMOSPHERE, BATCH_FLOATS, CHANGE_COLOURS, DECAL, ENV, EXT, EXT_XFORMS, GLOW};
    assert_eq!((BATCH_FLOATS, ANIM), (312, GLOW + 16), "the animated parameters follow the glow");
    assert_eq!((EXT, EXT_XFORMS), (ANIM + 20, ANIM + 24), "detail bump and parallax follow the animated parameters");
    assert_eq!((ATMOSPHERE + 28, GLOW), (160, 160), "the glow's vectors follow the atmosphere");
    assert_eq!(&u[GLOW..BATCH_FLOATS], &[0.0; 152][..], "no glow, nothing animated, no detail bump or parallax, no scrolling layers");
    // A foliage material's sway: the amplitude, drawn.
    let leaf = Halo3Shader { sway: Some(0.04), ..s.clone() };
    let l = batch_uniform(&leaf, true, curves, [false; 4]);
    assert_eq!(&l[h3_render::world::SWAY..h3_render::world::SWAY + 4], &[0.04, 1.0, 0.0, 0.0]);
    // Detail bump and parallax: the flags and the two transforms.
    let bumped = Halo3Shader {
        detail_bump: Some(h3_tags::shader::DetailBump { map: Some(5), transform: [3.0, 4.0, 0.5, 0.25] }),
        parallax: Some(h3_tags::shader::Parallax { map: Some(6), transform: [2.0, 2.0, 0.1, 0.2], scale: 0.02, interpolated: true }),
        ..s.clone()
    };
    let b = batch_uniform(&bumped, true, curves, [false; 4]);
    assert_eq!(&b[EXT..EXT + 3], &[1.0, 2.0, 0.02]);
    assert_eq!((&b[EXT_XFORMS..EXT_XFORMS + 4], &b[EXT_XFORMS + 4..EXT_XFORMS + 8]), (&[3.0, 4.0, 0.5, 0.25][..], &[2.0, 2.0, 0.1, 0.2][..]));
    // A terrain's environment map: the tint with w 1, each layer's
    // contribution and steepness, then its specular tint.
    let mut layers = [[0.0f32; 5]; 4];
    layers[1] = [0.5, 3.0, 0.1, 0.2, 0.3];
    let terrain = Halo3Shader { env: Some(h3_tags::shader::TerrainEnv { map: Some(9), tint: [1.0, 0.5, 0.25], layers }), ..s.clone() };
    let t = batch_uniform(&terrain, true, curves, [false; 4]);
    assert_eq!(&t[ENV..ENV + 4], &[1.0, 0.5, 0.25, 1.0]);
    assert_eq!(&t[ENV + 8..ENV + 10], &[0.5, 3.0]);
    assert_eq!(&t[ENV + 24..ENV + 27], &[0.1, 0.2, 0.3]);
    assert_eq!(&u[ENV..ENV + 36], &[0.0; 36][..], "a material with no environment map draws none");
    assert_eq!(&u[CHANGE_COLOURS..CHANGE_COLOURS + 16], &[1.0; 16][..]);
    assert_eq!((DECAL, ATMOSPHERE), (128, 132), "the decal, then the atmosphere");
    // No atmosphere until a level's is put: c234.w -1, the vertex stage's
    // skip (`setp_ge`), every other lane 0.
    let off: Vec<f32> = h3_tags::shader::ATMOSPHERE_OFF.iter().flatten().copied().collect();
    assert_eq!(&u[ATMOSPHERE..GLOW], &off[..]);
    assert_eq!(u[ATMOSPHERE + 7], -1.0);
    // The albedo option: its colours, the option and the alpha test.
    let mask = Halo3Shader {
        albedo: Albedo::ColorMask,
        second_transform: [6.0; 4],
        alpha_test: Some(None),
        alpha_test_transform: [7.0; 4],
        mask_colors: [[0.1; 4], [0.2; 4], [0.5; 4]],
        ..s.clone()
    };
    let c = batch_uniform(&mask, true, curves, [false; 4]);
    assert_eq!((&c[36..40], &c[40..44]), (&[6.0; 4][..], &[7.0; 4][..]));
    assert_eq!((c[72], c[76], c[80], c[84], c[85]), (0.1, 0.2, 0.5, 3.0, 1.0));
    assert_eq!((u[84], u[85]), (0.0, 0.0));
    // Lit per vertex: params.y is 2 with the atlas bound, 0 without.
    let pv = Halo3Shader { per_vertex: true, ..s.clone() };
    assert_eq!(batch_uniform(&pv, true, curves, [false; 4])[5], 2.0);
    assert_eq!(batch_uniform(&pv, false, curves, [false; 4])[5], 0.0);
}

/// One retail-shaped vertex of a per-vertex SH stream: five big-endian
/// `BYTE4N` words, each exponent, blue, green, red; the dominant light,
/// then SH coefficients 0 to 3 (docs/games/h3/lighting.md, "Per-vertex SH").
const PER_VERTEX: [u8; 20] = [
    0xf8, 0x20, 0x40, 0x7f, //
    0x00, 0x30, 0x50, 0x60, //
    0xfc, 0xf0, 0x10, 0x08, //
    0x04, 0x02, 0x04, 0x06, //
    0xfc, 0x80, 0xe0, 0x00,
];

/// `static_per_vertex`'s vertex shader on [`PER_VERTEX`], by hand from its
/// microcode: a word's `x`, `y`, `z` (red, green, blue: the low three
/// bytes, low first) over 127 times `exp2(31.75 * w)`, `w` the high byte
/// over 127; `o5..o7` the red, green, blue of coefficients 0 to 3, `o8`
/// the dominant light. As a bundle texel: `sh[k]` coefficient `k`, the
/// dominant light in `w` of 0 to 2.
fn per_vertex_by_hand() -> [[f32; 4]; 4] {
    let s = |b: u8| (f32::from(b as i8) / 127.0).max(-1.0);
    let word = |i: usize| {
        let w = &PER_VERTEX[4 * i..4 * i + 4];
        let e = (31.75 * s(w[0])).exp2();
        [s(w[3]) * e, s(w[2]) * e, s(w[1]) * e]
    };
    let d = word(0);
    // The exponents: 2^-2, 2^0, 2^-1, 2^1, 2^-1.
    assert!((d[0] - 0.25).abs() < 1e-6 && (word(3)[0] - 12.0 / 127.0).abs() < 1e-6, "{d:?}");
    assert!((word(4)[2] + 0.5).abs() < 1e-6, "-128 clamps to -1");
    std::array::from_fn(|k| {
        let c = word(k + 1);
        [c[0], c[1], c[2], if k < 3 { d[k] } else { 0.0 }]
    })
}

/// A part lit per vertex reads its vertex's texel of the bundle's stream
/// atlas, the texel its lightmap coordinates address: here the second
/// vertex of the second stream, every vertex of the triangle on it, so
/// the pixel is static_per_vertex's maths on that one vertex.
#[test]
fn h3_world_a_part_lit_per_vertex_draws_its_vertex_sh() {
    use level_packs::lightmap_bundle::{Stream, StreamData, atlas_coordinates};
    let texel = per_vertex_by_hand();
    let level = |ts: &[[[f32; 4]; 4]]| ShLevel { sh: std::array::from_fn(|k| ts.iter().map(|t| t[k].map(f16_pack)).collect()) };
    let mut b = bundle(&[SH], 1);
    b.streams = vec![
        Stream { index: 0, data: StreamData::Halo3(level(&[SH, SH, SH])) },
        Stream { index: 1, data: StreamData::Halo3(level(&[SH, texel])) },
    ];
    let (w, h, atlas) = h3_render::world::atlas_texels(&b).expect("Halo 3 streams");
    assert_eq!((w, h), (level_packs::lightmap_bundle::STREAM_ATLAS_WIDTH, 1));
    assert_eq!(atlas.sh[0][4], texel[0].map(f16_pack), "stream 1 starts after stream 0's three vertices");
    let m = maps([Curve::Gamma2; 2]);
    let shader = Halo3Shader { per_vertex: true, layers: vec![standard(false, 0.85, KEYS.map(Some))], ..Default::default() };
    let Some(got) = draw_with(shader.clone(), Some(&b), &m, 1.0, atlas_coordinates(4)) else { return };
    close(got, expected(&shader, sample(&texel), &m), "per vertex");
    // The page's texel draws differently: the atlas was read, not the page.
    let Some(paged) = draw_with(Halo3Shader { per_vertex: false, page: Some(0), ..shader.clone() }, Some(&b), &m, 1.0, [0.5, 0.5]) else { return };
    assert_ne!(got, paged);
    // No streams: the mean light.
    let mut none = b.clone();
    none.streams.clear();
    let Some(mean) = draw_with(shader.clone(), Some(&none), &m, 1.0, atlas_coordinates(4)) else { return };
    let levels: Vec<&ShLevel> = none.sh_pages.iter().map(|p| &p.mips[0]).collect();
    close(mean, expected(&shader, sample(&mean_texel(&levels)), &m), "no streams");
}

/// Guardian's camera exposure (its `cfxs`): the luminance feedback on,
/// held between 1.25 and 2.5 stops; the alt exposure `globals\default`'s.
const GUARDIAN: Exposure = Exposure {
    auto: true,
    exposure: 0.0,
    minimum: 1.25,
    maximum: 2.5,
    auto_target: -4.4739,
    alt: Some(AltExposure { stops: 0.0, blend: 0.3 }),
    feedback: Some(Feedback { rate: 0.02, window: 1.0 / 30.0, blend: 0.2 }),
};

fn lit(texels: &[[[f32; 4]; 4]], exposure: Option<Exposure>) -> Bundle {
    let mut b = bundle(texels, 1);
    b.manifest.exposure = exposure;
    b
}

/// The exposure a level starts at: the settings' `exposure` clamped to
/// their bounds as 0x8216b4b8 clamps, feedback on or off; the feedback
/// moves it from there each frame (`h3_exposure.rs`).
#[test]
fn h3_world_the_level_exposure_starts_at_retails_clamped_stops() {
    use h3_render::world::{EXPOSURE, EXPOSURE_SCALE, exposure};
    // default.xex 0x82000c3c.
    assert!((EXPOSURE_SCALE - 0.669_43).abs() < 1e-5, "{EXPOSURE_SCALE}");
    // L00 alone at 1 / 0.886227: irradiance 1 on every normal.
    let white = [[1.0 / 0.886_227, 1.0 / 0.886_227, 1.0 / 0.886_227, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    let fixed = Exposure { auto: false, exposure: 2.0, minimum: 1.0, maximum: 3.0, auto_target: 0.0, alt: None, feedback: None };
    let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-3 * want, "{got} against {want}");
    // The feedback off: the settings' exposure, clamped.
    near(exposure(Some(&lit(&[white], Some(fixed)))), 0.669_43 * 4.0);
    near(exposure(Some(&lit(&[white], Some(Exposure { exposure: 5.0, ..fixed })))), 0.669_43 * 8.0);
    near(exposure(Some(&lit(&[white], Some(Exposure { exposure: -1.0, ..fixed })))), 0.669_43 * 2.0);
    // A minimum past the maximum takes the maximum, as 0x8216b4b8 does.
    near(exposure(Some(&lit(&[white], Some(Exposure { minimum: 4.0, ..fixed })))), 0.669_43 * 8.0);
    // The feedback on: the same start, whatever the light. Guardian's
    // exposure 0 is under its 1.25 minimum.
    near(exposure(Some(&lit(&[white], Some(GUARDIAN)))), 0.669_43 * 1.25f32.exp2());
    let twice = white.map(|v| v.map(|x| x * 2.0));
    near(exposure(Some(&lit(&[twice], Some(GUARDIAN)))), 0.669_43 * 1.25f32.exp2());
    // No camera exposure, no bundle.
    assert_eq!(exposure(Some(&lit(&[white], None))), EXPOSURE);
    assert_eq!(exposure(None), EXPOSURE);
}

/// Self-illumination's `g_alt_exposure.x` follows default.xex: `alt =
/// stops + (exposure stops - stops) * blend`, `2^(alt - exposure stops)`;
/// 1 with no camera exposure or no alt settings.
#[test]
fn h3_world_the_alt_exposure_follows_the_camera_settings() {
    use h3_render::world::{alt_exposure, alt_exposure_of_stops};
    let near = |got: f32, want: f32| assert!((got - want).abs() < 1e-5 * want, "{got} against {want}");
    // Guardian's (0 and 0.3) at its 2.5-stop maximum: 2^(0.75 - 2.5).
    let a = GUARDIAN.alt.unwrap();
    near(alt_exposure_of_stops(2.5, &a), (-1.75f32).exp2());
    // A blend of 1 follows the exposure: no change.
    near(alt_exposure_of_stops(2.5, &AltExposure { stops: -3.0, blend: 1.0 }), 1.0);
    // A blend of 0 holds the alt stops.
    near(alt_exposure_of_stops(2.0, &AltExposure { stops: 1.0, blend: 0.0 }), 0.5);
    // At Guardian's start, 1.25 stops: 2^(0.375 - 1.25).
    let dim = SH.map(|v| v.map(|x| x * 0.25));
    near(alt_exposure(Some(&lit(&[dim], Some(GUARDIAN)))), (-0.875f32).exp2());
    assert_eq!(alt_exposure(Some(&lit(&[dim], Some(Exposure { alt: None, ..GUARDIAN })))), reference::ALT_EXPOSURE);
    assert_eq!(alt_exposure(None), reference::ALT_EXPOSURE);
    assert_eq!(Camera::of(None), Camera::at(1.0));
}

/// final_composite's tone curve from retail's constants: `(W, 1.5 / W, 0,
/// -0.5 / W^3)` for the rasterizer global `W`, so `1.5 x - 0.5 x^3` at
/// `W = 1`; the frame takes it gamma 2 after the LDR target's clamp.
#[test]
fn h3_world_the_tone_curve_is_final_composites() {
    use reference::{TONE_WHITE, tone, tone_curve_constants, to_screen};
    assert_eq!(TONE_WHITE, 1.0);
    assert_eq!(tone_curve_constants(1.0), [1.0, 1.5, 0.0, -0.5]);
    let w2 = tone_curve_constants(2.0);
    assert!((w2[0] - 2.0).abs() < 1e-6 && (w2[1] - 0.75).abs() < 1e-6 && (w2[3] + 0.0625).abs() < 1e-6, "{w2:?}");
    // Black stays black, white stays white and is flat there; above white
    // is white; mid-grey is lifted.
    assert_eq!(tone(0.0), 0.0);
    assert_eq!(tone(1.0), 1.0);
    assert_eq!(tone(4.0), 1.0);
    assert_eq!(tone(0.5), 0.6875);
    assert!(tone(0.99) > tone(0.98) && tone(0.99) < 1.0);
    // To the screen: clamped to the LDR target's 0..1 first, NaN to 0.
    assert_eq!(to_screen(-1.0), 0.0);
    assert_eq!(to_screen(f32::NAN), 0.0);
    assert_eq!(to_screen(9.0), 1.0);
    assert_eq!(to_screen(0.5), 0.6875f32.sqrt());
}

/// A texel drawn at Guardian's exposure is retail's static_per_pixel at
/// that `g_exposure.x`, then final_composite's tone curve:
/// `x = albedo * E / pi * diffuse_coefficient * 0.66943 * 2^stops`,
/// `sqrt(1.5 x - 0.5 x^3)`, here at the 2.5-stop maximum.
#[test]
fn h3_world_a_texel_at_guardians_exposure_is_retails() {
    use h3_render::world::exposure_of_stops;
    let dim = SH.map(|v| v.map(|x| x * 0.5));
    let b = lit(&[dim], Some(GUARDIAN));
    let x = exposure_of_stops(GUARDIAN.maximum);
    assert!((x - 0.669_43 * 2.5f32.exp2()).abs() < 1e-4, "{x}");
    let m = maps([Curve::Gamma2; 2]);
    let shader = Halo3Shader {
        page: Some(0),
        albedo_color: [0.9, 1.0, 0.8, 1.0],
        layers: vec![standard(false, 0.85, KEYS.map(Some))],
        ..Default::default()
    };
    let Some(got) = draw_at(shader, Some(&b), &m, x) else { return };
    // Retail's maths by hand: gamma-2 fetches, the albedo entry point's
    // 4.59479, the SH at the flat normal, the exposure, the tone curve and
    // the sqrt.
    let e = sample(&dim).irradiance([0.0, 0.0, 1.0], &[]);
    let g2 = |c: u8| (f32::from(c) / 255.0).powi(2);
    let want: [u8; 3] = std::array::from_fn(|c| {
        let albedo = g2(BASE[c]) * g2(DETAIL[c]) * 4.594_79 * [0.9, 1.0, 0.8][c];
        let v = (albedo * e[c] / std::f32::consts::PI * 0.85 * x).max(0.0);
        assert!(v < 1.0, "channel {c} clips: {v}");
        let out = (1.5 * v - 0.5 * v * v * v).sqrt();
        (out * 255.0).round() as u8
    });
    close(got, want, "guardian's exposure");
}

/// A game view's world stage culls its selection on the GPU
/// (`GpuWorld::culled_selection_draws`): a Halo 3 batch in it draws as
/// packets in that path, the pixel the family's own pipeline draws, and
/// the cull keeps its part.
#[test]
fn h3_world_a_culled_game_view_draws_the_halo3_batch() {
    use native_render::camera::RenderCamera;
    use native_render::gpu::GpuWorld;
    use native_render::program::{ProgramSet, VIEW_CONSTANTS, ViewInputs};
    use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
    use wgpu::{TextureFormat as F, TextureUsages as U};
    let m = maps([Curve::Gamma2; 2]);
    let shader = Halo3Shader { albedo_color: [0.9, 1.0, 0.8, 1.0], layers: vec![standard(true, 0.85, KEYS.map(Some))], ..Default::default() };
    // The family's pipeline drawing the same triangle directly.
    let Some(want) = draw(shader.clone(), None, &m) else { return };
    let ctx = gfx::GfxContext::headless().expect("draw found an adapter");
    const SIZE: u32 = 8;
    let section = SectionInput {
        positions: vec![[-1.0, -1.0, 0.0], [3.0, -1.0, 0.0], [-1.0, 3.0, 0.0]],
        uvs: vec![[0.5; 2]; 3],
        lightmap_uvs: vec![[0.5; 2]; 3],
        normals: vec![[0.0, 0.0, 1.0]; 3],
        binormals: vec![[0.0, 1.0, 0.0]; 3],
        tangents: vec![[1.0, 0.0, 0.0]; 3],
        parts: vec![PartInput { material: 3, transparent: false, triangles: vec![[0, 1, 2]] }],
        ..Default::default()
    };
    let mut b = WorldBuilder::new();
    b.add_section(Owner::Cluster(0), &section, &Placement::IDENTITY, None);
    let world = b.finish();
    let mut set = ProgramSet::new(&ctx.device, &ctx.queue, &world, HashMap::new(), &mut |_| None, &mut |_| None);
    let mut images = |key: u64| m.get(&key).map(|&(c, curve)| (Image::solid(c), curve));
    h3_render::world::install(&mut set, &ctx.device, &ctx.queue, &world, HashMap::from([(3, H3Look { tag: TagId(1), shader })]), &mut images, None, None, LevelFog::Halo2, &Default::default());
    let mut gpu = GpuWorld::with_programs(&ctx.device, &ctx.queue, world, set);
    let half = SIZE as f32 / 2.0;
    let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
    constants[0] = [1.0, 0.0, 0.0, 0.0];
    constants[1] = [0.0, 1.0, 0.0, 0.0];
    constants[3] = [0.0, 0.0, 0.0, 1.0];
    constants[10] = [half, -half, 0.0, 0.0];
    constants[11] = [half, half, 0.0, 0.0];
    let z = 16_777_215.0;
    let view = ViewInputs { eye_view: false, constants, guest_size: (SIZE, SIZE), size: (SIZE, SIZE), z_scale: z, w_clip: Some(([0.0, z], false)) };
    // The cull's lens: above the triangle, looking down at all of it.
    let camera = RenderCamera {
        position: [0.0, 0.0, 5.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        fov: 90f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, SIZE as i16, SIZE as i16],
        near: 0.0625,
        far: 1024.0,
    };
    let selection = gpu.select_unculled(&[(Owner::Cluster(0), 0)]).expect("the part is resident");
    assert!(gpu.prepare_selection(&ctx.device, F::Rgba8Unorm, F::Depth32Float, &selection));
    let texture = |format| ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
        usage: U::RENDER_ATTACHMENT | U::COPY_SRC, view_formats: &[],
    });
    let (color, depth) = (texture(F::Rgba8Unorm), texture(F::Depth32Float));
    let (cv, dv) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let target = gfx::RenderTarget {
        color: &cv, color_format: F::Rgba8Unorm, depth: Some(&dv), depth_format: Some(F::Depth32Float),
        size: (SIZE, SIZE), samples: 1,
    };
    let arena = gfx::ring::UploadPool::default().begin();
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: None,
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &cv, depth_slice: None, resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &dv, stencil_ops: None,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
        }),
        timestamp_writes: None, occlusion_query_set: None, multiview_mask: None,
    }));
    let culled = gpu.culled_selection_draws(&arena, &ctx.device, &ctx.queue, F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE),
        &selection, &view, &camera, native_render::lighting::Lighting::Retail, None, None);
    let culled = match culled {
        Ok(c) => c,
        Err(why) => panic!("the culled path refuses the halo 3 batch: {why}"),
    };
    assert_eq!((culled.draws.ranges, culled.draws.packets.len()), (1, 1));
    culled.dispatch.record(&mut enc);
    for (buffer, offset, bytes) in &culled.draws.writes {
        arena.write_front(&ctx.device, &ctx.queue, buffer, *offset, bytes);
    }
    gfx::renderer::encode_pass(&mut enc, &target, gfx::Clear::NONE, &culled.draws.packets);
    let front = arena.upload_commands(&ctx.queue);
    ctx.queue.submit(front.into_iter().chain([enc.finish()]));
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    assert_eq!(gpu.read_guest_drawn(&ctx.device, &ctx.queue), [true], "the cull keeps the part");
    let pixels = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    let got: [u8; 4] = pixels[at..at + 4].try_into().unwrap();
    close(got, [want[0], want[1], want[2]], "culled packets");

    // A mirror replays the same batch with its own eye. Any camera or
    // light-list write here would overwrite the main pass's live state.
    let mut mirror = view;
    mirror.constants[7] = [1.0, 2.0, -5.0, 1.0];
    let mut selection = selection;
    selection.replay = true;
    let replay = gpu.selection_draws_lit(F::Rgba8Unorm, F::Depth32Float, (SIZE, SIZE),
        &selection, &mirror, native_render::lighting::Lighting::Dynamic).expect("mirror packets");
    assert_eq!(replay.packets.len(), 1);
    assert_eq!(replay.writes.len(), 1, "only the view block changes");
    let (_, offset, bytes) = &replay.writes[0];
    assert_eq!(*offset, 0);
    let [x, y, z, _] = mirror.constants[7];
    assert!(bytes.ends_with(bytemuck::bytes_of(&[x, y, z, 0.0])), "mirror eye and replay marker");
}

/// The family's maps read through a sampler whose anisotropy follows the
/// Texture Filtering row, as Halo 2's plain world fetches do: 1 at
/// Retail, the row's clamp (16 at the Enhanced preset's 16x) otherwise,
/// so a map at a grazing angle keeps its detail.
#[test]
fn h3_world_the_maps_sampler_follows_the_texture_filtering_row() {
    use h3_render::world::{WRAP_CLAMPS, wrap_index, wrap_sampler};
    use native_render::options::{RenderOptions, TextureFiltering as T, set_texture_filtering};
    for row in [T::Retail, T::X4, T::X8, T::X16] {
        let d = wrap_sampler(row.clamp());
        assert_eq!(d.anisotropy_clamp, row.clamp().unwrap_or(1), "{row:?}");
        assert!(WRAP_CLAMPS.contains(&row.clamp()), "{row:?} has a view group");
        // Anisotropy needs every filter linear; the maps repeat.
        assert_eq!((d.mag_filter, d.min_filter), (wgpu::FilterMode::Linear, wgpu::FilterMode::Linear));
        assert_eq!(d.mipmap_filter, wgpu::MipmapFilterMode::Linear);
        assert_eq!((d.address_mode_u, d.address_mode_v), (wgpu::AddressMode::Repeat, wgpu::AddressMode::Repeat));
    }
    assert_eq!(RenderOptions::ENHANCED.texture_filtering, T::X16);
    set_texture_filtering(T::X16);
    assert_eq!(WRAP_CLAMPS[wrap_index()], Some(16));
    set_texture_filtering(T::Retail);
    assert_eq!(WRAP_CLAMPS[wrap_index()], None);
}

/// The halogram's source (the standard program with its arm) validates.
#[test]
fn h3_world_halogram_wgsl_validates() {
    let source = h3_render::world::source(Family::Halogram);
    let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
}

/// Each blend mode takes the factors default.xex's blend setter
/// (0x82196118) writes, alpha by the colour's; opaque blends nothing and
/// the modes with no traced blend are refused by number
/// (docs/games/h3/materials.md, "Blend modes").
#[test]
fn h3_world_each_blend_mode_takes_retails_blend_state() {
    use h3_render::world::blend_state;
    use h3_tags::shader::BlendMode;
    use wgpu::BlendFactor as F;
    use wgpu::BlendOperation as Op;
    let table = [
        (1, Op::Add, F::One, F::One),
        (2, Op::Add, F::Dst, F::Zero),
        (3, Op::Add, F::SrcAlpha, F::OneMinusSrcAlpha),
        (4, Op::Add, F::Dst, F::Src),
        (5, Op::Add, F::One, F::OneMinusSrcAlpha),
        (6, Op::Max, F::One, F::One),
        (7, Op::Add, F::One, F::OneMinusSrcAlpha),
        (8, Op::Add, F::DstAlpha, F::One),
        (9, Op::Add, F::SrcAlpha, F::One),
        (10, Op::Add, F::OneMinusSrcAlpha, F::SrcAlpha),
    ];
    assert_eq!(blend_state(BlendMode::OPAQUE), Ok(None));
    for (mode, operation, src_factor, dst_factor) in table {
        let c = wgpu::BlendComponent { src_factor, dst_factor, operation };
        assert_eq!(blend_state(BlendMode(mode)), Ok(Some(wgpu::BlendState { color: c, alpha: c })), "mode {mode}");
        assert!(BlendMode(mode).blended(), "mode {mode} sorts with the transparents");
    }
    for mode in [11, 12, 13, 255] {
        assert_eq!(blend_state(BlendMode(mode)), Err(BlendMode(mode)));
    }
    assert!(!BlendMode::OPAQUE.blended());
}

/// The batch block carries the blend mode, the halogram flag, glass's
/// Fresnel values and the edge fade where `standard.wgsl` reads them.
#[test]
fn h3_world_the_batch_block_carries_the_blend_values() {
    use h3_render::world::batch_uniform;
    use h3_tags::shader::{BlendMode, EdgeFade};
    let curves = [[Curve::Linear; 2]; h3_tags::shader::LAYERS];
    let glass = Halo3Shader { blend_mode: BlendMode::PRE_MULTIPLIED_ALPHA, fresnel: Some([0.1, 5.0, 0.05]), layers: vec![standard(true, 1.0, [None; 3])], ..Default::default() };
    let u = batch_uniform(&glass, false, curves, [false; h3_tags::shader::LAYERS]);
    assert_eq!((u[86], u[87]), (5.0, 0.0));
    assert_eq!(&u[88..92], &[0.1, 5.0, 0.05, 1.0]);
    assert_eq!(u[99], 0.0, "no edge fade");
    let halogram = Halo3Shader {
        family: Family::Halogram,
        blend_mode: BlendMode::ADDITIVE,
        edge_fade: Some(EdgeFade { edge_tint: [0.0, 0.1, 0.2], center_tint: [1.0, 0.9, 0.8], power: 2.0 }),
        layers: vec![standard(false, 1.0, [None; 3])],
        ..Default::default()
    };
    let u = batch_uniform(&halogram, false, curves, [false; h3_tags::shader::LAYERS]);
    assert_eq!((u[86], u[87], u[91]), (1.0, 1.0, 0.0));
    assert_eq!(&u[92..96], &[0.0, 0.1, 0.2, 2.0]);
    assert_eq!(&u[96..100], &[1.0, 0.9, 0.8, 1.0]);
}

/// A halogram's scope_blur glow, overlay and warp reach the batch block:
/// the overlay's transforms in the second, alpha test and multiply map
/// slots', the warp's in layer 3's.
#[test]
fn h3_world_the_batch_block_carries_a_halograms_overlay_warp_and_scope_blur() {
    use h3_render::world::{OVERLAY, WARP, batch_uniform};
    use h3_tags::shader::{Glow, Overlay, OverlayKind, SelfIllum, Warp};
    let curves = [[Curve::Linear; 2]; h3_tags::shader::LAYERS];
    let halogram = Halo3Shader {
        family: Family::Halogram,
        self_illum: Some(SelfIllum { glow: Glow::ScopeBlur, ..Default::default() }),
        overlay: Some(Overlay {
            kind: OverlayKind::MultiplyAndAdditiveDetail,
            tint: [0.5, 0.25, 1.0, 1.0],
            intensity: 2.0,
            maps: [Some(1), Some(2), Some(3)],
            transforms: [[1.0, 2.0, 3.0, 4.0], [5.0, 6.0, 7.0, 8.0], [9.0, 10.0, 11.0, 12.0]],
        }),
        warp: Some(Warp { map: Some(4), transform: [5.0, 8.0, 0.0, 0.0], amount: [0.25, -0.5] }),
        layers: vec![standard(false, 1.0, [None; 3])],
        ..Default::default()
    };
    let u = batch_uniform(&halogram, false, curves, [false; h3_tags::shader::LAYERS]);
    assert_eq!(u[70], 9.0, "scope_blur");
    assert_eq!(&u[OVERLAY..OVERLAY + 3], &[2.0, 2.0, 0.0]);
    assert_eq!(&u[OVERLAY + 4..OVERLAY + 8], &[0.5, 0.25, 1.0, 1.0]);
    assert_eq!(&u[36..40], &[5.0, 6.0, 7.0, 8.0], "overlay_map takes the second map's slot");
    assert_eq!(&u[40..44], &[9.0, 10.0, 11.0, 12.0], "overlay_detail_map takes the alpha test map's");
    assert_eq!(&u[44..48], &[1.0, 2.0, 3.0, 4.0], "overlay_multiply_map takes the multiply map's");
    assert_eq!(&u[WARP..WARP + 3], &[1.0, 0.25, -0.5]);
    assert_eq!(&u[100..104], &[5.0, 8.0, 0.0, 0.0], "the warp map's transform is layer 3's base");
    let plain = batch_uniform(&Halo3Shader { overlay: None, warp: None, ..halogram }, false, curves, [false; h3_tags::shader::LAYERS]);
    assert_eq!((plain[OVERLAY], plain[WARP]), (0.0, 0.0));
}

/// The blended pixel by its ucode: glass's alpha is the albedo's plus the
/// Fresnel curve and bias, saturated, and pre-multiplied alpha scales
/// the colour by it; the halogram writes its glow faded from edge to
/// centre. An alpha-blended material keeps its albedo's alpha.
#[test]
fn h3_world_the_blended_pixel_follows_the_ucode() {
    use reference::{PixelBlend, blended, edge_fade, glass_alpha, ucode_pow};
    assert!((ucode_pow(0.5, 2.0) - 0.25).abs() < 1e-6);
    assert!((ucode_pow(-0.5, 2.0) - 0.25).abs() < 1e-6, "|x|");
    assert!(ucode_pow(0.0, 2.0).abs() < 1e-6);
    // Facing the eye: the curve's term is 0, the coefficient alone.
    assert!((glass_alpha(0.2, 1.0, [0.1, 5.0, 0.05]) - 0.35).abs() < 1e-6);
    // Grazing: the curve's term is 1, saturated.
    assert_eq!(glass_alpha(0.2, 0.0, [0.1, 5.0, 0.05]), 1.0);
    assert_eq!(edge_fade([0.0; 3], [1.0; 3], 1.0, 0.5), [0.5; 3]);
    assert_eq!(edge_fade([0.2; 3], [1.0; 3], 2.0, 0.0), [0.2; 3], "at the silhouette the edge tint");

    let glass = PixelBlend { mode: 5, albedo_alpha: 0.2, n_dot_v: 1.0, glass: Some([0.1, 5.0, 0.05]), halogram: None };
    let (colour, alpha) = blended(&glass, [0.5; 3], [0.0; 3], 1.0);
    assert!((alpha - 0.35).abs() < 1e-6);
    let want = reference::to_screen(0.5 * 0.2 * 0.35);
    assert!(colour.iter().all(|c| (c - want).abs() < 1e-5), "{colour:?} {want}");

    let halogram = PixelBlend { mode: 1, albedo_alpha: 0.2, n_dot_v: -0.5, glass: None, halogram: Some(([0.0; 3], [1.0; 3], 1.0)) };
    let (colour, alpha) = blended(&halogram, [0.7; 3], [0.4; 3], 1.0);
    assert_eq!(alpha, 0.0);
    let want = reference::to_screen(0.4 * 0.5);
    assert!(colour.iter().all(|c| (c - want).abs() < 1e-5), "the diffuse is not drawn, the fade takes |N.V|");
    let snow = PixelBlend { mode: 3, ..halogram };
    assert_eq!(blended(&snow, [0.7; 3], [0.4; 3], 1.0), (colour, 0.2));

    let alpha_blend = PixelBlend { mode: 3, albedo_alpha: 0.6, n_dot_v: 1.0, glass: None, halogram: None };
    assert_eq!(blended(&alpha_blend, [0.2; 3], [0.1; 3], 1.0).1, 0.6);
    let opaque = PixelBlend { mode: 0, ..alpha_blend };
    assert_eq!(blended(&opaque, [0.2; 3], [0.1; 3], 1.0).1, 1.0);
}

/// A transparent part keys by its bounds' centre along the view, as the
/// structure's own (class 2, no radius), so the farther sorts first.
#[test]
fn h3_world_a_transparent_part_keys_by_its_centre() {
    use h3_render::world::sort_key;
    use native_render::layer_sort::transparent_order;
    use native_render::world::Aabb;
    let near = sort_key(&Aabb { min: [4.0, -1.0, -1.0], max: [6.0, 1.0, 1.0] }, [0.0; 3], [1.0, 0.0, 0.0]);
    let far = sort_key(&Aabb { min: [19.0, -1.0, -1.0], max: [21.0, 1.0, 1.0] }, [0.0; 3], [1.0, 0.0, 0.0]);
    assert_eq!((near.depth, far.depth, near.class), (-5.0, -20.0, 2));
    assert_eq!(near.position, [5.0, 0.0, 0.0]);
    assert_eq!(transparent_order(&[near, far], [0.0; 3]), [1, 0]);
}

/// The scenario's atmosphere block (`native_render::load::scenario_atmosphere_fades`)
/// chooses the Halo 3 level's fog: an authored element is Halo 2's fog,
/// none is Halo 3's own, and elements marked as camera atmosphere slots
/// are Halo 3's too.
#[test]
fn h3_world_the_scenario_s_atmosphere_block_chooses_the_fog() {
    let mark = h3_tags::shader::CAMERA_ELEMENT_FADE;
    assert_eq!(LevelFog::of_scenario(&[]), LevelFog::Halo3);
    assert_eq!(LevelFog::of_scenario(&[0.0]), LevelFog::Halo2);
    assert_eq!(LevelFog::of_scenario(&[mark, mark]), LevelFog::Halo3);
    assert_eq!(LevelFog::of_scenario(&[5.0, mark]), LevelFog::Halo2, "an authored element wins");
}
