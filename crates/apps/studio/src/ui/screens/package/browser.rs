//! Package actions and local build results in the browser.

use dear_imgui_rs::Ui;

use super::kinds;
use crate::app::App;
use crate::app::package_levels::Level as Built;
use crate::ui::kit::button::Button;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::start;
use crate::ui::shell::Cx;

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

/// What was pressed.
enum Act {
    Stop,
    Download(String),
}

/// The levels the page built with package `id` in them, each to download.
/// They have the disc in them, so they go to nobody else.
pub(super) fn built_levels(cx: &mut Cx<'_, '_>, id: &str, w: f32) {
    match levels(cx.app, cx.ui, id, w) {
        Some(Act::Stop) => cx.app.stop_package_build(),
        Some(Act::Download(map)) => cx.app.download_level(&map),
        None => {}
    }
}

/// The active job or the files left by the last build of this package.
fn levels(app: &mut App, ui: &Ui, id: &str, w: f32) -> Option<Act> {
    if let Some(run) = app.package_levels.running.as_ref().filter(|run| run.id == id) {
        start::section_note(ui, "Building levels", "", w);
        crate::perf::keep_drawing("building a package");
        feedback::message(ui, Level::Info, &run.step(), w);
        feedback::progress(ui, w, run.part());
        return Button::new("package-levels-stop", "Stop", "Ends the build and discards its partial output").show(ui).then_some(Act::Stop);
    }
    let now = app.package_state_now(id);
    let built = app.package_levels.built.as_ref().filter(|built| built.id == id);
    if built.is_some() {
        start::section_note(ui, "Built levels", "", w);
    }
    if built.is_some() && app.unsaved_count() > 0 {
        feedback::explain(ui, Level::Warning, "The build uses saved edits. Some edits are still open.", w);
    }
    let built = built?;
    if now.is_some_and(|now| now != built.state) {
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
    fn a_level_says_what_changed_and_what_its_file_lacks() {
        let row = LevelRow { map: "lockout".into(), touched: true, changed: 1, added: 2, ..LevelRow::default() };
        let level = Built { row: row.clone(), beside: Vec::new() };
        assert_eq!(said(&level), "lockout: 1 tag changed, 2 added");
        let level = Built { row: row.broken("no room".into()), beside: Vec::new() };
        assert_eq!(said(&level), "lockout: no room");
    }
}
