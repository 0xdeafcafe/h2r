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
    options: RenderOptions,
    uploads: gfx::ring::UploadPool,
    blitter: gfx::blit::Blitter,
    timer: gfx::timing::StageTimer,
    /// The last display walk's timestamps, resolved with the present's
    /// blit (`gfx::timing`); `None` when timing is not armed.
    timing: Option<gfx::timing::ActiveFrame>,
    /// The menu pointer's cursor; only the display's renderer has one.
    cursor: Option<crate::cursor::Cursor>,
}

fn scale_for(output: (u32, u32)) -> RenderScale {
    RenderScale::for_output(output.0, output.1).unwrap_or_else(|e| panic!("renderer: output {output:?}: {e}"))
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
        timer.set_adapter(&ctx.adapter.get_info());
        Self {
            ctx,
            output,
            targets: Targets::new(scale_for(output)),
            options,
            uploads: gfx::ring::UploadPool::default(),
            blitter,
            timer,
            timing: None,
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
    }

    /// `f` drawn on the display's targets, with each view's camera blended
    /// from `from`'s scene by its fraction when given. Returns the cameras
    /// it drew with.
    pub fn draw(&mut self, f: &mut Frame, from: Option<(&FrameScene, f32)>) -> (FrameReport, Cameras) {
        // A frame drawn and never presented resolves its timestamps alone.
        self.resolve_timing(None);
        self.targets.begin_scene(&f.scene);
        let blended = from.map(|(a, alpha)| frame_scene::blend::blend(a, &f.scene, alpha));
        let cameras = Cameras::blended(&f.scene, blended.as_ref());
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
        let (report, timing) =
            frame_graph::walk(&gpu, &mut self.targets, f, &cameras, self.options, gfx::timing::Source::Display);
        self.timing = timing;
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
        let colour = self.targets.get(&self.ctx.device, TargetRef::SceneColour).expect("scene colour");
        let mut encoder = self.ctx.device.create_command_encoder(&Default::default());
        {
            // The blit is the frame's last GPU work: it ends the frame's span.
            let scope = self.timing.as_ref().map(|t| t.open(gfx::timing::StageKey::frame("present")));
            let target = presenter.target(&frame);
            let opts = gfx::blit::BlitOptions { linear: true, force_opaque: true, ..Default::default() };
            self.blitter.blit(&self.ctx, &mut encoder, &colour.view, target.color, target.color_format, opts);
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
