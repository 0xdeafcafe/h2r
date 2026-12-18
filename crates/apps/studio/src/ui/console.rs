//! The bottom Console shares the PTY, job selection and form across scopes.
//! Each scope docks its own window. See docs/apps/studio/studio-console.md.
//! Terminal, Agent (docs/apps/studio/studio-chat.md) and the Jobs drawer keep
//! their state independently. Only the selected view receives input.

mod ask;
pub(crate) mod chat;
mod completion;
mod director;
mod form;
mod jobs;
mod log;
pub(super) use log::{app_row, copy_label, copy_text, picked_text, short_paths, Pick};
mod terminal;

pub(crate) use crate::app::agent_edit::AskScope as AskSubject;
use crate::app::agent_edit::RequestView;

use std::sync::LazyLock;

use dear_imgui_rs::{Key, Ui, WindowFlags, WindowKey};

use super::{controls, layout};
use crate::app::{Action, App, frame::Drawer, shell::Scope};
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

fn ask_label() -> String {
    format!("{} Ask Agent", icon::SPARKLES)
}

/// Measure and draw the same request. An idle tag needs only the button.
pub(super) struct TagRequest {
    subject: Option<AskSubject>,
    view: Option<RequestView>,
}

impl TagRequest {
    pub(super) fn current(app: &App) -> Self {
        let subject = ask::tag_subject(app);
        let view = subject.as_ref().and_then(|s| app.agent_view(&s.subject));
        Self { subject, view }
    }

    pub(super) fn chip_width(&self, ui: &Ui) -> f32 {
        self.view.as_ref().map_or(0.0, |v| ui.calc_text_size(ask::chip(v))[0])
    }

    /// The tag's request button, the sparkles alone when `icon`: a narrow
    /// head's (docs/apps/studio/tag-editing.md, "The tag sheet").
    pub(super) fn draw_as(self, ui: &Ui, icon: bool, chip_width: f32, actions: &mut Vec<Action>) {
        let off = "Open a tag you can edit to ask about it";
        let label = if icon { icon::SPARKLES.to_owned() } else { ask_label() };
        ask::button(ui, &label, "ask-agent-tag", self.subject, self.view, Some(chip_width), off, actions);
    }

    /// The button's width as [`Self::draw_as`] draws it.
    pub(super) fn width_as(ui: &Ui, icon: bool) -> f32 {
        let label = if icon { icon::SPARKLES.to_owned() } else { ask_label() };
        theme::action_width(ui, &label, theme::ButtonKind::Secondary)
    }
}

/// The same for one squad, whose `subject` and request `view`
/// (`App::agent_view`) the caller captured.
pub(crate) fn ask_about_squad(
    ui: &Ui,
    subject: Option<AskSubject>,
    view: Option<RequestView>,
    actions: &mut Vec<Action>,
) {
    let off = "Open a level to ask about its squads";
    ask::button(ui, &ask_label(), "ask-agent-squad", subject, view, None, off, actions);
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
enum View {
    #[default]
    Terminal,
    Agent,
    Director,
}

#[derive(Default)]
pub(super) struct ConsoleUi {
    view: View,
    terminal: terminal::Terminal,
    shell_focused: bool,
    selected: Option<u64>,
    reveal: Option<u64>,
    /// A Studio task picked (`app::activity::Task::key`): shown beside
    /// the list in place of a job's log.
    task: Option<String>,
    focus: u8,
    log: log::Stream,
    form: form::Form,
    chat: chat::Chat,
    director: director::Panel,
}

impl ConsoleUi {
    pub fn open_director(&mut self) {
        self.view = View::Director;
        self.focus = 3;
    }

    pub fn keyboard_active(&self) -> bool {
        self.shell_focused || self.form.active()
    }

    pub fn chat_open(&self) -> bool {
        self.view == View::Agent && self.chat.is_open()
    }

    /// Open the Chat and show its tab.
    pub fn open_chat(&mut self) {
        self.chat.open();
        self.view = View::Agent;
        self.focus = 3;
    }

    #[cfg(test)]
    pub(crate) fn fake_chat(&mut self, run: crate::app::rush_run::Runner, rush: std::path::PathBuf) {
        self.chat = chat::Chat::with_runner_at(run, rush);
    }

    /// Leave the Rush session running.
    pub fn close_chat(&mut self) {
        self.chat.close();
        self.view = View::Terminal;
    }

    /// A hidden terminal cannot keep claiming Studio's keyboard shortcuts.
    pub fn hidden(&mut self) {
        self.shell_focused = false;
        self.form.hidden();
    }

    pub(super) fn select_job(&mut self, id: u64, line: Option<u64>) {
        self.selected = Some(id);
        self.reveal = line;
        self.task = None;
    }

    pub fn shortcut(&mut self, ui: &Ui, app: &mut App) -> bool {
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
            app.leave_home();
            app.frame.drawer = Some(Drawer::Jobs);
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
        let _ = anchor;
        self.shell_focused = false;
        let key = key(scope);
        // Focusing a window closes the popups over it: a request made under
        // the command bar (its Ask row opening the Agent panel) waits until
        // the bar has closed.
        let held = ui.is_popup_open_with_flags("", dear_imgui_rs::PopupQueryFlags::ANY_POPUP);
        let focus = self.focus > 0 && !held;
        if !held {
            self.focus = self.focus.saturating_sub(1);
        }
        super::frame::pane(ui.window(key), dear_imgui_rs::WindowFlags::empty()).focused(focus).build(|| {
            let _face = theme::panel_face(ui, false);
            if !held {
                self.focus = 0;
            }
            self.draw(ui, app, fonts);
        });
        self.terminal.end_hidden_drag(ui);
        self.chat.end_hidden_drag(ui);
    }

    pub(super) fn jobs_window(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        if let Some((id, seq)) = app.jobs.reveal.take() {
            self.select_job(id, Some(seq));
            self.focus = 3;
        }
        // The footer's activity element was clicked: its task, or its job.
        if let Some(key) = app.jobs.focus.take() {
            match key.strip_prefix("job:").and_then(|n| n.parse().ok()) {
                Some(id) => self.select_job(id, None),
                None => self.task = Some(key),
            }
            self.focus = 3;
        }
        self.shell_focused = false;
        super::frame::pane(ui.window("Jobs###studio-jobs"), WindowFlags::empty())
            .focused(self.focus > 0).build(|| {
                let _face = theme::panel_face(ui, false);
                self.focus = 0;
                self.output(ui, app, fonts);
            });
        // The modal keeps the same parent ID when an API call changes scope.
        if let Some(id) = self.form.draw(ui, app) {
            self.select_job(id, None);
            self.focus = 3;
        }
    }

    fn draw(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        let views = [View::Terminal, View::Agent, View::Director];
        // The pane's head, the Log's shape and height beside it: the
        // view's glyph, then the views as its title, the current one
        // Medium and underlined.
        let glyph = match self.view {
            View::Terminal => icon::TERMINAL,
            View::Agent => icon::SPARKLES,
            View::Director => icon::CROSSHAIR,
        };
        let names = ["Terminal", "Agent", "Director"];
        let (head, picked) = controls::drawer::head_tabs(ui, glyph, "console-view", &names, self.view as usize);
        if let Some(i) = picked {
            self.view = views[i];
            if self.view == View::Agent {
                self.chat.open();
            }
        }
        head.end();
        match self.view {
            View::Terminal => {
                self.terminal.draw(ui, app, fonts);
                self.shell_focused = self.terminal.focused();
            }
            View::Agent => {
                self.chat.draw(ui, app, fonts);
                self.shell_focused = self.chat.focused();
                if !self.chat.is_open() {
                    self.view = View::Terminal;
                }
            }
            View::Director => {
                self.director.draw(ui, app);
                // The Director's **Sign in** is Rush's, on the Agent tab.
                if self.director.take_sign_in() {
                    self.view = View::Agent;
                    self.chat.open();
                }
            }
        }
    }

    /// The Jobs drawer: its head (the mark, what runs and failed, **Run
    /// job…**), the jobs as rows and the picked job's output beside them,
    /// or under a job picker where the drawer is narrow.
    fn output(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts) {
        use controls::drawer;
        let mark = drawer::mark(app, Drawer::Jobs);
        let jobs = app.jobs.list();
        let rows = jobs.as_array().map(Vec::as_slice).unwrap_or_default();
        // Everything running (`App::activity`): the Jobs entries take
        // their share from it, the rest are listed under Running in Studio.
        let tasks = app.activity();
        let studio: Vec<_> = tasks.iter().filter(|t| t.job.is_none()).collect();
        let task_of = |job: &serde_json::Value| tasks.iter().find(|t| t.job.is_some() && t.job == job["id"].as_u64());
        if self.task.as_ref().is_some_and(|k| !studio.iter().any(|t| &t.key == k)) {
            self.task = None;
        }
        let mut head = drawer::head(ui, "Jobs", Some(&mark));
        if !rows.is_empty() || !tasks.is_empty() {
            let failed = rows.iter().filter(|job| job["state"] == "failed").count();
            let mut parts = vec![(format!("{} total", rows.len()), theme::FAINT)];
            if failed > 0 {
                parts.insert(0, (format!("{failed} failed"), theme::ERROR));
            }
            if !tasks.is_empty() {
                parts.insert(0, (format!("{} running", tasks.len()), theme::ACCENT));
            }
            head.summary(&parts);
        }
        let run = [drawer::Act::button("Run job\u{2026}", "console-run-job", theme::ButtonKind::Primary)
            .tip("Choose an ick job to run (Cmd/Ctrl+R)")];
        if head.actions(&run).is_some() {
            self.form.open();
        }
        head.end();
        if self.selected.is_none_or(|id| !rows.iter().any(|job| job["id"] == id)) {
            self.selected = rows.last().and_then(|job| job["id"].as_u64());
            self.reveal = None;
        }
        if rows.is_empty() && studio.is_empty() {
            drawer::empty(
                ui,
                icon::LOG,
                "No jobs yet",
                "Run job\u{2026} starts an ick task; imports, lighting bakes, a level opening and the disc read show here too, each with its progress.",
                None,
            );
            return;
        }
        if rows.is_empty() && self.task.is_none() {
            self.task = studio.first().map(|t| t.key.clone());
        }
        let studio_rows = |console: &mut Self, ui: &Ui| {
            if studio.is_empty() {
                return;
            }
            drawer::section(ui, "Running in ick", Some(studio.len()));
            for task in &studio {
                if jobs::task_row(ui, task, console.task.as_ref() == Some(&task.key)) {
                    console.task = Some(task.key.clone());
                }
            }
            if !rows.is_empty() {
                theme::section_gap(ui);
                drawer::section(ui, "Jobs", Some(rows.len()));
            }
        };
        let room = ui.content_region_avail()[0];
        if room < 560.0 {
            studio_rows(self, ui);
            let title = jobs::summary;
            let preview = rows.iter().find(|job| job["id"].as_u64() == self.selected)
                .map(title).unwrap_or_default();
            if !rows.is_empty()
                && let Some(_combo) = theme::combo(ui, "##job-history", &preview, room.max(1.0))
            {
                for job in rows.iter().rev() {
                    let Some(id) = job["id"].as_u64() else { continue };
                    if controls::option_row(ui, title(job), self.selected == Some(id) && self.task.is_none()) {
                        self.select_job(id, None);
                    }
                }
            }
        } else {
            let list = (room * 0.32).clamp(215.0, 310.0);
            theme::panel_pane(ui, "##console-jobs", list, WindowFlags::empty(), || {
                studio_rows(self, ui);
                for job in rows.iter().rev() {
                    let id = job["id"].as_u64().expect("job id");
                    if jobs::job_row(ui, job, self.selected == Some(id) && self.task.is_none(), task_of(job)) {
                        self.select_job(id, None);
                    }
                    if let Some(_menu) = controls::context_menu(ui, &format!("console-job-{id}"))
                        && let Some(path) = job["log_path"].as_str()
                    {
                        if theme::MenuEntry::new("Reveal in Finder").icon(icon::FOLDER_OPEN).show(ui) {
                            app.dispatch(Action::RevealPath(path.to_owned()));
                        }
                        if theme::MenuEntry::new("Copy path").icon(icon::COPY).show(ui) {
                            log::copy_text(ui, path);
                        }
                    }
                }
            });
            drawer::beside(ui);
        }
        theme::panel_pane(ui, "##console-view", 0.0, WindowFlags::empty(), || {
            if let Some(task) = studio.iter().find(|t| self.task.as_ref() == Some(&t.key)) {
                jobs::task_view(ui, app, task);
            } else if let Some(job) = rows.iter().find(|job| job["id"].as_u64() == self.selected) {
                self.log.draw(ui, app, job, &mut self.reveal, fonts);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_diagnostics_switch_views_without_closing_the_agent() {
        let mut console = ConsoleUi::default();
        assert_eq!(console.view, View::Terminal);
        console.open_chat();
        assert!(console.chat_open());
        console.select_job(7, Some(41));
        assert_eq!(console.view, View::Agent);
        assert_eq!((console.selected, console.reveal), (Some(7), Some(41)));
        assert!(console.chat_open());
        assert!(console.chat.is_open());
        console.open_chat();
        assert_eq!(console.selected, Some(7));
        console.close_chat();
        assert_eq!(console.view, View::Terminal);
    }

    #[test]
    fn the_director_view_is_the_third_tab_and_takes_no_keyboard() {
        let mut console = ConsoleUi::default();
        console.open_director();
        assert_eq!(console.view as usize, 2);
        assert!(!console.keyboard_active());
        assert!(!console.chat_open());
    }
}
