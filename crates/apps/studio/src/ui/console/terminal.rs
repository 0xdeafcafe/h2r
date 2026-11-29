//! One interactive shell for the Studio window. Its reader consumes output even
//! when another scope is open. Only the visible terminal child receives input.
mod input;
mod paint;
mod session;
mod streams;

use crate::app::App;
use dear_imgui_rs::{Ui, WindowFlags};
use portable_pty::PtySize;
use session::Session;

#[derive(Default)]
pub(super) struct Terminal {
    session: Option<Session>,
    error: Option<String>,
    focused: bool,
}

impl Terminal {
    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    pub(super) fn blur(&mut self) {
        self.focused = false;
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &App) {
        self.blur();
        let flags = WindowFlags::NO_NAV_INPUTS
            | WindowFlags::NO_SCROLLBAR
            | WindowFlags::NO_SCROLL_WITH_MOUSE;
        ui.child_window("Shell##studio-pty")
            .flags(flags)
            .build(ui, || {
                if let Some(error) = &self.error {
                    ui.text_wrapped(error);
                    if ui.button("Restart shell") {
                        self.session = None;
                        self.error = None;
                    }
                    return;
                }
                let [width, height] = ui.content_region_avail();
                let cell = [
                    ui.calc_text_size("M")[0].max(1.0),
                    ui.text_line_height().max(1.0),
                ];
                let size = PtySize {
                    rows: (height / cell[1]).clamp(1.0, 512.0) as u16,
                    cols: (width / cell[0]).clamp(2.0, 1024.0) as u16,
                    pixel_width: width.max(0.0) as u16,
                    pixel_height: height.max(0.0) as u16,
                };
                let session = match &mut self.session {
                    Some(session) => session,
                    slot @ None => match Session::open(size, app) {
                        Ok(session) => slot.insert(session),
                        Err(e) => {
                            self.error = Some(format!("Could not open shell: {e:#}"));
                            return;
                        }
                    },
                };
                if let Err(e) = session.update(size, app) {
                    self.error = Some(format!("Shell: {e:#}"));
                    return;
                }
                if let Some(status) = &session.exit {
                    ui.text(format!("Shell exited ({status})."));
                    ui.same_line();
                    if ui.small_button("New shell") {
                        self.session = None;
                        return;
                    }
                }
                self.focused = session.exit.is_none() && ui.is_window_focused();
                if self.focused {
                    ui.set_next_frame_want_capture_keyboard(true);
                }
                let mut parser = session.screen.lock().unwrap();
                let screen = parser.screen_mut();
                let wheel = ui.io().mouse_wheel();
                if ui.is_window_hovered() && wheel != 0.0 {
                    let delta = (wheel * 3.0).round() as isize;
                    screen.set_scrollback(screen.scrollback().saturating_add_signed(delta));
                }
                if self.focused {
                    let bytes = input::bytes(ui, screen);
                    if !bytes.is_empty() {
                        screen.set_scrollback(0);
                        if let Err(e) = session.input.try_send(bytes) {
                            self.error = Some(format!("Shell input: {e}"));
                        }
                    }
                }
                paint::draw(ui, screen, cell, self.focused);
            });
    }
}
