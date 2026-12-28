//! The renderer (docs/engine/native-render/native-renderer.md, "How a frame flows"):
//! it owns the GPU device and queue, the display's targets at the render
//! scale and the upload arenas, and draws each [`Frame`] through the frame
//! graph. Hosts and `h2 sim` build none.

use frame_scene::FrameScene;
use frame_types::TargetRef;

use crate::frame_graph::{self, Cameras, CapturedFrame, FrameReport, Gpu, Targets};
use crate::gpu::Image;
use crate::options::RenderOptions;
use crate::render_scale::RenderScale;
use crate::stage::Frame;

/// Draws without a stereo walk before the eyes' targets are freed (two
/// seconds at 60 Hz), and draws a scope's scratch set may go unused.
pub(crate) const EYES_GRACE_DRAWS: u64 = 120;

pub struct Renderer {
    /// A renderer can run without an app frame handoff. Shared devices
    /// use one census registration regardless of how many owners draw.
    _census: gfx::context::DeviceRegistration,
    ctx: gfx::GfxContext,
    /// The display's size in pixels.
    output: (u32, u32),
    targets: Targets,
    target_bytes: crate::target_stats::DisplayBytes,
    /// The stereo eyes' own targets, made when the stereo draw first
    /// runs and rescaled with the window (`crate::stereo`).
    eyes: Option<[Targets; 2]>,
    /// The last draw was the immersive one: the eye targets hold the
    /// headset's two images at their own size ([`Self::read_eyes`]).
    eyes_immersive: bool,
    /// This renderer's own last draw and HUD layer for their asynchronous reads.
    eye_draw: Option<crate::immersive::Drawn>,
    eye_hud: bool,
    /// Eye frames submitted and not yet finished on the GPU, capped at
    /// [`crate::eye_flight::CAP`]: the draw at the cap skips the eye walk.
    eye_flight: crate::eye_flight::InFlight,
    /// The last draw skipped its eye walk at the cap ([`Self::eye_frame_skipped`]).
    eye_skipped: bool,
    menu_camera: crate::immersive::MenuCamera,
    /// The side-by-side texture the eye stream reads, made at the eye
    /// targets' size twice wide.
    stream: Option<wgpu::Texture>,
    /// The pipelined reader of [`Self::stream`] ([`Self::read_eyes_async`]).
    #[cfg(not(target_arch = "wasm32"))]
    eyes_reader: Option<gfx::readback::PipelinedReader>,
    /// The compute pass of an NV12 eye read ([`crate::stage::EyeFormat::Nv12`]).
    #[cfg(not(target_arch = "wasm32"))]
    nv12: Option<gfx::nv12::Nv12Pass>,
    /// The pipelined reader of the HUD layer's target, a ring of its own
    /// (the eyes' buffers are another size).
    #[cfg(not(target_arch = "wasm32"))]
    hud_reader: Option<gfx::readback::PipelinedReader>,
    /// The scratch targets a headset scope's zoomed walk draws on
    /// (`frame_graph::walk_eyes`), made when a zoomed view first draws.
    scope: Option<Targets>,
    /// Each eye's centre inset's targets (inset foveation,
    /// `crate::immersive::InsetViews`), made when an inset draw first runs
    /// and freed when a draw has none.
    insets: Option<[Targets; 2]>,
    /// The last draw drew the insets: the stream composes them beside the
    /// eyes ([`Self::compose_eyes`]).
    eyes_inset: bool,
    /// Draws since the last stereo one: the eyes' targets and the scope's
    /// are freed after [`EYES_GRACE_DRAWS`].
    flat_draws: u64,
    options: RenderOptions,
    uploads: gfx::ring::UploadPool,
    blitter: gfx::blit::Blitter,
    timer: gfx::timing::StageTimer,
    /// The last display walk's timestamps, resolved with the present's
    /// blit (`gfx::timing`); `None` when timing is not armed.
    timing: Option<gfx::timing::ActiveFrame>,
    /// The menu pointer's cursor; only the display's renderer has one.
    cursor: Option<crate::cursor::Cursor>,
    /// The targets a host's own draws ([`Self::draw_hosted`]) keep between
    /// frames, so the pipelines and sized targets they make are made once.
    hosted: Option<Targets>,
}

/// One frame drawn for a host that shows it itself ([`Renderer::draw_hosted`]):
/// the scene's colour and depth, on the renderer's own device, with nothing
/// read back. The textures are the renderer's targets: valid until its next
/// hosted draw at another size, and to be copied (GPU to GPU) or sampled,
/// not drawn into.
pub struct HostedFrame {
    /// The scene's colour after every pass of the frame, `Rgba8Unorm`, in
    /// the game's gamma space.
    pub colour: wgpu::Texture,
    /// The scene's depth, as the world's depth rule wrote it.
    pub depth: wgpu::Texture,
    pub size: (u32, u32),
    pub report: FrameReport,
}

/// The two reads of one layered frame, answered once when both are in:
/// the eyes' rows, and the HUD layer's (`None` when its read failed: the
/// frame then carries no HUD). A failed eyes read answers at once.
#[cfg(any(not(target_arch = "wasm32"), test))]
struct Join {
    answer: Option<crate::stage::EyeAnswer>,
    format: crate::stage::EyeFormat,
    drawn: Option<crate::immersive::Drawn>,
    want_hud: bool,
    eyes: Option<Result<((u32, u32), Vec<u8>), String>>,
    hud: Option<Option<Vec<u8>>>,
}

#[cfg(any(not(target_arch = "wasm32"), test))]
impl Join {
    /// Records one read's result and answers if that completes the frame.
    fn arrive(join: &std::sync::Mutex<Join>, set: impl FnOnce(&mut Join)) {
        let done = {
            let mut j = join.lock().unwrap_or_else(|e| e.into_inner());
            set(&mut j);
            let ready = match &j.eyes {
                Some(Err(_)) => true,
                Some(Ok(_)) => !j.want_hud || j.hud.is_some(),
                None => false,
            };
            if !ready {
                return;
            }
            let (Some(answer), Some(eyes)) = (j.answer.take(), j.eyes.take()) else { return };
            (answer, eyes, j.hud.take().flatten(), j.drawn, j.format)
        };
        let (answer, eyes, hud, drawn, format) = done;
        crate::immersive::answering(drawn, || crate::immersive::answering_hud(hud, || answer(eyes, format)));
    }
}

fn scale_for(output: (u32, u32)) -> RenderScale {
    RenderScale::for_output(output.0, output.1).unwrap_or_else(|e| panic!("renderer: output {output:?}: {e}"))
}

/// The eye targets' scale: the headset's extent when immersive, the
/// window's otherwise.
fn eye_scale(output: (u32, u32), extent: Option<(u32, u32)>) -> RenderScale {
    extent.map_or_else(|| scale_for(output), crate::immersive::eye_scale)
}

impl Renderer {
    /// A renderer on `ctx` for a display of `output` pixels, with the
    /// launch's options (the variables `RenderOptions::from_env` reads);
    /// the host sets the live ones each frame ([`Self::set_options`]).
    pub fn new(ctx: gfx::GfxContext, output: (u32, u32)) -> Self {
        let options = RenderOptions::from_env();
        Self::with_options(ctx, output, options)
    }

    /// [`Self::new`] with `options` passed in rather than read from the
    /// environment: the web build's, whose options come from the page
    /// (`RenderOptions::from_vars` over the page's values).
    pub fn with_options(ctx: gfx::GfxContext, output: (u32, u32), options: RenderOptions) -> Self {
        let blitter = gfx::blit::Blitter::new(&ctx);
        let timer = gfx::timing::StageTimer::new(&ctx.device, &ctx.queue);
        timer.set_adapter(&ctx.adapter.get_info());
        Self {
            _census: ctx.watch_resources(),
            ctx,
            output,
            targets: Targets::new(scale_for(output)),
            target_bytes: crate::target_stats::DisplayBytes::default(),
            eyes: None,
            flat_draws: 0,
            eyes_immersive: false,
            eye_draw: None,
            eye_hud: false,
            eye_flight: crate::eye_flight::InFlight::default(),
            eye_skipped: false,
            menu_camera: crate::immersive::MenuCamera::default(),
            stream: None,
            #[cfg(not(target_arch = "wasm32"))]
            eyes_reader: None,
            #[cfg(not(target_arch = "wasm32"))]
            nv12: None,
            #[cfg(not(target_arch = "wasm32"))]
            hud_reader: None,
            scope: None,
            insets: None,
            eyes_inset: false,
            options,
            uploads: gfx::ring::UploadPool::default(),
            blitter,
            timer,
            timing: None,
            cursor: None,
            hosted: None,
        }
    }

    /// Draws the menu pointer's cursor over each frame this renderer draws
    /// (`crate::cursor`). Only the display's renderer is given one, so a
    /// private capture carries none.
    pub fn set_cursor(&mut self, source: Box<dyn crate::cursor::CursorSource>) {
        self.cursor = Some(crate::cursor::Cursor::new(source));
    }

    pub fn context(&self) -> &gfx::GfxContext {
        &self.ctx
    }

    pub fn output(&self) -> (u32, u32) {
        self.output
    }

    /// What the next frame is drawn with.
    pub fn options(&self) -> RenderOptions {
        self.options
    }

    /// The options of the frames drawn from now on: called between
    /// frames, so a change never lands inside one.
    pub fn set_options(&mut self, options: RenderOptions) {
        self.options = options;
    }

    /// GPU time per stage of a recent frame, or why there is none
    /// (docs/extensions/agent/agent-api-render.md, "GPU time per stage").
    pub fn gpu_timing(&self) -> gfx::timing::Timing {
        self.timer.latest()
    }

    /// Frames that went untimed because every query slot was in flight.
    pub fn gpu_timing_skipped(&self) -> u64 {
        self.timer.skipped()
    }

    /// A draw that is not stereo: after [`EYES_GRACE_DRAWS`] of them (the
    /// headset stopped, not a menu's pause) the eyes' targets and the
    /// scope's scratch set are freed, with the clouds' and the stereo
    /// layers' textures in them. The draw does the same by field (`gpu`
    /// borrows `self.ctx`); the tests drive it through here.
    #[cfg(test)]
    fn release_eyes(&mut self) {
        self.flat_draws += 1;
        if self.flat_draws > EYES_GRACE_DRAWS && (self.eyes.is_some() || self.scope.is_some()) {
            self.eyes = None;
            self.scope = None;
            self.insets = None;
        }
    }

    /// The live targets by kind, for `render.stats`
    /// ([`crate::target_stats`]).
    fn publish_target_stats(&mut self) {
        let mut table = crate::target_stats::Table::new();
        let sets = [Some(&self.targets), self.scope.as_ref()]
            .into_iter()
            .flatten()
            .chain(self.eyes.iter().flatten())
            .chain(self.insets.iter().flatten());
        for set in sets {
            set.add_stats(&mut table);
            table.entry("sets").or_default().count += 1;
        }
        self.target_bytes.update(&table, self.targets.size());
        crate::target_stats::publish(table);
    }

    /// The display's new size: its targets are made again at the scale
    /// that fills it.
    pub fn resize(&mut self, output: (u32, u32)) {
        self.output = output;
        self.targets.set_scale(scale_for(output));
        if let Some(eyes) = &mut self.eyes {
            let scale = eye_scale(output, self.eye_draw.map(|draw| draw.sample.extent));
            for eye in eyes {
                eye.set_scale(scale);
            }
        }
        if let Some(insets) = &mut self.insets {
            let scale = eye_scale(output, self.eye_draw.and_then(|draw| draw.sample.inset).map(|inset| inset.extent));
            for inset in insets {
                inset.set_scale(scale);
            }
        }
        self.scope = None;
    }

    /// `f` drawn on the display's targets, with each view's camera blended
    /// from `from`'s scene by its fraction when given. Returns the cameras
    /// it drew with.
    pub fn draw(&mut self, f: &mut Frame, from: Option<(&FrameScene, f32)>) -> (FrameReport, Cameras) {
        f.plan();
        // A frame drawn and never presented resolves its timestamps alone.
        self.resolve_timing(None);
        self.targets.begin_scene(&f.scene);
        // Both eyes and the stream record use the same pose and menu mode.
        let menu_up = self.cursor.as_ref().is_some_and(crate::cursor::Cursor::menu_up);
        let main_menu_view = f.scene.views.iter().find(|view| {
            f.scene.stamp.menu && view.key.kind == frame_scene::ViewKind::Game
                && view.key.view == 0 && view.view_fog.is_some()
        });
        // The first draw of the scene a wide shot claimed is the shot's
        // face: the draw pose, and so the eyes, are the face's
        // (`crate::wide_face`).
        let mut faced = false;
        let draw = crate::immersive::latch_for_draw(menu_up, main_menu_view.is_some()).map(|mut draw| {
            let own = draw.sample.local_pose;
            draw.sample = crate::wide_face::draw_sample(draw.sample, f.scene.id);
            faced = draw.sample.local_pose != own;
            draw
        });
        let pose = draw.map(|draw| draw.sample.draw_pose);
        let blended = from.map(|(a, alpha)| frame_scene::blend::blend(a, &f.scene, alpha));
        let mut cameras = Cameras::blended(&f.scene, blended.as_ref());
        // The headset's eye frames are capped at `eye_flight::CAP` on the
        // GPU: at the cap this draw skips its eye walk at once (the
        // present shows the last eyes again) rather than queue more work
        // behind it or wait on the GPU. Every submit polls the device, so
        // a finished walk's ticket is back by this thread's next submit.
        let eye_ticket = match pose {
            Some(_) => match self.eye_flight.try_begin() {
                Some(ticket) => Some(ticket),
                None => {
                    crate::eye_flight::note_skipped();
                    self.eyes_immersive = false;
                    self.eye_skipped = true;
                    let report = FrameReport { id: f.scene.id, options: self.options, stages: 0, draws: 0, render_passes: 0, submits: 0 };
                    return (report, cameras);
                }
            },
            None => None,
        };
        self.eye_skipped = false;
        let director = draw.filter(|draw| draw.main_menu).zip(main_menu_view)
            .map(|(draw, view)| (draw.at, view.camera));
        let cut = !f.scene.cut.is_empty() || main_menu_view.is_some_and(|view| view.cut);
        if let Some(camera) = self.menu_camera.sample(director, f.scene.id.map_epoch, cut) {
            cameras.set(0, camera);
        }
        // The head's motion since the scene sealed (`head_present`): the
        // genuine frame and the made frames both draw the freshest pose,
        // within the margin the gather widened by. Zero with no producer.
        crate::head_present::turned(&mut cameras, pose.is_some());
        // The editor's live camera (`live_view`): the private view is
        // drawn at the newest pose, a tick's or not.
        crate::head_present::placed(&mut cameras, pose.is_some());
        // A display frame draws the newer scene with the blended pose
        // (cameras, object nodes, part palette rows, light candidates)
        // substituted, so every stage reads it without knowing; the
        // frame's own scene is put back after the draw.
        let own = blended.map(|bl| {
            let posed = std::sync::Arc::new(bl.apply(&f.scene));
            std::mem::replace(&mut f.scene, posed)
        });
        let gpu = Gpu { ctx: &self.ctx, device: &self.ctx.device, queue: &self.ctx.queue, uploads: &self.uploads, timer: &self.timer };
        // The cursor is one overlay quad after the frame's last op, read at
        // draw time; the frame keeps its ops for a later draw, so it is
        // taken off again.
        let kept = f.ops.len();
        if let Some(ops) = self.cursor.as_mut().and_then(|c| c.ops()) {
            f.ops.extend(ops);
        }
        // The stereo draw (`crate::stereo`): the player's view drawn once
        // per eye on the eye targets, in place of the whole frame's
        // single walk; the present composes the two into the halves.
        self.eyes_immersive = pose.is_some();
        // The late latch: the newest headset pose, read the moment before
        // the eye passes are recorded rather than at the draw's start
        // (`crate::immersive::relatch`). The draw keeps the pose it used,
        // so the render record and the timewarp carry the one drawn. A wide
        // shot's face keeps the face's pose.
        let draw = draw.map(|draw| if faced { draw } else { crate::immersive::relatch(draw) });
        let pose = draw.map(|draw| draw.sample.draw_pose);
        let (report, timing) = if pose.is_some() || crate::stereo::on() {
            // A headset pose (`crate::immersive`) sizes the eye targets
            // by the headset's extent, not the window's, and places the
            // eyes: the retail aim camera (or the levelled chase camera) times the
            // tracked eye. One pose for both eyes, latched above.
            let scale = eye_scale(self.output, draw.map(|draw| draw.sample.extent));
            let eyes = self
                .eyes
                .get_or_insert_with(|| [Targets::new(scale), Targets::new(scale)]);
            for eye in eyes.iter_mut() {
                eye.set_scale(scale);
            }
            self.flat_draws = 0;
            // Inset foveation: each eye's centre is drawn again on targets
            // of the inset's own size (`frame_graph::walk_insets`).
            let inset = draw.and_then(|draw| draw.sample.inset).filter(|_| pose.is_some());
            let insets = match inset {
                Some(inset) => {
                    let scale = crate::immersive::eye_scale(inset.extent);
                    let targets = self.insets.get_or_insert_with(|| [Targets::new(scale), Targets::new(scale)]);
                    for target in targets.iter_mut() {
                        target.set_scale(scale);
                    }
                    Some((targets, inset.fovs))
                }
                None => {
                    self.insets = None;
                    None
                }
            };
            self.eyes_inset = insets.is_some();
            let mut scope = frame_graph::ScopeGear { targets: &mut self.scope, blitter: &mut self.blitter };
            let walked = frame_graph::walk_eyes(&gpu, eyes, &mut scope, f, &cameras, self.options, pose.as_ref(), insets, gfx::timing::Source::Display);
            // The ticket goes back once the GPU has finished the walk.
            if let Some(ticket) = eye_ticket {
                gpu.queue.on_submitted_work_done(move || drop(ticket));
            }
            for eye in eyes.iter_mut() {
                eye.end_draw();
            }
            if let Some(s) = self.scope.as_mut() {
                s.end_draw();
                if s.idle_draws() > EYES_GRACE_DRAWS {
                    self.scope = None;
                }
            }
            walked
        } else {
            // `release_eyes`, by field: `gpu` borrows `self.ctx`.
            self.flat_draws += 1;
            if self.flat_draws > EYES_GRACE_DRAWS && (self.eyes.is_some() || self.scope.is_some()) {
                self.eyes = None;
                self.scope = None;
                self.insets = None;
            }
            self.eyes_inset = false;
            let walked = frame_graph::walk(&gpu, &mut self.targets, f, &cameras, self.options, gfx::timing::Source::Display);
            self.targets.end_draw();
            walked
        };
        self.publish_target_stats();
        self.timing = timing;
        self.eye_draw = draw;
        self.eye_hud = draw.is_some() && crate::immersive::last_layered().hud;
        f.ops.truncate(kept);
        if let Some(own) = own {
            f.scene = own;
        }
        (report, cameras)
    }

    /// Resolves the last display walk's timestamps on `encoder` (the
    /// present's, after its blit) or, with none, on one of its own.
    fn resolve_timing(&mut self, encoder: Option<&mut wgpu::CommandEncoder>) -> Option<gfx::timing::ActiveFrame> {
        let timing = self.timing.take()?;
        match encoder {
            Some(encoder) => timing.resolve(encoder).then_some(timing),
            None => {
                let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
                if timing.resolve(&mut encoder) {
                    self.ctx.queue.submit([encoder.finish()]);
                    timing.submitted();
                }
                None
            }
        }
    }

    /// Shows the last drawn frame on `presenter`'s surface; `made` when it
    /// is a display frame drawn between the game's frames. `false` when
    /// the surface had no frame to give (occluded, or just reconfigured).
    pub fn present(&mut self, presenter: &mut gfx::Presenter, made: bool) -> bool {
        let acquired = presenter.acquire(&self.ctx).unwrap_or_else(|e| panic!("renderer: present: {e}"));
        let gfx::Acquired::Frame(frame) = acquired else {
            self.resolve_timing(None);
            return false;
        };
        let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
        {
            // The blit is the frame's last GPU work: it ends the frame's span.
            let scope = self.timing.as_ref().map(|t| t.open(gfx::timing::StageKey::frame("present")));
            let target = presenter.target(&frame);
            let opts = gfx::blit::BlitOptions { linear: true, force_opaque: true, ..Default::default() };
            if let Some(eyes) = self.eyes.as_mut()
                && crate::stereo::active()
            {
                // The eyes compose into the window's halves: each blit
                // covers its half, the rest of the surface kept.
                let (w, h) = self.output;
                for (i, half) in [(0usize, 0u32), (1, w / 2)] {
                    let eye = eyes[i]
                        .get(&self.ctx.device, TargetRef::SceneColour)
                        .expect("eye scene colour");
                    let opts = gfx::blit::BlitOptions {
                        dst_rect: Some([half, 0, w / 2, h]),
                        ..opts
                    };
                    self.blitter.blit(&self.ctx, &mut encoder, &eye.view, target.color, target.color_format, opts);
                }
            } else {
                let colour = self.targets.get(&self.ctx.device, TargetRef::SceneColour).expect("scene colour");
                self.blitter.blit(&self.ctx, &mut encoder, &colour.view, target.color, target.color_format, opts);
            }
            if let Some(scope) = scope {
                scope.close(None);
            }
        }
        let timing = self.resolve_timing(Some(&mut encoder));
        self.ctx.queue.submit([encoder.finish()]);
        if let Some(t) = timing {
            t.submitted();
        }
        presenter.present(&self.ctx, frame, made);
        true
    }

    /// Whether the last draw skipped its eye walk with
    /// [`crate::eye_flight::CAP`] eye frames still on the GPU: the frame
    /// has no new eyes to read.
    pub fn eye_frame_skipped(&self) -> bool {
        self.eye_skipped
    }

    /// Whether the last draw was the immersive one, so the eye targets can
    /// be read ([`Self::read_eyes`], [`Self::read_eyes_async`]).
    pub fn eyes_ready(&self) -> bool {
        self.eyes_immersive && self.eyes.is_some()
    }

    /// Each eye's inset as drawn, when the last draw drew insets (inset
    /// foveation); zero otherwise.
    fn inset_size(&mut self) -> (u32, u32) {
        if !self.eyes_inset {
            return (0, 0);
        }
        let device = &self.ctx.device;
        self.insets
            .as_mut()
            .and_then(|insets| insets[0].get(device, TargetRef::SceneColour))
            .map_or((0, 0), |t| t.size)
    }

    /// Composes the headset's two eye targets side by side into the
    /// stream texture (left eye at x = 0, right at x = eye width, each
    /// 1:1) and submits the blits; the texture's size, `(2 * eye_w,
    /// eye_h)`. With insets drawn the texture is the inset atlas
    /// (`gfx::foveation::Warp`): the two insets in a column right of the
    /// eyes, the left's on top. `None` unless the last draw was the
    /// immersive one.
    fn compose_eyes(&mut self) -> Option<(u32, u32)> {
        if !self.eyes_immersive {
            return None;
        }
        let inset = self.inset_size();
        let eyes = self.eyes.as_mut()?;
        let left = eyes[0].get(&self.ctx.device, TargetRef::SceneColour)?;
        let right = eyes[1].get(&self.ctx.device, TargetRef::SceneColour)?;
        let (w, h) = left.size;
        let size = gfx::foveation::Warp::with_inset((w, h), (w, h), inset).src_size();
        let insets = match (self.insets.as_mut(), inset.0 > 0) {
            (Some(insets), true) => {
                let [a, b] = insets;
                a.get(&self.ctx.device, TargetRef::SceneColour).zip(b.get(&self.ctx.device, TargetRef::SceneColour))
            }
            _ => None,
        };
        if self.stream.as_ref().is_none_or(|t| (t.width(), t.height()) != size) {
            self.stream = Some(self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("eye stream"),
                size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: gfx::presenter::SINK_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            }));
        }
        let view = self.stream.as_ref()?.create_view(&Default::default());
        let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
        for (eye, x) in [(&left, 0), (&right, w)] {
            let opts = gfx::blit::BlitOptions {
                force_opaque: true,
                dst_rect: Some([x, 0, w, h]),
                ..Default::default()
            };
            self.blitter.blit(&self.ctx, &mut encoder, &eye.view, &view, gfx::presenter::SINK_FORMAT, opts);
        }
        if let Some((a, b)) = &insets {
            for (target, y) in [(a, 0), (b, inset.1)] {
                let opts = gfx::blit::BlitOptions {
                    force_opaque: true,
                    dst_rect: Some([2 * w, y, inset.0, inset.1]),
                    ..Default::default()
                };
                self.blitter.blit(&self.ctx, &mut encoder, &target.view, &view, gfx::presenter::SINK_FORMAT, opts);
            }
        }
        self.ctx.queue.submit([encoder.finish()]);
        Some(size)
    }

    /// The headset's two eye targets side by side at their own size, read
    /// back for the eye stream, waiting for the GPU. `None` unless the
    /// last draw was the immersive one; the window is untouched. The
    /// stream itself uses [`Self::read_eyes_async`].
    pub fn read_eyes(&mut self) -> Option<Result<((u32, u32), Vec<u8>), String>> {
        let size = self.compose_eyes()?;
        let stream = self.stream.as_ref()?;
        Some(
            gfx::readback::try_read_texture(&self.ctx, stream, wgpu::TextureAspect::All, 4, size).map(|rgba| (size, rgba)),
        )
    }

    /// [`Self::read_eyes`] without waiting: the copy is queued behind the
    /// frame's own work and the GPU-to-CPU transfer finishes on a worker
    /// thread, which calls `answer` with the rows (in request order, not
    /// on the render thread). The render thread goes straight on to its
    /// next frame. `answer` gets an error when nothing was immersive or
    /// the ring of staging buffers is full (the encoder is behind: the
    /// newest frame wins). The answer sees the draw it was queued for as
    /// [`crate::immersive::answered_draw`].
    ///
    /// `want` is the format of the rows: [`crate::stage::EyeFormat::Nv12`]
    /// runs the stream texture through the compute pass
    /// ([`gfx::nv12::Nv12Pass`]) and reads its buffer (1.5 bytes a pixel
    /// over the worker's copy and the sidecar's pipe, no conversion on
    /// the CPU); a size the pass cannot take is read as RGBA. The answer
    /// is told which it got.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_eyes_async(&mut self, answer: crate::stage::EyeAnswer, want: crate::stage::EyeFormat) {
        self.read_eyes_async_into(answer, want, None);
    }

    /// [`Self::read_eyes_async`] with a `sink` the NV12 rows are written
    /// into on the readback worker, straight from the mapped buffer (the
    /// encoder's pool buffer: no `Vec` between). When it takes them the
    /// answer carries an empty `Vec`; when it declines, or the read is
    /// RGBA, the rows are in the `Vec` as ever.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn read_eyes_async_into(
        &mut self,
        answer: crate::stage::EyeAnswer,
        want: crate::stage::EyeFormat,
        sink: Option<Box<dyn gfx::readback::RowSink>>,
    ) {
        use crate::stage::EyeFormat;
        if self.eyes_ready()
            && self.eyes_reader.as_ref().is_some_and(gfx::readback::PipelinedReader::is_full)
        {
            answer(Err("the readback ring is full".into()), want);
            return;
        }
        let Some(size) = self.compose_eyes() else {
            answer(Err("the last draw was not the immersive one".into()), EyeFormat::Rgba);
            return;
        };
        // The NV12 pass also squeezes the drawn eyes to the stream's eye
        // (foveated encoding, `gfx::foveation`); RGBA rows stay as drawn.
        let inset = self.inset_size();
        let eye = self.eyes.as_mut().and_then(|eyes| eyes[0].get(&self.ctx.device, TargetRef::SceneColour)).map_or((size.0 / 2, size.1), |t| t.size);
        let warp = self.eye_draw.map_or_else(|| gfx::foveation::Warp::none(size), |d| crate::immersive::stream_warp(&d.sample, eye, inset));
        let format = if want.planar_depth().is_some() && gfx::nv12::Nv12Pass::supports(warp.out_size()) && warp.out_size().1 % 2 == 0 {
            want
        } else {
            EyeFormat::Rgba
        };
        let mut drawn = self.eye_draw;
        // The pose the picture was drawn from orders the reads in flight:
        // an older pose's picture is dropped once a newer one is handed over.
        let pose_tag = drawn.map_or(0, |d| d.sample.local_pose.id);
        if let Some(d) = drawn.as_mut() {
            d.warped = format.planar_depth().is_some().then_some(warp.foveation);
            d.layout = Some(warp);
        }
        let read_size = if format.planar_depth().is_some() { warp.out_size() } else { size };
        // A frame with the HUD on its layer reads the layer's target too,
        // and the answer carries both ([`Join`]).
        let want_hud = self.eye_hud;
        let join = std::sync::Arc::new(std::sync::Mutex::new(Join { answer: Some(answer), format, drawn, want_hud, eyes: None, hud: None }));
        if want_hud {
            let hud = crate::hud_layer::texture(&self.ctx.device);
            let reader = self
                .hud_reader
                .get_or_insert_with(|| gfx::readback::PipelinedReader::new(self.ctx.device.clone()));
            let join = join.clone();
            reader.start_tagged(&self.ctx, &hud, wgpu::TextureAspect::All, 4, crate::hud_layer::SIZE, pose_tag, Box::new(move |rows| {
                Join::arrive(&join, |j| j.hud = Some(rows.ok()));
            }));
        }
        let reader = self
            .eyes_reader
            .get_or_insert_with(|| {
                let mut reader = gfx::readback::PipelinedReader::new(self.ctx.device.clone());
                reader.set_observer(std::sync::Arc::new(crate::immersive::note_read_stage));
                reader
            });
        let Some(stream) = self.stream.as_ref() else { return };
        let arrive = Box::new(move |rows: Result<Vec<u8>, String>| {
            Join::arrive(&join, |j| j.eyes = Some(rows.map(|bytes| (read_size, bytes))));
        });
        if let Some(depth) = format.planar_depth() {
            let pass = self.nv12.get_or_insert_with(|| gfx::nv12::Nv12Pass::new(&self.ctx.device));
            // The zero-copy route: the pass writes straight into the
            // encoder's IOSurface; the readback below is its fallback.
            #[cfg(target_os = "macos")]
            let sink = match crate::zero_copy::convert(&self.ctx, pass, stream, &warp, read_size, depth, sink) {
                crate::zero_copy::Outcome::Submitted(sink) => {
                    crate::immersive::note_eyes_submitted(pose_tag, timeline::host_clock::Instant::now());
                    reader.start_surface(&self.ctx, pose_tag, sink, arrive);
                    return;
                }
                crate::zero_copy::Outcome::Declined(sink) => sink,
            };
            match pass.convert(&self.ctx, stream, &warp, depth) {
                Ok((buffer, bytes)) => {
                    crate::immersive::note_eyes_submitted(pose_tag, timeline::host_clock::Instant::now());
                    reader.start_buffer_into(&self.ctx, buffer, bytes, pose_tag, sink.map(|s| (s, read_size)), arrive);
                }
                Err(e) => arrive(Err(e)),
            }
        } else {
            crate::immersive::note_eyes_submitted(pose_tag, timeline::host_clock::Instant::now());
            reader.start_tagged(&self.ctx, stream, wgpu::TextureAspect::All, 4, size, pose_tag, arrive);
        }
    }

    /// `f` drawn privately at `size` and read back (screenshots, film
    /// thumbnails, `render.capture`).
    pub fn capture(&mut self, f: &mut Frame, size: (u32, u32)) -> Image {
        let captured = self.capture_frame(f, size);
        Image::from_rgba(captured.size[0], captured.size[1], captured.rgba, Vec::new())
    }

    /// [`Self::capture`] with the scene it came from and what it drew.
    pub fn capture_frame(&mut self, f: &mut Frame, size: (u32, u32)) -> CapturedFrame {
        self.capture_frame_with(f, size, self.options)
    }

    /// [`Self::capture_frame`] drawn with `options` in place of the live
    /// ones (`render.capture {options}`).
    pub fn capture_frame_with(&mut self, f: &mut Frame, size: (u32, u32), options: RenderOptions) -> CapturedFrame {
        f.plan();
        let gpu = Gpu { ctx: &self.ctx, device: &self.ctx.device, queue: &self.ctx.queue, uploads: &self.uploads, timer: &self.timer };
        let targets = self.targets.capture_targets(&f.scene, scale_for(size));
        frame_graph::capture(&gpu, &self.ctx, f, targets, options)
    }

    /// `f` drawn at `size` on targets this renderer keeps for hosted draws,
    /// and left there: the host copies or samples [`HostedFrame::colour`]
    /// on the same device, with no readback (Studio's World viewport shows
    /// the picture this way). `options` are used in place of the live ones.
    pub fn draw_hosted(&mut self, f: &mut Frame, size: (u32, u32), options: RenderOptions) -> HostedFrame {
        f.plan();
        let gpu = Gpu { ctx: &self.ctx, device: &self.ctx.device, queue: &self.ctx.queue, uploads: &self.uploads, timer: &self.timer };
        let scale = scale_for(size);
        let targets = self.hosted.get_or_insert_with(|| Targets::new(scale));
        targets.set_scale(scale);
        let cameras = Cameras::of(&f.scene, None);
        let (report, _) = frame_graph::walk(&gpu, targets, f, &cameras, options, gfx::timing::Source::Private);
        let colour = targets.get(gpu.device, TargetRef::SceneColour).expect("scene colour");
        let depth = targets.get(gpu.device, TargetRef::SceneDepth).expect("scene depth");
        HostedFrame { colour: colour.texture, depth: depth.texture, size: colour.size, report }
    }

    /// The sky the hosted frames' clouds are lit by, where no stage of a
    /// frame draws one ([`crate::clouds::SkyCube::give`]). With `None` the
    /// next frame that draws a sky is asked for it again.
    pub fn set_hosted_sky(&mut self, faces: Option<&[Vec<u8>; 6]>) {
        let (device, queue) = (&self.ctx.device, &self.ctx.queue);
        let scale = scale_for(self.output);
        let cube = self.hosted.get_or_insert_with(|| Targets::new(scale)).clouds(device).sky_cube(device);
        let Some(faces) = faces else { return cube.refresh() };
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("clouds sky") });
        cube.give(device, queue, &mut encoder, faces);
        queue.submit([encoder.finish()]);
        self.clouds_start_over();
    }

    /// The clouds of the next picture have nothing of the last ones'
    /// ([`crate::clouds::Clouds::start_over`]).
    pub fn clouds_start_over(&mut self) {
        if let Some(targets) = &mut self.hosted {
            targets.clouds(&self.ctx.device).start_over();
        }
    }

    /// [`Self::capture`] drawn with `options`.
    pub fn capture_with(&mut self, f: &mut Frame, size: (u32, u32), options: RenderOptions) -> Image {
        let captured = self.capture_frame_with(f, size, options);
        Image::from_rgba(captured.size[0], captured.size[1], captured.rgba, Vec::new())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stage::EyeFormat;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn target_stats_register_a_renderer_without_an_app_handoff() {
        let Ok(ctx) = gfx::GfxContext::headless() else { return };
        let mut renderer = Renderer::with_options(ctx, (640, 480), RenderOptions::default());
        let device = &renderer.ctx.device;
        let _scene = renderer.targets.get(device, TargetRef::SceneColour).unwrap();
        let _game = renderer.targets.get(device, TargetRef::Game(1)).unwrap();
        let gpu = mem_watch::gpu::census();
        assert!(gpu["wgpu.texture_count"] >= 2);
        #[cfg(target_os = "macos")]
        if renderer.ctx.adapter.get_info().backend == wgpu::Backend::Metal {
            assert!(gpu["metal.current_allocated_bytes"] > 0);
            for owner in ["scene", "game"] {
                assert!(gpu[&format!("gfx.metal_{owner}_textures")] > 0);
                assert!(gpu[&format!("gfx.metal_{owner}_bytes")] > 0);
            }
        }
    }

    /// The eye stream reads `(2 * eye_w, eye_h)` while the headset's eyes
    /// are drawn, and nothing (the window is read instead) otherwise.
    /// Skips without an adapter.
    #[test]
    fn the_eye_stream_reads_both_eye_targets_at_their_own_size() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let window = (640, 360);
        let mut renderer = Renderer::with_options(ctx, window, RenderOptions::default());
        assert!(renderer.read_eyes().is_none(), "no eyes drawn: the window is the stream");

        let scale = eye_scale(window, Some((1920, 1920)));
        let eyes = [Targets::new(scale), Targets::new(scale)];
        let eye = eyes[0].size();
        renderer.eyes = Some(eyes);
        renderer.eyes_immersive = false;
        assert!(renderer.read_eyes().is_none(), "stereo without a pose is the window's too");

        renderer.eyes_immersive = true;
        let ((w, h), rgba) = renderer.read_eyes().expect("a pose is held").expect("read");
        assert_eq!((w, h), (2 * eye.0, eye.1));
        assert_ne!((w, h), window);
        assert_eq!(rgba.len(), (w * h * 4) as usize);
    }

    #[test]
    fn delayed_readback_keeps_the_sample_queued_with_its_frame() {
        use crate::immersive::{Drawn, ImmersivePose, Sample, answered_draw};
        let pose = ImmersivePose {
            epoch: 5,
            id: 2,
            time: 1,
            head: ([0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0]),
            eyes: [
                ([0.0, 0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [-0.8, 0.7, 0.6, -0.9]),
                ([0.0, 0.0, 0.0, 1.0], [1.1, 0.0, 0.0], [-0.7, 0.9, 0.4, -0.6]),
            ],
        };
        let now = timeline::host_clock::Instant::now();
        let queued = Drawn {
            sample: Sample { draw_pose: pose, local_pose: pose, extent: (1200, 1600), encoded: (1200, 1600), generation: 4, overscan_degrees: 9.0, received_at: now, inset: None },
            at: now,
            cinematic: true,
            main_menu: false,
            warped: None,
            layout: None,
        };
        let (send, receive) = std::sync::mpsc::channel();
        let join = std::sync::Mutex::new(Join {
            answer: Some(Box::new(move |_, _| send.send(answered_draw().unwrap()).unwrap())),
            format: EyeFormat::Rgba,
            drawn: Some(queued),
            want_hud: true,
            eyes: None,
            hud: None,
        });
        Join::arrive(&join, |j| j.eyes = Some(Ok(((2400, 1600), Vec::new()))));
        assert!(receive.try_recv().is_err());

        // The HUD finishes after a different draw's pose, generation and extent.
        let mut newer = queued;
        newer.sample.generation += 1;
        newer.sample.local_pose.epoch += 1;
        newer.sample.local_pose.eyes[1].2 = [-0.5, 0.5, 0.5, -0.5];
        newer.sample.extent = (640, 480);
        crate::immersive::answering(Some(newer), || {
            Join::arrive(&join, |j| j.hud = Some(None));
            assert_eq!(answered_draw().unwrap().sample.generation, 5);
        });
        let answer = receive.try_recv().unwrap();
        assert_eq!(answer.sample.generation, 4);
        assert_eq!(answer.sample.local_pose, pose);
        assert_eq!(answer.sample.extent, (1200, 1600));
        assert!(answer.cinematic);
    }

    /// The pipelined read returns before its answer, which comes from a
    /// worker with the same rows the blocking read gives and with the
    /// draw it was queued for as the last drawn.
    #[test]
    fn the_pipelined_eye_read_answers_from_a_worker_for_its_own_draw() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let window = (640, 360);
        let mut renderer = Renderer::with_options(ctx, window, RenderOptions::default());
        let scale = eye_scale(window, Some((1920, 1920)));
        renderer.eyes = Some([Targets::new(scale), Targets::new(scale)]);
        let (tx, rx) = std::sync::mpsc::channel();
        let again = tx.clone();
        renderer.read_eyes_async(Box::new(move |r, _| tx.send(("floating", r)).unwrap()), EyeFormat::Rgba);
        let (_, refused) = rx.recv().unwrap();
        assert!(refused.is_err(), "no immersive draw: an error, at once");

        renderer.eyes_immersive = true;
        let blocking = renderer.read_eyes().unwrap().unwrap();
        let caller = std::thread::current().id();
        let asked_again = again.clone();
        renderer.read_eyes_async(Box::new(move |r, format| {
            assert_ne!(std::thread::current().id(), caller);
            assert!(crate::immersive::answered_draw().is_none(), "answering the draw it was queued for");
            assert_eq!(format, EyeFormat::Rgba);
            again.send(("immersive", r)).unwrap();
        }), EyeFormat::Rgba);
        let (_, rows) = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("answered");
        let (size, rgba) = rows.expect("read");
        assert_eq!(size, blocking.0);
        assert_eq!(rgba, blocking.1);

        // The same frame asked as NV12: the compute pass's rows, within a
        // code value of the CPU reference over the RGBA read.
        renderer.read_eyes_async(Box::new(move |r, format| {
            assert_eq!(format, EyeFormat::Nv12);
            asked_again.send(("nv12", r)).unwrap();
        }), EyeFormat::Nv12);
        let (_, rows) = rx.recv_timeout(std::time::Duration::from_secs(10)).expect("answered");
        let (nv_size, nv12) = rows.expect("read");
        assert_eq!(nv_size, size);
        let want = gfx::nv12::reference(size, &rgba);
        assert_eq!(nv12.len(), want.len());
        assert!(nv12.iter().zip(&want).all(|(a, b)| a.abs_diff(*b) <= 1), "NV12 differs from the reference");
    }

    /// Stopping the headset frees the eyes' targets and the scope's after
    /// the grace; a stereo draw in between restarts it. Skips without an
    /// adapter.
    #[test]
    fn flat_draws_after_the_headset_stops_free_the_eye_targets() {
        let Ok(ctx) = gfx::GfxContext::headless() else {
            eprintln!("no wgpu adapter; skipping");
            return;
        };
        let mut renderer = Renderer::with_options(ctx, (640, 360), RenderOptions::default());
        let scale = eye_scale((640, 360), Some((1920, 1920)));
        let make = |renderer: &mut Renderer| {
            renderer.eyes = Some([Targets::new(scale), Targets::new(scale)]);
            renderer.scope = Some(Targets::new(scale));
        };
        make(&mut renderer);
        for _ in 0..EYES_GRACE_DRAWS {
            renderer.release_eyes();
        }
        assert!(renderer.eyes.is_some() && renderer.scope.is_some(), "a pause inside the grace keeps them");
        renderer.release_eyes();
        assert!(renderer.eyes.is_none() && renderer.scope.is_none(), "past the grace both are freed");
        make(&mut renderer);
        renderer.flat_draws = 0;
        renderer.release_eyes();
        assert!(renderer.eyes.is_some(), "a stereo draw restarts the count");
    }
}
