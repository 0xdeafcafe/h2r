//! The weather (`native_render::falling`) on a headless device (skips without
//! an adapter): rain, snow and ash are seen in the open and not under a roof
//! or behind a wall, the same seconds draw the same picture, a strike lights
//! what is open to the sky, and a frame through the graph draws a level's
//! weather under Evolve and never under Retail.
#![cfg(feature = "gpu")]
use std::sync::{Arc, Mutex};

use frame_types::RenderCamera;
use native_render::falling::{Cover, Fall, Falling, Level, Roofs, View, Weather};
use native_render::frame_graph::targets::COLOUR_FORMAT;
use native_render::lighting::Lighting;
use native_render::lightning::Storm;
use native_render::mist::Light;

const W: u32 = 320;
const H: u32 = 240;
const FAR: f32 = 1000.0;

fn camera() -> RenderCamera {
    RenderCamera {
        position: [0.0, 0.0, 10.0],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 60f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, H as i16, W as i16],
        near: 0.06,
        far: FAR,
    }
}

/// The picture of `level` over an even wall `distance` off, as red bytes.
fn drawn(ctx: &gfx::GfxContext, level: &Level, distance: f32, wall: f64) -> Vec<u8> {
    let light = Light { to_light: [0.0, 0.0, 1.0], light: [1.0; 3], sky: [1.0; 3], ground: [0.5; 3], ..Light::default() };
    drawn_in(ctx, level, distance, wall, &light)
}

/// The same under any light.
fn drawn_in(ctx: &gfx::GfxContext, level: &Level, distance: f32, wall: f64, light: &Light) -> Vec<u8> {
    let size = wgpu::Extent3d { width: W, height: H, depth_or_array_layers: 1 };
    let texture = |format, usage| {
        ctx.device.create_texture(&wgpu::TextureDescriptor {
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
    let attach = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING;
    let colour = texture(COLOUR_FORMAT, attach | wgpu::TextureUsages::COPY_SRC);
    let depth = texture(wgpu::TextureFormat::Depth24PlusStencil8, attach);
    let (scene, depth_view) = (colour.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &scene,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: wall, g: wall, b: wall, a: 1.0 }), store: wgpu::StoreOp::Store },
        })],
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view: &depth_view,
            depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(distance / FAR), store: wgpu::StoreOp::Store }),
            stencil_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(0), store: wgpu::StoreOp::Store }),
        }),
        timestamp_writes: None,
        occlusion_query_set: None,
        multiview_mask: None,
    }));
    let arena = gfx::ring::UploadPool::default().begin();
    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
    let camera = camera();
    let view = View {
        scene: &scene,
        size: (W, H),
        depth: &depth,
        view: 0,
        rect: [0.0, 0.0, W as f32, H as f32],
        camera: &camera,
        mist: None,
        here: true,
        seconds: 0.0,
    };
    Falling::new(&ctx.device, &ctx.queue).apply(&mut uploads, &view, level, light);
    let row = (W * 4).div_ceil(256) * 256;
    let buffer = ctx.device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(row * H),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let layout = wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(row), rows_per_image: Some(H) };
    enc.copy_texture_to_buffer(colour.as_image_copy(), wgpu::TexelCopyBufferInfo { buffer: &buffer, layout }, size);
    arena.flush(&ctx.queue);
    ctx.queue.submit([enc.finish()]);
    buffer.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    ctx.device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let bytes = buffer.slice(..).get_mapped_range().unwrap().to_vec();
    (0..H).flat_map(|y| (0..W).map(move |x| (row * y + 4 * x) as usize)).map(|i| bytes[i]).collect()
}

const FALL: Fall = Fall { amount: 1.0, speed: 3.0, size: 0.12, taken: 0.35 };

fn rain() -> Weather {
    Weather { rain: FALL, ..Weather::default() }
}

fn kinds() -> [Weather; 3] {
    let flakes = Fall { speed: 0.4, size: 0.03, ..FALL };
    [rain(), Weather { snow: flakes, ..Weather::default() }, Weather { ash: flakes, tint: Some([1.0, 0.4, 0.1]), ..Weather::default() }]
}

/// The pixels that are not the wall's.
fn marked(picture: &[u8], wall: u8) -> usize {
    picture.iter().filter(|v| v.abs_diff(wall) > 2).count()
}

#[test]
fn each_kind_is_seen_in_the_open_and_none_under_a_roof_or_behind_a_wall() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let square = |half: f32| vec![[-half, -half], [half, -half], [half, half], [-half, half]];
    let roof = Roofs::with(None, &[Cover { outline: square(100.0), ceiling: 200.0 }]).map(Arc::new);
    for weather in kinds() {
        let open = Level::new(weather.clone(), None, []).at(3.0);
        let picture = drawn(&ctx, &open, 60.0, 0.0);
        assert!(marked(&picture, 0) > 200, "{weather:?}: {} pixels", marked(&picture, 0));
        assert_eq!(picture, drawn(&ctx, &open, 60.0, 0.0), "the same seconds, the same picture");
        assert_ne!(picture, drawn(&ctx, &open.clone().at(3.1), 60.0, 0.0));
        let under = Level::new(weather.clone(), roof.clone(), []).at(3.0);
        assert_eq!(marked(&drawn(&ctx, &under, 60.0, 0.0), 0), 0, "{weather:?} under a roof");
        assert_eq!(marked(&drawn(&ctx, &open, 0.15, 0.0), 0), 0, "{weather:?} behind a wall at the eye");
    }
}

/// Snow at noon before the sky of the level's own, 0.72 of a screen's white just
/// over the horizon: no flake is a dark spot on it, as each was by the exposure
/// alone.
#[test]
fn snow_is_not_dark_on_a_noon_sky_of_the_levels_own() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let [_, snow, _] = kinds();
    let level = Level::new(snow, None, []).at(3.0);
    let noon = Light { to_light: [-0.512, 0.259, 0.819], light: [0.988; 3], sky: [0.154; 3], ground: [0.173; 3], ..Light::default() };
    let darkest = |day: f32| *drawn_in(&ctx, &level, 60.0, 183.0 / 255.0, &Light { day, ..noon }).iter().min().unwrap();
    let (is, was) = (darkest(1.0), darkest(0.0));
    assert!(is > 165, "{is} on 183");
    assert!(was < 140, "{was} on 183");
}

#[test]
fn a_strike_lights_what_is_open_to_the_sky() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let storm = Storm { often: 60.0, strength: 1.0, near: 200.0, far: 200.0, seed: 1 };
    let at = storm.strike(5).unwrap().at;
    let weather = Weather { storm: Some(storm), ..Weather::default() };
    let mean = |seconds: f64, roofs: Option<Arc<Roofs>>| {
        let picture = drawn(&ctx, &Level::new(weather.clone(), roofs, []).at(seconds), 60.0, 0.4);
        picture.iter().map(|v| f64::from(*v)).sum::<f64>() / picture.len() as f64
    };
    let outline = vec![[-100.0, -100.0], [100.0, -100.0], [100.0, 100.0], [-100.0, 100.0]];
    let roof = Roofs::with(None, &[Cover { outline, ceiling: 200.0 }]).map(Arc::new);
    assert!(mean(at + 0.01, None) > 120.0, "{}", mean(at + 0.01, None));
    let inside = mean(at + 0.01, roof);
    assert!((inside - 102.0).abs() < 1.5, "{inside} is the wall's own");
}

/// The stages a walk tells of.
struct Told(Arc<Mutex<Vec<String>>>);

impl native_render::frame_graph::WalkObserver for Told {
    fn recording(&self) -> bool {
        true
    }
    fn pass(&mut self, _: frame_types::TargetRef, _: frame_types::TargetRef) {}
    fn slot(&mut self, _: u8, _: &'static str) {}
    fn stage(&mut self, name: &'static str) {
        self.0.lock().unwrap().push(name.to_owned());
    }
    fn draw(&mut self, _: &native_render::frame_graph::DrawNote) {}
    fn clear(&mut self) {}
    fn copy(&mut self, _: frame_types::TargetRef, _: frame_types::TargetRef) {}
    fn snapshot(&mut self, _: usize, _: &mut dyn FnMut() -> Result<native_render::frame_graph::Snapshot, String>) {}
    fn complete(self: Box<Self>, _: &native_render::frame_graph::FrameReport, _: u64) {}
}

struct World;

impl native_render::Stage for World {
    fn name(&self) -> &'static str {
        "world"
    }
    fn record(&mut self, _: &gfx::external::ExternalAttachments, _: &native_render::program::ViewInputs) -> native_render::StageWork {
        native_render::StageWork::Encoded(gfx::external::ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }
}

fn frame(told: Arc<Mutex<Vec<String>>>) -> native_render::Frame {
    use frame_scene::{SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
    use frame_types::{Slot, SlotAt, TargetRef};
    use native_render::FrameOp;
    let mut b = SceneBuilder::default();
    b.begin(SceneId::default());
    let camera = RenderCamera { viewport: [0, 0, 480, 640], ..camera() };
    b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
    let scene = b.seal(Stamp::default()).expect("a scene");
    let observe: native_render::frame_graph::Observe =
        Box::new(move |_, _| Box::new(Told(told)) as Box<dyn native_render::frame_graph::WalkObserver>);
    native_render::Frame {
        scene,
        ops: vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            FrameOp::Clear {
                colour: TargetRef::SceneColour,
                depth: TargetRef::SceneDepth,
                clear: gfx::Clear { color: Some([0.2; 4]), depth: Some(0.5), stencil: Some(0), color_mask: None },
            },
            FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view: 0 }, stage: Box::new(World) },
        ],
        present: gfx::present_camera::Present::Guest { image: None, reference: false },
        readback: None,
        observe: Some(observe),
        projection_factor: None,
        particles: None,
    }
}

/// The only test here that puts the game's weather in force.
#[test]
fn the_graph_draws_a_levels_weather_under_evolve_and_never_under_retail() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let size = (160, 120);
    let draw = |lighting, level: Option<Level>| {
        native_render::falling::set(level);
        let told = Arc::new(Mutex::new(Vec::new()));
        let options = native_render::RenderOptions { lighting, ..Default::default() };
        let got = native_render::Renderer::new(ctx.clone(), size).capture_frame_with(&mut frame(told.clone()), size, options);
        native_render::falling::set(None);
        let stages = told.lock().unwrap().clone();
        (got.rgba, stages)
    };
    let level = || Some(Level::new(rain(), None, []));
    let has = |stages: &[String]| stages.iter().any(|s| s == native_render::frame_graph::WEATHER_STAGE);
    let (_, stages) = draw(Lighting::Dynamic, level());
    assert!(has(&stages), "{stages:?}");
    let (retail, stages) = draw(Lighting::Retail, level());
    assert!(!has(&stages), "{stages:?}");
    assert_eq!(retail, draw(Lighting::Retail, None).0, "Retail is as it is with none");
}
