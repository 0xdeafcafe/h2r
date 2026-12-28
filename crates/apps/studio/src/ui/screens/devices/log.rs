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
    /// What the tools say while the game goes to the device, as they say it.
    pub(super) fn log_of_run(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let run = cx.app.devices.shown().and_then(|d| cx.app.devices.board.run(&d.id)).cloned();
        let Some(run) = run.filter(|r| !r.log.is_empty()) else {
            feedback::empty(ui, "devices-no-run-log", Icon::Console, "Nothing said yet", "The build and the copy say here what they do", None, cx.room);
            return;
        };
        let count = run.log.len();
        let pick = &mut self.run_pick;
        let copy = pick.copy_words(count, "Copy the whole log");
        let mut take = pick.keys(ui, cx.focused);
        bar::pane_tools(ui, cx.room[0], size::TOOL, |end| match end {
            End::Left => bar::said(ui, &if run.failed() { "It stopped here".to_owned() } else { crate::app::device_hub::told::doing(&run) }),
            End::Right => {
                take |= Tool::new("device-copy-run-log", Icon::Copy, &copy, "Copies every line, or the lines picked").key(Bound::Own("Cmd+C")).show(ui);
            }
        });
        if take {
            let lines: Vec<String> = run.log.iter().map(|line| line.to_string()).collect();
            copied(ui, &pick.of(&lines).unwrap_or(&lines).join("\n"));
        }
        let reveal = pick.navigate(ui, cx.focused, count);
        lines::list(ui, "##device-run-log", [cx.room[0], (cx.room[1] - size::PANE_TOOLS).max(1.0)], count, true, reveal, |n| {
            let words = &run.log[n];
            let bad = words.starts_with("error") || words.contains(": error:");
            lines::line(ui, "device-run-log", n, pick, "", words, if bad { t::ERROR } else { t::TEXT }, false);
        });
    }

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
