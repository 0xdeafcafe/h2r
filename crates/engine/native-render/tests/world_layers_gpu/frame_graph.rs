//! The frame graph on a GPU: a frame's ops in order on its targets.

use std::sync::{Arc, Mutex};

use frame_scene::{SceneBuilder, SceneId, Stamp};
use frame_types::{Slot, SlotAt, TargetRef};
use gfx::external::{ExternalAttachments, ExternalEncoded, Lighting};
use gfx::present_camera::Present;
use gfx::{Clear, GfxContext};
use native_render::program::ViewInputs;
use native_render::{Frame, FrameOp, Renderer, Stage, StageWork};

/// Records the attachments' size and lighting, and fills its colour from
/// a copy of the target it names.
struct Probe {
    seen: Arc<Mutex<Vec<((u32, u32), Lighting)>>>,
    only: Option<Lighting>,
}

impl Stage for Probe {
    fn name(&self) -> &'static str {
        "probe"
    }
    fn lighting_only(&self) -> Option<Lighting> {
        self.only
    }
    fn record(&mut self, t: &ExternalAttachments, view: &ViewInputs) -> StageWork {
        assert_eq!(view.size, t.size);
        self.seen.lock().unwrap().push((t.size, t.lighting));
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }
}

pub(super) fn frame(ops: Vec<FrameOp>) -> Frame {
    let mut b = SceneBuilder::default();
    b.begin(SceneId::default());
    let scene = b.seal(Stamp::default()).expect("a scene");
    Frame { scene, ops, present: Present::Guest { image: None, reference: false }, readback: None, observe: None, projection_factor: None, particles: None }
}

pub(super) fn clear(rgba: [f32; 4]) -> FrameOp {
    FrameOp::Clear {
        colour: TargetRef::SceneColour,
        depth: TargetRef::SceneDepth,
        clear: Clear { color: Some(rgba), depth: Some(1.0), stencil: Some(0), color_mask: None },
    }
}

#[test]
fn a_frame_clears_and_runs_its_stages_at_the_capture_scale() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let probe = |only| Box::new(Probe { seen: Arc::clone(&seen), only });
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    let mut f = frame(vec![
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
        clear([1.0, 0.0, 0.0, 1.0]),
        FrameOp::Stage { slot: at, stage: probe(None) },
        FrameOp::Stage { slot: at, stage: probe(Some(Lighting::Dynamic)) },
    ]);
    let captured = renderer.capture_frame(&mut f, (1280, 960));
    assert_eq!(captured.size, [1280, 960]);
    assert!(captured.rgba.chunks_exact(4).all(|p| p == [255, 0, 0, 255]), "the clear fills the scene");
    assert_eq!(captured.report.stages, 1, "the Vibey-only stage is not drawn under retail");
    assert_eq!(*seen.lock().unwrap(), [((1280, 960), Lighting::Retail)]);

    // The same frame draws again: its stages record each time.
    renderer.capture_frame(&mut f, (640, 480));
    assert_eq!(seen.lock().unwrap().last(), Some(&((640, 480), Lighting::Retail)));
}

/// Records the projection factor its walk answers.
struct Lens(Arc<Mutex<Vec<Option<f32>>>>);

impl Stage for Lens {
    fn name(&self) -> &'static str {
        "lens"
    }
    fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        self.0.lock().unwrap().push(native_render::stage::drawing_projection_factor());
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }
}

#[test]
fn every_draw_of_a_frame_records_by_the_factor_it_was_sealed_with() {
    // The frame step sets the next frame's factor while a frame (and the
    // display frames drawn from it) is drawn: its stages read the one it
    // was sealed with, on each draw, and nothing outside a walk.
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    let mut f = frame(vec![
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
        FrameOp::Stage { slot: at, stage: Box::new(Lens(Arc::clone(&seen))) },
    ]);
    f.projection_factor = Some(0.75);
    let before = Arc::clone(&f.scene);
    renderer.draw(&mut f, None);
    renderer.draw(&mut f, Some((&before, 0.5)));
    assert_eq!(*seen.lock().unwrap(), [Some(0.75), Some(0.75)]);
    assert_eq!(native_render::stage::drawing_projection_factor(), None);
}

#[test]
fn a_later_clear_wins_and_a_colour_only_clear_keeps_the_depth() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let mut f = frame(vec![
        clear([1.0, 0.0, 0.0, 1.0]),
        FrameOp::Clear {
            colour: TargetRef::SceneColour,
            depth: TargetRef::None,
            clear: Clear { color: Some([0.0, 0.0, 1.0, 1.0]), ..Clear::NONE },
        },
    ]);
    let captured = renderer.capture_frame(&mut f, (640, 480));
    assert!(captured.rgba.chunks_exact(4).all(|p| p == [0, 0, 255, 255]));
}

/// An alpha-only clear (D3D `0x80`, Delta Halo 05a's `0x0003c515`) writes
/// the alpha channel and leaves red, green and blue; a red-green clear
/// leaves blue and alpha.
#[test]
fn a_clear_of_some_colour_channels_writes_only_those() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let masked = |color: [f32; 4], mask: u8| FrameOp::Clear {
        colour: TargetRef::SceneColour,
        depth: TargetRef::None,
        clear: Clear { color: Some(color), color_mask: Some(mask), ..Clear::NONE },
    };
    let mut f = frame(vec![clear([1.0, 0.0, 0.0, 0.0]), masked([1.0, 1.0, 1.0, 1.0], 0b1000)]);
    let captured = renderer.capture_frame(&mut f, (640, 480));
    assert!(captured.rgba.chunks_exact(4).all(|p| p == [255, 0, 0, 255]), "alpha only");

    let mut f = frame(vec![clear([0.0, 0.0, 1.0, 1.0]), masked([1.0, 1.0, 0.0, 0.0], 0b0011)]);
    let captured = renderer.capture_frame(&mut f, (640, 480));
    assert!(captured.rgba.chunks_exact(4).all(|p| p == [255, 255, 255, 255]), "red and green");
}

/// `render.capture` and `H2_BOOT_GFX`: a frame that carries a readback is
/// answered with the presenter's pixels after it is presented.
#[test]
fn the_frame_owner_reads_a_frame_back_as_presented() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let presenter = gfx::Presenter::sink(&ctx, (64, 48), Box::new(|_, _, _, _| {}));
    let renderer = Renderer::new(ctx, (64, 48));
    let (publisher, frames) = frame_scene::mailbox::channel(native_render::Frame::is_read_back);
    let display = native_render::frame_graph::display_rate::Display::new(|| {
        frame_scene::pace::Rate::from_setting(30)
    });
    let mut owner = native_render::FrameOwner::new(renderer, presenter, frames, display);
    let (tx, rx) = std::sync::mpsc::channel();
    let mut f = frame(vec![clear([0.0, 1.0, 0.0, 1.0])]);
    f.readback = Some(native_render::Readback::new(move |result| {
        let _ = tx.send(result);
    }));
    assert!(publisher.publish(f).is_ok());
    // A frame with no readback is answered with nothing.
    assert!(publisher.publish(frame(vec![clear([1.0, 0.0, 0.0, 1.0])])).is_ok());
    assert!(owner.turn());
    let (size, rgba) = rx
        .try_recv()
        .expect("answered at its present")
        .expect("the presented pixels");
    assert_eq!(size, (64, 48));
    assert!(rgba.chunks_exact(4).all(|p| p == [0, 255, 0, 255]));
    assert!(owner.turn());
    assert!(rx.try_recv().is_err());
}

/// The page's frames go through the owner's display-rate loop: a present
/// of the second of two ticks blends toward it, a page frame between them
/// draws a display frame, and at 30 (the row's retail value) none is drawn.
#[test]
fn page_frames_draw_between_ticks_at_the_display_rate() {
    use std::time::Duration;
    use timeline::host_clock::Instant;
    let ms = Duration::from_millis;
    let ticked = |frame: &mut Frame, published: Instant| {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        frame.scene = b.seal(Stamp { published: Some(published), ticks_run: 1, menu: false }).expect("a scene");
    };
    for (fps, between) in [(120, true), (30, false)] {
        let Ok(ctx) = GfxContext::headless() else { return };
        let presents = Arc::new(Mutex::new(0u32));
        let count = presents.clone();
        let presenter = gfx::Presenter::sink(&ctx, (64, 48), Box::new(move |_, _, _, _| *count.lock().unwrap() += 1));
        let renderer = Renderer::new(ctx, (64, 48));
        let (publisher, frames) = frame_scene::mailbox::channel(Frame::is_read_back);
        let display = native_render::frame_graph::display_rate::Display::new(move || frame_scene::pace::Rate::from_setting(fps));
        let mut page = native_render::PageFrames::new(renderer, presenter, frames, display);
        assert!(!page.frame(), "nothing published");
        // The stamps sit well ahead of the clock, so the swaps (which read it
        // as they run, and take however long the draws take) come before the
        // second tick's publish and its display slots fall after it: the idle
        // turn does not depend on how fast this machine draws.
        let first = Instant::now() + Duration::from_secs(10);
        let second = first + ms(33);
        for published in [first, second] {
            let mut f = frame(vec![clear([0.0, 1.0, 0.0, 1.0])]);
            ticked(&mut f, published);
            assert!(publisher.publish(f).is_ok());
            assert!(page.frame(), "each tick's frame is presented");
        }
        assert_eq!(*presents.lock().unwrap(), 2);
        // 20 ms after the second tick: past its first display slot at 120 (and
        // at the 60 a slow draw would cap it to), before the next tick is due.
        assert_eq!(page.idle(second + ms(20)), between, "{fps} fps: a frame between ticks");
        assert_eq!(*presents.lock().unwrap(), 2 + u32::from(between));
    }
}

/// A Native raster follows the drawable: when the output size the owner
/// reads changes (a window resize, a move to another display), the next
/// turn presents at it.
#[test]
fn the_frame_owner_follows_the_output_size_each_turn() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let presenter = gfx::Presenter::sink(&ctx, (64, 48), Box::new(|_, _, _, _| {}));
    let renderer = Renderer::new(ctx, (64, 48));
    let (publisher, frames) = frame_scene::mailbox::channel(native_render::Frame::is_read_back);
    let display = native_render::frame_graph::display_rate::Display::new(|| {
        frame_scene::pace::Rate::from_setting(30)
    });
    let size = std::sync::Arc::new(std::sync::Mutex::new((64u32, 48u32)));
    let read = size.clone();
    let mut owner = native_render::FrameOwner::new(renderer, presenter, frames, display)
        .with_output(Box::new(move || *read.lock().unwrap()));
    for want in [(64, 48), (96, 72), (48, 36)] {
        *size.lock().unwrap() = want;
        let (tx, rx) = std::sync::mpsc::channel();
        let mut f = frame(vec![clear([0.0, 1.0, 0.0, 1.0])]);
        f.readback = Some(native_render::Readback::new(move |result| {
            let _ = tx.send(result);
        }));
        assert!(publisher.publish(f).is_ok());
        assert!(owner.turn());
        let (got, _) = rx.try_recv().expect("answered").expect("the presented pixels");
        assert_eq!(got, want);
        assert_eq!(owner.renderer().output(), want);
    }
}

/// A target with no home is logged once and the copy is skipped.
#[test]
fn a_target_with_no_home_is_skipped() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let mut f = frame(vec![FrameOp::Copy { from: TargetRef::SceneColour, to: TargetRef::Aux(0) }]);
    renderer.capture_frame(&mut f, (640, 480));
}

/// A repeated display draw and a private capture of the same game frame
/// both sample the preceding game's present.
#[test]
fn previous_display_advances_once_per_game_present() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let read_previous = || FrameOp::Copy { from: TargetRef::PreviousDisplay, to: TargetRef::SceneColour };
    let mut first = frame(vec![clear([1.0, 0.0, 0.0, 1.0])]);
    renderer.draw(&mut first, None);
    // Outside views can keep the same game-view counter across two seals.
    let mut second = frame(Vec::new());
    for colour in [[0.0, 0.0, 1.0, 1.0], [0.0, 1.0, 0.0, 1.0]] {
        second.ops = vec![clear(colour)];
        renderer.draw(&mut second, None);
        second.ops = vec![read_previous()];
        let capture = renderer.capture_frame(&mut second, (640, 480));
        assert_eq!(&capture.rgba[..4], &[255, 0, 0, 255]);
    }
    let mut third = frame(vec![read_previous()]);
    renderer.draw(&mut third, None);
    let capture = renderer.capture_frame(&mut third, (640, 480));
    assert_eq!(&capture.rgba[..4], &[0, 255, 0, 255]);
}

/// Records the sizes of the levels it samples and of its attachments.
struct Sampler {
    samples: Vec<TargetRef>,
    seen: Arc<Mutex<Vec<(Vec<Option<(u32, u32)>>, (u32, u32))>>>,
}

impl Stage for Sampler {
    fn name(&self) -> &'static str {
        "sampler"
    }
    fn samples(&self) -> Vec<TargetRef> {
        self.samples.clone()
    }
    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let levels = t.sampled.iter().map(|l| l.as_ref().map(|l| l.size)).collect();
        self.seen.lock().unwrap().push((levels, t.size));
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }
}

fn game(n: u8) -> TargetRef {
    TargetRef::Game(n)
}

/// A game target is its role's surface at its guest size times the
/// scale: copied into, drawn on with no depth bound, and handed to a
/// stage that samples it in its order.
#[test]
fn a_stage_samples_game_targets_in_its_order() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    let sampler = |samples| Box::new(Sampler { samples, seen: Arc::clone(&seen) });
    let (refraction, reflection) = (game(0x16), game(0x15));
    let mut f = frame(vec![
        clear([0.0, 1.0, 0.0, 1.0]),
        FrameOp::Copy { from: TargetRef::SceneColour, to: refraction },
        FrameOp::Bind { colour: reflection, depth: TargetRef::None },
        FrameOp::Stage { slot: at, stage: sampler(Vec::new()) },
        FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
        FrameOp::Stage { slot: at, stage: sampler(vec![refraction, TargetRef::None, reflection]) },
    ]);
    renderer.capture_frame(&mut f, (1280, 960));
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0], (Vec::new(), (1024, 512)), "the reflection drawn on at the scale");
    assert_eq!(seen[1], (vec![Some((1024, 512)), None, Some((1024, 512))], (1280, 960)));
}

/// A stage that samples its own attachment is logged once and gets no level.
#[test]
fn a_stage_that_samples_its_attachment_gets_none() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let target = game(0x15);
    let seen = Arc::default();
    let stage = Box::new(Sampler { samples: vec![target], seen: Arc::clone(&seen) });
    let mut f = frame(vec![
        FrameOp::Bind { colour: target, depth: TargetRef::None },
        FrameOp::Stage { slot: SlotAt { slot: Slot::Outside, view: 0 }, stage },
    ]);
    renderer.capture_frame(&mut f, (640, 480));
    assert_eq!(seen.lock().unwrap()[0].0, vec![None]);
}

mod object_shadows {
    use std::sync::Arc;

    use frame_scene::{InstanceInput, InstanceKey, NearbyCaster, NodeMatrix, RenderCamera, SceneBuilder, SceneId, Stamp, ViewKey, ViewKind};
    use frame_types::{Slot, SlotAt, TargetRef};
    use gfx::GfxContext;
    use gfx::present_camera::Present;
    use native_render::model::{Model, ModelDraw, ModelVertex};
    use native_render::sun_casters::{self, CasterMesh, CasterModels, ReceiverKey, ReceiverMesh, SharedModels, SharedWorld, WorldPart, WorldReceivers};
    use native_render::sun_tiles::SunCaster;
    use native_render::world::Owner;
    use native_render::{Frame, FrameOp, Renderer};

    use super::Probe;

    const DEFINITION: u32 = 0xe500_0002;

    /// A unit triangle over (4, 0, 0) on node 0.
    struct Models(Model);
    impl CasterModels for Models {
        fn model(&self, definition: u32) -> Option<&Model> {
            (definition == DEFINITION).then_some(&self.0)
        }
    }

    fn triangle() -> Model {
        let v = |p: [f32; 3]| ModelVertex { position: p, normal: [0.0, 0.0, 1.0], weights: [1.0, 0.0, 0.0, 0.0], ..Default::default() };
        Model {
            vertices: vec![v([3.5, -0.5, 0.0]), v([4.5, -0.5, 0.0]), v([4.0, 0.5, 0.0])],
            indices: vec![0, 1, 2],
            draws: vec![ModelDraw { material: 0, first_index: 0, index_count: 3 }],
            inverse_binds: vec![NodeMatrix::IDENTITY],
            ..Default::default()
        }
    }

    /// The ground under the caster, a structure part of every cluster.
    struct Ground(Arc<CasterMesh>);
    impl WorldReceivers for Ground {
        fn shadow_parts(&self, _: &[u16], _: &[u16], _: &SunCaster) -> Vec<ReceiverMesh> {
            vec![ReceiverMesh { key: ReceiverKey::World(Owner::Cluster(0), 0), mesh: Arc::clone(&self.0), centre: [4.0, 0.0, -1.0], radius: 3.0 }]
        }
        fn part(&self, _: Owner, _: u8) -> Option<WorldPart> {
            None
        }
    }

    fn ground() -> CasterMesh {
        CasterMesh {
            positions: vec![[2.0, -2.0, -1.0], [6.0, -2.0, -1.0], [6.0, 2.0, -1.0], [2.0, 2.0, -1.0]],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
            ..Default::default()
        }
    }

    /// A game view looking along x at a caster lit from straight above,
    /// the caster's own body an instance of the view.
    fn scene(epoch: u64, casters: Vec<NearbyCaster>) -> Arc<frame_scene::FrameScene> {
        let mut b = SceneBuilder::default();
        b.begin(SceneId { map_epoch: epoch, ..SceneId::default() });
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        b.add_nearby_casters(casters).unwrap();
        b.push_instance(InstanceInput {
            key: InstanceKey(0x0001_0007),
            definition: DEFINITION,
            model: DEFINITION,
            nodes: &[NodeMatrix::IDENTITY],
            sphere: ([4.0, 0.0, 0.0], 1.0),
            lighting: None,
            defaults: None,
        })
        .unwrap();
        b.seal(Stamp::default()).unwrap()
    }

    fn caster() -> NearbyCaster {
        NearbyCaster {
            handle: 0x0001_0007,
            definition: DEFINITION,
            nodes: vec![NodeMatrix::IDENTITY],
            sphere: ([4.0, 0.0, 0.0], 1.0),
            towards_light: [0.0, 0.0, 1.0],
            strength: 0.8,
        }
    }

    /// The view's opaque block, then the graph's object shadows: the
    /// caster's tile drawn into the atlas and the ground's receiver draw.
    #[test]
    fn the_shadow_stage_runs_for_a_view_with_casters() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let mut renderer = Renderer::new(ctx, (640, 480));
        let epoch = 0x5ad0_0002;
        let models: SharedModels = Arc::new(Models(triangle()));
        let world: SharedWorld = Arc::new(Ground(Arc::new(ground())));
        sun_casters::set_models(epoch, Some(&models));
        sun_casters::set_world(epoch, Some(&world));
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let mut draw = |casters: Vec<NearbyCaster>| {
            let ops = vec![
                FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
                FrameOp::Stage {
                    slot: SlotAt { slot: Slot::Opaque, view: 0 },
                    stage: Box::new(Probe { seen: Arc::clone(&seen), only: None }),
                },
            ];
            let present = Present::Guest { image: None, reference: false };
            let mut f = Frame { scene: scene(epoch, casters), ops, present, readback: None, observe: None, projection_factor: None, particles: None };
            renderer.capture_frame(&mut f, (640, 480)).report
        };

        let report = draw(vec![caster()]);
        assert_eq!(report.stages, 2, "the probe, then the object shadows");
        assert_eq!(report.draws, 2, "one tile, one receiver: the ground, not the caster's own body");

        let report = draw(vec![caster()]);
        assert_eq!((report.stages, report.draws), (2, 1), "the tile is kept: only the receiver draws");

        let report = draw(Vec::new());
        assert_eq!(report.stages, 1, "a view without casters has no shadow stage");

        let ops = vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            FrameOp::Stage {
                slot: SlotAt { slot: Slot::Opaque, view: 0 },
                stage: Box::new(Probe { seen: Arc::clone(&seen), only: None }),
            },
        ];
        let present = Present::Guest { image: None, reference: false };
        let mut f = Frame { scene: scene(epoch, vec![caster()]), ops, present, readback: None, observe: None, projection_factor: None, particles: None };
        let off = native_render::RenderOptions { shadows: native_render::options::Shadows::Off, ..Default::default() };
        let report = renderer.capture_frame_with(&mut f, (640, 480), off).report;
        assert_eq!(report.stages, 1, "Shadows Off: no object-shadow stage");
        sun_casters::set_models(epoch, None);
        sun_casters::set_world(epoch, None);
    }
}

/// What a recorder is told of a walk, as text, plus the snapshots it reads.
struct Log {
    lines: Arc<Mutex<Vec<String>>>,
    snaps: Arc<Mutex<Vec<(usize, (u32, u32), [u8; 4])>>>,
}

impl native_render::frame_graph::WalkObserver for Log {
    fn recording(&self) -> bool {
        true
    }
    fn pass(&mut self, colour: TargetRef, depth: TargetRef) {
        self.lines.lock().unwrap().push(format!("pass {colour:?} {depth:?}"));
    }
    fn slot(&mut self, view: u8, slot: &'static str) {
        self.lines.lock().unwrap().push(format!("slot {view} {slot}"));
    }
    fn stage(&mut self, name: &'static str) {
        self.lines.lock().unwrap().push(format!("stage {name}"));
    }
    fn draw(&mut self, draw: &native_render::frame_graph::DrawNote) {
        assert_eq!(draw.stage, "probe");
        assert_eq!(draw.constants.as_ref().map(|c| c.len()), Some(native_render::program::VIEW_CONSTANTS));
        self.lines.lock().unwrap().push("draw".into());
    }
    fn clear(&mut self) {
        self.lines.lock().unwrap().push("clear".into());
    }
    fn copy(&mut self, from: TargetRef, to: TargetRef) {
        self.lines.lock().unwrap().push(format!("copy {from:?} {to:?}"));
    }
    fn snapshot(&mut self, index: usize, read: &mut dyn FnMut() -> Result<native_render::frame_graph::Snapshot, String>) {
        let image = read().expect("the pass's colour reads back");
        self.snaps.lock().unwrap().push((index, image.size, [image.rgba[0], image.rgba[1], image.rgba[2], image.rgba[3]]));
    }
    fn complete(self: Box<Self>, report: &native_render::frame_graph::FrameReport, _scene_hash: u64) {
        self.lines.lock().unwrap().push(format!("complete {}", report.stages));
    }
}

#[test]
fn an_observer_is_told_each_pass_stage_clear_and_snapshot_in_order() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let lines = Arc::new(Mutex::new(Vec::new()));
    let snaps = Arc::new(Mutex::new(Vec::new()));
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    // The frame's opening clear, its own clear and a stage are one pass on
    // the scene's targets.
    let mut f = frame(vec![
        clear([0.0, 1.0, 0.0, 1.0]),
        FrameOp::Stage { slot: at, stage: Box::new(Probe { seen, only: None }) },
    ]);
    let (l, s) = (Arc::clone(&lines), Arc::clone(&snaps));
    f.observe = Some(Box::new(move |_, _| Box::new(Log { lines: l, snaps: s })));
    renderer.capture_frame(&mut f, (640, 480));
    assert_eq!(
        *lines.lock().unwrap(),
        ["pass SceneColour SceneDepth", "clear", "clear", "slot 0 outside", "stage probe", "complete 1"]
    );
    assert_eq!(*snaps.lock().unwrap(), [(0, (640, 480), [0, 255, 0, 255])]);
    assert!(f.observe.is_none(), "the first draw takes the observer");
}

/// Options with no stage are logged once and the frame draws without them;
/// the default options draw as the renderer's own
/// (docs/engine/native-render/post/graphics-options.md, "Rules and limits").
#[test]
fn an_option_with_no_stage_is_logged_and_drawn_without() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let mut f = frame(vec![clear([0.0, 0.0, 0.0, 1.0])]);
    let options = native_render::RenderOptions {
        reflections: native_render::options::Reflections::Full,
        ..Default::default()
    };
    renderer.capture_frame_with(&mut f, (640, 480), options);
}

/// Draws triangles of one colour on the bound colour, from NDC corners.
struct Fill {
    corners: Vec<[f32; 2]>,
    rgba: [f32; 4],
}

impl Stage for Fill {
    fn name(&self) -> &'static str {
        "fill"
    }
    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let list: Vec<String> = self.corners.iter().map(|c| format!("vec2f({:?}, {:?})", c[0], c[1])).collect();
        let source = format!(
            "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{ let p = array({}); return vec4f(p[i], 0., 1.); }}\n\
             @fragment fn fs() -> @location(0) vec4f {{ return vec4f({:?}, {:?}, {:?}, {:?}); }}",
            list.join(", "),
            self.rgba[0],
            self.rgba[1],
            self.rgba[2],
            self.rgba[3]
        );
        let (device, view, format, count) = (t.device.clone(), t.color.clone(), t.color_format, self.corners.len() as u32);
        StageWork::Encoded(ExternalEncoded {
            ranges: 0,
            draws: 1,
            passes: 1,
            commands: Box::new(move |encoder| {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some("fill"),
                    source: wgpu::ShaderSource::Wgsl(source.clone().into()),
                });
                let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                    label: Some("fill"),
                    layout: None,
                    vertex: wgpu::VertexState {
                        module: &module,
                        entry_point: Some("vs"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    fragment: Some(wgpu::FragmentState {
                        module: &module,
                        entry_point: Some("fs"),
                        compilation_options: Default::default(),
                        targets: &[Some(wgpu::ColorTargetState { format, blend: None, write_mask: wgpu::ColorWrites::ALL })],
                    }),
                    primitive: Default::default(),
                    depth_stencil: None,
                    multisample: Default::default(),
                    multiview_mask: None,
                    cache: None,
                });
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("fill"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&pipeline);
                pass.draw(0..count, 0..1);
            }),
        })
    }
}

/// Anti-Aliasing: Edge smooths the game view's slanted edge and leaves
/// the HUD, drawn after it, exactly as Off draws it
/// (docs/engine/native-render/post/graphics-options.md, "Slices", 9).
#[test]
fn edge_smooths_the_game_view_and_not_the_hud() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let draw = |renderer: &mut Renderer, aa| {
        let game = Fill { corners: vec![[-0.9, -0.8], [0.1, -0.8], [-0.9, 0.7]], rgba: [1.0, 1.0, 1.0, 1.0] };
        let hud = Fill { corners: vec![[0.5, 0.2], [0.95, 0.2], [0.5, 0.95]], rgba: [1.0, 0.0, 0.0, 1.0] };
        let at = |slot| SlotAt { slot, view: 0 };
        let mut f = frame(vec![
            clear([0.0, 0.0, 0.0, 1.0]),
            FrameOp::Stage { slot: at(Slot::Opaque), stage: Box::new(game) },
            FrameOp::Stage { slot: at(Slot::Overlay), stage: Box::new(hud) },
        ]);
        let options = native_render::RenderOptions { anti_aliasing: aa, ..Default::default() };
        renderer.capture_frame_with(&mut f, (640, 480), options)
    };
    use native_render::options::AntiAliasing::{Edge, Off};
    let off = draw(&mut renderer, Off);
    let edge = draw(&mut renderer, Edge);
    assert_eq!(edge.report.stages, off.report.stages + 1, "the pass is a stage of the report");
    let px = |c: &native_render::frame_graph::CapturedFrame, x: usize, y: usize| c.rgba[(y * 640 + x) * 4];
    let mut blended = 0;
    let mut hud_differs = 0;
    for y in 0..480 {
        for x in 0..640 {
            // NDC x 0.5 to 0.95 and y 0.2 to 0.95 is the HUD's box.
            let in_hud = (320 + 160..320 + 304).contains(&x) && (8..196).contains(&y);
            if in_hud {
                hud_differs += usize::from(off.rgba[(y * 640 + x) * 4..][..4] != edge.rgba[(y * 640 + x) * 4..][..4]);
            } else if px(&off, x, y) != px(&edge, x, y) {
                blended += usize::from(px(&edge, x, y) > 0 && px(&edge, x, y) < 255);
            }
        }
    }
    assert!(blended > 100, "the slanted game edge has {blended} blended pixels");
    assert_eq!(hud_differs, 0, "the HUD's pixels are unchanged");
}

#[test]
fn default_options_draw_what_the_renderers_options_draw() {
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let mut f = frame(vec![clear([0.0, 1.0, 0.0, 1.0])]);
    let live = renderer.capture_frame(&mut f, (640, 480));
    let asked = renderer.capture_frame_with(&mut f, (640, 480), native_render::RenderOptions::default());
    assert_eq!(live.rgba, asked.rgba);
    assert_eq!(asked.report.options, native_render::RenderOptions::default());
    assert_eq!(live.report.options, renderer.options());
}

mod planar {
    //! The ocean's mirror (docs/engine/native-render/post/graphics-options.md, "Slices" 7):
    //! Retail draws the reflection's own stages alone; Planar draws the
    //! view's opaque stages that mirror again, under the mirrored view, on
    //! the reflection's target between its clear and its sky.

    use std::sync::{Arc, Mutex};

    use super::*;
    use native_render::options::{Reflections, RenderOptions};

    #[derive(Clone, Debug, PartialEq)]
    struct Seen {
        stage: &'static str,
        mirrored: bool,
        size: (u32, u32),
        c0: [f32; 4],
        c2: [f32; 4],
        guest_size: (u32, u32),
        w_clip: Option<([f32; 2], bool)>,
    }

    struct Logged {
        name: &'static str,
        mirrors: bool,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Logged {
        fn note(&self, mirrored: bool, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.seen.lock().unwrap().push(Seen {
                stage: self.name,
                mirrored,
                size: t.size,
                c0: v.constants[0],
                c2: v.constants[2],
                guest_size: v.guest_size,
                w_clip: v.w_clip,
            });
            StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
        }
    }

    impl Stage for Logged {
        fn name(&self) -> &'static str {
            self.name
        }
        fn mirrors(&self) -> bool {
            self.mirrors
        }
        fn record(&mut self, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.note(false, t, v)
        }
        fn record_mirrored(&mut self, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.note(true, t, v)
        }
    }

    fn mirror_frame(seen: &Arc<Mutex<Vec<Seen>>>) -> Frame {
        let stage = |slot, view, name, mirrors| FrameOp::Stage {
            slot: SlotAt { slot, view },
            stage: Box::new(Logged { name, mirrors, seen: Arc::clone(seen) }),
        };
        let mut words = [0u32; 48];
        for (i, w) in words.iter_mut().enumerate() {
            *w = (i as f32 + 1.0).to_bits();
        }
        frame(vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            clear([0.0, 0.0, 0.0, 1.0]),
            stage(Slot::Opaque, 0, "world", true),
            stage(Slot::Opaque, 0, "plain", false),
            stage(Slot::Opaque, 1, "other_view", true),
            stage(Slot::Transparents, 0, "later", true),
            FrameOp::Bind { colour: game(0x15), depth: TargetRef::None },
            FrameOp::Clear {
                colour: game(0x15),
                depth: TargetRef::None,
                clear: Clear { color: Some([0.2, 0.4, 0.6, 1.0]), ..Clear::NONE },
            },
            FrameOp::Mirror { view: 0, words: Box::new(words), height: 5.0 },
            stage(Slot::AfterLights, 0, "sky", false),
        ])
    }

    fn drawn(options: RenderOptions) -> (Vec<Seen>, u32) {
        let Ok(ctx) = GfxContext::headless() else { return (Vec::new(), 0) };
        let mut renderer = Renderer::new(ctx, (640, 480));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut f = mirror_frame(&seen);
        let captured = renderer.capture_frame_with(&mut f, (640, 480), options);
        let seen = seen.lock().unwrap().clone();
        (seen, captured.report.stages)
    }

    fn names(seen: &[Seen]) -> Vec<(&'static str, bool)> {
        seen.iter().map(|s| (s.stage, s.mirrored)).collect()
    }

    /// Retail: the reflection's own stages, the mirror op draws nothing.
    #[test]
    fn retail_draws_no_mirror() {
        let (seen, stages) = drawn(RenderOptions::default());
        if seen.is_empty() {
            return;
        }
        assert_eq!(
            names(&seen),
            [("world", false), ("plain", false), ("other_view", false), ("later", false), ("sky", false)]
        );
        assert_eq!(stages, 5);
    }

    /// Planar: only the view's opaque stages that mirror draw again, after
    /// the clear and before the sky, on target 0x15 at its size, under the
    /// mirror's own view (the words, the oblique range, the target's size).
    #[test]
    fn planar_draws_the_views_opaque_stages_again_before_the_sky() {
        let (seen, stages) = drawn(RenderOptions { reflections: Reflections::Planar, ..Default::default() });
        if seen.is_empty() {
            return;
        }
        assert_eq!(
            names(&seen),
            [("world", false), ("plain", false), ("other_view", false), ("later", false), ("world", true), ("sky", false)]
        );
        assert_eq!(stages, 6);
        let mirrored = &seen[4];
        assert_eq!(mirrored.size, (512, 256), "target 0x15 at the scale");
        assert_eq!(mirrored.guest_size, (512, 256));
        assert_eq!(mirrored.c0, [1.0, 2.0, 3.0, 4.0], "c[0..12] are the mirror's words");
        assert_eq!(mirrored.w_clip.map(|(r, c)| (r[0], c)), Some((native_render::frame_graph::mirror::OBLIQUE_LO, false)));
        let k = native_render::frame_graph::mirror::clip_row(&[13.0, 14.0, 15.0, 16.0], 5.0);
        assert_eq!(mirrored.c2, k, "c[2] is the clip plane at the water's height");
        assert!(k[2] > 0.0 && k[0] == 0.0 && k[1] == 0.0, "z grows with height");
    }
}

mod mirror_rows {
    //! A mirror's replay draws with its own rows. The world stage copies
    //! the view's rows into its material blocks in draw order
    //! (`native_world_glue::encoded_world`); the replay of that stage in
    //! the ocean's mirror hands the same blocks the mirrored rows as
    //! `ExternalDraws::writes`. Written at the submission's front, they
    //! landed under the view's copy, and the mirror drew the view's rows
    //! with its turned winding and its clip plane: a placed `render.view`
    //! camera's mirror issued hundreds of draws and covered no pixel
    //! (lab job 0027 on 05a).

    use std::sync::{Arc, Mutex};

    use super::*;
    use gfx::external::ExternalDraws;
    use native_render::options::{Reflections, RenderOptions};

    const VIEW: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
    const MIRROR: [f32; 4] = [0.0, 1.0, 0.0, 1.0];

    fn bytes(rgba: [f32; 4]) -> Vec<u8> {
        rgba.iter().flat_map(|v| v.to_le_bytes()).collect()
    }

    /// The world stage's shape: one block both its draws read. The
    /// view's draw copies the view's rows into it in draw order and draws
    /// nothing; the mirror's replay writes the mirror's rows and fills its
    /// target with the colour the block holds when it draws.
    struct World {
        block: Arc<Mutex<Option<wgpu::Buffer>>>,
    }

    impl World {
        fn block(&self, device: &wgpu::Device) -> wgpu::Buffer {
            self.block
                .lock()
                .unwrap()
                .get_or_insert_with(|| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("material block"),
                        size: 16,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                })
                .clone()
        }
    }

    impl Stage for World {
        fn name(&self) -> &'static str {
            "world"
        }
        fn mirrors(&self) -> bool {
            true
        }
        fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            let block = self.block(&t.device);
            let (src, at) = t.uploads.stage(&t.device, &t.queue, &bytes(VIEW));
            StageWork::Encoded(ExternalEncoded {
                ranges: 1,
                draws: 0,
                passes: 0,
                commands: Box::new(move |encoder| encoder.copy_buffer_to_buffer(&src, at, &block, 0, 16)),
            })
        }
        fn record_mirrored(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            use wgpu::util::DeviceExt;
            let device = &t.device;
            let block = self.block(device);
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("mirror rows"),
                source: wgpu::ShaderSource::Wgsl(
                    "@group(0) @binding(0) var<uniform> rows: vec4f;\n\
                     @vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {\n\
                         let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));\n\
                         return vec4f(p[i], 0.5, 1.0);\n\
                     }\n\
                     @fragment fn fs() -> @location(0) vec4f { return rows; }"
                        .into(),
                ),
            });
            let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: None,
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                }],
            });
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(&bgl)],
                immediate_size: 0,
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &bgl,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: block.as_entire_binding() }],
            });
            let shader = gfx::pipeline::ShaderProgram { module, layout, vs_entry: "vs".into(), fs_entry: "fs".into() };
            let key = gfx::pipeline::PipelineKey {
                shader: gfx::pipeline::ShaderId(0x6d69),
                vertex_buffers: Vec::new(),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: t.depth_format,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(wgpu::CompareFunction::Always),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                color_target: wgpu::ColorTargetState { format: t.color_format, blend: None, write_mask: wgpu::ColorWrites::ALL },
                samples: 1,
                multiview: false,
            };
            let pipeline = gfx::pipeline::create_render_pipeline(device, &key, &shader, "mirror rows");
            let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&[0u32, 1, 2]),
                usage: wgpu::BufferUsages::INDEX,
            });
            let draw = gfx::RecordedDraw::prepared_indexed(
                &key,
                gfx::compile::Pending::ready(Some(pipeline)),
                Vec::new(),
                (indices, 0, 12),
                3,
                [gfx::BoundGroup::new(0, group)],
                &gfx::RenderState::default(),
                t.size,
                gfx::ScissorRect::full(t.size.0, t.size.1),
            );
            StageWork::Draws(ExternalDraws { ranges: 1, packets: vec![draw], discards: false, writes: vec![(block, 0, bytes(MIRROR))] })
        }
    }

    /// The ocean's mirror on the scene's colour (a colour-only bind, as
    /// the reflection's): the view's world, then the mirror's replay of
    /// it, which fills the scene with the rows it drew under.
    #[test]
    fn a_mirrors_replay_draws_with_its_own_rows_not_the_views() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let mut renderer = Renderer::new(ctx, (64, 32));
        let block = Arc::new(Mutex::new(None));
        let mut f = frame(vec![
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            clear([0.0, 0.0, 1.0, 1.0]),
            FrameOp::Stage { slot: SlotAt { slot: Slot::Opaque, view: 0 }, stage: Box::new(World { block: Arc::clone(&block) }) },
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::None },
            FrameOp::Mirror { view: 0, words: Box::new([0; 48]), height: 0.0 },
        ]);
        let options = RenderOptions { reflections: Reflections::Planar, ..Default::default() };
        let captured = renderer.capture_frame_with(&mut f, (64, 32), options);
        let px = |p: &[u8]| -> [u8; 4] { p.try_into().unwrap() };
        let pixels: Vec<[u8; 4]> = captured.rgba.chunks_exact(4).map(px).collect();
        let mirror = pixels.iter().filter(|p| **p == [0, 255, 0, 255]).count();
        let view = pixels.iter().filter(|p| **p == [255, 0, 0, 255]).count();
        assert_eq!(
            (mirror, view),
            (pixels.len(), 0),
            "every pixel drawn under the mirror's rows (green), none under the view's (red)"
        );
    }
}

/// Records what a light receiver is told of the Shadows row: whether it
/// takes the Sharp edge, and the shadow map's size in texels.
struct ShadowProbe {
    seen: Arc<Mutex<Vec<(bool, Option<(u32, u32)>)>>>,
}

impl Stage for ShadowProbe {
    fn name(&self) -> &'static str {
        "shadow probe"
    }
    fn samples(&self) -> Vec<TargetRef> {
        vec![game(9)]
    }
    fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        let map = t.sampled.first().and_then(|l| l.as_ref().map(|l| l.size));
        self.seen.lock().unwrap().push((t.sharp_shadows, map));
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }
}

/// The Shadows row's High draws the guest's shadow maps as tiles at
/// `shadow_scale` with the Sharp edge: at 1x a 1024 map and at 4x a 2048
/// one, where Retail keeps the guest's 512 at every scale (docs/engine/native-render/post/graphics-options.md,
/// "Shadows"). The scene and its other targets do not move with the row.
#[test]
fn shadows_high_makes_the_map_a_shadow_scale_tile_with_the_sharp_edge() {
    use native_render::options::Shadows;
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let at = SlotAt { slot: Slot::Outside, view: 0 };
    let mut f = frame(vec![
        clear([0.0, 0.0, 1.0, 1.0]),
        FrameOp::Stage { slot: at, stage: Box::new(ShadowProbe { seen: Arc::clone(&seen) }) },
    ]);
    let with = |shadows| native_render::RenderOptions { shadows, ..Default::default() };
    let retail = renderer.capture_frame_with(&mut f, (640, 480), with(Shadows::Retail));
    let high = renderer.capture_frame_with(&mut f, (640, 480), with(Shadows::High));
    let high_4x = renderer.capture_frame_with(&mut f, (2560, 1920), with(Shadows::High));
    let retail_4x = renderer.capture_frame_with(&mut f, (2560, 1920), with(Shadows::Retail));
    assert_eq!(
        *seen.lock().unwrap(),
        [
            (false, Some((512, 512))),
            (true, Some((1024, 1024))),
            (true, Some((2048, 2048))),
            (false, Some((512, 512))),
        ]
    );
    assert_eq!(retail.rgba, high.rgba, "no shadow drawn: the scene's pixels do not move");
    assert_eq!(retail_4x.rgba, high_4x.rgba);
    assert_eq!(high.report.options.shadows, Shadows::High);
}

/// A stage only a Vibey frame records, that draws `draws` times.
struct EThree {
    draws: usize,
}

impl Stage for EThree {
    fn name(&self) -> &'static str {
        "lights"
    }
    fn lighting_only(&self) -> Option<Lighting> {
        Some(Lighting::Dynamic)
    }
    fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: self.draws, passes: 0, commands: Box::new(|_| {}) })
    }
}

/// A frame of one game view with twenty candidate lights, the guest's
/// five highest drawn.
fn lit_frame(stage_draws: usize) -> Frame {
    use frame_scene::{Light, LightCandidate, RenderCamera, ViewKey, ViewKind};
    let camera = RenderCamera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 1.5,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.1,
        far: 100.0,
    };
    let light = |k: u32| Light {
        handle: 1 << 16 | k,
        guest_selected: k >= 15,
        candidate: Some(LightCandidate {
            position: [5.0, 0.0, 0.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            colour_a: [1.0; 3],
            colour_b: [1.0; 3],
            intensity: 1.0,
            bounds: ([5.0, 0.0, 0.0], 2.0),
            owner: None,
            definition_kind: 0,
            volume: None,
            view_eligible: Some(true),
            priority: Some(1.0 + k as f32),
            weight: 1.0,
            gel_bitmap: None,
            gel_shader: None,
            constants: None,
        }),
        ..Default::default()
    };
    let mut b = SceneBuilder::default();
    b.begin(SceneId::default());
    b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
    b.add_light_candidates((0..20).map(light).collect()).unwrap();
    let scene = b.seal(Stamp::default()).expect("a scene");
    let at = SlotAt { slot: Slot::Opaque, view: 0 };
    Frame {
        scene,
        ops: vec![clear([0.0, 0.0, 0.0, 1.0]), FrameOp::Stage { slot: at, stage: Box::new(EThree { draws: stage_draws }) }],
        present: Present::Guest { image: None, reference: false },
        readback: None,
        observe: None,
        projection_factor: None,
        particles: None,
    }
}

/// Evolved draws the fog grid too (`volumes::runs`), a stage and a draw of
/// its own over the ground; these tests count the lights' stages and read the
/// ground's grey, so they turn the grid off (`vol.on` 0).
fn no_fog() {
    native_render::volumes::set_on(0.0);
}

/// Lighting Vibey is drawn: the walk chooses the sixteen highest of twenty
/// candidates for the view (the guest drew the five highest, so eleven lie
/// beyond it), counts the draws of the stages only a Vibey frame records,
/// and draws none of them, and reports no Vibey section, under Retail. The
/// scene and its hash are the same either way.
#[test]
fn vibey_reports_its_choice_of_sixteen_lights_from_twenty() {
    no_fog();
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let mut f = lit_frame(3);
    let retail = renderer.capture_frame_with(&mut f, (640, 480), native_render::RenderOptions::default());
    let vibey = native_render::RenderOptions { lighting: Lighting::Dynamic, ..Default::default() };
    let drawn = renderer.capture_frame_with(&mut f, (640, 480), vibey);
    assert_eq!(retail.report.vibey, None);
    assert_eq!((retail.report.stages, retail.report.draws), (0, 0), "a Vibey-only stage is not drawn under Retail");
    let counts = drawn.report.vibey.expect("a Vibey section");
    assert_eq!(
        (counts.lights_lit, counts.lights_over_cap, counts.lights_beyond_guest, counts.first_person_lights),
        (16, 4, 11, 8)
    );
    assert_eq!(counts.light_draws, 3);
    assert_eq!((drawn.report.stages, drawn.report.draws), (1, 3));
    assert_eq!(retail.scene_hash, drawn.scene_hash, "the scene does not know the lighting");
    assert_eq!(retail.rgba, drawn.rgba);
}

/// A stage of a cone's sequence or of its unshadowed draw, drawn in Vibey
/// frames alone, that draws `draws` times.
struct ConeStage {
    cones: native_render::stage::Cones,
    draws: usize,
    only: Option<Lighting>,
}

impl Stage for ConeStage {
    fn name(&self) -> &'static str {
        "lights"
    }
    fn lighting_only(&self) -> Option<Lighting> {
        self.only
    }
    fn cones(&self) -> Option<native_render::stage::Cones> {
        Some(self.cones)
    }
    fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: self.draws, passes: 0, commands: Box::new(|_| {}) })
    }
}

/// One game view, lit by a sphere and by a cone the guest did not draw
/// whose content flagged its shadow off (definition bit 3), over a grey
/// ground: the cone's sequence (a gated clear that darkens the ground, and a
/// stage of two draws), its unshadowed draw (a stage of one), and the marks
/// of a cone drawn and one kept.
fn cone_frame() -> Frame {
    use native_render::stage::{ConeMark, Cones};
    let scene = cone_scene(|_| {});
    let at = SlotAt { slot: Slot::Opaque, view: 0 };
    Frame {
        scene,
        ops: vec![
            clear([0.5, 0.5, 0.5, 1.0]),
            FrameOp::OnCones(Box::new(clear([0.0, 0.0, 0.0, 1.0]))),
            FrameOp::Stage { slot: at, stage: Box::new(ConeStage { cones: Cones::Shadowed, draws: 2, only: Some(Lighting::Dynamic) }) },
            FrameOp::Stage { slot: at, stage: Box::new(ConeStage { cones: Cones::Unshadowed, draws: 1, only: Some(Lighting::Dynamic) }) },
            FrameOp::Cone(ConeMark::Drawn),
            FrameOp::Cone(ConeMark::Kept),
        ],
        present: Present::Guest { image: None, reference: false },
        readback: None,
        observe: None,
        projection_factor: None,
        particles: None,
    }
}

/// The scene of [`cone_frame`]: a sphere and a cone, `edit` applied to the
/// cone.
fn cone_scene(edit: impl FnOnce(&mut frame_scene::Light)) -> std::sync::Arc<frame_scene::FrameScene> {
    use frame_scene::{Light, LightCandidate, LightVolume, RenderCamera, ViewKey, ViewKind};
    let camera = RenderCamera {
        position: [0.0; 3],
        forward: [1.0, 0.0, 0.0],
        up: [0.0, 0.0, 1.0],
        fov: 1.5,
        projection_xy: None,
        viewport: [0, 0, 480, 640],
        near: 0.1,
        far: 100.0,
    };
    let sphere = |k: u32| Light {
        handle: 2 << 16 | k,
        definition_flags: native_render::cone_shadows::NO_SHADOW,
        candidate: Some(LightCandidate {
            position: [0.0, 0.0, 10.0],
            forward: [0.0, 0.0, -1.0],
            up: [1.0, 0.0, 0.0],
            colour_a: [1.0; 3],
            colour_b: [1.0; 3],
            intensity: 1.0,
            bounds: ([0.0, 0.0, 5.0], 8.0),
            owner: None,
            definition_kind: 0,
            volume: Some(LightVolume::Sphere { origin: [0.0, 0.0, 10.0], radius: 4.0 }),
            view_eligible: Some(true),
            priority: Some(10.0),
            weight: 1.0,
            gel_bitmap: None,
            gel_shader: None,
            constants: None,
        }),
        ..Default::default()
    };
    let mut cone = sphere(1);
    if let Some(c) = cone.candidate.as_mut() {
        c.definition_kind = native_render::cone_shadows::FRUSTUM;
        c.priority = Some(5.0);
        c.volume = Some(LightVolume::Projected {
            kind: native_render::cone_shadows::FRUSTUM,
            origin: [0.0, 0.0, 11.0],
            axis: [0.0, 0.0, -1.0],
            near: 0.0,
            far: 10.0,
            far_extent: [5.0, 5.0],
        });
    }
    edit(&mut cone);
    let mut b = SceneBuilder::default();
    b.begin(SceneId::default());
    b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
    // The sphere scores higher and is lit first: it never takes a slot.
    b.add_light_candidates(vec![sphere(0), cone]).unwrap();
    b.seal(Stamp::default()).expect("a scene")
}

/// Shadows Ultra under Vibey draws a cone's shadow sequence, and not its
/// unshadowed light; Retail lighting and Vibey with High shadows draw the
/// unshadowed light alone and leave the ground as it was. The sequence here
/// is invented (a clear that darkens the ground): the cone's own passes are
/// `native_lights_glue::host`'s. The marks count in Ultra only, the scene is
/// the same at every option, and the choice's counters name the flagged-off
/// cone and not the sphere.
#[test]
fn a_no_shadow_cone_shadows_the_ground_in_vibey_and_not_in_retail() {
    no_fog();
    use native_render::options::Shadows;
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let mut f = cone_frame();
    let with = |lighting, shadows| native_render::RenderOptions { lighting, shadows, ..Default::default() };
    let retail = renderer.capture_frame_with(&mut f, (640, 480), with(Lighting::Retail, Shadows::Ultra));
    let high = renderer.capture_frame_with(&mut f, (640, 480), with(Lighting::Dynamic, Shadows::High));
    let ultra = renderer.capture_frame_with(&mut f, (640, 480), with(Lighting::Dynamic, Shadows::Ultra));

    let grey = |c: &native_render::frame_graph::CapturedFrame| c.rgba.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2] && p[0] > 100);
    assert!(grey(&retail), "Retail lighting: the ground stays grey");
    assert_eq!(retail.report.vibey, None);
    assert_eq!((retail.report.stages, retail.report.draws), (0, 0), "no stage of the cone's draws in Retail");
    assert_eq!(high.rgba, retail.rgba, "Vibey with High shadows: the ground stays grey");
    assert_eq!((high.report.stages, high.report.draws), (1, 1), "the unshadowed light alone");
    let counts = high.report.vibey.expect("a Vibey section");
    assert_eq!((counts.cones_shadowed, counts.cones_drawn, counts.cones_kept), (0, 0, 0), "the marks count in Ultra alone");

    assert!(ultra.rgba.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]), "Ultra: the cone's sequence darkens the ground");
    assert_eq!((ultra.report.stages, ultra.report.draws), (1, 2), "the sequence alone, not the unshadowed light");
    let counts = ultra.report.vibey.expect("a Vibey section");
    assert_eq!(
        (counts.cones_shadowed, counts.cones_flagged_off, counts.flashlight_shadowed, counts.shadows_over_cap),
        (1, 1, 0, 0),
        "the flagged-off cone takes a slot and the sphere never does"
    );
    assert_eq!((counts.cones_drawn, counts.cones_kept), (1, 1));
    assert_eq!(counts.light_draws, 2);
    assert_eq!(retail.scene_hash, ultra.scene_hash, "the scene does not know the option");
}

mod reflections_full {
    //! Reflections: Full (docs/engine/native-render/post/graphics-options.md, "Slices" 8):
    //! the colour and depth are copied before each view's first layer-8
    //! stage, which then sees the copies; Retail and Planar copy nothing
    //! and give no stage copies.

    use std::sync::{Arc, Mutex};

    use super::*;
    use frame_scene::{RenderCamera, ViewKey, ViewKind};
    use gfx::external::ReflectionCopies;
    use native_render::options::{Reflections, RenderOptions};

    type Held = Arc<Mutex<Vec<(u8, Option<ReflectionCopies>)>>>;

    /// A stage of retail layer `layer`, keeping the copies it is given.
    struct Layer {
        layer: u8,
        held: Held,
    }

    impl Stage for Layer {
        fn name(&self) -> &'static str {
            "layers"
        }
        fn layer(&self) -> Option<u8> {
            Some(self.layer)
        }
        fn marches(&self) -> bool {
            self.layer == 8
        }
        fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            self.held.lock().unwrap().push((self.layer, t.reflections.clone()));
            StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
        }
    }

    fn view_frame(held: &Held) -> Frame {
        let camera = RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.5,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        };
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        let scene = b.seal(Stamp::default()).expect("a scene");
        let at = SlotAt { slot: Slot::Opaque, view: 0 };
        let layer = |layer| FrameOp::Stage { slot: at, stage: Box::new(Layer { layer, held: Arc::clone(held) }) };
        Frame {
            scene,
            ops: vec![
                FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
                clear([1.0, 0.0, 0.0, 1.0]),
                layer(7),
                layer(8),
            ],
            present: Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: None,
            particles: None,
        }
    }

    /// The first `len` bytes of `buffer`.
    fn read_buffer(ctx: &GfxContext, buffer: &wgpu::Buffer, len: u64) -> Vec<u8> {
        let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, 0, &out, 0, len);
        ctx.queue.submit([encoder.finish()]);
        let slice = out.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        
        slice.get_mapped_range().expect("mapped").to_vec()
    }

    /// Retail and Planar give no stage copies and record two stages; Full
    /// records the copy between layer 7 and layer 8, holds the scene's
    /// colour (the clear's red) in it, and gives every scene stage the
    /// same textures.
    #[test]
    fn full_copies_before_layer_8_and_the_other_rows_do_not() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let mut renderer = Renderer::new(ctx.clone(), (640, 480));
        for reflections in [Reflections::Retail, Reflections::Planar] {
            let held: Held = Arc::new(Mutex::new(Vec::new()));
            let drawn = renderer.capture_frame_with(
                &mut view_frame(&held),
                (640, 480),
                RenderOptions { reflections, ..Default::default() },
            );
            assert_eq!(drawn.report.stages, 2, "{reflections:?}: no copy stage");
            assert!(held.lock().unwrap().iter().all(|(_, r)| r.is_none()), "{reflections:?}: no copies");
        }
        let held: Held = Arc::new(Mutex::new(Vec::new()));
        let drawn = renderer.capture_frame_with(
            &mut view_frame(&held),
            (640, 480),
            RenderOptions { reflections: Reflections::Full, ..Default::default() },
        );
        assert_eq!(drawn.report.stages, 3, "layer 7, the copy, layer 8");
        let held = held.lock().unwrap();
        assert_eq!(held.iter().map(|(l, r)| (*l, r.is_some())).collect::<Vec<_>>(), [(7, true), (8, true)]);
        let copies = held[1].1.clone().unwrap();
        assert_eq!((copies.colour_texture.width(), copies.colour_texture.height()), (640, 480));
        assert_eq!(copies.depth_texture.format(), wgpu::TextureFormat::Depth24PlusStencil8);
        let read = gfx::readback::read_texture(&ctx, &copies.colour_texture, wgpu::TextureAspect::All, 4, (640, 480));
        assert!(read.chunks(4).all(|p| p == [255, 0, 0, 255]), "the scene's colour before layer 8");
        // The march's uniform is the view's: the basis' forward row is the
        // camera's forward, and the depth scale is the far plane.
        let bytes = read_buffer(&ctx, &copies.view, shaders::psh::ssr::UNIFORM_SIZE as u64);
        let f = |at: usize| f32::from_le_bytes(bytes[4 * at..4 * at + 4].try_into().unwrap());
        assert_eq!([f(8), f(9), f(10)], [1.0, 0.0, 0.0]);
        assert_eq!(f(14), 100.0);
    }
}

/// The view's flashlight, a cone the guest drew unshadowed (its passes are
/// in the guest's frame, the content flagged its shadow off): the walk's
/// ops are what `native_lights_glue::host` pushes for it, the shadowed
/// sequence behind `OnCones` and `Stage::cones`, and the guest's pass gated
/// as the unshadowed draw. Under Vibey with Ultra the flashlight records its
/// sequence and no unshadowed draw, in slot 0 with the flashlight's tile;
/// under High, and under Retail lighting with Ultra, it records the
/// unshadowed draw alone, as it did before.
#[test]
fn a_guests_flashlight_is_shadowed_in_ultra_and_not_drawn_unshadowed() {
    no_fog();
    use native_render::cone_shadows::{self, Source};
    use native_render::options::Shadows;
    use native_render::stage::{ConeMark, Cones};
    let Ok(ctx) = GfxContext::headless() else { return };
    let mut renderer = Renderer::new(ctx, (640, 480));
    let scene = cone_scene(|cone| {
        cone.guest_selected = true;
        cone.definition_flags = native_render::light_choice::FIRST_PERSON_LIGHT | cone_shadows::NO_SHADOW;
    });
    let at = SlotAt { slot: Slot::Opaque, view: 0 };
    let mut f = Frame {
        scene: scene.clone(),
        ops: vec![
            clear([0.5, 0.5, 0.5, 1.0]),
            FrameOp::OnCones(Box::new(clear([0.0, 0.0, 0.0, 1.0]))),
            FrameOp::Stage { slot: at, stage: Box::new(ConeStage { cones: Cones::Shadowed, draws: 2, only: Some(Lighting::Dynamic) }) },
            // The guest's own pass: drawn in every lighting.
            FrameOp::Stage { slot: at, stage: Box::new(ConeStage { cones: Cones::Unshadowed, draws: 1, only: None }) },
            FrameOp::Cone(ConeMark::Drawn),
        ],
        present: Present::Guest { image: None, reference: false },
        readback: None,
        observe: None,
        projection_factor: None,
        particles: None,
    };
    let chosen = cone_shadows::choose(&scene, &native_render::light_choice::choose(&scene));
    let flashlight = chosen.cones.first().expect("the flashlight is chosen");
    assert!(flashlight.flashlight && flashlight.source == Source::Renderer, "a guest-unshadowed flashlight is the renderer's to shadow");
    assert_eq!(flashlight.slot, Some(0), "the flashlight takes slot 0");
    assert_eq!(flashlight.edge(1), cone_shadows::FLASHLIGHT_EDGE);

    let with = |lighting, shadows| native_render::RenderOptions { lighting, shadows, ..Default::default() };
    let retail = renderer.capture_frame_with(&mut f, (640, 480), with(Lighting::Retail, Shadows::Ultra));
    let high = renderer.capture_frame_with(&mut f, (640, 480), with(Lighting::Dynamic, Shadows::High));
    let ultra = renderer.capture_frame_with(&mut f, (640, 480), with(Lighting::Dynamic, Shadows::Ultra));

    assert_eq!((retail.report.stages, retail.report.draws), (1, 1), "Retail lighting: the unshadowed draw alone");
    assert_eq!((high.report.stages, high.report.draws), (1, 1), "High: the unshadowed draw alone");
    assert_eq!(high.rgba, retail.rgba);
    assert!(retail.rgba.chunks_exact(4).all(|p| p[0] == p[1] && p[1] == p[2] && p[0] > 100), "the ground stays grey");
    assert_eq!((ultra.report.stages, ultra.report.draws), (1, 2), "Ultra: the sequence, and no unshadowed draw");
    assert!(ultra.rgba.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]), "the sequence is drawn");
    let counts = ultra.report.vibey.expect("a Vibey section");
    assert_eq!((counts.cones_shadowed, counts.flashlight_shadowed, counts.cones_drawn, counts.cones_kept), (1, 1, 1, 0));
    assert_eq!(retail.scene_hash, ultra.scene_hash, "the scene does not know the option");
}

mod lakes {
    //! The lake mirrors (docs/engine/native-render/post/graphics-options.md,
    //! "Reflections"): a view whose layer 8 draws a water plane gets, under
    //! Planar and Full, its opaque stages and its sky drawn again under its
    //! camera reflected about the plane, into a target of the scene's size
    //! before its layer 8, which then reads the mirror; Retail draws none.

    use std::sync::{Arc, Mutex};

    use super::*;
    use frame_scene::{RenderCamera, ViewKey, ViewKind};
    use gfx::external::ReflectionCopies;
    use native_render::options::{Reflections, RenderOptions};
    use native_render::world::{Aabb, WaterPlane};

    #[derive(Clone, Debug)]
    struct Seen {
        stage: &'static str,
        mirrored: bool,
        size: (u32, u32),
        guest_size: (u32, u32),
        c0: [f32; 4],
        w_lo: Option<f32>,
        copies: Option<ReflectionCopies>,
    }

    struct Logged {
        name: &'static str,
        mirrors: bool,
        sky: bool,
        layer: Option<u8>,
        water: Vec<WaterPlane>,
        seen: Arc<Mutex<Vec<Seen>>>,
    }

    impl Logged {
        fn note(&self, mirrored: bool, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.seen.lock().unwrap().push(Seen {
                stage: self.name,
                mirrored,
                size: t.size,
                guest_size: v.guest_size,
                c0: v.constants[0],
                w_lo: v.w_clip.map(|(r, _)| r[0]),
                copies: t.reflections.clone(),
            });
            StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
        }
    }

    impl Stage for Logged {
        fn name(&self) -> &'static str {
            self.name
        }
        fn layer(&self) -> Option<u8> {
            self.layer
        }
        fn pass(&self) -> Option<native_render::passes::Pass> {
            self.sky.then_some(native_render::passes::Pass::Sky)
        }
        fn mirrors(&self) -> bool {
            self.mirrors
        }
        fn water_planes(&self) -> Vec<WaterPlane> {
            self.water.clone()
        }
        fn record(&mut self, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.note(false, t, v)
        }
        fn record_mirrored(&mut self, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.note(true, t, v)
        }
    }

    /// The camera 10 units above a lake at z 0, looking down at it.
    fn lake_frame(seen: &Arc<Mutex<Vec<Seen>>>) -> Frame {
        water_frame(seen, "layer 8", 8)
    }

    /// [`lake_frame`] with the water drawn by the stage `name` of `layer`
    /// (a pool's layer 15) and no other stage of that layer.
    fn water_frame(seen: &Arc<Mutex<Vec<Seen>>>, name: &'static str, water_layer: u8) -> Frame {
        let camera = RenderCamera {
            position: [0.0, 0.0, 10.0],
            forward: [1.0, 0.0, -1.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 1000.0,
        };
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera).unwrap();
        let scene = b.seal(Stamp::default()).expect("a scene");
        let water = WaterPlane { height: 0.0, bounds: Aabb { min: [0.0, -100.0, 0.0], max: [200.0, 100.0, 0.0] } };
        let stage = |slot, name, mirrors, sky, layer, water: Vec<WaterPlane>| FrameOp::Stage {
            slot: SlotAt { slot, view: 0 },
            stage: Box::new(Logged { name, mirrors, sky, layer, water, seen: Arc::clone(seen) }),
        };
        Frame {
            scene,
            ops: vec![
                FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
                clear([0.0, 0.0, 0.0, 1.0]),
                stage(Slot::Opaque, "world", true, false, Some(3), Vec::new()),
                stage(Slot::Opaque, "layer 7", false, false, Some(7), Vec::new()),
                stage(Slot::Opaque, name, false, false, Some(water_layer), vec![water]),
                stage(Slot::AfterLights, "sky", true, true, None, Vec::new()),
            ],
            present: Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: None,
            particles: None,
        }
    }

    fn drawn(ctx: &GfxContext, reflections: Reflections) -> Vec<Seen> {
        drawn_with(ctx, reflections, "layer 8", 8)
    }

    fn drawn_with(ctx: &GfxContext, reflections: Reflections, name: &'static str, water_layer: u8) -> Vec<Seen> {
        let mut renderer = Renderer::new(ctx.clone(), (640, 480));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut frame = water_frame(&seen, name, water_layer);
        renderer.capture_frame_with(&mut frame, (640, 480), RenderOptions { reflections, ..Default::default() });
        seen.lock().unwrap().clone()
    }

    fn names(seen: &[Seen]) -> Vec<(&'static str, bool)> {
        seen.iter().map(|s| (s.stage, s.mirrored)).collect()
    }

    fn uniform(ctx: &GfxContext, copies: &ReflectionCopies) -> Vec<f32> {
        let len = shaders::psh::ssr::UNIFORM_SIZE as u64;
        let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&copies.view, 0, &out, 0, len);
        ctx.queue.submit([encoder.finish()]);
        let slice = out.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        let bytes = slice.get_mapped_range().expect("mapped").to_vec();
        bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    /// Retail: no mirror, and layer 8 has no march's group.
    #[test]
    fn retail_draws_no_lake_mirror() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let seen = drawn(&ctx, Reflections::Retail);
        assert_eq!(names(&seen), [("world", false), ("layer 7", false), ("layer 8", false), ("sky", false)]);
        assert!(seen[2].copies.is_none());
    }

    /// Planar and Full: after layer 7, the world and then the sky draw
    /// again under the view reflected about the water, on a target of the
    /// scene's size at the view's guest size, with the oblique clip; layer
    /// 8 then binds that mirror and its view's lake row (one mirror, at
    /// the water's height, the camera's height).
    #[test]
    fn planar_and_full_mirror_the_lake_before_layer_8() {
        let Ok(ctx) = GfxContext::headless() else { return };
        for reflections in [Reflections::Planar, Reflections::Full] {
            let seen = drawn(&ctx, reflections);
            assert_eq!(
                names(&seen),
                [("world", false), ("layer 7", false), ("world", true), ("sky", true), ("layer 8", false), ("sky", false)],
                "{reflections:?}"
            );
            let (view, mirror) = (&seen[0], &seen[2]);
            assert_eq!(mirror.size, (640, 480), "the scene's size");
            assert_eq!(mirror.guest_size, view.guest_size, "the view's guest size");
            let c = view.c0;
            assert_eq!(mirror.c0, [c[0], c[1], -c[2], c[3]], "the view's x row through the reflection about z = 0");
            assert_eq!(mirror.w_lo, Some(native_render::frame_graph::mirror::OBLIQUE_LO));
            assert!(mirror.copies.is_none(), "a mirror's stages march nothing");
            let copies = seen[4].copies.clone().expect("layer 8 reads the march's group");
            assert_eq!((copies.mirrors[0].texture().width(), copies.mirrors[0].texture().height()), (640, 480));
            let u = uniform(&ctx, &copies);
            assert_eq!((u[30], u[32], u[34]), (10.0, 0.0, 1.0), "{reflections:?}: the camera's height, the water's, one mirror");
            if reflections == Reflections::Planar {
                assert_eq!(u[20], 0.0, "Planar marches no steps");
            }
        }
    }

    /// A pool in layer 15 with no layer 8 in the view: under Planar and
    /// Full its mirror (the world and the sky under the reflected view) is
    /// drawn before the pool's stage, which binds it with the view's lake
    /// row; Retail draws none and binds no group.
    #[test]
    fn a_pool_in_layer_15_is_mirrored_before_it() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let retail = drawn_with(&ctx, Reflections::Retail, "pool", 15);
        assert_eq!(names(&retail), [("world", false), ("layer 7", false), ("pool", false), ("sky", false)]);
        assert!(retail[2].copies.is_none());
        for reflections in [Reflections::Planar, Reflections::Full] {
            let seen = drawn_with(&ctx, reflections, "pool", 15);
            assert_eq!(
                names(&seen),
                [("world", false), ("layer 7", false), ("world", true), ("sky", true), ("pool", false), ("sky", false)],
                "{reflections:?}"
            );
            let copies = seen[4].copies.clone().expect("the pool reads the march's group");
            let u = uniform(&ctx, &copies);
            assert_eq!((u[30], u[32], u[34]), (10.0, 0.0, 1.0), "{reflections:?}: the camera's height, the water's, one mirror");
        }
    }
}

mod probe {
    //! The live environment probe (docs/engine/native-render/post/graphics-options.md,
    //! "Reflections", "The probe"): under Full in a campaign, before the
    //! view's layer 8, its opaque world and sky are drawn again into the
    //! probe's six faces, the probe's cube is bound to layer 8 and the
    //! view's probe row says it is drawn; a multiplayer game and Retail
    //! draw none.

    use std::sync::{Arc, Mutex};

    use super::*;
    use frame_scene::{RenderCamera, ViewKey, ViewKind};
    use gfx::external::ReflectionCopies;
    use native_render::frame_graph::probe::{RADIUS, SIZE};
    use native_render::options::{Reflections, RenderOptions};

    const RED: [u8; 4] = [255, 0, 0, 255];
    const GREY: [u8; 4] = [64, 64, 64, 255];

    #[derive(Clone, Debug, Default)]
    struct Log {
        /// Each replay of a stage: its name.
        replays: Vec<&'static str>,
        /// What layer 8 was given.
        copies: Option<ReflectionCopies>,
    }

    /// The world: a red box fills everything behind the camera (world
    /// -x); a probe face that looks that way is red, every other grey.
    /// The sky: a stage that mirrors and draws nothing. Layer 8: keeps the
    /// copies.
    struct Logged {
        name: &'static str,
        layer: Option<u8>,
        sky: bool,
        log: Arc<Mutex<Log>>,
    }

    fn no_work() -> StageWork {
        StageWork::Encoded(ExternalEncoded { ranges: 1, draws: 0, passes: 0, commands: Box::new(|_| {}) })
    }

    impl Stage for Logged {
        fn name(&self) -> &'static str {
            self.name
        }
        fn layer(&self) -> Option<u8> {
            self.layer
        }
        fn pass(&self) -> Option<native_render::passes::Pass> {
            self.sky.then_some(native_render::passes::Pass::Sky)
        }
        fn marches(&self) -> bool {
            self.layer == Some(8)
        }
        fn mirrors(&self) -> bool {
            self.layer != Some(8)
        }
        fn record(&mut self, t: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            if self.layer == Some(8) {
                self.log.lock().unwrap().copies = t.reflections.clone();
            }
            no_work()
        }
        fn record_mirrored(&mut self, t: &ExternalAttachments, v: &ViewInputs) -> StageWork {
            self.log.lock().unwrap().replays.push(self.name);
            if self.sky {
                return no_work();
            }
            // `c[6]` is the face camera's back: +x for a face looking at -x.
            let behind = v.constants[6][0] > 0.5;
            let [r, g, b, a] = if behind { RED } else { GREY }.map(|c| f64::from(c) / 255.0);
            let colour = t.color.clone();
            StageWork::Encoded(ExternalEncoded {
                ranges: 1,
                draws: 0,
                passes: 0,
                commands: Box::new(move |encoder| {
                    let _ = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("test probe face"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: None,
                            ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r, g, b, a }), store: wgpu::StoreOp::Store },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                }),
            })
        }
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [3.0, 2.0, 1.0],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.2,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.1,
            far: 100.0,
        }
    }

    fn frame(log: &Arc<Mutex<Log>>, campaign: bool) -> Frame {
        let mut b = SceneBuilder::default();
        b.begin(SceneId::default());
        b.set_campaign(campaign).unwrap();
        b.open_view(ViewKey { kind: ViewKind::Game, player: 0, view: 0 }, camera()).unwrap();
        let scene = b.seal(Stamp::default()).expect("a scene");
        let stage = |slot, name, layer, sky| FrameOp::Stage {
            slot: SlotAt { slot, view: 0 },
            stage: Box::new(Logged { name, layer, sky, log: Arc::clone(log) }),
        };
        Frame {
            scene,
            ops: vec![
                FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
                clear([0.0, 0.0, 0.0, 1.0]),
                stage(Slot::Opaque, "world", Some(3), false),
                stage(Slot::Opaque, "layer 8", Some(8), false),
                stage(Slot::AfterLights, "sky", None, true),
            ],
            present: Present::Guest { image: None, reference: false },
            readback: None,
            observe: None,
            projection_factor: None,
            particles: None,
        }
    }

    fn drawn(ctx: &GfxContext, reflections: Reflections, campaign: bool) -> Log {
        let mut renderer = Renderer::new(ctx.clone(), (640, 480));
        let log = Arc::new(Mutex::new(Log::default()));
        renderer.capture_frame_with(&mut frame(&log, campaign), (640, 480), RenderOptions { reflections, ..Default::default() });
        log.lock().unwrap().clone()
    }

    /// Reads `len` bytes the copy `copy` puts in a mappable buffer.
    fn read(ctx: &GfxContext, len: u64, copy: impl FnOnce(&mut wgpu::CommandEncoder, &wgpu::Buffer)) -> Vec<u8> {
        let out = ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: len,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = ctx.device.create_command_encoder(&Default::default());
        copy(&mut encoder, &out);
        ctx.queue.submit([encoder.finish()]);
        let slice = out.slice(..);
        slice.map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        ctx.device.poll(wgpu::PollType::wait_indefinitely()).expect("poll");
        slice.get_mapped_range().expect("mapped").to_vec()
    }

    /// Texel `at` of `face` of the cube at level 0.
    fn texel(ctx: &GfxContext, cube: &wgpu::Texture, face: u32, at: (u32, u32)) -> [u8; 4] {
        let bytes = read(ctx, 256, |encoder, out| {
            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: cube,
                    mip_level: 0,
                    origin: wgpu::Origin3d { x: at.0, y: at.1, z: face },
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: out,
                    layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(256), rows_per_image: Some(1) },
                },
                wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            );
        });
        [bytes[0], bytes[1], bytes[2], bytes[3]]
    }

    fn uniform(ctx: &GfxContext, copies: &ReflectionCopies) -> Vec<f32> {
        let len = shaders::psh::ssr::UNIFORM_SIZE as u64;
        let bytes = read(ctx, len, |encoder, out| encoder.copy_buffer_to_buffer(&copies.view, 0, out, 0, len));
        bytes.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }

    /// Full in a campaign: a new probe draws all six faces (the world, then
    /// the sky, each face) before layer 8; the box behind the camera is in
    /// the face a reflection pointing back reads (world -x, the cube's -x
    /// with z turned: face 1), not in the one ahead; layer 8 binds the
    /// probe's cube and the view's row says it is drawn, at the camera.
    #[test]
    fn full_in_a_campaign_draws_the_box_behind_the_camera_into_the_probe() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let log = drawn(&ctx, Reflections::Full, true);
        assert_eq!(log.replays.len(), 12, "six faces, the world and the sky each: {:?}", log.replays);
        assert!(log.replays.chunks(2).all(|f| f == ["world", "sky"]), "{:?}", log.replays);
        let copies = log.copies.expect("layer 8 reads the march's group");
        let cube = copies.probe.texture();
        assert_eq!((cube.width(), cube.height(), cube.depth_or_array_layers()), (SIZE, SIZE, 6));
        assert_eq!(texel(&ctx, cube, 1, (SIZE / 2, SIZE / 2)), RED, "behind the camera");
        assert_eq!(texel(&ctx, cube, 0, (SIZE / 2, SIZE / 2)), GREY, "ahead");
        let u = uniform(&ctx, &copies);
        assert_eq!(&u[36..44], &[3.0, 2.0, 1.0, 1.0, 3.0, 2.0, 1.0, RADIUS], "the camera, drawn; the centre, the radius");
    }

    /// A multiplayer game under Full draws no face and its row says no
    /// probe: the objects keep the material's cube. Retail draws none and
    /// binds no group.
    #[test]
    fn multiplayer_and_retail_draw_no_probe() {
        let Ok(ctx) = GfxContext::headless() else { return };
        let multiplayer = drawn(&ctx, Reflections::Full, false);
        assert!(multiplayer.replays.is_empty(), "{:?}", multiplayer.replays);
        let copies = multiplayer.copies.expect("Full still marches");
        assert_eq!(uniform(&ctx, &copies)[39], 0.0, "no probe drawn");
        let retail = drawn(&ctx, Reflections::Retail, true);
        assert!(retail.replays.is_empty() && retail.copies.is_none());
    }
}
