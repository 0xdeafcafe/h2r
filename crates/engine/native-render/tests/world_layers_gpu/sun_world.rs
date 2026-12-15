//! The live sun on the world (docs/engine/native-render/lighting/dynamic-lighting.md, slices 3
//! to 5) on invented walls and occluders: the sun maps' depth pass over
//! the static world and over a caster's mesh, and the lookup a layer-3
//! program does from the fragment's pixel and depth (`shaders::psh::
//! SUN_WGSL`, driven here by a test shader with the game's vertex rows).
//!
//! A 64-pixel top-down view 30 units above the ground, 16 units across:
//! the view rows account for the half-pixel centre, so pixel `(i, j)`
//! reconstructs `x = -8 + i / 4`, `y = 8 - j / 4` for the shadow lookup.
//! The sun is towards +x, 45 degrees up, so a
//! shadow falls towards -x one unit for each unit of height.

use gfx::GfxContext;
use native_render::camera::RenderCamera;
use native_render::program::ViewInputs;
use native_render::sun_tiles_gpu::SunMesh;
use native_render::sun_world::{self, SunBlock, SunDepth, SunGeometry, SunShared};
use native_render::world::WorldVertex;
use wgpu::util::DeviceExt;

const SIZE: u32 = 64;
const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Towards the sun, unit length.
const SUN: [f32; 3] = [std::f32::consts::FRAC_1_SQRT_2, 0.0, std::f32::consts::FRAC_1_SQRT_2];

fn test_gpu() -> Option<GfxContext> {
    match GfxContext::headless() {
        Ok(ctx) => Some(ctx),
        Err(error) => {
            eprintln!("sun world check skipped: {error}");
            None
        }
    }
}

fn camera() -> RenderCamera {
    RenderCamera {
        position: [0.0, 0.0, 30.0],
        forward: [0.0, 0.0, -1.0],
        up: [0.0, 1.0, 0.0],
        fov: 2.0 * (8.0f32 / 30.0).atan(),
        projection_xy: None,
        viewport: [0, 0, SIZE as i16, SIZE as i16],
        near: 1.0,
        far: 100.0,
    }
}

/// `cam` with its eye on the ground below it: where the maps are fitted
/// for the top-down view, whose ground is 30 units from its eye.
fn at_ground(cam: &RenderCamera) -> RenderCamera {
    RenderCamera { position: [0.0, 0.0, 0.0], ..*cam }
}

#[derive(Default)]
pub(crate) struct Geometry {
    pub(crate) p: Vec<[f32; 3]>,
    pub(crate) n: Vec<[f32; 3]>,
    pub(crate) i: Vec<u32>,
}

impl Geometry {
    fn quad(&mut self, corners: [[f32; 3]; 4], normal: [f32; 3]) {
        let first = self.p.len() as u32;
        self.p.extend(corners);
        self.n.extend([normal; 4]);
        self.i.extend([0, 1, 2, 0, 2, 3].into_iter().map(|k| first + k));
    }

    pub(crate) fn cuboid(&mut self, lo: [f32; 3], hi: [f32; 3]) {
        let [x0, y0, z0] = lo;
        let [x1, y1, z1] = hi;
        self.quad([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], [0.0, 0.0, 1.0]);
        self.quad([[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]], [0.0, 0.0, -1.0]);
        self.quad([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]], [1.0, 0.0, 0.0]);
        self.quad([[x0, y0, z0], [x0, y1, z0], [x0, y1, z1], [x0, y0, z1]], [-1.0, 0.0, 0.0]);
        self.quad([[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]], [0.0, 1.0, 0.0]);
        self.quad([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], [0.0, -1.0, 0.0]);
    }

    /// The ground: x and y in `[-20, 20]` at z = 0.
    pub(crate) fn ground() -> Self {
        let mut g = Self::default();
        g.quad([[-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 0.0], [-20.0, 20.0, 0.0]], [0.0, 0.0, 1.0]);
        g
    }

    /// A 4 by 4 by 3 wall block centred on the origin of the ground.
    pub(crate) fn wall() -> Self {
        let mut g = Self::default();
        g.cuboid([-2.0, -2.0, 0.0], [2.0, 2.0, 3.0]);
        g
    }

    pub(crate) fn mesh(&self, ctx: &GfxContext) -> SunMesh {
        SunMesh::new(&ctx.device, &self.p, &self.n, &self.i).unwrap()
    }

    /// The world's vertices and indices as the world stage holds them.
    pub(crate) fn world(&self, ctx: &GfxContext) -> SunGeometry {
        let vertices: Vec<WorldVertex> = self.p.iter().map(|&position| WorldVertex { position, ..Default::default() }).collect();
        let buffer = |label, contents: &[u8], usage| {
            ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        SunGeometry {
            vertices: buffer("sun test vertices", bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer("sun test indices", bytemuck::cast_slice(&self.i), wgpu::BufferUsages::INDEX),
            ranges: std::sync::Arc::new(sun_world::coalesce([(0, self.i.len() as u32)])),
            cutouts: Default::default(),
        }
    }
}

/// What a layer-3 program does at a fragment, as a program of its own: the
/// game's vertex rows (`c[0]`, `c[1]`, `c[3]`) place the ground, and the
/// fragment writes the sun's lit fraction in all three colour channels.
const TEST: &str = r#"
struct View { c0: vec4f, c1: vec4f, c3: vec4f }
@group(0) @binding(0) var<uniform> view: View;
struct V { @builtin(position) pos: vec4f }
// The program's own declaration: SUN_WGSL leaves it to the translator, which
// shares one with the march.
var<private> xps_frag: vec4f;

@vertex
fn vs(@location(0) p: vec3f) -> V {
    let q = vec4f(p, 1.0);
    let w = dot(view.c3, q);
    return V(vec4f(dot(view.c0, q), dot(view.c1, q), 0.5 * w, w));
}

@fragment
fn fs(v: V) -> @location(0) vec4f {
    xps_frag = v.pos;
    let lit = xps_sun_lit(v.pos, vec3f(0.0, 0.0, 1.0));
    return vec4f(lit, lit, lit, 1.0);
}
"#;

/// What an object's lit pass does at a fragment (slice 5): the factor its
/// diffuse is scaled by, `xps_sun_receive`, for a direct share of `SHARE`
/// (replaced by the test), written in all three colour channels. The sun's
/// resources are group 3, as the translator declares them.
const TEST_RECEIVE: &str = r#"
struct View { c0: vec4f, c1: vec4f, c3: vec4f }
@group(0) @binding(0) var<uniform> view: View;
struct V { @builtin(position) pos: vec4f }

@vertex
fn vs(@location(0) p: vec3f) -> V {
    let q = vec4f(p, 1.0);
    let w = dot(view.c3, q);
    return V(vec4f(dot(view.c0, q), dot(view.c1, q), 0.5 * w, w));
}

@fragment
fn fs(v: V) -> @location(0) vec4f {
    let k = xps_sun_receive(v.pos, SHARE);
    return vec4f(k, k, k, 1.0);
}
"#;

/// [`render`] for a world pass: the lit fraction of the sun.
fn lit_fraction(ctx: &GfxContext, ground: &Geometry, world: &Geometry, casters: &[SunMesh], live: bool) -> Vec<u8> {
    render(ctx, ground, world, casters, live, None, 1.0)
}

/// [`render`] for an object pass of direct share `share`: the factor its
/// vertex-lit diffuse is scaled by.
fn received(ctx: &GfxContext, ground: &Geometry, world: &Geometry, casters: &[SunMesh], live: bool, share: f32) -> Vec<u8> {
    render(ctx, ground, world, casters, live, Some(share), 1.0)
}

/// Renders the ground `ground` seen from [`camera`], lit by the sun the
/// cascades hold for `world` and `casters`, and reads the lit fraction
/// back as one byte a pixel, the sun at strength `scale`. `live` is the block's sun-term flag. With a
/// `share`, the fragment is an object's: it takes `xps_sun_receive`
/// through group 3 instead of the world's lookup through group 1.
fn render(
    ctx: &GfxContext, ground: &Geometry, world: &Geometry, casters: &[SunMesh], live: bool, share: Option<f32>, scale: f32,
) -> Vec<u8> {
    render_geometry(ctx, ground, &world.world(ctx), casters, live, share, scale, maps())
}

/// Fit over the ground the view looks at, 30 units below the eye.
fn maps() -> [sun_world::Cascade; sun_world::MAPS] {
    sun_world::fit(&at_ground(&camera()), SUN, 100.0)
}

/// Compare the two depth passes at the same world units per texel. In
/// play the static map covers a wider area, so its normal offset and
/// bilinear footprint both span more ground than the moving map's.
fn static_at_caster_resolution(ctx: &GfxContext, ground: &Geometry, world: &Geometry, share: Option<f32>) -> Vec<u8> {
    let mut maps = maps();
    let radius = maps[1].texel * sun_world::EDGE as f32 * 0.5;
    maps[0] = sun_world::fit_sphere(at_ground(&camera()).position, radius, SUN, 100.0, sun_world::EDGE, maps[0].end);
    render_geometry(ctx, ground, &world.world(ctx), &[], true, share, 1.0, maps)
}

/// [`render`] with the static world as the cascades hold it.
fn render_geometry(
    ctx: &GfxContext, ground: &Geometry, world: &SunGeometry, casters: &[SunMesh], live: bool, share: Option<f32>, scale: f32,
    maps: [sun_world::Cascade; sun_world::MAPS],
) -> Vec<u8> {
    let cam = camera();
    let view = ViewInputs::from_camera(&cam, (SIZE, SIZE));
    let shared = SunShared::new(&ctx.device, &ctx.queue);
    let depth = SunDepth::new(&ctx.device);
    let plan = sun_world::SunPlan::whole(maps);
    let block = if live { SunBlock::new(&view, &cam, &plan.maps, SUN).unwrap().static_layer(plan.layer).scaled(scale) } else { SunBlock::off() };
    ctx.queue.write_buffer(&shared.block, 0, bytemuck::bytes_of(&block));
    for (buffer, offset, bytes) in depth.writes(&plan) {
        ctx.queue.write_buffer(&buffer, offset, &bytes);
    }

    // The test program: group 0 the view rows, group 1 the sun's block,
    // cascades and sampler (the layer-3 program's bindings 9 to 11).
    let source = match share {
        None => format!("{}{TEST}", shaders::psh::SUN_WGSL),
        Some(share) => format!("{}{}", shaders::psh::sun_receive_wgsl(), TEST_RECEIVE.replace("SHARE", &format!("{share:?}"))),
    };
    let module = ctx.device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("sun test"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let rows = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sun test view"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX,
            ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
            count: None,
        }],
    });
    let sun_layout_entries = SunShared::layout_entries();
    let receive_layout_entries = SunShared::receive_layout_entries();
    let sun_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sun test sun"),
        entries: if share.is_some() { &receive_layout_entries[..] } else { &sun_layout_entries[1..] },
    });
    // The receiving pass's pipeline leaves groups 1 and 2 empty, as an
    // object program with no textures and no march does.
    let groups = if share.is_some() { [Some(&rows), None, None, Some(&sun_layout)].to_vec() } else { [Some(&rows), Some(&sun_layout)].to_vec() };
    let layout = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sun test"),
        bind_group_layouts: &groups,
        immediate_size: 0,
    });
    let attributes = [wgpu::VertexAttribute { format: wgpu::VertexFormat::Float32x3, offset: 0, shader_location: 0 }];
    let pipeline = ctx.device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("sun test"),
        layout: Some(&layout),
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
            targets: &[Some(COLOUR.into())],
        }),
        multiview_mask: None,
        cache: None,
    });
    let c = &view.constants;
    let mut view_rows = Vec::new();
    for row in [c[0], c[1], c[3]] {
        view_rows.extend_from_slice(bytemuck::bytes_of(&row));
    }
    let view_buffer = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("sun test view"),
        contents: &view_rows,
        usage: wgpu::BufferUsages::UNIFORM,
    });
    let view_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sun test view"),
        layout: &rows,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: view_buffer.as_entire_binding() }],
    });
    let sun_entries = shared.entries(None);
    let receive_entries = shared.receive_entries();
    let sun_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sun test sun"),
        layout: &sun_layout,
        entries: if share.is_some() { &receive_entries[..] } else { &sun_entries[1..] },
    });
    let positions = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("sun test ground"),
        contents: bytemuck::cast_slice(&ground.p),
        usage: wgpu::BufferUsages::VERTEX,
    });
    let indices = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("sun test ground"),
        contents: bytemuck::cast_slice(&ground.i),
        usage: wgpu::BufferUsages::INDEX,
    });
    let target = ctx.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("sun test colour"),
        size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: COLOUR,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let target_view = target.create_view(&Default::default());

    let mut enc = ctx.device.create_command_encoder(&Default::default());
    depth.record(&mut enc, &shared, &plan, world, casters);
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sun test"),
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
        pass.set_bind_group(0, &view_group, &[]);
        pass.set_bind_group(if share.is_some() { shaders::psh::SUN_RECEIVE_GROUP } else { 1 }, &sun_group, &[]);
        pass.set_vertex_buffer(0, positions.slice(..));
        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..ground.i.len() as u32, 0, 0..1);
    }
    ctx.queue.submit([enc.finish()]);
    let pixels = gfx::readback::read_texture(ctx, &target, wgpu::TextureAspect::All, 4, (SIZE, SIZE));
    pixels.chunks_exact(4).map(|p| p[0]).collect()
}

/// The lit fraction at world `(x, y)` of the ground, from a frame of
/// [`lit_fraction`].
fn at(frame: &[u8], x: f32, y: f32) -> u8 {
    let (i, j) = (((x + 8.0) * 4.0).round() as u32, ((8.0 - y) * 4.0).round() as u32);
    frame[(j * SIZE + i) as usize]
}

fn lit(v: u8) -> bool {
    v > 250
}

fn shadowed(v: u8) -> bool {
    v < 5
}

/// At x = -4.5 the static map's 1.5-texel normal offset moves the
/// lookup into the filtered edge. At 45 degrees the wall ends at texel
/// round(5 / sqrt(2) / 0.25) = 14. The two bilinear taps along that
/// axis span a linear ramp from texel 13 to 15.
fn static_edge_lit() -> f32 {
    let texel = maps()[0].texel;
    let edge = (5.0 * SUN[0] / texel).round();
    let sample = (4.5 / texel + 1.5) * SUN[0];
    (sample - (edge - 1.0)) * 0.5
}

/// A 4 by 4 by 3 block under a 45-degree sun from +x shades the ground from
/// its sun-side foot to three units past its far side, `x` in `(-5, 2)`
/// for `|y| < 2`, and leaves the ground beside and beyond it lit.
#[test]
fn a_wall_in_the_static_world_shades_the_ground_behind_it() {
    let Some(ctx) = test_gpu() else { return };
    let mut world = Geometry::ground();
    let wall = Geometry::wall();
    world.p.extend(wall.p.iter().copied());
    let base = 4;
    world.n.extend(wall.n.iter().copied());
    world.i.extend(wall.i.iter().map(|i| i + base));
    let frame = lit_fraction(&ctx, &Geometry::ground(), &world, &[], true);
    // Behind the wall, away from the sun: shadow.
    assert!(shadowed(at(&frame, -3.0, 0.0)), "{}", at(&frame, -3.0, 0.0));
    assert!(shadowed(at(&frame, -4.0, 1.0)), "{}", at(&frame, -4.0, 1.0));
    let edge = at(&frame, -4.5, 1.0);
    assert!(edge.abs_diff((255.0 * static_edge_lit()).round() as u8) <= 2, "filtered edge: {edge}");
    // Past the shadow's tail, beside it, and on the sun's side: lit.
    assert!(lit(at(&frame, -6.5, 0.0)), "{}", at(&frame, -6.5, 0.0));
    assert!(lit(at(&frame, -3.0, 3.5)), "{}", at(&frame, -3.0, 3.5));
    assert!(lit(at(&frame, -3.0, -3.5)), "{}", at(&frame, -3.0, -3.5));
    assert!(lit(at(&frame, 4.0, 0.0)), "{}", at(&frame, 4.0, 0.0));
}

/// The sun term off (the block's flag), and a world with nothing above the
/// ground, light every pixel: no self shadow from the ground's own depth.
#[test]
fn a_plain_ground_and_a_view_with_the_sun_off_are_fully_lit() {
    let Some(ctx) = test_gpu() else { return };
    let ground = Geometry::ground();
    let frame = lit_fraction(&ctx, &ground, &ground, &[], true);
    assert!(frame.iter().all(|&v| lit(v)), "a flat ground shadows itself: {:?}", frame.iter().min());
    let mut with_wall = Geometry::ground();
    let wall = Geometry::wall();
    with_wall.p.extend(wall.p.iter().copied());
    with_wall.n.extend(wall.n.iter().copied());
    with_wall.i.extend(wall.i.iter().map(|i| i + 4));
    let off = lit_fraction(&ctx, &ground, &with_wall, &[], false);
    assert!(off.iter().all(|&v| lit(v)), "the sun off draws no shadow");
}

/// Slice 4: an object that is not in the static world, given to the
/// cascades as a world-space mesh, casts the same shadow.
#[test]
fn a_caster_mesh_shades_the_ground_as_the_static_wall_does() {
    let Some(ctx) = test_gpu() else { return };
    let ground = Geometry::ground();
    let wall = Geometry::wall();
    let frame = lit_fraction(&ctx, &ground, &ground, &[wall.mesh(&ctx)], true);
    assert!(shadowed(at(&frame, -3.0, 0.0)), "{}", at(&frame, -3.0, 0.0));
    assert!(shadowed(at(&frame, -4.5, 1.0)), "{}", at(&frame, -4.5, 1.0));
    assert!(lit(at(&frame, -6.5, 0.0)), "{}", at(&frame, -6.5, 0.0));
    assert!(lit(at(&frame, 4.0, 0.0)), "{}", at(&frame, 4.0, 0.0));
    // And the two sources agree pixel for pixel.
    let mut both = Geometry::ground();
    both.p.extend(wall.p.iter().copied());
    both.n.extend(wall.n.iter().copied());
    both.i.extend(wall.i.iter().map(|i| i + 4));
    let in_world = static_at_caster_resolution(&ctx, &ground, &both, None);
    let differing = frame.iter().zip(&in_world).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    assert_eq!(differing, 0, "a caster and the same geometry in the world shade differently");
}

/// A caster that has moved a quarter of a unit shades a different set of
/// pixels: the cascades follow the rows the object is drawn with, so a
/// blended pose (the display rate's `alpha`) shifts its shadow with it.
#[test]
fn a_caster_that_moves_moves_its_shadow() {
    let Some(ctx) = test_gpu() else { return };
    let ground = Geometry::ground();
    let wall = Geometry::wall();
    let at_rest = lit_fraction(&ctx, &ground, &ground, &[wall.mesh(&ctx)], true);
    let mut moved = Geometry::default();
    moved.p = wall.p.iter().map(|p| [p[0] - 1.0, p[1], p[2]]).collect();
    moved.n = wall.n.clone();
    moved.i = wall.i.clone();
    let shifted = lit_fraction(&ctx, &ground, &ground, &[moved.mesh(&ctx)], true);
    assert_ne!(at_rest, shifted);
    // Its shadow's far edge was at x = -5 and is at -6.
    assert!(lit(at(&at_rest, -5.5, 0.0)));
    assert!(shadowed(at(&shifted, -5.5, 0.0)));
    // The same pose twice is the same frame: the fit is a pure function of
    // the camera and the rows, so the frame at `alpha = 1` is the 30 fps
    // frame of that tick.
    let again = lit_fraction(&ctx, &ground, &ground, &[wall.mesh(&ctx)], true);
    assert_eq!(at_rest, again);
}

/// Slice 5: an object's fragment takes the cascades' shadow in proportion to
/// its record's direct share. Behind the wall a share of 0.6 leaves 0.4 of
/// the vertex-lit diffuse; in the sun, and for a share of 0, every channel
/// is 1, so a record with no direct light draws retail's colour.
#[test]
fn an_object_fragment_in_shadow_keeps_only_its_ambient_share() {
    let Some(ctx) = test_gpu() else { return };
    let mut world = Geometry::ground();
    let wall = Geometry::wall();
    world.p.extend(wall.p.iter().copied());
    world.n.extend(wall.n.iter().copied());
    world.i.extend(wall.i.iter().map(|i| i + 4));
    let ground = Geometry::ground();
    let frame = received(&ctx, &ground, &world, &[], true, 0.6);
    let shadow = at(&frame, -3.0, 0.0);
    assert!(shadow.abs_diff(102) <= 3, "1 - 0.6 of 255 behind the wall, got {shadow}");
    assert!(at(&frame, -4.0, 1.0).abs_diff(102) <= 3, "{}", at(&frame, -4.0, 1.0));
    let edge = at(&frame, -4.5, 1.0);
    let expected = 255.0 * (0.4 + 0.6 * static_edge_lit());
    assert!(edge.abs_diff(expected.round() as u8) <= 3, "filtered edge: {edge}");
    for (x, y) in [(-6.5, 0.0), (-3.0, 3.5), (4.0, 0.0)] {
        assert!(lit(at(&frame, x, y)), "({x}, {y}) is in the sun: {}", at(&frame, x, y));
    }
    // A share of one is the whole diffuse in shadow, of zero none.
    let full = received(&ctx, &ground, &world, &[], true, 1.0);
    assert!(shadowed(at(&full, -3.0, 0.0)), "{}", at(&full, -3.0, 0.0));
    let none = received(&ctx, &ground, &world, &[], true, 0.0);
    assert!(none.iter().all(|&v| lit(v)), "a record with no direct light is never shadowed: {:?}", none.iter().min());
}

/// A sun of strength 0 leaves an object only its indirect share, in the
/// sun, in shadow and where a wall half covers it: `(1 - share) + share *
/// lit * 0`.
#[test]
fn an_object_takes_no_direct_light_from_a_sun_of_strength_zero() {
    let Some(ctx) = test_gpu() else { return };
    let mut world = Geometry::ground();
    let wall = Geometry::wall();
    world.p.extend(wall.p.iter().copied());
    world.n.extend(wall.n.iter().copied());
    world.i.extend(wall.i.iter().map(|i| i + 4));
    let ground = Geometry::ground();
    let frame = render(&ctx, &ground, &world, &[], true, Some(0.6), 0.0);
    for (x, y) in [(-3.0, 0.0), (-4.5, 1.0), (-6.5, 0.0), (-3.0, 3.5), (4.0, 0.0)] {
        assert!(at(&frame, x, y).abs_diff(102) <= 3, "({x}, {y}): 1 - 0.6 of 255, got {}", at(&frame, x, y));
    }
}

/// A view with the sun's block off (the Lighting row not Dynamic, the
/// ocean's mirror) leaves an object's colour untouched whatever its share,
/// and a caster mesh shades an object as the static world does.
#[test]
fn an_object_takes_no_shadow_with_the_sun_off_and_the_casters_shade_it() {
    let Some(ctx) = test_gpu() else { return };
    let ground = Geometry::ground();
    let wall = Geometry::wall();
    let mut both = Geometry::ground();
    both.p.extend(wall.p.iter().copied());
    both.n.extend(wall.n.iter().copied());
    both.i.extend(wall.i.iter().map(|i| i + 4));
    let off = received(&ctx, &ground, &both, &[], false, 1.0);
    assert!(off.iter().all(|&v| lit(v)), "the block's flag off draws retail's colour");
    let cast = received(&ctx, &ground, &ground, &[wall.mesh(&ctx)], true, 0.6);
    let in_world = static_at_caster_resolution(&ctx, &ground, &both, Some(0.6));
    let differing = cast.iter().zip(&in_world).filter(|(a, b)| a.abs_diff(**b) > 2).count();
    assert_eq!(differing, 0, "a caster and the same geometry in the world shade an object differently");
}

/// An alpha-tested part casts its material's holes into the cascades
/// (docs/engine/native-render/lighting/native-shadows.md, "Cutout
/// casters"), as an object's mesh and as a part of the static world. A
/// plate two units up, x in `[-4, 4]`, its `u` running 0 to 1 along x
/// over a two-texel alpha (0, then 255) tested `Greater` than 127, under
/// the 45-degree sun: its shadow falls two units towards -x, so the ground
/// at x = -4 is under the plate's hole (x = -2) and lit, and the ground at
/// x = 0 under its kept half (x = 2) and shaded. Drawn solid, the plate
/// shades both.
#[test]
fn a_cutout_casters_hole_lets_the_light_through_in_the_cascades() {
    use native_render::sun_casters::{AlphaCompare, Cutout, CutoutAddress, CutoutMap, CutoutRange};
    use std::sync::Arc;
    let Some(ctx) = test_gpu() else { return };
    let ground = Geometry::ground();
    let mut plate = Geometry::default();
    plate.quad([[-4.0, -2.0, 2.0], [4.0, -2.0, 2.0], [4.0, 2.0, 2.0], [-4.0, 2.0, 2.0]], [0.0, 0.0, 1.0]);
    let uvs: Vec<[f32; 2]> = plate.p.iter().map(|p| [(p[0] + 4.0) / 8.0, (p[1] + 2.0) / 4.0]).collect();
    let cutout = Arc::new(Cutout {
        map: CutoutMap {
            width: 2,
            height: 1,
            alpha: vec![0, 255],
            transform: [1.0, 1.0, 0.0, 0.0],
            address: [CutoutAddress::Clamp, CutoutAddress::Clamp],
            linear: false,
        },
        multiply: None,
        compare: AlphaCompare::Greater,
        reference: 127,
    });
    let check = |frame: &[u8], what: &str| {
        assert!(lit(at(frame, -4.0, 0.0)), "{what}: the ground under the hole is lit: {}", at(frame, -4.0, 0.0));
        assert!(shadowed(at(frame, 0.0, 0.0)), "{what}: the ground under the kept half is shaded: {}", at(frame, 0.0, 0.0));
        assert!(lit(at(frame, 4.0, 0.0)), "{what}: the ground on the sun's side is lit: {}", at(frame, 4.0, 0.0));
    };

    // As an object's mesh.
    let runs = [CutoutRange { first: 0, count: plate.i.len() as u32, cutout: Arc::clone(&cutout) }];
    let cut_mesh = plate.mesh(&ctx).with_cutouts(&ctx.device, &uvs, &runs).unwrap();
    check(&lit_fraction(&ctx, &ground, &ground, &[cut_mesh], true), "a caster");
    let solid = lit_fraction(&ctx, &ground, &ground, &[plate.mesh(&ctx)], true);
    assert!(shadowed(at(&solid, -4.0, 0.0)), "drawn solid, the hole shades: {}", at(&solid, -4.0, 0.0));

    // As a part of the static world: the ground solid, the plate after it
    // under its cutout.
    let mut vertices: Vec<WorldVertex> = ground.p.iter().map(|&position| WorldVertex { position, ..Default::default() }).collect();
    vertices.extend(plate.p.iter().zip(&uvs).map(|(&position, &uv)| WorldVertex { position, uv, ..Default::default() }));
    let mut indices = ground.i.clone();
    let first = indices.len() as u32;
    indices.extend(plate.i.iter().map(|i| i + ground.p.len() as u32));
    let buffer = |label, contents: &[u8], usage| {
        ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
    };
    let world = SunGeometry {
        vertices: buffer("sun test vertices", bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
        indices: buffer("sun test indices", bytemuck::cast_slice(&indices), wgpu::BufferUsages::INDEX),
        ranges: Arc::new(sun_world::coalesce([(0, first)])),
        cutouts: Arc::new(vec![(
            first..indices.len() as u32,
            native_render::sun_tiles_gpu::cut_group(&ctx.device, &cutout),
        )]),
    };
    check(&render_geometry(&ctx, &ground, &world, &[], true, None, 1.0, maps()), "the static world");
}

/// Each depth layer, read back: the two static layers, then the moving
/// map's (in the corner of its layer).
fn read_layers(ctx: &GfxContext, shared: &SunShared) -> Vec<Vec<f32>> {
    (0..sun_world::LAYERS as u32)
        .map(|k| {
            let bytes = gfx::readback::try_read_texture_layer(
                ctx,
                shared.cascade_texture(),
                wgpu::TextureAspect::DepthOnly,
                4,
                (sun_world::EDGE, sun_world::EDGE),
                k,
            )
            .expect("depth readback");
            bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
        })
        .collect()
}

/// One frame of `SunDepth::record` over `plan`, under a validation error
/// scope, the passes it recorded and the layers it left. A validation
/// error invalidates the frame's command buffer: the pass is never run.
fn record_frame(
    ctx: &GfxContext, shared: &SunShared, depth: &SunDepth, plan: &sun_world::SunPlan, world: &SunGeometry, casters: &[SunMesh], what: &str,
) -> (usize, Vec<Vec<f32>>) {
    let scope = ctx.device.push_error_scope(wgpu::ErrorFilter::Validation);
    for (buffer, offset, bytes) in depth.writes(plan) {
        ctx.queue.write_buffer(&buffer, offset, &bytes);
    }
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    let passes = depth.record(&mut enc, shared, plan, world, casters);
    ctx.queue.submit([enc.finish()]);
    let layers = read_layers(ctx, shared);
    let error = pollster::block_on(scope.pop());
    assert!(error.is_none(), "{what}: {error:?}");
    (passes, layers)
}

/// What separates two layers: the count of texels more than `ULPS` depth
/// ulps apart, the largest gap and the texels' bounding box (x0, y0, x1, y1).
fn differing(a: &[f32], b: &[f32]) -> (usize, i64, [u32; 4]) {
    const ULPS: i64 = 64;
    let (mut count, mut worst, mut bbox) = (0, 0, [u32::MAX, u32::MAX, 0, 0]);
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let gap = (i64::from(x.to_bits()) - i64::from(y.to_bits())).abs();
        worst = worst.max(gap);
        if gap > ULPS {
            let (tx, ty) = (i as u32 % sun_world::EDGE, i as u32 / sun_world::EDGE);
            count += 1;
            bbox = [bbox[0].min(tx), bbox[1].min(ty), bbox[2].max(tx), bbox[3].max(ty)];
        }
    }
    (count, worst, bbox)
}

/// The scene the map tests draw: a ground with a cuboid on it, and a caster.
fn map_scene(ctx: &GfxContext) -> (SunGeometry, SunMesh) {
    let mut world_geometry = Geometry::ground();
    world_geometry.cuboid([-2.0, -2.0, 0.0], [2.0, 2.0, 3.0]);
    let mut caster = Geometry::default();
    caster.cuboid([5.0, 0.0, 0.0], [6.0, 1.0, 2.0]);
    (world_geometry.world(ctx), caster.mesh(ctx))
}

/// A frame of the kept maps: the world's reach and the sun towards `sun`.
fn plan_frame(depth: &SunDepth, cam: &RenderCamera, sun: [f32; 3], world: &SunGeometry) -> sun_world::SunPlan {
    depth.plan(cam, sun, 100.0, world, true, true)
}

/// The static map holds what a full draw of the world holds, and is
/// not drawn again while the camera stays inside its coverage: the frames
/// after the first record the moving map's pass alone and leave the static
/// layer as it was, bit for bit. The moving map holds the casters only.
#[test]
fn the_cached_map_holds_what_a_full_draw_holds_and_is_not_redrawn_in_coverage() {
    let Some(ctx) = test_gpu() else { return };
    let (world, caster) = map_scene(&ctx);
    let cam = at_ground(&camera());

    // The reference: the maps drawn whole by a fresh depth pass.
    let first_plan = SunDepth::new(&ctx.device).plan(&cam, SUN, 100.0, &world, true, true);
    let reference_plan = sun_world::SunPlan::whole(first_plan.maps);
    let reference = record_frame(&ctx, &SunShared::new(&ctx.device, &ctx.queue), &SunDepth::new(&ctx.device), &reference_plan, &world, &[], "a full draw").1;
    assert!(reference[0].iter().any(|&d| d < 0.999), "the static map holds the ground");

    let shared = SunShared::new(&ctx.device, &ctx.queue);
    let depth = SunDepth::new(&ctx.device);
    let plan = plan_frame(&depth, &cam, SUN, &world);
    assert!(plan.build.is_some(), "the first frame draws the static map");
    let (passes, first) = record_frame(&ctx, &shared, &depth, &plan, &world, std::slice::from_ref(&caster), "the first frame");
    assert_eq!(passes, 2, "the static map and the moving map");
    let held = differing(&first[plan.layer as usize], &reference[0]);
    assert!(held.0 <= 8, "{} texels of the cached map differ from a full draw, by up to {} ulps, in {:?}", held.0, held.1, held.2);
    assert!(first[sun_world::MOVING_LAYER].iter().any(|&d| d < 0.999), "the moving map holds the caster");
    assert!(
        reference[sun_world::MOVING_LAYER].iter().all(|&d| d >= 0.999),
        "and the world is not in it: a full draw with no casters leaves it clear"
    );

    // The camera moves inside the coverage, and the frames record one pass.
    let mut moved = cam;
    for step in 1..=5 {
        moved.position[0] = cam.position[0] + 2.0 * step as f32;
        let plan = plan_frame(&depth, &moved, SUN, &world);
        assert!(plan.build.is_none(), "step {step}: still inside the coverage");
        let (passes, now) = record_frame(&ctx, &shared, &depth, &plan, &world, std::slice::from_ref(&caster), "a frame in coverage");
        assert_eq!(passes, 1, "step {step}: the moving map alone");
        assert_eq!(plan.layer, 0);
        assert_eq!(now[0], first[0], "step {step}: the static layer is untouched");
    }
}

/// A caster that moved shows in the moving map, which is redrawn each frame;
/// the static map does not change.
#[test]
fn a_moved_caster_shows_in_the_moving_map_alone() {
    let Some(ctx) = test_gpu() else { return };
    let (world, _) = map_scene(&ctx);
    let cam = at_ground(&camera());
    let shared = SunShared::new(&ctx.device, &ctx.queue);
    let depth = SunDepth::new(&ctx.device);
    let at = |x: f32| {
        let mut g = Geometry::default();
        g.cuboid([x, 0.0, 0.0], [x + 1.0, 1.0, 2.0]);
        g.mesh(&ctx)
    };
    let plan = plan_frame(&depth, &cam, SUN, &world);
    let (_, before) = record_frame(&ctx, &shared, &depth, &plan, &world, &[at(5.0)], "the caster at rest");
    let plan = plan_frame(&depth, &cam, SUN, &world);
    let (passes, after) = record_frame(&ctx, &shared, &depth, &plan, &world, &[at(8.0)], "the caster moved");
    assert_eq!(passes, 1);
    let moving = sun_world::MOVING_LAYER;
    assert_ne!(before[moving], after[moving], "the moving map follows the caster");
    assert_eq!(before[0], after[0], "the static map is as it was");
    // No caster: the moving map is clear again.
    let (_, empty) = record_frame(&ctx, &shared, &depth, &plan_frame(&depth, &cam, SUN, &world), &world, &[], "no caster");
    assert!(empty[moving].iter().all(|&d| d >= 0.999), "an empty frame clears the moving map");
}

/// A sun that turns past the threshold is drawn into the other layer a band
/// a frame while the block keeps reading the old map; when the last band is
/// in, the new layer is what a full draw at the new sun holds.
#[test]
fn a_staged_redraw_leaves_the_old_map_until_the_new_is_whole() {
    let Some(ctx) = test_gpu() else { return };
    let (world, _) = map_scene(&ctx);
    let cam = at_ground(&camera());
    let shared = SunShared::new(&ctx.device, &ctx.queue);
    let depth = SunDepth::new(&ctx.device);
    let first = plan_frame(&depth, &cam, SUN, &world);
    let (_, base) = record_frame(&ctx, &shared, &depth, &first, &world, &[], "the first frame");
    // The sun lowered by twice the threshold.
    let tilt = (2.0 * sun_world::REDRAW_ANGLE_DEG).to_radians();
    let lowered = [SUN[0] * tilt.cos() + SUN[2] * tilt.sin(), 0.0, SUN[2] * tilt.cos() - SUN[0] * tilt.sin()];
    let mut last = None;
    for band in 0..sun_world::STAGE_BANDS {
        let plan = plan_frame(&depth, &cam, lowered, &world);
        let draw = plan.build.expect("a band is drawn");
        assert_eq!(draw.band[1], band * (sun_world::EDGE / sun_world::STAGE_BANDS));
        let (passes, layers) = record_frame(&ctx, &shared, &depth, &plan, &world, &[], "a band");
        assert_eq!(passes, 2);
        assert_eq!(layers[first.layer as usize], base[first.layer as usize], "band {band}: the old map is untouched");
        if band + 1 < sun_world::STAGE_BANDS {
            assert_eq!(plan.layer, first.layer, "band {band}: the block reads the old map");
        } else {
            assert_ne!(plan.layer, first.layer, "the last band swaps the layers");
            last = Some((plan, layers));
        }
    }
    let (plan, layers) = last.unwrap();
    let reference_plan = sun_world::SunPlan::whole(plan.maps);
    let reference = record_frame(&ctx, &SunShared::new(&ctx.device, &ctx.queue), &SunDepth::new(&ctx.device), &reference_plan, &world, &[], "a full draw").1;
    let held = differing(&layers[plan.layer as usize], &reference[0]);
    assert!(held.0 <= 8, "{} texels of the staged map differ from a full draw, by up to {} ulps, in {:?}", held.0, held.1, held.2);
    // And the next frame draws no static band.
    assert!(plan_frame(&depth, &cam, lowered, &world).build.is_none());
}

/// With the sun down no shadow pass is recorded and nothing is written.
#[test]
fn a_night_frame_records_no_shadow_pass() {
    let Some(ctx) = test_gpu() else { return };
    let (world, caster) = map_scene(&ctx);
    let cam = at_ground(&camera());
    let shared = SunShared::new(&ctx.device, &ctx.queue);
    let depth = SunDepth::new(&ctx.device);
    let night = depth.plan(&cam, SUN, 100.0, &world, false, true);
    assert_eq!(night, sun_world::SunPlan::night());
    assert!(depth.writes(&night).is_empty());
    let (passes, layers) = record_frame(&ctx, &shared, &depth, &night, &world, std::slice::from_ref(&caster), "night");
    assert_eq!(passes, 0);
    assert!(layers.iter().all(|l| l.iter().all(|&d| d == 0.0)), "no layer was drawn");
}
