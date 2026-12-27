//! What the Package page has in the browser in place of [`send`] and
//! [`share`]: a page can't start a game and has no way to Live, so these
//! say why, and what to do with the package instead. Sharing has the levels the
//! page builds of the package too.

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
    use dear_imgui_rs::Ui;
    use serde_json::json;

    use crate::app::App;
    use crate::app::package_levels::Level as Built;
    use crate::app::package_doc::method as m;
    use crate::ui::kit::button::{Button, Tone};
    use crate::ui::kit::feedback::{self, Level};
    use crate::ui::kit::tokens::space;
    use crate::ui::kit::touch::{end_at, scroll};
    use crate::ui::screens::package::{command, kinds};
    use crate::ui::shell::Cx;

    /// What was found of handing the package on, at one state of it.
    pub struct Check {
        id: String,
        revision: u64,
        /// Why its file is not given out.
        off: Option<String>,
        /// What it is as it is saved, which a build of it is held against.
        state: Option<String>,
    }

    /// What was pressed.
    enum Act {
        Export,
        Build,
        Stop,
        Download(String),
    }

    /// What there is to say of package `id`. `last` is what the frame before
    /// found: every file of the package is read to know.
    pub fn shown(app: &mut App, id: &str, last: Option<Check>) -> Check {
        let revision = app.package_document.revision;
        if let Some(last) = last.filter(|c| c.id == id && c.revision == revision) {
            return last;
        }
        Check { id: id.to_owned(), revision, off: app.export_off(id), state: app.package_state(id) }
    }

    /// Nothing goes from here.
    pub fn goes(_check: &Check) -> String {
        String::new()
    }

    pub fn count(_check: &Check) -> usize {
        0
    }

    pub fn draw(cx: &mut Cx<'_, '_>, check: &Check) {
        let ui = cx.ui;
        let app = &*cx.app;
        let mut act = None;
        scroll(ui, "##package-sharing", cx.room, || {
            let [x, y] = ui.cursor_screen_pos();
            let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
            let start = |y: f32| ui.set_cursor_screen_pos([x + space::EDGE, y]);
            let below = || ui.cursor_screen_pos()[1] + space::ICON;
            start(y + space::EDGE);
            feedback::explain(ui, Level::Info, "Not in the browser: Live is reached from h2studio. Export the package, open it there and share it", w);
            if let Some(why) = &check.off {
                start(below());
                feedback::explain(ui, Level::Warning, why, w);
            }
            start(below());
            let button = Button::new("package-share-export", "Export", "Gives you the package as one file, which h2studio opens");
            if button.tone(Tone::Primary).off(check.off.as_deref()).show(ui) {
                act = Some(Act::Export);
            }
            start(below() + space::ICON);
            if let Some(pressed) = levels(app, ui, check, w, x + space::EDGE) {
                act = Some(pressed);
            }
            start(below());
            end_at(ui, [x, ui.cursor_screen_pos()[1]]);
        });
        match act {
            Some(Act::Export) => command(cx, m::PACKAGE_EXPORT, json!({"id": check.id})),
            Some(Act::Build) => command(cx, m::PACKAGE_BUILD, json!({"id": check.id})),
            Some(Act::Stop) => cx.app.stop_package_build(),
            Some(Act::Download(map)) => cx.app.download_level(&map),
            None => {}
        }
    }

    /// The levels of the disc with the package built into them: the build and
    /// how far it is, then each level it made. It starts at the cursor, and its
    /// lines at `x`.
    fn levels(app: &App, ui: &Ui, check: &Check, w: f32, x: f32) -> Option<Act> {
        let next = || ui.set_cursor_screen_pos([x, ui.cursor_screen_pos()[1] + space::ICON]);
        let mut act = None;
        let about = "The levels it changes, built from your disc. They stay in this tab, for you to download, and are sent nowhere";
        feedback::explain(ui, Level::Info, about, w);
        next();
        let running = app.package_levels.running.as_ref();
        if let Some(run) = running.filter(|r| r.id == check.id) {
            crate::perf::keep_drawing("building a package");
            feedback::message(ui, Level::Info, &run.step(), w);
            next();
            feedback::progress(ui, w, run.part());
            next();
            if Button::new("package-levels-stop", "Stop", "Ends the build. The levels before it are not kept").show(ui) {
                act = Some(Act::Stop);
            }
            return act;
        }
        let build = Button::new("package-levels-build", "Build every level", "Builds every level it changes, as it is saved, and says which would not");
        if build.off(app.package_build_off()).show(ui) {
            act = Some(Act::Build);
        }
        if app.unsaved_count() > 0 {
            next();
            feedback::explain(ui, Level::Warning, "Some edits are not saved. A build has what is saved", w);
        }
        let Some(built) = app.package_levels.built.as_ref().filter(|b| b.id == check.id) else { return act };
        if check.state.as_ref().is_some_and(|s| *s != built.state) {
            next();
            feedback::explain(ui, Level::Warning, "The package has changed since these were built", w);
        }
        if built.levels.is_empty() {
            next();
            feedback::explain(ui, Level::Info, "It changes no level of this disc", w);
        }
        for level in &built.levels {
            next();
            feedback::explain(ui, if level.is_built() { Level::Done } else { Level::Error }, &said(level), w);
            if level.is_built() {
                next();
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
}
