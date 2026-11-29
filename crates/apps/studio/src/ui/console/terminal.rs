//! One interactive shell for the Studio window. Its reader consumes output even
//! when another scope is open. Only the visible terminal child receives input.
mod backend;
mod input;
mod paint;
mod selection;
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
    selection: selection::Drag,
}

impl Terminal {
    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    pub(super) fn blur(&mut self) {
        self.focused = false;
    }

    pub(super) fn end_hidden_drag(&mut self, ui: &Ui) {
        if self.selection.hidden(ui)
            && let Some(session) = &self.session
        {
            self.selection.end(&mut **session.screen.lock().unwrap());
        }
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
                    let failure = crate::app::panel_state::Failure::new("The shell stopped", error);
                    if crate::ui::states::error_action(ui, &failure, "Restart shell") {
                        self.session = None;
                        self.selection = Default::default();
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
                        self.selection = Default::default();
                        return;
                    }
                }
                self.focused = session.exit.is_none() && ui.is_window_focused();
                if self.focused {
                    ui.set_next_frame_want_capture_keyboard(true);
                }
                let mut backend = session.screen.lock().unwrap();
                let wheel = ui.io().mouse_wheel();
                if ui.is_window_hovered() && wheel != 0.0 {
                    backend.scroll((wheel * 3.0).round() as isize);
                }
                let view = backend.view();
                let (rows, cols) = (view.rows, view.cols);
                let origin = ui.cursor_screen_pos();
                ui.invisible_button(
                    "##shell-grid",
                    [f32::from(cols) * cell[0], f32::from(rows) * cell[1]],
                );
                self.selection
                    .update(ui, &mut **backend, origin, cell, rows, cols);
                let view = backend.view();
                paint::draw(ui, &view, origin, cell, self.focused);
                let application_cursor = view.application_cursor;
                let bracketed_paste = view.bracketed_paste;
                if ui.is_window_focused() && input::copy(ui, &**backend) {
                    return;
                }
                if self.focused {
                    let bytes =
                        input::bytes(ui, &mut **backend, application_cursor, bracketed_paste);
                    if !bytes.is_empty() {
                        backend.scroll_to_bottom();
                        if let Err(e) = session.input.try_send(bytes) {
                            self.error = Some(format!("Shell input: {e}"));
                        }
                    }
                }
            });
    }
}
