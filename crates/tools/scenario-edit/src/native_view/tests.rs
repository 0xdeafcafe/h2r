use super::*;
use crate::geometry::Exact;
use native_render::world::{Owner, PartInput, Placement, SectionInput, WorldBuilder};

const PAGE: LightmapKey = LightmapKey {
    page: 0,
    palette: Some(0),
};

/// A unit quad in the xy plane at height `z`, lit by [`PAGE`] when `lit`.
fn quad(material: u16, z: f32, lit: bool) -> SectionInput {
    SectionInput {
        positions: vec![[0.0, 0.0, z], [1.0, 0.0, z], [0.0, 1.0, z], [1.0, 1.0, z]],
        uvs: vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0], [1.0, 1.0]],
        lightmap_uvs: if lit { vec![[0.5; 2]; 4] } else { vec![] },
        normals: vec![[0.0, 0.0, 1.0]; 4],
        parts: vec![PartInput {
            material,
            transparent: false,
            triangles: vec![[0, 1, 2], [1, 3, 2]],
        }],
        ..Default::default()
    }
}

fn world(sections: &[(u16, bool)]) -> World {
    let mut b = WorldBuilder::new();
    for (i, &(material, lit)) in sections.iter().enumerate() {
        b.add_section(
            Owner::Cluster(i as _),
            &quad(material, 0.0, lit),
            &Placement::IDENTITY,
            lit.then_some(PAGE),
        );
    }
    b.finish()
}

fn near(a: &Mat4, b: &Mat4) -> bool {
    (0..4).all(|c| (0..4).all(|r| (a[c][r] - b[c][r]).abs() < 1e-4 * (1.0 + b[c][r].abs())))
}
type Mat4 = [[f32; 4]; 4];

#[test]
fn the_lighting_modes_have_ids_and_names() {
    for l in Lighting::ALL {
        assert_eq!(Lighting::from_id(l.id()), Some(l));
        assert!(!l.name().is_empty());
    }
    assert_eq!(Lighting::from_id("bright"), None);
    assert_eq!(Lighting::default(), Lighting::Game);
}

/// Game keeps both images, Flat drops the page, Lightmap only whitens
/// the base map, and Collision is Flat at a third.
#[test]
fn each_mode_swaps_the_images_it_uploads() {
    let base = Image::level(1, 1, vec![90, 60, 30, 200]).unwrap();
    let page = Image::solid([128, 128, 128, 255]);
    assert_eq!(Lighting::Game.base(&base), base);
    assert_eq!(Lighting::Game.page(&page), Some(page.clone()));
    assert_eq!(Lighting::Flat.base(&base), base);
    assert_eq!(Lighting::Flat.page(&page), None);
    assert_eq!(Lighting::LightmapOnly.base(&base), Image::solid([255; 4]));
    assert_eq!(Lighting::LightmapOnly.page(&page), Some(page.clone()));
    let dim = Lighting::Collision.base(&base);
    assert_eq!(dim.rgba, vec![30, 20, 10, 200], "alpha kept");
    assert_eq!(Lighting::Collision.page(&page), None);
    let chain = Image::from_levels(vec![(2, 2, vec![99; 16]), (1, 1, vec![6, 6, 6, 6])]).unwrap();
    assert_eq!(
        Lighting::Collision.base(&chain).mips,
        vec![vec![2, 2, 2, 6]]
    );
}

/// The renderer's camera built from the editor's has the editor's
/// view-projection, for an orbit and for an exact pose.
#[test]
fn the_render_camera_matches_the_editors() {
    let orbit = Camera {
        target: [3.0, -2.0, 1.0],
        yaw: 0.7,
        pitch: 0.4,
        distance: 25.0,
        ..Camera::default()
    };
    let exact = Camera {
        exact: Some(Exact {
            eye: [10.0, 4.0, 2.0],
            forward: [0.0, 1.0, 0.0],
            up: [0.0, 0.0, 1.0],
            near: 0.1,
            far: 900.0,
        }),
        ..orbit
    };
    for (cam, size) in [(orbit, [640, 480]), (exact, [300, 500])] {
        let r = render_camera(&cam, size);
        assert_eq!(r.position, cam.eye());
        assert_eq!((r.near, r.far), cam.near_far());
        let aspect = size[0] as f32 / size[1] as f32;
        assert!((r.aspect() - aspect).abs() < 1e-6);
        assert!(
            near(&r.view_projection(), &cam.view_proj(aspect)),
            "{:?}\n{:?}",
            r.view_projection(),
            cam.view_proj(aspect)
        );
    }
    let tiny = render_camera(&orbit, [0, 70_000]);
    assert_eq!(tiny.viewport, [0, 0, i16::MAX, 1]);
}

/// The editor's view gives its world passes what a game view's setup
/// uploads for its camera: `0x00012fa0`'s block `c[4..11]` (the basis,
/// the eye at `c[7]`, the viewport mapping) and the fog ramps, so a layer
/// program reading `c[6].x`, `c[7].x` or `c[4].w` passes the mask the
/// layers load with (`GAME_VIEW_GIVEN`), where the camera alone refused
/// it.
#[test]
fn the_editors_view_gives_the_game_view_block() {
    use native_render::program::{CAMERA_GIVEN, game_view_block, ungiven_view_read};
    use shaders::vsh::encode::{Inst, Operand as O, program};
    use shaders::vsh::{MacOp, OutReg};
    let cam = render_camera(
        &Camera {
            target: [3.0, -2.0, 1.0],
            yaw: 0.7,
            pitch: 0.4,
            distance: 25.0,
            ..Camera::default()
        },
        [640, 480],
    );
    let fog = ViewFog::NONE;
    let v = editor_view_inputs(&cam, (640, 480), &fog);
    assert_eq!(v.constants[4..12], game_view_block(&cam)[..]);
    assert_eq!(v.constants[7][..3], cam.position[..]);
    assert_eq!(
        v.constants[..4],
        ViewInputs::from_camera(&cam, (640, 480)).constants[..4]
    );
    assert_eq!(v.constants[12..18], fog.constants(cam.position, cam.forward)[..]);
    let row = |c: u8, mask| {
        Inst::mac(MacOp::Dp4, Some(O::v(0)), Some(O::c(c)), None).to_out(false, OutReg::Pos, mask)
    };
    for (operand, named) in [
        (O::c(6).swz("x"), "c[6].x"),
        (O::c(4).swz("w"), "c[4].w"),
        (O::c(7).swz("x"), "c[7].x"),
    ] {
        let code = program(&[
            row(0, 8),
            row(1, 4),
            row(2, 2),
            row(3, 1),
            Inst::mac(MacOp::Mov, Some(operand), None, None).to_out(false, OutReg::T(0), 0xf),
        ]);
        let why = ungiven_view_read(&code, &CAMERA_GIVEN).expect(named);
        assert!(why.contains(named), "{why}");
        assert_eq!(ungiven_view_read(&code, &GAME_VIEW_GIVEN), None, "{named}");
    }
}

#[test]
fn resized_view_keeps_its_lens_and_addresses_target_1_in_guest_texels() {
    let size = (1280, 720);
    let camera = render_camera(&Camera::default(), size.into());
    let view = editor_view_inputs(&camera, size, &ViewFog::NONE);
    assert_eq!(view.size, size);
    assert_eq!(view.guest_size, (640, 480));
    assert_eq!(view.constants[..4], ViewInputs::from_camera(&camera, size).constants[..4]);
    assert_eq!(
        view.constants[8..12],
        native_render::program::viewport_constants([0, 0, 480, 640]),
    );
}

/// The depth the world pass writes is view depth over the far plane,
/// floored to D24's step.
#[test]
fn the_depth_rule_is_view_depth_over_far() {
    let cam = render_camera(&Camera::default(), [64, 64]);
    let ahead = |d: f32| {
        let mut p = cam.position;
        for k in 0..3 {
            p[k] += cam.forward[k] * d;
        }
        p
    };
    assert!((depth_of(&cam, ahead(cam.far * 0.25)) - 0.25).abs() < 1e-4);
    assert_eq!(depth_of(&cam, ahead(cam.far * 2.0)), 1.0);
    const { assert!(DEPTH_RULE.floor) };
    // Floored to D24's step, as the world's W-buffer depth is: at most
    // one step under the unfloored depth.
    let p = ahead(cam.far * 0.3);
    let (d, exact) = (depth_of(&cam, p), cam.depth_of(p) / cam.far);
    assert!(
        (-1e-7..=1.5 / DEPTH_RULE.full_scale).contains(&(exact - d)),
        "{d:e} {exact:e}"
    );
}

/// A draw with no base map is left out; a lit draw whose page did not
/// decode is kept (it draws a white page) and counted as `pageless`, so
/// a missing page leaves no hole. The stats count what is left.
#[test]
fn draws_without_their_images_are_left_out() {
    let w = world(&[(0, true), (1, true), (2, false), (3, false)]);
    let base: HashMap<u16, Image> = [0u16, 1, 2]
        .into_iter()
        .map(|m| (m, Image::solid([m as u8; 4])))
        .collect();
    let load = NativeLoad::new(TagId(7), w.clone(), base.clone(), HashMap::new());
    let s = load.stats(Lighting::Game);
    assert_eq!(
        (s.draws, s.untextured, s.pageless),
        (3, 1, 2),
        "every draw with a base map, the two lit ones with no page"
    );
    assert!(load.world().draws.iter().all(|d| d.material != 3));
    assert_eq!(load.base_fallback(), None, "a pageless part binds a white page");
    let pages = HashMap::from([(PAGE, Image::solid([128; 4]))]);
    let load = NativeLoad::new(TagId(7), w, base, pages);
    let s = load.stats(Lighting::Game);
    assert_eq!(
        (s.draws, s.untextured, s.pageless, s.materials, s.lightmap_pages),
        (3, 1, 0, 3, 1)
    );
    assert_eq!(s.batches, 3);
    assert!(load.parts_refused().is_empty(), "nothing has drawn yet");
}

fn device() -> Option<(wgpu::Device, wgpu::Queue)> {
    // The process's one headless instance: `cargo test` runs these on
    // threads of one process, and devices of separate instances can compare
    // equal, so the renderer's per-device caches would mix them
    // (`gfx::GfxContext::headless`).
    match gfx::GfxContext::headless() {
        Ok(ctx) => Some((ctx.device, ctx.queue)),
        Err(e) => {
            eprintln!("no wgpu device ({e}); skipping");
            None
        }
    }
}

/// Draw `load` in `lighting` into a 64 by 64 viewport target through the
/// view the viewport's native passes write (`Shading::Gamma`) and read
/// the centre pixel back.
fn centre(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    load: &NativeLoad,
    lighting: Lighting,
    camera: &Camera,
) -> ([u8; 4], CullStats) {
    centre_of(device, queue, &mut NativeWorld::new(device, queue, load, lighting), camera)
}

/// [`centre`] of a world already uploaded (and perhaps repainted).
fn centre_of(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &mut NativeWorld,
    camera: &Camera,
) -> ([u8; 4], CullStats) {
    let _lighting = world.lighting();
    let size = wgpu::Extent3d {
        width: 64,
        height: 64,
        depth_or_array_layers: 1,
    };
    let target = |format, usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let color = target(
        crate::render::UI_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
    );
    let depth = target(
        crate::render::DEPTH_FORMAT,
        wgpu::TextureUsages::RENDER_ATTACHMENT,
    );
    world.render(
        device,
        queue,
        &color.create_view(&Default::default()),
        crate::render::UI_FORMAT,
        &depth.create_view(&Default::default()),
        crate::render::DEPTH_FORMAT,
        [64, 64],
        camera,
        Clear::all([0.0; 3]),
    );
    (read_centre(device, queue, &color), world.cull_stats(device, queue))
}

/// The centre pixel of a 64 by 64 colour texture.
fn read_centre(device: &wgpu::Device, queue: &wgpu::Queue, color: &wgpu::Texture) -> [u8; 4] {
    let size = wgpu::Extent3d {
        width: 64,
        height: 64,
        depth_or_array_layers: 1,
    };
    let row = 256u32;
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * 64),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(64),
            },
        },
        size,
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    let at = (32 * row + 32 * 4) as usize;
    [data[at], data[at + 1], data[at + 2], data[at + 3]]
}

/// An invented lit quad draws through `GpuWorld` into the viewport's
/// own colour and depth formats, seen by the editor's camera, and each
/// Lighting mode changes the picture: Game is the base map times the
/// page, Flat the base map alone, Lightmap only the grey page, and
/// Collision a third of Flat. Skipped without a wgpu adapter.
#[test]
fn an_invented_world_draws_in_each_lighting_mode() {
    let Some((device, queue)) = device() else {
        return;
    };
    let base = HashMap::from([(0u16, Image::solid([200, 60, 20, 255]))]);
    let pages = HashMap::from([(PAGE, Image::solid([128, 128, 128, 255]))]);
    let load = NativeLoad::new(TagId(1), world(&[(0, true)]), base, pages);
    let camera = Camera {
        target: [0.5, 0.5, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 3.0,
        ..Camera::default()
    };
    let mut seen = HashMap::new();
    for l in Lighting::ALL {
        let (px, stats) = centre(&device, &queue, &load, l, &camera);
        assert_eq!((stats.visible, stats.total), (1, 1), "{l:?}");
        seen.insert(l, px);
    }
    let [game, flat, light, dim] = Lighting::ALL.map(|l| seen[&l]);
    assert!(flat[0] > 150 && flat[0] > flat[2], "base map red: {flat:?}");
    assert!(
        game[0] < flat[0] && game[0] > game[2],
        "lit by the page: {game:?}"
    );
    assert!(
        light[0].abs_diff(light[2]) < 4 && light[0] > 60,
        "grey page: {light:?}"
    );
    assert!(
        dim[0] < flat[0] && dim[0] > dim[2],
        "a third of flat: {dim:?}"
    );

    // Facing away, nothing is drawn: the clear colour stays.
    let away = Camera {
        target: [50.0, 50.0, 50.0],
        pitch: -1.3,
        ..camera
    };
    let (px, stats) = centre(&device, &queue, &load, Lighting::Flat, &away);
    assert_eq!(stats.visible, 0);
    assert_eq!(&px[..3], &[0, 0, 0]);
}

/// The invented textured BSP opened as a map, and its raw resources.
fn textured() -> (Map<std::io::Cursor<Vec<u8>>>, ResourceFiles) {
    let bytes = crate::fixture::fixture_with_textured_bsp();
    let mut files = ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    (
        Map::from_reader(std::io::Cursor::new(bytes)).unwrap(),
        files,
    )
}

/// The whole map path: `load_world` reads the invented cluster, the
/// shader names its base map, and both bitmaps decode, the page
/// through the lightmap group's palette.
#[test]
fn the_invented_textured_bsp_loads_with_its_images() {
    use crate::fixture::{TEX_BASE_RGBA, TEX_FLOOR, id};
    let (mut map, mut files) = textured();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    assert_eq!(load.bsp, id(4));
    assert_eq!(load.lightmap_error, None);
    let s = load.stats(Lighting::Game);
    assert_eq!(
        (
            s.draws,
            s.batches,
            s.materials,
            s.lightmap_pages,
            s.untextured,
            s.failed_sections
        ),
        (1, 1, 1, 1, 0, 0)
    );
    let w = load.world();
    assert_eq!(w.draws[0].lightmap, Some(PAGE));
    assert_eq!(w.indices.len(), 6);
    let corners: Vec<[f32; 3]> = w.vertices.iter().map(|v| v.position).collect();
    assert!(
        corners.contains(&[TEX_FLOOR, TEX_FLOOR, 0.0]),
        "{corners:?}"
    );
    let base = &load.base[&0];
    assert_eq!((base.width, base.height), (4, 4));
    assert_eq!(base.rgba[..4], TEX_BASE_RGBA);
    let page = &load.pages[&PAGE];
    assert_eq!(page.rgba[..4], [0x80, 0x80, 0x80, 0xff]);
    assert!(
        NativeLoad::read(&mut map, &mut files, 1).is_err(),
        "no second BSP"
    );
}

/// Step 2: the invented BSP's layers are read and planned for each of
/// the five layers the game draws them in. Its shader has no template,
/// so its one material does not resolve: it is counted by cause, and no
/// layer draws. A world not read from a map has no layers.
#[test]
fn the_invented_bsps_layers_name_what_does_not_draw() {
    let (mut map, mut files) = textured();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let layers = load.layers().expect("read from the map");
    let planned: Vec<u8> = layers.plans().keys().copied().collect();
    assert_eq!(planned, [1, 5, 7, 8, 15, 20], "the transparents too; layer 3 is the game's world, not a plan of the load's");
    for plan in layers.plans().values() {
        assert_eq!(plan.compiled, 0, "{plan:?}");
        assert!(plan.drawn.is_empty() && plan.parts.is_empty(), "{plan:?}");
    }
    assert_eq!(
        layers.unresolved().values().sum::<usize>(),
        1,
        "{:?}",
        layers.unresolved()
    );
    let bare = NativeLoad::new(load.bsp, World::default(), HashMap::new(), HashMap::new());
    assert!(bare.layers().is_none());
}

/// A BSP's base look is its translated pass, or `world.wgsl` with the
/// reason named: here a placement with no model rows for the rigid
/// program to read.
#[test]
fn a_base_look_that_cannot_be_translated_is_named() {
    let base = HashMap::from([(0u16, Image::solid([200; 4]))]);
    let load = NativeLoad::new(TagId(7), world(&[(0, false)]), base.clone(), HashMap::new());
    assert_eq!(load.base_fallback(), None);
    let mut b = WorldBuilder::new();
    b.add_section(
        Owner::Instance(4),
        &quad(0, 0.0, false),
        &Placement::IDENTITY,
        None,
    );
    let load = NativeLoad::new(TagId(7), b.finish(), base, HashMap::new());
    assert_eq!(load.base_fallback(), Some("placement 4 has no model rows"));
}

/// A load built from images has no game world: every mode draws the base
/// look, and what is picked and counted is what it shows (the parts with a
/// base map).
#[test]
fn a_load_with_no_game_world_draws_the_base_look_in_every_mode() {
    let w = world(&[(0, true), (1, false), (2, true)]);
    let base: HashMap<u16, Image> = [0u16, 1]
        .into_iter()
        .map(|m| (m, Image::solid([m as u8; 4])))
        .collect();
    let pages = HashMap::from([(PAGE, Image::solid([128; 4]))]);
    let load = NativeLoad::new(TagId(7), w, base, pages);
    assert!(load.game().is_none());
    for lighting in [Lighting::Game, Lighting::Flat] {
        assert_eq!(load.triangles(lighting).len(), 4, "two quads");
        assert_eq!(load.stats(lighting).draws, 2);
    }
    let keys: Vec<PassKey> = base_parts(&load).into_iter().map(|(_, k)| k).collect();
    assert_eq!(
        keys,
        [PassKey::Base { material: 0, lit: true }, PassKey::Base { material: 1, lit: false }]
    );
}

/// The fixture's P8 image contains index 1. Stage 2 must sample the
/// supplied ARGB entry, and the lightmap stage must keep its own palette.
#[test]
fn the_scene_palette_expands_stage_bitmaps_only_on_stages_zero_through_two() {
    let (mut map, mut files) = textured();
    let mut scene = ScenePalette([0; 256]);
    scene.0[1] = 0x7f12_3456;
    let key = (crate::fixture::id(8), 0);
    let mut images = StageImages::new();
    let mut decoder = ScenePalette::decoder(Some(&scene));
    for stage in [2, 0, 1] {
        assert!(decoder.decode(&mut map, &mut files, &mut images, key.0, key.1, stage, true).unwrap());
        assert_eq!(&images[&decoder.stage_key(key, stage)].rgba[..4], &[0x12, 0x34, 0x56, 0x7f]);
    }
    assert_eq!(images.len(), 1);
    let missing = decoder.decode(&mut map, &mut files, &mut images, key.0, key.1, 3, true).unwrap_err();
    assert!(missing.contains("no palette"), "{missing}");
    let missing = ScenePalette::decoder(None)
        .decode(&mut map, &mut files, &mut StageImages::new(), key.0, key.1, 2, true).unwrap_err();
    assert!(missing.contains("no palette"), "{missing}");
}

/// The fixture's layer 1 compiles and its floor is selected for the accumulation pass.
#[test]
fn layer_1_keeps_the_floor_in_the_offline_plan() {
    let (mut map, mut files) = coloured(1);
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let plan = &load.layers().unwrap().plans()[&1];
    assert_eq!(plan.drawn.iter().copied().collect::<Vec<_>>(), [0], "{plan:?}");
    assert_eq!(plan.parts.len(), 1);
    assert!(plan.refused.is_empty(), "{plan:?}");
}

/// The fixture's green pass writes pixels into target 1 and leaves the
/// base look to draw the floor into the scene.
#[test]
fn layer_1_draws_the_coloured_floor_into_its_own_target() {
    let Some((device, queue)) = device() else { return };
    let (mut map, mut files) = coloured(1);
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let mut world = NativeWorld::new(&device, &queue, &load, Lighting::Game);
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        pitch: 0.9,
        distance: 6.0,
        ..Camera::default()
    };
    let (scene, _, draws) = frame(&device, &queue, &mut world, &camera, [64, 64]);
    assert_eq!(draws, 1, "{:?}", load.parts_refused());
    let target = world.accumulation.as_ref().unwrap();
    let pixels = read_pixels(&device, &queue, &target.texture);
    let green = |p: &&[u8; 4]| p[0] < 5 && p[1] > 250 && p[2] < 5;
    assert!(pixels.iter().filter(green).count() > 200, "target 1 lost the floor");
    assert_eq!(scene.iter().filter(green).count(), 0, "layer 1 leaked into scene colour");
}

/// The same floor first writes its UVs into target 1, then samples those texels
/// in layer 3 with EQUAL against its layer 1 W-depth. The non-retail aspect
/// and size distinguish host texels from the material's guest window coordinates.
#[test]
fn resized_layer_3_samples_the_layer_1_floor_at_its_own_pixels() {
    let Some((device, queue)) = device() else { return };
    let bytes = crate::fixture::fixture_with_accumulation();
    let mut files = ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let layers = load.layers().unwrap();
    let plan = &layers.plans()[&1];
    assert_eq!(plan.parts.len(), 1, "layer 1: {plan:?}");
    // Layer 3 is the game's world (`level_world::GameWorld`).
    let game = load.game().expect("a map's load has the game's world");
    assert_eq!(game.parts.len(), 1, "{:?}", game.refused);
    let consumer = &game.programs[&0];
    assert!(consumer.texaccum_stages()[0]);
    let state = consumer.state.as_ref().expect("the pass's states");
    assert_eq!(state.depth_compare, wgpu::CompareFunction::Equal);
    assert!(!state.depth_write);

    let size = [160, 96];
    let camera = Camera {
        exact: Some(Exact {
            eye: [2.0, -2.0, 6.0],
            forward: [0.0, 4.0, -6.0],
            up: [0.0, 0.0, 1.0],
            near: 0.1,
            far: 100.0,
        }),
        ..Camera::default()
    };
    let mut world = NativeWorld::new(&device, &queue, &load, Lighting::Game);
    let (scene, _, draws) = frame(&device, &queue, &mut world, &camera, size);
    assert_eq!(draws, 1, "{:?}", load.parts_refused());
    let target = read_pixels(&device, &queue, &world.accumulation.as_ref().unwrap().texture);
    assert_eq!(target[0], [0, 0, 0, 0], "outside the floor on target 1");
    assert_eq!(scene[0], [0, 0, 0, 255], "outside the floor on the scene");
    for ([x, y], want) in [([1.0, 3.0], [64u8, 191]), ([3.0, 1.0], [191, 64])] {
        let [u, v] = camera.project([x, y, 0.0], size[0] as f32 / size[1] as f32).unwrap();
        let col = (u * size[0] as f32) as usize;
        let row = (v * size[1] as f32) as usize;
        let i = row * size[0] as usize + col;
        assert!((0..2).all(|c| target[i][c].abs_diff(want[c]) <= 12),
            "target 1 at ({col}, {row}): {:?}, expected RG {want:?}", target[i]);
        assert!((0..4).all(|c| scene[i][c].abs_diff(target[i][c]) <= 4),
            "layer 3 at ({col}, {row}): {:?}, target 1 {:?}", scene[i], target[i]);
    }
}

/// The attachment retains both values written by the section prologue.
#[test]
fn the_viewport_stores_layer_1_section_marks() {
    use native_render::{gpu::PassStencil, object_state::structure_stencil};
    for reference in [0, 0xff] {
        let stencil = PassStencil::from_device(&structure_stencil(reference), crate::render::DEPTH_FORMAT);
        assert_eq!(stencil.state.front.pass_op, wgpu::StencilOperation::Replace);
        assert_eq!(stencil.state.write_mask, 0xff);
        assert_eq!(stencil.reference, u32::from(reference));
    }
}

/// The layers draw in the game's order around the base look: 1 before
/// it, then 5, 8 and 20, then 7, then the transparents (layer 15) last;
/// every layer the editor plans is drawn once, and it plans every layer
/// the game's stage plans and the transparents.
#[test]
fn the_layers_draw_in_the_games_order() {
    assert_eq!(LAYERS_BEFORE, [1]);
    assert_eq!(LAYERS_AFTER, [5, 8, 20, 7, layers_load::TRANSPARENT_LAYER]);
    let mut all: Vec<u8> = LAYERS_BEFORE.iter().chain(&LAYERS_AFTER).copied().collect();
    all.sort_unstable();
    let mut planned = PLANNED_LAYERS.to_vec();
    planned.sort_unstable();
    assert_eq!(all, planned, "each planned layer drawn once");
    let mut game: Vec<u8> = native_render::layer_pass::LAYERS
        .into_iter()
        .chain([layers_load::TRANSPARENT_LAYER])
        .collect();
    game.sort_unstable();
    assert_eq!(planned, game);
    assert!(!planned.contains(&BASE_LAYER), "layer 3 draws in the base look's set");
}

/// The transparents draw back to front: farthest centre first, a part
/// with no centre before every other, ties in the set's order.
#[test]
fn transparents_draw_back_to_front() {
    let k = |n: u32| (Owner::Cluster(n), 0u8);
    let centres = HashMap::from([
        (k(0), [1.0, 0.0, 0.0]),
        (k(1), [5.0, 0.0, 0.0]),
        (k(2), [3.0, 0.0, 0.0]),
        (k(3), [-3.0, 0.0, 0.0]),
    ]);
    let selected = [k(0), k(1), k(2), k(3), k(4)];
    assert_eq!(
        back_to_front(&selected, &centres, [0.0; 3]),
        [k(4), k(1), k(2), k(3), k(0)]
    );
    assert_eq!(
        back_to_front(&selected, &centres, [5.0, 0.0, 0.0]),
        [k(4), k(3), k(0), k(2), k(1)]
    );
}

/// A plan's parts that the uploaded set does not bind are named by layer
/// and material, with how many.
#[test]
fn unbound_layer_parts_are_named() {
    let part = |n: u32, m: u16| ((Owner::Cluster(n), 0u8), (0, 6, None, m));
    let plan = StaticLayer {
        parts: vec![part(0, 4), part(1, 4), part(2, 7)],
        ..Default::default()
    };
    let refused = unbound_parts(15, &plan, &[(Owner::Cluster(2), 0)]);
    assert_eq!(
        refused,
        BTreeMap::from([(
            "layer 15: material 4: its images, page or rigid program did not bind".to_owned(),
            2
        )])
    );
    assert!(unbound_parts(15, &plan, &[(Owner::Cluster(0), 0), (Owner::Cluster(1), 0), (Owner::Cluster(2), 0)]).is_empty());
}

/// The invented layered BSP ([`crate::fixture::fixture_with_layered_bsp`])
/// opened as a map, and its raw resources.
fn layered() -> (Map<std::io::Cursor<Vec<u8>>>, ResourceFiles) {
    let bytes = crate::fixture::fixture_with_layered_bsp();
    let mut files = ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    (
        Map::from_reader(std::io::Cursor::new(bytes)).unwrap(),
        files,
    )
}

/// The layered floor's material resolves, its layer-5 pass compiles
/// with the editor's view constants, and the game-free plan draws it on
/// the floor's one part; no other layer has a pass of it.
#[test]
fn the_layered_floor_plans_its_pass() {
    use crate::fixture::LAYERED_LAYER;
    let (mut map, mut files) = layered();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    assert_eq!(
        load.stats(Lighting::Game).draws,
        1,
        "the base look is the textured map's"
    );
    let layers = load.layers().expect("read from the map");
    assert!(layers.unresolved().is_empty(), "{layers:?}");
    for (&layer, plan) in layers.plans() {
        if layer == LAYERED_LAYER {
            assert_eq!(plan.compiled, 1, "{layers:?}");
            assert!(plan.refused.is_empty(), "{layers:?}");
            assert_eq!(plan.drawn.iter().copied().collect::<Vec<_>>(), [0]);
            assert_eq!(plan.parts.len(), 1, "{layers:?}");
        } else {
            assert_eq!(plan.compiled, 0, "layer {layer}: {layers:?}");
            assert!(plan.drawn.is_empty(), "layer {layer}");
        }
    }
}

/// Draw the uploaded world into a viewport target cleared to
/// black. Read the colour and D24 depth words and count layer 1 draws.
fn frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    world: &mut NativeWorld,
    camera: &Camera,
    [width, height]: [u32; 2],
) -> (Vec<[u8; 4]>, Vec<u32>, usize) {
    let size = wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    };
    let target = |format, extra_usage| {
        device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | extra_usage,
            view_formats: &[],
        })
    };
    let color = target(crate::render::UI_FORMAT, wgpu::TextureUsages::COPY_SRC);
    let depth = target(crate::render::DEPTH_FORMAT, wgpu::TextureUsages::TEXTURE_BINDING);
    let draws = world.render(
        device,
        queue,
        &color.create_view(&Default::default()),
        crate::render::UI_FORMAT,
        &depth.create_view(&Default::default()),
        crate::render::DEPTH_FORMAT,
        [width, height],
        camera,
        Clear::all([0.0; 3]),
    );
    let mut enc = device.create_command_encoder(&Default::default());
    let words = gfx::depth_bits::DepthBits::output(device, (width, height));
    gfx::depth_bits::DepthBits::on_device(device).convert_region(device, queue, &mut enc, &depth, &words);
    queue.submit([enc.finish()]);
    let depths = read_pixels(device, queue, &words)
        .into_iter()
        .map(|[r, g, b, _]| u32::from_be_bytes([0, r, g, b]))
        .collect();
    (read_pixels(device, queue, &color), depths, draws)
}

/// The layered floor's layer-5 pass draws over the base look on the GPU:
/// in Game every pixel of the floor the base look draws (Flat: the base
/// map, no layers) is the pass's colour, so the pass passed its
/// less-or-equal depth test against the base look's depth there, and
/// the depth it wrote is the base look's, bit for bit: the base look and
/// the pass share one position (`base_look::world_position`) and the
/// translated depth, so the layer does not flicker against it. The floor
/// is seen at a slant, so its depth varies across the view. Off the
/// floor nothing draws. Skipped without a wgpu adapter.
#[test]
fn the_layered_floor_draws_its_pass_over_the_base_look() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = layered();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.3,
        pitch: 0.9,
        distance: 6.0,
        ..Camera::default()
    };
    let draw = |lighting| {
        let mut world = NativeWorld::new(&device, &queue, &load, lighting);
        frame(&device, &queue, &mut world, &camera, [64, 64])
    };
    let (flat, flat_depth, _) = draw(Lighting::Flat);
    let (game, game_depth, _) = draw(Lighting::Game);
    let floor: Vec<usize> = (0..flat.len())
        .filter(|&i| flat[i][..3] != [0, 0, 0])
        .collect();
    assert!(
        floor.len() > 200,
        "the floor fills the view: {}",
        floor.len()
    );
    let green = |p: [u8; 4]| p[1] > 250 && p[0] < 5 && p[2] < 5;
    let lost: Vec<usize> = floor.iter().copied().filter(|&i| !green(game[i])).collect();
    assert!(
        lost.is_empty(),
        "the pass lost the depth test on {} of {} floor pixels, e.g. pixel {} {:?}, base look depth {:#08x}",
        lost.len(),
        floor.len(),
        lost[0],
        game[lost[0]],
        flat_depth[lost[0]],
    );
    let differ: Vec<usize> = floor
        .iter()
        .copied()
        .filter(|&i| game_depth[i] != flat_depth[i])
        .collect();
    assert!(
        differ.is_empty(),
        "the pass's depth differs from the base look's on {} floor pixels, e.g. pixel {}: {:#08x} over {:#08x}",
        differ.len(),
        differ[0],
        game_depth[differ[0]],
        flat_depth[differ[0]],
    );
    for i in (0..flat.len()).filter(|i| !floor.contains(i)) {
        assert_eq!(game[i][..3], [0, 0, 0], "off the floor, pixel {i}");
    }
}

/// The invented map draws through `GpuWorld` into the viewport's
/// formats: the floor under the camera is the base map's red, darker
/// with its lightmap page than in Flat. Skipped without a wgpu adapter.
#[test]
fn the_invented_map_draws_through_the_native_world() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 6.0,
        ..Camera::default()
    };
    let (game, stats) = centre(&device, &queue, &load, Lighting::Game, &camera);
    assert_eq!((stats.visible, stats.total), (1, 1));
    let (flat, _) = centre(&device, &queue, &load, Lighting::Flat, &camera);
    assert!(
        flat[0] > flat[1] && flat[1] > flat[2],
        "the base map: {flat:?}"
    );
    assert!(
        game[0] < flat[0] && game[0] > game[2],
        "lit by the page: {game:?}"
    );
}

/// Step 1: the viewport draws the level through its native worlds, in
/// the Lighting mode it is set to, and without them draws nothing of the
/// level (this map has no scene and no grey world uploaded). Skipped
/// without a wgpu adapter.
#[test]
fn the_viewport_draws_the_level_through_the_native_world() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let (loads, errors) = read_all(&mut map, &mut files);
    assert!(errors.is_empty(), "{errors:?}");
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 6.0,
        ..Camera::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    let draw = |vp: &mut crate::render::Viewport| {
        vp.render(&device, &queue, &camera, [64, 64]);
        read_centre(&device, &queue, vp.color_texture().unwrap())
    };
    let empty = draw(&mut vp);
    vp.set_native(&device, &queue, &loads);
    assert!(vp.has_native());
    let game = draw(&mut vp);
    assert!(game[0] > game[2] && game != empty, "the floor: {game:?}");
    vp.set_lighting(&device, &queue, &loads, Lighting::LightmapOnly);
    assert_eq!(vp.lighting(), Lighting::LightmapOnly);
    let light = draw(&mut vp);
    assert!(light[0].abs_diff(light[2]) < 4, "grey page: {light:?}");
    let mut hidden = crate::layers::Layers::default();
    hidden.set(crate::layers::LayerId::Structure, false);
    vp.set_layers(&hidden);
    assert_eq!(draw(&mut vp), empty, "the Structure layer hides it");
    vp.set_layers(&crate::layers::Layers::default());
    vp.set_native(&device, &queue, &[]);
    assert!(!vp.has_native());
    assert_eq!(draw(&mut vp), empty);
}

/// Layer 15 can carry both blended and alpha-tested replacement passes.
#[test]
fn hiding_native_transparency_keeps_cutouts() {
    use gfx::state::{BlendFactor, CompareFunc, CullMode, RenderStateType as R};
    let Some((device, queue)) = device() else { return };
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0], yaw: 0.0, pitch: 1.3, distance: 6.0,
        ..Camera::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    let mut pixels = |blended: bool, reference: u32| {
        let bytes = crate::fixture::fixture_with_floor_pass(layers_load::TRANSPARENT_LAYER, &[
            (R::CullMode, CullMode::None.xbox_value()),
            (R::ZWriteEnable, u32::from(!blended)),
            (R::AlphaBlendEnable, u32::from(blended)),
            (R::SrcBlend, BlendFactor::One.xbox_value()),
            (R::DestBlend, BlendFactor::One.xbox_value()),
            (R::AlphaTestEnable, 1),
            (R::AlphaFunc, CompareFunc::Greater.xbox_value()),
            (R::AlphaRef, reference),
        ]);
        let mut files = ResourceFiles::new();
        files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
        let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
        let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
        assert_eq!(load.layers().unwrap().plans()[&layers_load::TRANSPARENT_LAYER].parts.len(), 1);
        vp.set_native(&device, &queue, &[load]);
        [true, false, true].map(|show| {
            let mut layers = crate::layers::Layers::default();
            layers.transparent_geometry = show;
            vp.set_layers(&layers);
            vp.render(&device, &queue, &camera, [64, 64]);
            read_centre(&device, &queue, vp.color_texture().unwrap())
        })
    };
    let [on, floor, restored] = pixels(true, 0);
    assert!(on[1] > floor[1], "the added green pass: {on:?} over {floor:?}");
    assert_eq!(on, restored);
    let mask = pixels(false, 0);
    assert_eq!(mask, [mask[0]; 3]);
    assert!(mask[0][1] > floor[1], "the passing cutout: {mask:?}");
    assert_eq!(pixels(false, 255), [floor; 3], "the rejected cutout reveals the floor");
}

/// The viewport keeps the native world's colours as the game writes
/// them: the base look is the game's `t0 · t3` in gamma space on the
/// stored bytes, so in Flat (white for the page) the floor is the base
/// map's bytes exactly. Drawn through the target's sRGB view they were
/// encoded a second time and came out pale (200, 60, 20 as about 229,
/// 133, 79). Skipped without a wgpu adapter.
#[test]
fn the_viewport_keeps_the_native_worlds_colours_as_stored() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let (loads, errors) = read_all(&mut map, &mut files);
    assert!(errors.is_empty(), "{errors:?}");
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 6.0,
        ..Camera::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    vp.set_native(&device, &queue, &loads);
    vp.set_lighting(&device, &queue, &loads, Lighting::Flat);
    vp.render(&device, &queue, &camera, [64, 64]);
    let px = read_centre(&device, &queue, vp.color_texture().unwrap());
    let want = crate::fixture::TEX_BASE_RGBA;
    assert!(
        (0..3).all(|c| px[c].abs_diff(want[c]) <= 3),
        "the floor {px:?}, the base map {want:?}"
    );
}

/// The native target keeps material alpha for later passes. The UI and PNG
/// read the completed viewport as an opaque picture.
#[test]
fn the_viewport_presents_rgb_from_a_zero_alpha_native_pass() {
    let Some((device, queue)) = device() else { return };
    let (mut map, mut files) = layered();
    let mut load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let layers = Arc::get_mut(load.layers.as_mut().unwrap()).unwrap();
    let data = layers.view.layers.get_mut(&crate::fixture::LAYERED_LAYER).unwrap();
    // The test floor outputs final C0 directly. Give it the zero alpha
    // of Ascension's lightmap_env implementation.
    data.programs.get_mut(&0).unwrap()[0].program.pixel.c0[8] = [0.0, 1.0, 0.0, 0.0];
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0], yaw: 0.3, pitch: 0.9, distance: 6.0,
        ..Camera::default()
    };
    let (raw, _) = centre(&device, &queue, &load, Lighting::Game, &camera);
    assert_eq!(raw, [0, 255, 0, 0]);
    let mut vp = crate::render::Viewport::new(&device);
    vp.set_native(&device, &queue, &[load]);
    vp.render(&device, &queue, &camera, [64, 64]);
    assert_eq!(read_centre(&device, &queue, vp.color_texture().unwrap()), [0, 255, 0, 255]);
}

/// The view a level opens on (`Camera::frame_play`) fills the picture
/// with the level: on the fixture's flat floor (the worst case: no height
/// to fill the picture with) under 65 % of the pixels are the background,
/// and the floor covers a fifth more than what **Frame all**'s yaw 45, 35 degrees
/// down at 0.92 covers. Skipped without a wgpu adapter.
#[test]
fn the_opening_view_fills_the_picture_with_the_level() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let (loads, errors) = read_all(&mut map, &mut files);
    assert!(errors.is_empty(), "{errors:?}");
    let mut floor = crate::geometry::Bounds::EMPTY;
    floor.add([0.0; 3]);
    floor.add([crate::fixture::TEX_FLOOR, crate::fixture::TEX_FLOOR, 0.0]);
    let mut vp = crate::render::Viewport::new(&device);
    let draw = |vp: &mut crate::render::Viewport, camera: &Camera| {
        vp.render(&device, &queue, camera, [64, 64]);
        read_pixels(&device, &queue, vp.color_texture().unwrap())
    };
    let opening = Camera::frame_play(&floor, 1.0);
    let all = Camera::fit_view(&floor, 1.0, std::f32::consts::FRAC_PI_4, 35f32.to_radians(), [0.92; 2]);
    let empty = draw(&mut vp, &opening);
    vp.set_native(&device, &queue, &loads);
    let covered = |px: &[[u8; 4]]| {
        px.iter()
            .zip(&empty)
            .filter(|(a, b)| (0..3).any(|c| a[c].abs_diff(b[c]) > 2))
            .count() as f32
            / px.len() as f32
    };
    let new = covered(&draw(&mut vp, &opening));
    let old = covered(&draw(&mut vp, &all));
    eprintln!("floor covers {:.0} % opening, {:.0} % framed all", new * 100.0, old * 100.0);
    assert!(1.0 - new < 0.65, "background {:.0} %", (1.0 - new) * 100.0);
    // A flat floor at 25 degrees down is width-bound, its side corners
    // past the edges (about 42 % vs 29 % by projecting the corners); a
    // level with height fills more.
    assert!(new > old * 1.2, "opening {new}, Frame all {old}");
}

/// The game's screen fog over the native world: a sky with `fog_a`
/// alone (dense, opaque at 40 units) makes the view's block mode 1 and
/// the weather plate's fan (`scene_extract::fog_screen`), which the
/// viewport draws over the floor 30 units away, after it. The floor moves
/// toward the fog's blue; with the Fog layer hidden, or no retail image,
/// nothing is drawn. Skipped without a wgpu adapter.
#[test]
fn the_screen_fog_hazes_the_distant_floor() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let (loads, errors) = read_all(&mut map, &mut files);
    assert!(errors.is_empty(), "{errors:?}");
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 30.0,
        ..Camera::default()
    };
    let fog = crate::scene::Fog { color: [0.2, 0.4, 0.9], density: 0.8, start: 0.0, opaque: 40.0 };
    let scene = crate::scene::Scene {
        atmosphere: crate::scene::Atmosphere {
            sky: Some("fixture sky".into()),
            sky_fog: [Some(fog), None],
            ..Default::default()
        },
        ..Default::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    vp.set_scene(&device, &queue, &scene);
    vp.set_native(&device, &queue, &loads);
    vp.set_lighting(&device, &queue, &loads, Lighting::Flat);
    let draw = |vp: &mut crate::render::Viewport| {
        vp.render(&device, &queue, &camera, [64, 64]);
        read_centre(&device, &queue, vp.color_texture().unwrap())
    };
    let clear = draw(&mut vp);
    assert_eq!(vp.screen_fog_drawn(), Some("no image"));
    vp.set_fog_image(Some(Arc::new(scene_extract::fog_screen::fixture::image())));
    let fogged = draw(&mut vp);
    assert_eq!(vp.screen_fog_drawn(), Some("plate"));
    assert!(fogged[2] > clear[2] + 20 && fogged[0] < clear[0], "toward the fog's blue: {clear:?} to {fogged:?}");
    let mut hidden = crate::layers::Layers::default();
    hidden.set(crate::layers::LayerId::Fog, false);
    vp.set_layers(&hidden);
    let off = draw(&mut vp);
    assert_eq!(vp.screen_fog_drawn(), Some("off"));
    assert!(off[2] < fogged[2], "the Fog layer hides it: {off:?}");
}

/// Step 2: the viewport's own passes write the native depth rule, so a
/// placement glyph above the native floor is drawn over it and one under
/// it is hidden by it. Skipped without a wgpu adapter.
#[test]
fn glyphs_test_depth_against_the_native_floor() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let (loads, _) = read_all(&mut map, &mut files);
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 6.0,
        ..Camera::default()
    };
    let mut vp = crate::render::Viewport::new(&device);
    vp.set_native(&device, &queue, &loads);
    let draw = |vp: &mut crate::render::Viewport, z: Option<f32>| {
        let markers: Vec<_> = z
            .map(|z| crate::geometry::Marker {
                block: crate::layout::BlockKind::Weapons,
                index: 0,
                position: [half, half, z],
                axes: crate::geometry::rotation([0.0; 3]),
                scale: 1.0,
                object: None,
            })
            .into_iter()
            .collect();
        vp.set_markers(&device, &crate::render::marker_vertices(&markers, &[]));
        vp.render(&device, &queue, &camera, [64, 64]);
        read_centre(&device, &queue, vp.color_texture().unwrap())
    };
    let floor = draw(&mut vp, None);
    let above = draw(&mut vp, Some(0.5));
    let below = draw(&mut vp, Some(-2.0));
    assert_ne!(above, floor, "the glyph over the floor is drawn");
    assert_eq!(below, floor, "the floor hides the glyph under it");
}

/// Step 5: picking against the native world's triangles meets the floor
/// where picking against the editor's own world triangles does, for rays
/// over it, beside it and from below; and the session opened on the map
/// picks the same placement with the native world loaded.
#[test]
fn picking_the_native_world_matches_the_editors_world() {
    use crate::geometry::{Ray, surface};
    let bytes = crate::fixture::fixture_with_textured_bsp();
    let dir = std::env::temp_dir().join(format!("native-pick-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("textured.map");
    std::fs::write(&path, &bytes).unwrap();
    let mut ed = crate::Session::new();
    ed.open(crate::save::MapSource::file(&path)).unwrap();
    let native = ed.native_world().expect("a map is open");
    assert_eq!(native.len(), 1, "{:?}", ed.native_errors());
    let ours = ed.world().0.to_vec();
    assert!(!ours.is_empty(), "the editor reads the floor too");
    let theirs = native[0].triangles(Lighting::Game);
    assert_eq!(theirs.len(), 2);
    let f = crate::fixture::TEX_FLOOR;
    for (origin, dir) in [
        ([f / 2.0, f / 2.0, 10.0], [0.0, 0.0, -1.0]),
        ([0.3, 3.1, 5.0], [0.1, -0.2, -1.0]),
        ([f + 1.0, f / 2.0, 10.0], [0.0, 0.0, -1.0]),
        ([1.0, 1.0, -10.0], [0.0, 0.0, 1.0]),
    ] {
        let ray = Ray { origin, dir };
        let (a, b) = (surface(&ours, &ray), surface(&theirs, &ray));
        match (a, b) {
            (Some(a), Some(b)) => {
                assert!((0..3).all(|k| (a[k] - b[k]).abs() < 1e-4), "{a:?} {b:?}")
            }
            (None, None) => {}
            other => panic!("{origin:?}: {other:?}"),
        }
    }
    let marker = ed.markers()[0];
    let ray = Ray {
        origin: [
            marker.position[0],
            marker.position[1],
            marker.position[2] + 20.0,
        ],
        dir: [0.0, 0.0, -1.0],
    };
    assert_eq!(
        crate::geometry::pick(ed.markers(), &ray),
        Some((marker.block, marker.index))
    );
    let _ = std::fs::remove_dir_all(&dir);
}

fn close(a: [f32; 3], b: [f32; 3]) -> bool {
    (0..3).all(|k| (a[k] - b[k]).abs() < 1e-4)
}

fn turned(scale: f32, ypr: [f32; 3], position: [f32; 3]) -> NodeMatrix {
    let [forward, left, up] = crate::geometry::rotation(ypr);
    NodeMatrix {
        scale,
        forward,
        left,
        up,
        position,
    }
}

/// Step 4: a node matrix's inverse undoes it, on either side.
#[test]
fn inverting_a_node_matrix_undoes_it() {
    let m = turned(2.5, [0.7, 0.3, -0.2], [3.0, -4.0, 1.5]);
    let back = invert(&m);
    for p in [[0.0; 3], [1.0, 2.0, 3.0], [-5.0, 0.25, 9.0]] {
        assert!(close(back.point(m.point(p)), p), "{p:?}");
        assert!(close(m.compose(&back).point(p), p), "{p:?}");
    }
}

/// An invented two-node model: a unit quad at height `z` bound to node 1,
/// whose inverse rest frame is not the identity, drawing material 0.
fn quad_model(z: f32) -> Model {
    let positions = vec![
        [-1.0, -1.0, z],
        [1.0, -1.0, z],
        [1.0, 1.0, z],
        [-1.0, 1.0, z],
    ];
    Model::build(&native_render::model::ModelInput {
        inverse_binds: vec![
            NodeMatrix::IDENTITY,
            turned(1.0, [0.4, 0.0, 0.0], [0.5, -0.25, 0.0]),
        ],
        sections: vec![native_render::model::ModelSectionInput {
            uvs: vec![[0.5, 0.5]; positions.len()],
            normals: vec![[0.0, 0.0, 1.0]; positions.len()],
            node_indices: vec![[1, 0, 0, 0]; positions.len()],
            node_weights: vec![[1.0, 0.0, 0.0, 0.0]; positions.len()],
            positions,
            node_map: Vec::new(),
            parts: vec![native_render::model::ModelPartInput {
                material: 0,
                transparent: false,
                triangles: vec![[0, 1, 2], [0, 2, 3]],
            }],
        }],
    })
}

fn placed_at(position: [f32; 3], object: Option<TagId>) -> Marker {
    Marker {
        block: crate::layout::BlockKind::Scenery,
        index: 0,
        position,
        axes: crate::geometry::rotation([0.9, 0.1, 0.0]),
        scale: 1.5,
        object,
    }
}

/// Step 4: in the rest pose every vertex lands where the scene puts the
/// placement's model-space point, and the placed sphere holds them all.
#[test]
fn the_rest_pose_places_vertices_as_the_scene_does() {
    let model = quad_model(0.5);
    let marker = placed_at([10.0, -3.0, 2.0], None);
    let placement = placement_matrix(&marker);
    let nodes = rest_nodes(&model, &placement);
    assert_eq!(nodes.len(), model.inverse_binds.len());
    let (centre, radius) = placed_sphere(&model, &placement);
    assert!(!model.vertices.is_empty());
    for v in &model.vertices {
        let at = model.skin(v, &nodes);
        let want = crate::scene::model_to_world(&marker, v.position);
        assert!(close(at, want), "{at:?} {want:?}");
        let d: f32 = (0..3)
            .map(|k| (at[k] - centre[k]).powi(2))
            .sum::<f32>()
            .sqrt();
        assert!(d <= radius + 1e-4, "{d} > {radius}");
    }
}

/// Models made for tests are found by their object tag; a model with no
/// inverse rest frames is placed by the placement alone.
#[test]
fn native_models_are_found_by_object_tag() {
    let tag = TagId(0x1234_0005);
    let models = NativeModels::from_models([(tag, quad_model(0.0), HashMap::new())]);
    assert_eq!(models.len(), 1);
    assert_eq!(models.of(tag).map(|m| m.object), Some(tag));
    assert!(models.of(TagId(7)).is_none());
    let bare = Model::default();
    let placement = placement_matrix(&placed_at([1.0, 2.0, 3.0], None));
    assert_eq!(rest_nodes(&bare, &placement), vec![placement]);
    assert_eq!(placed_sphere(&bare, &placement), ([1.0, 2.0, 3.0], 0.0));
}

/// Step 4: a placed model draws through the native renderer over the
/// native floor in its base map's colour; the Objects layer hides it, the
/// floor hides one placed under it, and a placement whose tag has no
/// model draws nothing. Skipped without a wgpu adapter.
#[test]
fn the_viewport_draws_placed_models_through_the_native_renderer() {
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let (loads, _) = read_all(&mut map, &mut files);
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera {
        target: [half, half, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 6.0,
        ..Camera::default()
    };
    let tag = TagId(0x1234_0005);
    let green = HashMap::from([(0u16, Image::solid([20, 220, 40, 255]))]);
    let models = std::sync::Arc::new(NativeModels::from_models([(tag, quad_model(0.5), green)]));
    let scene = crate::scene::Scene::default();
    let mut vp = crate::render::Viewport::new(&device);
    vp.set_native(&device, &queue, &loads);
    vp.set_native_models(&device, &queue, models);
    // No glyphs: the centre pixel is the model's or the floor's.
    let mut shown = crate::layers::Layers::default();
    shown.set(crate::layers::LayerId::Markers, false);
    vp.set_layers(&shown);
    let draw = |vp: &mut crate::render::Viewport, marker: Option<Marker>| {
        let markers: Vec<Marker> = marker.into_iter().collect();
        vp.set_placements(&device, &scene, &markers, &[]);
        vp.render(&device, &queue, &camera, [64, 64]);
        read_centre(&device, &queue, vp.color_texture().unwrap())
    };
    let upright = |z: f32, object| Marker {
        axes: crate::geometry::rotation([0.0; 3]),
        scale: 1.0,
        ..placed_at([half, half, z], object)
    };
    let floor = draw(&mut vp, None);
    let object = draw(&mut vp, Some(upright(0.0, Some(tag))));
    assert_eq!(vp.native_object_count(), 1);
    assert_eq!(vp.native_selected_count(), 0);
    assert!(
        object[1] > object[0] && object[1] > object[2],
        "the model's base colour: {object:?} over {floor:?}"
    );
    // Selected, it mixes towards the selection orange as the scene's
    // models do: redder and less blue than the green model.
    let selected = upright(0.0, Some(tag));
    vp.set_placements(
        &device,
        &scene,
        &[selected],
        &[(selected.block, selected.index)],
    );
    assert_eq!(vp.native_selected_count(), 1);
    vp.render(&device, &queue, &camera, [64, 64]);
    let tinted = read_centre(&device, &queue, vp.color_texture().unwrap());
    assert!(
        tinted[0] > object[0] + 40 && tinted[2] >= object[2],
        "selected: {tinted:?}, unselected: {object:?}"
    );
    let mut hidden = shown.clone();
    hidden.set(crate::layers::LayerId::Objects, false);
    vp.set_layers(&hidden);
    assert_eq!(draw(&mut vp, Some(upright(0.0, Some(tag)))), floor);
    vp.set_layers(&shown);
    assert_eq!(
        draw(&mut vp, Some(upright(-3.0, Some(tag)))),
        floor,
        "under the floor"
    );
    assert_eq!(draw(&mut vp, Some(upright(0.0, Some(TagId(9))))), floor);
    assert_eq!(vp.native_object_count(), 0);
    // A Lighting change uploads the models again and keeps them placed.
    draw(&mut vp, Some(upright(0.0, Some(tag))));
    vp.set_lighting(&device, &queue, &loads, Lighting::Flat);
    assert_eq!(vp.native_object_count(), 1);
}

/// The session reads a native model for, or names why it could not, every
/// object tag the map places.
#[test]
fn the_session_reads_the_placed_objects_models() {
    let bytes = crate::fixture::fixture_with_textured_bsp();
    let dir = std::env::temp_dir().join(format!("native-models-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("textured.map");
    std::fs::write(&path, &bytes).unwrap();
    let mut ed = crate::Session::new();
    ed.open(crate::save::MapSource::file(&path)).unwrap();
    let models = ed.native_models().expect("a map is open").clone();
    for object in ed.markers().iter().filter_map(|m| m.object) {
        let refused = models.errors.iter().any(|(t, _)| *t == object);
        assert!(models.of(object).is_some() || refused, "{object:?}");
    }
    std::fs::remove_dir_all(&dir).ok();
}

/// The native selection highlight is the scene's: the same mix amount as
/// a selected scene instance's tint alpha.
#[test]
fn the_selection_highlight_matches_the_scenes_tint() {
    let marker = placed_at([0.0; 3], None);
    let tint = crate::render::Instance::of(&marker, true).tint;
    let alpha = f32::from(SELECTED_HIGHLIGHT[3]) / 255.0;
    assert!((alpha - tint[3]).abs() < 1.0 / 255.0, "{alpha} {}", tint[3]);
    assert_eq!(crate::render::Instance::of(&marker, false).tint[3], 0.0);
    let orange = [1.0, 0.78, 0.25];
    for k in 0..3 {
        let c = f32::from(SELECTED_HIGHLIGHT[k]) / 255.0;
        assert!((c - orange[k]).abs() < 1.0 / 255.0, "{k}: {c}");
    }
}

/// An item reference set after the map opened to a tag nothing placed at
/// open has its native model read at once, as gap 4 reads its collision:
/// the session hands out a new set holding it (here the fixture's spare
/// item collection, which has no entry and so no render model: it is
/// refused and named), and undoing keeps what was read.
#[test]
fn an_item_reference_set_after_open_has_its_model_read() {
    use crate::fixture::id;
    let bytes = crate::fixture::fixture_with_textured_bsp();
    let dir = std::env::temp_dir().join(format!("native-late-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("textured.map");
    std::fs::write(&path, &bytes).unwrap();
    let mut ed = crate::Session::new();
    ed.open(crate::save::MapSource::file(&path)).unwrap();
    assert!(
        !ed.native_world().unwrap().is_empty(),
        "{:?}",
        ed.native_errors()
    );
    // The spare item collection: nothing places it at open.
    let late = id(9);
    let before = ed.native_models().unwrap().clone();
    assert!(
        !before.has_read(TagId::NULL),
        "the tag metadata read: {:?}",
        before.errors
    );
    assert!(!before.has_read(late));
    ed.apply(crate::Command::set(
        crate::BlockKind::NetgameEquipment,
        0,
        "item",
        crate::Value::Tag(crate::TagRef {
            group: map::FourCC(*b"itmc"),
            id: late,
        }),
    ))
    .unwrap();
    let after = ed.native_models().unwrap().clone();
    assert!(!std::sync::Arc::ptr_eq(&before, &after), "a new set");
    assert!(after.has_read(late));
    assert!(
        after.errors.iter().any(|(t, _)| *t == late),
        "{:?}",
        after.errors
    );
    assert!(!before.has_read(late), "the old set is left as it was");
    assert!(ed.undo());
    assert!(ed.native_models().unwrap().has_read(late));
    std::fs::remove_dir_all(&dir).ok();
}

// ---- posed models (M1) --------------------------------------------------------

/// A pose that turns node 1 a quarter about z at frame 1 of 2, over a
/// two-node skeleton whose child sits at x = 1: `posed_nodes` composes the
/// turn into the child's world matrix and leaves the rest pose elsewhere.
#[test]
fn posed_nodes_compose_the_animation_over_the_defaults() {
    use tags::anim_sample::{NodeTransform, Pose};
    let skeleton = [
        SkeletonNode {
            parent: -1,
            translation: [0.0; 3],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
        },
        SkeletonNode {
            parent: 0,
            translation: [1.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0, 1.0],
            scale: 1.0,
        },
    ];
    let mut pose = Pose {
        nodes: vec![NodeTransform::default(), NodeTransform::default()],
    };
    pose.nodes[1].rotation = [
        0.0,
        0.0,
        std::f32::consts::FRAC_1_SQRT_2,
        std::f32::consts::FRAC_1_SQRT_2,
    ];
    pose.nodes[1].has_rotation = true;
    let nodes = posed_nodes(&skeleton, &pose, &NodeMatrix::IDENTITY).unwrap();
    assert_eq!(nodes.len(), 2);
    // The root is where it rests.
    assert_eq!(nodes[0], NodeMatrix::IDENTITY);
    // The child is its rest frame after the quarter turn: x now points to
    // y, and the node still sits at x = 1.
    let close = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-5);
    assert!(close(nodes[1].forward, [0.0, 1.0, 0.0]), "{:?}", nodes[1]);
    assert!(close(nodes[1].position, [1.0, 0.0, 0.0]), "{:?}", nodes[1]);
    // A vertex at the child's x = 1 (its own origin) is unchanged; one
    // further out follows the turn, as the renderer skins it.
    assert!(close(nodes[1].point([0.0, 0.0, 0.0]), [1.0, 0.0, 0.0]));
    assert!(close(nodes[1].point([1.0, 0.0, 0.0]), [1.0, 1.0, 0.0]));
    // A pose for another node count is named, not papered over.
    let short = Pose {
        nodes: vec![NodeTransform::default()],
    };
    let e = posed_nodes(&skeleton, &short, &NodeMatrix::IDENTITY).unwrap_err();
    assert!(e.contains("node count"), "{e}");
}

/// A box chain halves each level to the nearest average, an odd edge
/// repeating its last column, and refuses bytes of another size.
#[test]
fn a_box_chain_averages_two_by_two_blocks() {
    // 3 by 2: the second column of the next level repeats column 2.
    let rgba: Vec<u8> = [[0u8, 0, 0, 255], [100, 0, 0, 255], [40, 8, 0, 255]]
        .into_iter()
        .chain([[200, 0, 0, 255], [100, 4, 0, 255], [80, 8, 0, 255]])
        .flatten()
        .collect();
    let image = box_chain(3, 2, &rgba, 2).unwrap();
    assert_eq!((image.width, image.height, image.mips.len()), (3, 2, 2));
    // level 1 is 1 by 1: columns 0 and 1 of both rows.
    assert_eq!(image.mips[0], vec![100, 1, 0, 255]);
    assert_eq!(image.mips[1], vec![100, 1, 0, 255]);
    assert!(box_chain(3, 2, &rgba[1..], 1).is_none());
    assert!(box_chain(0, 2, &[], 1).is_none());
}

/// A map's base bitmap is repainted in the world drawn from it: the
/// invented textured BSP read from a map names its base bitmap, a repaint
/// of the same size changes the centre pixel to the new colour, a repaint
/// of another size changes nothing, and Lightmap only keeps its white.
/// Skipped without a wgpu adapter.
#[test]
fn a_repainted_base_map_changes_the_drawn_world() {
    use crate::fixture::TEX_BASE_RGBA;
    let Some((device, queue)) = device() else {
        return;
    };
    let (mut map, mut files) = textured();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let bitmap = load.base_bitmaps[&0];
    let camera = Camera {
        target: [2.0, 2.0, 0.0],
        yaw: 0.0,
        pitch: 1.3,
        distance: 3.0,
        ..Camera::default()
    };
    let mut world = NativeWorld::new(&device, &queue, &load, Lighting::Flat);
    assert!(world.draws_bitmap(bitmap));
    assert!(!world.draws_bitmap(TagId(0x77)));
    let (before, _) = centre_of(&device, &queue, &mut world, &camera);
    let blue: Vec<u8> = [10u8, 20, 240, 255].repeat(16);
    assert_eq!(world.repaint_base(&queue, bitmap, 4, 4, &blue), 1);
    let (after, _) = centre_of(&device, &queue, &mut world, &camera);
    assert_ne!(before, after, "the texture was written");
    assert!(after[2] > 180 && after[0] < 80, "blue: {after:?} (was {before:?}, base {TEX_BASE_RGBA:?})");
    // Another size is refused whole.
    assert_eq!(world.repaint_base(&queue, bitmap, 2, 2, &blue[..16]), 0);
    let (again, _) = centre_of(&device, &queue, &mut world, &camera);
    assert_eq!(after, again);
    // A bitmap no material took writes nothing.
    assert_eq!(world.repaint_base(&queue, TagId(0x77), 4, 4, &blue), 0);
    // Lightmap only draws white whatever the bitmap.
    let flat = NativeWorld::new(&device, &queue, &load, Lighting::LightmapOnly);
    assert_eq!(flat.repaint_base(&queue, bitmap, 4, 4, &blue), 0);
}

/// The invented coloured material ([`crate::fixture::fixture_with_shader_colour`])
/// with its pass in `layer`, opened as a map, and its raw resources.
fn coloured(layer: u8) -> (Map<std::io::Cursor<Vec<u8>>>, ResourceFiles) {
    let bytes = crate::fixture::fixture_with_shader_colour(layer);
    let mut files = ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    (
        Map::from_reader(std::io::Cursor::new(bytes)).unwrap(),
        files,
    )
}

/// The floor's shader drawn alone on each shape plans its layer-5 pass
/// and its base look. Moving the pass to layer 1 selects it for target 1.
#[test]
fn a_material_preview_plans_the_materials_own_passes() {
    use crate::fixture::{LAYERED_LAYER, id};
    use preview::{Shape, material, material_draws};
    for shape in [Shape::Sphere, Shape::Quad] {
        let (mut map, mut files) = coloured(LAYERED_LAYER);
        let p = material(&mut map, &mut files, id(6), shape).unwrap();
        assert_eq!(p.shape, shape);
        let d = material_draws(&p);
        assert_eq!(d.base, None, "{shape:?}: {d:?}");
        assert!(d.unresolved.is_empty(), "{d:?}");
        assert!(d.drawn.contains(&LAYERED_LAYER), "{shape:?}: {d:?}");
        assert!(
            d.drawn
                .iter()
                .all(|&l| l == LAYERED_LAYER || l == layers_load::LAYER_3),
            "{shape:?}: {d:?}"
        );
        assert!(
            d.refused.iter().all(|(layer, _)| *layer == layers_load::LAYER_3),
            "only layer 3 may stand aside for the base look: {d:?}"
        );
    }
    let (mut map, mut files) = coloured(1);
    let p = material(&mut map, &mut files, id(6), Shape::Sphere).unwrap();
    let d = material_draws(&p);
    assert!(d.drawn.contains(&1), "{d:?}");
    assert!(d.refused.iter().all(|(layer, _)| *layer != 1), "{d:?}");
}

/// The shape geometry: the sphere's points are on the unit sphere with
/// their normals, its triangles face outward (counter-clockwise from
/// outside, as the square's from above) and index its vertices.
#[test]
fn the_preview_shapes_face_outward() {
    use preview::{quad, sphere};
    let s = sphere();
    let n = s.positions.len();
    assert_eq!(s.normals.len(), n);
    assert_eq!((s.tangents.len(), s.binormals.len(), s.uvs.len()), (n, n, n));
    for p in &s.positions {
        let r = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
        assert!((r - 1.0).abs() < 1e-5, "{p:?}");
    }
    let facing = |sec: &SectionInput| {
        let mut out = 0usize;
        for t in &sec.parts[0].triangles {
            let [a, b, c] = (*t).map(|i| sec.positions[usize::from(i)]);
            let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let mid = [
                (a[0] + b[0] + c[0]) / 3.0,
                (a[1] + b[1] + c[1]) / 3.0,
                (a[2] + b[2] + c[2]) / 3.0,
            ];
            let outward = sec.normals[usize::from(t[0])];
            let dir = if sec.positions.len() == 4 { outward } else { mid };
            let dot = n[0] * dir[0] + n[1] * dir[1] + n[2] * dir[2];
            // A pole's triangles have no area: they face nowhere.
            if dot < -1e-7 {
                out += 1;
            }
            assert!(t.iter().all(|&i| usize::from(i) < sec.positions.len()));
        }
        out
    };
    assert_eq!(facing(&s), 0, "every sphere triangle faces out");
    assert_eq!(facing(&quad()), 0, "the square faces up");
}

/// On the GPU: the coloured material on a sphere draws its pass's
/// colour over the base look, and an edit of the colour parameter in
/// the map's bytes changes the picture to the new colour; in layer 1
/// the pass writes target 1 and the base look supplies the visible colour.
/// Skipped without a wgpu adapter.
#[test]
fn a_material_preview_draws_its_colour_and_follows_an_edit() {
    use crate::fixture::{LAYERED_LAYER, SHADER_COLOURS, id, put};
    use preview::{Shape, material, render_material};
    let Some((device, queue)) = device() else {
        return;
    };
    let draw = |bytes: Vec<u8>| -> Vec<[u8; 4]> {
        let mut files = ResourceFiles::new();
        files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
        let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
        let p = material(&mut map, &mut files, id(6), Shape::Sphere).unwrap();
        let tex = render_material(&device, &queue, &p, [64, 64], [0.0; 3]);
        read_pixels(&device, &queue, &tex)
    };
    let green = |p: &[u8; 4]| p[1] > 250 && p[0] < 5 && p[2] < 5;
    let red = |p: &[u8; 4]| p[0] > 250 && p[1] < 5 && p[2] < 5;
    let before = draw(crate::fixture::fixture_with_shader_colour(LAYERED_LAYER));
    let lit = before.iter().filter(|p| p[..3] != [0, 0, 0]).count();
    assert!(lit > 200, "the sphere fills the view: {lit}");
    // The pass draws at the base look's depth (the same position code):
    // all but a stray edge pixel is its colour.
    let most = |n: usize| n * 100 >= lit * 95;
    assert!(
        most(before.iter().filter(|p| green(p)).count()),
        "the sphere is the pass's green"
    );
    let mut edited = crate::fixture::fixture_with_shader_colour(LAYERED_LAYER);
    put(&mut edited, crate::fixture::META_FILE + SHADER_COLOURS, 0xffff_0000);
    let after = draw(edited);
    assert!(most(after.iter().filter(|p| red(p)).count()), "the edit shows");
    let accumulation = draw(crate::fixture::fixture_with_shader_colour(1));
    assert_eq!(accumulation.iter().filter(|p| green(p)).count(), 0, "layer 1 writes its own target");
    assert!(accumulation.iter().filter(|p| p[..3] != [0, 0, 0]).count() > 200, "the base look draws");
}

/// The floor's final C0 red lane follows a one-second ramp. Its green
/// and blue lanes still come from the authored colour.
#[test]
fn material_at_and_the_playing_clock_sample_the_same_pixels() {
    use crate::fixture::{self, FINAL_C0, LAYERED_LAYER, META, META_FILE, TEX_SHAD, id, put, putf};
    use preview::{MaterialSurface, Shape, material_at, render_material};

    let mut bytes = fixture::fixture_with_shader_colour(LAYERED_LAYER);
    // Free space after the vertex shader in the fixture's metadata.
    let table = 0x2c00;
    let post = META_FILE + TEX_SHAD + 0x60;
    for (field, count, relative) in [
        (0x1c, 1, 0x00), // instance LOD, mask and six layer entries
        (0x24, 6, 0x08),
        (0x2c, 1, 0x14), // one pass and its animation ranges
        (0x34, 1, 0x18),
        (0x3c, 1, 0x28), // time property, ref, range and binding
        (0x44, 1, 0x40),
        (0x4c, 1, 0x44),
        (0x54, 1, 0x48),
    ] {
        put(&mut bytes, post + field, count);
        put(&mut bytes, post + field + 4, META + (table + relative) as u32);
    }
    let at = META_FILE + table;
    put(&mut bytes, at, 1 << LAYERED_LAYER);
    for (offset, count) in [
        (4, 6u16),
        (0x08 + 2 * usize::from(LAYERED_LAYER), 1),
        (0x14, 1),
        (0x18 + 6, 1),
        (0x44, 1),
    ] {
        bytes[at + offset..at + offset + 2].copy_from_slice(&(count << 9).to_le_bytes());
    }
    putf(&mut bytes, at + 0x28 + 8, 1.0); // period
    put(&mut bytes, at + 0x28 + 12, 20);
    put(&mut bytes, at + 0x28 + 16, META + table as u32 + 0x50);
    putf(&mut bytes, at + 0x50 + 8, 1.0); // identity function, range [0, 1]
    bytes[at + 0x48..at + 0x4a].copy_from_slice(&FINAL_C0.to_le_bytes());

    let mut files = ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let mut sample = |time| material_at(&mut map, &mut files, id(6), Shape::Sphere, time).unwrap();
    let start = sample(0.0);
    let half = sample(0.5);
    let plan = |p: &preview::MaterialPreview| {
        let layer = &p.load.layers().unwrap().plans()[&LAYERED_LAYER];
        assert!(layer.drawn.contains(&0), "{:?}", layer.refused);
        layer.constants[&0].clone()
    };
    assert_ne!(plan(&start), plan(&half));
    assert_eq!(plan(&start), plan(&sample(1.0)));

    let Some((device, queue)) = device() else {
        return;
    };
    let mut surface = MaterialSurface::new(&device, &queue, &start, [64, 64]);
    surface.draw(&device, &queue, &start, [0.0; 3]);
    let first = read_pixels(&device, &queue, surface.color());
    surface.draw_at(&device, &queue, &start, [0.0; 3], 0.5);
    let playing = read_pixels(&device, &queue, surface.color());
    assert_ne!(first, playing);
    let at_half = render_material(&device, &queue, &half, [64, 64], [0.0; 3]);
    assert_eq!(playing, read_pixels(&device, &queue, &at_half));
    surface.draw_at(&device, &queue, &start, [0.0; 3], 1.0);
    assert_eq!(first, read_pixels(&device, &queue, surface.color()));
}

/// Every RGBA8 pixel in row order, excluding copy padding.
fn read_pixels(device: &wgpu::Device, queue: &wgpu::Queue, color: &wgpu::Texture) -> Vec<[u8; 4]> {
    let (width, height) = (color.width(), color.height());
    let row = (width * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    enc.copy_texture_to_buffer(
        color.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(height),
            },
        },
        color.size(),
    );
    queue.submit([enc.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = buf.slice(..).get_mapped_range().unwrap();
    data.chunks_exact(row as usize)
        .flat_map(|line| line[..width as usize * 4].as_chunks::<4>().0.iter().copied())
        .collect()
}

fn disc_map_and_palette(name: &str) -> (crate::save::MapSource, ScenePalette) {
    let iso = std::env::var_os("H2_DISC")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../disc/halo2.iso")));
    let mut disc = xiso::Xiso::open(std::io::BufReader::new(std::fs::File::open(&iso).unwrap())).unwrap();
    let entry = disc.find("default.xbe").unwrap();
    let bytes = disc.read(&entry).unwrap();
    let xbe = xbe::Xbe::parse(&bytes).unwrap();
    install_wave_tables(&xbe).unwrap();
    let palette = ScenePalette::read(&xbe).unwrap();
    let maps = crate::save::MapSource::disc_maps(&iso).unwrap();
    let (_, source) = maps.into_iter().find(|(n, _)| n == name).unwrap();
    (source, palette)
}

/// The reported Ascension refusal disappears through the offline BSP loader.
#[test]
#[ignore = "needs the owner's disc image"]
fn ascension_draws_more_layer_3_materials_with_the_disc_palette() {
    let (source, palette) = disc_map_and_palette("ascension");
    let mut map = source.open().unwrap();
    let mut files = crate::scene::resource_files(&source);
    // Layer 3 is the game's world (`level_world::GameWorld`).
    let bare = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let paletted = NativeLoad::read_with_palette(&mut map, &mut files, 0, Some(&palette)).unwrap();
    let (without, with) = (bare.game().expect("the game's world"), paletted.game().expect("the game's world"));
    let refused = |g: &native_render::level_world::GameWorld| g.refused.keys().any(|why| why.contains("palettized"));
    assert!(refused(without));
    assert!(!refused(with), "{:?}", with.refused);
    assert!(with.programs.len() > without.programs.len());
}

/// The tower's flat_dark_scratchy slots 41, 43, 45 and 47 are placements
/// with lighting mode 1 at +0x56. Their rigid declaration reads v6 as the
/// bucket's colour and samples no lightmap page. Material 4 uses the same
/// shader on the lightmapped structure.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_ascension_tower_uses_its_vertex_lighting_bucket() {
    let (source, palette) = disc_map_and_palette("ascension");
    let mut map = source.open().unwrap();
    let mut files = crate::scene::resource_files(&source);
    let load = NativeLoad::read_with_palette(&mut map, &mut files, 0, Some(&palette)).unwrap();
    // Layer 3 is the game's world (`level_world::GameWorld`).
    let game = load.game().expect("the game's world");
    let baked_color = native_render::world::BAKED_COLOR_INPUT;
    for slot in [41, 43, 45, 47] {
        let p = game.programs.get(&slot).unwrap_or_else(|| panic!("material {slot}: {:?}", game.refused));
        let rigid = p.rigid.as_ref().expect("the tower placement's rigid program");
        assert_ne!(rigid.inputs & baked_color, 0, "material {slot}: v6 has no vertex colours");
        assert_eq!(rigid.inputs & (1 << 6), 0, "material {slot}: v6 requested lightmap UVs");
        assert!(!p.stages.contains(&Stage::Lightmap));
        assert!(game.world.draws.iter().any(|d| matches!(d.owner, Owner::Instance(_)) && d.material == slot),
            "tower material {slot} is missing: {:?}", game.refused);
    }
    let per_pixel = &game.programs[&4];
    assert_eq!(per_pixel.inputs & baked_color, 0);
    assert!(per_pixel.stages.contains(&Stage::Lightmap));
}

/// Ascension's actual structure submits layer 1 and has a layer 3 pass sampling
/// that target at stage 0. Exercise the same upload and draw as the viewport.
#[test]
#[ignore = "needs the owner's disc image and a wgpu device"]
fn disc_ascension_draws_layer_1_and_binds_its_layer_3_consumers() {
    let (source, palette) = disc_map_and_palette("ascension");
    let mut map = source.open().unwrap();
    let mut files = crate::scene::resource_files(&source);
    let load = NativeLoad::read_with_palette(&mut map, &mut files, 0, Some(&palette)).unwrap();
    let layers = load.layers().unwrap();
    let one = &layers.plans()[&1];
    assert!(!one.drawn.is_empty(), "{one:?}");
    let game = load.game().expect("the game's world");
    let consumers: Vec<_> = game.programs.iter().filter(|(_, p)| p.texaccum_stages()[0]).map(|(m, _)| *m).collect();
    assert!(!consumers.is_empty(), "stage 0 has no target 1 consumer: {:?}", game.refused);

    let mut bounds = crate::geometry::Bounds::EMPTY;
    for draw in &layers.world.draws {
        bounds.add(draw.bounds.min);
        bounds.add(draw.bounds.max);
    }
    let camera = Camera::frame(&bounds);
    let (device, queue) = device().expect("a wgpu device");
    let mut world = NativeWorld::new(&device, &queue, &load, Lighting::Game);
    let (_, _, draws) = frame(&device, &queue, &mut world, &camera, [64, 64]);
    let refused = load.parts_refused();
    assert!(draws > 0, "layer 1 submitted no draws: {refused:?}");
    assert!(load.base_fallback().is_none(), "{:?}", load.base_fallback());
    assert!(!refused.keys().any(|why| why.starts_with("layer 3: engine textures:")), "{refused:?}");
    // Layer 3 is the game's world: its programs, the consumers among them.
    assert!(world.draws_game_world(), "{refused:?}");
    let game = load.game().expect("a map's load has the game's world");
    assert!(game.programs.values().any(|p| p.texaccum_stages()[0]), "no stage 0 target 1 consumer compiled: {:?}", game.refused);
    assert!(!refused.keys().any(|why| why.starts_with("layer 3: the game's world draws nothing")), "{refused:?}");
}

/// The parts of every layer the game's layer upload
/// ([`layers_load::upload_layers`]) drops, counted by the cause their set
/// names (`FogSet::refusal`), over each BSP of the disc's `map`.
fn dropped_by_cause(map: &str) -> BTreeMap<(u8, &'static str), usize> {
    let (source, palette) = disc_map_and_palette(map);
    let mut map = source.open().unwrap();
    let mut files = crate::scene::resource_files(&source);
    let (device, queue) = device().expect("a wgpu device");
    let count = load::scenario_bsps(&mut map).map_or(0, |b| b.len());
    let mut out = BTreeMap::new();
    for index in 0..count {
        let loaded = load::load_world(&mut map, &mut Files(&mut files), index).unwrap();
        let mut images = StageImages::new();
        let mut decoder = ScenePalette::decoder(Some(&palette));
        let mut view = layers_load::load(
            &mut map,
            &mut files,
            &loaded.shaders,
            &loaded.world,
            &HashMap::new(),
            &mut images,
            &mut decoder,
        );
        let white = Image::solid([255; 4]);
        layers_load::upload_layers(
            &mut view,
            &device,
            &queue,
            &loaded.world,
            &mut |s| match s {
                Stage::Bitmap { bitmap, image } => images.get(&(bitmap, image)).cloned(),
                _ => None,
            },
            &mut |_| Some(white.clone()),
        );
        for (&layer, data) in &view.layers {
            for why in data.dropped.values() {
                *out.entry((layer, *why)).or_default() += 1;
            }
        }
    }
    out
}

/// 07a's layer-15 parts all bind in the game's own load and upload, with
/// the disc's scene palette and white lightmap pages. A
/// part the set drops is named by cause (`FogSet::refusal`). The game's
/// boot logged `not in the shader set: its material did not upload` for
/// Cluster(0) part 4, which this load does not reproduce: the cause now
/// names itself in that log.
#[test]
#[ignore = "needs the owner's disc image"]
fn disc_07a_highcharity_layer_15_parts_all_bind() {
    let dropped = dropped_by_cause("07a_highcharity");
    let layer_15: BTreeMap<_, _> = dropped.iter().filter(|((l, _), _)| *l == 15).collect();
    assert!(layer_15.is_empty(), "layer 15 drops {layer_15:?}");
}

#[test]
fn the_layer_3_combined_pass_requires_its_own_parts_colour_and_equal_depth() {
    let base = base_look::base_program(0, false).unwrap();
    let mut equal = base.clone();
    equal.program.stages[0] = Stage::Engine(native_render::object_program::TEXACCUM_TEXTURE);
    equal.state.depth_compare = wgpu::CompareFunction::Equal;
    let mut less_equal = equal.clone();
    less_equal.state.depth_compare = wgpu::CompareFunction::LessEqual;
    let mut dimensions_only = equal.clone();
    dimensions_only.program.dims[0] = None;
    let mut three = layers_load::Layer3::default();
    three.data.programs = HashMap::from([(0, vec![equal]), (1, vec![less_equal]), (2, vec![dimensions_only])]);
    let part = |owner, part, slot| ((Owner::Cluster(owner), part), (0, 3, None, slot));
    three.data.parts = vec![
        part(1, 0, 0), part(1, 1, 0), part(2, 0, 0), part(3, 0, 0),
        part(4, 0, 1), part(5, 0, 1), part(6, 0, 2),
    ];
    let mut colour_only = base.clone();
    colour_only.state.depth_write = false;
    let mut depth_only = base.clone();
    depth_only.state.color_writes = wgpu::ColorWrites::empty();
    let mut one = layers_load::LayerData::default();
    one.programs = HashMap::from([(10, vec![base]), (11, vec![colour_only]), (12, vec![depth_only])]);
    let prepass = StaticLayer {
        parts: vec![part(1, 0, 10), part(3, 0, 11), part(4, 0, 11), part(5, 0, 12)],
        ..Default::default()
    };
    let plan = layer3_with_producers(&three, 0.0, &prepass, Some(&one));
    assert_eq!(plan.parts, [part(1, 0, 0), part(4, 0, 1), part(6, 0, 2)]);
    assert_eq!(plan.parts_refused["target 1: the part has no layer-1 colour writer"], 3);
    assert_eq!(plan.parts_refused["target 1: the part's layer-1 pass does not write depth for EQUAL"], 1);
    let no_layer = layer3_with_producers(&three, 0.0, &StaticLayer::default(), None);
    assert_eq!(no_layer.drawn, [2].into());
    assert_eq!(no_layer.parts, [part(6, 0, 2)]);
}

/// Only Game is the game's picture; Flat, Lightmap only and Collision are
/// the editor's debug views.
#[test]
fn only_the_game_look_is_not_a_debug_view() {
    let shown: Vec<Lighting> = Lighting::ALL.into_iter().filter(|l| !l.is_debug()).collect();
    assert_eq!(shown, [Lighting::Game]);
}

/// Studio's render view (`NativeWorld::set_game_only`): a world with no
/// game world of its own (none of its materials compile) draws its base
/// look as a stand-in only where stand-ins are allowed; in the render view
/// it draws nothing and names the gap, and a debug look (Flat) is left out
/// the same way. A world that draws the game's world draws the same
/// pixels either way. Skipped without a wgpu adapter.
#[test]
fn the_render_view_draws_no_stand_in_and_names_the_gap() {
    let w = world(&[(0, false), (1, false)]);
    let base: HashMap<u16, Image> = [0u16, 1].into_iter().map(|m| (m, Image::solid([230, 120, 40, 255]))).collect();
    let load = NativeLoad::new(TagId(7), w, base, HashMap::new());
    assert!(load.game().is_none());
    let Some((device, queue)) = device() else {
        return;
    };
    let camera = Camera { target: [0.5, 0.5, 0.0], pitch: 1.3, distance: 2.5, ..Camera::default() };
    let lit = |p: &[u8; 4]| p[..3] != [0, 0, 0];
    for lighting in [Lighting::Game, Lighting::Flat] {
        let mut world = NativeWorld::new(&device, &queue, &load, lighting);
        assert_eq!(world.gap(), None, "stand-ins allowed: no gap");
        let (shown, _, _) = frame(&device, &queue, &mut world, &camera, [64, 64]);
        assert!(shown.iter().filter(|p| lit(p)).count() > 100, "{lighting:?}: the stand-in look draws the quads");

        world.set_game_only(true);
        let gap = world.gap().expect("the render view names the gap");
        let want = if lighting.is_debug() { "debug view" } else { "compiles no material" };
        assert!(gap.contains(want), "{lighting:?}: {gap}");
        let (render, _, draws) = frame(&device, &queue, &mut world, &camera, [64, 64]);
        assert_eq!(draws, 0);
        assert_eq!(render.iter().filter(|p| lit(p)).count(), 0, "{lighting:?}: nothing stands in for the game's world");
    }

    // The game's world is the render view's picture: the same pixels.
    let (mut map, mut files) = textured();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let half = crate::fixture::TEX_FLOOR / 2.0;
    let camera = Camera { target: [half, half, 0.0], pitch: 1.3, distance: 6.0, ..Camera::default() };
    let mut world = NativeWorld::new(&device, &queue, &load, Lighting::Game);
    if !world.draws_game_world() {
        eprintln!("the textured fixture compiles no game world ({:?}); the second half is skipped", load.parts_refused());
        return;
    }
    let (open, _) = centre_of(&device, &queue, &mut world, &camera);
    world.set_game_only(true);
    assert_eq!(world.gap(), None);
    let (render, _) = centre_of(&device, &queue, &mut world, &camera);
    assert_eq!(open, render);
}
