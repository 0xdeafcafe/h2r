//! The selected job's output. Pull new lines by sequence and follow them
//! while scrolled to the end. Problems can request a specific line.

use std::ffi::CString;

use dear_imgui_rs::Ui;
use serde_json::Value;

use crate::app::{App, activity::Task};
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, Tool, ToolHit, fly_out};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::lines::{self, Pick};
use crate::ui::kit::menu;
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::end_at;

/// Put `text` on the clipboard.
pub(crate) fn copy_text(ui: &Ui, text: &str) {
    if let Ok(text) = CString::new(text.replace('\0', " ")) {
        // SAFETY: the owned C string outlives the synchronous clipboard call.
        ui.with_bound_context(|| unsafe { dear_imgui_rs::sys::igSetClipboardText(text.as_ptr()) });
    }
}

/// `m:ss` of a span in milliseconds.
pub(super) fn clock(ms: u64) -> String {
    let secs = ms / 1000;
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// The words of the button that leaves a line Problems asked for.
const RECENT: &str = "Show recent output";

#[derive(Default)]
pub(super) struct Stream {
    pick: Pick,
    id: Option<u64>,
    pub(super) lines: Vec<Value>,
    highlight: Option<u64>,
    /// The lines round one that has left the running log.
    saved: Option<Vec<Value>>,
    error: Option<String>,
    /// Lines came since they were last drawn.
    grown: bool,
    /// The line to bring in sight.
    show: Option<usize>,
}

impl Stream {
    /// Take what `job` has said since the last frame, and go to the line
    /// asked for.
    pub(super) fn read(&mut self, app: &App, job: &Value, reveal: &mut Option<u64>) {
        let id = job["id"].as_u64().expect("job id");
        let switched = self.id != Some(id);
        if switched {
            *self = Stream { id: Some(id), ..Stream::default() };
        }
        let after = self.lines.last().and_then(|v| v["seq"].as_u64()).unwrap_or(0);
        self.grown = job["last_seq"].as_u64().is_some_and(|seq| seq > after);
        if self.grown {
            match app.jobs.log(id, after) {
                Ok(mut batch) => {
                    let first = batch["first"].as_u64().unwrap_or(0);
                    self.lines.retain(|v| v["seq"].as_u64().is_some_and(|seq| seq >= first));
                    if let Some(lines) = batch["lines"].as_array_mut() {
                        self.lines.append(lines);
                    }
                }
                Err(why) => self.error = Some(why),
            }
        }
        if switched {
            self.show = self.lines.len().checked_sub(1);
        }
        if let Some(seq) = reveal.take() {
            (self.highlight, self.saved, self.error) = (Some(seq), None, None);
            if !self.lines.iter().any(|line| line["seq"] == seq) {
                match app.jobs.saved_context(id, seq) {
                    Ok(lines) => self.saved = Some(lines),
                    Err(why) => self.error = Some(why),
                }
            }
            self.show = self.shown().iter().position(|line| line["seq"] == seq);
        }
    }

    fn shown(&self) -> &[Value] {
        self.saved.as_deref().unwrap_or(&self.lines)
    }

    /// The lines picked, or all there are.
    fn copy(&self, ui: &Ui) {
        let rows = self.pick.of(self.shown()).unwrap_or(self.shown());
        let lines: Vec<_> = rows.iter().map(|row| row["text"].as_str().unwrap_or_default()).collect();
        copy_text(ui, &lines.join("\n"));
        crate::ui::toast::push("Copied");
    }

    fn recent(&self) -> Option<Button<'static>> {
        self.saved.is_some().then(|| Button::new("show-recent-output", RECENT, "Leaves the line asked for, and follows the output again").tone(Tone::Link))
    }

    fn stop() -> Button<'static> {
        Button::new("job-stop", "Stop", "Stops the job").icon(Icon::Stop)
    }

    /// The room [`Self::tools`] takes.
    pub(super) fn tools_width(&self, ui: &Ui, job: &Value) -> f32 {
        let recent = self.recent().map_or(0.0, |b| b.natural(ui) + space::word());
        let stop = if job["state"] == "running" { Self::stop().natural(ui) + bar::GAP } else { 0.0 };
        recent + size::TOOL + stop
    }

    /// What can be done with the picked job and its output.
    pub(super) fn tools(&mut self, ui: &Ui, app: &mut App, job: &Value, task: Option<&Task>) {
        bar::action_group_spaced(ui, space::word(), |row| {
            if let Some(recent) = self.recent() {
                if row.item(recent.natural(ui), |ui| bar::centred(ui, size::button(), || recent.show(ui))) {
                    (self.saved, self.highlight) = (None, None);
                    self.pick.clear();
                    self.show = self.lines.len().checked_sub(1);
                }
            }
            row.item(size::TOOL, |ui| {
                let words = self.pick.copy_words(self.shown().len(), "Copy the output");
                let path = job["log_path"].as_str();
                let cancel = task.and_then(|task| task.cancel.map(|tip| (task, tip)));
                let tool = Tool::new("job-copy", Icon::Copy, &words, "Copies the lines picked, or every line there is").key(Bound::Own("Cmd+C"));
                let more = path.is_some() || cancel.is_some();
                let hit = if more { tool.more() } else { tool }.answer(ui);
                if hit == Some(ToolHit::Run) {
                    self.copy(ui);
                }
                if more {
                    fly_out(ui, "job-copy", hit == Some(ToolHit::More), || {
                        if let Some(path) = path {
                            menu::sub_with_icon(ui, "job-log-file", "Log file", path, None, Some(Icon::FolderOpen), || {
                                super::output::file_rows(ui, app, path);
                            });
                        }
                        if let Some((task, tip)) = cancel
                            && menu::MenuRow::new("jobs-convert-cancel", "Cancel").does(tip).show(ui)
                        {
                            app.cancel_work(task);
                        }
                    });
                }
            });
            if job["state"] == "running" {
                bar::gap(ui);
                if bar::centred(ui, size::button(), || Self::stop().show(ui))
                    && let Some(id) = self.id
                    && let Err(why) = app.jobs.stop(id)
                {
                    self.error = Some(why);
                }
            }
        });
    }

    /// The lines over `room`, under why the job failed.
    pub(super) fn lines(&mut self, ui: &Ui, job: &Value, [w, h]: [f32; 2], focused: bool) {
        let [x, y] = ui.cursor_screen_pos();
        let failed = job["reason"].as_str().filter(|_| job["state"] == "failed");
        let whys: Vec<&str> = failed.into_iter().chain(self.error.as_deref()).collect();
        if !whys.is_empty() {
            ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
            ui.group(|| whys.iter().for_each(|why| feedback::explain(ui, Level::Error, why, w - 2.0 * space::EDGE)));
            end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
        }
        if self.pick.keys(ui, focused) {
            self.copy(ui);
        }
        let from = ui.cursor_screen_pos()[1];
        let started = job["started_at"].as_u64().unwrap_or_default();
        let rows = self.saved.as_deref().unwrap_or(&self.lines);
        let (highlight, pick) = (self.highlight, &mut self.pick);
        let reveal = pick.navigate(ui, focused, rows.len()).or(self.show.take());
        lines::list(ui, "##job-lines", [w, (y + h - from).max(1.0)], rows.len(), self.grown && self.saved.is_none(), reveal, |n| {
            let line = &rows[n];
            let ink = match line["stream"].as_str() {
                Some("stderr") => t::WARN,
                Some("system") => t::DIM,
                _ => t::TEXT,
            };
            // The time since the job began.
            let time = clock(line["at"].as_u64().unwrap_or(started).saturating_sub(started));
            let lit = highlight.is_some() && line["seq"].as_u64() == highlight;
            let words = line["text"].as_str().unwrap_or_default();
            let at = lines::line(ui, "job-line", n, pick, &time, words, ink, lit);
            use crate::ui::kit::menu::{self, MenuRow};
            if let Some(_menu) = menu::context(ui, &format!("job-line-menu-{n}"), &at)
                && MenuRow::new("copy-line", "Copy line").does("Copies this line with its full paths").show(ui) {
                copy_text(ui, words);
            }
        });
    }
}
