//! The Console's Log: what the window did and what went wrong, one line
//! each with its time since the start.

use dear_imgui_rs::Ui;
use editor_core::Status;

use super::copy_text;
use super::log::clock;
use crate::app::panel_state::Panel;
use crate::app::{App, LogLine};
use crate::ui::kit::bar;
use crate::ui::kit::button::Tool;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::states;

#[derive(Default)]
pub(super) struct Events {
    pick: Pick,
    /// The debug lines are shown too.
    debug: bool,
    /// When the last line drawn came.
    seen: Option<f64>,
}

/// The room [`Events::tools`] takes.
pub(super) const TOOLS_W: f32 = size::TOOL * 2.0 + bar::NEXT;

impl Events {
    fn shown<'a>(&self, app: &'a App) -> Vec<&'a LogLine> {
        app.log().iter().filter(|l| self.debug || !l.debug).collect()
    }

    /// The lines picked, or all that are shown.
    fn copy(&self, ui: &Ui, app: &App) {
        let shown = self.shown(app);
        let lines: Vec<&str> = self.pick.of(&shown).unwrap_or(&shown).iter().map(|l| l.status.text()).collect();
        copy_text(ui, &lines.join("\n"));
        crate::ui::toast::push("Copied");
    }

    pub(super) fn tools(&mut self, ui: &Ui, app: &App) {
        if Tool::new("log-debug", Icon::Bytes, "Debug lines", "Shows the lines meant for finding faults too").switch(self.debug).show(ui) {
            self.debug = !self.debug;
            // The lines picked are counted in the list shown.
            self.pick.clear();
        }
        bar::next(ui);
        let words = self.pick.copy_words(self.shown(app).len(), "Copy the log");
        if Tool::new("log-copy-all", Icon::Copy, &words, "Copies the lines picked, or every line shown").key(Bound::Own("Cmd+C")).show(ui) {
            self.copy(ui, app);
        }
    }

    pub(super) fn draw(&mut self, ui: &Ui, app: &App, room: [f32; 2], focused: bool) {
        if !states::pane(ui, &app.panel_state(Panel::Log), "log-none", Icon::Console, room) {
            return;
        }
        if self.pick.keys(ui, focused) {
            self.copy(ui, app);
        }
        let shown = self.shown(app);
        // The end is in sight the first time, and stays there as lines come.
        let last = shown.last().map(|l| l.at);
        let grown = last != self.seen;
        let show = if self.seen.is_none() { shown.len().checked_sub(1) } else { None };
        self.seen = last;
        let pick = &mut self.pick;
        let reveal = pick.navigate(ui, focused, shown.len()).or(show);
        lines::list(ui, "##log-lines", room, shown.len(), grown, reveal, |n| {
            let line = shown[n];
            let ink = if matches!(line.status, Status::Error(_)) { t::ERROR } else { t::TEXT };
            lines::line(ui, "log-line", n, pick, &clock((line.at * 1000.0) as u64), line.status.text(), ink, false);
        });
    }
}
