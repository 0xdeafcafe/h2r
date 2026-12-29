//! Everything Studio is doing in the background, as one list
//! (docs/apps/studio/activity.md): a level opening, the disc read, the
//! tag library's build, the running Jobs (bakes, installs, package
//! builds), a Campaign Evolved import, a device build, a window capture
//! and the AI jobs. The footer's activity element, the Output pane's
//! **Running** section and `job.list`'s `activity` all read
//! [`App::activity`], so the three never disagree.
use serde_json::{Value, json};
use std::time::Duration;

use super::App;

/// How far a task is.
#[derive(Clone, Debug, PartialEq)]
pub enum Amount {
    /// A share of the whole, 0 to 1.
    Share(f32),
    /// `done` of `of` things (`unit` names them: `maps`, or "").
    Count { done: u64, of: u64, unit: &'static str },
    /// Steps of uneven length: the bar fills by them, no number is shown
    /// (a level opening, docs/apps/studio/design-standards.md).
    Steps { done: u64, of: u64 },
    /// Work with no measure: an indeterminate bar.
    Unknown,
}

impl Amount {
    /// The bar's fill; `None` sweeps.
    pub fn share(&self) -> Option<f32> {
        match *self {
            Amount::Share(s) => Some(s.clamp(0.0, 1.0)),
            Amount::Count { done, of, .. } | Amount::Steps { done, of } if of > 0 => {
                Some((done as f32 / of as f32).clamp(0.0, 1.0))
            }
            _ => None,
        }
    }

    /// What the element says of it: `42%`, `3 of 41 maps`, or "".
    pub fn text(&self) -> String {
        match *self {
            Amount::Share(s) => format!("{:.0}%", (s.clamp(0.0, 1.0) * 100.0).floor()),
            Amount::Count { done, of, unit } if of > 0 => {
                if unit.is_empty() { format!("{done} of {of}") } else { format!("{done} of {of} {unit}") }
            }
            _ => String::new(),
        }
    }
}

/// The key of the game on its way to a device, before the device's id.
pub(crate) const ON_DEVICE: &str = "on-device:";
/// The key of what is made of the disc before it is asked for.
const READY: &str = "ready";
/// The key of the level being put together with a package's changes.
pub(crate) const PACKAGE_BUILD: &str = "package-build";

pub(crate) const CANCEL_SOURCE: &str = "Stops opening the source. What is open stays";
pub(crate) const CANCEL_DISC: &str = "Stops after the current map. Finished maps are kept";
pub(crate) const CANCEL_EXTRACT: &str = "Stops extracting. Finished tags are kept";
pub(crate) const CANCEL_LIST: &str = "Stops listing games and keeps the last list";
pub(crate) const CANCEL_CONVERT: &str = "Stops after the current level or file";

/// One running task.
#[derive(Clone, Debug, PartialEq)]
pub struct Task {
    /// Stable while it runs: `open`, `disc`, `index`, `palettes`, `ready`, `building`, `share`, `job:7`, `training`, `import:3`,
    /// `new-map`, `package-build`, `device`, `on-device:ID`, `capture`, `ai:12`.
    pub key: String,
    /// What it is: `Opening Guardian`, `Bake lightmaps`.
    pub name: String,
    /// What it is on now; "" when it says nothing more.
    pub step: String,
    pub amount: Amount,
    /// The Jobs entry it is, when it is one (its log is there).
    pub job: Option<u64>,
    pub cancel: Option<&'static str>,
}

impl Task {
    fn new(key: impl Into<String>, name: impl Into<String>, step: impl Into<String>, amount: Amount) -> Self {
        Self { key: key.into(), name: name.into(), step: one_line(&step.into()), amount, job: None, cancel: None }
    }

    fn with_cancel(mut self, can_cancel: bool, tip: &'static str) -> Self {
        self.cancel = can_cancel.then_some(tip);
        self
    }

    /// `name · step`, with the amount after: the footer's line.
    pub fn line(&self) -> String {
        let mut out = self.name.clone();
        if !self.step.is_empty() {
            out.push_str(" \u{b7} ");
            out.push_str(&self.step);
        }
        out
    }

    pub fn json(&self) -> Value {
        let (done, of) = match self.amount {
            Amount::Count { done, of, .. } | Amount::Steps { done, of } => (Some(done), Some(of)),
            _ => (None, None),
        };
        json!({
            "key": self.key,
            "name": self.name,
            "step": self.step,
            "share": self.amount.share(),
            "done": done,
            "total": of,
            "text": self.amount.text(),
            "job": self.job,
            "can_cancel": self.cancel.is_some(),
        })
    }
}

/// A capture shorter than this never shows (it would flash).
const CAPTURE_SHOWS: Duration = Duration::from_millis(750);

fn one_line(s: &str) -> String {
    let s = s.replace(['\n', '\r', '\t'], " ");
    let s = s.trim();
    if s.chars().count() > 160 { format!("{}\u{2026}", s.chars().take(159).collect::<String>()) } else { s.to_owned() }
}

impl App {
    /// What runs now, the level opening first (the wait the user sees),
    /// then the rest in a fixed order. Reads, never starts or polls.
    pub fn activity(&self) -> Vec<Task> {
        let mut out = Vec::new();
        if let Some(p) = self.opening_source() {
            out.push(Task::new(
                "source-open",
                format!("Opening {}", p.label),
                p.stage,
                Amount::Steps { done: p.step as u64, of: p.of as u64 },
            ).with_cancel(true, CANCEL_SOURCE));
        }
        if let Some(p) = self.loading().filter(|p| p.show_notice()) {
            out.push(Task::new(
                "open",
                format!("Opening {}", p.label),
                p.stage,
                Amount::Steps { done: p.step as u64, of: p.of as u64 },
            ).with_cancel(true, "Stops opening the level. What is open stays"));
        }
        if let Some(what) = self.saves.running() {
            out.push(Task::new("save", what, "", Amount::Unknown));
        }
        if let Some(what) = self.reads.running() {
            out.push(Task::new("read", what, "", Amount::Unknown));
        }
        if let Some(what) = self.checking() {
            out.push(Task::new("check", what, "", Amount::Unknown));
        }
        if let Some(what) = self.workspace_upkeep() {
            out.push(Task::new("workspace", what, "", Amount::Unknown));
        }
        if let Some((done, total, last)) = self.workspace.extraction() {
            let amount = if total == 0 {
                Amount::Unknown
            } else {
                Amount::Count { done: done as u64, of: total as u64, unit: "levels" }
            };
            out.push(Task::new("disc", "Reading your disc", last.unwrap_or_default(), amount)
                .with_cancel(self.workspace.extraction_cancel_off().is_none(), CANCEL_DISC));
        }
        if self.content_scanning() {
            out.push(Task::new("games-scan", "Looking for games", "", Amount::Unknown).with_cancel(true, CANCEL_LIST));
        }
        let index = self.index_status();
        if index["state"] == "building" {
            let of = index["maps_total"].as_u64().unwrap_or(0);
            let amount = if of == 0 {
                Amount::Unknown
            } else {
                Amount::Count { done: index["maps_done"].as_u64().unwrap_or(0), of, unit: "levels" }
            };
            // After the levels come off the disc, their tags are listed.
            let after_disc = self.reading().is_some_and(|reading| reading.both);
            let name = if after_disc { "Listing the tags" } else { "Reading your disc" };
            out.push(Task::new("index", name, "", amount));
        }
        if let Some(at) = self.palettes.progress() {
            let amount = match at.of {
                0 => Amount::Unknown,
                of => Amount::Count { done: at.done as u64, of: of as u64, unit: "" },
            };
            out.push(Task::new("palettes", "Reading the disc for the palettes", at.map, amount));
        }
        if let Some(row) = self.ready_work.goes_on() {
            let amount = if row.of == 0 { Amount::Unknown } else { Amount::Count { done: row.done, of: row.of, unit: "" } };
            let step = if row.now.is_empty() { row.name } else { format!("{}: {}", row.name, row.now) };
            out.push(Task::new(READY, "Getting ready", step, amount));
        }
        if let Some(at) = self.building.progress() {
            let amount = match at.of {
                0 => Amount::Unknown,
                of => Amount::Count { done: at.done as u64, of: of as u64, unit: "" },
            };
            out.push(Task::new("building", at.doing, "", amount));
        }
        if let Some((name, doing)) = self.sharing() {
            out.push(Task::new("share", format!("Sharing {name}"), doing, Amount::Unknown));
        }
        // The level's build goes on when its waiting box is put away.
        if let Some(r) = self.new_map_running() {
            let amount = r.progress().map_or(Amount::Unknown, Amount::Share);
            out.push(Task::new("new-map", format!("Building {}", r.title), r.step(), amount));
        }
        if self.xbox.exporting() {
            out.push(Task::new("xbox", "Making the level for the original Xbox", "", Amount::Unknown));
        }
        out.extend(self.job_tasks());
        if let Some(job) = self.campaign_evolved_import_latest().filter(|j| j["status"] == "running") {
            let id = job["id"].as_u64().unwrap_or(0);
            let level = job["level"].as_str().unwrap_or("Campaign Evolved");
            let of = job["total"].as_u64().unwrap_or(0);
            let amount = if of == 0 {
                Amount::Unknown
            } else {
                Amount::Count { done: job["done"].as_u64().unwrap_or(0), of, unit: "" }
            };
            let stage = job["stage"].as_str().unwrap_or_default().replace('_', " ");
            out.push(Task::new(format!("import:{id}"), format!("Importing {level}"), stage, amount));
        }
        if self.training.state == super::training::State::Playing
            && let Some(open) = &self.training.open
        {
            let amount = self.training.progress().map_or(Amount::Unknown, |(done, of)| Amount::Count { done: done as u64, of: of as u64, unit: "rounds" });
            let step = open.run.doing.as_ref().map_or_else(String::new, |d| format!("step {}", d.n));
            out.push(Task::new("training", format!("Training {}", open.run.name), step, amount));
        }
        if let Some((done, of, at)) = self.extract_progress() {
            let amount = Amount::Count { done: done as u64, of: of as u64, unit: "tags" };
            out.push(Task::new("extract", "Extracting", at, amount).with_cancel(true, CANCEL_EXTRACT));
        }
        let rebuild = &self.rebuild;
        if rebuild.busy() {
            let amount = match rebuild.count() {
                Some((done, of)) if rebuild.phase() == super::rebuild::Phase::Building => {
                    Amount::Count { done, of, unit: "" }
                }
                _ => Amount::Unknown,
            };
            let step = format!("{} \u{b7} {:.0} s", rebuild.step(), rebuild.elapsed_s());
            let title = match rebuild.part() {
                super::rebuild::Part::Game => "Rebuilding the game",
                super::rebuild::Part::Renderer => "Rebuilding the renderer",
            };
            out.push(Task::new("rebuild", title, step.trim_start_matches(" \u{b7} "), amount));
        }
        if let Some(build) = &self.pairing.package_build {
            out.push(Task::new(PACKAGE_BUILD, build.line(), "", Amount::Unknown));
        }
        let device = &self.device_build;
        if matches!(device.state, crate::device_build::State::Running | crate::device_build::State::Cancelling) {
            let action = device.action.map_or("build", |a| a.name());
            let mut step = device.log.back().cloned().unwrap_or_default();
            if device.state == crate::device_build::State::Cancelling {
                step = "stopping".into();
            }
            out.push(Task::new("device", format!("Device {action} ({})", device.target.name()), step, Amount::Unknown));
        }
        for run in self.devices.board.runs.iter().filter(|r| !r.failed()) {
            let name = self.devices.board.device(&run.device).map_or("your device", |d| d.name.as_str());
            let done = run.steps.iter().filter(|s| matches!(s.stands, crate::devices::Stands::Done(_))).count();
            let amount = Amount::Steps { done: done as u64, of: run.steps.len() as u64 };
            let step = super::device_hub::told::doing(run);
            out.push(Task::new(format!("{ON_DEVICE}{}", run.device), format!("Playing on {name}"), step, amount));
        }
        if self.window_capture.running_for().is_some_and(|t| t >= CAPTURE_SHOWS) {
            out.push(Task::new("capture", "Capturing the window", "", Amount::Unknown));
        }
        for job in self.ai.jobs().into_iter().filter(|j| !j.state.finished()) {
            let amount = if job.progress > 0.0 { Amount::Share(job.progress) } else { Amount::Unknown };
            let step = if job.note.is_empty() { job.state.name().to_owned() } else { job.note.clone() };
            out.push(Task::new(format!("ai:{}", job.id), format!("Generating {}", job.kind.name()), step, amount));
        }
        out
    }

    /// The running Jobs, each with what its producer knows of it: a bake
    /// its BSPs (and its place in the Generate lightmaps queue), an
    /// install its gauge, any other its last line of output.
    fn job_tasks(&self) -> Vec<Task> {
        let install = self.content_progress().filter(|p| p.finished.is_none());
        let queue = &self.light_bake.queue;
        self.jobs
            .running()
            .map(|(id, label, _, last)| {
                let mut task = Task::new(format!("job:{id}"), label, last.unwrap_or_default(), Amount::Unknown);
                task.job = Some(id);
                if let Some(share) = self.jobs.tour_progress(id) {
                    task.amount = Amount::Share(share);
                } else if let Some((step, amount, cancel)) = self.asset_model_ai.activity(id) {
                    task.step = one_line(step);
                    task.amount = amount;
                    task.cancel = cancel;
                } else if let Some(run) = self.light_bake.run(id) {
                    task.name = format!("{label}: {}", run.ask.map);
                    if let Ok(s) = self.light_bake_status(id) {
                        let percent = s.percent(&run.ask);
                        task.step = s.progress();
                        if percent > 0 {
                            task.amount = Amount::Share(percent as f32 / 100.0);
                        }
                    }
                    if let Some(at) = queue.items.iter().position(|i| i.job == Some(id)) {
                        task.step = format!("map {} of {} \u{b7} {}", at + 1, queue.items.len(), task.step);
                    }
                } else if let Some(p) = install.as_ref().filter(|p| p.job == id) {
                    let (name, share) = self.converting_words(p);
                    task.name = name;
                    task.step = if p.cancelled { "Stopping after the current level or file".to_owned() } else { one_line(&p.line) };
                    task.cancel = (!p.cancelled).then_some(CANCEL_CONVERT);
                    if let Some(share) = share {
                        task.amount = Amount::Share(share);
                    }
                }
                task
            })
            .collect()
    }

    /// Goes to where the work `lead` shows itself.
    pub(crate) fn show_work(&mut self, lead: &Task) {
        if self.imports_task(lead) {
            self.imports_show(true, None);
        } else if lead.key == "games-scan" {
            self.open_link_page(super::shell::LinkPage::Games);
        } else if lead.key == READY || (matches!(lead.key.as_str(), "disc" | "index") && self.reading().is_some()) {
            self.show_getting_ready();
        } else if lead.key == "extract" {
            self.extract_show();
        } else if let Some(device) = lead.key.strip_prefix(ON_DEVICE) {
            self.devices.picked = Some(device.to_owned());
            self.dispatch(super::Action::OpenPage(super::shell::LinkPage::Devices.key().into()));
        } else {
            self.frame.drawer = Some(super::frame::Drawer::Jobs);
            self.jobs.focus = Some(lead.key.clone());
        }
    }

    /// `job.list`'s `activity`.
    pub fn activity_json(&self) -> Value {
        Value::Array(self.activity().iter().map(Task::json).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_says_its_share_count_or_nothing() {
        assert_eq!(Amount::Share(0.426).text(), "42%");
        assert_eq!(Amount::Count { done: 3, of: 41, unit: "maps read" }.text(), "3 of 41 maps read");
        assert_eq!(Amount::Count { done: 3, of: 41, unit: "maps read" }.share(), Some(3.0 / 41.0));
        assert_eq!(Amount::Steps { done: 2, of: 8 }.text(), "");
        assert_eq!(Amount::Steps { done: 2, of: 8 }.share(), Some(0.25));
        assert_eq!(Amount::Count { done: 0, of: 0, unit: "" }.share(), None);
        assert_eq!(Amount::Unknown.share(), None);
    }

    #[test]
    fn an_idle_studio_runs_nothing_and_a_running_job_is_a_task() {
        let root = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.set_data_root(root.path().into());
        // A Campaign Evolved import is process-wide: another test may run one.
        let own = |app: &App| app.activity().into_iter().filter(|t| !t.key.starts_with("import:")).collect::<Vec<_>>();
        assert_eq!(own(&app), vec![]);
        // A Studio-method job runs until the frame polls it.
        app.jobs.set_program(root.path().join("absent-h2"));
        let id = app.start_job("check-package", &json!({})).unwrap();
        let tasks = own(&app);
        assert_eq!(tasks.len(), 1);
        assert_eq!(tasks[0].key, format!("job:{id}"));
        assert_eq!(tasks[0].job, Some(id));
        assert_eq!(tasks[0].amount, Amount::Unknown);
        assert!(app.activity_json().as_array().unwrap().iter().any(|t| t["job"] == id));
    }
}
