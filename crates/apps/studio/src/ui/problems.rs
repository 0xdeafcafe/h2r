//! The Problems panel in the bottom dock (docs/apps/studio/studio-redesign.md,
//! "The shell"): one list over every check and build error, the rows
//! `problems.list` answers (`app::problems`). **Check** reads the list
//! again ([`Action::RefreshProblems`]); the source buttons narrow it; a
//! double-click on a row, or **Open** in its menu, opens what it is about
//! ([`Action::OpenProblem`]): the tag with the field shown, the package in
//! the browser, or the tool that holds the screen or the HUD.
use dear_imgui_rs::Ui;

use crate::api::checks::Severity;
use crate::app::problems::{Problem, SOURCES, source_label};
use crate::ui::controls;
use crate::app::{Action, App, flag_rules};
use crate::app::panel_state::Panel;
use crate::ui::states;
use crate::app::frame::Drawer;
use crate::theme::{self, ButtonKind, icon};
use crate::ui::controls::drawer;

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
    /// The repeated findings unfolded, by group key.
    open: std::collections::HashSet<String>,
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

/// Draw the panel: the drawer's head (the mark, the counts, the source
/// filter, Notes and Check), then the findings as rows, a repeated one
/// folded under one row (docs/apps/studio/design-standards.md, "Drawer
/// panels").
pub fn draw(ui: &Ui, app: &mut App, st: &mut ProblemsUi, actions: &mut Vec<Action>) {
    st.shown.clear();
    let mark = drawer::mark(app, Drawer::Problems);
    let list = &app.problems;
    let mut head = drawer::head(ui, "Problems", Some(&mark));
    let c = list.counts(st.source);
    let count = |key: &str| c[key].as_u64().unwrap_or(0) as usize;
    if list.checked {
        let parts: Vec<(String, [f32; 4])> = [
            (count("error"), "error", "errors", theme::ERROR),
            (count("warning"), "warning", "warnings", theme::WARN),
        ]
        .into_iter()
        .filter(|(n, ..)| *n > 0)
        .map(|(n, one, many, tone)| (format!("{n} {}", if n == 1 { one } else { many }), tone))
        .collect();
        head.summary(&parts);
    }
    // The source filter: one segment a source, `All` first, each with the
    // rows it lists once something was checked.
    let listed = |source: Option<&str>| {
        list.checked.then(|| list.of(source).filter(|p| st.show_notes || p.severity != Severity::Note).count())
    };
    let options: Vec<drawer::Segment<'_>> = std::iter::once(("All", listed(None)))
        .chain(SOURCES.iter().map(|s| (source_label(s), listed(Some(*s)))))
        .collect();
    let on = SOURCES.iter().position(|s| Some(*s) == st.source).map_or(0, |i| i + 1);
    if let Some(i) = head.filter("Source", "problems-source", &options, on) {
        st.selected = None;
        st.source = i.checked_sub(1).map(|i| SOURCES[i]);
    }
    // One Check: the head's, once something was checked. Until then the
    // body's empty state is the one place that asks for it.
    let notes = count("note");
    let skipped: Vec<&serde_json::Value> =
        list.skipped.iter().filter(|v| st.source.is_none_or(|s| v["source"] == s)).collect();
    let skipped_text = format!("{} skipped", skipped.len());
    let skipped_tip = skipped
        .iter()
        .map(|v| {
            let name = v["check"].as_str().or(v["source"].as_str()).unwrap_or("Check");
            format!("{name} \u{2014} {}", v["why"].as_str().unwrap_or_default())
        })
        .collect::<Vec<_>>()
        .join("\n");
    let notes_text = format!("Notes ({notes})");
    let check = format!("{} Check", icon::ROTATE);
    let mut acts = Vec::new();
    let mut which = Vec::new();
    if list.checked {
        if !skipped.is_empty() {
            acts.push(drawer::Act::Note { text: &skipped_text, ink: theme::FAINT, tip: &skipped_tip });
            which.push(0);
        }
        if notes > 0 {
            acts.push(drawer::Act::Switch {
                text: &notes_text,
                id: "problems-notes",
                on: st.show_notes,
                tip: "Include informational notes in the list",
            });
            which.push(1);
        }
        acts.push(drawer::Act::button(&check, "problems-check", ButtonKind::Primary).tip("Run the checks again"));
        which.push(2);
    }
    match head.actions(&acts).map(|i| which[i]) {
        Some(1) => {
            st.show_notes = !st.show_notes;
            st.selected = None;
        }
        Some(2) => actions.push(Action::RefreshProblems(st.source.map(str::to_owned))),
        _ => {}
    }
    head.end();
    // A job's row: its log, in Jobs, in the Finder, or as a path.
    if let Some((i, path)) = st.selected.and_then(|i| job_log(list.rows.get(i)?).map(|p| (i, p))) {
        controls::action_group(ui, |row| {
            if row.action_off("Open log", "problems-open-log", None) {
                actions.push(Action::OpenProblem(i));
            }
            ui.set_item_tooltip("Open the job's log in Jobs, at this line");
            if row.action_off("Reveal in Finder", "problems-reveal-log", None) {
                actions.push(Action::RevealPath(path.to_owned()));
            }
            ui.set_item_tooltip("Show the job's log file in the Finder");
            if row.action_off("Copy path", "problems-copy-log-path", None) {
                crate::ui::console::copy_text(ui, path);
            }
            ui.set_item_tooltip("Copy the path of the job's log file");
        });
    }
    // Netgame flags the game leaves out: one step puts them all in play.
    if list.of(st.source).any(|p| p.area == flag_rules::AREA) {
        controls::action_group(ui, |row| {
            if row.action_off("Fix all flags", "problems-fix-flags", None) {
                actions.push(Action::FixLeftOutFlags);
            }
            ui.set_item_tooltip("Give each netgame flag the game leaves out the settings its type needs, in one undo step");
        });
    }
    let groups = grouped(&list.rows, st.source, st.show_notes);
    if groups.is_empty() {
        if !list.checked && list.rows.is_empty() {
            states::panel(ui, app, Panel::Problems);
        } else if list.ran.iter().any(|v| st.source.is_none_or(|s| v["source"] == s)) {
            drawer::empty(ui, icon::CHECK_CIRCLE, "No errors or warnings in the completed checks", "Check again after an edit.", None);
        } else {
            drawer::empty(ui, icon::INFO, "No checks completed for this source", "Run Check, or pick another source above.", None);
        }
        return;
    }
    // A check with no errors and some warnings shows the photo H2EK's
    // Error Report showed, in the corner beside the rows (`ui::about`).
    let photo = list.checked && count("error") == 0 && count("warning") > 0;
    let rows = || drawer::body(ui, "##problems-rows", || {
        for group in groups {
            let grouped = group.len() > 1;
            if grouped {
                let p = &list.rows[group[0]];
                let key = format!("group-{}-{}-{}", p.source, p.code, group[0]);
                let open = st.open.contains(&key);
                let (color, glyph) = tone(p.severity);
                let id = format!("{}##{key}", p.message);
                let meta = format!("{} \u{b7} {} occurrences", source_label(p.source), group.len());
                let hit = drawer::Row::new(&id, &p.message).fold(open).glyph(glyph, color).meta(&meta, theme::FAINT).draw(ui);
                if hit.clicked && !st.open.remove(&key) {
                    st.open.insert(key);
                }
                if !open {
                    continue;
                }
            }
            for i in group {
                let p = &list.rows[i];
                st.shown.push(i);
                let (color, glyph) = tone(p.severity);
                let id = format!("{}##problem-{i}", p.message);
                let meta = if p.target.is_empty() {
                    source_label(p.source).to_owned()
                } else {
                    format!("{} \u{b7} {}", source_label(p.source), p.target)
                };
                let mut tip = vec![p.message.clone(), p.code.clone()];
                tip.extend(p.asset.clone());
                tip.extend(p.field.as_ref().map(|f| format!("field {f}")));
                tip.extend(p.path.clone());
                let tip = tip.join("\n");
                let hit = drawer::Row::new(&id, &p.message)
                    .indent(u8::from(grouped))
                    .glyph(glyph, color)
                    .meta(&meta, theme::FAINT)
                    .selected(st.selected == Some(i))
                    .tip(&tip)
                    .draw(ui);
                if hit.clicked {
                    st.selected = Some(i);
                }
                if hit.double {
                    actions.push(Action::OpenProblem(i));
                }
                if let Some(_menu) = crate::ui::controls::context_menu(ui, &format!("problem-{i}")) {
                    let opens = p.asset.is_some() || p.tool.is_some() || p.area == "jobs";
                    let why = (!opens).then_some("This problem names no tag or tool to open");
                    if theme::MenuEntry::new("Open").icon(icon::FILE).why(why).show(ui) {
                        actions.push(Action::OpenProblem(i));
                    }
                    if p.area == flag_rules::AREA && theme::MenuEntry::new("Fix all flags").icon(icon::CHECK_CIRCLE).show(ui) {
                        actions.push(Action::FixLeftOutFlags);
                    }
                    if let Some(path) = job_log(p) {
                        if theme::MenuEntry::new("Open log").icon(icon::LOG).show(ui) {
                            actions.push(Action::OpenProblem(i));
                        }
                        if theme::MenuEntry::new("Reveal in Finder").icon(icon::FOLDER_OPEN).show(ui) {
                            actions.push(Action::RevealPath(path.to_owned()));
                        }
                        if theme::MenuEntry::new("Copy path").icon(icon::COPY).show(ui) {
                            crate::ui::console::copy_text(ui, path);
                        }
                    }
                }
            }
        }
    });
    if !photo {
        rows();
        return;
    }
    let avail = ui.content_region_avail();
    let height = (avail[1] - 2.0).clamp(60.0, 160.0);
    let width = super::about::card(height).0;
    theme::fixed_pane(ui, "##problems-list", [(avail[0] - width - 12.0).max(1.0), avail[1]], rows);
    ui.same_line_with_spacing(0.0, 12.0);
    super::about::ass_error(ui, height);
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
