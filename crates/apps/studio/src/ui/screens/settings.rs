//! Tools > Settings (Cmd+,): what is the person's own, and not a level's or a
//! page's (docs/apps/studio/notices.md, "Settings"). A page's own choices stay
//! on that page.

use dear_imgui_rs::{Key, Ui};

use crate::app::App;
use crate::app::notices::{KINDS, Kind};
use crate::app::shell::{LinkPage, Page};
use crate::ui::kit::button::{Button, toggle};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::keys;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{size, space};
use crate::ui::kit::touch::end_at;
use crate::ui::shell::{Bars, Cell, Cx, Pane, Screen, Status};

#[cfg(feature = "native")]
mod assistant;

const ASK: (&str, &str) = ("Allow notifications", "Asks this browser, or the system, to let ick show them");

pub(super) struct Settings {
    notices: bool,
    #[cfg(feature = "native")]
    assistant: assistant::Assistant,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            notices: true,
            #[cfg(feature = "native")]
            assistant: Default::default(),
        }
    }
}

/// Whether notices can be seen here, and the button that asks for them.
fn stands(ui: &Ui, app: &App) {
    let (words, ask) = app.notices_stand();
    let [x, y] = ui.cursor_screen_pos();
    let w = (ui.content_region_avail()[0] - 2.0 * space::EDGE).min(size::FORM_LABEL_W + size::FORM_W).max(40.0);
    ui.set_cursor_screen_pos([x + space::EDGE, y + space::ICON]);
    ui.group(|| feedback::explain(ui, Level::Info, words, w));
    let mut foot = ui.item_rect_max()[1] + space::ICON;
    if ask {
        ui.set_cursor_screen_pos([x + space::EDGE, foot]);
        if Button::new("settings-ask", ASK.0, ASK.1).show(ui) {
            host_shell::notice::ask();
        }
        foot += size::BUTTON + space::ICON;
    }
    end_at(ui, [x, foot]);
}

/// A switch that is `on`: where it is turned to.
fn switch(ui: &Ui, id: &str, tip: Tip, mut on: bool) -> Option<bool> {
    let mut to = None;
    Property { id, tip, ..Property::default() }.form(ui, |_, _| {
        let words = Tip { name: if on { "On" } else { "Off" }, ..tip };
        to = toggle(ui, &format!("{id}-on"), &words, &mut on, false, None).then_some(on);
    });
    to
}

/// The switch of `kind`.
fn notice(ui: &Ui, app: &App, kind: Kind) -> Option<bool> {
    let tip = Tip::new(kind.name(), kind.about()).note("Said when it ends and ick is not in front");
    switch(ui, &format!("settings-notice-{}", kind.key()), tip, app.notices.is_on(kind))
}

/// Whether assistants work in a copy: the panel's, and any other that ick's
/// tools are given to.
#[cfg(feature = "native")]
fn in_a_copy(ui: &Ui, app: &mut App) {
    use crate::app::assistants::WorksIn;
    let tip = Tip::new(
        "Work in a copy",
        "An AI edits a copy of your level, not the one you have open. What it made comes to Review as one set, with each field you have changed since, and only your Accept brings it in",
    )
    .note("Off, its edits are made in the open level, unsaved, and Undo takes them back");
    if let Some(on) = switch(ui, "settings-assistant-copy", tip, app.assistants.works_in() == WorksIn::Copy)
        && let Err(why) = app.assistants.set_works_in(if on { WorksIn::Copy } else { WorksIn::Live })
    {
        app.error(format!("The setting was not kept: {why}"));
    }
}

impl Screen for Settings {
    fn id(&self) -> &'static str {
        "settings"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Settings)
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        Vec::new()
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: false, strip: false }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.focused && !keys::steering() && ui.is_key_pressed(Key::Escape) {
            cx.app.close_tool_page(LinkPage::Settings);
        }
        let mut turned = None;
        form::form(ui, "settings", || {
            #[cfg(feature = "native")]
            if let Some(on) = switch(
                ui,
                "settings-restart-when-built",
                Tip::new(
                    "Restart when built",
                    "Open a completed Studio build automatically. Waits while you drag, type or have a dialog open",
                ),
                cx.app.update.restart_when_built(),
            ) && let Err(why) = cx.app.update.set_restart_when_built(on) {
                cx.app.error(format!("The setting was not kept: {why}"));
            }
            form::section(ui, "settings-notices", "Notifications", "", &mut self.notices, || {
                stands(ui, cx.app);
                for kind in KINDS {
                    if let Some(on) = notice(ui, cx.app, *kind) {
                        turned = Some((*kind, on));
                    }
                }
            });
            // A page in a browser has no assistant.
            #[cfg(feature = "native")]
            self.assistant.draw(cx);
        });
        if let Some((kind, on)) = turned
            && let Err(why) = cx.app.notices.set(kind, on)
        {
            cx.app.error(format!("The setting was not kept: {why}"));
        }
    }

    fn status(&self, app: &App) -> Status {
        let on = KINDS.iter().filter(|kind| app.notices.is_on(**kind)).count();
        let words = format!("{on} of {} on", KINDS.len());
        Status {
            hint: "A setting acts at once, and is kept for the next time".into(),
            cells: vec![Cell { id: "notices", words, does: "How many kinds of job are told of when they end", acts: false }],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Press, Step};

    #[test]
    fn a_switch_turns_one_kind_off_and_on_again() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("settings").unwrap();
        let frames = |h: &mut Headless, app: &mut App| (0..3).for_each(|_| h.frame(app, 1.0 / 60.0).unwrap());
        frames(&mut h, &mut app);
        for kind in Kind::ALL {
            assert!(h.scene.find(&format!("##settings-notice-{}-on", kind.key())).is_ok(), "{kind:?} has no switch");
            assert!(app.notices.is_on(kind), "{kind:?} is on to begin with");
        }
        for on in [false, true] {
            h.step(&mut app, &Step::Click("##settings-notice-bake-on".into(), Press::Left)).unwrap();
            frames(&mut h, &mut app);
            assert_eq!(app.notices.is_on(Kind::Bake), on);
            assert!(app.notices.is_on(Kind::Build), "the others stay as they were");
        }
        use crate::app::assistants::WorksIn;
        for to in [WorksIn::Copy, WorksIn::Live] {
            h.step(&mut app, &Step::Click("##settings-assistant-copy-on".into(), Press::Left)).unwrap();
            frames(&mut h, &mut app);
            assert_eq!(app.assistants.works_in(), to);
        }
        assert_eq!(app.front_page(), Page::Link(LinkPage::Settings));
    }
}
