//! The render thread (docs/engine/native-render/native-renderer.md, "How a frame
//! flows"). [`FrameOwner`] takes each sealed [`Frame`] from the
//! `frame_scene::mailbox`, draws it through the [`Renderer`] (or the blend
//! toward it the display-rate loop asks for) and presents it on the
//! window's [`gfx::Presenter`]. While nothing is queued it draws the
//! display frames between ticks ([`Display::idle`]). Captures (screenshots,
//! film thumbnails) are drawn from the newest frame on the same thread. A
//! frame that carries a [`crate::Readback`] (a whole-frame
//! `render.capture`, `H2_BOOT_GFX`) is read back from the presenter right
//! after it is presented.
//!
//! A host thread's: it waits on the mailbox and reads `Instant`. The web
//! build draws through [`crate::PageFrames`] from the page's frame
//! callback, with the same [`Display`] loop.

use std::sync::mpsc;
use timeline::host_clock::Instant;

use frame_scene::mailbox::{Receiver, Wait};
use gfx::present_camera::{self, Present};

use crate::frame_graph::display_rate::{Display, IdleTurn, Kept};
use crate::gpu::Image;
use crate::options::RenderOptions;
use crate::renderer::Renderer;
use crate::stage::Frame;

/// A capture of the newest frame at `size`, answered on `reply`; `None`
/// before the first frame.
pub struct Capture {
    pub size: (u32, u32),
    /// Drawn with these in place of the live options (`render.capture {options}`).
    pub options: Option<RenderOptions>,
    pub reply: mpsc::Sender<Option<Image>>,
}

pub struct FrameOwner {
    renderer: Renderer,
    presenter: gfx::Presenter,
    #[cfg(not(target_arch = "wasm32"))]
    pace: FramePace,
    frames: Receiver<Frame>,
    display: Display,
    captures: mpsc::Receiver<Capture>,
    capture_tx: mpsc::Sender<Capture>,
    newest: Option<Kept>,
    /// The live options, read at the start of each turn.
    options: Option<Options>,
    /// The live output size, read at the start of each turn.
    output: Option<Output>,
}

/// Where the host's current output size (the Resolution setting at the
/// window's drawable) comes from.
pub type Output = Box<dyn Fn() -> (u32, u32) + Send>;

/// Where the host's current options come from.
pub type Options = Box<dyn Fn() -> RenderOptions + Send>;

impl FrameOwner {
    pub fn new(renderer: Renderer, presenter: gfx::Presenter, frames: Receiver<Frame>, display: Display) -> Self {
        let (capture_tx, captures) = mpsc::channel();
        Self {
            renderer, presenter, frames, display, captures, capture_tx, newest: None, options: None, output: None,
            #[cfg(not(target_arch = "wasm32"))]
            pace: FramePace::default(),
        }
    }

    /// The options each turn draws with, read at its start: a row change
    /// lands between frames (docs/engine/native-render/post/graphics-options.md,
    /// "Interfaces"). Without it the renderer keeps its launch options.
    pub fn with_options(mut self, options: Options) -> Self {
        self.options = Some(options);
        self
    }

    /// The size each turn draws at, read at its start: a window resize or a
    /// move to another display remakes the targets and the presented
    /// surface at it (docs/engine/native-render/post/high-resolution.md). Without it the
    /// renderer keeps its launch size.
    pub fn with_output(mut self, output: Output) -> Self {
        self.output = Some(output);
        self
    }

    /// Where other threads send captures.
    pub fn captures(&self) -> mpsc::Sender<Capture> {
        self.capture_tx.clone()
    }

    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// The window's new size.
    pub fn resize(&mut self, size: (u32, u32)) {
        self.presenter.resize(self.renderer.context(), size);
        self.renderer.resize(size);
    }

    /// Runs on its own thread until the frame step's publisher drops. Not
    /// on wasm32, which has one thread: the page drives
    /// [`PageFrames`](crate::PageFrames) there.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn spawn(self) -> std::thread::JoinHandle<()> {
        std::thread::Builder::new()
            .name("render".into())
            .spawn(move || {
                background::raise_current();
                self.run()
            })
            .unwrap_or_else(|e| panic!("frame owner: render thread: {e}"))
    }

    /// The same renderer, presenter, mailbox and display-rate loop, driven
    /// by the page's frame callback instead of a thread (the wasm32 host's
    /// render service). Captures stay with the thread.
    pub fn into_page(self) -> crate::PageFrames {
        crate::PageFrames::new(self.renderer, self.presenter, self.frames, self.display)
    }

    pub fn run(mut self) {
        while self.turn() {}
    }

    /// One turn: a queued frame first, else a due display frame, else a
    /// wait. `false` once the publisher has dropped and nothing is queued.
    pub fn turn(&mut self) -> bool {
        if let Some(read) = &self.options {
            let now = read();
            if now != self.renderer.options() {
                self.renderer.set_options(now);
            }
        }
        if let Some(read) = &self.output {
            let size = read();
            if size.0 != 0 && size.1 != 0 && size != self.renderer.output() {
                self.resize(size);
            }
        }
        self.serve_captures();
        if let Some(frame) = self.frames.try_take() {
            self.swap(frame);
            return true;
        }
        match self.display.idle(&mut self.renderer, Instant::now()) {
            IdleTurn::Drawn(marks) => {
                self.show(marks, true);
            }
            IdleTurn::Wait(at) => match self.frames.take_until(at) {
                Wait::Scene(frame) => self.swap(frame),
                Wait::Deadline => {}
                Wait::Closed => return false,
            },
            IdleTurn::Stop => match self.frames.take() {
                Some(frame) => self.swap(frame),
                None => return false,
            },
        }
        true
    }

    fn swap(&mut self, mut frame: Frame) {
        // The render thread takes the scene: what the frame step handed it
        // to plan is planned here, off the game thread.
        frame.plan();
        let mut readback = frame.readback.take();
        let kept = Kept::new(frame);
        self.newest = Some(kept.clone());
        let marks = self.display.at_swap(&mut self.renderer, kept);
        // Eyes first (docs/extensions/game/vr-head-look.md, "Latency"): the
        // eye stream's compose, NV12 pass and read are queued straight
        // behind the eye walk, before the window's present, whose drawable
        // wait and mirror blit would otherwise sit between them.
        if let Some(readback) = readback.as_mut() {
            self.read_eyes(readback);
        }
        // A sealed frame is the game's own, drawn whole or blended toward.
        let shown = self.show(marks, false);
        // `render.capture` and `H2_BOOT_GFX`: the frame as presented.
        if let Some(readback) = readback {
            if readback.wants_window() || readback.wants_eyes() {
                let result = if shown {
                    self.presenter.read_back(self.renderer.context())
                } else {
                    Err("the surface had no frame to present (occluded or reconfigured)".into())
                };
                readback.answer(result);
            }
        }
    }

    /// The eye stream's read of the frame just drawn ([`swap`](Self::swap)
    /// calls it before the present); what it does not take (a window
    /// read, eyes with no immersive draw) is answered after the present.
    fn read_eyes(&mut self, readback: &mut crate::stage::Readback) {
        // The eye stream: with a headset pose the two eye targets at
        // their own size, not the window's frame.
        // The read is pipelined: the copy queues behind this frame's
        // draw and the answer comes from a worker, so this thread
        // does not wait for the GPU.
        // The eye stream (a headset's, off the web).
        // A draw that skipped its eye walk at the in-flight cap
        // (`crate::eye_flight`) has no new eyes: the stream drops the
        // frame rather than take the window's picture.
        if readback.wants_eyes() && self.renderer.eye_frame_skipped() {
            readback.answer_eyes(Err("eye frame skipped: the GPU has its cap of eye frames in flight".into()));
        }
        #[cfg(not(target_arch = "wasm32"))]
        if readback.wants_eyes()
            && self.renderer.eyes_ready()
            && let want = readback.eyes_want()
            && let Some(answer) = readback.take_eyes()
        {
            let sink = readback.take_eyes_sink();
            self.renderer.read_eyes_async_into(answer, want, sink);
        }
    }

    /// Presents the drawn frame; `made` for a display frame between ticks.
    /// `false` when the surface had no frame to give.
    fn show(&mut self, marks: Present, made: bool) -> bool {
        let (renderer, presenter) = (&mut self.renderer, &mut self.presenter);
        let shown = present_camera::with(Some(marks), || renderer.present(presenter, made));
        // A surface has its own latency limit. The headset uses eye_flight
        // and must never wait here, including when it repeats the last eyes.
        #[cfg(not(target_arch = "wasm32"))]
        if shown && presenter.is_sink() {
            let eyes = renderer.eyes_ready() || renderer.eye_frame_skipped();
            self.pace.submitted(renderer.context(), eyes);
        }
        shown
    }

    fn serve_captures(&mut self) {
        while let Ok(Capture { size, options, reply }) = self.captures.try_recv() {
            let image = self.newest.as_ref().map(|kept| {
                let mut frame = kept.frame.lock().unwrap_or_else(|e| e.into_inner());
                match options {
                    Some(options) => self.renderer.capture_with(&mut frame, size, options),
                    None => self.renderer.capture(&mut frame, size),
                }
            });
            let _ = reply.send(image);
        }
    }
}

/// The window's compositor and the renderer share a queue. A busy scene can
/// keep whole frames alive long after the mailbox has moved on. Submit one
/// frame ahead, then wait for the previous frame outside the handoff lock
/// before taking the newest scene. This covers both real and blended frames.
#[cfg(not(target_arch = "wasm32"))]
#[derive(Default)]
struct FramePace {
    previous: Option<mpsc::Receiver<()>>,
    stalled: bool,
}

#[cfg(not(target_arch = "wasm32"))]
impl FramePace {
    fn submitted(&mut self, ctx: &gfx::GfxContext, eyes: bool) {
        if eyes {
            *self = Self::default();
            return;
        }
        let (tx, done) = mpsc::channel();
        ctx.queue.on_submitted_work_done(move || {
            let _ = tx.send(());
        });
        let Some(previous) = self.previous.replace(done) else { return };
        // Queue::submit itself delivers callbacks for work already finished.
        if previous.try_recv().is_ok() {
            self.stalled = false;
            return;
        }
        let timeout = std::time::Duration::from_secs(2);
        match gfx::readback::wait_for_callback(&ctx.device, &previous, Some(timeout)) {
            Ok(()) => self.stalled = false,
            Err(e) => {
                if !self.stalled {
                    eprintln!("display frame completion: {e}");
                }
                self.stalled = true;
            }
        }
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
#[test]
fn offscreen_display_waits_for_previous_gpu_work_and_releases_pacing_for_eyes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let Ok(ctx) = gfx::GfxContext::headless() else { return };
    let completed = Arc::new(AtomicUsize::new(0));
    let mut pace = FramePace::default();
    for frame in 0..6 {
        ctx.queue.submit([]);
        let count = completed.clone();
        ctx.queue.on_submitted_work_done(move || {
            count.fetch_add(1, Ordering::Release);
        });
        pace.submitted(&ctx, false);
        assert!(!pace.stalled);
        assert!(pace.previous.is_some());
        assert!(completed.load(Ordering::Acquire) >= frame);
    }
    // A headset switch must drop the flat frame's outstanding ticket.
    let (pending, done) = mpsc::channel();
    pace.previous = Some(done);
    pace.submitted(&ctx, true);
    assert!(pending.send(()).is_err());
    assert!(!pace.stalled && pace.previous.is_none());
    pace.submitted(&ctx, false);
    assert!(pace.previous.is_some());
}
