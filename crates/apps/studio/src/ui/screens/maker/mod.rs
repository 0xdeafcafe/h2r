//! Make (docs/apps/studio/asset-makers.md, "The Make page"): the two makers
//! that need a page of their own. **Like another** has three pictures made
//! in the style of one of the game's ([`like`]); **From code** runs a script
//! that draws a picture or writes a sound, with a control for each of its
//! values ([`code`]). Both keep into a package ([`keep`]). Everything else
//! there is to make starts from File > New. The work is `App::make_*`, the
//! same calls `make.*` runs; Keep is the owner's press here.

mod code;
mod keep;
mod like;

use std::path::Path;

use dear_imgui_rs::Key;

use super::model::free;
use crate::app::App;
use crate::app::shell::{LinkPage, Page};
use crate::asset_maker::View;
use crate::ui::interact;
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::kit::{bar, tabs};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

const ABOUT: &str = "about";
const VIEWS: [(&str, &str); 2] = [
    ("Like another", "Pictures in the style of one of the game's (1)"),
    ("From code", "A picture or a sound that a script makes (2)"),
];

/// The keys, as `app::shortcuts` names them.
const GO_KEY: &str = "Make them, or run the script";
const KEEP_KEY: &str = "Keep what was made";
const OPEN_KEY: &str = "Open what was made";
const AGAIN_KEY: &str = "Compare again, or have Chat write it";

/// Whether the keyboard is the page's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.front_page() == Page::Link(LinkPage::Make)
}

/// A run finished, or a script was edited: run every frame, with the page
/// shut too.
pub(in crate::ui) fn tick(app: &mut App) {
    let Some(id) = app.make_code_tick() else { return };
    let Some(run) = app.maker.runs.last().filter(|r| r.script == Path::new(&app.maker.ui.script)) else { return };
    let described = &run.described;
    app.maker.ui.values.retain(|key, value| described.params.iter().any(|p| p.name == *key && p.check(value).is_ok()));
    app.maker.ui.said = Some(Ok(format!("The script changed, so it runs again (run {id})")));
}

/// Opens a file that was made in its own app.
fn open(file: &Path) {
    if let Err(why) = crate::os::open(file) {
        crate::ui::toast::push(format!("Could not open {}: {why}", file.display()));
    }
}

#[derive(Default)]
pub(in crate::ui) struct Maker {
    like: like::Like,
    code: code::Code,
}

impl Maker {
    fn go(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.maker.ui.view {
            View::Like => self.like.go(cx.app),
            View::Code => code::run(cx.app),
        }
    }

    fn keep(&mut self, cx: &mut Cx<'_, '_>) {
        match cx.app.maker.ui.view {
            View::Like => self.like.keep(cx.app),
            View::Code => self.code.keep(cx.app),
        }
    }

    fn open(&self, app: &App) {
        let file = match app.maker.ui.view {
            View::Like => like::sheet(app),
            View::Code => code::output(app),
        };
        if let Some(file) = file {
            open(&file);
        }
    }

    /// The page's own keys, in whichever part has the keyboard.
    fn keys(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if !cx.focused || !free(ui) || ui.is_any_item_active() {
            return;
        }
        let io = ui.io();
        let pressed = |key| ui.is_key_pressed_with_repeat(key, false);
        if io.key_super() || io.key_ctrl() {
            if pressed(Key::Enter) {
                self.go(cx);
            }
            return;
        }
        if io.key_alt() || io.key_shift() {
            return;
        }
        let by = isize::from(ui.is_key_pressed(Key::RightArrow)) - isize::from(ui.is_key_pressed(Key::LeftArrow));
        if pressed(Key::Key1) {
            cx.app.make_show(View::Like);
        } else if pressed(Key::Key2) {
            cx.app.make_show(View::Code);
        } else if by != 0 {
            self.like.step(cx.app, by);
        } else if pressed(Key::K) {
            self.keep(cx);
        } else if pressed(Key::O) {
            self.open(cx.app);
        } else if pressed(Key::R) {
            match cx.app.maker.ui.view {
                View::Like => self.like.compare_again(cx.app),
                View::Code => code::have_written(cx.app),
            }
        }
    }
}

/// How the last thing asked went, over the page. The room left under it.
fn says(cx: &Cx<'_, '_>, room: [f32; 2]) -> [f32; 2] {
    let ui = cx.ui;
    let Some(said) = &cx.app.maker.ui.said else { return room };
    let (level, words) = match said {
        Ok(words) => (Level::Done, words),
        Err(why) => (Level::Error, why),
    };
    let [x, y] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    feedback::explain(ui, level, words, (room[0] - 2.0 * space::EDGE).max(1.0));
    end_at(ui, [x, ui.item_rect_max()[1] + space::ICON]);
    [room[0], (room[1] - (ui.cursor_screen_pos()[1] - y)).max(1.0)]
}

impl Screen for Maker {
    fn id(&self) -> &'static str {
        "maker"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Make)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        interact::panel(cx.ui, interact::Panel::Page);
        self.keys(cx);
        let room = says(cx, cx.room);
        match cx.app.maker.ui.view {
            View::Like => self.like.draw(cx, room),
            View::Code => self.code.draw(cx, room),
        }
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new(ABOUT, "Properties", Icon::Settings, Place::Right).size(size::RIGHT.0)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        self.keys(cx);
        match cx.app.maker.ui.view {
            View::Like => self.like.rows(cx),
            View::Code => self.code.rows(cx),
        }
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: true, strip: false }
    }

    fn tools(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        let view = cx.app.maker.ui.view;
        if let Some(n) = tabs::switch(ui, "maker-view", &VIEWS, view as usize) {
            cx.app.make_show([View::Like, View::Code][n]);
        }
        bar::gap(ui);
        match view {
            View::Like => self.like.tools(cx),
            View::Code => code::tools(cx),
        }
    }

    fn status(&self, app: &App) -> Status {
        let (hint, words) = match app.maker.ui.view {
            View::Like => ("Left and Right pick one, K keeps it. The game's own picture is measured, never sent", like::state(app)),
            View::Code => ("Cmd+Enter runs the script, K keeps what it made", code::state(app)),
        };
        let does = "How the last ones that were asked for are doing";
        Status { hint: hint.into(), cells: vec![Cell { id: "state", words, does, acts: false }] }
    }
}

#[cfg(test)]
mod tests;
