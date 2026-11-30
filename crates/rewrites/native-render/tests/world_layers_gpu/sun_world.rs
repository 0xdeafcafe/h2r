//! The live sun on the world (docs/graphics/dynamic-lighting.md, slices 3
//! and 4) on invented walls and occluders: the cascades' depth pass over
//! the static world and over a caster's mesh, and the lookup a layer-3
//! program does from the fragment's pixel and depth (`shaders::psh::
//! SUN_WGSL`, driven here by a test shader with the game's vertex rows).
//!
//! A 64-pixel top-down view 30 units above the ground, 16 units across:
//! pixel `(i, j)` is centred at `x = -8 + (i + 0.5) / 4`,
//! `y = 8 - (j + 0.5) / 4`. The sun is towards +x, 45 degrees up, so a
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
const SUN: [f32; 3] = [0.707_106_8, 0.0, 0.707_106_8];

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

#[derive(Default)]
struct Geometry {
    p: Vec<[f32; 3]>,
    n: Vec<[f32; 3]>,
    i: Vec<u32>,
}

impl Geometry {
    fn quad(&mut self, corners: [[f32; 3]; 4], normal: [f32; 3]) {
        let first = self.p.len() as u32;
        self.p.extend(corners);
        self.n.extend([normal; 4]);
        self.i.extend([0, 1, 2, 0, 2, 3].into_iter().map(|k| first + k));
    }

    fn cuboid(&mut self, lo: [f32; 3], hi: [f32; 3]) {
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
    fn ground() -> Self {
        let mut g = Self::default();
        g.quad([[-20.0, -20.0, 0.0], [20.0, -20.0, 0.0], [20.0, 20.0, 0.0], [-20.0, 20.0, 0.0]], [0.0, 0.0, 1.0]);
        g
    }

    /// A 4 by 4 by 3 wall block centred on the origin of the ground.
    fn wall() -> Self {
        let mut g = Self::default();
        g.cuboid([-2.0, -2.0, 0.0], [2.0, 2.0, 3.0]);
        g
    }

    fn mesh(&self, ctx: &GfxContext) -> SunMesh {
        SunMesh::new(&ctx.device, &self.p, &self.n, &self.i).unwrap()
    }

    /// The world's vertices and indices as the world stage holds them.
    fn world(&self, ctx: &GfxContext) -> SunGeometry {
        let vertices: Vec<WorldVertex> = self.p.iter().map(|&position| WorldVertex { position, ..Default::default() }).collect();
        let buffer = |label, contents: &[u8], usage| {
            ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some(label), contents, usage })
        };
        SunGeometry {
            vertices: buffer("sun test vertices", bytemuck::cast_slice(&vertices), wgpu::BufferUsages::VERTEX),
            indices: buffer("sun test indices", bytemuck::cast_slice(&self.i), wgpu::BufferUsages::INDEX),
            ranges: std::sync::Arc::new(sun_world::coalesce([(0, self.i.len() as u32)])),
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

/// Renders the ground `ground` seen from [`camera`], lit by the sun the
/// cascades hold for `world` and `casters`, and reads the lit fraction
/// back as one byte a pixel. `live` is the block's sun-term flag.
fn lit_fraction(ctx: &GfxContext, ground: &Geometry, world: &Geometry, casters: &[SunMesh], live: bool) -> Vec<u8> {
    let cam = camera();
    let view = ViewInputs::from_camera(&cam, (SIZE, SIZE));
    let shared = SunShared::new(&ctx.device, &ctx.queue);
    let depth = SunDepth::new(&ctx.device);
    let cascades = sun_world::fit(&cam, SUN, 100.0);
    let block = if live { SunBlock::new(&view, &cam, &cascades, SUN).unwrap() } else { SunBlock::off() };
    ctx.queue.write_buffer(&shared.block, 0, bytemuck::bytes_of(&block));
    for (buffer, offset, bytes) in depth.writes(&cascades) {
        ctx.queue.write_buffer(&buffer, offset, &bytes);
    }

    // The test program: group 0 the view rows, group 1 the sun's block,
    // cascades and sampler (the layer-3 program's bindings 9 to 11).
    let source = format!("{}{TEST}", shaders::psh::SUN_WGSL);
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
    let sun_layout = ctx.device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("sun test sun"),
        entries: &sun_layout_entries[1..],
    });
    let layout = ctx.device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("sun test"),
        bind_group_layouts: &[Some(&rows), Some(&sun_layout)],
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
    let sun_group = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("sun test sun"),
        layout: &sun_layout,
        entries: &sun_entries[1..],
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
    depth.record(&mut enc, &shared, &world.world(ctx), casters);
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
        pass.set_bind_group(1, &sun_group, &[]);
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
    let (i, j) = (((x + 8.0) * 4.0 - 0.5).round() as u32, ((8.0 - y) * 4.0 - 0.5).round() as u32);
    frame[(j * SIZE + i) as usize]
}

fn lit(v: u8) -> bool {
    v > 250
}

fn shadowed(v: u8) -> bool {
    v < 5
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
    assert!(shadowed(at(&frame, -4.5, 1.0)), "{}", at(&frame, -4.5, 1.0));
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
    let in_world = lit_fraction(&ctx, &ground, &both, &[], true);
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
