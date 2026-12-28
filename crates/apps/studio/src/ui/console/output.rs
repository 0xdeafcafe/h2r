//! The Output pane (docs/apps/studio/frame-content.md, "The panes at the
//! foot"): what runs inside the window (a level opening, the disc read)
//! and every job, newest first, beside the picked one's lines. In a narrow
//! pane the list is one combo.

use dear_imgui_rs::Ui;
use serde_json::Value;

use super::ConsoleUi;
use crate::app::activity::Task;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::row::{self, Row};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, end_at, fill, scroll, tight};
use crate::ui::kit::words::paragraph;

/// Narrower than this, the list is a combo among the tools.
const WIDE: f32 = 560.0;
const PICK_W: f32 = 240.0;

/// A job state's icon and word.
fn look(state: &str) -> (Icon, &'static str) {
    match state {
        "running" => (Icon::Play, "Running"),
        "success" => (Icon::Done, "Done"),
        "failed" => (Icon::Error, "Failed"),
        "stopped" | "cancelled" => (Icon::Stop, "Stopped"),
        _ => (Icon::Clock, "Queued"),
    }
}

/// The state and time a job's row says at its right: `Done · 1:01`.
fn state_line(job: &Value) -> String {
    let (_, state) = look(job["state"].as_str().unwrap_or_default());
    format!("{state} \u{b7} {}", time_of(job, now_ms()))
}

/// The time a job shows: how long it has run, or how long it took.
fn time_of(job: &Value, now: u64) -> String {
    let start = job["started_at"].as_u64().unwrap_or_default();
    let end = job["ended_at"].as_u64().filter(|&e| e > 0).unwrap_or(now);
    super::log::clock(end.saturating_sub(start))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis() as u64
}

fn label(job: &Value) -> &str {
    job["label"].as_str().unwrap_or_default()
}

/// How many run, failed and ran at all.
fn summary(rows: &[Value], running: usize) -> String {
    let failed = rows.iter().filter(|job| job["state"] == "failed").count();
    let part = |n: usize, words: &str| (n > 0).then(|| format!("{n} {words}"));
    [part(running, "running"), part(failed, "failed"), part(rows.len(), "in all")].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// Something of the list, by its place in it.
enum Entry<'a> {
    Task(&'a Task),
    Job(&'a Value),
}

impl Entry<'_> {
    fn words(&self) -> String {
        match self {
            Entry::Task(task) => match task.amount.text() {
                amount if amount.is_empty() => task.name.clone(),
                amount => format!("{}  {amount}", task.name),
            },
            Entry::Job(job) => format!("{}  {}", label(job), state_line(job)),
        }
    }
}

impl ConsoleUi {
    pub(in crate::ui) fn output(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool) {
        if let Some((id, seq)) = app.jobs.reveal.take() {
            self.select_job(id, Some(seq));
        }
        // The status bar's work was pressed: its task, or its job.
        if let Some(key) = app.jobs.focus.take() {
            match key.strip_prefix("job:").and_then(|n| n.parse().ok()) {
                Some(id) => self.select_job(id, None),
                None => self.task = Some(key),
            }
        }
        self.panes(ui, app, [w, h], focused);
        // Over the pane, so it stays open while the pane's own parts change.
        if let Some(id) = self.form.draw(ui, app) {
            self.select_job(id, None);
        }
    }

    fn panes(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool) {
        let jobs = app.jobs.list();
        let rows = jobs.as_array().map(Vec::as_slice).unwrap_or_default();
        // Everything running (`App::activity`): the jobs take their share
        // from it, the rest run in the window itself.
        let tasks = app.activity();
        let own: Vec<&Task> = tasks.iter().filter(|t| t.job.is_none()).collect();
        if self.task.as_ref().is_some_and(|k| !own.iter().any(|t| &t.key == k)) {
            self.task = None;
        }
        if self.selected.is_none_or(|id| !rows.iter().any(|job| job["id"] == id)) {
            self.selected = rows.last().and_then(|job| job["id"].as_u64());
            self.reveal = None;
        }
        if rows.is_empty() && self.task.is_none() {
            self.task = own.first().map(|t| t.key.clone());
        }
        let task = own.iter().find(|t| self.task.as_ref() == Some(&t.key)).copied();
        let job = rows.iter().find(|job| task.is_none() && job["id"].as_u64() == self.selected);
        if let Some(job) = job {
            self.log.read(app, job, &mut self.reveal);
        }

        let all: Vec<Entry<'_>> = own.iter().map(|t| Entry::Task(t)).chain(rows.iter().rev().map(Entry::Job)).collect();
        let on = all.iter().position(|e| match e {
            Entry::Task(t) => task.is_some_and(|on| on.key == t.key),
            Entry::Job(j) => job.is_some_and(|on| on["id"] == j["id"]),
        });
        let wide = w >= WIDE;
        let mut picked = None;
        let right = job.map_or(0.0, |job| self.log.tools_width(ui, job));
        bar::pane_tools(ui, w, right, |end| {
            if end == End::Right {
                if let Some(job) = job {
                    self.log.tools(ui, app, job);
                }
                return;
            }
            bar::action_group_spaced(ui, space::word(), |row| {
                let run = Button::new("console-run-job", "Run a job\u{2026}", "Picks one of the jobs, and what it needs").key(Bound::Own("Cmd+R"));
                if row.item(run.natural(ui), |ui| bar::centred(ui, size::button(), || run.show(ui))) {
                    self.form.open();
                }
                let converting = job.and_then(|job| tasks.iter().find(|t| t.job.is_some() && t.job == job["id"].as_u64()));
                if let Some(task) = converting
                    && let Some(tip) = task.cancel
                {
                    let cancel = Button::new("jobs-convert-cancel", "Cancel", tip);
                    let hit = row.item(cancel.natural(ui), |ui| bar::centred(ui, size::button(), || cancel.show(ui)));
                    if hit {
                        app.cancel_work(task);
                    }
                }
                if wide {
                    let count = summary(rows, tasks.len());
                    row.item(ui.calc_text_size(&count)[0].ceil(), |ui| bar::said(ui, &count));
                } else if let Some(on) = on {
                    let words: Vec<String> = all.iter().map(Entry::words).collect();
                    let words: Vec<&str> = words.iter().map(String::as_str).collect();
                    let tip = Tip::new("What ran", "Shows the output of another one");
                    picked = row.item(PICK_W, |ui| Combo::new("output-pick", tip, words[on], PICK_W).bar().choose(ui, &words, on));
                }
            });
        });
        let h = (h - size::PANE_TOOLS).max(1.0);
        if all.is_empty() {
            let hint = "What runs in the background shows here: jobs, imports, light bakes, a level opening";
            feedback::empty(ui, "output-none", Icon::Console, "Nothing has run yet", hint, None, [w, h]);
            return;
        }
        let [x, y] = ui.cursor_screen_pos();
        let mut from = x;
        if wide {
            let list = (w * 0.32).clamp(215.0, 310.0).floor();
            scroll(ui, "##output-list", [list, h], || picked = self.list(ui, app, &all, &tasks, on, focused));
            fill(&theme::paint(), [x + list, y], [x + list + 1.0, y + h], t::LINE);
            from += list + 1.0;
        }
        ui.set_cursor_screen_pos([from, y]);
        let room = [x + w - from, h];
        match (task, job) {
            (Some(task), _) => running(ui, app, task, room),
            (None, Some(job)) => self.log.lines(ui, job, room, focused),
            (None, None) => {}
        }
        match picked.map(|n| &all[n]) {
            Some(Entry::Task(task)) => self.task = Some(task.key.clone()),
            Some(Entry::Job(job)) => self.select_job(job["id"].as_u64().unwrap_or_default(), None),
            None => {}
        }
    }

    /// The list at the left. The one picked.
    fn list(&self, ui: &Ui, app: &mut App, all: &[Entry<'_>], tasks: &[Task], on: Option<usize>, focused: bool) -> Option<usize> {
        let mut picked = None;
        let own = all.iter().filter(|e| matches!(e, Entry::Task(_))).count();
        tight(ui, || {
            for (n, entry) in all.iter().enumerate() {
                if own > 0 && n == 0 {
                    row::group(ui, "Running in the window");
                }
                if own > 0 && n == own {
                    row::group(ui, "Jobs");
                }
                let lit = on == Some(n);
                let hit = match entry {
                    Entry::Task(task) => {
                        let amount = task.amount.text();
                        let note = if amount.is_empty() { "Running" } else { &amount };
                        let line = task.line();
                        let id = format!("task-row-{}", task.key);
                        let hit = Row::new(&id, &task.name).list().icon(Icon::Play).note(note).does(&line).selected(lit, focused).show(ui);
                        under(ui, &hit.at, task.amount.share());
                        hit
                    }
                    Entry::Job(job) => {
                        let id = format!("job-row-{}", job["id"]);
                        let (icon, _) = look(job["state"].as_str().unwrap_or_default());
                        let line = state_line(job);
                        // A running one's step and share are its task's.
                        let task = tasks.iter().find(|t| t.job.is_some() && t.job == job["id"].as_u64());
                        let step = task.map_or("", |t| &t.step);
                        let hit = Row::new(&id, label(job)).list().icon(icon).note(&line).does(step).selected(lit, focused).show(ui);
                        if let Some(_menu) = menu::context(ui, &id, &hit.at)
                            && let Some(path) = job["log_path"].as_str()
                        {
                            file_rows(ui, app, path);
                        }
                        if job["state"] == "running" {
                            under(ui, &hit.at, task.and_then(|t| t.amount.share()));
                        }
                        hit
                    }
                };
                if hit.clicked {
                    picked = Some(n);
                }
            }
        });
        picked
    }
}

/// The progress along the foot of the row just drawn as `on`.
fn under(ui: &Ui, on: &Touch, share: Option<f32>) {
    ui.set_cursor_screen_pos([on.min[0], on.max[1] - 3.0]);
    feedback::progress(ui, on.max[0] - on.min[0], share);
}

/// What can be done with a log file.
pub(super) fn file_rows(ui: &Ui, app: &mut App, path: &str) {
    if MenuRow::new("output-reveal", host_shell::words::show_in_manager()).does("Shows the log file in the Finder").icon(Icon::FolderOpen).show(ui) {
        app.dispatch(Action::RevealPath(path.to_owned()));
    }
    if MenuRow::new("output-path", "Copy path").does("Copies the path of the log file").icon(Icon::Copy).show(ui) {
        super::copy_text(ui, path);
    }
}

/// What runs in the window itself: its step and how far it is. It has no
/// output: what it says is in the Console.
fn running(ui: &Ui, app: &mut App, task: &Task, [w, h]: [f32; 2]) {
    scroll(ui, "##output-task", [w, h], || {
        let [x, y] = ui.cursor_screen_pos();
        let room = (w - 2.0 * space::EDGE).clamp(1.0, size::FORM_W);
        ui.set_cursor_screen_pos([x + space::EDGE, y + space::EDGE]);
        ui.group(|| {
            feedback::message(ui, Level::Info, &task.name, room);
            if !task.step.is_empty() {
                paragraph(ui, &task.step, t::LABEL, room);
            }
            feedback::progress(ui, room, task.amount.share());
            let amount = task.amount.text();
            if !amount.is_empty() {
                paragraph(ui, &amount, t::DIM, room);
            }
            if let Some(tip) = task.cancel {
                let id = if task.key == "open" { "jobs-open-cancel" } else { "jobs-task-cancel" };
                if Button::new(id, "Cancel", tip).show(ui) {
                    app.cancel_work(task);
                }
            }
        });
        end_at(ui, [x, ui.item_rect_max()[1] + space::EDGE]);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_combo_says_the_same_state_and_time_as_the_list() {
        let job = serde_json::json!({"id":7,"label":"Bake","state":"success","started_at":1000,"ended_at":62000});
        assert_eq!(Entry::Job(&job).words(), format!("Bake  {}", state_line(&job)));
        assert_eq!(state_line(&job), "Done \u{b7} 1:01");
    }

    #[test]
    fn the_summary_leaves_out_what_there_is_none_of() {
        let rows = [serde_json::json!({"state":"failed"}), serde_json::json!({"state":"success"})];
        assert_eq!(summary(&rows, 1), "1 running, 1 failed, 2 in all");
        assert_eq!(summary(&[], 0), "");
    }
}
