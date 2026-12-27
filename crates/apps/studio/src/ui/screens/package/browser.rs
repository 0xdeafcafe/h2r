//! What the Package page has in the browser in place of [`send`] and
//! [`share`]: a page can't start a game and has no way to Live, so these
//! say why, and what to do with the package instead.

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
    use serde_json::json;

    use crate::app::App;
    use crate::app::package_doc::method as m;
    use crate::ui::kit::button::{Button, Tone};
    use crate::ui::kit::feedback::{self, Level};
    use crate::ui::kit::tokens::space;
    use crate::ui::kit::touch::{end_at, scroll};
    use crate::ui::screens::package::command;
    use crate::ui::shell::Cx;

    /// What was found of handing the package on, at one state of it.
    pub struct Check {
        id: String,
        revision: u64,
        /// Why its file is not given out.
        off: Option<String>,
    }

    /// What there is to say of package `id`. `last` is what the frame before
    /// found: every file of the package is read to know.
    pub fn shown(app: &mut App, id: &str, last: Option<Check>) -> Check {
        let revision = app.package_document.revision;
        if let Some(last) = last.filter(|c| c.id == id && c.revision == revision) {
            return last;
        }
        Check { id: id.to_owned(), revision, off: app.export_off(id) }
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
        let mut export = false;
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
            export = button.tone(Tone::Primary).off(check.off.as_deref()).show(ui);
            start(below());
            end_at(ui, [x, ui.cursor_screen_pos()[1]]);
        });
        if export {
            command(cx, m::PACKAGE_EXPORT, json!({"id": check.id}));
        }
    }
}
