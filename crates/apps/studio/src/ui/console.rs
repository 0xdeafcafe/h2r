//! What the window's own panes at the foot show of what ran
//! (docs/apps/studio/studio-console.md): the Console's Log, Terminal and
//! Director, and Output. They share the job picked and the dialog that runs
//! one.

mod ask;
mod completion;
mod director;
mod events;
mod form;
mod game;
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
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::Area;
use crate::ui::kit::menu::MenuRow;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tabs;
use crate::ui::kit::tokens::{self as t, size};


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
        crate::ui::kit::bar::action_width(ui, &label, crate::ui::kit::button::ButtonKind::Secondary)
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
    #[default]
    Game,
    Terminal,
    Log,
    Director,
}

/// Wider than this, the bar has room for the box naming the running game.
const NAMES_GAME: f32 = 420.0;

const VIEWS: [(View, &str, &str); 4] = [
    (View::Game, "Game", "Reads a HaloScript expression in the connected game"),
    (View::Terminal, "Terminal", "A shell in the workspace. Return on its tab types in it"),
    (View::Log, "Log", "What the window did, and what went wrong"),
    (View::Director, "Director", "The run the Director watches or leads"),
];

#[derive(Default)]
pub(super) struct ConsoleUi {
    view: View,
    events: events::Events,
    game: game::Game,
    terminal: terminal::Terminal,
    shell_focused: bool,
    selected: Option<u64>,
    reveal: Option<u64>,
    /// Work of the window's own picked (`app::activity::Task::key`): shown
    /// beside the list in place of a job's output.
    task: Option<String>,
    log: log::Stream,
    output_filter: usize,
    output_width: f32,
    raw_log: bool,
    enlarged: bool,
    form: form::Form,
    director: director::Panel,
}

impl ConsoleUi {
    pub fn open_director(&mut self) {
        self.view = View::Director;
    }

    /// Show the Log, for the error the status bar names.
    pub fn open_log(&mut self) {
        self.view = View::Log;
    }

    pub fn keyboard_active(&self) -> bool {
        self.shell_focused || self.form.active()
    }

    /// A hidden terminal cannot keep claiming Studio's keyboard shortcuts.
    pub fn hidden(&mut self) {
        self.shell_focused = false;
        self.form.hidden();
    }

    pub(super) fn select_job(&mut self, id: u64, line: Option<u64>) {
        self.raw_log = line.is_some();
        self.enlarged = false;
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

    pub(super) fn game_status_hint(&self) -> Option<&'static str> {
        (self.view == View::Game && self.game.connected())
            .then_some("Tab completes the name. Return runs it in the game. Up and Down recall earlier commands.")
    }

    /// Draw the Console over `room`: its tabs with the shown one's tools,
    /// then what it shows. `focused`: its pane has the keyboard.
    pub(super) fn console(&mut self, ui: &Ui, app: &mut App, fonts: &Fonts, [w, h]: [f32; 2], focused: bool) {
        self.shell_focused = false;
        let draft = app.dialogs.game_query.take();
        if draft.is_some() { self.view = View::Game; }
        let on = self.view as usize;
        if self.view == View::Game { self.game.sync(app); }
        if let Some(text) = draft { self.game.draft(text); }
        let right = if matches!(self.view, View::Game | View::Log) { events::TOOLS_W } else { 0.0 };
        Area::here(ui, [w, size::PANE_TOOLS]).paint(t::WINDOW);
        bar::pane_tools(ui, w, right, |end| match end {
            End::Left => {
                let words = VIEWS.map(|(_, words, does)| (words, does));
                let to = tabs::strip_tabs(ui, "console-view", &words, on);
                if self.view == View::Game && w > NAMES_GAME {
                    bar::gap(ui);
                    let tip = Tip::new("Game", "The running game that receives the commands");
                    Combo::new("console-game", tip, self.game.level(), size::CONSOLE_GAME).icon(Icon::Level).bar().list(ui, || {
                        if MenuRow::new("console-running-game", "Open Running game").does("Shows the game connection and its controls").show(ui) {
                            app.open_tool_page(crate::app::shell::LinkPage::Session);
                        }
                    });
                }
                let Some(to) = to else { return };
                self.view = VIEWS[to].0;
                if self.view == View::Game && to != on { self.game.sync(app); }
                // The arrows go past the terminal; a click or Return goes in.
                if self.view == View::Terminal && (to == on || ui.is_mouse_released(MouseButton::Left)) {
                    self.terminal.take_keys();
                }
            }
            End::Right if self.view == View::Game => self.game.tools(ui),
            End::Right if right > 0.0 => self.events.tools(ui, app),
            End::Right => {}
        });
        match self.view {
            View::Game => self.game.draw(ui, app, [w, (h - size::PANE_TOOLS).max(1.0)], focused),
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
                // Its **Sign in** is the one of the assistant's connections.
                if self.director.take_sign_in() {
                    app.assistant.connect = true;
                    app.frame.assistant.front = true;
                }
            }
        }
        // A drag that began in a view no longer shown is over.
        self.terminal.end_hidden_drag(ui);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_job_picked_is_the_one_shown() {
        let mut console = ConsoleUi::default();
        assert_eq!(console.view, View::Game);
        console.select_job(7, Some(41));
        assert_eq!((console.selected, console.reveal), (Some(7), Some(41)));
    }

    #[test]
    fn the_director_takes_no_keyboard() {
        let mut console = ConsoleUi::default();
        console.open_director();
        assert_eq!(VIEWS[console.view as usize].0, View::Director);
        assert!(!console.keyboard_active());
    }
}
