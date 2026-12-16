//! Vibey sun shadows from objects on invented scenes
//! (docs/engine/native-render/lighting/vibey-lighting.md, slice L5). A 64-pixel top-down
//! orthographic view of world x and y in `[-4, 4]`: eight pixels a unit,
//! pixel `(i, j)` centred at `x = -4 + (i + 0.5) / 8`, `y = 4 - (j + 0.5) / 8`.

use gfx::GfxContext;
use native_render::sun_tiles::{SunCaster, SunWork, depth_fade, depth_fade_range, rows_hash, screen_diameter};
use native_render::sun_tiles_gpu::{SunMesh, SunReceiver, SunShadows, SunTarget};

const SIZE: u32 = 64;
const ATLAS: u32 = 1024;
const COLOUR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// World to clip, looking down -z; higher z is nearer.
const TOP_DOWN: [[f32; 4]; 4] = [
    [0.25, 0.0, 0.0, 0.0],
    [0.0, 0.25, 0.0, 0.0],
    [0.0, 0.0, -0.05, 0.5],
    [0.0, 0.0, 0.0, 1.0],
];
const GREY: [u8; 4] = [200, 200, 200, 255];

fn test_gpu() -> Option<GfxContext> {
    match GfxContext::headless() {
        Ok(ctx) => Some(ctx),
        Err(error) => {
            eprintln!("sun tile check skipped: {error}");
            None
        }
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
        self.i
            .extend([0, 1, 2, 0, 2, 3].into_iter().map(|k| first + k));
    }

    fn triangle(&mut self, corners: [[f32; 3]; 3], normals: [[f32; 3]; 3]) {
        let first = self.p.len() as u32;
        self.p.extend(corners);
        self.n.extend(normals);
        self.i.extend([first, first + 1, first + 2]);
    }

    fn cuboid(&mut self, lo: [f32; 3], hi: [f32; 3]) {
        let [x0, y0, z0] = lo;
        let [x1, y1, z1] = hi;
        self.quad(
            [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
            [0.0, 0.0, 1.0],
        );
        self.quad(
            [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
            [0.0, 0.0, -1.0],
        );
        self.quad(
            [[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]],
            [1.0, 0.0, 0.0],
        );
        self.quad(
            [[x0, y0, z0], [x0, y1, z0], [x0, y1, z1], [x0, y0, z1]],
            [-1.0, 0.0, 0.0],
        );
        self.quad(
            [[x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]],
            [0.0, 1.0, 0.0],
        );
        self.quad(
            [[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]],
            [0.0, -1.0, 0.0],
        );
    }

    /// The ground: x and y in `[-4, 4]` at z = 0, facing up.
    fn ground() -> Self {
        let mut g = Self::default();
        g.quad(
            [
                [-4.0, -4.0, 0.0],
                [4.0, -4.0, 0.0],
                [4.0, 4.0, 0.0],
                [-4.0, 4.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
        );
        g
    }

    fn mesh(&self, ctx: &GfxContext) -> SunMesh {
        SunMesh::new(&ctx.device, &self.p, &self.n, &self.i).unwrap()
    }

    /// The bounding sphere of the vertices' box.
    fn sphere(&self) -> ([f32; 3], f32) {
        let mut lo = [f32::MAX; 3];
        let mut hi = [f32::MIN; 3];
        for p in &self.p {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
            }
        }
        let c = [0, 1, 2].map(|k| 0.5 * (lo[k] + hi[k]));
        let r = (0..3).map(|k| (hi[k] - c[k]).powi(2)).sum::<f32>().sqrt();
        (c, r)
    }

    fn caster(&self, id: u64, towards_light: [f32; 3], rows: u64) -> SunCaster {
        let (centre, radius) = self.sphere();
        SunCaster {
            id,
            centre,
            radius,
            screen_diameter: screen_diameter(&TOP_DOWN, SIZE, centre, radius),
            towards_light,
            strength: 1.0,
            rows,
        }
    }
}

/// Sun from +x, 45 degrees up: a shadow falls one unit in -x for each
/// unit of height, and an up-facing receiver's gate is `cos 45`.
const SUN_45: [f32; 3] = [1.0, 0.0, 1.0];
/// 200 times one minus `cos 45`: an up-facing receiver in full shadow.
const SHADED_45: i32 = 59;

/// The 200-grey of an up-facing receiver at `p` in `caster`'s full shadow
/// under [`SUN_45`]'s gate, less retail's fade with distance behind it.
fn shaded_at(caster: &SunCaster, p: [f32; 3]) -> i32 {
    let n = caster.towards_light.iter().map(|v| v * v).sum::<f32>().sqrt();
    let l = caster.towards_light.map(|v| v / n);
    let behind: f32 = -(0..3).map(|k| l[k] * (p[k] - caster.centre[k])).sum::<f32>();
    let z = 0.5 + 0.5 * behind / caster.radius;
    let fade = depth_fade(z, depth_fade_range(l, caster.radius));
    (200.0 * (1.0 - std::f32::consts::FRAC_1_SQRT_2 * fade)).round() as i32
}

struct Frame {
    colour: wgpu::Texture,
    depth: wgpu::Texture,
}

impl Frame {
    fn new(ctx: &GfxContext) -> Self {
        let make = |format, usage, label| {
            ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: SIZE,
                    height: SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        Self {
            colour: make(
                COLOUR,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                "sun test colour",
            ),
            depth: make(
                DEPTH,
                wgpu::TextureUsages::RENDER_ATTACHMENT,
                "sun test depth",
            ),
        }
    }
}

/// Clears the frame to `rgba`, lays the receivers' depth, plans and draws
/// the tiles, multiplies the receivers, and reads the frame back.
fn render(
    ctx: &GfxContext,
    shadows: &mut SunShadows,
    casters: &[SunCaster],
    meshes: &[(u64, &SunMesh)],
    receivers: &[SunReceiver<'_>],
    rgba: [u8; 4],
) -> (Vec<u8>, SunWork) {
    let frame = Frame::new(ctx);
    let colour = frame.colour.create_view(&Default::default());
    let depth = frame.depth.create_view(&Default::default());
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    {
        let [r, g, b, a] = rgba.map(|c| f64::from(c) / 255.0);
        let _clear = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("sun test clear"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &colour,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
    }
    let laid: Vec<&SunMesh> = receivers.iter().map(|r| r.mesh).collect();
    shadows.draw_depth(
        &ctx.device,
        &mut enc,
        (&depth, DEPTH),
        TOP_DOWN,
        &laid,
        true,
    );
    let mut plan = shadows.plan(casters);
    shadows
        .draw_tiles(&ctx.device, &mut enc, &mut plan, meshes)
        .unwrap();
    let target = SunTarget {
        colour: &colour,
        colour_format: COLOUR,
        depth: &depth,
        depth_format: DEPTH,
    };
    shadows.draw_receivers(
        &ctx.device,
        &mut enc,
        &target,
        TOP_DOWN,
        &mut plan,
        receivers,
    );
    ctx.queue.submit([enc.finish()]);
    let pixels = gfx::readback::read_texture(
        ctx,
        &frame.colour,
        wgpu::TextureAspect::All,
        4,
        (SIZE, SIZE),
    );
    (pixels, plan.work)
}

fn px(pixels: &[u8], i: u32, j: u32) -> [u8; 4] {
    let at = 4 * (j * SIZE + i) as usize;
    pixels[at..at + 4].try_into().unwrap()
}

fn near(value: u8, want: i32, by: i32) -> bool {
    (i32::from(value) - want).abs() <= by
}

fn receiver<'a>(g: &Geometry, mesh: &'a SunMesh) -> SunReceiver<'a> {
    let (centre, radius) = g.sphere();
    SunReceiver {
        mesh,
        centre,
        radius,
    }
}

/// A 2x2x2 box on the ground under a 45-degree sun shades the ground for
/// x in `(-3, -1)`, y in `(-1, 1)`, with an edge at most two pixels wide
/// at x = -3, and leaves its own lit top and the rest of the ground alone.
#[test]
fn a_box_on_a_plane_casts_a_hard_shadow() {
    let Some(ctx) = test_gpu() else { return };
    let floor = Geometry::ground();
    let mut boxed = Geometry::default();
    boxed.cuboid([-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]);
    let (ground_mesh, box_mesh) = (floor.mesh(&ctx), boxed.mesh(&ctx));
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let box_caster = boxed.caster(1, SUN_45, 1);
    let (pixels, work) = render(
        &ctx,
        &mut shadows,
        &[box_caster],
        &[(1, &box_mesh)],
        &[receiver(&floor, &ground_mesh), receiver(&boxed, &box_mesh)],
        GREY,
    );
    assert_eq!(work.sun_tiles, 1);
    assert_eq!(work.sun_tiles_redrawn, 1);
    assert_eq!(work.tile_draws, 1);
    assert_eq!(work.receiver_draws, 2, "the ground and the box itself");
    // Row 28 is y = 0.44, through the middle of the shadow.
    assert_eq!(px(&pixels, 4, 28), GREY, "ground up-sun of the shadow");
    let shaded = px(&pixels, 16, 28);
    assert!(
        near(shaded[0], SHADED_45, 3),
        "ground in shadow: {shaded:?}"
    );
    assert_eq!(shaded[3], 255, "alpha is kept");
    assert_eq!(px(&pixels, 32, 28), GREY, "the box's lit top");
    assert_eq!(px(&pixels, 48, 28), GREY, "ground down-sun of the box");
    // Row 15 is y = 2.06, beside the box: no shadow.
    assert_eq!(px(&pixels, 16, 15), GREY, "ground beside the shadow");
    // The edge at x = -3 falls between pixels 7 and 8.
    let row: Vec<u8> = (0..20).map(|i| px(&pixels, i, 28)[0]).collect();
    // Retail's distance fade lightens the shadow's far end by up to a
    // quarter, but never to the half-lit range.
    let between = row
        .iter()
        .filter(|&&v| i32::from(v) > 130 && v < GREY[0] - 3)
        .count();
    assert!(between <= 2, "the edge is hard: {row:?}");
    let first = row.iter().position(|&v| v < 130).unwrap();
    assert!((7..=9).contains(&first), "the edge is at x = -3: {row:?}");
}

/// Retail fades an object shadow out one radius past its sphere's far
/// side (`sun_tiles::depth_fade_range`). A small plate hung three units up
/// has a sphere under a unit across: the ground its silhouette projects on,
/// three and a half units behind it, is lit, where the atlas alone (which
/// the plate covers all the way down) would shade it.
#[test]
fn the_ground_far_behind_a_high_caster_is_lit() {
    let Some(ctx) = test_gpu() else { return };
    let floor = Geometry::ground();
    let mut plate = Geometry::default();
    plate.cuboid([-0.5, -0.5, 3.0], [0.5, 0.5, 3.2]);
    let (ground_mesh, plate_mesh) = (floor.mesh(&ctx), plate.mesh(&ctx));
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let caster = plate.caster(1, SUN_45, 1);
    let (pixels, work) = render(
        &ctx,
        &mut shadows,
        &[caster],
        &[(1, &plate_mesh)],
        &[receiver(&floor, &ground_mesh)],
        GREY,
    );
    assert_eq!(work.receiver_draws, 1);
    // The plate's shadow spans x in (-3.7, -2.5), y in (-0.5, 0.5):
    // pixel 7 on row 28 is (-3.06, 0.44).
    assert_eq!(shaded_at(&caster, [-3.0625, 0.4375, 0.0]), 200, "the model says lit");
    assert_eq!(px(&pixels, 7, 28), GREY, "ground far behind the caster");
}

/// A tile's depth covers its sphere alone, and a caster is drawn whole: a
/// triangle outside that depth range is held at its end, not clipped. A
/// slab hung 0.6 to 1 unit above the sphere's centre is wholly nearer the
/// light than the sphere's light-facing side; clipped away, it shaded
/// nothing, and the plate under it stayed lit.
#[test]
fn a_caster_outside_the_tiles_depth_range_is_clamped_not_clipped() {
    let Some(ctx) = test_gpu() else { return };
    let mut plate = Geometry::default();
    plate.quad([[-3.0, -3.0, 2.0], [3.0, -3.0, 2.0], [3.0, 3.0, 2.0], [-3.0, 3.0, 2.0]], [0.0, 0.0, 1.0]);
    let mut slab = Geometry::default();
    slab.cuboid([-0.4, -0.4, 2.6], [0.4, 0.4, 3.0]);
    let (plate_mesh, slab_mesh) = (plate.mesh(&ctx), slab.mesh(&ctx));
    let (centre, radius) = ([0.0, 0.0, 2.0], 0.5);
    let caster = SunCaster {
        id: 1,
        centre,
        radius,
        screen_diameter: screen_diameter(&TOP_DOWN, SIZE, centre, radius),
        towards_light: [0.0, 0.0, 1.0],
        strength: 1.0,
        rows: 1,
    };
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let (pixels, work) = render(
        &ctx,
        &mut shadows,
        &[caster],
        &[(1, &slab_mesh)],
        &[receiver(&plate, &plate_mesh)],
        GREY,
    );
    assert_eq!(work.receiver_draws, 1);
    // Pixel (32, 32) is (0.06, -0.06): under the slab, at full gate and strength.
    assert!(px(&pixels, 32, 32)[0] <= 3, "the plate under the slab is shaded: {:?}", px(&pixels, 32, 32));
    assert_eq!(px(&pixels, 48, 32), GREY, "the plate beside it is lit");
}

/// A structure part as a receiver: its mesh from the loaded world, with
/// the sphere around its bounds.
fn world_receiver<'a>(
    part: &native_render::sun_casters::WorldPart,
    mesh: &'a SunMesh,
) -> SunReceiver<'a> {
    SunReceiver {
        mesh,
        centre: part.centre,
        radius: part.radius,
    }
}

/// The world of `a_box_shadows_the_structure_it_stands_on`: cluster 0's
/// part 0 the ground, and placement 3's part 0 a unit platform at z = 0.5
/// centred on (-2, 0), placed by a quarter turn and a move.
fn structure() -> native_render::world::World {
    use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};
    let quad = |lo: f32, hi: f32| SectionInput {
        positions: vec![[lo, lo, 0.0], [hi, lo, 0.0], [hi, hi, 0.0], [lo, hi, 0.0]],
        uvs: vec![[0.0; 2]; 4],
        normals: vec![[0.0, 0.0, 1.0]; 4],
        parts: vec![PartInput {
            material: 0,
            transparent: false,
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        }],
        ..Default::default()
    };
    let mut b = WorldBuilder::new();
    b.add_section(
        Owner::Cluster(0),
        &quad(-4.0, 4.0),
        &Placement::IDENTITY,
        None,
    );
    let platform = Placement {
        scale: 1.0,
        basis: [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        position: [-2.0, 0.0, 0.5],
    };
    b.add_section(Owner::Instance(3), &quad(-0.5, 0.5), &platform, None);
    b.finish()
}

/// A 2x2x2 box on a cluster's ground beside a placement's platform, under
/// a 45-degree sun. Its tile shades the structure as it shades objects:
/// the ground for x in `(-3, -1)` where the platform does not cover it,
/// and the platform, which lies inside the shadow at its height (it ends
/// at x = -2.5 there), with the up-facing gate. Up-sun ground and the
/// box's lit top stay lit.
#[test]
fn a_box_shadows_the_structure_it_stands_on() {
    use native_render::sun_casters::{SunWorld, WorldReceivers};
    use native_render::world::Owner;
    let Some(ctx) = test_gpu() else { return };
    let world = SunWorld::new(&structure());
    let ground = world.part(Owner::Cluster(0), 0).expect("the ground part");
    let platform = world.part(Owner::Instance(3), 0).expect("the platform part");
    assert_eq!(platform.centre, [-2.0, 0.0, 0.5]);
    let upload = |p: &native_render::sun_casters::WorldPart| {
        SunMesh::new(
            &ctx.device,
            &p.mesh.positions,
            &p.mesh.normals,
            &p.mesh.indices,
        )
        .unwrap()
    };
    let (ground_mesh, platform_mesh) = (upload(&ground), upload(&platform));
    let mut boxed = Geometry::default();
    boxed.cuboid([-1.0, -1.0, 0.0], [1.0, 1.0, 2.0]);
    let box_mesh = boxed.mesh(&ctx);
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let (pixels, work) = render(
        &ctx,
        &mut shadows,
        &[boxed.caster(1, SUN_45, 1)],
        &[(1, &box_mesh)],
        &[
            world_receiver(&ground, &ground_mesh),
            world_receiver(&platform, &platform_mesh),
            receiver(&boxed, &box_mesh),
        ],
        GREY,
    );
    assert_eq!(work.sun_tiles, 1);
    assert_eq!(work.receiver_draws, 3, "the ground, the platform and the box");
    // Row 28 is y = 0.44, inside the platform's y in (-0.5, 0.5).
    assert_eq!(px(&pixels, 4, 28), GREY, "ground up-sun of the shadow");
    let ground_shade = px(&pixels, 10, 28);
    // The ground at x = -2.7 is past the sphere's far side: retail's
    // distance fade has taken part of the shadow.
    let faded = shaded_at(&boxed.caster(1, SUN_45, 1), [-2.6875, 0.4375, 0.0]);
    assert!(faded > SHADED_45 + 5 && faded < GREY[0] as i32 - 30, "{faded}");
    assert!(
        near(ground_shade[0], faded, 3),
        "the cluster's ground in shadow at x = -2.7: {ground_shade:?}, want {faded}"
    );
    let platform_shade = px(&pixels, 16, 28);
    assert!(
        near(platform_shade[0], SHADED_45, 3),
        "the placement's platform in shadow at x = -1.9: {platform_shade:?}"
    );
    assert_eq!(platform_shade[3], 255, "alpha is kept");
    assert_eq!(px(&pixels, 32, 28), GREY, "the box's lit top");
    assert_eq!(px(&pixels, 48, 28), GREY, "ground down-sun of the box");
    // Row 12 is y = 2.44: the ground beside the shadow.
    assert_eq!(px(&pixels, 16, 12), GREY, "ground beside the shadow");
}

/// An L lying on its side: a slab x in `[-2, 2]`, z in `[0, 0.5]`, and a
/// wall on its +x end up to z = 3. The wall shades the slab's top for x
/// in `(-1.5, 1)`; the slab's top beyond, and the wall's top, stay lit.
#[test]
fn an_l_shaped_caster_shadows_itself() {
    let Some(ctx) = test_gpu() else { return };
    let mut l = Geometry::default();
    l.cuboid([-2.0, -1.0, 0.0], [2.0, 1.0, 0.5]);
    l.cuboid([1.0, -1.0, 0.5], [2.0, 1.0, 3.0]);
    let l_mesh = l.mesh(&ctx);
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let (pixels, work) = render(
        &ctx,
        &mut shadows,
        &[l.caster(1, SUN_45, 1)],
        &[(1, &l_mesh)],
        &[receiver(&l, &l_mesh)],
        GREY,
    );
    assert_eq!(work.receiver_draws, 1, "the caster receives its own tile");
    assert_eq!(px(&pixels, 8, 28), GREY, "background: no receiver");
    assert_eq!(px(&pixels, 17, 28), GREY, "the slab's lit top has no acne");
    let shaded = px(&pixels, 28, 28);
    assert!(
        near(shaded[0], SHADED_45, 3),
        "the wall shades the slab: {shaded:?}"
    );
    assert!(near(px(&pixels, 36, 28)[0], SHADED_45, 3));
    assert_eq!(px(&pixels, 44, 28), GREY, "the wall's lit top");
}

/// Under a plate with the sun straight overhead, every receiver point is
/// in shadow, so the term is one minus the interpolated gate. A triangle
/// whose three normals face away from the sun (one exactly sideways)
/// keeps the frame's RGB exactly. One whose gate is 1 at a vertex and 0
/// at the other two shades by its barycentric weight.
#[test]
fn nonpositive_normal_terms_keep_rgb_and_mixed_terms_interpolate() {
    let Some(ctx) = test_gpu() else { return };
    let overhead = [0.0, 0.0, 1.0];
    let mut plate = Geometry::default();
    plate.cuboid([-3.5, -3.5, 1.9], [3.5, 3.5, 2.0]);
    let up = [0.0, 0.0, 1.0];
    let down = [0.0, 0.0, -1.0];
    let mut away = Geometry::default();
    let a = [[-3.0, -2.0, 0.0], [-0.5, -2.0, 0.0], [-1.75, 2.0, 0.0]];
    away.triangle(a, [down, [1.0, 0.0, 0.0], [0.6, 0.0, -0.8]]);
    let mut mixed = Geometry::default();
    let b = [[0.5, -2.0, 0.0], [3.0, -2.0, 0.0], [1.75, 2.0, 0.0]];
    mixed.triangle(b, [up, down, down]);
    let (plate_mesh, away_mesh, mixed_mesh) = (plate.mesh(&ctx), away.mesh(&ctx), mixed.mesh(&ctx));
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let frame_rgba = [200, 120, 40, 77];
    let (pixels, work) = render(
        &ctx,
        &mut shadows,
        &[plate.caster(1, overhead, 1)],
        &[(1, &plate_mesh)],
        &[receiver(&away, &away_mesh), receiver(&mixed, &mixed_mesh)],
        frame_rgba,
    );
    assert_eq!(work.receiver_draws, 2);
    let world = |i: u32, j: u32| (-4.0 + (i as f32 + 0.5) / 8.0, 4.0 - (j as f32 + 0.5) / 8.0);
    // Barycentric weights of a point in a triangle of the xy plane.
    let weights = |t: [[f32; 3]; 3], (x, y): (f32, f32)| {
        let [p0, p1, p2] = t;
        let det = (p1[1] - p2[1]) * (p0[0] - p2[0]) + (p2[0] - p1[0]) * (p0[1] - p2[1]);
        let w0 = ((p1[1] - p2[1]) * (x - p2[0]) + (p2[0] - p1[0]) * (y - p2[1])) / det;
        let w1 = ((p2[1] - p0[1]) * (x - p2[0]) + (p0[0] - p2[0]) * (y - p2[1])) / det;
        [w0, w1, 1.0 - w0 - w1]
    };
    let (mut kept, mut graded) = (0, 0);
    for j in 0..SIZE {
        for i in 0..SIZE {
            let p = world(i, j);
            let got = px(&pixels, i, j);
            if weights(a, p).iter().all(|&w| w > 0.05) {
                assert_eq!(got, frame_rgba, "facing away at ({i}, {j})");
                kept += 1;
            }
            let w = weights(b, p);
            if w.iter().all(|&w| w > 0.05) {
                let term = 1.0 - w[0];
                for (c, &want) in got[..3].iter().zip(&frame_rgba[..3]) {
                    let want = (f32::from(want) * term).round() as i32;
                    assert!(
                        near(*c, want, 3),
                        "mixed at ({i}, {j}): {got:?}, gate {}",
                        w[0]
                    );
                }
                assert_eq!(got[3], frame_rgba[3], "alpha is kept");
                graded += 1;
            }
        }
    }
    assert!(kept > 50 && graded > 50, "{kept} kept, {graded} graded");
}

/// Two boxes on the ground. Drawn again with the same rows, neither tile
/// is redrawn (no caster mesh is even offered) and the picture is the
/// same. When one box moves, only its tile is redrawn, its shadow follows
/// it, and the still box's kept tile still shades.
#[test]
fn a_still_casters_tile_is_not_redrawn_and_a_moved_one_is() {
    let Some(ctx) = test_gpu() else { return };
    let floor = Geometry::ground();
    let ground_mesh = floor.mesh(&ctx);
    let mut still = Geometry::default();
    still.cuboid([-2.5, 1.0, 0.0], [-1.5, 2.0, 1.0]);
    let still_mesh = still.mesh(&ctx);
    let placed = |dy: f32| {
        let mut g = Geometry::default();
        g.cuboid([1.5, -2.0 + dy, 0.0], [2.5, -1.0 + dy, 1.0]);
        let rows = rows_hash(&[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, dy],
            [0.0, 0.0, 1.0, 0.0],
        ]);
        (g, rows)
    };
    let (before, before_rows) = placed(0.0);
    let (after, after_rows) = placed(2.5);
    let (before_mesh, after_mesh) = (before.mesh(&ctx), after.mesh(&ctx));
    let mut shadows = SunShadows::new(&ctx.device, ATLAS);
    let still_caster = still.caster(1, SUN_45, 1);
    // Still box's shadow at (-3, 1.5); the mover's at (1, -1.5), then (1, 1).
    let (still_spot, old_spot, new_spot) = ((8, 20), (40, 44), (40, 24));
    let shade = |pixels: &[u8], (i, j): (u32, u32)| px(pixels, i, j)[0];

    let scene_before = [
        receiver(&floor, &ground_mesh),
        receiver(&still, &still_mesh),
        receiver(&before, &before_mesh),
    ];
    let casters_before = [still_caster, before.caster(2, SUN_45, before_rows)];
    let (first, work) = render(
        &ctx,
        &mut shadows,
        &casters_before,
        &[(1, &still_mesh), (2, &before_mesh)],
        &scene_before,
        GREY,
    );
    assert_eq!(
        (work.sun_tiles, work.sun_tiles_redrawn, work.tile_draws),
        (2, 2, 2)
    );
    assert!(near(shade(&first, still_spot), SHADED_45, 3));
    assert!(near(shade(&first, old_spot), SHADED_45, 3));
    assert_eq!(shade(&first, new_spot), GREY[0]);

    let (second, work) = render(
        &ctx,
        &mut shadows,
        &casters_before,
        &[],
        &scene_before,
        GREY,
    );
    assert_eq!(
        (work.sun_tiles, work.sun_tiles_redrawn, work.tile_draws),
        (2, 0, 0)
    );
    assert_eq!(second, first, "kept tiles draw the same picture");

    let scene_after = [
        receiver(&floor, &ground_mesh),
        receiver(&still, &still_mesh),
        receiver(&after, &after_mesh),
    ];
    let casters_after = [still_caster, after.caster(2, SUN_45, after_rows)];
    let (third, work) = render(
        &ctx,
        &mut shadows,
        &casters_after,
        &[(2, &after_mesh)],
        &scene_after,
        GREY,
    );
    assert_eq!(
        (work.sun_tiles, work.sun_tiles_redrawn, work.tile_draws),
        (2, 1, 1)
    );
    assert!(
        near(shade(&third, still_spot), SHADED_45, 3),
        "the kept tile still shades"
    );
    assert_eq!(shade(&third, old_spot), GREY[0], "the old shadow is gone");
    assert!(
        near(shade(&third, new_spot), SHADED_45, 3),
        "the shadow follows"
    );
}

/// An alpha-tested caster casts its material's holes
/// (docs/engine/native-render/lighting/native-shadows.md, "Cutout
/// casters"). A plate half a unit over the ground, x in `[-2, 2]`, its
/// `u` running 0 to 1 along x over a two-texel alpha (0, then 255) tested
/// `Greater` than 127, under a sun straight above: its left half is a hole
/// that lights the ground under it, its right half shades. Drawn solid,
/// the same plate shades both.
#[test]
fn a_cutout_casters_hole_lets_the_light_through() {
    use native_render::sun_casters::{AlphaCompare, Cutout, CutoutAddress, CutoutMap, CutoutRange};
    use std::sync::Arc;
    let Some(ctx) = test_gpu() else { return };
    let floor = Geometry::ground();
    let mut plate = Geometry::default();
    plate.quad([[-2.0, -1.0, 0.5], [2.0, -1.0, 0.5], [2.0, 1.0, 0.5], [-2.0, 1.0, 0.5]], [0.0, 0.0, 1.0]);
    let uvs: Vec<[f32; 2]> = plate.p.iter().map(|p| [(p[0] + 2.0) / 4.0, (p[1] + 1.0) / 2.0]).collect();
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
    let runs = [CutoutRange { first: 0, count: plate.i.len() as u32, cutout }];
    let ground_mesh = floor.mesh(&ctx);
    let cut_mesh = plate.mesh(&ctx).with_cutouts(&ctx.device, &uvs, &runs).unwrap();
    let solid_mesh = plate.mesh(&ctx);
    let caster = plate.caster(1, [0.0, 0.0, 1.0], 1);
    let draw = |mesh: &SunMesh| {
        let mut shadows = SunShadows::new(&ctx.device, ATLAS);
        render(&ctx, &mut shadows, &[caster], &[(1, mesh)], &[receiver(&floor, &ground_mesh)], GREY).0
    };
    // Row 28 is y = 0.44; pixel 24 is x = -0.94 (texel 0, the hole) and
    // pixel 40 is x = 1.06 (texel 1, kept).
    let cut = draw(&cut_mesh);
    assert_eq!(px(&cut, 24, 28), GREY, "the ground under the hole is lit");
    assert!(px(&cut, 40, 28)[0] <= 3, "the ground under the kept half is shaded: {:?}", px(&cut, 40, 28));
    assert_eq!(px(&cut, 56, 28), GREY, "the ground beside the plate is lit");
    // Each map passes everywhere on its own. The reversed and shifted
    // coordinates both land on 160 on the left, so the product fails.
    let map = CutoutMap {
        width: 2,
        height: 1,
        alpha: vec![255, 160],
        transform: [-1.0, 1.0, 1.0, 0.0],
        address: [CutoutAddress::Repeat; 2],
        linear: true,
    };
    let other = CutoutMap { transform: [1.0, 1.0, 0.5, 0.0], ..map.clone() };
    let product = Arc::new(Cutout { map, multiply: Some(other), compare: AlphaCompare::Greater, reference: 127 });
    let runs = [CutoutRange { first: 0, count: plate.i.len() as u32, cutout: product }];
    let both = draw(&plate.mesh(&ctx).with_cutouts(&ctx.device, &uvs, &runs).unwrap());
    assert_eq!(px(&both, 24, 28), GREY, "the product lets light through");
    assert!(px(&both, 40, 28)[0] <= 3, "the two opaque texels cast a shadow");
    let solid = draw(&solid_mesh);
    assert!(px(&solid, 24, 28)[0] <= 3, "drawn solid, the hole shades: {:?}", px(&solid, 24, 28));
    assert!(px(&solid, 40, 28)[0] <= 3, "drawn solid, the rest shades: {:?}", px(&solid, 40, 28));
}
