//! Halo 1 object parts in the frame (docs/engine/native-render/h1-shaders.md,
//! "Objects in the frame"): a model's parts uploaded to the family's object
//! pass and drawn through their looks on a headless device, opaque (the
//! placeholder, skinned by the part's palette, writing depth) and
//! transparent (the plasma, matching its reference), with the refusals by
//! name. Invented tags and texels only.

use h1_contract::shaders::plasma::{Noise, Params};
use map::TagId;
use native_render::gpu::Image;
use h1_render::look::{self, Origin};
use h1_render::object::ObjectVertex;
use h1_render::objects::{Draw, H1Objects, PartInput};
use h1_render::plasma;
use h1_render::reference::plasma as reference;
use native_render::light_gpu::LayeredImage;
use native_render::stage_images::StageSource;
use tags_material::H1Group;

const SIZE: u32 = 8;
const MODEL: u32 = 0xe400_0000;

/// A view whose clip `w` is 1: `x` and `y` of a world position are the
/// clip's (as `h1_plasma.rs` sets it).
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

/// Volumes by bitmap: what the map's stage source decodes.
struct Volumes(Vec<(TagId, LayeredImage)>);

impl StageSource for Volumes {
    fn image(&mut self, _: usize, _: TagId, _: u32) -> Option<Image> {
        None
    }

    fn layered(&mut self, bitmap: TagId, _: u32) -> Option<LayeredImage> {
        self.0.iter().find(|(b, _)| *b == bitmap).map(|(_, i)| i.clone())
    }
}

fn volume(slices: [[u8; 4]; 2]) -> LayeredImage {
    let rgba: Vec<u8> = slices.iter().flat_map(|t| t.repeat(4)).collect();
    LayeredImage::volume(2, 2, 2, rgba).expect("a whole volume")
}

/// A triangle over the target in the plane z = 0 facing the eye.
fn triangle() -> Vec<ObjectVertex> {
    let v = |x: f32, y: f32| ObjectVertex { position: [x, y, 0.0], normal: [0.0, 0.0, 1.0], weight: 1.0, ..Default::default() };
    vec![v(-1.0, -1.0), v(3.0, -1.0), v(-1.0, 3.0)]
}

/// Node 0 at rest, moved by `x`.
fn palette(x: f32) -> Vec<[f32; 4]> {
    vec![[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0]]
}

fn plasma_look(params: Params) -> look::H1Look {
    use h1_contract::shaders::plasma::{MAP, ROOT_LEN, SECOND_MAP};
    let mut root = vec![0u8; ROOT_LEN];
    for (at, id) in [MAP, SECOND_MAP].into_iter().zip([1u32, 2]) {
        root[at..at + 4].copy_from_slice(&u32::from_be_bytes(*b"bitm").to_le_bytes());
        root[at + 12..at + 16].copy_from_slice(&id.to_le_bytes());
    }
    let mut look = plasma::look(TagId(3), Origin::Object, false, &root).unwrap();
    look.plasma = Some(params);
    look
}

/// Parameters whose colour is the same over the triangle and whose
/// samples are each volume's `(0, 0, 0)`.
fn constant_params() -> Params {
    Params {
        colour_a: [1.0, 0.3, 0.5, 0.9],
        colour_b: [0.0; 4],
        noise: [Noise { period: 1.0, velocity: [0.0; 3], scale: 0.0 }, Noise { period: 1.0, velocity: [0.0; 3], scale: 0.0 }],
        ..Params::default()
    }
}

/// `parts` uploaded for [`MODEL`], then `draws` encoded on a black target
/// whose depth is cleared to 1: the centre pixel and its depth, the draws
/// recorded and the parts refused. `None` without an adapter.
#[allow(clippy::type_complexity)]
fn run(parts: Vec<PartInput>, images: &mut dyn StageSource, draws: &[Draw]) -> Option<([u8; 4], f32, usize, Vec<String>)> {
    run_in(parts, images, draws, native_render::surface_fog::OFF)
}

#[allow(clippy::type_complexity)]
fn run_in(
    parts: Vec<PartInput>,
    images: &mut dyn StageSource,
    draws: &[Draw],
    atmosphere: native_render::surface_fog::Atmosphere,
) -> Option<([u8; 4], f32, usize, Vec<String>)> {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return None;
    };
    let mut objects = H1Objects::new(&ctx.device, &ctx.queue);
    let refused = objects.add_model(&ctx.queue, MODEL, parts, images);
    let (color_format, depth_format) = (wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureFormat::Depth32Float);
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
    let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
    let (color, depth) = (target(color_format, usage), target(depth_format, usage));
    let (color_view, depth_view) = (color.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut encoder = ctx.device.create_command_encoder(&Default::default());
    // The frame's targets as the stage finds them: cleared before it.
    encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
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
    let encoded = objects.encode_with_atmosphere(
        &ctx.queue, &color_view, &depth_view, (color_format, depth_format), &view(), draws, atmosphere, None,
    );
    (encoded.commands)(&mut encoder);
    ctx.queue.submit([encoder.finish()]);
    let at = ((SIZE / 2 * SIZE + SIZE / 2) * 4) as usize;
    let pixels = gfx::readback::read_texture(&ctx, &color, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    let depths = gfx::readback::read_texture(&ctx, &depth, wgpu::TextureAspect::DepthOnly, 4, (SIZE, SIZE));
    let d = f32::from_le_bytes(depths[at..at + 4].try_into().unwrap());
    Some((pixels[at..at + 4].try_into().unwrap(), d, encoded.draws, refused))
}

fn draw(part: u8, palette: Vec<[f32; 4]>) -> Draw {
    Draw { key: (MODEL, 0, part), palette, object: None, time: 0.0, eye: [0.0, 0.0, 5.0] }
}

fn part(part: u8, look: look::H1Look) -> PartInput {
    PartInput { section: 0, part, look, vertices: triangle(), indices: vec![0, 1, 2] }
}

#[test]
fn h1_objects_an_opaque_part_draws_through_the_placeholder_skinned_and_writes_depth() {
    let soso = look::look(H1Group::Soso, TagId(5), Origin::Object, false);
    assert!(soso.transparent_entry().is_none());
    let mut none = Volumes(Vec::new());
    let Some((pixel, depth, draws, refused)) = run(vec![part(0, soso.clone())], &mut none, &[draw(0, palette(0.0))]) else { return };
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(draws, 1);
    // The base (white until the reader names one) unlit, opaque.
    assert_eq!(pixel, [255, 255, 255, 255]);
    assert!(depth < 1.0, "the opaque part writes the W-buffer depth: {depth}");
    // The palette moves the part: node 0 shifted off the target leaves it
    // as it was.
    let Some((pixel, depth, _, _)) = run(vec![part(0, soso)], &mut none, &[draw(0, palette(10.0))]) else { return };
    assert_eq!((pixel, depth), ([0, 0, 0, 255], 1.0));
}

#[test]
fn h1_objects_the_skinned_world_position_and_eye_fog_only_opaque_parts() {
    // White, with no inscatter and both points below sea level. The eye at
    // z=5 and the palette moving z=0 to 1 give distances sqrt(18) at the
    // first vertex and sqrt(26) at both others. The centre pixel weighs
    // those distances equally, after applying extinction at each vertex.
    let mut air = [[0.0; 4]; 7];
    air[1][3] = 10.0;
    air[2][3] = 1.0;
    air[3] = [0.25, 0.5, 0.0, 10.0];
    air[4][3] = 1.0;
    air[5][3] = 1.0;
    let mut rows = palette(0.0);
    rows[2][3] = 1.0;
    let sample = |group| {
        let look = look::look(group, TagId(5), Origin::Object, false);
        run_in(vec![part(0, look)], &mut Volumes(Vec::new()), &[draw(0, rows.clone())], air)
    };
    let Some(([r, g, b, a], depth, draws, refused)) = sample(H1Group::Soso) else { return };
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!((draws, b, a), (1, 255, 255));
    let expected = |k: f32| {
        let transmission = |d: f32| (-k * d.sqrt()).exp2();
        let x = 0.5 * (transmission(18.0) + transmission(26.0));
        (255.0 * (1.5 * x - 0.5 * x.powi(3)).sqrt()).round() as u8
    };
    assert!(r.abs_diff(expected(0.25)) <= 1 && g.abs_diff(expected(0.5)) <= 1, "red {r}, green {g}");
    assert!(depth < 1.0);
    let Some((colour, depth, draws, refused)) = sample(H1Group::Sgla) else { return };
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!((colour, depth, draws), ([255; 4], 1.0, 1));
}

#[test]
fn h1_objects_a_transparent_plasma_part_matches_its_reference_and_keeps_depth() {
    let texel = |v: [f32; 4]| v.map(|x| (x * 255.0).round() as u8);
    let (a, b) = (texel([0.0, 0.0, 0.40, 0.9]), texel([0.0, 0.0, 0.62, 0.1]));
    let mut volumes = Volumes(vec![(TagId(1), volume([a; 2])), (TagId(2), volume([b; 2]))]);
    let look = plasma_look(constant_params());
    assert!(look.transparent_entry().is_some());
    let Some((pixel, depth, draws, refused)) = run(vec![part(1, look)], &mut volumes, &[draw(1, palette(0.0))]) else { return };
    assert!(refused.is_empty(), "{refused:?}");
    assert_eq!(draws, 1);
    let q = |t: [u8; 4]| t.map(|x| f32::from(x) / 255.0);
    let params = constant_params();
    let colour = reference::vertex_colour(&reference::constants(&params, None, 0.0), 1.0);
    let want = reference::fragment(q(a), q(b), colour, 1.0);
    for k in 0..3 {
        let w = want[k] * want[3] * 255.0;
        assert!((f32::from(pixel[k]) - w).abs() <= 2.5, "channel {k}: got {pixel:?}, want {want:?}");
    }
    // A transparent reads depth and never writes it.
    assert_eq!(depth, 1.0);
}

#[test]
fn h1_objects_parts_that_cannot_draw_are_refused_by_name() {
    // A plasma whose noise maps do not decode, a part with no triangles and
    // one whose index is past its vertices.
    let mut none = Volumes(Vec::new());
    let mut short = part(2, look::look(H1Group::Soso, TagId(5), Origin::Object, false));
    short.indices = vec![0, 1, 7];
    let empty = PartInput { indices: Vec::new(), ..part(3, look::look(H1Group::Soso, TagId(5), Origin::Object, false)) };
    let parts = vec![part(1, plasma_look(constant_params())), short, empty];
    // A draw of a part that is not resident draws nothing.
    let Some((pixel, _, draws, refused)) = run(parts, &mut none, &[draw(1, palette(0.0)), draw(9, palette(0.0))]) else { return };
    assert_eq!(draws, 0);
    assert_eq!(pixel, [0, 0, 0, 255]);
    assert_eq!(refused.len(), 3, "{refused:?}");
    assert!(refused[0].contains("spla") && refused[0].contains("NoiseA") && refused[0].contains("volume"), "{}", refused[0]);
    assert!(refused[1].contains("index 7"), "{}", refused[1]);
    assert!(refused[2].contains("no triangles"), "{}", refused[2]);
}

#[test]
fn h1_objects_the_placeholder_object_stage_validates() {
    let source = h1_render::objects::source();
    let module = naga::front::wgsl::parse_str(&source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::empty())
        .validate(&module)
        .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
    for entry in ["vs_object", "fs_main", "vs_opaque_object", "fs_opaque_object"] {
        assert!(module.entry_points.iter().any(|e| e.name == entry), "missing {entry}");
    }
}
