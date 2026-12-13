//! The Problems panel in the bottom dock (docs/apps/studio/studio-redesign.md,
//! "The shell"): one list over every check and build error, the rows
//! `problems.list` answers (`app::problems`). **Check** reads the list
//! again ([`Action::RefreshProblems`]); the source buttons narrow it; a
//! double-click on a row, or **Open** in its menu, opens what it is about
//! ([`Action::OpenProblem`]): the tag with the field shown, the package in
//! the browser, or the tool that holds the screen or the HUD.
use dear_imgui_rs::{MouseButton, TableColumnFlags, TableColumnWidth, Ui};

use crate::api::checks::Severity;
use crate::app::problems::{Problem, SOURCES, source_label};
use crate::ui::controls;
use crate::app::{Action, App};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::theme::{self, icon};

/// The panel's UI-only state.
#[derive(Default)]
pub struct ProblemsUi {
    /// The source the list is narrowed to.
    pub source: Option<&'static str>,
    selected: Option<usize>,
    show_notes: bool,
    /// Frames left to ask the dock to bring the panel to the front (a
    /// new tab reaches the dock's tab bar a frame later).
    pub focus: u8,
    /// The row indexes the last frame drew, for scripts and tests.
    pub shown: Vec<usize>,
}

fn tone(s: Severity) -> ([f32; 4], &'static str) {
    match s {
        Severity::Error => (theme::ERROR, icon::ALERT),
        Severity::Warning => (theme::WARN, icon::ALERT),
        Severity::Note => (theme::DIM, icon::INFO),
    }
}

/// One finding as a line: the severity's mark and the text, as the HUD and
/// screen editors list the findings of their picture. Whether it is hovered.
pub fn finding_line(ui: &Ui, severity: Severity, text: &str) -> bool {
    let (color, glyph) = tone(severity);
    ui.text_colored(color, glyph);
    ui.same_line();
    ui.text_wrapped(text);
    ui.is_item_hovered()
}

/// Keep the order of the first occurrence and the original navigation indexes.
/// A shared message alone is insufficient, e.g. build and UI can both report a missing file.
fn grouped(rows: &[Problem], source: Option<&str>, show_notes: bool) -> Vec<Vec<usize>> {
    let mut keys = std::collections::HashMap::new();
    let mut groups = Vec::<Vec<usize>>::new();
    for (i, p) in rows.iter().enumerate() {
        if (!show_notes && p.severity == Severity::Note) || source.is_some_and(|s| p.source != s) {
            continue;
        }
        let key = (p.source, &p.area, &p.code, p.severity.name(), &p.message);
        let pos = *keys.entry(key).or_insert_with(|| {
            groups.push(Vec::new());
            groups.len() - 1
        });
        groups[pos].push(i);
    }
    groups
}

/// Draw the panel.
pub fn draw(ui: &Ui, app: &App, st: &mut ProblemsUi, actions: &mut Vec<Action>) {
    st.shown.clear();
    let list = &app.problems;
    // One Check: the strip's, once something was checked. Until then the body's
    // empty state is the one place that asks for it.
    if list.checked {
        if crate::ui::controls::primary_action_off(ui, &format!("{} Check", icon::ROTATE), "problems-check", None) {
            actions.push(Action::RefreshProblems(st.source.map(str::to_owned)));
        }
        ui.same_line();
    }
    // The source filter: a segmented control, `All` first.
    let labels: Vec<&str> = std::iter::once("All").chain(SOURCES.iter().map(|s| source_label(s))).collect();
    let on = SOURCES.iter().position(|s| Some(*s) == st.source).map_or(0, |i| i + 1);
    let width = labels.iter().map(|label| theme::tab_width(ui, label, None) + theme::SEGMENT_GAP).sum::<f32>();
    let picked = if width <= ui.content_region_avail()[0] {
        controls::segmented(ui, &labels, "problems-source", on)
    } else {
        controls::menu(ui, labels[on], "problems-source-menu", "Filter by source")
            .and_then(|_menu| labels.iter().enumerate().find_map(|(i, text)|
                ui.menu_item_enabled_selected_no_shortcut(*text, i == on, true).then_some(i)))
    };
    if let Some(i) = picked {
        st.selected = None;
        st.source = i.checked_sub(1).map(|i| SOURCES[i]);
    }
    // The counts at the right, each number in its tone.
    if list.checked {
        let c = list.counts(st.source);
        let count = |key: &str| c[key].as_u64().unwrap_or(0);
        let notes = count("note");
        if notes > 0 {
            let label = format!("Notes ({notes})");
            controls::same_line_with_room(ui, controls::switch_width(ui, &label) + 8.0);
            if controls::toggle(ui, &label, "problems-notes", &mut st.show_notes) {
                st.selected = None;
            }
            ui.set_item_tooltip("Include informational notes in the list");
        }
        let skipped = list.skipped.iter().filter(|v| st.source.is_none_or(|s| v["source"] == s))
            .collect::<Vec<_>>();
        if !skipped.is_empty() {
            let label = format!("{} skipped", skipped.len());
            controls::same_line_with_room(ui, ui.calc_text_size(&label)[0] + 8.0);
            ui.align_text_to_frame_padding();
            ui.text_disabled(&label);
            if ui.is_item_hovered() {
                ui.tooltip(|| {
                    for v in skipped {
                        let name = v["check"].as_str().or(v["source"].as_str()).unwrap_or("Check");
                        ui.text_wrapped(format!("{name} — {}", v["why"].as_str().unwrap_or_default()));
                    }
                });
            }
        }
        let parts: Vec<(String, [f32; 4])> = [
            (count("error"), "error", "errors", theme::ERROR),
            (count("warning"), "warning", "warnings", theme::WARN),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many, tone)| (format!("{n} {}", if n == 1 { one } else { many }), tone))
        .collect();
        let sep = " \u{b7} ";
        let total: f32 = parts.iter().map(|(t, _)| ui.calc_text_size(t)[0]).sum::<f32>()
            + parts.len().saturating_sub(1) as f32 * ui.calc_text_size(sep)[0];
        if !parts.is_empty() && ui.cursor_screen_pos()[0] + ui.content_region_avail()[0] - ui.item_rect_max()[0] > total + 16.0 {
            ui.same_line_with_pos(ui.cursor_pos()[0] + ui.content_region_avail()[0] - total);
            for (n, (text, tone)) in parts.iter().enumerate() {
                if n > 0 {
                    ui.same_line_with_spacing(0.0, 0.0);
                    ui.text_disabled(sep);
                    ui.same_line_with_spacing(0.0, 0.0);
                }
                ui.align_text_to_frame_padding();
                ui.text_colored(*tone, text);
                if n + 1 < parts.len() {
                    ui.same_line_with_spacing(0.0, 0.0);
                }
            }
        }
    }
    ui.separator();
    // A job's row: its log, in Jobs, in the Finder, or as a path.
    if let Some((i, path)) = st.selected.and_then(|i| job_log(list.rows.get(i)?).map(|p| (i, p))) {
        if crate::ui::controls::action(ui, "Open log", "problems-open-log") {
            actions.push(Action::OpenProblem(i));
        }
        ui.set_item_tooltip("Open the job's log in Jobs, at this line");
        ui.same_line();
        if crate::ui::controls::action(ui, "Reveal in Finder", "problems-reveal-log") {
            actions.push(Action::RevealPath(path.to_owned()));
        }
        ui.set_item_tooltip("Show the job's log file in the Finder");
        ui.same_line();
        if crate::ui::controls::action(ui, "Copy path", "problems-copy-log-path") {
            crate::ui::console::copy_text(ui, path);
        }
        ui.set_item_tooltip("Copy the path of the job's log file");
    }
    let groups = grouped(&list.rows, st.source, st.show_notes);
    theme::panel_body(ui, "##problems-rows", || {
        if groups.is_empty() {
            if !list.checked && list.rows.is_empty() {
                states::panel(ui, app, Panel::Problems);
            } else if list.ran.iter().any(|v| st.source.is_none_or(|s| v["source"] == s)) {
                states::empty(ui, "No errors or warnings in the completed checks");
            } else {
                states::empty(ui, "No checks completed for this source");
            }
            return;
        }
        // Severity, Source, Message (fitted, whole on hover), Where. The
        // list is data: the compact density, rows 24 pt.
        let _dense = theme::density(ui, theme::Density::Compact);
        let flags = crate::theme::table_flags();
        let Some(_table) = ui.begin_table_with_flags("##problems-table", 4, flags) else {
            return;
        };
        ui.table_setup_column("Severity", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(24.0)));
        ui.table_setup_column("Source", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(96.0)));
        ui.table_setup_column("Message", TableColumnFlags::NONE, Some(TableColumnWidth::Stretch(1.0)));
        ui.table_setup_column("Where", TableColumnFlags::NONE, Some(TableColumnWidth::Fixed(180.0)));
        for group in groups {
            if group.len() > 1 {
                let p = &list.rows[group[0]];
                let _id = ui.push_id(&*format!("group-{}-{}-{}", p.source, p.code, group[0]));
                let (color, glyph) = tone(p.severity);
                ui.table_next_row();
                ui.table_next_column();
                ui.text_colored(color, glyph);
                ui.table_next_column();
                ui.text_disabled(source_label(p.source));
                ui.table_next_column();
                let shown = controls::fit_text(ui, &p.message, (ui.content_region_avail()[0] - 36.0).max(1.0));
                let open = theme::fold(ui, &shown, false);
                ui.set_item_tooltip(&p.message);
                ui.table_next_column();
                ui.text_disabled(format!("{} occurrences", group.len()));
                if !open {
                    continue;
                }
            }
            for i in group {
                let p = &list.rows[i];
                st.shown.push(i);
                let (color, glyph) = tone(p.severity);
                ui.table_next_row();
                ui.table_next_column();
                ui.text_colored(color, glyph);
                ui.table_next_column();
                ui.text_disabled(source_label(p.source));
                ui.table_next_column();
                let shown = crate::ui::controls::fit_text(ui, &p.message, ui.content_region_avail()[0]);
                let clicked = ui
                    .selectable_config(format!("{shown}##problem-{i}"))
                    .selected(st.selected == Some(i))
                    .size([0.0, 24.0])
                    .build();
                if clicked {
                    st.selected = Some(i);
                }
                if ui.is_item_hovered() {
                    ui.tooltip(|| {
                        if shown != p.message {
                            ui.text_wrapped(&p.message);
                        }
                        ui.text(&p.code);
                        if let Some(a) = &p.asset {
                            ui.text_disabled(a);
                        }
                        if let Some(f) = &p.field {
                            ui.text_disabled(format!("field {f}"));
                        }
                        if let Some(path) = &p.path {
                            ui.text_disabled(path);
                        }
                    });
                    if ui.is_mouse_double_clicked(MouseButton::Left) {
                        actions.push(Action::OpenProblem(i));
                    }
                }
                if let Some(_menu) = ui.begin_popup_context_item() {
                    let opens = p.asset.is_some() || p.tool.is_some() || p.area == "jobs";
                    if ui.menu_item_enabled_selected_no_shortcut("Open", false, opens) {
                        actions.push(Action::OpenProblem(i));
                    }
                    if let Some(path) = job_log(p) {
                        if ui.menu_item("Open log") {
                            actions.push(Action::OpenProblem(i));
                        }
                        if ui.menu_item("Reveal in Finder") {
                            actions.push(Action::RevealPath(path.to_owned()));
                        }
                        if ui.menu_item("Copy path") {
                            crate::ui::console::copy_text(ui, path);
                        }
                    }
                }
                ui.table_next_column();
                if !p.target.is_empty() {
                    ui.text_disabled(crate::ui::controls::fit_text(ui, &p.target, ui.content_region_avail()[0]));
                }
            }
        }
    });
}

/// The log file of the job a row came from (`app::jobs`).
fn job_log(p: &crate::app::problems::Problem) -> Option<&str> {
    p.path.as_deref().filter(|_| p.area == "jobs")
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problem_groups_keep_location_indexes_and_separate_severities() {
        let issue = Problem {
            source: "ui", area: "ui".into(), code: "missing".into(), severity: Severity::Error,
            message: "Image missing".into(), target: "screen/0".into(), asset: None,
            field: None, path: None, tool: None, at: None,
        };
        let rows = [
            issue.clone(), Problem {severity: Severity::Note, ..issue.clone()},
            Problem {target:"screen/1".into(), ..issue.clone()},
            Problem {source:"hud", ..issue},
        ];
        assert_eq!(grouped(&rows, None, true), [vec![0, 2], vec![1], vec![3]]);
        assert_eq!(grouped(&rows, Some("hud"), false), [vec![3]]);
        assert_eq!(grouped(&rows, None, false), [vec![0, 2], vec![3]]);
        assert!(grouped(&rows[1..2], None, false).is_empty());
        let mut problems = crate::app::problems::Problems::default();
        problems.rows = rows.to_vec();
        assert_eq!(problems.badge(), (3, Severity::Error));
        problems.rows.retain(|p| p.severity == Severity::Note);
        assert_eq!(problems.badge(), (0, Severity::Note));
        assert_eq!(problems.counts(None)["note"], 1);
        problems.rows[0].severity = Severity::Warning;
        assert_eq!(problems.badge(), (1, Severity::Warning));
    }
}
