//! The selected job's output. Pull new lines by sequence and follow them
//! while scrolled to the end. Problems can request a specific line.

use std::ffi::CString;

use dear_imgui_rs::{ListClipper, Ui, WindowFlags};
use serde_json::Value;

use crate::app::App;
use crate::theme::{self, Fonts};

/// A log row's height, the time column's width and the glyph column's, points.
const ROW: f32 = 22.0;
const TIME: f32 = 44.0;
const GLYPH: f32 = 16.0;

#[derive(Default)]
pub(super) struct Stream {
    id: Option<u64>,
    lines: Vec<Value>,
    highlight: Option<u64>,
    saved: Option<Vec<Value>>,
    error: Option<String>,
}

impl Stream {
    pub fn draw(
        &mut self,
        ui: &Ui,
        app: &mut App,
        job: &Value,
        reveal: &mut Option<u64>,
        fonts: &Fonts,
    ) {
        let id = job["id"].as_u64().expect("job id");
        let switched = self.id != Some(id);
        if switched {
            self.id = Some(id);
            self.lines.clear();
            self.highlight = None;
            self.saved = None;
            self.error = None;
        }
        let after = self
            .lines
            .last()
            .and_then(|v| v["seq"].as_u64())
            .unwrap_or(0);
        let changed = job["last_seq"].as_u64().is_some_and(|seq| seq > after);
        if changed {
            match app.jobs.log(id, after) {
                Ok(mut batch) => {
                    let first = batch["first"].as_u64().unwrap_or(0);
                    self.lines
                        .retain(|v| v["seq"].as_u64().is_some_and(|seq| seq >= first));
                    if let Some(lines) = batch["lines"].as_array_mut() {
                        self.lines.append(lines);
                    }
                }
                Err(why) => self.error = Some(why),
            }
        }

        let requested = reveal.take();
        if let Some(seq) = requested {
            self.highlight = Some(seq);
            self.saved = None;
            self.error = None;
            if !self.lines.iter().any(|line| line["seq"] == seq) {
                match app.jobs.saved_context(id, seq) {
                    Ok(lines) => self.saved = Some(lines),
                    Err(why) => self.error = Some(why),
                }
            }
        }

        let label = job["label"].as_str().unwrap_or_default();
        let state = job["state"].as_str().unwrap_or_default();
        let elapsed = if state == "running" {
            let start = job["started_at"].as_u64().unwrap_or_default();
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis();
            let secs = now.saturating_sub(start.into()) / 1000;
            format!("  {}:{:02}", secs / 60, secs % 60)
        } else {
            String::new()
        };
        // The head fits the pane with the buttons after it; the whole line
        // is its tooltip.
        let head = format!("{label}  ·  {state}{elapsed}");
        let pad = 2.0 * ui.clone_style().frame_padding()[0] + ui.clone_style().item_spacing()[0];
        let buttons: f32 = ["Stop", "Show recent output", "Copy", "Open log"]
            .iter()
            .map(|word| ui.calc_text_size(word)[0] + pad)
            .sum();
        let room = (ui.content_region_avail()[0] - buttons).max(60.0);
        let shown = crate::ui::controls::fit_text(ui, &head, room);
        ui.text(&shown);
        if shown != head {
            ui.set_item_tooltip(&head);
        }
        if state == "running" {
            ui.same_line();
            if crate::ui::controls::ghost(ui, "Stop", "stop")
                && let Err(why) = app.jobs.stop(id)
            {
                self.error = Some(why);
            }
        }
        let mut resume = false;
        if self.saved.is_some() {
            ui.same_line();
            if crate::ui::controls::ghost(ui, "Show recent output", "show-recent-output") {
                self.saved = None;
                self.highlight = None;
                resume = true;
            }
        }
        let displayed = self.saved.as_deref().unwrap_or(&self.lines);
        ui.same_line();
        if crate::ui::controls::ghost(ui, "Copy", "copy") {
            let text = displayed
                .iter()
                .filter_map(|row| row["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n");
            if let Ok(text) = CString::new(text.replace('\0', " ")) {
                // SAFETY: the UI context is active and the call copies the C string.
                unsafe { dear_imgui_rs::sys::igSetClipboardText(text.as_ptr()) };
            }
        }
        if let Some(path) = job["log_path"].as_str() {
            ui.same_line();
            ui.text_link_open_url("Open log", path);
        }
        if let Some(why) = &self.error {
            crate::ui::states::failed(ui, "The job did not do that", why);
        }
        let _font = ui.push_font(fonts.code);
        theme::panel_pane(ui, "##job-lines", 0.0, WindowFlags::HORIZONTAL_SCROLLBAR, || {
                let follow = self.saved.is_none()
                    && changed
                    && (switched || ui.scroll_y() >= ui.scroll_max_y() - 1.0);
                let index =
                    requested.and_then(|seq| displayed.iter().position(|line| line["seq"] == seq));
                let scroll_to = if index.is_none() && (resume || follow) {
                    displayed.len().checked_sub(1)
                } else {
                    index
                };
                let mut clipper = ListClipper::new(displayed.len()).items_height(ROW + ui.clone_style().item_spacing()[1]).begin(ui);
                if let Some(i) = scroll_to {
                    clipper.include_item_by_index(i);
                }
                let started = job["started_at"].as_u64().unwrap_or_default();
                for i in clipper.iter() {
                    let line = &displayed[i];
                    let lit = self.highlight.is_some() && line["seq"].as_u64() == self.highlight;
                    let (tone, glyph) = match line["stream"].as_str() {
                        Some("stderr") => (theme::WARN, theme::icon::ALERT),
                        Some("system") => (theme::DIM, theme::icon::INFO),
                        _ => (theme::TEXT, " "),
                    };
                    let colour = if lit { theme::ACCENT } else { tone };
                    // A row is 22 pt: the time since the job began (44 pt, right
                    // aligned), a 16 pt glyph in the stream's tone, then the text,
                    // fitted, whole on hover.
                    let secs = line["at"].as_u64().unwrap_or(started).saturating_sub(started) / 1000;
                    let time = format!("{}:{:02}", secs / 60, secs % 60);
                    let text = line["text"].as_str().unwrap_or_default();
                    let width = ui.content_region_avail()[0].max(1.0);
                    let origin = ui.cursor_screen_pos();
                    ui.dummy([width, ROW]);
                    let hovered = ui.is_item_hovered();
                    let y = origin[1] + (ROW - ui.text_line_height()) * 0.5;
                    let shown = crate::ui::controls::fit_text(ui, text, (width - TIME - GLYPH - 8.0).max(0.0));
                    let dl = ui.get_window_draw_list();
                    if lit {
                        dl.add_rect(origin, [origin[0] + width, origin[1] + ROW], [colour[0], colour[1], colour[2], 0.12])
                            .filled(true)
                            .build();
                    }
                    dl.add_text([origin[0] + TIME - ui.calc_text_size(&time)[0], y], theme::FAINT, &time);
                    dl.add_text([origin[0] + TIME + 6.0, y], colour, glyph);
                    dl.add_text([origin[0] + TIME + GLYPH + 8.0, y], colour, &shown);
                    if hovered && shown != text {
                        ui.set_item_tooltip(text);
                    }
                    if Some(i) == scroll_to {
                        ui.set_scroll_here_y(if index.is_some() { 0.5 } else { 1.0 });
                    }
                }
            });
    }
}
