//! The frame graph (docs/engine/native-render/native-renderer.md, "How a frame
//! flows"): walks a [`Frame`]'s ops in order on [`Targets`]. A bind sets
//! the attachments, a clear and a copy are their own commands, and each
//! [`Stage`] records on the bound attachments with its view's inputs. The
//! graph adds its own stages: the object shadows after each game view's
//! last opaque op ([`shadows`]), and after each game view's last op the GPU
//! particles ([`particles`]), the contrails and effect quads ([`ribbons`]), the Forge monitors' bodies ([`bodies`]),
//! the stages a game crate adds ([`game_stages`]) and the marker skin ([`markers`]).
//!
//! A display frame between ticks ([`display_rate`]) is the newer frame
//! drawn again with each view's camera blended from the frame before.

pub mod display_rate;
mod face_accumulation;
pub mod observe;
pub(crate) mod bodies;
mod exposure;
pub mod game_stages;
pub mod lake;
mod markers;
pub mod mirror;
pub mod probe;
pub mod particles;
pub mod reflections;
mod ribbons;
mod shadows;
mod stereo_run;
pub mod targets;
pub mod sky_stage;

use std::collections::HashMap;

use frame_scene::{D24_SCALE, FrameScene, RenderCamera, SceneId, ViewKind, summary_hash};
use frame_types::{Slot, SlotAt, TargetRef};
use gfx::Clear;
use gfx::external::{ExternalAttachments, ExternalDraws, TargetCopy};

use crate::masked_clear;
use crate::options::{AntiAliasing, Glamour, Reflections, RenderOptions};
use crate::program::ViewInputs;
use crate::stage::{Frame, FrameOp, Stage, StageWork};
pub use observe::{DrawNote, Observe, Snapshot, WalkObserver};
pub use targets::{GUEST, Target, Targets};

/// What a draw of a frame submitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FrameReport {
    pub id: SceneId,
    /// The options the frame was drawn with.
    pub options: RenderOptions,
    /// Stages recorded, the graph's own included.
    pub stages: u32,
    pub draws: u64,
    pub render_passes: u64,
    pub submits: u64,
}

/// Pixels of a private draw, with the scene they came from.
pub struct CapturedFrame {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
    pub id: SceneId,
    pub scene_hash: u64,
    pub report: FrameReport,
}

/// Each game view's camera for one draw: the scene's own, or blended from
/// the scene before for a display frame; and the view's fog block words,
/// which its `c[12..17]` are made from with the camera drawn.
pub struct Cameras {
    eye_view: bool,
    views: Vec<(u8, RenderCamera)>,
    /// The same views' cameras as the scene was sealed with: what the
    /// tick's placements (a first-person weapon's effects) were made from.
    sealed: Vec<(u8, RenderCamera)>,
    fog: Vec<(u8, frame_scene::ViewFog)>,
    /// Each view's auxiliary rows as the scene was sealed with them, then
    /// as the display frame draws them, re-based onto its blended camera
    /// (`frame_scene::blend::Blended::aux_depth`); empty for a scene drawn
    /// as it is. A stage's draws copied the sealed rows at the plan
    /// ([`crate::stage::Stage::set_aux_depth`]).
    aux: Vec<(frame_scene::AuxDepth, frame_scene::AuxDepth)>,
    /// What the blend did to the views, objects, parts and lights; zero
    /// for a scene drawn as it is.
    pub counts: frame_scene::blend::BlendCounts,
}

impl Cameras {
    /// `b`'s cameras, blended from `a` by `alpha` when given.
    pub fn of(b: &FrameScene, from: Option<(&FrameScene, f32)>) -> Self {
        let blended = from.map(|(a, alpha)| frame_scene::blend::blend(a, b, alpha));
        Self::blended(b, blended.as_ref())
    }

    /// `b`'s cameras as `blended` (from [`frame_scene::blend::blend`] of
    /// `b`) has them, or `b`'s own.
    pub fn blended(b: &FrameScene, blended: Option<&frame_scene::blend::Blended>) -> Self {
        let counts = blended.map(|bl| bl.counts).unwrap_or_default();
        let views = b
            .views
            .iter()
            .enumerate()
            .filter(|(_, v)| v.key.kind == ViewKind::Game)
            .map(|(i, v)| {
                let camera = blended.and_then(|bl| bl.cameras.get(i).copied()).unwrap_or(v.camera);
                (v.key.view, camera)
            })
            .collect();
        let fog = b
            .views
            .iter()
            .filter(|v| v.key.kind == ViewKind::Game)
            .filter_map(|v| Some((v.key.view, v.view_fog?)))
            .collect();
        let sealed = b
            .views
            .iter()
            .filter(|v| v.key.kind == ViewKind::Game)
            .map(|v| (v.key.view, v.camera))
            .collect();
        let aux = blended
            .map(|bl| {
                b.views.iter().zip(&bl.aux_depth).filter_map(|(v, drawn)| Some((v.aux_depth?, (*drawn)?))).collect()
            })
            .unwrap_or_default();
        Self { views, sealed, fog, aux, counts, eye_view: false }
    }

    /// The views' auxiliary rows, sealed then drawn ([`Self::aux`]).
    pub fn aux_swaps(&self) -> &[(frame_scene::AuxDepth, frame_scene::AuxDepth)] {
        &self.aux
    }

    /// The view's camera as the scene was sealed, before any blend or head
    /// look: the one a first-person system's births are placed from.
    pub fn sealed(&self, view: u8) -> Option<RenderCamera> {
        self.sealed.iter().find(|(v, _)| *v == view).map(|(_, c)| *c)
    }

    /// Each view's viewport in the game's pixels ([`guest_rect`]), for
    /// [`view_window`]; a view whose camera has none is left out.
    pub(crate) fn windows(&self) -> Vec<(u8, (u32, u32, u32, u32))> {
        self.views.iter().filter_map(|(v, c)| Some((*v, guest_rect(c)?))).collect()
    }

    /// The view's fog block words; `None` for a view with none.
    pub fn view_fog(&self, view: u8) -> Option<frame_scene::ViewFog> {
        self.fog.iter().find(|(v, _)| *v == view).map(|(_, f)| *f)
    }

    /// The view's `c[12..17]` for its camera as drawn
    /// ([`frame_scene::ViewFog::constants`]); `None` for a view with no
    /// fog block.
    pub fn fog_constants(&self, view: u8) -> Option<[[f32; 4]; frame_scene::view_fog::REGISTERS]> {
        let camera = self.get(view)?;
        let (_, fog) = self.fog.iter().find(|(v, _)| *v == view)?;
        Some(fog.constants(camera.position, camera.forward))
    }

    /// The `c[12..17]` the hardware holds when `view` draws. The view
    /// setup uploads them only for a view with a fog block (`0x00013445`,
    /// a call guarded by the view's atmosphere byte, `[view + 0x26c]`;
    /// `0x00025a10` is its one caller's upload), so a view without one
    /// draws with the registers the nearest earlier view of the frame
    /// left, and zeros when none did.
    pub fn fog_registers(&self, view: u8) -> [[f32; 4]; frame_scene::view_fog::REGISTERS] {
        let mut held = [[0.0; 4]; frame_scene::view_fog::REGISTERS];
        for (v, _) in &self.views {
            if let Some(fog) = self.fog_constants(*v) {
                held = fog;
            }
            if *v == view {
                break;
            }
        }
        held
    }

    pub fn get(&self, view: u8) -> Option<RenderCamera> {
        self.views.iter().find(|(v, _)| *v == view).map(|(_, c)| *c)
    }

    pub(crate) fn set(&mut self, view: u8, camera: RenderCamera) {
        if let Some((_, current)) = self.views.iter_mut().find(|(v, _)| *v == view) {
            *current = camera;
        }
    }

    /// Puts `view`'s camera at `position` looking along `forward` with
    /// `up`, keeping its lens, viewport and clip planes
    /// (`head_present::placed`, the editor's live camera). `false` when the
    /// table holds no such view or the camera is already there.
    pub fn place(&mut self, view: u8, position: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> bool {
        let Some((_, camera)) = self.views.iter_mut().find(|(v, _)| *v == view) else {
            return false;
        };
        let placed = RenderCamera { position, forward, up, ..*camera };
        let moved = placed != *camera;
        *camera = placed;
        moved
    }

    /// Turns `view`'s camera on the spot by (`yaw`, `pitch`), as
    /// [`RenderCamera::turned`] does (`head_present`'s present-rate
    /// refresh). `false` when the table holds no such view, or the turn
    /// is a zero or unusable one the camera keeps.
    pub fn turn(&mut self, view: u8, yaw: f32, pitch: f32) -> bool {
        let Some((_, camera)) = self.views.iter_mut().find(|(v, _)| *v == view)
        else {
            return false;
        };
        let turned = camera.turned(yaw, pitch);
        let moved = turned != *camera;
        *camera = turned;
        moved
    }

    /// Every game view's camera as drawn, in the scene's order.
    pub fn drawn(&self) -> Vec<RenderCamera> {
        self.views.iter().map(|(_, c)| *c).collect()
    }
}

/// A game view's viewport in the game's pixels, `(x, y, width, height)`,
/// for a usable camera.
pub(crate) fn guest_rect(camera: &RenderCamera) -> Option<(u32, u32, u32, u32)> {
    if !camera.is_usable() {
        return None;
    }
    let [top, left, bottom, right] = camera.viewport.map(|x| u32::try_from(x).unwrap_or(0));
    let width = right.checked_sub(left).filter(|&w| w > 0)?;
    let height = bottom.checked_sub(top).filter(|&h| h > 0)?;
    Some((left, top, width, height))
}

/// `rect` in the game's pixels as a viewport on a target of `size`.
pub fn texel_viewport(rect: (u32, u32, u32, u32), size: (u32, u32)) -> [f32; 4] {
    let (kx, ky) = (size.0 as f32 / GUEST.0 as f32, size.1 as f32 / GUEST.1 as f32);
    let (x, y, w, h) = rect;
    [x as f32 * kx, y as f32 * ky, w as f32 * kx, h as f32 * ky]
}

/// For each game view with stages, the index of its last stage whose slot
/// passes `keep`: where a graph stage of that view goes.
pub(crate) fn last_stages(ops: &[FrameOp], keep: impl Fn(Slot) -> bool) -> Vec<(usize, u8)> {
    let mut out: Vec<(usize, u8)> = Vec::new();
    for (i, op) in ops.iter().enumerate() {
        let FrameOp::Stage { slot, .. } = op else { continue };
        if !keep(slot.slot) {
            continue;
        }
        match out.iter_mut().find(|(_, v)| *v == slot.view) {
            Some(last) => last.0 = i,
            None => out.push((i, slot.view)),
        }
    }
    out
}

/// A view's place of the effects in its sorted list
/// (docs/engine/native-render/objects/native-particles.md, "The frame
/// graph's particle stage"): the list's maker puts it where the effects'
/// class comes (`layer_sort::effects_place`), and the view's particle and
/// early ribbon stages follow it ([`effects_anchors`]). It draws nothing;
/// it carries the transparent surfaces drawn before it, which the
/// particle stage draws into the surfaces' depth
/// ([`crate::surface_depth`]).
#[derive(Default)]
pub struct EffectsPlace {
    pub surfaces: Option<std::sync::Arc<dyn crate::surface_depth::SurfaceSource>>,
}

impl Stage for EffectsPlace {
    fn name(&self) -> &'static str {
        "effects place"
    }

    fn effects_place(&self) -> bool {
        true
    }

    fn surfaces(&self) -> Option<std::sync::Arc<dyn crate::surface_depth::SurfaceSource>> {
        self.surfaces.clone()
    }

    fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
        StageWork::Encoded(nothing())
    }
}

/// For each game view with a stage before its sorted transparents, the op
/// its effects (the particles, the early ribbons) follow and the slot they
/// take: the view's [`EffectsPlace`] in `Slot::Transparents` when its
/// sorted list has one, else its last stage before the sorted
/// transparents in `Slot::AfterLights`.
pub(crate) fn effects_anchors(ops: &[FrameOp], before: impl Fn(Slot) -> bool) -> Vec<(usize, u8, Slot)> {
    last_stages(ops, before)
        .into_iter()
        .map(|(last, view)| {
            let place = ops.iter().position(
                |op| matches!(op, FrameOp::Stage { slot, stage } if slot.view == view && stage.effects_place()),
            );
            match place {
                Some(i) => (i, view, Slot::Transparents),
                None => (last, view, Slot::AfterLights),
            }
        })
        .collect()
}

/// The clouds' stage, as `render.frame` lists it and the GPU timing
/// names it ([`Walk::note_clouds`]).
pub const CLOUDS_STAGE: &str = "clouds";
/// The mist's ([`Walk::mist`]).
pub const MIST_STAGE: &str = "mist";
/// The weather's ([`Walk::falling`]).
pub const WEATHER_STAGE: &str = "weather";

/// The op each game view's clouds follow, with the view: the view's last
/// stage before its sorted transparents (the anchor of the air,
/// [`sky_stage::before_transparents`]), so the clouds are in the scene's
/// colour before the air, the transparents, the screen effects, the
/// cinematic grade and bloom (all of the transparents slot or later), and
/// before Edge and Glamour. A view with no stage there takes its last stage.
pub(crate) fn cloud_anchors(ops: &[FrameOp]) -> Vec<(usize, u8)> {
    let early = last_stages(ops, sky_stage::before_transparents);
    last_stages(ops, Slot::in_game_view)
        .into_iter()
        .map(|(last, view)| (early.iter().find(|(_, v)| *v == view).map_or(last, |(i, _)| *i), view))
        .collect()
}

/// Whether the sky of game view `view` holds painted clouds the clouds with
/// depth stand in for ([`crate::stage::Stage::gives_clouds`]).
fn gives_clouds(ops: &[FrameOp], view: u8) -> bool {
    ops.iter().any(|op| match op {
        FrameOp::Stage { slot, stage } => slot.view == view && slot.slot.in_game_view() && stage.gives_clouds(),
        _ => false,
    })
}

/// `stages` as those of the sky's own (`name` is [`sky_stage::NAME`] or
/// [`sky_stage::REPLAY_NAME`]) and the rest, each in the order they came.
fn sky_first<T>(stages: Vec<T>, name: impl Fn(&T) -> &'static str) -> (Vec<T>, Vec<T>) {
    stages.into_iter().partition(|s| [sky_stage::NAME, sky_stage::REPLAY_NAME].contains(&name(s)))
}

/// The graph's own stages, by the index of the op they follow, in the
/// order they draw there.
fn graph_stages(
    frame: &Frame,
    cameras: &Cameras,
    options: &RenderOptions,
    lakes: &[lake::LakeMirror],
    probes: &[probe::ProbePlan],
    early: Option<&wgpu::Buffer>,
) -> HashMap<usize, Vec<(SlotAt, Box<dyn Stage>)>> {
    let Frame { ops, scene, .. } = frame;
    let mut after: HashMap<usize, Vec<(SlotAt, Box<dyn Stage>)>> = HashMap::new();
    let mut add = |stages: Vec<(usize, SlotAt, Box<dyn Stage>)>| {
        for (i, at, stage) in stages {
            after.entry(i).or_default().push((at, stage));
        }
    };
    // Glamour deepens the object shadows (`glamour::shadow_strength`).
    let glamour = options.glamour == Glamour::On;
    // A Halo 1 level's early rows go before each view's first stage; the
    // late rows (`reflection_copy`) before its layer 8.
    add(reflections::plan_early(ops, cameras, scene.halo1, reflections::march(), probes, early));
    add(reflections::plan(ops, cameras, *options, reflections::march(), lakes, probes));
    add(shadows::plan(ops, cameras, scene, options.shadows, options.lighting, crate::sun_world::cascades_live(), glamour));
    // The 3D sky's bodies and the sun's tint over the opaque surfaces, before
    // the particles and transparents at the same op.
    add(sky_stage::plan(ops, cameras, options.lighting));
    add(particles::plan(frame, cameras));
    add(ribbons::plan(ops, cameras, scene));
    add(bodies::plan(ops, cameras));
    add(game_stages::plan(ops, cameras));
    add(markers::plan(ops, cameras));
    after
}

/// The work of a graph stage with nothing to draw this frame.
pub fn nothing() -> gfx::external::ExternalEncoded {
    gfx::external::ExternalEncoded { ranges: 0, draws: 0, passes: 0, commands: Box::new(|_| {}) }
}

/// The device and arena one draw records with.
pub(crate) struct Gpu<'a> {
    pub ctx: &'a gfx::GfxContext,
    pub device: &'a wgpu::Device,
    pub queue: &'a wgpu::Queue,
    pub uploads: &'a gfx::ring::UploadPool,
    /// The ring of query sets that time this draw's stages.
    pub timer: &'a gfx::timing::StageTimer,
}

/// One draw of a frame: its encoder and upload arena. A stage's
/// persistent ranges are copied in draw order before its packets
/// ([`Walk::draws`]).
struct Walk<'a, 'g> {
    gpu: &'a Gpu<'g>,
    targets: &'a mut Targets,
    options: RenderOptions,
    encoder: wgpu::CommandEncoder,
    arena: gfx::ring::SubmissionUploads,
    bound: (TargetRef, TargetRef),
    report: FrameReport,
    watch: Watch,
    /// The ops this walk reached and the overrides it draws under, while
    /// `render.passes` is read or an override is set ([`crate::pass_tree`]).
    tree: Option<(crate::pass_tree::Recorder, crate::pass_tree::Overrides)>,
    /// This draw's slot in the timestamp ring; `None` where timing is not
    /// armed, the adapter has no timestamps or the ring is full.
    timing: Option<gfx::timing::ActiveFrame>,
    source: gfx::timing::Source,
    /// While a stereo draw's multiview run is walked
    /// ([`stereo_run`]): the two-layer targets its stages draw on, in
    /// place of the bound scene targets.
    stereo: Option<stereo_run::Attachments>,
    /// While a lake's mirror is drawn ([`Walk::lake_mirror`]): its colour
    /// and depth, in place of the bound targets.
    into_target: Option<(Target, Target)>,
    /// The game view whose far layer ([`Walk::far_stage`]) this walk last
    /// cleared: a view's far models draw on a layer cleared at its first.
    far_view: Option<u8>,
    /// The frame draws lake mirrors ([`lake`]): the scene's stages get the
    /// march's group (the view uniform and the mirrors) at any row.
    lakes: bool,
    /// The frame plans probes ([`probe`]): likewise, so a Halo 1 level's
    /// marked passes read their view's probe at Planar.
    probes: bool,
    /// The frame draws early rows (`reflections::plan_early`): a view's
    /// stages before its `reflection_copy` read them.
    early_frame: bool,
    /// What each view's early rows (`reflections::early_rows`) and late
    /// rows (the copy stage's) hold, which the marked draws are counted by
    /// (`reflections::marked_draws`).
    early_rows: Vec<(u8, reflections::Rows)>,
    late_rows: Vec<(u8, reflections::Rows)>,
    /// The views whose early rows (`reflection_view`) and late rows
    /// (`reflection_copy`) this walk has written so far.
    early_written: Vec<u8>,
    late_written: Vec<u8>,
    /// The frame's game views' viewports ([`Cameras::windows`]): a view's
    /// world stages draw only inside its own ([`view_window`]).
    windows: Vec<(u8, (u32, u32, u32, u32))>,
    /// While a probe's faces are drawn ([`Walk::probe`]): the one texel
    /// its stages sample for the accumulation target ([`face_accumulation`]).
    face_accumulation: Option<gfx::external::SampledLevel>,
}

/// The frame's observer and where it is in the frame's passes.
struct Watch {
    observer: Option<Box<dyn WalkObserver>>,
    /// The observer wants the per-pass calls.
    recording: bool,
    /// The attachments of the run in progress, and its index.
    run: Option<(usize, TargetRef, TargetRef)>,
    passes: usize,
    /// The stage in progress.
    stage: Option<(&'static str, Option<std::sync::Arc<[[f32; 4]]>>, std::sync::Arc<[TargetRef]>)>,
}

impl<'a, 'g> Walk<'a, 'g> {
    fn new(
        gpu: &'a Gpu<'g>,
        targets: &'a mut Targets,
        options: RenderOptions,
        id: SceneId,
        observer: Option<Box<dyn WalkObserver>>,
        source: gfx::timing::Source,
    ) -> Self {
        let recording = observer.as_ref().is_some_and(|o| o.recording());
        // What the last walk's far stages drew is not this walk's.
        crate::sky_far_layer::clear();
        Self {
            gpu,
            targets,
            options,
            encoder: gpu.device.create_command_encoder(&Default::default()),
            arena: gpu.uploads.begin(),
            bound: (TargetRef::SceneColour, TargetRef::SceneDepth),
            report: FrameReport { id, options, stages: 0, draws: 0, render_passes: 0, submits: 0 },
            watch: Watch { observer, recording, run: None, passes: 0, stage: None },
            tree: crate::pass_tree::tracking().then(|| (crate::pass_tree::Recorder::new(), crate::pass_tree::overrides())),
            timing: gpu.timer.begin(gpu.device, source),
            source,
            stereo: None,
            into_target: None,
            far_view: None,
            lakes: false,
            probes: false,
            early_frame: false,
            early_rows: Vec::new(),
            late_rows: Vec::new(),
            early_written: Vec::new(),
            late_written: Vec::new(),
            windows: Vec::new(),
            face_accumulation: None,
        }
    }

    /// Opens `key`'s timing scope: the passes begun until it closes take
    /// its stamps (`gfx::timing::pass_stamps`).
    fn open(&self, key: gfx::timing::StageKey) -> Option<gfx::timing::StageScope> {
        self.timing.as_ref().map(|t| t.open(key))
    }

    /// Work goes to these attachments: a new pass for the observer unless
    /// it is on the run's own.
    fn enter(&mut self, colour: TargetRef, depth: TargetRef) {
        if !self.watch.recording || self.watch.run.is_some_and(|(_, c, d)| (c, d) == (colour, depth)) {
            return;
        }
        self.end_run();
        let index = self.watch.passes;
        self.watch.passes += 1;
        self.watch.run = Some((index, colour, depth));
        if let Some(o) = &mut self.watch.observer {
            o.pass(colour, depth);
        }
    }

    /// The run in progress ended: the observer may read its colour.
    fn end_run(&mut self) {
        let Some((index, colour, _)) = self.watch.run.take() else { return };
        let Some(mut observer) = self.watch.observer.take() else { return };
        let mut read = || {
            self.submit();
            let target = self.target(colour).ok_or_else(|| format!("pass {index} has no colour target"))?;
            if target.level != 0 {
                return Err(format!("pass {index}'s colour is mip level {}", target.level));
            }
            let rgba = gfx::readback::try_read_texture(self.gpu.ctx, &target.texture, wgpu::TextureAspect::All, 4, target.size)?;
            Ok(Snapshot { size: target.size, rgba })
        };
        observer.snapshot(index, &mut read);
        self.watch.observer = Some(observer);
    }

    /// The observer, when it wants the per-pass calls.
    fn watching(&mut self) -> Option<&mut Box<dyn WalkObserver>> {
        if self.watch.recording { self.watch.observer.as_mut() } else { None }
    }

    /// Ends the last run, submits and tells the observer the report. A
    /// display walk's timestamps are handed back unresolved, for the present
    /// to stamp its blit and resolve them (`Renderer::present`); a private
    /// one's resolve on its last encoder. Either is read a few frames on,
    /// without waiting (gfx::timing).
    fn finish(mut self, scene: &FrameScene) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
        self.end_run();
        if let Some((rec, _)) = self.tree.take() {
            crate::pass_tree::publish(self.report.id.frame, self.report.id.tick as u64, rec);
        }
        if crate::target_tap::waiting() {
            self.tap(None);
        }
        crate::target_tap::walked();
        if crate::sun_tap::armed_png().is_some() {
            self.sun_png();
        }
        crate::light_probe::frame_done();
        let mut timing = self.timing.take();
        if self.source == gfx::timing::Source::Private {
            let resolved = timing.as_ref().is_some_and(|t| t.resolve(&mut self.encoder));
            self.submit();
            if let Some(t) = timing.take().filter(|_| resolved) {
                t.submitted();
            }
        } else {
            self.submit();
        }
        if let Some(mut observer) = self.watch.observer.take() {
            observer.gpu_times(&self.gpu.timer.latest(), self.gpu.timer.skipped());
            observer.complete(&self.report, summary_hash(scene));
        }
        (self.report, timing)
    }

    fn target(&mut self, r: TargetRef) -> Option<Target> {
        self.targets.get(self.gpu.device, r)
    }

    /// The encoder and its uploads, submitted on the device's turn
    /// ([`gfx::turn`]): the window's present does not come in while the
    /// encoder is finished, where it would stall this submit.
    fn submit(&mut self) {
        let encoder = std::mem::replace(&mut self.encoder, self.gpu.device.create_command_encoder(&Default::default()));
        let uploads = self.arena.upload_commands(self.gpu.queue);
        crate::target_stats::track_submission(&encoder, self.source);
        gfx::turn::submit(self.gpu.queue, uploads, encoder);
        self.arena = self.gpu.uploads.begin();
        self.report.submits += 1;
    }

    fn op(&mut self, op: &mut FrameOp, view: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs) {
        match op {
            FrameOp::Bind { colour, depth } => self.bound = (*colour, *depth),
            FrameOp::Clear { colour, depth, clear } => self.clear(*colour, *depth, *clear),
            FrameOp::Copy { from, to } => self.copy(*from, *to),
            FrameOp::CopyRegion { from, to, region } => self.copy_region(*from, *to, *region),
            // The 3D sky's far models draw on their own layer (a stereo run,
            // whose layered targets hold none, draws them as any stage).
            FrameOp::Stage { slot, stage } if stage.far_layer() && self.stereo.is_none() => self.far_stage(*slot, &mut **stage, view),
            FrameOp::Stage { slot, stage } => self.stage(*slot, &mut **stage, view),
            // Drawn by the walk, which holds the ops before it.
            FrameOp::Mirror { .. } => {}
            // Planned before every walk (`Frame::plan`): never met here.
            FrameOp::Plan(plan) => crate::stage::unplanned(plan.name()),
        }
    }

    fn clear(&mut self, colour: TargetRef, depth: TargetRef, clear: Clear) {
        let (c, d) = (self.target(colour), self.target(depth));
        if c.is_none() && d.is_none() {
            return;
        }
        self.enter(colour, depth);
        self.note_command("clear", Vec::new(), [colour, depth].into_iter().filter(|r| *r != TargetRef::None).map(|r| format!("{r:?}")).collect());
        if let Some(o) = self.watching() {
            o.clear();
        }
        // A subset of the channels is not an attachment load: the pass leaves
        // the colour and a write-masked draw after it writes the channels.
        let channels = clear.color_mask.map_or(wgpu::ColorWrites::ALL, |m| masked_clear::channels(u32::from(m) << 4));
        let masked = clear.color.filter(|_| channels != wgpu::ColorWrites::ALL && !channels.is_empty());
        let load_colour = clear.color.filter(|_| channels == wgpu::ColorWrites::ALL);
        let colour_ops = wgpu::Operations {
            load: load_colour.map_or(wgpu::LoadOp::Load, |[r, g, b, a]| {
                wgpu::LoadOp::Clear(wgpu::Color { r: r.into(), g: g.into(), b: b.into(), a: a.into() })
            }),
            store: wgpu::StoreOp::Store,
        };
        let depth_ops = wgpu::Operations {
            load: clear.depth.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
            store: wgpu::StoreOp::Store,
        };
        let stencil_ops = wgpu::Operations {
            load: clear.stencil.map_or(wgpu::LoadOp::Load, |s| wgpu::LoadOp::Clear(u32::from(s))),
            store: wgpu::StoreOp::Store,
        };
        let wants_pass = load_colour.is_some() || clear.depth.is_some() || clear.stencil.is_some() || masked.is_none();
        let scope = self.open(gfx::timing::StageKey::frame("clear"));
        if wants_pass {
        let _ = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("frame clear"),
            color_attachments: &[c.as_ref().map(|c| wgpu::RenderPassColorAttachment {
                view: &c.view,
                depth_slice: None,
                resolve_target: None,
                ops: colour_ops,
            })],
            depth_stencil_attachment: d.as_ref().map(|d| wgpu::RenderPassDepthStencilAttachment {
                view: &d.view,
                depth_ops: Some(depth_ops),
                stencil_ops: d.format.has_stencil_aspect().then_some(stencil_ops),
            }),
            timestamp_writes: gfx::timing::pass_stamps("frame clear").render(),
            occlusion_query_set: None,
            multiview_mask: None,
        });
        self.report.render_passes += 1;
        }
        if let (Some(colour), Some(c)) = (masked, c.as_ref()) {
            masked_clear::encode(self.gpu.device, &mut self.encoder, &c.view, c.format, channels, colour, None);
            self.report.render_passes += 1;
            self.report.draws += 1;
        }
        if let Some(scope) = scope {
            scope.close(None);
        }
    }

    /// Anti-Aliasing: Edge ([`crate::smaa`]) on the scene's colour.
    fn anti_alias(&mut self, for_grade: bool) -> Option<wgpu::TextureView> {
        let scene = self.target(TargetRef::SceneColour)?;
        let scope = self.open(gfx::timing::StageKey::frame("smaa"));
        let smaa = self.targets.smaa(self.gpu.device, self.gpu.queue);
        let (passes, smoothed) = if for_grade {
            let (count, view) = smaa.for_grade(self.gpu.device, &mut self.encoder, &scene);
            (count, Some(view))
        } else {
            (smaa.apply(self.gpu.device, &mut self.encoder, &scene), None)
        };
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.stages += 1;
        self.report.draws += passes;
        self.report.render_passes += passes;
        smoothed
    }

    /// Clouds ([`crate::clouds`]) over the scene's colour for game view
    /// `view`'s `camera`, the layer `look`; the sun is the one a Halo 3
    /// level's sky names under every Lighting value
    /// ([`crate::glamour::sky_sun`]), else the Dynamic lighting's when it
    /// runs and noted one, else the layer's own (`sun_azimuth_deg`,
    /// `sun_elevation_deg`; [`crate::clouds::Sun`], never the sky cube's
    /// lobe), and is noted for `render.clouds` with the frame's noted sun
    /// ([`crate::clouds::note_sun`]). `slot` is the slot of the op they
    /// follow, which `render.frame` lists them under ([`Self::note_clouds`]).
    /// `standing_in`: they are the sky's painted clouds with depth
    /// ([`crate::clouds::Clouds::standing_in`]), its paint cube drawn.
    fn clouds(&mut self, view: u8, slot: &'static str, camera: &RenderCamera, look: &sky_clouds::SkyClouds, standing_in: bool) {
        let Some(rect) = guest_rect(camera) else { return };
        let (Some(scene), Some(depth)) = (self.target(TargetRef::SceneColour), self.target(TargetRef::SceneDepth)) else {
            return;
        };
        let rect = texel_viewport(rect, scene.size);
        let noted = crate::glamour::sun();
        // Under Dynamic the layer follows the day (day-night.md, "Sunrise
        // and sunset"): its sun's light through the air to the layer's base
        // (the moon's at night), its ambient and sky light by the sky's
        // mean tint. The noted sun is the light that casts, but for the
        // twilight after the ground's sunset, when the true sun still
        // lights the layer from under its base.
        let live = self.options.lighting == crate::lighting::Lighting::Dynamic;
        let painted = if live { crate::atmosphere::noted_tint() } else { None };
        // A level under a sky of its own has that sky's sun or moon.
        let own = if live { crate::own_light::now() } else { None };
        let followed = own.map(|own| (crate::own_light::on_clouds(look, &own), None)).or_else(|| {
            painted.as_ref().zip(crate::sun_live::noted_light()).map(|(tint, light)| {
                let base = crate::atmosphere::cloud_height_km(look.altitude, camera.position[2]);
                lit_clouds(look, &light, tint, crate::atmosphere::cloud_sun(tint, base))
            })
        });
        let twilight = followed.as_ref().and_then(|f| f.1);
        let look = followed.as_ref().map_or(look, |f| &f.0);
        use crate::clouds::{Sun, SunSource};
        let (to_sun, source) = match (crate::glamour::sky_sun(), twilight.or(noted)) {
            (Some(d), _) => (Sun::Fixed(d), SunSource::Sky),
            (None, Some(d)) if self.options.lighting == crate::lighting::Lighting::Dynamic => (Sun::Fixed(d), SunSource::Dynamic),
            // The world's one sun under every other Lighting value too: the
            // shafts and the cloud light stand where the Sun Glare, the
            // flares and the Environment's sun mark do, not on the item's
            // own angles.
            (None, Some(d)) => (Sun::Fixed(d), SunSource::World),
            _ => (Sun::Fallback(look.fallback_sun()), SunSource::Item),
        };
        let (Sun::Fixed(d) | Sun::Fallback(d)) = to_sun;
        crate::clouds::note_sun(source, d, noted);
        let clock = crate::clouds::clock(crate::immersive::walk_eyes().map(|w| w.draw));
        let fast = crate::clouds::fast(&self.options);
        let scope = self.open(gfx::timing::StageKey::frame(CLOUDS_STAGE));
        // The clouds' block is copied in record order, ahead of its passes.
        let mut uploads = gfx::ring::EncoderUploads {
            arena: &self.arena,
            device: self.gpu.device,
            queue: self.gpu.queue,
            encoder: &mut self.encoder,
        };
        let passes = self.targets.clouds(self.gpu.device).fast(fast).under(painted.as_ref()).standing_in(standing_in).apply(
            &mut uploads,
            &scene.view,
            scene.size,
            &depth.texture,
            view,
            rect,
            camera,
            look,
            to_sun,
            clock,
        );
        if let Some(scope) = scope {
            scope.close(None);
        }
        if passes > 0 {
            self.report.stages += 1;
            self.report.draws += passes;
            self.report.render_passes += passes;
            self.note_clouds(view, slot, scene.size, crate::clouds::march_scale(look, fast), passes);
        }
    }

    /// Tells the observer (`render.frame`) of the clouds' `passes` for game
    /// view `view`: a run of its own on the scene's colour (the composite's
    /// attachment; the march reads the scene's depth, it binds none), the
    /// `slot` of the op they follow, the stage [`CLOUDS_STAGE`] and one
    /// draw for each pass, named by its label in the draw's shader and
    /// sized by the texture it draws ([`crate::clouds::frame_passes`]); the
    /// noise's passes on its first frame ([`crate::clouds::NOISE_LABEL`])
    /// come first. `scene` is the scene's colour size, `scale` the march's.
    fn note_clouds(&mut self, view: u8, slot: &'static str, scene: (u32, u32), scale: u32, passes: u64) {
        let colour = self.target(TargetRef::SceneColour).map(|t| (t.size, t.format));
        let frame = crate::clouds::frame_passes(scene, scale);
        let noise = passes.saturating_sub(frame.len() as u64);
        let noise = (0..noise).map(|_| (crate::clouds::NOISE_LABEL, None, "Compute"));
        let drawn = frame.into_iter().map(|(label, at)| (label, at.or(colour), "TriangleList"));
        self.note_own(view, slot, CLOUDS_STAGE, noise.chain(drawn));
    }

    /// Tells the observer of the draws the graph itself made for game view
    /// `view` as a run of their own on the scene's colour, reading its depth:
    /// each one's label, the texture it draws and its topology. The last
    /// blends over the scene.
    fn note_own(
        &mut self,
        view: u8,
        slot: &'static str,
        stage: &'static str,
        passes: impl Iterator<Item = (&'static str, Option<((u32, u32), wgpu::TextureFormat)>, &'static str)>,
    ) {
        if !self.watch.recording {
            return;
        }
        self.enter(TargetRef::SceneColour, TargetRef::None);
        self.watch.stage = Some((stage, None, std::sync::Arc::from([TargetRef::SceneDepth])));
        if let Some(o) = self.watching() {
            o.slot(view, slot);
            o.stage(stage);
        }
        for (label, at, topology) in passes {
            let target = at.map_or_else(String::new, |((w, h), format)| format!("{w}x{h} {format:?}"));
            let summary = gfx::DrawSummary {
                shader: label.to_owned(),
                topology: topology.to_owned(),
                vertices: if at.is_some() { 3 } else { 0 },
                instances: 1,
                blend: label.ends_with(" composite"),
                ..Default::default()
            };
            let Some((stage, constants, samples)) = self.watch.stage.clone() else { return };
            let note = DrawNote { stage, target, summary, constants, samples };
            if let Some(o) = self.watching() {
                o.draw(&note);
            }
        }
    }

    /// The mist ([`crate::mist`]) over the scene's colour and its clouds for
    /// game view `view`'s `camera`: `level`'s volumes under the frame's
    /// noted light and a strike's `flash`, listed under `slot` as the clouds are.
    fn mist(&mut self, view: u8, slot: &'static str, camera: &RenderCamera, level: &crate::mist::Level, flash: [f32; 3]) {
        let Some(rect) = guest_rect(camera) else { return };
        let (Some(scene), Some(depth)) = (self.target(TargetRef::SceneColour), self.target(TargetRef::SceneDepth)) else {
            return;
        };
        let rect = texel_viewport(rect, scene.size);
        let light = crate::mist::Light::noted().struck(flash);
        let seconds = crate::sun_live::noted_tick() as f32 / crate::sun_live::TICKS_PER_SECOND;
        let scope = self.open(gfx::timing::StageKey::frame(MIST_STAGE));
        let mut uploads = gfx::ring::EncoderUploads {
            arena: &self.arena,
            device: self.gpu.device,
            queue: self.gpu.queue,
            encoder: &mut self.encoder,
        };
        let (mist, clouds) = self.targets.mist(self.gpu.device);
        // The first time only, where no cloud layer has made it.
        let noise = clouds.make_noise(&mut *uploads.encoder, self.gpu.device);
        let drawn = mist.fast(crate::clouds::fast(&self.options)).apply(
            &mut uploads,
            &scene.view,
            scene.size,
            &depth.texture,
            view,
            rect,
            camera,
            level,
            &light,
            clouds,
            seconds,
        );
        if let Some(scope) = scope {
            scope.close(None);
        }
        let passes = noise + drawn;
        if passes == 0 {
            return;
        }
        self.report.stages += 1;
        self.report.draws += passes;
        self.report.render_passes += passes;
        let colour = Some((scene.size, scene.format));
        let noise = (0..noise).map(|_| (crate::clouds::NOISE_LABEL, None, "Compute"));
        let own = crate::mist::LABELS.into_iter().take(drawn as usize).map(|label| match label {
            crate::mist::COMPOSITE => (label, colour, "TriangleList"),
            _ => (label, None, "Compute"),
        });
        self.note_own(view, slot, MIST_STAGE, noise.chain(own));
    }

    /// What falls and its lightning ([`crate::falling`]) over the scene's
    /// colour for game view `view`'s `camera`, seen through the mist this walk
    /// drew there when `misted`. `here`: the level's own weather is on in this
    /// view.
    fn falling(&mut self, view: u8, slot: &'static str, camera: &RenderCamera, level: &crate::falling::Level, misted: bool, here: bool, seconds: f64) {
        let Some(rect) = guest_rect(camera) else { return };
        let (Some(scene), Some(depth)) = (self.target(TargetRef::SceneColour), self.target(TargetRef::SceneDepth)) else {
            return;
        };
        let rect = texel_viewport(rect, scene.size);
        let light = crate::mist::Light::noted();
        let scope = self.open(gfx::timing::StageKey::frame(WEATHER_STAGE));
        let mut uploads = gfx::ring::EncoderUploads {
            arena: &self.arena,
            device: self.gpu.device,
            queue: self.gpu.queue,
            encoder: &mut self.encoder,
        };
        let (falling, mists) = self.targets.falling(self.gpu.device, self.gpu.queue);
        let mist = mists.filter(|_| misted).and_then(|m| m.gathered(view));
        let at = crate::falling::View { scene: &scene.view, size: scene.size, depth: &depth.texture, view, rect, camera, mist, here, seconds };
        let draws = falling.fast(crate::clouds::fast(&self.options)).apply(&mut uploads, &at, level, &light);
        if let Some(scope) = scope {
            scope.close(None);
        }
        if draws == 0 {
            return;
        }
        self.report.stages += 1;
        self.report.draws += draws;
        self.report.render_passes += 1;
        let own = std::iter::once((crate::falling::LABEL, Some((scene.size, scene.format)), "TriangleStrip"));
        self.note_own(view, slot, WEATHER_STAGE, own);
    }

    /// Shade the opaque colour before a particle blends across it. The
    /// late grade must skip contact only after this draw was recorded.
    fn contact(&mut self, camera: &RenderCamera) -> bool {
        let (Some(scene), Some(depth)) = (self.target(TargetRef::SceneColour), self.target(TargetRef::SceneDepth)) else {
            return false;
        };
        let Some(rect) = guest_rect(camera) else { return false };
        let Some(lens) = crate::glamour::Lens::of(camera, texel_viewport(rect, scene.size)) else { return false };
        let scope = self.open(gfx::timing::StageKey::frame("glamour_contact"));
        let passes = self.targets.glamour(self.gpu.device).contact(self.gpu.device, &mut self.encoder, &scene, &depth, lens);
        if let Some(scope) = scope {
            scope.close(None);
        }
        if passes == 0 {
            return false;
        }
        self.report.stages += 1;
        self.report.draws += passes;
        self.report.render_passes += passes;
        true
    }

    /// Glamour ([`crate::glamour`]) on the scene's colour: bloom, the sun's
    /// glare where `slot`'s view shows the sun, the cavity of the scene's
    /// depth through `camera`'s lens (`slot`'s view), the shoulder and the
    /// grade.
    fn glamour(
        &mut self,
        smoothed: Option<&wgpu::TextureView>,
        slot: Option<SlotAt>,
        camera: Option<RenderCamera>,
        view: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
    ) {
        let Some(scene) = self.target(TargetRef::SceneColour) else { return };
        let depth = self.target(TargetRef::SceneDepth);
        // No glare from a sun that has set, nor from the moon.
        let shining = crate::sun_live::noted_light().is_none_or(|l| l.moon.is_none() && l.weight > 0.0);
        let sun = slot
            .zip(crate::glamour::sun().filter(|_| shining))
            .and_then(|(slot, to_sun)| crate::glamour::sun_uv(&view(slot, scene.size).constants, to_sun));
        let lens = camera.and_then(|c| crate::glamour::Lens::of(&c, texel_viewport(guest_rect(&c)?, scene.size)));
        let scope = self.open(gfx::timing::StageKey::frame("glamour"));
        let mut look = crate::glamour::Look::GLAMOUR.with(self.options.sun_glare == crate::options::SunGlare::On, self.options.sharpen == crate::options::Sharpen::On);
        // The glare is the uncovered share of the sun's disc: a band or a
        // planet across it cuts the glare as it cuts the light
        // (`day_cycle::Light::seen`, `sky_bodies::eclipse`).
        look.glare *= crate::sun_live::noted_light().map_or(1.0, |l| l.seen.clamp(0.0, 1.0));
        // The map's own contrast and strength of colour, under Dynamic only.
        if self.options.lighting == crate::lighting::Lighting::Dynamic {
            look = look.graded(crate::glamour::level_grade());
        }
        let passes = self.targets.glamour(self.gpu.device).record(
            self.gpu.device,
            &mut self.encoder,
            &scene,
            depth.as_ref(),
            &look,
            sun,
            lens,
            smoothed.map_or(crate::glamour::Input::Scene, crate::glamour::Input::Smoothed),
        );
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.stages += 1;
        self.report.draws += passes;
        self.report.render_passes += passes;
    }

    fn copy(&mut self, from_ref: TargetRef, to_ref: TargetRef) {
        let (Some(from), Some(to)) = (self.target(from_ref), self.target(to_ref)) else {
            return;
        };
        self.note_command("copy", vec![format!("{from_ref:?}")], vec![format!("{to_ref:?}")]);
        // A copy is no pass: only timestamps between commands bound it.
        let key = gfx::timing::StageKey::frame("copy");
        let scope = self.timing.as_ref().filter(|t| t.in_encoders()).map(|t| t.open(key));
        let queries = scope.as_ref().and_then(|s| s.encoder_queries());
        if let Some(q) = &queries {
            self.encoder.write_timestamp(&q.set, q.pair.begin);
        }
        // Texel for texel at one size; a smaller target (the refraction
        // target `0x16`) takes the whole colour downsampled, as the guest's
        // `0x000352e0` makes it (`Targets::copy`).
        self.targets.copy(self.gpu.device, &mut self.encoder, &from, &to);
        if let Some(q) = &queries {
            self.encoder.write_timestamp(&q.set, q.pair.end);
        }
        match (scope, &self.timing) {
            (Some(scope), _) => scope.close(None),
            (None, Some(t)) => t.untimed(key, "a texture copy is no pass: only TIMESTAMP_QUERY_INSIDE_ENCODERS times it"),
            (None, None) => {}
        }
        if let Some(o) = self.watching() {
            o.copy(from_ref, to_ref);
        }
    }

    /// [`FrameOp::CopyRegion`]: the part `region` of `from` filtered onto the
    /// whole of `to` (`Targets::copy_region`).
    fn copy_region(&mut self, from_ref: TargetRef, to_ref: TargetRef, region: [f32; 4]) {
        let (Some(from), Some(to)) = (self.target(from_ref), self.target(to_ref)) else {
            return;
        };
        self.note_command("copy", vec![format!("{from_ref:?}")], vec![format!("{to_ref:?}")]);
        self.targets.copy_region(self.gpu.device, &mut self.encoder, &from, &to, region);
        if let Some(o) = self.watching() {
            o.copy(from_ref, to_ref);
        }
    }

    fn stage(&mut self, slot: SlotAt, stage: &mut dyn Stage, view: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs) {
        self.stage_with(slot, stage, view, None);
        if crate::target_tap::waiting() {
            self.tap(Some(stage.name()));
        }
    }

    /// Answers `render.target` ([`crate::target_tap`]): after `stage` ran, or
    /// at the frame's end (`None`, once everything is submitted).
    fn tap(&mut self, stage: Option<&str>) {
        let Some((seq, request, held)) = crate::target_tap::pending(stage) else { return };
        self.submit();
        let ctx = self.gpu.ctx;
        let read = |texture: &wgpu::Texture| {
            // A copy from a texture without COPY_SRC is a fatal wgpu
            // validation error on the render thread; refuse it by name.
            if !texture.usage().contains(wgpu::TextureUsages::COPY_SRC) {
                return Err(format!("this texture ({:?}) was made without COPY_SRC; it cannot be read back", texture.usage()));
            }
            let size = (texture.width(), texture.height());
            let format = texture.format();
            let bytes = gfx::readback::try_read_texture(ctx, texture, wgpu::TextureAspect::All, 4, size)?;
            Ok(crate::target_tap::TapImage { size, format: format!("{format:?}"), rgba: crate::target_tap::rgba(format, bytes)? })
        };
        let result = match request.source {
            crate::target_tap::TapSource::EngineTexture(n) => match held {
                Some(texture) => read(&texture),
                None => Err(format!("the frame took no scene snapshot (engine texture {n}); no sorted handler drew in it")),
            },
            crate::target_tap::TapSource::Target(r) => match self.target(r) {
                Some(t) if t.level != 0 => Err(format!("{r:?} is mip level {}; only level 0 is read", t.level)),
                Some(t) => read(&t.texture),
                None => Err(format!("{r:?} has no surface in this frame")),
            },
            crate::target_tap::TapSource::Probe(view) => self.read_probe(view),
        };
        crate::target_tap::answer(seq, result);
    }

    /// Game view `view`'s probe cube (`probe::ProbeTargets`) as a cross
    /// ([`probe::cross`]), for `render.reflection_probe`. Everything is
    /// submitted already ([`Self::tap`]).
    fn read_probe(&self, view: u8) -> Result<crate::target_tap::TapImage, String> {
        let cube = self.targets.probe_texture(view).ok_or_else(|| {
            format!(
                "game view {view} has no reflection probe this frame: no probe is planned for it at Reflections {:?} on this level (docs/engine/native-render/h1-live-reflections.md, \"The frame\")",
                self.options.reflections
            )
        })?;
        let size = probe::SIZE;
        let mut faces: [Vec<u8>; 6] = Default::default();
        for (layer, face) in faces.iter_mut().enumerate() {
            let bytes = gfx::readback::try_read_texture_layer(self.gpu.ctx, &cube, wgpu::TextureAspect::All, 4, (size, size), layer as u32)?;
            *face = crate::target_tap::rgba(cube.format(), bytes)?;
        }
        let (width, height, rgba) = probe::cross(&faces, size);
        Ok(crate::target_tap::TapImage { size: (width, height), format: format!("{:?}", cube.format()), rgba })
    }

    /// Answers `render.sun_tiles` with `png` ([`crate::sun_tap`]): reads
    /// the object-shadow atlas once everything is submitted, and cuts each
    /// of the last plan's tiles out of it.
    fn sun_png(&mut self) {
        let Some(seq) = crate::sun_tap::armed_png() else { return };
        self.submit();
        let ctx = self.gpu.ctx;
        let result = (|| -> Result<_, String> {
            let plan = crate::sun_tap::last().ok_or("no object shadow has been planned yet")?;
            let atlas = shadows::atlas_for(&ctx.device).ok_or("this device has no object shadow atlas")?;
            let edge = plan.atlas_edge;
            let bytes = gfx::readback::try_read_texture(ctx, &atlas, wgpu::TextureAspect::DepthOnly, 4, (edge, edge))?;
            Ok(crate::sun_tap::tile_pixels(&bytes, edge, &plan.tiles))
        })();
        crate::sun_tap::answer_png(seq, result);
    }

    /// Whether `stage` in `slot` draws: the live toggle and the overrides
    /// decide, and a walk that records the tree notes the stage either way.
    /// The ocean's mirrored draw of a stage is its own op, in the slot
    /// `<slot>~mirror`.
    fn admit(&mut self, slot: SlotAt, stage: &dyn Stage, mirrored: bool) -> bool {
        let pass = stage.pass();
        let Some((rec, overrides)) = &mut self.tree else { return crate::passes::stage_drawn(pass) };
        let name = stage.name();
        let slot_name: &'static str = if mirrored { mirror_slot(slot.slot.name()) } else { slot.slot.name() };
        let id = rec.next_stage_id(slot.view, slot_name, name);
        let bypassed = overrides.decide(&id, pass, crate::passes::stage_drawn(pass));
        let (colour, depth) = self.bound;
        rec.push(crate::pass_tree::Walked {
            id,
            kind: crate::pass_tree::Kind::Stage,
            order: 0,
            view: Some(slot.view),
            eye: None,
            slot: Some(slot_name),
            name,
            pass,
            reads: stage.samples().into_iter().filter(|r| *r != TargetRef::None).map(|r| format!("{r:?}")).collect(),
            writes: [colour, depth].into_iter().filter(|r| *r != TargetRef::None).map(|r| format!("{r:?}")).collect(),
            bypassed: bypassed.clone(),
        });
        bypassed.is_none()
    }

    /// Notes a clear or copy in the tree: graph commands are mandatory.
    fn note_command(&mut self, what: &'static str, reads: Vec<String>, writes: Vec<String>) {
        let Some((rec, _)) = &mut self.tree else { return };
        let id = rec.next_command_id(what);
        rec.push(crate::pass_tree::Walked {
            id,
            kind: if what == "clear" { crate::pass_tree::Kind::Clear } else { crate::pass_tree::Kind::Copy },
            order: 0,
            view: None,
            eye: None,
            slot: None,
            name: what,
            pass: None,
            reads,
            writes,
            bypassed: None,
        });
    }

    /// [`Self::stage`], or with `mirrored` (a planar mirror's words and the
    /// water's height, or a probe face's words) the stage's
    /// [`Stage::record_mirrored`] under the replay's view
    /// ([`mirror::Replay::inputs`]).
    fn stage_with(
        &mut self,
        slot: SlotAt,
        stage: &mut dyn Stage,
        view: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs,
        mirrored: Option<mirror::Replay<'_>>,
    ) {
        if crate::glow_lights::skips(stage.glow_light(), self.options.lighting)
            || crate::glow_lights::skips_replaced(stage.campaign_evolved_replaced(), self.options.lighting)
        {
            return;
        }
        // A pass switched off live (`render.toggle pass.*`) or bypassed by
        // an override (`render.pass.set`): the stage records nothing and the
        // attachments keep what they hold.
        if !self.admit(slot, stage, mirrored.is_some()) {
            return;
        }
        let (colour, depth) = self.bound;
        // A lake's mirror draws on its own targets, whatever is bound.
        let (c, d) = if let Some((c, d)) = self.into_target.clone() {
            (c, d)
        } else {
            let Some(c) = self.target(colour) else {
                logging::error_once!(target: "native_render", "frame graph: stage {} with no colour bound; it draws nothing", stage.name());
                return;
            };
            // A colour-only bind (the overlay, the ocean's reflection) gives
            // its stages a depth of the colour's size: the scene's for the
            // scene's colour.
            let d = match depth {
                TargetRef::None => self.targets.unbound_depth(self.gpu.device, c.size),
                depth => match self.target(depth) {
                    Some(d) => d,
                    None => {
                        logging::error_once!(target: "native_render", "frame graph: stage {} with no depth; it draws nothing", stage.name());
                        return;
                    }
                },
            };
            (c, d)
        };
        let mut sampled = self.sampled(&*stage, (colour, depth));
        // A probe face reads the view's mean accumulation, not texels of
        // pixels that are not its own ([`face_accumulation`]).
        if let (Some(mirror::Replay::Probe { .. }), Some(level)) = (&mirrored, &self.face_accumulation) {
            for (r, s) in stage.samples().into_iter().zip(sampled.iter_mut()) {
                if r == TargetRef::Game(1) && s.is_some() {
                    *s = Some(level.clone());
                }
            }
        }
        // A multiview run's stage draws on the two-layer targets.
        let (c, d) = match &self.stereo {
            Some(s) => (s.colour.clone(), s.depth.clone()),
            None => (c, d),
        };
        // Reflections: Full's copies are the scene's: a stage on another
        // target of another size has none, nor does a multiview run's or a
        // lake mirror's.
        let scene_view = colour == TargetRef::SceneColour
            && c.size == self.targets.size()
            && self.stereo.is_none()
            && self.into_target.is_none();
        // On a frame with early rows, a view's stages before its late rows (its
        // `reflection_copy`) read its early rows (`reflections::plan_early`):
        // the layer-3 passes whose cube reads the probe
        // (docs/engine/native-render/h1-live-reflections.md, "The frame").
        // Before its early rows, or with none (Retail), they bind nothing,
        // and a marked pass reads its cube.
        match stage.name() {
            reflections::EARLY_STAGE => self.early_written.push(slot.view),
            reflections::COPY_STAGE => self.late_written.push(slot.view),
            _ => {}
        }
        let early = self.early_frame && scene_view && slot.slot.in_game_view() && !self.late_written.contains(&slot.view);
        let mut rows = reflections::Rows::default();
        let mut reflections = if !scene_view {
            None
        } else if early {
            let written = self.early_written.contains(&slot.view);
            match self.early_rows.iter().find(|(v, _)| *v == slot.view && written) {
                Some(&(_, r)) => {
                    rows = r;
                    Some(self.targets.early_view(self.gpu.device))
                }
                None => None,
            }
        } else if self.options.reflections == Reflections::Full {
            Some(self.targets.reflection(self.gpu.device))
        } else {
            // Glamour's glass boost and the lake mirrors read the view
            // uniform without copies.
            (self.options.glamour == Glamour::On || self.lakes || self.probes).then(|| self.targets.glass_view(self.gpu.device))
        };
        // The view's live environment probe, which its marked passes read
        // where its probe row says it is drawn.
        if self.probes && let Some(copies) = reflections.as_mut()
            && let Some(probe) = self.targets.probe_view(slot.view)
        {
            copies.probe = probe;
        }
        // The lake mirrors the frame drew, which the water passes read.
        if self.lakes
            && !early
            && let Some(copies) = reflections.as_mut()
            && let Some(mirrors) = self.targets.lake_views()
        {
            copies.mirrors = mirrors;
        }
        if !early && reflections.is_some() {
            rows = self.late_rows.iter().find(|(v, _)| *v == slot.view).map_or_else(Default::default, |&(_, r)| r);
        }
        let _rows = reflections::rows_scope(rows);
        // A view's world stays in its window, as the D3D viewport kept it
        // in split screen: the frame graph clips the stage's packets, and a
        // stage that begins its own passes clips them to `window`.
        let window = (mirrored.is_none() && self.stereo.is_none() && self.into_target.is_none() && c.size == self.targets.size())
            .then(|| view_window(&self.windows, slot, c.size))
            .flatten();
        let attachments = ExternalAttachments {
            uploads: self.arena.clone(),
            device: self.gpu.device.clone(),
            queue: self.gpu.queue.clone(),
            color: c.view.clone(),
            color_format: c.format,
            depth: d.view.clone(),
            depth_format: d.format,
            size: c.size,
            sampled,
            slots: Vec::new(),
            stages: [None, None, None, None],
            single_display: true,
            lighting: self.options.lighting,
            sharp_shadows: matches!(self.options.shadows, crate::options::Shadows::High | crate::options::Shadows::Ultra),
            reflections,
            full_reflections: self.options.reflections == Reflections::Full,
            copy: TargetCopy::Display,
            window,
        };
        let inputs = view(slot, c.size);
        // The layer-8 stage that marches the copies is timed apart from the
        // layers that do not (`reflections`).
        let timed = if stage.marches() && attachments.reflections.is_some() { "reflection_march" } else { stage.name() };
        let key = gfx::timing::StageKey { stage: timed, view: slot.view, slot: slot.slot.name(), mirrored: mirrored.is_some() };
        let inputs = match mirrored {
            Some(replay) => replay.inputs(&inputs),
            None => inputs,
        };
        self.report.stages += 1;
        if self.watch.recording {
            self.enter(colour, depth);
            let constants: std::sync::Arc<[[f32; 4]]> = inputs.constants.as_slice().into();
            self.watch.stage = Some((stage.name(), Some(constants), stage.samples().into()));
            if let Some(o) = self.watching() {
                o.slot(slot.view, slot.slot.name());
                o.stage(stage.name());
            }
        }
        let work = {
            // Opaque material families read the previous complete cube.
            // No probe on a replay, even when this same stage requested it.
            let _binding = stage.live_probe().then(|| {
                let ready = scene_view && mirrored.is_none() && crate::hot_params::probe_interval() != 0
                    && self.early_rows.iter().any(|(v, rows)| *v == slot.view && rows.probe);
                probe::bind(if ready { self.targets.probe_view(slot.view) } else { None })
            });
            match mirrored {
                Some(mirror::Replay::Mirror { scissor: Some(rect), .. }) => stage.record_mirrored_in(&attachments, &inputs, rect),
                Some(_) => stage.record_mirrored(&attachments, &inputs),
                None if self.stereo.is_some() => stage.record_stereo(&attachments, &inputs),
                None => stage.record(&attachments, &inputs),
            }
        };
        match work {
            StageWork::Draws(mut draws) => {
                if let Some(mirror::Replay::Mirror { scissor: Some(rect), .. }) = mirrored {
                    for packet in &mut draws.packets {
                        packet.intersect_scissor(rect);
                    }
                }
                if let Some(rect) = window {
                    for packet in &mut draws.packets {
                        packet.intersect_scissor(rect);
                    }
                }
                // Mirrors and probe faces replay the opaque world and objects
                // with the same light and maps. Only layer 3 needs the sun's
                // pixel-to-world rows, scoped to the replay's own target.
                let sun = if mirrored.is_some() && stage.layer() == Some(3)
                    && self.options.lighting == crate::lighting::Lighting::Dynamic && !draws.packets.is_empty()
                {
                    crate::sun_world::registered(self.gpu.device)
                } else {
                    None
                };
                if let Some(sun) = &sun {
                    let mut uploads = gfx::ring::EncoderUploads {
                        arena: &self.arena,
                        device: self.gpu.device,
                        queue: self.gpu.queue,
                        encoder: &mut self.encoder,
                    };
                    if !sun.replay_view(&mut uploads, &ViewInputs { size: c.size, ..inputs }) {
                        logging::warn_once!(target: "native_render", "reflection: singular camera, skipping opaque replay");
                        return;
                    }
                }
                self.draws(&c, &d, draws, key);
                if let Some(sun) = sun {
                    sun.restore_view(&mut self.encoder);
                }
            }
            StageWork::Encoded(encoded) => {
                // The commands are the stage's own passes: each takes its
                // stamps from the open scope, and timestamps between
                // commands bound the whole where the adapter has them.
                let scope = self.open(key);
                let queries = scope.as_ref().and_then(|s| s.encoder_queries());
                if let Some(q) = &queries {
                    self.encoder.write_timestamp(&q.set, q.pair.begin);
                }
                (encoded.commands)(&mut self.encoder);
                if let Some(q) = &queries {
                    self.encoder.write_timestamp(&q.set, q.pair.end);
                }
                if let Some(scope) = scope {
                    let drew = encoded.passes > 0 || encoded.draws > 0;
                    scope.close(drew.then(|| {
                        format!("it began {} passes and none took gfx::timing::pass_stamps", encoded.passes)
                    }));
                }
                self.report.draws += encoded.draws as u64;
                self.report.render_passes += encoded.passes as u64;
                for _ in 0..encoded.draws {
                    self.note_draw(&c, gfx::DrawSummary::default());
                }
            }
        }
    }

    /// The levels `stage` samples ([`Stage::samples`]), in its order.
    fn sampled(&mut self, stage: &dyn Stage, bound: (TargetRef, TargetRef)) -> Vec<Option<gfx::external::SampledLevel>> {
        stage
            .samples()
            .into_iter()
            .map(|r| {
                if r != TargetRef::None && (r == bound.0 || r == bound.1) {
                    logging::error_once!(target: "native_render", "frame graph: stage {} samples {r:?}, its own attachment; it samples nothing there", stage.name());
                    return None;
                }
                // A multiview run's peeked target is the two-layer copy of
                // both eyes' ([`stereo_run::peek_layers`]).
                if let Some((_, l)) = self.stereo.as_ref().and_then(|s| s.peeks.iter().find(|(p, _)| *p == r)) {
                    return Some(gfx::external::SampledLevel { view: l.layers[0].clone(), layers: l.array.clone(), size: l.size });
                }
                self.target(r).map(|t| gfx::external::SampledLevel { view: t.view, layers: t.layers, size: t.size })
            })
            .collect()
    }

    /// Tells the observer of one draw of the stage in progress.
    fn note_draw(&mut self, colour: &Target, summary: gfx::DrawSummary) {
        let Some((stage, constants, samples)) = self.watch.stage.clone() else { return };
        let note = DrawNote {
            stage,
            target: format!("{}x{} {:?}", colour.size.0, colour.size.1, colour.format),
            summary,
            constants,
            samples,
        };
        if let Some(o) = self.watching() {
            o.draw(&note);
        }
    }

    fn draws(&mut self, c: &Target, d: &Target, draws: ExternalDraws, key: gfx::timing::StageKey) {
        let name = key.stage;
        if draws.packets.is_empty() {
            return;
        }
        if self.watch.recording {
            for packet in &draws.packets {
                self.note_draw(c, packet.summary());
            }
        }
        // The ranges the packets read, copied in draw order just before
        // them. A copy at the submission's front would land under every
        // in-order copy of the same range: a mirror's replay of the world
        // writes its rows into the material blocks the view's own world
        // stage copied its rows into earlier in the frame
        // (`ProgramSet::selected_writes`), and drew with the view's.
        let mut uploads = gfx::ring::EncoderUploads {
            arena: &self.arena,
            device: self.gpu.device,
            queue: self.gpu.queue,
            encoder: &mut self.encoder,
        };
        for (buffer, offset, bytes) in &draws.writes {
            uploads.write(buffer, *offset, bytes);
        }
        // The stage's one pass writes its own first and last timestamp.
        let scope = self.open(key);
        let mut pass = self.encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some(name),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &c.view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &d.view,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                stencil_ops: d.format.has_stencil_aspect().then_some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                }),
            }),
            timestamp_writes: gfx::timing::pass_stamps(name).render(),
            occlusion_query_set: None,
            multiview_mask: self.stereo.as_ref().map(|_| crate::stereo::single_pass::MULTIVIEW_MASK),
        });
        if let Err(e) = gfx::renderer::encode_in_pass(&mut pass, &draws.packets) {
            logging::error_once!(target: "native_render", "frame graph: stage {name} packets: {e}; the pass is dropped");
        }
        drop(pass);
        if let Some(scope) = scope {
            scope.close(None);
        }
        self.report.draws += draws.packets.len() as u64;
        self.report.render_passes += 1;
    }
}

/// The slot name a stage's mirrored draw is listed under.
fn mirror_slot(slot: &'static str) -> &'static str {
    match slot {
        "opaque" => "opaque~mirror",
        "transparents" => "transparents~mirror",
        _ => "other~mirror",
    }
}

/// The window a stage in `slot` draws in on a frame-sized target of
/// `size`: its game view's viewport (`windows`, [`guest_rect`]) scaled to
/// the target. Retail draws a view's world, from its entry to its screen
/// effects (`Opaque` to `Transparents`), under that view's D3D viewport,
/// so nothing it draws (the first person's own projection included)
/// reaches another view. `None` for the other slots (the frame's post and
/// the overlay span the target), a view with no camera, or a window that
/// covers the target.
fn view_window(windows: &[(u8, (u32, u32, u32, u32))], slot: SlotAt, size: (u32, u32)) -> Option<gfx::ScissorRect> {
    if !matches!(slot.slot, Slot::Opaque | Slot::AfterOpaque | Slot::AfterLights | Slot::Transparents) {
        return None;
    }
    let &(_, (x, y, width, height)) = windows.iter().find(|(v, _)| *v == slot.view)?;
    let clip = frame_scene::ClipRect { x, y, width, height };
    let s = crate::overlay::scissor(&clip, [GUEST.0, GUEST.1], [size.0, size.1])?;
    let rect = gfx::ScissorRect { x: s.x, y: s.y, width: s.width, height: s.height };
    (!rect.covers(size.0, size.1)).then_some(rect)
}

/// The inputs a stage in `slot` gets on a target of `size`: its game
/// view's camera and fog ramps (`program::GAME_VIEW_GIVEN`), or none
/// outside a game view.
fn view_inputs(cameras: &Cameras, slot: SlotAt, size: (u32, u32)) -> ViewInputs {
    let camera = slot.slot.in_game_view().then(|| cameras.get(slot.view)).flatten();
    match camera {
        Some(camera) => {
            let mut inputs = crate::model_view::view_inputs(&camera, [GUEST.0, GUEST.1], [size.0, size.1]);
            inputs.eye_view = cameras.eye_view;
            crate::program::set_game_view_block(&mut inputs.constants, &camera);
            let fog = cameras.fog_registers(slot.view);
            let first = frame_scene::view_fog::FIRST;
            inputs.constants[first..first + fog.len()].copy_from_slice(&fog);
            inputs
        }
        None => ViewInputs {
            constants: std::array::from_fn(|_| [0.0; 4]),
            guest_size: GUEST,
            size,
            z_scale: D24_SCALE,
            eye_view: false,
            w_clip: None,
        },
    }
}

/// The attachments a frame opens on, bound before its first op.
pub const FRAME_TARGETS: (TargetRef, TargetRef) = (TargetRef::SceneColour, TargetRef::SceneDepth);

/// The frame's opening clear: opaque black, depth 1, stencil 0.
pub const FRAME_CLEAR: Clear = Clear { color: Some([0.0, 0.0, 0.0, 1.0]), depth: Some(1.0), stencil: Some(0), color_mask: None };

/// Draws `frame` on `targets` with `cameras` and submits it: the frame's
/// targets cleared ([`FRAME_TARGETS`], [`FRAME_CLEAR`]), then its ops.
/// A display walk hands back its timestamps unresolved ([`Walk::finish`]).
pub(crate) fn walk(
    gpu: &Gpu<'_>,
    targets: &mut Targets,
    frame: &mut Frame,
    cameras: &Cameras,
    options: RenderOptions,
    source: gfx::timing::Source,
) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
    walk_with(gpu, targets, frame, cameras, options, source, true)
}

/// Draws `frame` once per eye (the stereo draw, [`crate::stereo`]): the
/// first game view of `cameras` drawn twice on the two eye targets, its
/// camera's eyes ([`crate::stereo::eyes`]) - each eye the whole frame on
/// a target of its own, so the frame's whole-target ops (its clears, the
/// edge pass) cannot reach across; the present composes the two into
/// the window's halves. Each eye draws the ops outside the game views
/// too (the HUD, the UI, the movies, the fade) at no disparity: they sit
/// on the screen's plane. A frame with no game view (a movie, a menu
/// without a scene) draws whole on both eyes, so neither half keeps an
/// older frame. The report and the timing are the second eye's walk (the
/// first is timed on its own, `Source::Private`); the cameras the
/// caller holds stay the whole frame's own. `immersive` is the headset's
/// pose, latched once for the present: its pair
/// ([`crate::immersive::eyes`] on the retail or chase base) replaces
/// the derived one. A zoomed headset view draws each eye a second time
/// through [`crate::immersive::Scope::camera`] on `scope`'s scratch
/// targets, and composes that walk over the eye inside the scope's ring
/// only (the ring's ellipse, `BlitOptions::ring`). `insets` (inset
/// foveation, [`crate::immersive::InsetViews`]) draws each eye a second
/// time through its inset's window on the inset targets
/// ([`walk_insets`]).
#[allow(clippy::too_many_arguments)]
pub(crate) fn walk_eyes(
    gpu: &Gpu<'_>,
    eyes: &mut [Targets; 2],
    scope: &mut ScopeGear<'_>,
    frame: &mut Frame,
    cameras: &Cameras,
    options: RenderOptions,
    immersive: Option<&crate::immersive::ImmersivePose>,
    insets: Option<(&mut [Targets; 2], [[f32; 4]; 2])>,
    source: gfx::timing::Source,
) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
    crate::immersive::set_layered(crate::immersive::Layered::NONE);
    let Some((view, camera)) = cameras.views.first().copied() else {
        crate::immersive::clear_gameplay_overlays();
        let [left, right] = eyes;
        walk_with(gpu, left, frame, cameras, options, gfx::timing::Source::Private, false);
        let report = walk_with(gpu, right, frame, cameras, options, source, true);
        // UI-only and movie frames must not reuse the previous game's insets.
        if let (Some((targets, fovs)), Some(pose)) = (insets, immersive) {
            panel_insets(gpu, eyes, targets, scope.blitter, pose, fovs);
        }
        return report;
    };
    // On a Halo 1 level both eyes read one probe cube per view, which the
    // first eye's walk draws (`probe::Schedules::plan`); a Halo 2 level's
    // eyes keep a cube each.
    {
        let (first, second) = eyes.split_at_mut(1);
        second[0].share_probes(&first[0], probe::share_eyes(&frame.ops, &frame.scene, options));
    }
    let mut report = None;
    let pair = match immersive {
        Some(pose) => crate::immersive::drawn_eyes(&crate::immersive::drawn_base_camera(&camera), pose),
        None => crate::stereo::eyes(&camera),
    };
    // Both eyes' walks (and a scope's ring) share what is planned once per
    // draw from the two eyes: the sun tiles, the cascades, and in an
    // immersive draw every frustum test's one volume, the union of the
    // eyes as drawn (`crate::immersive::cull_camera_or`).
    crate::immersive::begin_eye_draw(pair, immersive.is_some());
    // The HUD stands on a plane ahead of the head and the reticle at the
    // firing ray's hit, each eye placing them through its own pose
    // (`crate::immersive::hud_placement`, read by the overlay stage).
    // A wide shot's face draws as the menu's world does: no HUD plane, no
    // reticle or scope, unless the shot asked for the HUD.
    // A flat draw (a menu's panel, a cutscene's theatre screen) is the game's
    // own picture: no head-placed HUD, reticle, markers, scope, pickup
    // bracket or HUD layer over it, as in the main menu's world.
    let screen_content = crate::immersive::drawn_main_menu() || crate::immersive::drawn_cinematic();
    let hide_gameplay_hud = screen_content || immersive.is_some_and(|pose| crate::wide_face::hides_hud(pose.id));
    let mut scopes = [None; 2];
    if immersive.is_none() || hide_gameplay_hud {
        crate::immersive::clear_gameplay_overlays();
    }
    if let Some(pose) = immersive.filter(|_| !hide_gameplay_hud) {
        // Reticle, markers and scope are seen along the retail camera.
        let base = crate::immersive::sight_camera(&camera);
        crate::immersive::set_hud(crate::immersive::hud_placements_dual(
            pose,
            &base,
            &pair,
            &crate::immersive::aim_point(&base),
            crate::immersive::aim_point_left().as_ref(),
        ));
        // A zoomed view keeps each eye unzoomed outside the scope's ring;
        // the ring's zoomed image is a second walk composed below.
        scopes = crate::immersive::scopes(&camera, &base, &pair);
        crate::immersive::set_scopes(scopes);
        // What `vr.rig` reads: the cameras this walk drew and where the
        // reticle stands in each eye.
        let aim = crate::immersive::aim_point(&base);
        crate::immersive::note_drawn(crate::immersive::DrawnRig {
            retail: camera,
            base: crate::immersive::drawn_base_camera(&camera),
            sight: base,
            eyes: pair,
            aim,
            aim_from_sim: crate::immersive::has_aim_point(),
            reticle: pair.map(|eye| crate::immersive::reticle_ndc(&eye, &aim)),
        });
    }
    // The camera the tick placed the first person's effects from, taken
    // through each eye as the eye is taken from the drawn camera: the
    // gun's rows stay in the drawn camera's frame while the eye walks off
    // it, so the births follow (`particle_set::first_person_camera`).
    // The HUD is its own layer unless a fade, a UI screen or a scope draws
    // (`crate::immersive::layers_for`): its target is cleared here, the
    // overlay stage fills it on the first eye's walk, and the eyes keep the
    // reticle and markers.
    let facts = layer_facts(frame);
    let layered = crate::immersive::layers_for(crate::immersive::LayerFacts {
        game_view: true,
        scope: scopes.iter().any(Option::is_some),
        ..facts
    });
    let cue_facts = crate::immersive::CueFacts {
        ui: facts.ui,
        fade: facts.fade,
        zoom: scopes.iter().any(Option::is_some) || crate::immersive::zoomed(),
    };
    if immersive.is_some() && !hide_gameplay_hud {
        // The pickup's bracket stands in each eye unless a UI screen, a
        // fade or a zoom draws (`immersive::cue_hidden`).
        crate::immersive::place_pickup(&pair, cue_facts);
        crate::immersive::set_layered(layered);
        if layered.hud {
            crate::hud_layer::clear(gpu.device, gpu.queue);
        }
    }
    let sealed_pair = cameras.sealed(view).map(|sealed| match immersive {
        Some(pose) => crate::immersive::drawn_eyes(&crate::immersive::drawn_base_camera(&sealed), pose),
        None => crate::stereo::eyes(&sealed),
    });
    record_cull_snapshot(frame, view, &camera, cameras.sealed(view), &pair, immersive);
    let table_of = |n: usize, camera: RenderCamera| eye_table(cameras, view, sealed_pair.as_ref(), n, camera);
    // Where the device draws multiview, the run of stages that read their
    // eye through the eye block is drawn once for both eyes
    // (docs/engine/native-render/stereo-single-pass.md); the rest of
    // each eye is walked as below.
    let runs = if crate::stereo::single_pass::multiview(gpu.device) {
        stereo_run::run(frame, view, gpu.device, &options)
    } else {
        Vec::new()
    };
    if !runs.is_empty() {
        let eyes_drawn = stereo_run::Eyes {
            cameras: [table_of(0, pair[0]), table_of(1, pair[1])],
            pair,
            scopes: std::array::from_fn(|n| scopes[n].map(|ring| (ring, table_of(n, ring.camera(&pair[n]))))),
            immersive: immersive.is_some(),
        };
        report = Some(stereo_run::walk(gpu, eyes, scope, frame, &eyes_drawn, options, source, runs));
    }
    let walked_apart = report.is_none();
    for (n, (eye, targets)) in pair.into_iter().zip(eyes.iter_mut()).enumerate().filter(|_| walked_apart) {
        crate::immersive::set_eye(immersive.map(|_| n));
        crate::pass_tree::set_eye(Some(n));
        // The first eye is timed on its own submission; the second carries
        // the caller's source, so the frame's timing is the last eye's.
        let eye_source = if n == 0 { gfx::timing::Source::Private } else { source };
        crate::immersive::set_walk_camera(Some(eye));
        let drawn = walk_with(gpu, targets, frame, &table_of(n, eye), options, eye_source, n == 1);
        if let Some(ring) = scopes[n] {
            let zoomed = ring.camera(&eye);
            crate::immersive::set_walk_camera(Some(zoomed));
            draw_scope(gpu, targets, scope, frame, &table_of(n, zoomed), options, &ring);
        }
        if n == 1 {
            report = Some(drawn);
        }
    }
    if let (Some((targets, fovs)), Some(pose)) = (insets, immersive) {
        if screen_content && !crate::wide_face::is_face_id(pose.id) {
            panel_insets(gpu, eyes, targets, scope.blitter, pose, fovs);
        } else {
            let walk = InsetWalk { view, camera, pose, fovs, hide_gameplay_hud, cue_facts };
            walk_insets(gpu, eyes, targets, scope, frame, cameras, options, &walk);
        }
    }
    crate::immersive::set_walk_camera(None);
    crate::immersive::set_eye(None);
    crate::pass_tree::set_eye(None);
    crate::immersive::end_eye_draw();
    crate::immersive::end_layered();
    report.unwrap()
}

/// A second camera walk would put the entire screen-space UI, subtitles
/// and fades inside the centre patch. Sample the completed eye instead.
/// This keeps the codec atlas and the viewer's feathered window unchanged.
fn panel_insets(
    gpu: &Gpu<'_>,
    eyes: &mut [Targets; 2],
    targets: &mut [Targets; 2],
    blitter: &mut gfx::blit::Blitter,
    pose: &crate::immersive::ImmersivePose,
    fovs: [[f32; 4]; 2],
) {
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    for n in 0..2 {
        let src = eyes[n].get(gpu.device, TargetRef::SceneColour).expect("eye colour");
        let dst = targets[n].get(gpu.device, TargetRef::SceneColour).expect("inset colour");
        let opts = gfx::blit::BlitOptions {
            src_rect: crate::immersive::panel_inset_rect(pose.eyes[n].2, fovs[n]),
            linear: true,
            ..Default::default()
        };
        blitter.blit_on(gpu.device, &mut encoder, &src.view, &dst.view, dst.format, opts);
        targets[n].end_draw();
    }
    gpu.queue.submit([encoder.finish()]);
}

/// The camera table eye `n`'s walk draws with: `camera` for the game view
/// `view`, that eye's own of the `sealed` pair for the view's sealed
/// camera, the rest of `cameras` as they are.
fn eye_table(cameras: &Cameras, view: u8, sealed: Option<&[RenderCamera; 2]>, n: usize, camera: RenderCamera) -> Cameras {
    Cameras {
        eye_view: true,
        views: vec![(view, camera)],
        sealed: match sealed {
            Some(pair) => cameras.sealed.iter().map(|&(v, c)| (v, if v == view { pair[n] } else { c })).collect(),
            None => cameras.sealed.clone(),
        },
        fog: cameras.fog.clone(),
        aux: cameras.aux.clone(),
        counts: cameras.counts,
    }
}

/// What the inset walks of a two-eye draw are made from ([`walk_insets`]).
struct InsetWalk<'a> {
    view: u8,
    /// The scene's camera for `view`, as the eyes' walk had it.
    camera: RenderCamera,
    pose: &'a crate::immersive::ImmersivePose,
    fovs: [[f32; 4]; 2],
    hide_gameplay_hud: bool,
    cue_facts: crate::immersive::CueFacts,
}

/// Inset foveation (docs/extensions/game/vr-head-look.md, "Inset
/// foveation"): each eye drawn again from the same pose through its
/// inset's window (`walk.fovs`) on `targets`, after the eyes' own walks
/// and inside the same two-eye draw, so every plan made once per draw
/// (the sun tiles, the cascades, the volume grids) is the eyes' and is
/// not made again. Each inset reads its eye's probe cubes and draws none,
/// the culls narrow to the insets ([`crate::immersive::narrow_eye_cull`]),
/// and the HUD layer stays the eye's walk's. The reticle, markers, pickup
/// and scope are placed through the inset's own lens, so they stand where
/// the eye's walk put them. Where the device draws multiview the two
/// insets are one walk ([`stereo_run`]), otherwise one each.
#[allow(clippy::too_many_arguments)]
fn walk_insets(
    gpu: &Gpu<'_>,
    eyes: &[Targets; 2],
    targets: &mut [Targets; 2],
    scope: &mut ScopeGear<'_>,
    frame: &mut Frame,
    cameras: &Cameras,
    options: RenderOptions,
    walk: &InsetWalk<'_>,
) {
    let pose = walk.pose.with_eye_fovs(walk.fovs);
    let pair = crate::immersive::drawn_eyes(&crate::immersive::drawn_base_camera(&walk.camera), &pose);
    crate::immersive::narrow_eye_cull(&pair);
    crate::immersive::set_inset_walk(true);
    let mut scopes = [None; 2];
    if !walk.hide_gameplay_hud {
        let base = crate::immersive::sight_camera(&walk.camera);
        crate::immersive::set_hud(crate::immersive::hud_placements_dual(
            &pose,
            &base,
            &pair,
            &crate::immersive::aim_point(&base),
            crate::immersive::aim_point_left().as_ref(),
        ));
        scopes = crate::immersive::scopes(&walk.camera, &base, &pair);
        crate::immersive::set_scopes(scopes);
        crate::immersive::place_pickup_inset(&pair, walk.cue_facts);
    }
    for (inset, eye) in targets.iter_mut().zip(eyes.iter()) {
        // Same position as its eye: the eye's cubes are the inset's.
        inset.share_probes(eye, true);
    }
    let sealed = cameras.sealed(walk.view).map(|sealed| crate::immersive::drawn_eyes(&crate::immersive::drawn_base_camera(&sealed), &pose));
    let table_of = |n: usize, camera: RenderCamera| eye_table(cameras, walk.view, sealed.as_ref(), n, camera);
    let runs = if crate::stereo::single_pass::multiview(gpu.device) {
        stereo_run::run(frame, walk.view, gpu.device, &options)
    } else {
        Vec::new()
    };
    let private = gfx::timing::Source::Private;
    if !runs.is_empty() {
        let drawn = stereo_run::Eyes {
            cameras: [table_of(0, pair[0]), table_of(1, pair[1])],
            pair,
            scopes: std::array::from_fn(|n| scopes[n].map(|ring| (ring, table_of(n, ring.camera(&pair[n]))))),
            immersive: true,
        };
        stereo_run::walk(gpu, targets, scope, frame, &drawn, options, private, runs);
    } else {
        for (n, (eye, inset)) in pair.into_iter().zip(targets.iter_mut()).enumerate() {
            crate::immersive::set_eye(Some(n));
            crate::pass_tree::set_eye(Some(n));
            crate::immersive::set_walk_camera(Some(eye));
            walk_with(gpu, inset, frame, &table_of(n, eye), options, private, false);
            if let Some(ring) = scopes[n] {
                let zoomed = ring.camera(&eye);
                crate::immersive::set_walk_camera(Some(zoomed));
                draw_scope(gpu, inset, scope, frame, &table_of(n, zoomed), options, &ring);
            }
        }
    }
    for inset in targets.iter_mut() {
        inset.end_draw();
    }
    crate::immersive::set_inset_walk(false);
}

/// Records this two-eye draw in the cull snapshot ring
/// ([`crate::cull_snapshot`], `vr.cull_snapshot`): the cameras it stands
/// on and culls by, and while counting is armed each eye's object counts.
fn record_cull_snapshot(
    frame: &Frame,
    view: u8,
    camera: &RenderCamera,
    sealed: Option<RenderCamera>,
    pair: &[RenderCamera; 2],
    immersive: Option<&crate::immersive::ImmersivePose>,
) {
    use crate::cull_snapshot::{EyeRecord, PoseId, Record, armed, count_view, push};
    let scene = &frame.scene;
    let cull = crate::immersive::cull_camera_or(*camera);
    let counting = armed();
    let margin = crate::immersive::walk_eyes().map_or(0.0, |w| w.margin);
    let eye = |n: usize| EyeRecord {
        camera: pair[n],
        xr_fov: immersive.map(|p| p.eyes[n].2),
        counts: counting.then(|| count_view(scene, view, &pair[n], &cull, margin)).flatten(),
    };
    let v = scene.views.iter().enumerate().find(|(_, v)| v.key.kind == ViewKind::Game && v.key.view == view);
    push(Record {
        seq: 0,
        map_epoch: scene.id.map_epoch,
        frame: scene.id.frame,
        tick: scene.id.tick,
        pose: immersive.map(|p| PoseId { epoch: p.epoch, id: p.id, time: p.time }),
        head: immersive.map(|p| p.head),
        scene_camera: *camera,
        sealed_camera: sealed,
        gather_eyes: v.and_then(|(_, v)| v.eyes),
        cull_camera: cull,
        cull_is_cover: immersive.is_some(),
        margin,
        head_speed: crate::immersive::head_angular_speed(),
        visibility: v.and_then(|(i, _)| scene.cluster_gathers.get(i)?.as_ref()).map(|g| g.source.name()),
        eyes: [eye(0), eye(1)],
    });
}

/// What `frame` holds above the game that keeps the HUD from being its own
/// layer: a fade, or anything but HUD items in the overlay (the pause
/// menu, a dialog, a movie, the pointer), read from the frame's overlay
/// stages and its scene's overlay list.
fn layer_facts(frame: &Frame) -> crate::immersive::LayerFacts {
    use frame_scene::ViewSlot;
    let stages = frame.ops.iter().filter_map(|op| match op {
        FrameOp::Stage { stage, .. } => stage.overlay(),
        _ => None,
    });
    let mut facts = crate::immersive::LayerFacts::default();
    for overlay in stages.chain(std::iter::once(&frame.scene.overlay)) {
        for item in &overlay.items {
            match item.slot {
                ViewSlot::Fade => facts.fade = true,
                ViewSlot::Ui => facts.ui = true,
                _ => {}
            }
        }
    }
    facts
}

/// The scratch a scope's zoomed walk draws on and the blitter that
/// composes it: the renderer's, kept across frames.
pub(crate) struct ScopeGear<'a> {
    pub targets: &'a mut Option<Targets>,
    pub blitter: &'a mut gfx::blit::Blitter,
}

/// The scope's zoomed image over `eye` with the rest of the eye dimmed:
/// `frame` walked again on the
/// scratch targets through the scope's camera (`cameras`), then its ring
/// (the ellipse, inside its bounding box) blitted onto the eye's colour,
/// so only the ring is zoomed and the rest of the eye keeps its unzoomed
/// walk. The HUD and the reticle sit in both walks at the same place (the
/// placements are the eye's), so the ring shows them as the eye does.
#[allow(clippy::too_many_arguments)]
fn draw_scope(
    gpu: &Gpu<'_>,
    eye: &mut Targets,
    gear: &mut ScopeGear<'_>,
    frame: &mut Frame,
    cameras: &Cameras,
    options: RenderOptions,
    ring: &crate::immersive::Scope,
) {
    // A sight's lens is drawn smaller than the eye (`sight.lens_scale`): it
    // is a small part of the view, sampled linearly into the ring.
    let scale = eye.scale().scaled_by(ring.lens_scale);
    let scratch = gear.targets.get_or_insert_with(|| Targets::new(scale));
    scratch.set_scale(scale);
    // The ring reads its eye's probes and draws none of their faces.
    scratch.share_probes(eye, probe::share_eyes(&frame.ops, &frame.scene, options));
    walk_with(gpu, scratch, frame, cameras, options, gfx::timing::Source::Private, false);
    let (Some(src), Some(dst)) = (scratch.get(gpu.device, TargetRef::SceneColour), eye.get(gpu.device, TargetRef::SceneColour)) else {
        return;
    };
    let Some((ellipse, [x, y, w, h])) = ring.texels(dst.size) else { return };
    let (tw, th) = (dst.size.0 as f32, dst.size.1 as f32);
    let opts = gfx::blit::BlitOptions {
        src_rect: [x as f32 / tw, y as f32 / th, w as f32 / tw, h as f32 / th],
        linear: true,
        dst_rect: Some([x, y, w, h]),
        ring: Some(ellipse),
        ..Default::default()
    };
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    gear.blitter.blit_on(gpu.device, &mut encoder, &src.view, &dst.view, dst.format, opts);
    // The world outside the lens keeps `SCOPE_DIM` of its brightness,
    // easing back to full at the lens's edge: black over the eye outside
    // the ellipse, from `SCOPE_FEATHER` lens radii out.
    if ring.dims {
        let shade = gfx::blit::BlitOptions {
            dst_rect: Some([0, 0, dst.size.0, dst.size.1]),
            ring: Some(ellipse),
            shade: Some((1.0 - vr_tuning::get().scope.dim, vr_tuning::get().scope.feather)),
            ..Default::default()
        };
        gear.blitter.blit_on(gpu.device, &mut encoder, &src.view, &dst.view, dst.format, shade);
    }
    gpu.queue.submit([encoder.finish()]);
}

/// One walk of `frame` onto `targets`: [`walk`], or one stereo eye's.
/// `reported`: the walk's report is the draw's (a flat walk, the second
/// eye's); a walk whose report is dropped (the first eye's, a scope
/// ring's) and that no observer watches leaves Vibey's choice of lights,
/// which only the report counts, to the reported one.
#[allow(clippy::too_many_arguments)]
fn walk_with(
    gpu: &Gpu<'_>,
    targets: &mut Targets,
    frame: &mut Frame,
    cameras: &Cameras,
    options: RenderOptions,
    source: gfx::timing::Source,
    reported: bool,
) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
    frame.plan();
    let mut walk = Stepped::begin(gpu, targets, frame, cameras, options, source, reported);
    let all = 0..frame.ops.len();
    walk.ops(frame, cameras, all);
    walk.finish(frame)
}

/// A walk of a frame in progress ([`walk_with`]), stepped over ranges of
/// the frame's ops: a stereo draw walks each eye's ops before and after
/// its multiview run ([`stereo_run`]) in turn.
struct Stepped<'a, 'g> {
    walk: Walk<'a, 'g>,
    /// The graph's own stages, by the op they follow ([`graph_stages`]).
    extra: HashMap<usize, Vec<(SlotAt, Box<dyn Stage>)>>,
    /// The op the edge pass and the grade follow.
    smooth_after: Option<usize>,
    grade_after: Option<usize>,
    /// A pending particle view, or a completed opaque contact pass.
    contact_view: Option<u8>,
    contact_drawn: bool,
    /// The map's cloud layer, and the game views it and the mist draw over
    /// (by their last op).
    clouds: Option<sky_clouds::SkyClouds>,
    /// The level's mist, over the same views ([`crate::mist::drawn_with`]).
    mist: Option<crate::mist::Level>,
    cloud_views: Vec<(usize, u8)>,
    /// The level's weather ([`crate::falling::drawn_with`]), and the game
    /// views it draws over: by the op their effects follow, with whether the
    /// level's own weather is on in the view.
    falling: Option<crate::falling::Level>,
    falling_views: Vec<(usize, u8, bool)>,
    /// A strike's light now, and the walk's clock on the wall.
    flash: [f32; 3],
    seconds: f64,
    /// The frame is a cut (a load, a revert, a BSP switch): the clouds'
    /// sky cube is drawn again.
    cut: bool,
    /// The lake mirrors, by the op they follow ([`lake::plan`]), and the
    /// colour their targets are cleared to (the frame's opening clear's).
    lakes: Vec<lake::LakeMirror>,
    lake_clear: [f32; 4],
    /// The live environment probes' faces this walk draws, after the op
    /// they follow ([`probe::plan`]).
    probes: Vec<probe::ProbePlan>,
}

impl<'a, 'g> Stepped<'a, 'g> {
    /// The walk's setup and the frame's opening clear.
    #[allow(clippy::too_many_arguments)]
    fn begin(
        gpu: &'a Gpu<'g>,
        targets: &'a mut Targets,
        frame: &mut Frame,
        cameras: &Cameras,
        options: RenderOptions,
        source: gfx::timing::Source,
        reported: bool,
    ) -> Self {
        // A value whose stage is not built is named, never drawn as retail.
        if let Some(what) = options.unbuilt() {
            logging::error_once!(target: "native_render", "frame graph: {what}");
        }
        crate::options::set_texture_filtering(options.texture_filtering);
        crate::options::set_lightmap_filtering(options.lightmap_filtering);
        crate::options::set_lightmaps(options.lightmaps);
        // The frame step makes glow lights only while a walk draws them.
        crate::glow_lights::note_lighting(options.lighting);
        // And the material looks' weight (docs/engine/native-render/material-look.md).
        crate::material_look::note_lighting(options.lighting);
        // The last walk's world draws by lightmap source, for `lighting.state`.
        crate::bundle_world::DRAWN.publish();
        crate::options::set_reflections(options.reflections);
        crate::options::set_soft_particles(options.soft_particles);
        // The Dynamic lighting's world stage notes the sun again in this walk,
        // so a walk with none draws no glare.
        crate::glamour::note_sun(None);
        // So are the live light and the sky's tint: a walk under Retail
        // leaves the fog, the clouds and a family's day words as authored.
        crate::sun_live::note_light(None);
        crate::atmosphere::note_tint(None);
        crate::glamour::note_enabled(options.glamour == Glamour::On);
        // The guest's shadow maps are tiles at `shadow_scale` of the guest's
        // size ("Shadows"): the map target is made at least that big.
        targets.set_shadow_floor(crate::lighting::shadow_scale(1, options.shadows));
        crate::sun_world::set_receive_live(options.lighting == crate::lighting::Lighting::Dynamic);
        // The sun's cascades are held only while a mode that draws them does
        // (48 MiB); a switch builds or frees them here, ahead of every holder.
        crate::sun_world::sync_cascades(gpu.device, gpu.queue);
        // The live sun's sweeps run on this tick (`sun_live`), not the wall clock.
        crate::sun_live::note_tick(frame.scene.id.tick);
        // The level's weather stands in for the original's sheets, which the
        // ribbon stages made below then leave out.
        let falling = crate::falling::drawn_with(&options, frame.scene.id);
        crate::falling::note_drawn(falling.is_some());
        // A script's cloud-cover fade runs on it too (`cloud_cover`).
        crate::cloud_cover::advance(frame.scene.id.tick);
        let observer = frame.observe.take().map(|make| make(frame.scene.id, options));
        let lakes = lake::plan(&frame.ops, cameras, options);
        let (probes, family_only) = probe::plan(&frame.ops, cameras, options, &frame.scene, targets);
        // A family-only probe reads no screen copy. Keep partial cubes
        // out of the water and translated passes' late reflection rows.
        let late_probes = if family_only { &[][..] } else { probes.as_slice() };
        let early = (frame.scene.halo1 && !late_probes.is_empty()).then(|| targets.early_view(gpu.device).view);
        let contact_view = if options.glamour == Glamour::On {
            frame.particles.as_deref().and_then(|set| particles::contact_view(set, cameras))
        } else {
            None
        };
        let extra = graph_stages(frame, cameras, &options, &lakes, late_probes, early.as_ref());
        let cut = frame.scene.cut.0 != 0;
        let Frame { scene, ops, .. } = frame;
        let _ = reported;
        let mut walk = Walk::new(gpu, targets, options, scene.id, observer, source);
        walk.lakes = !lakes.is_empty();
        walk.probes = !late_probes.is_empty();
        walk.early_frame = early.is_some();
        walk.early_rows = probes.iter().map(|p| (p.view, reflections::Rows { probe: p.ready, mirror: false })).collect();
        walk.late_rows = rows_of_views(ops, &lakes, late_probes);
        // The graph opens every frame on the scene's targets, cleared: no
        // guest view setup binds or clears them (`render_bridge::one_frame`).
        let (colour, depth) = FRAME_TARGETS;
        let clear = Clear { color: scene.clear_colour.or(FRAME_CLEAR.color), ..FRAME_CLEAR };
        walk.clear(colour, depth, clear);
        let lake_clear = clear.color.unwrap_or([0.0, 0.0, 0.0, 1.0]);
        // Edge anti-aliasing smooths the scene after the last game view's last
        // op and its graph stages, before the HUD and the UI draw.
        let smooth_after = (options.anti_aliasing == AntiAliasing::Edge)
            .then(|| last_stages(ops, Slot::in_game_view).into_iter().map(|(i, _)| i).max())
            .flatten();
        // Clouds draw over each game view after its last op, before Edge and
        // Glamour take them in, on a map with a cloud layer (its `clds` tag),
        // and never under Retail.
        // A sky has one kind of cloud: a layer that lists painted clouds
        // draws only in a sky that has them to give, and that sky then leaves
        // them out as it is recorded (`sky_clouds::drawn`).
        let listed = !sky_clouds::painted().is_empty();
        let gives = last_stages(ops, Slot::in_game_view).iter().any(|&(_, view)| gives_clouds(ops, view));
        let clouds = crate::clouds::drawn_with(&options).then(sky_clouds::get).flatten().filter(|_| gives || !listed);
        sky_clouds::note_drawn(clouds.is_some(), gives);
        // A level's mist draws over them, at the same place.
        let mist = crate::mist::drawn_with(&options, scene.id);
        let cloud_views = if clouds.is_some() || mist.is_some() { cloud_anchors(ops) } else { Vec::new() };
        // What falls draws where the original's sheets do, over the water and
        // the glass behind it.
        let falling_views = match &falling {
            Some(level) if level.weather.draws() => effects_anchors(ops, sky_stage::before_transparents)
                .into_iter()
                .map(|(at, view, _)| {
                    let own = scene.views.iter().find(|v| v.key.view == view);
                    (at, view, own.is_some_and(|v| v.effects.plates().next().is_some()))
                })
                .collect(),
            _ => Vec::new(),
        };
        let flash = falling.as_ref().map_or([0.0; 3], crate::falling::Level::flash);
        let seconds = crate::falling::wall(crate::immersive::walk_eyes().map(|w| w.draw));
        // Glamour grades the scene after that, at the same place.
        let grade_after = (options.glamour == Glamour::On)
            .then(|| last_stages(ops, Slot::in_game_view).into_iter().map(|(i, _)| i).max())
            .flatten();
        Self { walk, extra, smooth_after, grade_after, contact_view, contact_drawn: false, clouds, mist, cloud_views, falling, falling_views, flash, seconds, cut, lakes, lake_clear, probes }
    }

    /// Ops `range` of `frame` with `cameras`: each op, then what the graph
    /// draws after it ([`Self::after`]).
    fn ops(&mut self, frame: &mut Frame, cameras: &Cameras, range: std::ops::Range<usize>) {
        // Every stage draws by the projection factor its frame was sealed
        // with, however long after the seal, and however often, it is drawn.
        let _drawing = crate::stage::Drawing::enter(frame);
        let Frame { scene, ops, .. } = frame;
        self.walk.windows = cameras.windows();
        let view = |slot: SlotAt, size: (u32, u32)| view_inputs(cameras, slot, size);
        for i in range {
            if let FrameOp::Mirror { view: mirrored, words, height } = &ops[i] {
                let (mirrored, words, height) = (*mirrored, **words, *height);
                if self.walk.options.reflections != Reflections::Retail {
                    // The view as this walk draws it (a display frame's
                    // blend, a VR eye's) reflected about the water, on the
                    // guest's window of target 0x15 (`mirror::ocean_words`).
                    let words = match cameras.get(mirrored) {
                        Some(_) => {
                            let drawn = view(SlotAt { slot: Slot::Opaque, view: mirrored }, mirror::GUEST);
                            mirror::ocean_words(&drawn.constants, &words, height)
                        }
                        None => words,
                    };
                    self.walk.mirror(&mut ops[..i], mirrored, &words, height, &view);
                }
            } else {
                if let FrameOp::Stage { stage, .. } = &mut ops[i] {
                    stage.set_model_rows(&scene.rows);
                    stage.set_casters(scene, self.walk.options.shadows);
                    stage.set_aux_depth(cameras.aux_swaps());
                    stage.set_bounds(scene);
                }
                self.walk.op(&mut ops[i], &view);
            }
            self.after(i, ops, cameras, &view);
        }
    }

    /// What the graph draws after op `i`: the lake mirrors there, its own
    /// stages there, then the edge pass and the grade where they follow it.
    fn after(&mut self, i: usize, ops: &mut [FrameOp], cameras: &Cameras, view: &dyn Fn(SlotAt, (u32, u32)) -> ViewInputs) {
        let lakes: Vec<lake::LakeMirror> = self.lakes.iter().filter(|m| m.at == i).copied().collect();
        for m in &lakes {
            self.walk.lake_mirror(ops, m, self.lake_clear, view, cameras, self.cut);
        }
        let probes: Vec<probe::ProbePlan> = self.probes.iter().filter(|p| p.at == i).cloned().collect();
        for p in &probes {
            self.walk.probe(ops, p, self.lake_clear, view);
        }
        let mut stages = self.extra.remove(&i).unwrap_or_default();
        // Where clouds or mist draw, the sky's own stages here (the sun's disc
        // among them) go first: the disc is behind them, not on them.
        if self.cloud_views.iter().any(|(at, _)| *at == i) {
            let (sky, rest) = sky_first(stages, |(_, s)| s.name());
            for (slot, mut stage) in sky {
                self.walk.stage(slot, &mut *stage, view);
            }
            stages = rest;
        }
        // Then the clouds, ahead of the particles and every transparent,
        // which lie over them, and ahead of the guest's screen effects, the
        // cinematic grade, bloom and Glamour, which grade the sky and the
        // clouds alike.
        let slot = match &ops[i] {
            FrameOp::Stage { slot, .. } => slot.slot.name(),
            _ => Slot::AfterLights.name(),
        };
        if let Some(look) = &self.clouds {
            let listed = !sky_clouds::painted().is_empty();
            for &(_, game_view) in self.cloud_views.iter().filter(|(at, _)| *at == i) {
                // A sky with none of the listed painted clouds has its own.
                let gives = gives_clouds(ops, game_view);
                if listed && !gives {
                    continue;
                }
                // The painted clouds this view's sky left out say where these
                // are, unless they place themselves.
                let standing_in = gives && !look.own_place;
                if let Some(camera) = cameras.get(game_view) {
                    // The map's painted sky, which the clouds sit in.
                    self.walk.sky_cube(ops, game_view, &camera, self.lake_clear, self.cut, view);
                    if standing_in {
                        self.walk.paint_cube(ops, game_view, &camera, self.lake_clear, self.cut, view);
                    }
                    self.walk.clouds(game_view, slot, &camera, look, standing_in);
                }
            }
        }
        // The mist lies in front of the clouds.
        if let Some(level) = &self.mist {
            for &(_, game_view) in self.cloud_views.iter().filter(|(at, _)| *at == i) {
                if let Some(camera) = cameras.get(game_view) {
                    self.walk.mist(game_view, slot, &camera, level, self.flash);
                }
            }
        }
        for (slot, mut stage) in stages {
            if self.contact_view == Some(slot.view)
                && stage.pass() == Some(crate::passes::Pass::Particles)
                && crate::passes::drawn(crate::passes::Pass::Particles)
            {
                self.contact_view = None;
                self.contact_drawn = cameras.get(slot.view).is_some_and(|camera| self.walk.contact(&camera));
            }
            self.walk.stage(slot, &mut *stage, view);
        }
        // What falls is in front of the particles there.
        if let Some(level) = &self.falling {
            for &(_, game_view, here) in self.falling_views.iter().filter(|(at, ..)| *at == i) {
                if let Some(camera) = cameras.get(game_view) {
                    let misted = self.mist.is_some() && self.cloud_views.iter().any(|(at, v)| *v == game_view && *at <= i);
                    self.walk.falling(game_view, slot, &camera, level, misted, here, self.seconds);
                }
            }
        }
        // The scratch view lives only across these adjacent stages. With
        // no grade at this op, Edge must finish in the scene attachment.
        let grading = self.grade_after == Some(i);
        let smoothed = if self.smooth_after == Some(i) { self.walk.anti_alias(grading) } else { None };
        if grading {
            let slot = match &ops[i] {
                FrameOp::Stage { slot, .. } => Some(*slot),
                _ => None,
            };
            let lens = slot.filter(|_| !self.contact_drawn).and_then(|s| cameras.get(s.view));
            self.walk.glamour(smoothed.as_ref(), slot, lens, view);
        }
    }

    /// Whether anything of the graph's own follows op `i`.
    fn follows(&self, i: usize) -> bool {
        self.extra.get(&i).is_some_and(|s| !s.is_empty())
            || self.smooth_after == Some(i)
            || self.grade_after == Some(i)
            || self.cloud_views.iter().any(|(at, _)| *at == i)
            || self.lakes.iter().any(|m| m.at == i)
            || self.probes.iter().any(|p| p.at == i)
    }

    fn finish(self, frame: &Frame) -> (FrameReport, Option<gfx::timing::ActiveFrame>) {
        // Include the face's object count once its draws have been recorded.
        if self.walk.source != gfx::timing::Source::Private {
            probe::publish(self.walk.targets.probe_stats(&self.probes));
        }
        self.walk.finish(&frame.scene)
    }
}

/// What each game view's late rows hold (the copy stage's,
/// `reflections::plan`): its probe where one is planned for it, its lake
/// mirrors where the frame draws any for it.
fn rows_of_views(ops: &[FrameOp], lakes: &[lake::LakeMirror], probes: &[probe::ProbePlan]) -> Vec<(u8, reflections::Rows)> {
    let mut out: Vec<(u8, reflections::Rows)> = Vec::new();
    for op in ops {
        let FrameOp::Stage { slot, .. } = op else { continue };
        if !slot.slot.in_game_view() || out.iter().any(|(v, _)| *v == slot.view) {
            continue;
        }
        let view = slot.view;
        out.push((view, reflections::Rows { probe: probes.iter().any(|p| p.view == view), mirror: lakes.iter().any(|m| m.view == view) }));
    }
    out
}

/// `f` drawn on `r`'s display targets, each view's camera blended from
/// `from`'s scene by its fraction when given ([`Renderer::draw`]).
pub fn draw(r: &mut crate::renderer::Renderer, f: &mut Frame, from: Option<(&FrameScene, f32)>) -> FrameReport {
    r.draw(f, from).0
}

/// `frame` drawn privately at `scale` on targets of its own and read back.
pub(crate) fn capture(
    gpu: &Gpu<'_>,
    ctx: &gfx::GfxContext,
    frame: &mut Frame,
    mut targets: Targets,
    options: RenderOptions,
) -> CapturedFrame {
    let cameras = Cameras::of(&frame.scene, None);
    let (report, _) = walk(gpu, &mut targets, frame, &cameras, options, gfx::timing::Source::Private);
    let colour = targets.get(gpu.device, TargetRef::SceneColour).expect("scene colour");
    let rgba = gfx::readback::read_texture(ctx, &colour.texture, wgpu::TextureAspect::All, 4, colour.size);
    CapturedFrame {
        size: [colour.size.0, colour.size.1],
        rgba,
        id: frame.scene.id,
        scene_hash: summary_hash(&frame.scene),
        report,
    }
}

/// A cloud layer as the day lights it
/// (docs/engine/native-render/lighting/day-night.md, "Sunrise and
/// sunset"): while the true sun reaches the layer's base (`cloud`, its
/// light there over the authored sun's, `atmosphere::cloud_sun`), its
/// sun is that light, times the share of the disc the world leaves, and
/// its direction the true sun's, which past the ground's sunset is under
/// the base, so the light march lights the base from below; after, the
/// light that casts by its weight (the moon's colour at night). Its
/// ambient follows the sky's mean tint and its sky light that tint's
/// luminance. The second is the sun's direction where it is not the
/// light that casts.
fn lit_clouds(
    look: &sky_clouds::SkyClouds, light: &crate::day_cycle::Light, tint: &crate::atmosphere::SkyTint, cloud: [f32; 3],
) -> (sky_clouds::SkyClouds, Option<[f32; 3]>) {
    let m = tint.mean();
    let lum = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    let sunlit = lum(cloud) > 1e-5;
    let (strength, colour, to_sun) = if sunlit {
        let twilight = light.moon.is_some() || light.to_light != light.to_sun || light.weight <= 0.0;
        (look.sun_strength * light.seen, cloud, twilight.then_some(light.to_sun))
    } else {
        (look.sun_strength * light.weight, light.moon.unwrap_or([1.0; 3]), None)
    };
    let lit = sky_clouds::SkyClouds {
        sun_strength: strength,
        sun_tint: std::array::from_fn(|c| look.sun_tint[c] * colour[c]),
        ambient: std::array::from_fn(|c| look.ambient[c] * m[c]),
        sky_strength: look.sky_strength * lum(m),
        ..*look
    };
    (lit, to_sun)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Named;
    impl Stage for Named {
        fn name(&self) -> &'static str {
            "named"
        }
        fn record(&mut self, _: &ExternalAttachments, _: &ViewInputs) -> StageWork {
            unimplemented!("test: record")
        }
    }

    fn stage(slot: Slot, view: u8) -> FrameOp {
        FrameOp::Stage { slot: SlotAt { slot, view }, stage: Box::new(Named) }
    }

    /// Split screen: each view's world draws stay in its own half, as the
    /// D3D viewport kept them; the post and the overlay span the target,
    /// and a single full-screen view is not clipped.
    #[test]
    fn a_split_views_world_stages_draw_only_in_its_window() {
        let halves = [(0, (0, 0, 640, 240)), (1, (0, 240, 640, 240))];
        let size = (2560, 1440);
        let at = |slot, view| SlotAt { slot, view };
        let top = gfx::ScissorRect { x: 0, y: 0, width: 2560, height: 720 };
        let bottom = gfx::ScissorRect { x: 0, y: 720, width: 2560, height: 720 };
        for slot in [Slot::Opaque, Slot::AfterOpaque, Slot::AfterLights, Slot::Transparents] {
            assert_eq!(view_window(&halves, at(slot, 0), size), Some(top));
            assert_eq!(view_window(&halves, at(slot, 1), size), Some(bottom));
        }
        for slot in [Slot::AfterPost, Slot::Overlay, Slot::Outside] {
            assert_eq!(view_window(&halves, at(slot, 0), size), None);
        }
        assert_eq!(view_window(&halves, at(Slot::Transparents, 2), size), None);
        assert_eq!(view_window(&[(0, (0, 0, 640, 480))], at(Slot::Transparents, 0), size), None);
    }

    /// The sun's disc is a stage of the sky's at the clouds' own op, and is
    /// behind them.
    #[test]
    fn the_skys_stages_go_ahead_of_the_clouds_and_the_rest_keep_their_order() {
        let stages = vec!["reflection copy", sky_stage::NAME, "particles", sky_stage::REPLAY_NAME, "markers"];
        let (sky, rest) = sky_first(stages, |s| *s);
        assert_eq!(sky, [sky_stage::NAME, sky_stage::REPLAY_NAME]);
        assert_eq!(rest, ["reflection copy", "particles", "markers"]);
    }

    /// The clouds follow a view's last stage before its transparents, so
    /// every screen effect, glow and cinematic stage (transparents slot)
    /// and the post's end draws over them.
    #[test]
    fn the_clouds_pass_precedes_the_screen_effect_and_colour_passes() {
        let ops = vec![
            stage(Slot::Opaque, 0),
            stage(Slot::AfterLights, 0),
            stage(Slot::Transparents, 0),
            stage(Slot::Transparents, 0),
            stage(Slot::AfterPost, 0),
            stage(Slot::Overlay, 0),
            stage(Slot::Opaque, 1),
            stage(Slot::Transparents, 1),
        ];
        let anchors = cloud_anchors(&ops);
        assert_eq!(anchors, [(1, 0), (6, 1)]);
        for (at, view) in anchors {
            for (i, op) in ops.iter().enumerate() {
                let FrameOp::Stage { slot, .. } = op else { continue };
                if slot.view == view && slot.slot >= Slot::Transparents && slot.slot.in_game_view() {
                    assert!(i > at, "view {view}: the {} stage at op {i} must follow the clouds at op {at}", slot.slot.name());
                }
            }
        }
        // A view with nothing before its transparents keeps its last stage.
        let only_post = vec![stage(Slot::Transparents, 0), stage(Slot::AfterPost, 0)];
        assert_eq!(cloud_anchors(&only_post), [(1, 0)]);
    }

    #[test]
    fn a_views_graph_stage_follows_its_last_game_view_stage() {
        let ops = vec![
            stage(Slot::Outside, 0),
            stage(Slot::Opaque, 0),
            FrameOp::Bind { colour: TargetRef::SceneColour, depth: TargetRef::SceneDepth },
            stage(Slot::Transparents, 0),
            stage(Slot::Opaque, 1),
            stage(Slot::AfterPost, 1),
            stage(Slot::Overlay, 1),
        ];
        assert_eq!(last_stages(&ops, Slot::in_game_view), [(3, 0), (5, 1)]);
        assert!(last_stages(&[], Slot::in_game_view).is_empty());
    }

    /// Before the ground's sunset the layer is lit by the true sun through
    /// the air; after it, while the sun still reaches the base, from that
    /// sun's direction under the base; after that by the moon.
    #[test]
    fn the_clouds_keep_the_sun_under_their_base_after_sunset() {
        let look = sky_clouds::SkyClouds::default();
        let tint = crate::atmosphere::SkyTint::NONE;
        let night = crate::day_cycle::Night::default();
        let dir = |e: f32| {
            let e = e.to_radians();
            [e.cos(), 0.0, e.sin()]
        };
        let moon = Some(dir(40.0).map(|c| -c));
        // Day: the sun casts; its light is the cloud's, no override.
        let day = crate::day_cycle::light_of(dir(5.0), 1.0, moon, &night, crate::day_cycle::MOON_STRENGTH);
        let (lit, over) = lit_clouds(&look, &day, &tint, [0.8, 0.5, 0.3]);
        assert_eq!(over, None);
        assert!((lit.sun_tint[2] / lit.sun_tint[0]) < (look.sun_tint[2] / look.sun_tint[0]), "warmer: {:?}", lit.sun_tint);
        // A degree under: the moon casts on the ground, but the base still
        // has the red sun, from below.
        let dusk = crate::day_cycle::light_of(dir(-1.0), 1.0, moon, &night, crate::day_cycle::MOON_STRENGTH);
        let (lit, over) = lit_clouds(&look, &dusk, &tint, [0.05, 0.002, 0.0]);
        let below = over.expect("the true sun lights the layer");
        assert!(below[2] < 0.0, "from under the base: {below:?}");
        assert_eq!(lit.sun_strength, look.sun_strength);
        // Past the layer's own sunset: the moon, as before.
        let (lit, over) = lit_clouds(&look, &dusk, &tint, [0.0; 3]);
        assert_eq!(over, None);
        assert_eq!(lit.sun_strength, look.sun_strength * dusk.weight);
    }

    #[test]
    fn a_viewport_scales_from_the_game_frame_to_the_target() {
        assert_eq!(texel_viewport((0, 240, 640, 240), (1280, 960)), [0.0, 480.0, 1280.0, 480.0]);
    }

    fn camera() -> RenderCamera {
        RenderCamera {
            position: [0.0; 3],
            forward: [1.0, 0.0, 0.0],
            up: [0.0, 0.0, 1.0],
            fov: 1.0,
            projection_xy: None,
            viewport: [0, 0, 480, 640],
            near: 0.0625,
            far: 1024.0,
        }
    }

    /// `0x00013445` uploads `c[12..17]` only for a view with a fog block,
    /// so a view without one draws with the registers the last view that
    /// had one left; the first of a frame, with none before it, zeros.
    #[test]
    fn a_view_without_fog_keeps_the_last_views_fog_registers() {
        let fog = frame_scene::ViewFog { near: [0.0, 100.0], far: [50.0, 500.0], ..Default::default() };
        let cameras = Cameras {
            eye_view: false,
            views: vec![(0, camera()), (1, camera()), (2, camera())],
            sealed: vec![],
            fog: vec![(1, fog)],
            aux: vec![],
            counts: Default::default(),
        };
        let own = cameras.fog_constants(1).unwrap();
        assert_ne!(own, [[0.0; 4]; frame_scene::view_fog::REGISTERS]);
        assert_eq!(cameras.fog_registers(0), [[0.0; 4]; frame_scene::view_fog::REGISTERS], "nothing before it");
        assert_eq!(cameras.fog_registers(1), own);
        assert_eq!(cameras.fog_registers(2), own, "held from view 1");
        assert_eq!(cameras.fog_constants(2), None);
    }
}

