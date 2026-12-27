//! What the window's own panes at the foot show of what ran
//! (docs/apps/studio/studio-console.md): the Console's Log, Terminal and
//! Director, the Chat (docs/apps/studio/studio-chat.md) and Output. They
//! share the PTY, the job picked and the dialog that runs one.

mod ask;
pub(crate) mod chat;
mod completion;
mod director;
mod events;
mod form;
mod log;
mod output;
mod terminal;
pub(super) use log::copy_text;

pub(crate) use crate::app::agent_edit::AskScope as AskSubject;
use crate::app::agent_edit::RequestView;

use dear_imgui_rs::{Key, MouseButton, Ui};

use crate::app::{Action, App, frame::Drawer};
use crate::theme::{self, Fonts, icon};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::tabs;
use crate::ui::kit::tokens::size;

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

/// What the Console shows, in the order of its tabs.
#[derive(Clone, Copy, Default, Debug, Eq, PartialEq)]
enum View {
    /// First, so an error the status bar names is there.
    #[default]
    Log,
    Terminal,
    Director,
}

const VIEWS: [(View, &str, &str); 3] = [
    (View::Log, "Log", "What the window did, and what went wrong"),
    (View::Terminal, "Terminal", "A shell in the workspace. Return on its tab types in it"),
    (View::Director, "Director", "The run the Director watches or leads"),
];

#[derive(Default)]
pub(super) struct ConsoleUi {
    view: View,
    events: events::Events,
    terminal: terminal::Terminal,
    shell_focused: bool,
    selected: Option<u64>,
    reveal: Option<u64>,
    /// Work of the window's own picked (`app::activity::Task::key`): shown
    /// beside the list in place of a job's output.
    task: Option<String>,
    log: log::Stream,
    form: form::Form,
    chat: chat::Chat,
    /// The Chat is in front of the Console.
    chat_front: bool,
    director: director::Panel,
}

impl ConsoleUi {
    pub fn open_director(&mut self) {
        self.view = View::Director;
        self.chat_front = false;
    }

    /// Show the Log, for the error the status bar names.
    pub fn open_log(&mut self) {
        self.view = View::Log;
        self.chat_front = false;
    }

    pub fn keyboard_active(&self) -> bool {
        self.shell_focused || self.form.active()
    }

    pub fn chat_open(&self) -> bool {
        self.chat_front && self.chat.is_open()
    }

    /// Open the Chat in front of the Console.
    pub fn open_chat(&mut self) {
        self.chat.open();
        self.chat_front = true;
    }

    /// Show the Console in the Chat's place. The Chat stays as it is.
    pub fn leave_chat(&mut self) {
        self.chat_front = false;
    }

    #[cfg(test)]
    pub(crate) fn fake_chat(&mut self, run: crate::app::rush_run::Runner, rush: std::path::PathBuf) {
        self.chat = chat::Chat::with_runner_at(run, rush);
    }

    #[cfg(test)]
    pub(crate) fn chat_settled(&self) -> bool {
        self.chat.settled()
    }

    /// Leave the Rush session running.
    pub fn close_chat(&mut self) {
        self.chat.close();
        self.chat_front = false;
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
        }
        self.keyboard_active()
    }

    /// Draw the Console over `room`: its tabs with the shown one's tools,
    /// then what it shows. `focused`: its pane has the keyboard.
    pub(super) fn console(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, [w, h]: [f32; 2], focused: bool) {
        self.shell_focused = false;
        let on = self.view as usize;
        let right = if self.view == View::Log { events::TOOLS_W } else { 0.0 };
        bar::pane_tools(ui, w, right, |end| match end {
            End::Left => {
                let words = VIEWS.map(|(_, words, does)| (words, does));
                let Some(to) = tabs::strip_tabs(ui, "console-view", &words, on) else { return };
                self.view = VIEWS[to].0;
                // The arrows go past the terminal; a click or Return goes in.
                if self.view == View::Terminal && (to == on || ui.is_mouse_released(MouseButton::Left)) {
                    self.terminal.take_keys();
                }
            }
            End::Right if right > 0.0 => self.events.tools(ui, app),
            End::Right => {}
        });
        match self.view {
            View::Log => {
                // The newest error is on it: it is seen.
                app.error_seen();
                self.events.draw(ui, app, [w, (h - size::PANE_TOOLS).max(1.0)], focused);
            }
            View::Terminal => {
                self.terminal.draw(ui, app, fonts);
                self.shell_focused = self.terminal.focused();
            }
            View::Director => {
                self.director.draw(ui, app, [w, (h - size::PANE_TOOLS).max(1.0)]);
                // The Director's **Sign in** is Rush's, in the Chat.
                if self.director.take_sign_in() {
                    self.open_chat();
                }
            }
        }
        self.end_hidden_drags(ui);
    }

    /// Draw the Chat over `room`.
    pub(super) fn chat(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, room: [f32; 2]) {
        self.chat.draw(ui, app, fonts, room);
        self.shell_focused = self.chat.focused();
        self.chat_front &= self.chat.is_open();
        self.end_hidden_drags(ui);
    }

    /// A drag that began in a view no longer shown is over.
    fn end_hidden_drags(&mut self, ui: &Ui) {
        self.terminal.end_hidden_drag(ui);
        self.chat.end_hidden_drag(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_picked_leaves_the_chat_in_front() {
        let mut console = ConsoleUi::default();
        assert_eq!(console.view, View::Log);
        console.open_chat();
        assert!(console.chat_open());
        console.select_job(7, Some(41));
        assert_eq!((console.selected, console.reveal), (Some(7), Some(41)));
        assert!(console.chat_open());
        console.leave_chat();
        assert!(!console.chat_open() && console.chat.is_open(), "the Console shows, the Chat goes on");
        console.open_chat();
        console.close_chat();
        assert!(!console.chat_open() && !console.chat.is_open());
        assert_eq!(console.selected, Some(7));
    }

    #[test]
    fn the_director_takes_no_keyboard_and_the_chats_place() {
        let mut console = ConsoleUi::default();
        console.open_chat();
        console.open_director();
        assert_eq!(VIEWS[console.view as usize].0, View::Director);
        assert!(!console.keyboard_active());
        assert!(!console.chat_open());
    }
}
