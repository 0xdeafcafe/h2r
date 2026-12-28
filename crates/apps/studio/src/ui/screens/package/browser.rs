//! Package actions and local build results in the browser.

#[path = "share/levels.rs"]
mod level_summary;

pub(super) mod send {
    use dear_imgui_rs::Ui;
    use serde_json::Value;

    use crate::app::App;
    use crate::app::packages::NO_PLAY;
    use crate::ui::shell::Cx;

    pub const LIST: &str = "##package-send-list";

    #[derive(Default)]
    pub struct Send;

    impl Send {
        pub fn off(_app: &App, _read: &Value) -> Option<&'static str> {
            Some(NO_PLAY)
        }

        pub fn go(&mut self, cx: &mut Cx<'_, '_>, _read: &Value) {
            cx.app.info(NO_PLAY);
        }

        pub fn list(&mut self, _cx: &mut Cx<'_, '_>, _ui: &Ui, _read: &Value) {}
    }
}

pub(super) mod share {
    use std::collections::BTreeSet;

    use dear_imgui_rs::Ui;
    use serde_json::Value;

    use crate::app::App;
    use crate::app::package_levels::Level as Built;
    use crate::ui::kit::button::Button;
    use crate::ui::kit::feedback::{self, Level};
    use crate::ui::kit::start;
    use crate::ui::kit::touch::scroll;
    use crate::ui::screens::package::kinds;
    use crate::ui::shell::Cx;

    /// What was found of handing the package on, at one state of it.
    pub struct Check {
        id: String,
        revision: u64,
        /// Why its file is not given out.
        off: Option<String>,
        findings: std::collections::BTreeMap<String, Vec<String>>,
        /// What it is as it is saved, which a build of it is held against.
        state: Option<String>,
    }

    /// What was pressed.
    enum Act {
        Stop,
        Download(String),
    }

    /// What there is to say of package `id`. `last` is what the frame before
    /// found: every file of the package is read to know.
    pub fn shown(app: &mut App, id: &str, last: Option<Check>) -> Option<Check> {
        let revision = app.package_document.revision;
        if let Some(last) = last.filter(|c| c.id == id && c.revision == revision) {
            return Some(last);
        }
        Some(Check { id: id.to_owned(), revision, off: app.export_off(id), findings: app.export_file_findings(id), state: app.package_state(id) })
    }

    pub fn file_status(check: &Check, item: &Value) -> (&'static str, Option<String>) {
        match item["source"].as_str().and_then(|path| check.findings.get(path)) {
            Some(reasons) => ("Blocked", Some(reasons.join("\n"))),
            None => ("Local", None),
        }
    }

    pub fn export_off(check: &Check) -> Option<&str> {
        check.off.as_deref()
    }

    pub fn take_listing_focus(_app: &App) -> bool {
        false
    }

    /// The status bar only shows a size for a Live share.
    pub fn goes(_check: &Check) -> String {
        String::new()
    }

    pub fn count(_check: &Check) -> usize {
        0
    }

    pub fn draw(cx: &mut Cx<'_, '_>, check: &Check, shut: &mut BTreeSet<&'static str>) {
        let ui = cx.ui;
        let mut act = None;
        scroll(ui, "##package-sharing", cx.room, || {
            let w = ui.content_region_avail()[0];
            feedback::explain(ui, Level::Info, "Local. Open the package in desktop Studio to share it on Live.", w);
            super::level_summary::draw(cx, w, shut);
            act = levels(cx.app, ui, check, w);
        });
        match act {
            Some(Act::Stop) => cx.app.stop_package_build(),
            Some(Act::Download(map)) => cx.app.download_level(&map),
            None => {}
        }
    }

    /// The active job or the files left by the last build of this package.
    fn levels(app: &App, ui: &Ui, check: &Check, w: f32) -> Option<Act> {
        if let Some(run) = app.package_levels.running.as_ref().filter(|run| run.id == check.id) {
            start::section_note(ui, "Building levels", "", w);
            crate::perf::keep_drawing("building a package");
            feedback::message(ui, Level::Info, &run.step(), w);
            feedback::progress(ui, w, run.part());
            return Button::new("package-levels-stop", "Stop", "Ends the build and discards its partial output").show(ui).then_some(Act::Stop);
        }
        let built = app.package_levels.built.as_ref().filter(|built| built.id == check.id);
        if built.is_some() {
            start::section_note(ui, "Built levels", "", w);
        }
        if app.unsaved_count() > 0 {
            feedback::explain(ui, Level::Warning, "The build uses saved edits. Some edits are still open.", w);
        }
        let built = built?;
        if check.state.as_ref().is_some_and(|s| *s != built.state) {
            feedback::explain(ui, Level::Warning, "The package has changed since these were built", w);
        }
        if built.levels.is_empty() {
            feedback::explain(ui, Level::Info, "The build produced no levels.", w);
        }
        let mut act = None;
        for level in &built.levels {
            feedback::explain(ui, if level.is_built() { Level::Done } else { Level::Error }, &said(level), w);
            if level.is_built() {
                let does = format!("Gives you {}.map with the package built into it, built from your disc", level.row.map);
                if Button::new(&format!("package-level-{}", level.row.map), "Download", &does).show(ui) {
                    act = Some(Act::Download(level.row.map.clone()));
                }
            }
        }
        act
    }

    /// A level of the build in words: what it changed, or why it was not
    /// built, then what its file goes without.
    fn said(level: &Built) -> String {
        let row = &level.row;
        if let Some(why) = row.problems.first() {
            return format!("{}: {why}", row.map);
        }
        let tags = |n: usize| if n == 1 { "1 tag".to_owned() } else { format!("{n} tags") };
        let mut words = format!("{}: {} changed, {} added", row.map, tags(row.changed), row.added);
        for note in row.notes.iter().flatten() {
            words += &format!(". {note}");
        }
        if !level.beside.is_empty() {
            let kinds: Vec<&str> = level.beside.iter().map(|k| kinds::words_of(k).0).collect();
            words += &format!(". Its file lacks these, which the game reads from the package itself: {}", kinds.join(", "));
        }
        words
    }

    #[cfg(test)]
    mod tests {
        use ::workspace::one_level::LevelRow;

        use super::*;

        #[test]
        fn browser_reports_local_files_and_passes_the_export_refusal_to_the_toolbar() {
            let check = Check { id: "mine".into(), revision: 1, off: Some("Use your own files".into()),
                findings: [("mesh.yaml".into(), vec!["Disc geometry".into()])].into(), state: None };
            assert_eq!(file_status(&check, &serde_json::json!({"source": "edits/kit.yaml", "index": 4})), ("Local", None));
            assert_eq!(file_status(&check, &serde_json::json!({"source": "mesh.yaml", "index": 1})), ("Blocked", Some("Disc geometry".into())));
            assert_eq!(export_off(&check), Some("Use your own files"));
        }

        #[test]
        fn a_level_says_what_changed_and_what_its_file_lacks() {
            let row = LevelRow { map: "lockout".into(), touched: true, changed: 1, added: 2, ..LevelRow::default() };
            let level = Built { row: row.clone(), beside: Vec::new() };
            assert_eq!(said(&level), "lockout: 1 tag changed, 2 added");
            let level = Built { row: row.broken("no room".into()), beside: Vec::new() };
            assert_eq!(said(&level), "lockout: no room");
        }
    }
}
