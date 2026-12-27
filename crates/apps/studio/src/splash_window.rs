//! The splash (docs/apps/studio/design/start.md, "The splash"): a window
//! with no frame that shows while a plain start opens the disc and looks in
//! the disc folder. The main window comes up, drawn, when it goes.

use std::time::{Duration, Instant};

use anyhow::Result;
use studio::app::App;
use studio::ui::splash::{SIZE, SplashUi};
use winit::dpi::{LogicalPosition, LogicalSize};
use winit::event::{ElementState, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::window::Window;

use super::Win;
use super::side_window::SideWindow;

/// It stays at least this long, so it is seen and not a flash, and never
/// longer than this.
const LEAST: Duration = Duration::from_millis(700);
const MOST: Duration = Duration::from_secs(8);

pub(crate) struct SplashWindow {
    side: SideWindow,
    ui: SplashUi,
    opened: Instant,
    /// It is on the screen: what is slow can begin.
    pub drawn: bool,
}

impl SplashWindow {
    /// Open it in the middle of the screen. `opening` is the file read first.
    pub fn open(event_loop: &ActiveEventLoop, win: &mut Win, opening: Option<String>) -> Result<Self> {
        let [w, h] = SIZE.map(f64::from);
        let mut look = Window::default_attributes()
            .with_title(studio::brand::PRODUCT)
            .with_inner_size(LogicalSize::new(w, h))
            .with_resizable(false)
            .with_decorations(false);
        if let Some(monitor) = event_loop.primary_monitor() {
            let scale = monitor.scale_factor();
            let at = monitor.position().to_logical::<f64>(scale);
            let room = monitor.size().to_logical::<f64>(scale);
            look = look.with_position(LogicalPosition::new(at.x + (room.width - w) * 0.5, at.y + (room.height - h) * 0.4));
        }
        let (side, ui) = SideWindow::open(event_loop, win, look, |ctx| SplashUi::new(ctx, opening))?;
        side.window.request_redraw();
        Ok(Self { side, ui, opened: Instant::now(), drawn: false })
    }

    pub fn is(&self, id: winit::window::WindowId) -> bool {
        self.side.window.id() == id
    }

    /// An event of it. Whether it asks the splash to go: any key, any
    /// press, or its close.
    pub fn event(&mut self, win: &mut Win, app: &App, event: &WindowEvent) -> bool {
        match event {
            WindowEvent::KeyboardInput { event, .. } => event.state == ElementState::Pressed,
            WindowEvent::MouseInput { state, .. } => *state == ElementState::Pressed,
            WindowEvent::CloseRequested => true,
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.side.resize(&win.device);
                false
            }
            WindowEvent::RedrawRequested => {
                let Self { side, ui, .. } = self;
                match side.draw(&mut win.ctx, &win.device, &win.queue, &win.gfx, |frame, gpu| ui.frame(frame, app, gpu)) {
                    Ok(drawn) => self.drawn |= drawn,
                    Err(e) => {
                        eprintln!("h2studio: the splash: {e:#}");
                        return true;
                    }
                }
                false
            }
            _ => false,
        }
    }

    /// What was asked for at the start is opened: it says what is under way.
    pub fn begun(&mut self) {
        self.ui.opening = None;
    }

    /// Whether what is slow can begin: it is on the screen, or it does not
    /// come up at all.
    pub fn ready(&self) -> bool {
        self.drawn || self.opened.elapsed() > LEAST
    }

    /// Whether it has done its work.
    pub fn over(&self, app: &App) -> bool {
        let shown = self.opened.elapsed();
        shown >= MOST || shown >= LEAST && self.ui.opening.is_none() && !app.content_scanning()
    }

    /// Its next frame.
    pub fn again(&self) {
        self.side.window.request_redraw();
    }

    pub fn close(self, win: &mut Win) {
        self.side.close(&mut win.ctx);
    }
}
