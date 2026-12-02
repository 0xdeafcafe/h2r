//! The renderer (docs/rewrites/native-render/native-renderer.md, "How a frame flows"):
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

pub struct Renderer {
    ctx: gfx::GfxContext,
    /// The display's size in pixels.
    output: (u32, u32),
    targets: Targets,
    /// The stereo eyes' own targets, made when the stereo draw first
    /// runs and rescaled with the window (`crate::stereo`).
    eyes: Option<[Targets; 2]>,
    options: RenderOptions,
    uploads: gfx::ring::UploadPool,
    blitter: gfx::blit::Blitter,
    timer: gfx::timing::StageTimer,
    /// The menu pointer's cursor; only the display's renderer has one.
    cursor: Option<crate::cursor::Cursor>,
}

fn scale_for(output: (u32, u32)) -> RenderScale {
    RenderScale::for_output(output.0, output.1).unwrap_or_else(|e| panic!("renderer: output {output:?}: {e}"))
}

/// The eye targets' scale: the headset's extent when immersive, the
/// window's otherwise.
fn eye_scale(output: (u32, u32), immersive: bool) -> RenderScale {
    if immersive { crate::immersive::eye_scale() } else { scale_for(output) }
}

impl Renderer {
    /// A renderer on `ctx` for a display of `output` pixels, with the
    /// launch's options (the variables `RenderOptions::from_env` reads);
    /// the host sets the live ones each frame ([`Self::set_options`]).
    pub fn new(ctx: gfx::GfxContext, output: (u32, u32)) -> Self {
        let options = RenderOptions::from_env().unwrap_or_else(|e| panic!("renderer: {e}"));
        Self::with_options(ctx, output, options)
    }

    /// [`Self::new`] with `options` passed in rather than read from the
    /// environment: the web build's, whose options come from the page
    /// (`RenderOptions::from_vars` over the page's values).
    pub fn with_options(ctx: gfx::GfxContext, output: (u32, u32), options: RenderOptions) -> Self {
        let blitter = gfx::blit::Blitter::new(&ctx);
        let timer = gfx::timing::StageTimer::new(&ctx.device, &ctx.queue);
        Self {
            ctx,
            output,
            targets: Targets::new(scale_for(output)),
            eyes: None,
            options,
            uploads: gfx::ring::UploadPool::default(),
            blitter,
            timer,
            cursor: None,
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

    /// The display's new size: its targets are made again at the scale
    /// that fills it.
    pub fn resize(&mut self, output: (u32, u32)) {
        self.output = output;
        self.targets.set_scale(scale_for(output));
        if let Some(eyes) = &mut self.eyes {
            let scale = eye_scale(output, crate::immersive::present());
            for eye in eyes {
                eye.set_scale(scale);
            }
        }
    }

    /// `f` drawn on the display's targets, with each view's camera blended
    /// from `from`'s scene by its fraction when given. Returns the cameras
    /// it drew with.
    pub fn draw(&mut self, f: &mut Frame, from: Option<(&FrameScene, f32)>) -> (FrameReport, Cameras) {
        self.targets.begin_scene(&f.scene);
        // One pose per present, for both eyes (`crate::immersive`).
        let pose = crate::immersive::latch();
        let blended = from.map(|(a, alpha)| frame_scene::blend::blend(a, &f.scene, alpha));
        let mut cameras = Cameras::blended(&f.scene, blended.as_ref());
        // The head's motion since the scene sealed (`head_present`): the
        // genuine frame and the made frames both draw the freshest pose,
        // within the margin the gather widened by. Zero with no producer.
        crate::head_present::turned(&mut cameras);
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
        let report = if pose.is_some() || crate::stereo::on() {
            // A headset pose (`crate::immersive`) sizes the eye targets
            // by the headset's extent, not the window's, and places the
            // eyes: the retail aim camera (or the levelled chase camera) times the
            // tracked eye. One pose for both eyes, latched above.
            let scale = eye_scale(self.output, pose.is_some());
            let eyes = self
                .eyes
                .get_or_insert_with(|| [Targets::new(scale), Targets::new(scale)]);
            for eye in eyes.iter_mut() {
                eye.set_scale(scale);
            }
            frame_graph::walk_eyes(&gpu, eyes, f, &cameras, self.options, pose.as_ref())
        } else {
            frame_graph::walk(&gpu, &mut self.targets, f, &cameras, self.options)
        };
        f.ops.truncate(kept);
        if let Some(own) = own {
            f.scene = own;
        }
        (report, cameras)
    }

    /// Shows the last drawn frame on `presenter`'s surface; `made` when it
    /// is a display frame drawn between the game's frames. `false` when
    /// the surface had no frame to give (occluded, or just reconfigured).
    pub fn present(&mut self, presenter: &mut gfx::Presenter, made: bool) -> bool {
        let acquired = presenter.acquire(&self.ctx).unwrap_or_else(|e| panic!("renderer: present: {e}"));
        let gfx::Acquired::Frame(frame) = acquired else {
            return false;
        };
        let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
        {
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
        }
        self.ctx.queue.submit([encoder.finish()]);
        presenter.present(&self.ctx, frame, made);
        true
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
        let gpu = Gpu { ctx: &self.ctx, device: &self.ctx.device, queue: &self.ctx.queue, uploads: &self.uploads, timer: &self.timer };
        let targets = self.targets.capture_targets(&f.scene, scale_for(size));
        frame_graph::capture(&gpu, &self.ctx, f, targets, options)
    }

    /// [`Self::capture`] drawn with `options`.
    pub fn capture_with(&mut self, f: &mut Frame, size: (u32, u32), options: RenderOptions) -> Image {
        let captured = self.capture_frame_with(f, size, options);
        Image::from_rgba(captured.size[0], captured.size[1], captured.rgba, Vec::new())
    }
}
