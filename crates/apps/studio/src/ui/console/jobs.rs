//! The Jobs drawer's history: each job one drawer row
//! (`controls::drawer::Row`) with its state's glyph, its name, its state
//! and time at the right, and a sweep along its foot while it runs.
use dear_imgui_rs::Ui;
use serde_json::Value;

use crate::theme::{self, icon};
use crate::ui::controls::drawer;
use crate::app::App;
use crate::app::activity::Task;

/// The tone, word and glyph of a job state.
pub(super) fn look(state: &str) -> ([f32; 4], &'static str, &'static str) {
    match state {
        "running" => (theme::ACCENT, "Running", icon::RUN),
        "success" => (theme::OK, "Done", icon::CHECK),
        "failed" => (theme::ERROR, "Failed", icon::ALERT),
        "stopped" | "cancelled" => (theme::WARN, "Stopped", icon::STOP),
        _ => (theme::DIM, "Queued", icon::LOG),
    }
}

/// With no separate history column the selector also carries elapsed time.
pub(super) fn summary(job: &Value) -> String {
    let (_, state, _) = look(job["state"].as_str().unwrap_or_default());
    let label = job["label"].as_str().unwrap_or_default();
    format!("#{}  {label} · {state} · {}", job["id"], time_of(job, now_ms()))
}

/// The state and time a job's row shows at its right: `Done · 1:01`.
pub(super) fn state_line(job: &Value) -> String {
    let (_, state, _) = look(job["state"].as_str().unwrap_or_default());
    format!("{state} \u{b7} {}", time_of(job, now_ms()))
}

/// `m:ss` of a span in milliseconds.
fn clock(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The time a job shows: how long it has run, or how long it took.
fn time_of(job: &Value, now: u64) -> String {
    let start = job["started_at"].as_u64().unwrap_or_default();
    let end = job["ended_at"].as_u64().filter(|&e| e > 0).unwrap_or(now);
    clock(end.saturating_sub(start))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

/// A monitored job, newest first. Its click shows its output beside the
/// list. A running one's `task` (`App::activity`) fills its foot bar to
/// its share and names its step on hover; without a share it sweeps.
pub(super) fn job_row(ui: &Ui, job: &Value, selected: bool, task: Option<&Task>) -> bool {
    let id = job["id"].as_u64().unwrap_or_default();
    let state = job["state"].as_str().unwrap_or_default();
    let label = job["label"].as_str().unwrap_or_default();
    let (tone, word, glyph) = look(state);
    let line = state_line(job);
    let mut tip = format!("#{id}  {label} · {line}");
    if let Some(t) = task.filter(|t| !t.step.is_empty()) {
        tip.push_str(&format!("\n{}", t.step));
    }
    let row_id = format!("{label}###job-row-{id}");
    let row = drawer::Row::new(&row_id, label)
        .glyph(glyph, tone)
        .meta(&line, if state == "failed" { theme::ERROR } else { theme::FAINT })
        .selected(selected)
        .tip(&tip);
    let row = if word == "Running" { row.progress(task.and_then(|t| t.amount.share())) } else { row };
    row.draw(ui).clicked
}

/// A task running inside Studio (a level opening, the disc read, the
/// tag library's build): one row under **Running in Studio**, its share
/// or count at the right and its bar along its foot. Its click shows it
/// beside the list.
pub(super) fn task_row(ui: &Ui, task: &Task, selected: bool) -> bool {
    let amount = task.amount.text();
    let meta = if amount.is_empty() { "Running".to_owned() } else { amount };
    let row_id = format!("{}###task-row-{}", task.name, task.key);
    let tip = task.line();
    drawer::Row::new(&row_id, &task.name)
        .glyph(icon::RUN, theme::ACCENT)
        .meta(&meta, theme::FAINT)
        .selected(selected)
        .tip(&tip)
        .progress(task.amount.share())
        .draw(ui)
        .clicked
}

/// A picked Studio task beside the list: its name, its step, a bar the
/// pane's width with its share or count, and **Cancel** for a level
/// opening. It has no log: its lines are in the Console.
pub(super) fn task_view(ui: &Ui, app: &mut App, task: &Task) {
    drawer::head(ui, &task.name, None).end();
    if !task.step.is_empty() {
        crate::ui::controls::note(ui, &task.step, Some(theme::DIM));
    }
    let [x, y] = ui.cursor_screen_pos();
    let w = (ui.content_region_avail()[0] - drawer::GAP).max(1.0);
    let amount = task.amount.text();
    let aw = if amount.is_empty() { 0.0 } else { ui.calc_text_size(&amount)[0] + drawer::GAP };
    let cy = y + ui.text_line_height() * 0.5;
    drawer::bar(ui, [x, cy - 2.0], [x + w - aw, cy + 2.0], task.amount.share());
    if !amount.is_empty() {
        theme::paint().add_text([x + w - aw + drawer::GAP, y], theme::ACCENT_BRIGHT, &amount);
    }
    ui.dummy([w, ui.text_line_height() + 6.0]);
    if task.key == "open" && crate::ui::controls::ghost(ui, "Cancel", "jobs-open-cancel") {
        app.cancel_load();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn compact_job_history_uses_the_same_state_and_time_as_the_list() {
        let job = serde_json::json!({"id":7,"label":"Bake","state":"success","started_at":1000,"ended_at":62000});
        assert_eq!(super::summary(&job), "#7  Bake · Done · 1:01");
    }
}
