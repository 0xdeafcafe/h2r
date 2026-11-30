//! The bottom Console shares the PTY, job selection and form across scopes.
//! Each scope docks its own window. See docs/apps/studio/studio-console.md.

mod completion;
mod form;
mod log;
mod terminal;

use std::sync::LazyLock;

use dear_imgui_rs::{Condition, Key, Ui, WindowFlags, WindowKey};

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
}

impl ConsoleUi {
    pub fn keyboard_active(&self) -> bool {
        self.shell_focused || self.form.active()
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
        // For an ini predating the Console, give its new window a home in
        // this scope's existing layout, beside Log.
        if let Some(dock) = layout::dock_id(anchor) {
            ui.set_next_window_dock_id_with_cond(dock.into(), Condition::FirstUseEver);
        }
        self.shell_focused = false;
        let key = key(scope);
        let focus = self.focus > 0;
        self.focus = self.focus.saturating_sub(1);
        ui.window(key).focused(focus).build(|| {
            if !layout::shows(key) {
                return;
            }
            self.focus = 0;
            self.draw(ui, app, fonts);
        });
        self.terminal.end_hidden_drag(ui);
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
                    if ui.is_item_hovered() {
                        ui.tooltip_text(format!("#{id} {label}: {state}"));
                    }
                }
            });
            ui.same_line();
        }
        theme::panel_pane(ui, "##console-view", 0.0, WindowFlags::empty(), || {
            if let Some(job) = rows.iter().find(|job| job["id"].as_u64() == self.selected) {
                self.log.draw(ui, app, job, &mut self.reveal, fonts);
            } else {
                let _font = ui.push_font(fonts.terminal);
                self.terminal.draw(ui, app);
                self.shell_focused = self.terminal.focused();
            }
        });
    }
}
