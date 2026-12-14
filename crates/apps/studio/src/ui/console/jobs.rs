//! The Jobs drawer’s history. Each job has one row with its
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

/// With no separate history column the selector also carries elapsed time.
pub(super) fn summary(job: &Value) -> String {
    let (_, state) = pill(job["state"].as_str().unwrap_or_default());
    let label = job["label"].as_str().unwrap_or_default();
    format!("#{}  {label} · {state} · {}", job["id"], time_of(job, now_ms()))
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

/// A monitored job, newest first. Its click selects the output on the right.
pub(super) fn job_row(ui: &Ui, job: &Value, selected: bool) -> bool {
    let id = job["id"].as_u64().unwrap_or_default();
    let state = job["state"].as_str().unwrap_or_default();
    let label = job["label"].as_str().unwrap_or_default();
    let time = time_of(job, now_ms());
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
    let (colour, word) = pill(state);
    let badge = theme::pill_at(ui, [x + PAD, y + (ROW - theme::pill_h()) * 0.5], colour, word);
    let at = x + PAD * 2.0 + badge;
    let time_w = ui.calc_text_size(&time)[0];
    let room = (x + width - PAD - time_w - PAD - at).max(0.0);
    let shown = crate::ui::controls::fit_text(ui, label, room);
    let top = y + (ROW - ui.text_line_height()) * 0.5;
    dl.add_text([at, top], theme::TEXT, &shown);
    dl.add_text([x + width - PAD - time_w, top], theme::FAINT, &time);
    if state == "running" {
        // No fraction is known: a bar sweeps along the row's foot.
        let span = width * BAR_SHARE;
        let phase = (ui.time() * 0.6).fract() as f32;
        let left = x + (width + span) * phase - span;
        let (a, b) = (left.max(x), (left + span).min(x + width));
        if b > a {
            dl.add_rect([a, y + ROW - BAR_H], [b, y + ROW], theme::ACCENT).filled(true).build();
        }
    }
    if hovered {
        ui.set_item_tooltip(format!("#{id}  {label} · {word} · {time}"));
    }
    clicked
}

#[cfg(test)]
mod tests {
    #[test]
    fn compact_job_history_uses_the_same_state_and_time_as_the_list() {
        let job = serde_json::json!({"id":7,"label":"Bake","state":"success","started_at":1000,"ended_at":62000});
        assert_eq!(super::summary(&job), "#7  Bake · Done · 1:01");
    }
}
