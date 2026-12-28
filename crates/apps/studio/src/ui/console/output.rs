//! The Output pane (docs/apps/studio/frame-content.md, "The panes at the
//! foot"): what runs inside the window (a level opening, the disc read)
//! and every job, newest first, beside the picked one's lines. In a narrow
//! pane the list is one combo.

use dear_imgui_rs::{Key, MouseButton, Ui};
use serde_json::Value;

use super::ConsoleUi;
use crate::app::activity::Task;
use crate::app::{Action, App};
use crate::theme;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::card::{Shown, cover_uv};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Combo;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{self, Area, Dock, Edge, Len, Pad, Stick};
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::pane::Splitter;
use crate::ui::kit::row::{self, Column, Row, TableRow};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{self, Touch, tight};
use crate::ui::kit::words::{self, paragraph};
use crate::ui::map_list::MapListUi;
use crate::viewport::Gpu;

/// Narrower than this, the list is a combo among the tools.
const WIDE: f32 = size::DIALOG_REPORT;
const PICK_W: f32 = size::LEFT.0;
const JOBS_W: f32 = 228.0;
const FILTER_W: f32 = 128.0;
const PREVIEW_W: f32 = 300.0;
const STEP_TIME: f32 = 44.0;
const STEP_ICON: f32 = 14.0;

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
    pub(in crate::ui) fn output_status_hint(&self, app: &App) -> Option<&'static str> {
        let job = self.selected.filter(|_| self.task.is_none())?;
        app.light_bake.run(job).filter(|_| app.jobs.running().any(|(id, ..)| id == job))?;
        Some("Closing Output leaves the bake running.")
    }

    pub(in crate::ui) fn output(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        if app.jobs.reveal.is_some() || app.jobs.focus.is_some() { self.output_filter = 0; }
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
        self.panes(ui, app, [w, h], focused, gpu, pictures);
        // Over the pane, so it stays open while the pane's own parts change.
        if let Some(id) = self.form.draw(ui, app) {
            self.output_filter = 0;
            self.select_job(id, None);
        }
    }

    fn panes(&mut self, ui: &Ui, app: &mut App, [w, h]: [f32; 2], focused: bool, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        let mut jobs = app.jobs.list();
        if let Some(rows) = jobs.as_array_mut() {
            rows.retain(|job| match self.output_filter {
                1 => job["state"] == "running", 2 => job["state"] == "failed", _ => true,
            });
        }
        let rows = jobs.as_array().map(Vec::as_slice).unwrap_or_default();
        // Everything running (`App::activity`): the jobs take their share
        // from it, the rest run in the window itself.
        let tasks = app.activity();
        let own: Vec<&Task> = tasks.iter().filter(|t| t.job.is_none() && self.output_filter != 2).collect();
        if self.task.as_ref().is_some_and(|k| !own.iter().any(|t| &t.key == k)) {
            self.task = None;
        }
        if self.selected.is_none_or(|id| !rows.iter().any(|job| job["id"] == id)) {
            self.selected = rows.last().and_then(|job| job["id"].as_u64());
            self.reveal = None;
            self.raw_log = false;
            self.enlarged = false;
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
        let current_task = job.and_then(|job| tasks.iter().find(|t| t.job.is_some() && t.job == job["id"].as_u64()));
        let wide = w >= WIDE;
        let mut picked = None;
        let steps = job.is_some_and(|j| j["key"] == crate::app::jobs::BAKE_LIGHTMAPS)
            && self.log.lines.iter().any(|l| l["step"]["name"].is_string());
        let toggle = Button::new("output-log-view", if self.raw_log { "Steps" } else { "Open log" }, "Switches between the bake steps and the full output");
        let right = if steps { toggle.natural(ui) } else { 0.0 } + job.map_or(0.0, |job| self.log.tools_width(ui, job));
        let mut dock = Dock::new(ui, Area::here(ui, [w, h]));
        dock.top(size::PANE_TOOLS, |bar| bar::pane_bar(ui, "output-tools", bar.paint(t::WINDOW).width(), right, |end, _| {
            if end == End::Right {
                if steps {
                    if bar::centred(ui, size::BUTTON, || toggle.show(ui)) {
                        self.raw_log = !self.raw_log;
                    }
                    bar::next(ui);
                }
                if let Some(job) = job {
                    self.log.tools(ui, app, job, current_task);
                }
                return;
            }
            let run = Button::new("console-run-job", "Run a job\u{2026}", "Picks one of the jobs, and what it needs").icon(Icon::Play).key(Bound::Own("Cmd+R"));
            if bar::centred(ui, size::button(), || run.show(ui)) {
                self.form.open();
            }
            if wide || self.output_filter != 0 || on.is_none() {
                bar::gap(ui);
                let choices = ["All jobs", "Running", "Failed"];
                let tip = Tip::new("Jobs", "Shows all jobs, running work or failures");
                let choose = Combo::new("output-filter", tip, choices[self.output_filter], FILTER_W).bar()
                    .choose_with_footer(ui, &choices, self.output_filter, |width| {
                        let count = summary(rows, tasks.len());
                        if !count.is_empty() {
                            words::paragraph(ui, &count, t::DIM, width);
                        }
                    });
                if let Some(to) = choose {
                    self.output_filter = to;
                }
            }
            if !wide && let Some(on) = on {
                bar::next(ui);
                let words: Vec<String> = all.iter().map(Entry::words).collect();
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                let tip = Tip::new("What ran", "Shows the output of another one");
                if let Some(to) = Combo::new("output-pick", tip, words[on], PICK_W).bar().choose(ui, &words, on) {
                    picked = Some(to);
                }
            }
        }));
        if all.is_empty() {
            dock.fill(|room| {
                if self.output_filter != 0 {
                    if feedback::empty(ui, "output-filtered", Icon::Filter, "No matching jobs", "Choose another filter to see more", Some(("All jobs", "Clears the filter")), room.size()) {
                        self.output_filter = 0;
                    }
                } else {
                    let hint = "What runs in the background shows here: jobs, imports, light bakes, a level opening";
                    feedback::empty(ui, "output-none", Icon::Console, "Nothing has run yet", hint, None, room.size());
                }
            });
            return;
        }
        if wide {
            let ends = [size::LEVEL_CARD, (w - PREVIEW_W).min(size::LEFT.1[1])];
            let preferred = if self.output_width > 0.0 { self.output_width } else { JOBS_W };
            let mut list = preferred.clamp(ends[0], ends[1].max(ends[0]));
            dock.left(Len::Is(list), |list| {
                list.scroll(ui, "##output-list", |column| {
                    column.put(|_| picked = self.list(ui, app, &all, &tasks, on, focused));
                });
            });
            dock.left(Len::Is(size::PANE_GAP), |gap| {
                let splitter = Splitter { id: "output-divider", upright: true, length: gap.height(), after: false, usual: &[JOBS_W], ends };
                if splitter.show(ui, &mut list) {
                    self.output_width = list;
                }
            });
        }
        dock.fill(|room| match (task, job) {
            (Some(task), _) => running(ui, app, task, room),
            (None, Some(job)) if steps && !self.raw_log => self.steps(ui, app, job, room, gpu, pictures),
            (None, Some(job)) => self.log.lines(ui, job, room.size(), focused),
            (None, None) => {}
        });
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
                if n == own {
                    row::group(ui, "Jobs");
                }
                let lit = on == Some(n);
                let hit = match entry {
                    Entry::Task(task) => {
                        let amount = task.amount.text();
                        let note = if amount.is_empty() { "Running" } else { &amount };
                        let line = task.line();
                        let id = format!("task-row-{}", task.key);
                        let hit = Row::new(&id, &task.name).icon(Icon::Play).subtitle(&task.step)
                            .note(note).does(&line).selected(lit, focused).show(ui);
                        under(ui, &hit.at, task.amount.share());
                        hit
                    }
                    Entry::Job(job) => {
                        let id = format!("job-row-{}", job["id"]);
                        let state = job["state"].as_str().unwrap_or_default();
                        let icon = if state == "running" && job["key"] == crate::app::jobs::BAKE_LIGHTMAPS {
                            Icon::Light
                        } else {
                            look(state).0
                        };
                        let line = state_line(job);
                        // A running one's step and share are its task's.
                        let task = tasks.iter().find(|t| t.job.is_some() && t.job == job["id"].as_u64());
                        let step = task.map_or("", |t| &t.step);
                        let failed = job["reason"].as_str();
                        let map = job["id"].as_u64().and_then(|id| app.light_bake.run(id)).map(|r| r.ask.map.as_str());
                        let subtitle = failed.map(|_| "Could not finish").or(map).unwrap_or(step);
                        let subtitle = crate::ui::kit::lines::short_paths(subtitle);
                        let amount = task.map(|t| t.amount.text()).filter(|s| !s.is_empty());
                        let end = amount.unwrap_or_else(|| {
                            if state == "success" && let (Some(start), Some(end)) = (job["started_at"].as_u64(), job["ended_at"].as_u64()) {
                                return format!("{} s", end.saturating_sub(start) / 1000);
                            }
                            line.clone()
                        });
                        let detail = if step.is_empty() { line } else { format!("{line}\n{step}") };
                        let hit = Row::new(&id, label(job)).icon(icon).subtitle(&subtitle).note(&end)
                            .does(failed.unwrap_or(&detail)).selected(lit, focused).show(ui);
                        if let Some(_menu) = menu::context(ui, &id, &hit.at)
                        {
                            if MenuRow::new("open-job", "Open log").does("Shows the job's full output").show(ui) {
                                if let Some(id) = job["id"].as_u64() { app.jobs.reveal = Some((id, job["last_seq"].as_u64().unwrap_or(1))); }
                            }
                            if job["state"] == "running" && MenuRow::new("stop-row", "Stop").does("Stops this job").show(ui)
                                && let Some(id) = job["id"].as_u64() && let Err(why) = app.jobs.stop(id) { app.error(why); }
                            if let Some(path) = job["log_path"].as_str() { file_rows(ui, app, path); }
                        }
                        if job["state"] == "running" {
                            under(ui, &hit.at, task.and_then(|t| t.amount.share()));
                        }
                        hit
                    }
                };
                if hit.clicked || hit.opened || (hit.at.focused && (ui.is_key_pressed(Key::UpArrow) || ui.is_key_pressed(Key::DownArrow))) {
                    picked = Some(n);
                }
            }
        });
        picked
    }
}

/// The progress along the foot of the row just drawn as `on`.
fn under(ui: &Ui, on: &Touch, share: Option<f32>) {
    feedback::progress_at(ui, [on.min[0], on.max[1] - space::FIELD], on.max, share);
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
fn running(ui: &Ui, app: &mut App, task: &Task, room: Area) {
    room.scroll(ui, "##output-task", |column| {
        column.inset(Pad::all(space::edge()), |column| {
            column.put(|w| feedback::message(ui, Level::Info, &task.name, w.min(size::FORM_W)));
            if !task.step.is_empty() {
                column.put(|w| paragraph(ui, &task.step, t::LABEL, w.min(size::FORM_W)));
            }
            column.put(|w| feedback::progress(ui, w.min(size::FORM_W), task.amount.share()));
            let amount = task.amount.text();
            if !amount.is_empty() {
                column.put(|w| paragraph(ui, &amount, t::DIM, w.min(size::FORM_W)));
            }
            if let Some(tip) = task.cancel {
                let id = if task.key == "open" { "jobs-open-cancel" } else { "jobs-task-cancel" };
                if column.put(|_| Button::new(id, "Cancel", tip).show(ui)) {
                    app.cancel_work(task);
                }
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_button_opens_the_job_form_with_an_empty_history() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::script::{Button as Mouse, Step};
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1440.0, 900.0], 1.0).unwrap();
        let mut app = App::new();
        app.leave_home();
        app.frame.drawer = Some(crate::app::frame::Drawer::Jobs);
        for _ in 0..4 { h.frame(&mut app, 1.0/60.0).unwrap(); }
        h.step(&mut app, &Step::Click("###console-run-job".into(), Mouse::Left)).unwrap();
        for _ in 0..3 { h.frame(&mut app, 1.0/60.0).unwrap(); }
        assert!(app.jobs.list().as_array().unwrap().is_empty());
        assert!(h.scene.find("###job-kind").is_ok());
    }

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

impl ConsoleUi {
    fn steps(&mut self, ui: &Ui, app: &mut App, job: &Value, room: Area, gpu: &mut Gpu<'_>, pictures: &mut MapListUi) {
        let id = job["id"].as_u64().unwrap_or_default();
        let map = app.light_bake.run(id).map(|r| r.ask.map.clone());
        let shown = map.as_deref().and_then(|map| preview(app, id, map, &self.log.lines, gpu, pictures));
        let mut dock = Dock::new(ui, room);
        if let Some((picture, title, area, sheet)) = shown.filter(|_| room.width() >= size::FORM_W) {
            let width = if self.enlarged { Len::Is(room.width()) } else { Len::Part { share: 0.5, least: 0.0, most: PREVIEW_W } };
            let stage = crate::ui::kit::stage::Stage {
                id: "output-preview", picture: Some(picture.0), icon: Icon::Light,
                tip: Tip::new(&title, "Click or press Space to change the picture size"),
                words: "", busy: false,
            };
            dock.right(width, |preview| {
                let (a, b) = preview.stick(Stick::Left, [1.0, preview.height()]).corners();
                touch::fill(&theme::paint(), a, b, t::LINE);
                let mut preview = Dock::new(ui, preview.pad(Pad::all(space::edge())));
                preview.gap(space::FIELD);
                let caption = preview.cut(Edge::Bottom, Len::Is(size::FIELD));
                let link = Button::new("output-show-bake", "Show in Lightmaps", &title).tone(crate::ui::kit::button::Tone::Link);
                let link_w = link.natural(ui);
                preview.fill(|canvas| {
                    let hit = if self.enlarged {
                        let scale = (canvas.width() / picture.1[0].max(1) as f32).min(canvas.height() / picture.1[1].max(1) as f32);
                        let shown_size = picture.1.map(|d| (d as f32 * scale).max(1.0));
                        canvas.stick(Stick::TopLeft, shown_size).draw(ui, |area| stage.show(ui, area.size()))
                    } else {
                        let (from, to) = cover_uv(picture.1, canvas.size(), [0.5; 2]);
                        Some(stage.show_part(ui, canvas.size(), &[], [from, to]))
                    };
                    if hit.is_some_and(|hit| hit.touch.clicked || hit.touch.key(ui, Key::Space)) {
                        self.enlarged = !self.enlarged;
                    }
                });
                caption.draw(ui, |caption| {
                    layout::across(ui, caption.size(), &[Len::REST, Len::Is(link_w)], space::word(), |n, cell| {
                        if n == 0 {
                            let ([x, y], _) = cell.corners();
                            touch::text(ui, &theme::paint(), x, y, cell.height(), cell.width(), t::TEXT, &title);
                        } else if link.show(ui) {
                            app.light_bake.dialog.inspect = map.clone().map(|m| (m, area, sheet));
                            app.open_tool_page(crate::app::shell::LinkPage::GenerateLightmaps);
                        }
                    });
                });
            });
        }
        let started = job["started_at"].as_u64().unwrap_or_default();
        let steps: Vec<_> = self.log.lines.iter().filter(|l| l["step"]["name"].is_string()).collect();
        let running = job["state"] == "running";
        let latest = self.log.lines.iter().rev().map(|line| &line["step"]).find(|step| step["percent"].is_number());
        let task = app.light_bake.queue.items.iter().find(|i| i.job == Some(id));
        let percent = task.map(|item| u64::from(item.percent)).or_else(|| latest.and_then(|step| step["percent"].as_u64()));
        let left = latest.and_then(|step| step["left_s"].as_f64()).filter(|left| *left > 0.0);
        let share = percent.map(|percent| percent as f32 / 100.0);
        let mut reveal = None;
        dock.rest().pad(Pad::sides(space::edge(), 0.0)).scroll(ui, "##output-steps", |column| column.put(|width| {
            let heading = map.as_deref().unwrap_or_else(|| label(job));
            let amount = match (running, percent, left) {
                (true, Some(percent), Some(left)) => format!("About {left:.0} s left   {percent}%"),
                (_, Some(percent), _) => format!("{percent}%"),
                _ => state_line(job),
            };
            let amount_w = ui.calc_text_size(&amount)[0].ceil() + 2.0 * space::edge();
            layout::across(ui, [width, size::BAND], &[Len::REST, Len::Is(amount_w)], 0.0, |n, cell| {
                let (at, _) = cell.corners();
                let column = Column { title: "", width: cell.width(), right: n == 1 };
                let _bold = (n == 0).then(|| words::push_bold(ui));
                let (words, ink) = if n == 0 { (heading, t::TEXT) } else { (amount.as_str(), t::LABEL) };
                row::cell(ui, &column, at, cell.width(), cell.height(), ink, words);
            });
            if running {
                tight(ui, || feedback::progress(ui, width, share));
            }
            tight(ui, || {
                for (n,line) in steps.iter().enumerate() {
                    let elapsed = line["at"].as_u64().unwrap_or(started).saturating_sub(started) / 1000;
                    let elapsed = format!("{:02}:{:02}", elapsed / 60, elapsed % 60);
                    let step = &line["step"];
                    let counts = step["done"].as_u64().zip(step["total"].as_u64());
                    let name = counts.map_or_else(|| step["name"].as_str().unwrap_or_default(), |_| "Write lightmap sheets");
                    let detail = match (counts, step["area"].as_u64()) {
                        (Some((done, total)), _) => format!("{done} of {total}"),
                        (None, Some(area)) => format!("Area {}", area + 1),
                        (None, None) => String::new(),
                    };
                    let last = n + 1 == steps.len();
                    let icon = match (last, running) {
                        (false, _) => Icon::Done,
                        (true, true) => Icon::Clock,
                        (true, false) => look(job["state"].as_str().unwrap_or_default()).0,
                    };
                    let row = TableRow::Standard;
                    let detail_w = (ui.calc_text_size(&detail)[0].ceil() + 2.0 * space::edge()).min(width * 0.25);
                    let column = Column { title: "", width: 0.0, right: false };
                    let full = format!("{elapsed}    {name}");
                    let tip = Tip::new(&full, "Opens this step in the log").note(&detail);
                    let at = row.drawn(ui, &format!("output-step-{n}"), &tip, &[column], false, false, |_, at, w, ink| {
                        let parts = [Len::Is(STEP_TIME + space::WORD), Len::Is(STEP_ICON + space::WORD), Len::REST, Len::Is(detail_w)];
                        let cells = Area::new(at, [w, row.height()]).columns(&parts, 0.0);
                        for (n, cell) in cells.into_iter().enumerate().filter(|(_, cell)| !cell.is_empty()) {
                            let (at, _) = cell.corners();
                            if n == 1 {
                                if cell.width() >= STEP_ICON + space::WORD {
                                    let [x, y] = at;
                                    icon::draw_at(ui, icon, [x + space::WORD, touch::mid(y, row.height(), STEP_ICON)], STEP_ICON, 1.0);
                                }
                            } else {
                                let column = Column { right: n == 3, ..column };
                                let words = [&elapsed, "", name, &detail][n];
                                row::cell(ui, &column, at, cell.width(), cell.height(), if n == 2 { ink } else { t::DIM }, words);
                            }
                        }
                    });
                    crate::ui::interact::copy_row(ui, &[&full]);
                    let [x, bottom] = [at.min[0], at.max[1]];
                    touch::fill(&theme::paint(), [x, bottom - 1.0], at.max, t::CELL_LINE);
                    if at.clicked || at.key(ui, Key::Enter) || at.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                        reveal = line["seq"].as_u64();
                    }
                }
            });
        }));
        if reveal.is_some() { self.select_job(id, reveal); }
    }
}

fn preview(app: &mut App, id: u64, map: &str, lines: &[Value], gpu: &mut Gpu<'_>, pictures: &mut MapListUi) -> Option<(Shown, String, Option<u16>, Option<usize>)> {
    let area = lines.iter().rev().find_map(|l| l["step"]["area"].as_u64()).and_then(|v| v.try_into().ok());
    if let Some(page) = app.jobs.bake_pages(id).rev().find(|p| p.picture.is_some())
        && let Some(pic) = &page.picture
        && let Some(tex) = pictures.picture(gpu, "output-light", pic) {
        return Some(((tex,[pic.width, pic.height]),
            format!("{map}, area {}, sheet {} of {}", page.area+1, page.done, page.total), Some(page.area), Some(page.index)));
    }
    let latest = lines.iter().rev().find(|l| l["step"]["preview"] == true);
    if let Some(bsp) = latest.and_then(|l| l["step"]["area"].as_u64())
        && let Some(b) = app.lightmaps_on_disk(map).into_iter().find(|b| u64::from(b.bsp) == bsp)
        && let Some(pic) = app.lightmaps_view.thumb(&b.bundle)
        && let Some(tex) = pictures.picture(gpu, "output-light", &pic) {
        return Some(((tex,[pic.width, pic.height]),format!("{map}, baked light for area {}", bsp+1), Some(b.bsp), None));
    }
    let catalog = app.level_catalog("");
    let pic = catalog.tabs.iter().flat_map(|t| &t.groups).flat_map(|g| &g.entries)
        .find(|e| e.stem.eq_ignore_ascii_case(map) && e.picture.is_some())?.picture?;
    let tex = pictures.picture(gpu, "output-level", pic)?;
    Some(((tex,[pic.width,pic.height]), format!("{map}, level picture"), area, None))
}
