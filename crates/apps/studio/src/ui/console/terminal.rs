//! One PTY for the Studio window: the interactive shell. Its reader consumes
//! output even when another scope is open. Only the visible terminal child
//! receives input.
mod backend;
mod input;
mod paint;
mod selection;
mod session;
mod streams;

use crate::app::App;
use crate::theme;
use crate::ui::kit::{tips, touch};
use dear_imgui_rs::{Ui, WindowFlags};
use portable_pty::PtySize;
use session::Session;

#[derive(Default)]
pub(super) struct Terminal {
    session: Option<Session>,
    error: Option<String>,
    focused: bool,
    /// The keyboard goes to it when it is next drawn.
    takes: bool,
    selection: selection::Drag,
}

impl Terminal {
    pub(super) fn focused(&self) -> bool {
        self.focused
    }

    /// Give it the keyboard when it is next drawn.
    pub(super) fn take_keys(&mut self) {
        self.takes = true;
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

    /// The pane: the program's screen in the terminal font, or, while it
    /// has printed nothing, a hint naming what to do in the UI's face
    /// over its cursor.
    pub(super) fn draw(&mut self, ui: &Ui, app: &App, fonts: &theme::Fonts) {
        self.blur();
        let flags = WindowFlags::NO_NAV_INPUTS
            | WindowFlags::NO_SCROLLBAR
            | WindowFlags::NO_SCROLL_WITH_MOUSE;
        if std::mem::take(&mut self.takes) {
            // SAFETY: sets only the next window on the UI thread's context.
            unsafe { dear_imgui_rs::sys::igSetNextWindowFocus() };
        }
        theme::panel_pane(ui, "Shell##studio-pty", 0.0, flags, || {
                if let Some(error) = &self.error {
                    let failure = crate::app::panel_state::Failure::new("The shell stopped", error);
                    if crate::ui::states::error_action(ui, &failure, "Restart shell", "Starts it again in this panel, with an empty screen") {
                        self.session = None;
                        self.selection = Default::default();
                        self.error = None;
                    }
                    return;
                }
                let _mono = ui.push_font(fonts.terminal);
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
                            self.error = Some(format!("Could not open the shell: {e:#}"));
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
                    if tips::told(ui, crate::ui::kit::button::ghost(ui, "New shell", "console-again"), "Starts it again in this panel, with an empty screen") {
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
                let size = [f32::from(cols) * cell[0], f32::from(rows) * cell[1]];
                let tip = tips::Tip::new("Terminal", "Click to type in it, drag to pick text to copy");
                touch::aside(ui, || touch::touch(ui, "##shell-grid", size, &tip));
                self.selection
                    .update(ui, &mut **backend, origin, cell, rows, cols);
                let view = backend.view();
                paint::draw(ui, &view, origin, cell, self.focused);
                if session.exit.is_none() && blank(&view) {
                    let _regular = ui.push_font(fonts.regular);
                    blank_hint(ui, "Shell", "Click here and type a command; h2 commands complete with Tab.");
                }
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

/// Whether the screen holds no text yet: the program has printed nothing.
fn blank(view: &backend::View<'_>) -> bool {
    (0..view.rows).all(|row| {
        (0..view.cols).all(|col| view.cell(row, col).is_none_or(|c| c.text.as_str().trim().is_empty()))
    })
}

/// The blank pane's state, painted over it so the grid keeps its clicks:
/// the terminal glyph, its name in bold and the dim `hint`,
/// centred in the pane.
fn blank_hint(ui: &Ui, title: &str, hint: &str) {
    let ([x, y], [w, h]) = (ui.window_pos(), ui.window_size());
    let line = ui.text_line_height();
    let centre = |width: f32| (x + (w - width) * 0.5).round();
    let dl = theme::paint();
    let mut at = (y + h * 0.5 - line * 2.0).round();
    let glyph = theme::icon::TERMINAL;
    dl.add_text([centre(ui.calc_text_size(glyph)[0]), at], theme::DIM, glyph);
    at += line + 6.0;
    {
        let _bold = theme::push_bold(ui);
        dl.add_text([centre(ui.calc_text_size(title)[0]), at], theme::TEXT, title);
    }
    at += line + 2.0;
    let hint = theme::fit(ui, hint, (w - 24.0).max(0.0));
    dl.add_text([centre(ui.calc_text_size(&hint)[0]), at], theme::DIM, &hint);
}
