//! Local-light shadow maps (docs/rewrites/native-render/lighting/dynamic-lighting.md, slice 6) on
//! the invented wall of the sun's tests: the perspective depth faces of a
//! sphere light's cube and of a frustum light, drawn from the static world
//! and from a caster's mesh, and `shaders::psh::local_shadow_wgsl`'s lookup
//! at the ground's fragments.
//!
//! The view is the sun tests': 64 pixels over 16 units, pixel `(i, j)` at
//! `x = -8 + (i + 0.5) / 4`, `y = 8 - (j + 0.5) / 4`, the ground at z = 0
//! and a 4 by 4 by 3 block on its origin. The light is at `(6, 0, 6)`: the
//! block shades the ground on its far side, `x < -2` for `|y| < 2`, and
//! the ground beside and in front of it stays lit.

use gfx::GfxContext;
use native_render::cone_shadows::Cone;
use native_render::local_shadows::{self, LocalShadowMaps, Source};
use native_render::sun_tiles_gpu::SunMesh;
use native_render::sun_world::{SunDepth, SunGeometry};
use wgpu::util::DeviceExt;

use super::sun_world::Geometry;

const SIZE: u32 = 64;
const LIGHT: [f32; 3] = [6.0, 0.0, 6.0];

fn test_gpu() -> Option<GfxContext> {
    match GfxContext::headless() {
        Ok(ctx) => Some(ctx),
        Err(error) => {
            eprintln!("local shadow check skipped: {error}");
            None
        }
    }
}

/// A frustum light at [`LIGHT`] aimed at the origin, 90 degrees across.
fn spot() -> Cone {
    let s = std::f32::consts::FRAC_1_SQRT_2;
    let axis = [-s, 0.0, -s];
    let up = [0.0, 1.0, 0.0];
    let right = [
        axis[1] * up[2] - axis[2] * up[1],
        axis[2] * up[0] - axis[0] * up[2],
        axis[0] * up[1] - axis[1] * up[0],
    ];
    Cone { apex: LIGHT, axis, right, up, slopes: [1.0, 1.0], near: 0.1, far: 30.0 }
}

/// What a lit pass does at a fragment: the world position comes through
/// as a varying and the lookup's lit fraction is written in red.
const TEST: &str = r#"
struct V { @builtin(position) pos: vec4f, @location(0) world: vec3f }

@vertex
fn vs(@location(0) p: vec3f) -> V {
    return V(vec4f(p.x / 8.0, p.y / 8.0, 0.5, 1.0), p);
}

@fragment
fn fs(v: V) -> @location(0) vec4f {
    let lit = xps_local_lit(LIGHT_INDEX, v.world, vec3f(0.0, 0.0, 1.0));
    return vec4f(lit, lit, lit, 1.0);
}
"#;

/// The lit fraction of light `light` of `sources` over the ground, one byte
/// a pixel, with `world` as the static geometry and `casters` as meshes.
fn render(ctx: &GfxContext, sources: &[Source], light: u32, world: &Geometry, casters: &[SunMesh]) -> Vec<u8> {
    let ground = Geometry::ground();
    let plan = local_shadows::plan(sources, local_shadows::max_layers(&ctx.device));
    let mut maps = LocalShadowMaps::new(&ctx.device);
    maps.prepare(&ctx.device, &plan);
    let depth = SunDepth::new(&ctx.device);
    let geometry: SunGeometry = world.world(ctx);

    let source = format!("{}{}", shaders::psh::local_shadow_wgsl(0), TEST.replace("LIGHT_INDEX", &format!("{light}u")));
    let module = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("local shadow test"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let layout_entries = LocalShadowMaps::layout_entries();
    let group_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("local shadow test"),
        entries: &layout_entries,
    });
    let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("local shadow test"),
        layout: &group_layout,
        entries: &maps.entries(),
    });
    let pipeline_layout = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("local shadow test"),
        bind_group_layouts: &[Some(&group_layout)],
        immediate_size: 0,
    });
    let attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
    let pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("local shadow test"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout { array_stride: 12, step_mode: wgpu::VertexStepMode::Vertex, attributes: &attributes })],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let positions = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("local shadow test ground"),
        contents: bytemuck::cast_slice(&ground.p),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let indices = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("local shadow test ground"),
        contents: bytemuck::cast_slice(&ground.i),
        usage: wgpu::BufferUsages::INDEX,
    });
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("local shadow test colour"),
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());

    let mut enc = ctx.device.create_command_encoder(&Default::default());
    maps.record(&ctx.device, &mut enc, &depth, &plan, &geometry, casters);
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("local shadow test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.set_vertex_buffer(0, positions.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..ground.i.len() as u32, 0, 0..1);
    }
    ctx.queue.submit([enc.finish()]);
    let pixels = gfx::readback::read_texture(ctx, &target, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    pixels.chunks_exact(4).map(|p| p[0]).collect()
}

fn at(frame: &[u8], x: f32, y: f32) -> u8 {
    let (i, j) = (((x + 8.0) * 4.0 - 0.5).round() as u32, ((8.0 - y) * 4.0 - 0.5).round() as u32);
    frame[(j * SIZE + i) as usize]
}

fn lit(v: u8) -> bool {
    v > 250
}

fn shadowed(v: u8) -> bool {
    v < 5
}

fn with_wall() -> Geometry {
    let mut world = Geometry::ground();
    let wall = Geometry::wall();
    world.p.extend(wall.p.iter().copied());
    world.n.extend(wall.n.iter().copied());
    world.i.extend(wall.i.iter().map(|i| i + 4));
    world
}

/// A point light over the block's side shades the ground behind it
/// through the cube's -x face, and leaves the rest lit.
#[test]
fn a_point_light_shades_the_ground_behind_the_wall() {
    let Some(ctx) = test_gpu() else { return };
    let frame = render(&ctx, &[Source::sphere(LIGHT, 40.0)], 0, &with_wall(), &[]);
    for (x, y) in [(-3.0, 0.0), (-5.0, 1.0), (-6.5, 0.0)] {
        assert!(shadowed(at(&frame, x, y)), "({x}, {y}) is behind the wall: {}", at(&frame, x, y));
    }
    // In front of it, to its side and beyond the shadow's width.
    for (x, y) in [(4.0, 0.0), (-5.0, 7.0), (-3.0, -6.0), (5.0, 3.0)] {
        assert!(lit(at(&frame, x, y)), "({x}, {y}) sees the light: {}", at(&frame, x, y));
    }
}

/// A caster's mesh shades as the same geometry in the world does.
#[test]
fn a_caster_mesh_shades_as_the_static_wall_does() {
    let Some(ctx) = test_gpu() else { return };
    let ground = Geometry::ground();
    let wall = Geometry::wall();
    let sources = [Source::sphere(LIGHT, 40.0)];
    let cast = render(&ctx, &sources, 0, &ground, &[wall.mesh(&ctx)]);
    let in_world = render(&ctx, &sources, 0, &with_wall(), &[]);
    assert!(shadowed(at(&cast, -3.0, 0.0)));
    let differing = cast.iter().zip(&in_world).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    assert_eq!(differing, 0, "a caster and the same geometry in the world shade differently");
}

/// Past the light's radius nothing is shadowed: the lookup reads it as lit.
#[test]
fn nothing_past_the_radius_is_shadowed() {
    let Some(ctx) = test_gpu() else { return };
    // (-5, 1, 0) is 12.6 units from the light.
    let frame = render(&ctx, &[Source::sphere(LIGHT, 10.0)], 0, &with_wall(), &[]);
    assert!(lit(at(&frame, -5.0, 1.0)), "{}", at(&frame, -5.0, 1.0));
}

/// A frustum light has one face and shades what is inside it the same way.
#[test]
fn a_frustum_light_shades_the_ground_behind_the_wall() {
    let Some(ctx) = test_gpu() else { return };
    let frame = render(&ctx, &[Source::frustum(spot())], 0, &with_wall(), &[]);
    for (x, y) in [(-3.0, 0.0), (-5.0, 1.0)] {
        assert!(shadowed(at(&frame, x, y)), "({x}, {y}): {}", at(&frame, x, y));
    }
    assert!(lit(at(&frame, 4.0, 0.0)), "{}", at(&frame, 4.0, 0.0));
}

/// Lights are independent: with two, each one's record picks its own
/// layers, so a light on the far side shades the other way.
#[test]
fn each_of_two_lights_casts_its_own_shadow() {
    let Some(ctx) = test_gpu() else { return };
    let sources = [Source::sphere(LIGHT, 40.0), Source::sphere([-6.0, 0.0, 6.0], 40.0)];
    let world = with_wall();
    let first = render(&ctx, &sources, 0, &world, &[]);
    let second = render(&ctx, &sources, 1, &world, &[]);
    assert!(shadowed(at(&first, -4.0, 0.0)) && lit(at(&first, 4.0, 0.0)));
    assert!(shadowed(at(&second, 4.0, 0.0)) && lit(at(&second, -4.0, 0.0)));
}

/// A light past the records is lit, and one the depth array has no room
/// for is refused by the plan: the lookup never reads a face it was not
/// given.
#[test]
fn a_refused_light_and_a_missing_one_read_as_lit() {
    let Some(ctx) = test_gpu() else { return };
    let sources = [Source::sphere(LIGHT, 40.0)];
    let missing = render(&ctx, &sources, 5, &with_wall(), &[]);
    assert!(missing.iter().all(|&v| lit(v)));
    let plan = local_shadows::plan(&sources, 3);
    assert_eq!(plan.refused, vec![0]);
}

/// The frame a view publishes is what a light pass finds by device and
/// reads by datum, and a withdrawn frame finds nothing: a pass whose light
/// has no record, or whose view has no frame, draws its receivers as lit.
#[test]
fn a_published_frame_is_found_by_device_and_datum_until_it_is_withdrawn() {
    let Some(ctx) = test_gpu() else { return };
    let sources = [Source::sphere(LIGHT, 40.0), Source::sphere([-6.0, 0.0, 6.0], 40.0)];
    let plan = local_shadows::plan(&sources, local_shadows::max_layers(&ctx.device));
    let mut maps = LocalShadowMaps::new(&ctx.device);
    maps.prepare(&ctx.device, &plan);
    local_shadows::withdraw(&ctx.device);
    assert!(local_shadows::published(&ctx.device).is_none());
    let slots = std::collections::HashMap::from([(40u32, 0u32), (41, 1)]);
    local_shadows::publish(&ctx.device, maps.published(slots));
    let frame = local_shadows::published(&ctx.device).expect("published");
    assert_eq!((frame.slot(40), frame.slot(41), frame.slot(42)), (Some(0), Some(1), None));
    local_shadows::publish(&ctx.device, maps.published(Default::default()));
    let again = local_shadows::published(&ctx.device).expect("published again");
    assert_ne!(again.generation, frame.generation, "a pass's kept group is for one publication");
    local_shadows::withdraw(&ctx.device);
    assert!(local_shadows::published(&ctx.device).is_none());
}

/// A receiver's lookup lives in a light pass's texture group: the sun's
/// block at 8 to 11 and the lookup at 12 to 15
/// (`shaders::psh::local_receive_wgsl`). With the sun's block unwritten (the
/// view's rows not given), and for a light with no slot, the lookup is lit;
/// the module, layout and bind group validate together.
#[test]
fn a_receivers_group_validates_and_reads_lit_without_the_views_rows_or_a_slot() {
    let Some(ctx) = test_gpu() else { return };
    let sources = [Source::sphere(LIGHT, 40.0)];
    let plan = local_shadows::plan(&sources, local_shadows::max_layers(&ctx.device));
    let mut maps = LocalShadowMaps::new(&ctx.device);
    maps.prepare(&ctx.device, &plan);
    let frame = maps.published([(1u32, 0u32)].into());
    let sun = native_render::sun_world::SunShared::new(&ctx.device, &ctx.queue);

    let source = format!(
        "{}\n{}",
        shaders::psh::local_receive_wgsl(),
        r#"
@vertex
fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
    let p = vec2f(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4f(p * 2.0 - 1.0, 0.5, 1.0);
}

@fragment
fn fs(@builtin(position) p: vec4f) -> @location(0) vec4f {
    // Slot 0 is no light; slot 1 is the first record, whose block is unwritten.
    return vec4f(xps_local_receive(p, 0.0), xps_local_receive(p, 1.0), 0.0, 1.0);
}
"#
    );
    let module = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("local receiver test"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let mut layout_entries = Vec::new();
    layout_entries.extend(native_render::sun_world::SunShared::layout_entries());
    layout_entries.extend(local_shadows::receive_layout_entries());
    let group_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("local receiver test"),
        entries: &layout_entries,
    });
    let mut entries = Vec::new();
    entries.extend(sun.entries(None));
    entries.extend(frame.receive_entries());
    let group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("local receiver test"),
        layout: &group_layout,
        entries: &entries,
    });
    let empty = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor { label: Some("empty"), entries: &[] });
    let pipeline_layout = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("local receiver test"),
        bind_group_layouts: &[Some(&empty), Some(&group_layout)],
        immediate_size: 0,
    });
    let pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("local receiver test"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState { module: &module, entry_point: Some("vs"), compilation_options: Default::default(), buffers: &[] },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("local receiver test colour"),
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("local receiver test"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color::BLACK), store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(1, &group, &[]);
        pass.draw(0..3, 0..1);
    }
    ctx.queue.submit([enc.finish()]);
    let pixels = gfx::readback::read_texture(&ctx, &target, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    for p in pixels.chunks_exact(4) {
        assert_eq!((p[0], p[1]), (255, 255), "unwritten block and slot 0 are lit: {p:?}");
    }
}

/// The ranked plan the world stage makes: a light placed in the array has
/// a slot and a record with faces, and one past the array's layers is named
/// and has a record with none, which the lookup reads as lit.
#[test]
fn the_ranked_frame_places_the_near_light_and_names_the_one_that_does_not_fit() {
    use native_render::local_shadows::Candidate;
    let at = |handle, x| Candidate {
        handle,
        source: Source::sphere([x, 0.0, 6.0], 40.0),
        brightness: 1.0,
    };
    let mut lights = vec![at(2, 30.0), at(1, 1.0)];
    local_shadows::rank(&mut lights, [0.0; 3]);
    let sources: Vec<Source> = lights.iter().map(|c| c.source).collect();
    let plan = local_shadows::plan(&sources, 6);
    let (placed, refused) = local_shadows::slots(&lights, &plan);
    assert_eq!(placed.get(&1), Some(&0), "the nearer light is first and gets the six layers");
    assert_eq!(refused, [2]);
    assert_eq!(plan.lights[1].info[1], 0.0, "the refused light has no faces");
}
