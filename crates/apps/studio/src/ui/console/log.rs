//! The selected job's output. Pull new lines by sequence and follow them
//! while scrolled to the end. Problems can request a specific line.

use std::ffi::CString;

use dear_imgui_rs::{ListClipper, Ui, WindowFlags};
use serde_json::Value;

use crate::app::App;
use crate::theme::{self, Fonts, icon};
use crate::ui::controls;

/// A log row's height and the time column's width, points.
const ROW: f32 = 18.0;
const TIME: f32 = 44.0;
/// The text column, from the row's left edge: severity is the text's colour.
const TEXT_AT: f32 = 56.0;

/// Put `text` on the clipboard.
pub(crate) fn copy_text(ui: &Ui, text: &str) {
    if let Ok(text) = CString::new(text.replace('\0', " ")) {
        // SAFETY: the owned C string outlives the synchronous clipboard call.
        ui.with_bound_context(|| unsafe { dear_imgui_rs::sys::igSetClipboardText(text.as_ptr()) });
    }
}

/// The lines picked in a log: a click picks one, Shift-click or a drag from
/// it picks a run, and Cmd+C copies them.
#[derive(Default, Clone, Copy)]
pub(crate) struct Pick {
    anchor: Option<usize>,
    end: usize,
    dragging: bool,
}

impl Pick {
    /// The picked rows, first and last.
    pub fn range(&self) -> Option<(usize, usize)> {
        self.anchor.map(|a| (a.min(self.end), a.max(self.end)))
    }

    pub fn has(&self, row: usize) -> bool {
        self.range().is_some_and(|(a, b)| (a..=b).contains(&row))
    }

    pub fn clear(&mut self) {
        *self = Pick::default();
    }

    /// Row `row` was drawn as the item just before: take a click or a drag
    /// over it. A plain click on the one row picked lets it go.
    pub fn touch(&mut self, ui: &Ui, row: usize) {
        if ui.is_item_clicked() {
            if ui.io().key_shift() && self.anchor.is_some() {
                self.end = row;
            } else if self.range() == Some((row, row)) {
                self.clear();
                return;
            } else {
                self.anchor = Some(row);
                self.end = row;
            }
            self.dragging = true;
        } else if self.dragging
            // The row the drag began on holds the mouse: the others are
            // hovered only past it.
            && ui.is_item_hovered_with_flags(dear_imgui_rs::ItemHoveredFlags::ALLOW_WHEN_BLOCKED_BY_ACTIVE_ITEM)
        {
            self.end = row;
        }
        if !ui.is_mouse_down(dear_imgui_rs::MouseButton::Left) {
            self.dragging = false;
        }
    }

    /// Whether Cmd+C (or Ctrl+C) was pressed with the pointer over the
    /// window drawing the log; once a press, not again while held.
    pub fn copy_pressed(ui: &Ui) -> bool {
        let io = ui.io();
        (io.key_super() || io.key_ctrl())
            && ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS)
            && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::C, false)
    }

    /// Whether Escape was pressed with the pointer over the log: the pick
    /// goes.
    pub fn clear_pressed(ui: &Ui) -> bool {
        ui.is_window_hovered_with_flags(dear_imgui_rs::WindowHoveredFlags::CHILD_WINDOWS)
            && ui.is_key_pressed_with_repeat(dear_imgui_rs::Key::Escape, false)
    }
}

/// The words of a log's one Copy button: `Copy 3 lines` while lines are
/// picked, else `all` (`Copy all`, `Copy output`).
pub(crate) fn copy_label(picked: Option<usize>, all: &str) -> String {
    match picked {
        Some(1) => "Copy line".to_owned(),
        Some(n) => format!("Copy {n} lines"),
        None => all.to_owned(),
    }
}

/// The lines of `lines` the pick holds, joined; with none picked, none.
pub(crate) fn picked_text(pick: &Pick, lines: &[String]) -> Option<String> {
    let (a, b) = pick.range()?;
    Some(lines.get(a..=b.min(lines.len().saturating_sub(1)))?.join("\n"))
}

/// Keep the log borrowed until the user actually asks to copy it.
fn picked_rows<'a>(pick: &Pick, rows: &'a [Value]) -> Option<&'a [Value]> {
    let (a, b) = pick.range()?;
    rows.get(a..=b.min(rows.len().saturating_sub(1)))
}

fn copy_lines(ui: &Ui, rows: &[Value]) {
    let lines: Vec<_> = rows.iter().map(|row| row["text"].as_str().unwrap_or_default()).collect();
    copy_text(ui, &lines.join("\n"));
    crate::ui::toast::push("Copied");
}

#[derive(Default)]
pub(super) struct Stream {
    pick: Pick,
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
            self.pick.clear();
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

        // The output's head: the job, its state and time, its log file and
        // its commands, in the drawer's shape.
        let state = job["state"].as_str().unwrap_or_default();
        let (tone, _, _) = super::jobs::look(state);
        let label = job["label"].as_str().unwrap_or_default();
        let mut head = controls::drawer::head(ui, label, None);
        head.summary(&[(super::jobs::state_line(job), tone)]);
        if let Some(path) = job["log_path"].as_str() {
            let width = controls::menu_width(ui, "Log file") - ui.clone_style().item_spacing()[0];
            head.item(width, |ui| {
                if let Some(_menu) = controls::menu(ui, "Log file", "job-log-file", path) {
                    if theme::MenuEntry::new("Reveal in Finder").icon(icon::FOLDER_OPEN).show(ui) {
                        app.dispatch(crate::app::Action::RevealPath(path.to_owned()));
                    }
                    if theme::MenuEntry::new("Copy path").icon(icon::COPY).show(ui) {
                        copy_text(ui, path);
                    }
                }
            });
        }
        // One Copy: the lines picked, or every line shown with none picked.
        // Its right edge stays put as its words change.
        let picked = picked_rows(&self.pick, self.saved.as_deref().unwrap_or(&self.lines)).map(<[Value]>::len);
        let copy = copy_label(picked, "Copy output");
        let tip = if picked.is_some() { "Copy the lines picked (Cmd+C)" } else { "Copy every line shown (Cmd+C)" };
        let mut acts = Vec::new();
        let mut which = Vec::new();
        if state == "running" {
            acts.push(controls::drawer::Act::button("Stop", "stop", theme::ButtonKind::Secondary));
            which.push(0);
        }
        if self.saved.is_some() {
            acts.push(controls::drawer::Act::button("Show recent output", "show-recent-output", theme::ButtonKind::Secondary));
            which.push(1);
        }
        acts.push(controls::drawer::Act::button(&copy, "copy-all", theme::ButtonKind::Secondary).tip(tip));
        which.push(2);
        let mut resume = false;
        match head.actions(&acts).map(|i| which[i]) {
            Some(0) => {
                if let Err(why) = app.jobs.stop(id) {
                    self.error = Some(why);
                }
            }
            Some(1) => {
                self.saved = None;
                self.highlight = None;
                self.pick.clear();
                resume = true;
            }
            Some(2) => {
                let shown = self.saved.as_deref().unwrap_or(&self.lines);
                copy_lines(ui, picked_rows(&self.pick, shown).unwrap_or(shown));
            }
            _ => {}
        }
        head.end();
        if let Some(why) = job["reason"].as_str().filter(|_| state == "failed") {
            crate::ui::message::line(ui, &format!("job-{id}"), why, theme::ERROR);
        }
        let displayed = self.saved.as_deref().unwrap_or(&self.lines);
        if let Some(why) = &self.error {
            crate::ui::states::failed(ui, "Job output unavailable", why);
        }
        if Pick::copy_pressed(ui) {
            copy_lines(ui, picked_rows(&self.pick, displayed).unwrap_or(displayed));
        }
        if Pick::clear_pressed(ui) {
            self.pick.clear();
        }
        let _font = ui.push_font(fonts.code);
        theme::panel_pane(ui, "##job-lines", 0.0, WindowFlags::HORIZONTAL_SCROLLBAR, || {
                // Rows touch: a picked run is one band, not stripes.
                let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 0.0]));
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
                let mut clipper = ListClipper::new(displayed.len()).items_height(ROW).begin(ui);
                if let Some(i) = scroll_to {
                    clipper.include_item_by_index(i);
                }
                let started = job["started_at"].as_u64().unwrap_or_default();
                for i in clipper.iter() {
                    let line = &displayed[i];
                    let lit = self.highlight.is_some() && line["seq"].as_u64() == self.highlight;
                    let tone = match line["stream"].as_str() {
                        Some("stderr") => theme::WARN,
                        Some("system") => theme::DIM,
                        _ => theme::TEXT,
                    };
                    let colour = if lit { theme::ACCENT } else { tone };
                    // A row is 18 pt: the time since the job began (44 pt, right
                    // aligned), then the text at 56 in the severity's colour,
                    // fitted, whole on hover.
                    let secs = line["at"].as_u64().unwrap_or(started).saturating_sub(started) / 1000;
                    let time = format!("{}:{:02}", secs / 60, secs % 60);
                    let text = line["text"].as_str().unwrap_or_default();
                    let width = ui.content_region_avail()[0].max(1.0);
                    let origin = ui.cursor_screen_pos();
                    ui.invisible_button(format!("##job-line-{i}"), [width, ROW]);
                    let hovered = ui.is_item_hovered();
                    self.pick.touch(ui, i);
                    let y = origin[1] + (ROW - ui.text_line_height()) * 0.5;
                    let shown = crate::ui::controls::fit_text(ui, &short_paths(text), (width - TEXT_AT).max(0.0));
                    let dl = ui.get_window_draw_list();
                    if self.pick.has(i) {
                        dl.add_rect(origin, [origin[0] + width, origin[1] + ROW], theme::SELECT).filled(true).build();
                    }
                    if lit {
                        dl.add_rect(origin, [origin[0] + width, origin[1] + ROW], [colour[0], colour[1], colour[2], 0.12])
                            .filled(true)
                            .build();
                    }
                    dl.add_text([origin[0] + TIME - ui.calc_text_size(&time)[0], y], theme::FAINT, &time);
                    dl.add_text([origin[0] + TEXT_AT, y], colour, &shown);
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

/// Replace each absolute path in `text` with its file name: the log reads
/// `mappack.iso`, not the whole path; the tooltip keeps the whole.
pub(crate) fn short_paths(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            let opens = ['(', '[', '"', '\''];
            let ends = [')', ']', '"', '\'', ',', ';', '.'];
            let body = word.trim_start_matches(opens);
            let lead = &word[..word.len() - body.len()];
            let core = body.trim_end_matches(ends);
            let tail = &body[core.len()..];
            if core.starts_with('/') && core.matches('/').count() >= 2 {
                let name = core.rsplit('/').find(|p| !p.is_empty()).unwrap_or(core);
                format!("{lead}{name}{tail}")
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// One row of the app log: the time right-aligned in 44 pt (the text's
/// face in `FAINT`, the drawer's meta style), the text at 56 in the
/// severity's colour, paths as file names and the whole line as the
/// tooltip when it was cut or shortened.
pub(crate) fn app_row(ui: &Ui, pick: &mut Pick, row: usize, at: f64, tone: [f32; 4], text: &str) {
    let width = ui.content_region_avail()[0].max(1.0);
    let origin = ui.cursor_screen_pos();
    {
        // Rows touch: a picked run is one band, not stripes.
        let _tight = ui.push_style_var(dear_imgui_rs::StyleVar::ItemSpacing([0.0, 0.0]));
        ui.invisible_button(format!("##app-line-{row}"), [width, ROW]);
    }
    let hovered = ui.is_item_hovered();
    pick.touch(ui, row);
    if pick.has(row) {
        ui.get_window_draw_list().add_rect(origin, [origin[0] + width, origin[1] + ROW], theme::SELECT).filled(true).build();
    }
    let short = short_paths(text);
    let shown = crate::ui::controls::fit_text(ui, &short, (width - TEXT_AT).max(0.0));
    let time = format!("{at:.2}");
    let dl = ui.get_window_draw_list();
    let y = origin[1] + (ROW - ui.text_line_height()) * 0.5;
    // The time in the kit's meta style: the text's own face, faint.
    dl.add_text([origin[0] + TIME - ui.calc_text_size(&time)[0], y], theme::FAINT, &time);
    let ink = if tone == theme::ERROR { theme::ERROR } else { theme::TEXT };
    dl.add_text([origin[0] + TEXT_AT, y], ink, &shown);
    if hovered && shown != text {
        ui.set_item_tooltip(text);
    }
}

#[cfg(test)]
mod tests {
    use super::{Pick, picked_rows, short_paths};
    use serde_json::json;

    #[test]
    fn copy_uses_the_picked_range_in_either_direction_and_clips_short_logs() {
        let lines = [json!({"text": "one"}), json!({"text": "two"}), json!({"text": "three"})];
        let pick = Pick { anchor: Some(2), end: 1, dragging: false };
        assert_eq!(picked_rows(&pick, &lines), Some(&lines[1..]));
        assert_eq!(picked_rows(&pick, &lines[..2]), Some(&lines[1..2]));
        assert_eq!(picked_rows(&pick, &[]), None);
        assert_eq!(picked_rows(&Pick::default(), &lines), None);
    }

    #[test]
    fn paths_read_as_file_names() {
        assert_eq!(short_paths("opened /a/b/mappack.iso (9 maps)"), "opened mappack.iso (9 maps)");
        assert_eq!(short_paths("log: (/a/b/play.log)"), "log: (play.log)");
        assert_eq!(short_paths("x/y stays, so does /z"), "x/y stays, so does /z");
    }
}
