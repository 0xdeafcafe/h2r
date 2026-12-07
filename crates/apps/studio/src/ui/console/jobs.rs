//! The Console's jobs list: the Shell, then each job as one row with its
//! status pill, its name and its time, and a thin moving bar while it runs.
use dear_imgui_rs::Ui;
use serde_json::Value;

use crate::theme;

/// A row's height and its inset, points.
const ROW: f32 = 26.0;
const PAD: f32 = 6.0;
/// The running bar: its height, and the share of the row it spans.
const BAR_H: f32 = 2.0;
const BAR_SHARE: f32 = 0.3;

/// The pill's colour and word for a job state.
fn pill(state: &str) -> ([f32; 4], &'static str) {
    match state {
        "running" => (theme::ACCENT, "Running"),
        "success" => (theme::OK, "Done"),
        "failed" => (theme::ERROR, "Failed"),
        "stopped" | "cancelled" => (theme::WARN, "Stopped"),
        _ => (theme::DIM, "Queued"),
    }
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

/// One row: `state` is `None` for the Shell. Whether it was clicked.
fn row(ui: &Ui, id: &str, selected: bool, label: &str, state: Option<&str>, time: &str, running: bool) -> bool {
    let width = ui.content_region_avail()[0].max(1.0);
    let [x, y] = ui.cursor_screen_pos();
    let clicked = ui.invisible_button(format!("##job-row-{id}"), [width, ROW]);
    let hovered = ui.is_item_hovered();
    let dl = theme::paint();
    if selected {
        dl.add_rect([x, y], [x + width, y + ROW], theme::SELECT).rounding(theme::CONTROL_R).filled(true).build();
    } else if hovered {
        dl.add_rect([x, y], [x + width, y + ROW], theme::HOVER).rounding(theme::CONTROL_R).filled(true).build();
    }
    let mut at = x + PAD;
    if let Some(state) = state {
        let (colour, word) = pill(state);
        at += theme::pill_at(ui, [at, y + (ROW - theme::pill_h()) * 0.5], colour, word) + PAD;
    }
    let time_w = ui.calc_text_size(time)[0];
    let room = (x + width - PAD - time_w - PAD - at).max(0.0);
    let shown = crate::ui::controls::fit_text(ui, label, room);
    let top = y + (ROW - ui.text_line_height()) * 0.5;
    dl.add_text([at, top], theme::TEXT, &shown);
    dl.add_text([x + width - PAD - time_w, top], theme::FAINT, time);
    if running {
        // No fraction is known: a bar sweeps along the row's foot.
        let span = width * BAR_SHARE;
        let phase = (ui.time() * 0.6).fract() as f32;
        let left = x + (width + span) * phase - span;
        let (a, b) = (left.max(x), (left + span).min(x + width));
        if b > a {
            dl.add_rect([a, y + ROW - BAR_H], [b, y + ROW], theme::ACCENT).filled(true).build();
        }
    }
    if hovered && shown != label {
        ui.set_item_tooltip(label);
    }
    clicked
}

/// The Shell's row. Whether it was clicked.
pub(super) fn shell_row(ui: &Ui, selected: bool) -> bool {
    row(ui, "shell", selected, "Shell", None, "", false)
}

/// A job's row. Whether it was clicked.
pub(super) fn job_row(ui: &Ui, job: &Value, selected: bool) -> bool {
    let id = job["id"].as_u64().unwrap_or_default();
    let state = job["state"].as_str().unwrap_or_default();
    let label = format!("#{id}  {}", job["label"].as_str().unwrap_or_default());
    let running = state == "running";
    row(ui, &id.to_string(), selected, &label, Some(state), &time_of(job, now_ms()), running)
}
