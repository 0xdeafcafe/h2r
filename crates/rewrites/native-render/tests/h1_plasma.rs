//! `spla`, transparent plasma (docs/rewrites/native-render/h1-shaders.md,
//! slice 7): the reference maths row by row, the WGSL against it on a
//! headless device, an object part drawn through its look, and the part's
//! place in the transparent list. Invented tags and texels only.

use h1_contract::shaders::plasma::{Noise, Params};
use map::TagId;
use native_render::h1::blend::Blend;
use native_render::h1::look::{Family, Origin, Role, SortClass};
use native_render::h1::object::{self, ObjectVertex, Part};
use native_render::h1::plasma::{self, Inputs};
use native_render::h1::reference::plasma as reference;
use native_render::object_streams::{Attribute, StreamData, StreamElement};

/// An `spla` root whose two noise maps name bitmaps `ids`.
fn root(ids: [u32; 2]) -> Vec<u8> {
    use h1_contract::shaders::plasma::{MAP, ROOT_LEN, SECOND_MAP};
    let mut root = vec![0u8; ROOT_LEN];
    for (at, id) in [MAP, SECOND_MAP].into_iter().zip(ids) {
        root[at..at + 4].copy_from_slice(&u32::from_be_bytes(*b"bitm").to_le_bytes());
        root[at + 12..at + 16].copy_from_slice(&id.to_le_bytes());
    }
    root
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-5
}

#[test]
fn h1_plasma_the_noise_curve_picks_a_difference_squares_and_quadruples_it() {
    let texel = |b: f32, a: f32| [0.0, 0.0, b, a];
    // `p1 = sat(a.b + 0.5 - b.b)` under one half: p is p1.
    let p = reference::noise(texel(0.40, 0.9), texel(0.62, 0.1));
    assert!(close(p, 4.0 * 0.28f32 * 0.28), "{p}");
    // `p1` at one half or over: p is `p2 = sat(b.a + 0.5 - a.a)`.
    let p = reference::noise(texel(0.60, 0.50), texel(0.20, 0.30));
    assert!(close(p, 4.0 * 0.3f32 * 0.3), "{p}");
    // The difference is clamped before it is squared: a negative one is 0.
    assert_eq!(reference::noise(texel(0.0, 1.0), texel(1.0, 0.0)), 0.0);
    // And the result is clamped: p2 = 0.9 squares to 3.24.
    assert_eq!(reference::noise(texel(0.9, 0.0), texel(0.0, 0.4)), 1.0);
}

#[test]
fn h1_plasma_the_glow_is_nothing_under_one_half_then_a_square() {
    assert_eq!(reference::glow(0.0), 0.0);
    assert_eq!(reference::glow(0.49), 0.0);
    assert!(close(reference::glow(0.5), 0.0));
    assert!(close(reference::glow(0.75), 0.25));
    assert!(close(reference::glow(1.0), 1.0));
}

#[test]
fn h1_plasma_the_colour_is_the_saturated_sum_times_the_squared_noise() {
    // p = 1 (both samples saturate it), g = 1: sat(colour + 0.5) * 1.
    let a = [0.0, 0.0, 1.0, 0.0];
    let b = [0.0, 0.0, 0.0, 1.0];
    let out = reference::fragment(a, b, [0.1, 0.4, 0.7, 0.5], 0.5);
    assert!(close(out[0], 0.6) && close(out[1], 0.9) && close(out[2], 1.0), "{out:?}");
    // The alpha is the fade times the colour's alpha.
    assert!(close(out[3], 0.25));
    // p = 0.5 exactly gives no glow: p * colour * p * p.
    let a = [0.0, 0.0, 0.35, 0.5];
    let b = [0.0, 0.0, 0.5, 0.5];
    let p = reference::noise(a, b);
    assert!(close(p, 4.0 * 0.35 * 0.35));
    let out = reference::fragment(a, b, [1.0, 0.0, 0.5, 1.0], 1.0);
    assert!(close(out[0], (p * 1.0).min(1.0) * p * p) && close(out[1], 0.0) && close(out[2], p * 0.5 * p * p));
}

fn params() -> Params {
    Params {
        intensity_source: 1,
        intensity_exponent: 2.0,
        offset_source: 2,
        offset_scale: 0.5,
        offset_exponent: 1.0,
        colour_a: [1.0, 0.2, 0.4, 0.6],
        colour_b: [0.5, 0.1, 0.1, 0.1],
        tint_source: 3,
        noise: [
            Noise { period: 2.0, velocity: [1.0, 2.0, 3.0], scale: 4.0 },
            Noise { period: 4.0, velocity: [0.0, 1.0, 0.0], scale: 8.0 },
        ],
    }
}

fn object_inputs() -> reference::Object {
    reference::Object {
        functions: [0.5, 0.6, 0.0, 0.0],
        change_colours: [[0.0; 3], [0.0; 3], [0.5, 0.25, 1.0], [0.0; 3]],
    }
}

#[test]
fn h1_plasma_intensity_offset_and_tint_come_from_the_objects_sources() {
    let p = params();
    let o = object_inputs();
    // Source 1: function A (0.5) to the exponent 2.
    assert!(close(reference::intensity(&p, Some(&o)), 0.25));
    // Source 2: function B (0.6) to the exponent 1, times the scale 0.5.
    assert!(close(reference::offset(&p, Some(&o)), 0.3));
    assert_eq!(reference::tint(&p, Some(&o)), [0.5, 0.25, 1.0]);
    // No object: intensity 1, no offset, white.
    assert_eq!(reference::intensity(&p, None), 1.0);
    assert_eq!(reference::offset(&p, None), 0.0);
    assert_eq!(reference::tint(&p, None), [1.0; 3]);
    // No source: the same, with an object.
    let none = Params { intensity_source: 0, offset_source: 0, tint_source: 0, ..p };
    assert_eq!(reference::intensity(&none, Some(&o)), 1.0);
    assert_eq!(reference::offset(&none, Some(&o)), 0.0);
    assert_eq!(reference::tint(&none, Some(&o)), [1.0; 3]);
    // An offset under 0.0005 is 0.
    let small = Params { offset_scale: 0.0004, ..p };
    assert_eq!(reference::offset(&small, Some(&o)), 0.0);
}

#[test]
fn h1_plasma_the_constants_are_what_the_routine_stores() {
    let p = params();
    let o = object_inputs();
    let c = reference::constants(&p, Some(&o), 1.0);
    let tint = [0.5, 0.25, 1.0];
    // c[13]: (a - b) * tint, alpha (a.a - b.a) * intensity. c[14]: b * tint, b.a * intensity.
    assert!(close(c.colour_diff[0], 0.1 * tint[0]) && close(c.colour_diff[1], 0.3 * tint[1]) && close(c.colour_diff[2], 0.5 * tint[2]));
    assert!(close(c.colour_diff[3], 0.5 * 0.25));
    assert!(close(c.colour_base[0], 0.1 * tint[1 - 1]) && close(c.colour_base[3], 0.5 * 0.25));
    // c[15..17]: scale on the diagonal, the offset in c[15].z, the shift
    // time / period * velocity in w.
    assert_eq!(c.texgen[0][..3], [4.0, 0.0, 0.3]);
    assert_eq!(c.texgen[1][..3], [0.0, 4.0, 0.0]);
    assert_eq!(c.texgen[2][..3], [0.0, 0.0, 4.0]);
    assert!(close(c.texgen[0][3], 0.5) && close(c.texgen[1][3], 1.0) && close(c.texgen[2][3], 1.5));
    assert_eq!(c.texgen[3][..3], [8.0, 0.0, 0.0]);
    assert!(close(c.texgen[4][3], 0.25));
    // A period of 0 does not move.
    let still = Params { noise: [Noise { period: 0.0, ..p.noise[0] }, p.noise[1]], ..p };
    assert_eq!(reference::constants(&still, Some(&o), 7.0).texgen[0][3], 0.0);
    // A position through the rows.
    let (t0, t1) = reference::texcoords(&c, [1.0, 2.0, 3.0]);
    assert!(close(t0[0], 4.0 + 0.9 + 0.5) && close(t0[1], 8.0 + 1.0) && close(t0[2], 12.0 + 1.5));
    assert!(close(t1[0], 8.0) && close(t1[1], 16.0 + 0.25) && close(t1[2], 24.0));
}

#[test]
fn h1_plasma_the_vertex_colour_is_the_constants_at_the_facing_saturated() {
    let c = reference::constants(&params(), Some(&object_inputs()), 0.0);
    let at = |f: f32| reference::vertex_colour(&c, f);
    assert!(close(at(1.0)[0], c.colour_diff[0] + c.colour_base[0]));
    assert!(close(at(0.0)[3], c.colour_diff[3]));
    // A back face is not negative.
    assert!(at(-1.0).iter().all(|&x| (0.0..=1.0).contains(&x)));
    // The two-node skin: a rigid node moves a vertex by its rows; the
    // second node takes the complement.
    let rows = [
        [1.0, 0.0, 0.0, 10.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0],
        [1.0, 0.0, 0.0, 20.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0],
    ];
    let (world, normal) = reference::skin(&rows, [0, 1], 0.25, [1.0, 2.0, 3.0], [0.0, 0.0, 1.0]);
    assert!(close(world[0], 1.0 + 0.25 * 10.0 + 0.75 * 20.0) && close(world[1], 2.0) && close(world[2], 3.0));
    assert_eq!(normal, [0.0, 0.0, 1.0]);
    // Facing the eye is 1; the shell stands off along the normal.
    assert!(close(reference::facing([0.0, 0.0, 5.0], [0.0, 0.0, 0.0], [0.0, 0.0, 2.0]), 1.0));
    assert_eq!(reference::shell([1.0, 0.0, 0.0], [0.0, 0.0, 4.0], 0.5), [1.0, 0.0, 0.5]);
}

#[test]
fn h1_plasma_the_look_is_a_transparent_that_adds_and_never_writes_depth() {
    let root = root([7, 8]);
    let l = plasma::look(TagId(3), Origin::Object, false, &root).expect("a root that reads");
    assert_eq!((l.group, l.family, l.blend), (tags::material::H1Group::Spla, Family::Plasma, Some(Blend::AlphaMultiplyAdd)));
    assert!(!l.state.depth_write && l.state.primitive.cull_mode.is_none() && l.state.alpha_test.is_none());
    assert_eq!(l.slot, frame_types::Slot::Transparents);
    assert_eq!(l.bitmaps, vec![(Role::NoiseA, TagId(7)), (Role::NoiseB, TagId(8))]);
    let e = l.transparent_entry().unwrap();
    assert_eq!((e.slot, e.class), (frame_types::Slot::Transparents, SortClass::Object));
    // Before the water, the slot after the lights.
    assert_eq!(plasma::look(TagId(3), Origin::Object, true, &root).unwrap().slot, frame_types::Slot::AfterLights);
    // A root too short is no look, not a panic.
    assert!(plasma::look(TagId(3), Origin::Object, false, &root[..8]).is_none());
}

#[test]
fn h1_plasma_wgsl_validates() {
    let source = plasma::source();
    let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
}

fn element(semantic: u8, format: Attribute) -> StreamElement {
    StreamElement::Attribute { semantic, format }
}

#[test]
fn h1_plasma_the_sections_streams_become_the_family_vertices() {
    // Stream 0: position (normalised shorts, four), normal (three floats
    // skipped over: semantic 4 packed 11:11:10 is the section's own), uv
    // (normalised shorts, two). Stream 1: node indices (bytes, two) and
    // the first weight (a byte).
    let formats = vec![
        vec![element(0, Attribute::NormShort(4)), element(3, Attribute::NormShort(2))],
        vec![element(1, Attribute::PByte(2)), element(2, Attribute::PByte(1))],
    ];
    let mut s0 = Vec::new();
    for v in [32767i16, -32767, 0, 32767, 16384, -16384] {
        s0.extend_from_slice(&v.to_le_bytes());
    }
    let s1 = vec![2u8, 1, 255];
    let streams = [Some(StreamData { bytes: &s0, stride: 12 }), Some(StreamData { bytes: &s1, stride: 3 })];
    // Position scale 2 and shift 10; uv scale (2, 4) and shift (0.5, 1).
    let rows = [[2.0, 2.0, 2.0, 1.0], [10.0, 10.0, 10.0, 0.0], [2.0, 4.0, 0.5, 1.0]];
    let v = object::vertices(&streams, &formats, 1, &rows).unwrap();
    assert_eq!(v.len(), 1);
    assert!(close(v[0].position[0], 12.0) && close(v[0].position[1], 8.0) && close(v[0].position[2], 10.0));
    assert!(close(v[0].uv[0], 2.0 * (16384.0 / 32767.0) + 0.5) && close(v[0].uv[1], 4.0 * (-16384.0 / 32767.0) + 1.0));
    assert_eq!((v[0].nodes, v[0].weight), ([2, 1], 1.0));
    // A stream that is missing is a named error, not a panic.
    let err = object::vertices(&[Some(StreamData { bytes: &s0, stride: 12 }), None], &formats, 1, &rows).unwrap_err();
    assert!(err.contains("stream 1"), "{err}");
    // A section with no skin streams moves with node 0, weight 1.
    let plain = object::vertices(&streams[..1], &formats[..1], 1, &rows).unwrap();
    assert_eq!((plain[0].nodes, plain[0].weight), ([0, 0], 1.0));
}

#[test]
fn h1_plasma_a_part_sorts_with_halo_2s_transparents_by_depth() {
    let root = root([1, 2]);
    let entry = plasma::look(TagId(3), Origin::Object, false, &root).unwrap().transparent_entry().unwrap();
    let (camera, forward) = ([0.0; 3], [0.0, 0.0, 1.0]);
    let near = object::sort_item(entry, object::entry_depth(camera, forward, [0.0, 0.0, 2.0], 0.5), 0);
    let far = object::sort_item(entry, object::entry_depth(camera, forward, [0.0, 0.0, 9.0], 0.5), 1);
    // Farther is smaller: the list draws it first.
    assert!(far.depth < near.depth, "{far:?} {near:?}");
    // A Halo 2 entry of the same class between them lands between them.
    let h2 = frame_scene::transparent::SortItem { class: near.class, depth: (far.depth + near.depth) / 2.0, tie: 0, plane: false };
    let mut order = [("near", near), ("h2", h2), ("far", far)];
    order.sort_by(|a, b| (a.1.class, a.1.depth, a.1.tie).partial_cmp(&(b.1.class, b.1.depth, b.1.tie)).unwrap());
    assert_eq!(order.map(|o| o.0), ["far", "h2", "near"]);
}

const SIZE: u32 = 8;

/// A view whose clip `w` is 1: `x` and `y` of a world position are the
/// clip's (the way `h1_world.rs` sets it).
fn view() -> native_render::program::ViewInputs {
    use native_render::program::{VIEW_CONSTANTS, ViewInputs};
    let half = SIZE as f32 / 2.0;
    let mut constants = [[0.0; 4]; VIEW_CONSTANTS];
    constants[0] = [1.0, 0.0, 0.0, 0.0];
    constants[1] = [0.0, 1.0, 0.0, 0.0];
    constants[3] = [0.0, 0.0, 0.0, 1.0];
    constants[10] = [half, -half, 0.0, 0.0];
    constants[11] = [half, half, 0.0, 0.0];
    let z = 16_777_215.0;
    ViewInputs { eye_view: false, constants, guest_size: (SIZE, SIZE), size: (SIZE, SIZE), z_scale: z, w_clip: Some(([0.0, z], false)) }
}

fn volume(ctx: &gfx::GfxContext, slices: [[u8; 4]; 2]) -> wgpu::TextureView {
    let rgba: Vec<u8> = slices.iter().flat_map(|t| t.repeat(4)).collect();
    let image = native_render::light_gpu::LayeredImage::volume(2, 2, 2, rgba).expect("a whole volume");
    native_render::light_gpu::layered_texture(&ctx.device, &ctx.queue, &image, "h1 plasma test volume")
}

/// One draw of a triangle covering the target through the plasma program:
/// the pixel at the target's centre, the `view`'s fog ramps zero.
fn draw(params: &Params, object: Option<reference::Object>, time: f32, a: [[u8; 4]; 2], b: [[u8; 4]; 2], tri: [ObjectVertex; 3]) -> Option<[u8; 4]> {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return None;
    };
    let look = plasma::look(TagId(3), Origin::Object, false, &root([1, 2])).unwrap();
    let mut pipelines = plasma::Pipelines::new(&ctx.device);
    let (color_format, depth_format) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
    let frame_buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (native_render::h1::world::FRAME_FLOATS * 4) as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    ctx.queue.write_buffer(&frame_buffer, 0, bytemuck::cast_slice(&native_render::h1::world::frame_bytes(&view())));
    let frame = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipelines.layouts.frame,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() }],
    });
    let sampler = plasma::sampler(&ctx.device);
    let (va, vb) = (volume(&ctx, a), volume(&ctx, b));
    let material = plasma::material_group(&ctx.device, &pipelines.layouts, &va, &vb, &sampler);
    let palette = [[1.0, 0.0, 0.0, 0.0], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]];
    let inputs = Inputs { object, time, eye: [0.0, 0.0, 5.0], palette: &palette };
    let draw = plasma::draw_group(&ctx.device, &ctx.queue, &pipelines.layouts, params, &inputs);
    let part = Part::new(&ctx.device, &ctx.queue, &tri, &[0, 1, 2]);
    pipelines.get(&ctx.device, &look, color_format, depth_format).expect("a plasma pipeline");
    let pipeline = pipelines.get(&ctx.device, &look, color_format, depth_format).unwrap();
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
        plasma::record(&mut pass, pipeline, &frame, &material, &draw, &part);
    }
    ctx.queue.submit([encoder.finish()]);
    let pixels = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    Some(pixels[at..at + 4].try_into().unwrap())
}

/// A triangle over the target in the plane z = 0 facing the eye, its two
/// nodes the palette's first.
fn triangle() -> [ObjectVertex; 3] {
    let v = |x: f32, y: f32| ObjectVertex { position: [x, y, 0.0], normal: [0.0, 0.0, 1.0], weight: 1.0, ..Default::default() };
    [v(-1.0, -1.0), v(3.0, -1.0), v(-1.0, 3.0)]
}

fn texel(v: [f32; 4]) -> [u8; 4] {
    v.map(|x| (x * 255.0).round() as u8)
}

fn near(got: [u8; 4], want: [f32; 4], what: &str) {
    for (k, (&g, w)) in got.iter().zip(want).enumerate() {
        // Alpha is not written to the target: only the colour is compared.
        if k < 3 {
            assert!((f32::from(g) - (w * 255.0)).abs() <= 2.5, "{what}: channel {k}: got {got:?}, want {want:?}");
        }
    }
}

/// Parameters whose vertex colour is the same over the triangle (the second
/// colour 0, so facing drops out) and whose coordinates are fixed: no
/// scale, so every sample is the volume's `(0, 0, w)`.
fn constant_params(w: f32) -> Params {
    Params {
        colour_a: [1.0, 0.3, 0.5, 0.9],
        colour_b: [0.0; 4],
        noise: [
            Noise { period: 1.0, velocity: [0.0, 0.0, w], scale: 0.0 },
            Noise { period: 1.0, velocity: [0.0, 0.0, w], scale: 0.0 },
        ],
        ..Params::default()
    }
}

#[test]
fn h1_plasma_the_shader_matches_the_reference_on_a_grid_of_samples() {
    let params = constant_params(0.0);
    // The two paths of the noise curve, the glow and no glow.
    let cases = [
        ([0.0, 0.0, 0.40, 0.9], [0.0, 0.0, 0.62, 0.1]),
        ([0.0, 0.0, 0.62, 0.40], [0.0, 0.0, 0.20, 0.52]),
        ([0.0, 0.0, 0.70, 0.30], [0.0, 0.0, 0.30, 0.60]),
        ([0.0, 0.0, 0.50, 0.50], [0.0, 0.0, 0.50, 0.50]),
        ([0.0, 0.0, 0.0, 1.0], [0.0, 0.0, 1.0, 0.0]),
    ];
    for (a, b) in cases {
        let (ta, tb) = (texel(a), texel(b));
        let Some(got) = draw(&params, None, 0.0, [ta; 2], [tb; 2], triangle()) else { return };
        // The shader samples the quantised texels.
        let q = |t: [u8; 4]| t.map(|x| f32::from(x) / 255.0);
        let colour = reference::vertex_colour(&reference::constants(&params, None, 0.0), 1.0);
        let want = reference::fragment(q(ta), q(tb), colour, 1.0);
        // Over black, the blend adds the colour times the alpha.
        near(got, [want[0] * want[3], want[1] * want[3], want[2] * want[3], 1.0], &format!("{a:?} {b:?}"));
    }
}

#[test]
fn h1_plasma_the_shift_row_reaches_the_sampler_through_the_time() {
    // A volume of two slices: the second slice's centre is w = 0.75, where
    // time 0.5 over period 1 times velocity 1.5 samples it.
    let params = constant_params(1.5);
    let (dark, lit) = (texel([0.0, 0.0, 0.0, 0.0]), texel([0.0, 0.0, 0.3, 0.9]));
    let b = texel([0.0, 0.0, 0.62, 0.1]);
    let Some(got) = draw(&params, None, 0.5, [dark, lit], [b; 2], triangle()) else { return };
    let q = |t: [u8; 4]| t.map(|x| f32::from(x) / 255.0);
    let colour = reference::vertex_colour(&reference::constants(&params, None, 0.5), 1.0);
    let want = reference::fragment(q(lit), q(b), colour, 1.0);
    near(got, [want[0] * want[3], want[1] * want[3], want[2] * want[3], 1.0], "the second slice");
    // At time 1/6 the shift is 0.25, the first slice's centre: another colour.
    let early = 1.0 / 6.0;
    let Some(first) = draw(&params, None, early, [dark, lit], [b; 2], triangle()) else { return };
    let want = reference::fragment(q(dark), q(b), colour, 1.0);
    near(first, [want[0] * want[3], want[1] * want[3], want[2] * want[3], 1.0], "the first slice");
    assert_ne!(got, first);
}

#[test]
fn h1_plasma_the_vertex_stage_skins_lights_and_shades_the_colour_by_the_facing() {
    // The second colour makes the colour depend on the facing; the part
    // sits at z = 0 under an eye at z = 5, its vertices at three distances,
    // so the colour at the centre is the barycentric blend of the three
    // vertex colours.
    let params = Params {
        colour_a: [1.0, 0.0, 0.0, 0.0],
        colour_b: [1.0, 1.0, 1.0, 1.0],
        noise: constant_params(0.0).noise,
        ..Params::default()
    };
    let (a, b) = (texel([0.0, 0.0, 0.4, 0.9]), texel([0.0, 0.0, 0.62, 0.1]));
    let Some(got) = draw(&params, None, 0.0, [a; 2], [b; 2], triangle()) else { return };
    let c = reference::constants(&params, None, 0.0);
    let eye = [0.0, 0.0, 5.0];
    let colours = triangle().map(|v| reference::vertex_colour(&c, reference::facing(eye, v.position, v.normal)));
    // The pixel at (4, 4) of 8 is NDC (0.0625, -0.0625) * 2 = (0.125, -0.125); its
    // barycentric weights in the triangle (-1,-1), (3,-1), (-1,3).
    let (x, y) = (0.125f32, -0.125f32);
    let l1 = (x + 1.0) / 4.0;
    let l2 = (y + 1.0) / 4.0;
    let l0 = 1.0 - l1 - l2;
    let colour = [0, 1, 2, 3].map(|i| l0 * colours[0][i] + l1 * colours[1][i] + l2 * colours[2][i]);
    let q = |t: [u8; 4]| t.map(|x| f32::from(x) / 255.0);
    let want = reference::fragment(q(a), q(b), colour, 1.0);
    near(got, [want[0] * want[3], want[1] * want[3], want[2] * want[3], 1.0], "interpolated colour");
}

#[test]
fn h1_plasma_a_look_of_another_family_has_no_plasma_pipeline() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mut pipelines = plasma::Pipelines::new(&ctx.device);
    let other = native_render::h1::look::look(tags::material::H1Group::Spla, TagId(1), Origin::Object, false);
    assert_eq!(other.family, Family::Placeholder);
    let (c, d) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
    assert!(pipelines.get(&ctx.device, &other, c, d).is_none());
}
