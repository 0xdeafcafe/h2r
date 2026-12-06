//! The renderer driven by a page's frame callback, with no render thread
//! (docs/runtime/web-runtime/wasm32-port.md, `native-render`). The web build cannot
//! start the [`FrameOwner`](crate::FrameOwner)'s thread or wait on the
//! mailbox, so the worker's animation frame callback calls
//! [`PageFrames::frame`] after a step that presented: it takes the newest
//! sealed [`Frame`] and draws it, or the blend toward it, through the
//! owner's display-rate loop ([`Display::at_swap`]), and presents it. On a
//! frame with no new present the callback calls [`PageFrames::idle`], which
//! draws the display frame between ticks that is due ([`Display::idle`]),
//! as the owner's thread does while nothing is queued. Both read the host
//! clock (`timeline::host_clock`, the page's on wasm32).
//!
//! Host-buildable, so the host tests cover it; only the web build needs it.

use frame_scene::mailbox::Receiver;
use gfx::present_camera::{self, Present};
use timeline::host_clock::Instant;

use crate::frame_graph::display_rate::{Display, IdleTurn, Kept};
use crate::options::RenderOptions;
use crate::renderer::Renderer;
use crate::stage::Frame;

/// The renderer, its presenter, the frame step's mailbox and the
/// display-rate loop, for a host whose frames come from the page.
pub struct PageFrames {
    renderer: Renderer,
    presenter: gfx::Presenter,
    frames: Receiver<Frame>,
    display: Display,
}

impl PageFrames {
    /// `frames`: the frame owner's mailbox, which never makes the page's
    /// frame step wait for the page to take a frame. `display`: the loop
    /// over the Frame Rate row (`graphics.fps`) that decides the blends.
    pub fn new(renderer: Renderer, presenter: gfx::Presenter, frames: Receiver<Frame>, display: Display) -> Self {
        Self { renderer, presenter, frames, display }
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
    /// drawn (or the blend toward it the display loop asks for) and
    /// presented. `false` when none was waiting or the canvas had no
    /// texture to give. Never waits.
    pub fn frame(&mut self) -> bool {
        let Some(mut frame) = self.frames.try_take() else {
            return false;
        };
        let readback = frame.readback.take();
        let marks = self.display.at_swap(&mut self.renderer, Kept::new(frame));
        let shown = self.show(marks, false);
        if let Some(readback) = readback {
            readback.answer(if shown {
                self.presenter.read_back(self.renderer.context())
            } else {
                Err("the surface had no frame to present (occluded or reconfigured)".into())
            });
        }
        shown
    }

    /// A page frame with no new present, at `now`: the display frame
    /// between the last two ticks that is due, drawn and presented.
    /// `false` when none is due (the Frame Rate row at 30, no pair to blend,
    /// or not yet its slot) or the canvas had no texture to give.
    pub fn idle(&mut self, now: Instant) -> bool {
        match self.display.idle(&mut self.renderer, now) {
            IdleTurn::Drawn(marks) => self.show(marks, true),
            IdleTurn::Wait(_) | IdleTurn::Stop => false,
        }
    }

    /// Presents the drawn frame; `made` for a display frame between ticks.
    fn show(&mut self, marks: Present, made: bool) -> bool {
        let (renderer, presenter) = (&mut self.renderer, &mut self.presenter);
        present_camera::with(Some(marks), || renderer.present(presenter, made))
    }
}
