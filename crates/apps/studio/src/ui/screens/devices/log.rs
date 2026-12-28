//! What a command of Details says, line by line, in the pane at the foot. A
//! run of lines can be picked and copied, as in the console.

use super::{Devices, copied};
use crate::app::device_hub::told::clock;
use crate::device_build::{DeviceBuild, State, Target};
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Tool;
use crate::ui::kit::feedback;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::lines;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size};
use crate::ui::shell::Cx;

fn whose(target: Target) -> &'static str {
    match target {
        Target::Ios => "iPhone and iPad",
        Target::Tvos => "Apple TV",
        Target::Quest => "Quest",
        Target::QuestViewer => "Quest viewer",
        Target::Xbox => "Xbox",
    }
}

/// How the job is or was, in a few words, and what it was for.
pub(super) fn told(job: &DeviceBuild) -> String {
    let what = job.action.map_or("job", |a| a.name());
    let label = whose(job.target);
    let time = clock(job.elapsed_s() as f32);
    let how = match job.state {
        State::Idle => return String::new(),
        State::Running => format!("running for {time}"),
        State::Cancelling => "stopping".to_owned(),
        State::Succeeded => format!("done in {time}"),
        State::Failed => format!("failed after {time}"),
        State::Cancelled => format!("stopped after {time}"),
    };
    format!("{label}, {what}: {how}")
}

/// The command and every line kept of what it said.
fn all(job: &DeviceBuild) -> Vec<String> {
    std::iter::once(job.command.clone()).chain(job.log.iter().cloned()).collect()
}

impl Devices {
    pub(super) fn log_pane(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let job = &cx.app.device_build;
        if job.state == State::Idle {
            feedback::empty(ui, "devices-no-job", Icon::Console, "No command yet", "What a command of Details says comes here", None, cx.room);
            return;
        }
        let count = job.log.len() + 1;

        let copy = self.pick.copy_words(count, "Copy the whole log");
        let mut take = self.pick.keys(ui, cx.focused);
        bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
            End::Left => bar::said(ui, &told(job)),
            End::Right => {
                take |= Tool::new("device-copy-log", Icon::Copy, &copy, "Copies the command and what it said, or the lines picked").key(Bound::Own("Cmd+C")).show(ui);
            }
        });
        if take {
            let lines = all(job);
            copied(ui, &self.pick.of(&lines).unwrap_or(&lines).join("\n"));
        }
        let pick = &mut self.pick;
        let reveal = pick.navigate(ui, cx.focused, count);
        lines::list(ui, "##device-log", [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)], count, true, reveal, |n| match n.checked_sub(1) {
            None => { lines::line(ui, "device-log", n, pick, "ran", &job.command, t::DIM, false); }
            Some(at) => { lines::line(ui, "device-log", n, pick, "", job.log.get(at).map_or("", String::as_str), t::TEXT, false); }
        });
    }
}
