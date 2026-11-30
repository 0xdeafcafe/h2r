//! The renderer driven by a page's frame callback, with no render thread
//! (docs/runtime/web-runtime/wasm32-port.md, `native-render`). The web build cannot
//! start the [`FrameOwner`](crate::FrameOwner)'s thread, wait on the
//! mailbox or read `Instant`, so the worker's animation frame callback
//! calls [`PageFrames::frame`] once per page frame, after the frame step
//! has published: it takes the newest sealed [`Frame`], draws it whole and
//! presents it. Display frames between ticks (the display-rate blend) are
//! not drawn: their clock is the host's.
//!
//! Host-buildable, so the host tests cover it; only the web build needs it.

use frame_scene::mailbox::Receiver;
use gfx::present_camera;

use crate::options::RenderOptions;
use crate::renderer::Renderer;
use crate::stage::Frame;

/// The renderer, its presenter and the frame step's mailbox, for a host
/// whose frames come from the page.
pub struct PageFrames {
    renderer: Renderer,
    presenter: gfx::Presenter,
    frames: Receiver<Frame>,
}

impl PageFrames {
    /// `frames` should be a [`Mode::Paced`](frame_scene::mailbox::Mode)
    /// mailbox: a locked one waits for room when the frame step publishes
    /// a third frame before the page has taken one.
    pub fn new(renderer: Renderer, presenter: gfx::Presenter, frames: Receiver<Frame>) -> Self {
        Self { renderer, presenter, frames }
    }

    pub fn renderer(&self) -> &Renderer {
        &self.renderer
    }

    /// The page's options (the graphics rows), applied from the next frame.
    pub fn set_options(&mut self, options: RenderOptions) {
        if options != self.renderer.options() {
            self.renderer.set_options(options);
        }
    }

    /// The canvas's new size in device pixels; zero sizes are ignored.
    pub fn resize(&mut self, size: (u32, u32)) {
        if size.0 == 0 || size.1 == 0 || size == self.renderer.output() {
            return;
        }
        self.presenter.resize(self.renderer.context(), size);
        self.renderer.resize(size);
    }

    /// One page frame: the newest published frame, if one is waiting,
    /// drawn and presented. `false` when none was waiting or the canvas had
    /// no texture to give. Never waits.
    pub fn frame(&mut self) -> bool {
        let Some(mut frame) = self.frames.try_take() else {
            return false;
        };
        let readback = frame.readback.take();
        self.renderer.draw(&mut frame, None);
        let marks = frame.present.clone();
        let (renderer, presenter) = (&mut self.renderer, &mut self.presenter);
        let shown = present_camera::with(Some(marks), || renderer.present(presenter, false));
        if let Some(readback) = readback {
            readback.answer(if shown {
                self.presenter.read_back(self.renderer.context())
            } else {
                Err("the surface had no frame to present (occluded or reconfigured)".into())
            });
        }
        shown
    }
}
