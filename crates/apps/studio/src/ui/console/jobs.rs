//! The Jobs drawer's history: each job one drawer row
//! (`controls::drawer::Row`) with its state's glyph, its name, its state
//! and time at the right, and a sweep along its foot while it runs.
use dear_imgui_rs::Ui;
use serde_json::Value;

use crate::theme::{self, icon};
use crate::ui::controls::drawer;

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
/// list.
pub(super) fn job_row(ui: &Ui, job: &Value, selected: bool) -> bool {
    let id = job["id"].as_u64().unwrap_or_default();
    let state = job["state"].as_str().unwrap_or_default();
    let label = job["label"].as_str().unwrap_or_default();
    let (tone, word, glyph) = look(state);
    let line = state_line(job);
    let tip = format!("#{id}  {label} · {line}");
    let row_id = format!("{label}###job-row-{id}");
    let row = drawer::Row::new(&row_id, label)
        .glyph(glyph, tone)
        .meta(&line, if state == "failed" { theme::ERROR } else { theme::FAINT })
        .selected(selected)
        .tip(&tip);
    let row = if word == "Running" { row.progress(None) } else { row };
    row.draw(ui).clicked
}

#[cfg(test)]
mod tests {
    #[test]
    fn compact_job_history_uses_the_same_state_and_time_as_the_list() {
        let job = serde_json::json!({"id":7,"label":"Bake","state":"success","started_at":1000,"ended_at":62000});
        assert_eq!(super::summary(&job), "#7  Bake · Done · 1:01");
    }
}
