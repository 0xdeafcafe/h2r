//! The level frame builder on a GPU (docs/engine/native-render/notes/2026-12-07-level-frame-spike.md):
//! the scenario-edit fixture's BSP and one placed object drawn through
//! `native_render::Renderer`'s frame graph under Dynamic lighting, with the
//! sun at a set hour. No retail data: the fixture is invented.

use std::collections::HashMap;
use std::sync::Arc;

use gfx::GfxContext;
use level_frame::{Attached, LevelFrame, LevelLayer, Look, Sun, share};
use map::{Map, TagId};
use native_render::model::{Model, ModelInput, ModelPartInput, ModelSectionInput, NodeMatrix};
use native_render::program::ViewInputs;
use native_render::Renderer;
use scenario_edit::BlockKind;
use scenario_edit::fixture::{TEX_FLOOR, fixture_with_textured_bsp};
use scenario_edit::geometry::Marker;
use scenario_edit::native_view::{Lighting as View, NativeLoad, NativeModels, NativeObjects, NativeWorld};

/// The document's world as a level layer: Studio's own `NativeWorld`, which
/// the game's world stage (`native_world_glue::WorldPass`) stands in for.
struct World(NativeWorld);

impl LevelLayer for World {
    fn name(&self) -> &'static str {
        "world"
    }

    /// The world stage's own call when Dynamic finds no sun bake: the live
    /// sky term follows the clock, and the light is noted for the clouds
    /// and the volumes later in the frame.
    fn note(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        self.0.sky_frame(device, queue);
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, view: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        self.0.record(&on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth, on.depth_format, size, camera, view, on.lighting)
    }
}

struct Objects(NativeObjects);

impl LevelLayer for Objects {
    fn name(&self) -> &'static str {
        "objects"
    }

    fn draw(&mut self, on: &Attached, encoder: &mut wgpu::CommandEncoder, camera: &frame_types::RenderCamera, _: &ViewInputs) -> usize {
        let size = [on.size.0, on.size.1];
        self.0.record(&on.device, &on.queue, encoder, &on.color, on.color_format, &on.depth, on.depth_format, size, camera)
    }
}

/// A unit quad standing 0.5 above its origin, on one node, drawing material 0.
fn quad_model() -> Model {
    let positions = vec![[-0.5, -0.5, 0.5], [0.5, -0.5, 0.5], [0.5, 0.5, 0.5], [-0.5, 0.5, 0.5]];
    Model::build(&ModelInput {
        inverse_binds: vec![NodeMatrix::IDENTITY],
        sections: vec![ModelSectionInput {
            uvs: vec![[0.5, 0.5]; 4],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            node_indices: vec![[0, 0, 0, 0]; 4],
            node_weights: vec![[1.0, 0.0, 0.0, 0.0]; 4],
            positions,
            node_map: Vec::new(),
            parts: vec![ModelPartInput { material: 0, transparent: false, triangles: vec![[0, 1, 2], [0, 2, 3]] }],
        }],
    })
}

/// Noon in the game renderer's flat view (the look the worlds draw in).
fn flat_noon() -> Look {
    Look { debug: native_render::debug_mode::DebugMode::Flat, ..Look::noon() }
}

struct Level {
    world: level_frame::Shared,
    objects: level_frame::Shared,
}

fn level(ctx: &GfxContext) -> Level {
    let bytes = fixture_with_textured_bsp();
    let mut files = assets::ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    // The flat view: the game renderer's debug pass draws the fixture's
    // world whether or not its materials compile programs.
    let world = NativeWorld::new(&ctx.device, &ctx.queue, &load, View::Flat);

    let tag = TagId(0x1234_0005);
    let green = HashMap::from([(0u16, native_render::gpu::Image::solid([20, 220, 40, 255]))]);
    let models = NativeModels::from_models([(tag, quad_model(), green)]);
    let mut objects = NativeObjects::new(&ctx.device, &ctx.queue, &models);
    let half = TEX_FLOOR / 2.0;
    let marker = Marker {
        block: BlockKind::Scenery,
        index: 0,
        position: [half, half, 0.0],
        axes: scenario_edit::geometry::rotation([0.0; 3]),
        scale: 1.0,
        object: Some(tag),
    };
    objects.place(&models, [&marker], &[]);
    assert_eq!(objects.placed(), 1);
    Level { world: share(World(world)), objects: share(Objects(objects)) }
}

fn frame(level: &Level, with_object: bool, look: Look) -> LevelFrame {
    let half = TEX_FLOOR / 2.0;
    let eye = [half, -2.0, 3.5];
    let to = [half, half, 0.3];
    let d = [to[0] - eye[0], to[1] - eye[1], to[2] - eye[2]];
    let n = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let mut opaque = vec![Arc::clone(&level.world)];
    if with_object {
        opaque.push(Arc::clone(&level.objects));
    }
    LevelFrame { camera: level_frame::camera(eye, [d[0] / n, d[1] / n, d[2] / n], [0.0, 0.0, 1.0], 1.0), opaque, after_lights: Vec::new(), scene: Vec::new(), look }
}

fn differing(a: &[u8], b: &[u8]) -> usize {
    a.chunks_exact(4).zip(b.chunks_exact(4)).filter(|(x, y)| x.iter().zip(*y).any(|(p, q)| p.abs_diff(*q) > 6)).count()
}

/// The fixture's floor and one object, drawn through the frame graph at
/// noon and at midnight: both show the level over the sky, the object
/// changes pixels, and the hour changes the picture.
#[test]
fn the_level_frame_draws_the_fixture_through_the_frame_graph_and_the_hour_changes_it() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let level = level(&ctx);
    let mut renderer = Renderer::new(ctx, (640, 480));
    let size = (640, 480);

    // A cloud layer so the graph's own sky passes (clouds lit by the live
    // sun) draw above the level.
    let clouds = Some(sky_clouds::SkyClouds::default());
    let noon = Look { sun: Sun::Hour(12.0), clouds, ..flat_noon() };
    let night = Look { sun: Sun::Hour(0.0), clouds, ..flat_noon() };

    let noon_frame = frame(&level, true, noon.clone()).capture(&mut renderer, size, 1);
    let night_frame = frame(&level, true, night).capture(&mut renderer, size, 2);
    let bare = frame(&level, false, noon.clone()).capture(&mut renderer, size, 3);
    let sky = noon.sky.map(|c| (c * 255.0) as u8);

    if let Some(dir) = std::env::var_os("LEVEL_FRAME_DUMP") {
        for (name, f) in [("noon", &noon_frame), ("night", &night_frame), ("bare", &bare)] {
            let mut bytes = format!("P6\n{} {}\n255\n", f.size[0], f.size[1]).into_bytes();
            bytes.extend(f.rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]));
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), bytes).unwrap();
        }
    }
    let total = (size.0 * size.1) as usize;
    let drawn = noon_frame.rgba.chunks_exact(4).filter(|p| p[..3].iter().zip(&sky).any(|(a, b)| a.abs_diff(*b) > 24)).count();
    assert!(drawn > total / 50, "the level left the frame the sky's: {drawn} of {total} pixels differ from the clear");
    assert!(noon_frame.report.stages >= 2, "{:?}", noon_frame.report);
    assert!(differing(&noon_frame.rgba, &bare.rgba) > 50, "the object drew nothing");
    let by_hour = differing(&noon_frame.rgba, &night_frame.rgba);
    eprintln!("drawn {drawn}, by_hour {by_hour}, object {}", differing(&noon_frame.rgba, &bare.rgba));
    assert!(by_hour > total / 50, "noon and night look the same: {by_hour} pixels differ");
}

/// The hosted draw: the same frame left in the renderer's targets at a size
/// that is not the guest's 4 to 3, on the renderer's own device, with the
/// pixels read only here to check them. The textures are the graph's scene
/// colour and depth, and the hour changes the colour.
#[test]
fn the_hosted_frame_is_the_graphs_scene_colour_at_any_size_and_follows_the_hour() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let level = level(&ctx);
    let read = ctx.clone();
    let mut renderer = Renderer::new(ctx, (640, 480));
    let size = (800, 450);
    let clouds = Some(sky_clouds::SkyClouds::default());
    let noon = Look { sun: Sun::Hour(12.0), clouds, ..flat_noon() };
    let night = Look { sun: Sun::Hour(0.0), clouds, ..flat_noon() };

    let a = frame(&level, true, noon.clone()).draw(&mut renderer, size, 1);
    assert_eq!(a.size, size);
    assert_eq!(a.colour.format(), wgpu::TextureFormat::Rgba8Unorm);
    assert_eq!(a.depth.format(), native_render::frame_graph::targets::DEPTH_FORMAT);
    assert!(a.report.stages >= 2, "{:?}", a.report);
    let noon_px = gfx::readback::read_texture(&read, &a.colour, wgpu::TextureAspect::All, 4, a.size);
    let b = frame(&level, true, night).draw(&mut renderer, size, 2);
    assert_eq!(b.size, size);
    let night_px = gfx::readback::read_texture(&read, &b.colour, wgpu::TextureAspect::All, 4, b.size);
    let total = (size.0 * size.1) as usize;
    let sky = noon.sky.map(|c| (c * 255.0) as u8);
    let drawn = noon_px.chunks_exact(4).filter(|p| p[..3].iter().zip(&sky).any(|(a, b)| a.abs_diff(*b) > 24)).count();
    assert!(drawn > total / 50, "the hosted level drew nothing: {drawn} of {total}");
    let by_hour = differing(&noon_px, &night_px);
    assert!(by_hour > total / 50, "the hosted frame ignores the hour: {by_hour} of {total}");
    // The same targets are drawn again: no new textures per frame.
    assert!(a.colour == b.colour && a.depth == b.depth, "the hosted targets were remade");
}

/// The viewport's own path: the document's `Viewport` shares its native
/// worlds as stages, the game's renderer draws them at an hour, and
/// `Viewport::render_over` copies the picture under its overlays, GPU to
/// GPU. The viewport's colour is the level-frame's, and it changes with the hour.
#[test]
fn the_viewport_shows_the_level_frame_and_the_hour_changes_it() {
    use scenario_edit::native_view::Phase;
    use scenario_edit::render::{HostedBase, Viewport, lock};
    let Ok(ctx) = GfxContext::headless() else { return };
    let bytes = fixture_with_textured_bsp();
    let mut files = assets::ResourceFiles::new();
    files.set_bytes(map::ResourceFile::Local, bytes.clone().into());
    let mut map = Map::from_reader(std::io::Cursor::new(bytes)).unwrap();
    let load = NativeLoad::read(&mut map, &mut files, 0).unwrap();
    let mut vp = Viewport::new(&ctx.device);
    vp.set_lighting(View::Flat);
    vp.set_native(&ctx.device, &ctx.queue, &[load]);
    assert!(vp.has_native());
    let (worlds, _) = vp.native_shared();

    struct Stage(scenario_edit::render::SharedWorlds, Phase);
    impl LevelLayer for Stage {
        fn name(&self) -> &'static str {
            "world"
        }
        fn note(&mut self, d: &wgpu::Device, q: &wgpu::Queue) {
            if self.1 == Phase::Opaque {
                if let Some(w) = lock(&self.0).first() {
                    w.sky_frame(d, q);
                }
            }
        }
        fn draw(&mut self, on: &Attached, e: &mut wgpu::CommandEncoder, c: &frame_types::RenderCamera, v: &ViewInputs) -> usize {
            NativeWorld::record_worlds(&mut lock(&self.0), self.1, &on.device, &on.queue, e, &on.color, on.color_format, &on.depth, on.depth_format, [on.size.0, on.size.1], c, v, on.lighting)
        }
    }

    let read = ctx.clone();
    let mut renderer = Renderer::new(ctx.clone(), (640, 480));
    let half = TEX_FLOOR / 2.0;
    let camera = scenario_edit::geometry::Camera { yaw: 1.2, pitch: 0.7, distance: 4.0, target: [half, half, 0.2], ..Default::default() };
    let size = [320u32, 200];
    let mut shown = Vec::new();
    for hours in [12.0, 0.0] {
        let look = Look { sun: Sun::Hour(hours), clouds: Some(sky_clouds::SkyClouds::default()), sky: Viewport::background(), ..flat_noon() };
        let mut view = scenario_edit::native_view::render_camera(&camera, size);
        view.viewport = [0, 0, 480, 640];
        let frame = LevelFrame {
            camera: view,
            opaque: vec![share(Stage(Arc::clone(&worlds), Phase::Opaque))],
            after_lights: vec![share(Stage(Arc::clone(&worlds), Phase::After))],
            scene: Vec::new(),
            look,
        };
        let hosted = frame.draw(&mut renderer, (size[0], size[1]), 1);
        let base = HostedBase { colour: &hosted.colour, depth: &hosted.depth, size };
        vp.render_over(&ctx.device, &ctx.queue, &camera, size, Some(&base));
        let target = vp.color_texture().unwrap();
        let px = gfx::readback::read_texture(&read, target, wgpu::TextureAspect::All, 4, (size[0], size[1]));
        let base_px = gfx::readback::read_texture(&read, &hosted.colour, wgpu::TextureAspect::All, 4, hosted.size);
        // The viewport adds only glyphs and smoothing over the base: most pixels are the base's.
        let same = px.chunks_exact(4).zip(base_px.chunks_exact(4)).filter(|(a, b)| a[..3].iter().zip(&b[..3]).all(|(x, y)| x.abs_diff(*y) <= 8)).count();
        assert!(same * 10 > (size[0] * size[1]) as usize * 8, "the viewport's colour is not the level frame's: {same} pixels agree");
        shown.push(px);
    }
    let by_hour = differing(&shown[0], &shown[1]);
    assert!(by_hour > (size[0] * size[1]) as usize / 50, "noon and midnight look the same in the viewport: {by_hour}");
}
