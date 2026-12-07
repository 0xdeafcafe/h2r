//! The bottom Console shares the PTY, job selection and form across scopes.
//! Each scope docks its own window. See docs/apps/studio/studio-console.md.
//! The Chat (`chat`) is a second PTY in the same pane, closed until
//! View > Chat opens it (docs/apps/studio/studio-chat.md).

pub(crate) mod chat;
mod completion;
mod form;
mod log;
pub(super) use log::{app_row, copy_text, short_paths};
mod terminal;

use std::sync::LazyLock;

use dear_imgui_rs::{Key, Ui, WindowFlags, WindowKey};

use super::layout;
use crate::app::{App, shell::Scope};
use crate::theme::{self, Fonts, icon};

pub(super) fn key(scope: Scope) -> &'static WindowKey {
    static KEYS: LazyLock<[WindowKey; 5]> = LazyLock::new(|| {
        Scope::ALL.map(|s| {
            WindowKey::new(
                layout::panel_id(s, "console"),
                format!("{} Console", icon::LOG),
            )
            .expect("console window identity")
        })
    });
    &KEYS[scope.index()]
}

#[derive(Default)]
pub(super) struct ConsoleUi {
    terminal: terminal::Terminal,
    shell_focused: bool,
    selected: Option<u64>,
    reveal: Option<u64>,
    focus: u8,
    log: log::Stream,
    form: form::Form,
    chat: chat::Chat,
    /// With the chat open: whether its tab, not the Shell's, is shown.
    chat_shown: bool,
}

impl ConsoleUi {
    pub fn keyboard_active(&self) -> bool {
        self.shell_focused || self.form.active()
    }

    pub fn chat_open(&self) -> bool {
        self.chat.is_open()
    }

    /// Open the Chat and show its tab.
    pub fn open_chat(&mut self) {
        self.chat.open();
        self.chat_shown = true;
        self.selected = None;
        self.reveal = None;
        self.focus = 3;
    }

    /// Close the Chat's view. Its session keeps running.
    pub fn close_chat(&mut self) {
        self.chat.close();
        self.chat_shown = false;
    }

    pub fn shortcut(&mut self, ui: &Ui) -> bool {
        let io = ui.io();
        // Ctrl-R belongs to the shell's line editor while the PTY has focus.
        if (io.key_super() || (io.key_ctrl() && !self.shell_focused))
            && !io.key_shift()
            && !io.key_alt()
            && !io.want_text_input()
            && !self.form.active()
            && !ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP)
            && ui.is_key_pressed_with_repeat(Key::R, false)
        {
            self.form.open();
            self.focus = 3;
        }
        self.keyboard_active()
    }

    pub fn window(
        &mut self,
        ui: &Ui,
        app: &mut App,
        scope: Scope,
        anchor: &WindowKey,
        fonts: &Fonts,
    ) {
        if let Some((id, seq)) = app.jobs.reveal.take() {
            self.selected = Some(id);
            self.reveal = Some(seq);
            self.focus = 3;
        }
        let _ = anchor;
        self.shell_focused = false;
        let key = key(scope);
        let focus = self.focus > 0;
        self.focus = self.focus.saturating_sub(1);
        super::frame::pane(ui.window(key), dear_imgui_rs::WindowFlags::empty()).focused(focus).build(|| {
            self.focus = 0;
            self.draw(ui, app, fonts);
        });
        self.terminal.end_hidden_drag(ui);
        self.chat.end_hidden_drag(ui);
        // The modal keeps the same parent ID when an API call changes scope.
        if let Some(id) = self.form.draw(ui, app) {
            self.selected = Some(id);
            self.reveal = None;
            self.focus = 3;
        }
    }

    fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        let jobs = app.jobs.list();
        let rows = jobs.as_array().map(Vec::as_slice).unwrap_or_default();
        if self
            .selected
            .is_some_and(|id| !rows.iter().any(|job| job["id"] == id))
        {
            self.selected = None;
            self.reveal = None;
        }
        // With no jobs the Console is the shell alone: no list, no bar.
        // Ctrl-R still opens the Run job form.
        if !rows.is_empty() {
            let width = (ui.content_region_avail()[0] * 0.27).clamp(1.0, 265.0);
            theme::panel_pane(ui, "##console-jobs", width, WindowFlags::empty(), || {
                if ui.button("Run job...") {
                    self.form.open();
                }
                ui.separator();
                if ui
                    .selectable_config("Shell")
                    .selected(self.selected.is_none())
                    .build()
                {
                    self.selected = None;
                    self.reveal = None;
                }
                for job in rows.iter().rev() {
                    let id = job["id"].as_u64().expect("job id");
                    let state = job["state"].as_str().unwrap_or_default();
                    let label = job["label"].as_str().unwrap_or_default();
                    let text = format!("#{id}  {label}  ({state})##console-job-{id}");
                    if ui
                        .selectable_config(text)
                        .selected(self.selected == Some(id))
                        .build()
                    {
                        self.selected = Some(id);
                        self.reveal = None;
                    }
                    if let Some(_menu) = ui.begin_popup_context_item() {
                        if let Some(path) = job["log_path"].as_str() {
                            if ui.menu_item("Reveal in Finder") {
                                app.dispatch(crate::app::Action::RevealPath(path.to_owned()));
                            }
                            if ui.menu_item("Copy path") {
                                log::copy_text(ui, path);
                            }
                        }
                    }
                    let reason = job["reason"].as_str().filter(|_| state == "failed");
                    if ui.is_item_hovered() {
                        match reason {
                            Some(why) => ui.tooltip_text(format!("#{id} {label}: failed: {why} (click to open its log)")),
                            None => ui.tooltip_text(format!("#{id} {label}: {state}")),
                        }
                    }
                    if let Some(why) = reason {
                        // The failure under its row, as far as the pane is
                        // wide; the log it came from is the click.
                        let room = ui.content_region_avail()[0];
                        ui.text_disabled(fit_width(ui, why, room));
                    }
                }
            });
            ui.same_line();
        }
        theme::panel_pane(ui, "##console-view", 0.0, WindowFlags::empty(), || {
            if let Some(job) = rows.iter().find(|job| job["id"].as_u64() == self.selected) {
                self.log.draw(ui, app, job, &mut self.reveal, fonts);
                return;
            }
            // The tabs show only while the chat is open: closed, the
            // Console is the Shell as it always was.
            if self.chat.is_open() {
                self.chat_tabs(ui, app);
            }
            if self.chat.is_open() && self.chat_shown {
                self.chat.draw(ui, app, fonts);
                self.shell_focused = self.chat.focused();
            } else {
                let _font = ui.push_font(fonts.terminal);
                self.terminal.draw(ui, app);
                self.shell_focused = self.terminal.focused();
            }
        });
    }

    /// Shell | Chat, New chat and Close chat over the terminal.
    fn chat_tabs(&mut self, ui: &Ui, app: &mut App) {
        use super::controls;
        let at = usize::from(self.chat_shown);
        if let Some(i) = controls::segmented(ui, &["Shell", "Chat"], "console-chat-tabs", at) {
            self.chat_shown = i == 1;
        }
        // The tabs stay at the left; the two actions are the row's right end.
        let style = ui.clone_style();
        let pad = 2.0 * style.frame_padding()[0];
        let width = ui.calc_text_size("New chat")[0]
            + ui.calc_text_size("Close chat")[0]
            + 2.0 * pad
            + style.item_spacing()[0];
        let end = ui.cursor_pos()[0] + ui.content_region_avail()[0];
        let tabs_end = ui.item_rect_max()[0] - ui.window_pos()[0];
        // The ghosts measure wider than their text: keep 12 pt from the edge.
        ui.same_line_with_pos((end - width - 12.0).max(tabs_end + style.item_spacing()[0]));
        if controls::action(ui, "New chat", "console-chat-new") {
            self.chat.new_chat(app);
            self.chat_shown = true;
        }
        if ui.is_item_hovered() {
            ui.tooltip_text("Start a new chat; the current one keeps running in Rush");
        }
        ui.same_line();
        if controls::action(ui, "Close chat", "console-chat-close") {
            self.close_chat();
        }
        if ui.is_item_hovered() {
            ui.tooltip_text("Close the chat view; the Rush session keeps running");
        }
    }
}

/// `text` cut with an ellipsis to fit `room` points.
fn fit_width(ui: &Ui, text: &str, room: f32) -> String {
    if ui.calc_text_size(text)[0] <= room {
        return text.to_owned();
    }
    let mut cut: String = text.to_owned();
    while cut.pop().is_some() {
        let probe = format!("{}\u{2026}", cut.trim_end());
        if ui.calc_text_size(&probe)[0] <= room {
            return probe;
        }
    }
    "\u{2026}".to_owned()
}
