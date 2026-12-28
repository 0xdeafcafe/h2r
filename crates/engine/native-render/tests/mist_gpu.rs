//! The mist (`native_render::mist`) on a headless device (skips without an
//! adapter): an even mist hides what is behind it as `e^-(thick x distance)`,
//! one that keeps the others out leaves the scene as it was, a lamp's light in
//! it falls with distance under a ceiling, and a frame through the graph draws a level's mist under Evolve and never under Retail.
#![cfg(feature = "gpu")]
use std::sync::{Arc, Mutex};

use frame_types::RenderCamera;
use native_render::clouds::Clouds;
use native_render::frame_graph::targets::COLOUR_FORMAT;
use native_render::lighting::Lighting;
use native_render::mist::{Lamp, Level, Light, Mists, Over, SIDE, Volume};

const W: u32 = 64;
const H: u32 = 48;
const FAR: f32 = 1000.0;

fn camera() -> RenderCamera {
    RenderCamera {
        position: [0.0, 0.0, 10.0],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 40f32.to_radians(),
        projection_xy: None,
        viewport: [0, 0, H as i16, W as i16],
        near: 0.06,
        far: FAR,
    }
}

/// Even mist over the whole level that gives no light back.
fn dark(thick: f32) -> Volume {
    Volume {
        over: None,
        floor: -500.0,
        ceiling: 500.0,
        soft: 0.0,
        thick,
        colour: [0.0; 3],
        gives: [0.0; 3],
        shafts: false,
        torn: 0.0,
        size: 10.0,
        seed: 0,
        blown: [0.0; 2],
        towards: 0.0,
        keeps_out: false,
    }
}

/// The middle pixel's red after `level`'s mist over a white wall `distance`
/// off, 0 to 1.
fn through(ctx: &gfx::GfxContext, level: &Level, distance: f32) -> f32 {
    over(ctx, level, distance, wgpu::Color::WHITE, [1.0; 3])
}

/// The same over a wall of any colour, `light` coming from the sun, the sky
/// and the ground each.
fn over(ctx: &gfx::GfxContext, level: &Level, distance: f32, wall: wgpu::Color, light: [f32; 3]) -> f32 {
    let light = Light { to_light: [0.0, 0.0, 1.0], light, sky: light, ground: light, ..Light::default() };
    under(ctx, level, distance, wall, &light)
}

/// The same under any light.
fn under(ctx: &gfx::GfxContext, level: &Level, distance: f32, wall: wgpu::Color, light: &Light) -> f32 {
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
    let (colour_view, depth_view) = (colour.create_view(&Default::default()), depth.create_view(&Default::default()));
    let mut enc = ctx.device.create_command_encoder(&Default::default());
    drop(enc.begin_render_pass(&wgpu::RenderPassDescriptor {
        label: Some("clear"),
        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
            view: &colour_view,
            depth_slice: None,
            resolve_target: None,
            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wall), store: wgpu::StoreOp::Store },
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
    let mut clouds = Clouds::new(&ctx.device);
    clouds.make_noise(&mut enc, &ctx.device);
    let arena = gfx::ring::UploadPool::default().begin();
    let mut uploads = gfx::ring::EncoderUploads { device: &ctx.device, queue: &ctx.queue, encoder: &mut enc, arena: &arena };
    let rect = [0.0, 0.0, W as f32, H as f32];
    let passes = Mists::new(&ctx.device).apply(&mut uploads, &colour_view, (W, H), &depth, 0, rect, &camera(), level, light, &clouds, 0.0);
    assert_eq!(passes, native_render::mist::PASSES);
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
    f32::from(bytes[(row * (H / 2) + 4 * (W / 2)) as usize]) / 255.0
}

#[test]
fn an_even_mist_hides_by_its_thickness_and_the_way_through_it() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    for (thick, distance) in [(0.05, 20.0), (0.01, 100.0), (0.2, 4.0), (0.05, 1.0)] {
        let left = through(&ctx, &Level::new([dark(thick)], []), distance);
        let whole = f32::exp(-thick * distance);
        assert!((left - whole).abs() < 0.02, "{thick} over {distance}: {left} for {whole}");
    }
}

/// A lamp to the side of the view's middle ray at night, in mist before a
/// black wall. Its light there falls as the lamp goes off, is gone at its
/// reach, and has a ceiling however strong the lamp and however many.
#[test]
fn a_lit_mist_has_a_ceiling_and_falls_with_the_distance_from_its_lamp() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let mist = Volume { colour: [0.5; 3], ..dark(0.1) };
    let lamp = |off: f32, bright: f32| Lamp { at: [10.0, off, 10.0], reach: 20.0, colour: [bright; 3], cone: None };
    let lit = |lamps: Vec<Lamp>| over(&ctx, &Level::new([mist.clone()], lamps), 20.0, wgpu::Color::BLACK, [0.0; 3]);
    let night = lit(vec![]);
    assert!(night < 0.02, "{night}");
    let away: Vec<f32> = [1.0, 4.0, 8.0, 12.0, 21.0].map(|off| lit(vec![lamp(off, 4.0)])).into();
    assert!(away[..4].windows(2).all(|w| w[1] < w[0]), "{away:?}");
    assert!(away[0] > 0.15 && away[3] < away[0] * 0.25, "{away:?}");
    assert!((away[4] - night).abs() < 0.01, "past its reach: {away:?}");
    // Half as bright as white, under one and a half times a white light.
    let most = 1.0 - f32::exp(-0.9 * 0.5 * 1.5);
    let strong = lit(vec![lamp(1.0, 1000.0); 8]);
    assert!(strong > away[0] && strong <= most + 0.01, "{strong} under {most}");
}

/// Mist one cannot see through at noon under a sky of the level's own, the sun
/// 62 degrees up behind the eye: it has all of the sun, and shows it by the
/// curve that sky is drawn by. With none of that it is as dark as it was.
#[test]
fn mist_under_a_high_sun_of_the_levels_own_is_pale() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let level = Level::new([Volume { colour: [0.3606; 3], shafts: true, towards: 0.5, ..dark(0.1) }], []);
    let noon = Light { to_light: [-0.473, 0.0, 0.881], light: [0.988; 3], sky: [0.154; 3], ground: [0.173; 3], ..Light::default() };
    let shown = |light: Light| under(&ctx, &level, 100.0, wgpu::Color::BLACK, &light);
    let (day, plain) = (shown(Light { day: 1.0, ..noon }), shown(noon));
    let shade = shown(Light { day: 1.0, light: [0.0; 3], ..noon });
    assert!((day - 0.455).abs() < 0.02, "{day}, for 0.177 of white light");
    assert!((shade - 0.276).abs() < 0.02, "{shade}, for the sky's 0.059 of it");
    assert!((plain - 0.147).abs() < 0.02, "{plain}");
}

#[test]
fn a_mist_that_keeps_others_out_leaves_the_scene_and_one_elsewhere_does_not() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let clear = |x: f32| {
        let over = Over { at: [x, 0.0], size: [400.0; 2], turn: [1.0, 0.0], plan: vec![128; SIDE * SIDE].into(), ground: None };
        Volume { over: Some(over), keeps_out: true, ..dark(1.0) }
    };
    let here = through(&ctx, &Level::new([dark(0.1), clear(0.0)], []), 20.0);
    let elsewhere = through(&ctx, &Level::new([dark(0.1), clear(900.0)], []), 20.0);
    assert!(here > 0.99, "{here}");
    assert!((elsewhere - f32::exp(-2.0)).abs() < 0.02, "{elsewhere}");
}

/// The stages a walk tells of, and the mist's draws.
struct Told(Arc<Mutex<Vec<String>>>);

impl native_render::frame_graph::WalkObserver for Told {
    fn recording(&self) -> bool {
        true
    }
    fn pass(&mut self, _: frame_types::TargetRef, _: frame_types::TargetRef) {}
    fn slot(&mut self, _: u8, _: &'static str) {}
    fn stage(&mut self, name: &'static str) {
        self.0.lock().unwrap().push(format!("stage {name}"));
    }
    fn draw(&mut self, draw: &native_render::frame_graph::DrawNote) {
        self.0.lock().unwrap().push(format!("draw {}", draw.summary.shader));
    }
    fn clear(&mut self) {}
    fn copy(&mut self, _: frame_types::TargetRef, _: frame_types::TargetRef) {}
    fn snapshot(&mut self, _: usize, _: &mut dyn FnMut() -> Result<native_render::frame_graph::Snapshot, String>) {}
    fn complete(self: Box<Self>, _: &native_render::frame_graph::FrameReport, _: u64) {}
}

struct Quiet(&'static str);

impl native_render::Stage for Quiet {
    fn name(&self) -> &'static str {
        self.0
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
    let stage = |slot, name| FrameOp::Stage { slot: SlotAt { slot, view: 0 }, stage: Box::new(Quiet(name)) };
    let observe: native_render::frame_graph::Observe =
        Box::new(move |_, _| Box::new(Told(told)) as Box<dyn native_render::frame_graph::WalkObserver>);
    native_render::Frame {
        scene,
        ops: vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            FrameOp::Clear {
                colour: TargetRef::SceneColour,
                depth: TargetRef::SceneDepth,
                clear: gfx::Clear { color: Some([1.0; 4]), depth: Some(0.5), stencil: Some(0), color_mask: None },
            },
            stage(Slot::Opaque, "world"),
            stage(Slot::Transparents, "glass"),
        ],
        present: gfx::present_camera::Present::Guest { image: None, reference: false },
        readback: None,
        observe: Some(observe),
        projection_factor: None,
        particles: None,
    }
}

/// The only test here that puts the game's level in force.
#[test]
fn the_graph_draws_a_levels_mist_under_evolve_and_never_under_retail() {
    let Ok(ctx) = gfx::GfxContext::headless() else {
        eprintln!("no wgpu adapter; skipping");
        return;
    };
    let size = (160, 120);
    let draw = |lighting, level: Option<Level>| {
        native_render::mist::set(level);
        let told = Arc::new(Mutex::new(Vec::new()));
        let options = native_render::RenderOptions { lighting, ..Default::default() };
        let got = native_render::Renderer::new(ctx.clone(), size).capture_frame_with(&mut frame(told.clone()), size, options);
        native_render::mist::set(None);
        let lines = told.lock().unwrap().clone();
        (got.rgba, lines)
    };
    let mist = || Some(Level::new([dark(0.05)], []));
    let (_, lines) = draw(Lighting::Dynamic, mist());
    let at = |line: &str| lines.iter().position(|l| l == line).unwrap_or_else(|| panic!("{line:?} in {lines:#?}"));
    assert!(at("stage world") < at("stage mist") && at("stage mist") < at("stage glass"), "{lines:#?}");
    for label in native_render::mist::LABELS {
        at(&format!("draw {label}"));
    }
    let (retail, lines) = draw(Lighting::Retail, mist());
    assert!(lines.iter().any(|l| l == "stage world") && !lines.iter().any(|l| l == "stage mist"), "{lines:#?}");
    assert_eq!(retail, draw(Lighting::Retail, None).0, "Retail is as it is with none");
}
