//! Tools > Settings (Cmd+,): what is the person's own, and not a level's or a
//! page's (docs/apps/studio/notices.md, "Settings"). A page's own choices stay
//! on that page.

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::notices::{KINDS, Kind, NOTICES_ALLOWED};
use crate::app::shell::{LinkPage, Page};
use crate::theme::{self, Theme};
use crate::ui::kit::button::{Button, check};
use crate::ui::kit::feedback::{self, Level};
use crate::ui::kit::field::Shown;
use crate::ui::kit::form::{self, Property};
use crate::ui::kit::layout::Area;
#[cfg(feature = "native")]
use crate::ui::kit::layout::Pad;
use crate::ui::kit::tabs;
use crate::ui::kit::icon::Icon;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::shell::{Bars, Cell, Cx, Pane, Place, Screen, Status};

mod sections;
use sections::{Part, Sections};

#[cfg(feature = "native")]
mod assistant;
#[cfg(feature = "native")]
mod spark;

/// Align freestanding content with the page's fields at the regular width.
#[cfg(feature = "native")]
fn field_inset(width: f32) -> Pad {
    Pad { left: form::PAGE_FIELD.min((width - crate::ui::kit::tokens::size::FORM_W).max(0.0)), ..Pad::default() }
}

const ASK: (&str, &str) = ("Allow notifications", "Asks this browser, or the system, to let ick show them");

pub(super) struct Settings {
    sections: Sections,
    general: bool,
    appearance: bool,
    pictures: bool,
    notices: bool,
    #[cfg(feature = "native")]
    assistant: assistant::Assistant,
    #[cfg(feature = "native")]
    spark: spark::SparkForm,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            sections: Sections::default(),
            general: false,
            appearance: true,
            pictures: true,
            notices: true,
            #[cfg(feature = "native")]
            assistant: Default::default(),
            #[cfg(feature = "native")]
            spark: Default::default(),
        }
    }
}

fn appearance(ui: &Ui, app: &mut App) {
    let tip = Tip::new("Theme", "Changes the colours of ick and keeps your choice");
    let labels = Theme::ALL.map(Theme::label);
    let tips = Theme::ALL.map(|theme| theme.command().2);
    let selected = Theme::ALL.iter().position(|&t| t == theme::shown_choice()).expect("theme in the list");
    Property { id: "settings-theme", tip, ..Property::default() }.form(ui, |width, _| {
        if let Some(i) = tabs::choice(ui, "Theme", &labels, &tips, "settings-theme", selected, width)
            && let Err(why) = theme::choose(Theme::ALL[i])
        {
            app.error(format!("The theme was not kept: {why}"));
        }
    });
}

/// When things are got ready, and the page that shows how far that is.
#[cfg(feature = "native")]
fn getting_ready(ui: &Ui, app: &mut App) {
    use paced_work::Mode;
    let labels = Mode::ALL.map(Mode::name);
    let tips = [
        "Slowly while you work, and faster once this Mac is left alone. On battery it waits",
        "Waits for as long as you work, a game runs or this Mac is busy",
        "Only what a page needs, or what you put first in Getting ready",
    ];
    let now = app.ready_work.mode();
    let selected = Mode::ALL.iter().position(|&mode| mode == now).unwrap_or_default();
    let tip = Tip::new("Get things ready in the background", "When palettes, pictures, building pieces and structures are made of your disc");
    Property { id: "settings-get-ready", tip, ..Property::default() }.form(ui, |width, _| {
        if let Some(i) = tabs::choice(ui, "Get ready", &labels, &tips, "settings-get-ready", selected, width)
            && let Err(why) = app.ready_work.set_mode(Mode::ALL[i])
        {
            app.error(format!("The setting was not kept: {why}"));
        }
    });
    let tip = Tip::new("What is ready", "Shows each kind of thing, how far it is and what it waits for");
    Property { id: "settings-ready-page", tip, ..Property::default() }.form(ui, |_, _| {
        if Button::new("settings-ready-show", "Show", "Opens Getting ready").show(ui) {
            app.show_getting_ready();
        }
    });
}

/// A tick that is `on`, with what it does beside it: where it is turned to.
fn switch(ui: &Ui, id: &str, tip: Tip, says: &str, on: bool) -> Option<bool> {
    switch_off(ui, id, tip, says, on, None)
}

/// [`switch`], with why it cannot be pressed now.
fn switch_off(ui: &Ui, id: &str, tip: Tip, says: &str, mut on: bool, off: Option<&str>) -> Option<bool> {
    let mut to = None;
    Property { id, tip, ..Property::default() }.form(ui, |_, _| {
        let words = Tip { name: says, ..tip };
        to = check(ui, &format!("{id}-on"), &words, &mut on, false, off).then_some(on);
    });
    to
}

/// The switch of `kind`.
fn notice(ui: &Ui, app: &App, kind: Kind) -> Option<bool> {
    let tip = Tip::new(kind.name(), kind.about()).note("Said when it ends and ick is not in front");
    switch(ui, &format!("settings-notice-{}", kind.key()), tip, "Show a notification", app.notices.is_on(kind))
}

/// Whether assistants work in a copy: the panel's, and any other that ick's
/// tools are given to.
#[cfg(feature = "native")]
fn in_a_copy(ui: &Ui, app: &mut App) {
    use crate::app::assistants::WorksIn;
    let tip = Tip::new("Changes", "Where assistants make level edits");
    let summary = if app.assistants.works_in() == WorksIn::Copy {
        "Edits go to Review. Accept puts them in your level."
    } else {
        "Edits go into the open draft. Undo takes them back."
    };
    let mut on = app.assistants.works_in() == WorksIn::Copy;
    let off = app.agent_edits.open().is_some().then_some("Finish the open Agent request before changing the scope");
    Property { id: "settings-assistant-copy", tip, note: summary, ..Property::default() }.form(ui, |_, _| {
        let tip = Tip::new("Work in a copy", "Bring the changes to Review as one set. Only Accept puts them in your level")
            .note("Off, edits go to the open draft and Undo takes them back");
        if check(ui, "settings-assistant-copy-on", &tip, &mut on, false, off)
            && let Err(why) = app.assistants.set_works_in(if on { WorksIn::Copy } else { WorksIn::Live })
        {
            app.error(format!("The setting was not kept: {why}"));
        }
    });
}

impl Screen for Settings {
    fn id(&self) -> &'static str {
        "settings"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Settings)
    }

    fn panes(&self, _app: &App) -> Vec<Pane> {
        vec![Pane::new("settings-sections", "Sections", Icon::Settings, Place::Left)]
    }

    fn pane(&mut self, _id: &str, cx: &mut Cx<'_, '_>) {
        self.sections.pane(cx);
    }

    fn bars(&self, _app: &App) -> Bars {
        Bars { tools: false, strip: false }
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        if cx.focused && crate::ui::interact::page_escape(ui) {
            cx.app.close_tool_page(LinkPage::Settings);
        }
        Area::here(ui, cx.room).paint(t::PANE);
        let mut turned = None;
        form::page(ui, "settings", || {
            self.general |= self.sections.mark(ui, Part::General);
            form::section(ui, "settings-general", "General", "", &mut self.general, || {
                #[cfg(feature = "native")]
                if let Some(on) = switch(
                    ui,
                    "settings-restart-when-built",
                    Tip::new(
                        "Restart when built",
                        "Opens a finished build of ick by itself. Waits while you drag, type or have a dialog open",
                    ),
                    "Open the new build",
                    cx.app.update.restart_when_built(),
                ) && let Err(why) = cx.app.update.set_restart_when_built(on) {
                    cx.app.error(format!("The setting was not kept: {why}"));
                }
                #[cfg(feature = "native")]
                getting_ready(ui, cx.app);
                if !cx.app.upscale.desktop()
                    && let Some(on) = switch(
                        ui,
                        "settings-unverified-geometry",
                        Tip::new(
                            "Allow unverified geometry writes",
                            "Lets a saved copy of the level include geometry edits that have not been checked in game",
                        ),
                        "Allow",
                        cx.app.modeling.allow_unverified,
                    )
                {
                    cx.app.dispatch(crate::app::Action::SetAllowUnverifiedGeometry(on));
                }
            });
            self.appearance |= self.sections.mark(ui, Part::Appearance);
            form::section(ui, "settings-appearance", "Appearance", "", &mut self.appearance, || {
                appearance(ui, cx.app);
                let tip = Tip::new("Motion", "Change Reduce Motion in your system's accessibility settings");
                let motion = if host_shell::look().reduced_motion { "Reduced motion" } else { "Full motion" };
                Property { id: "settings-look", tip, fixed: true, ..Property::default() }.form(ui, |w, _| {
                    Shown::new("settings-motion", tip, motion, w).show(ui);
                });
            });
            #[cfg(feature = "native")]
            self.assistant.draw(cx, &mut self.sections, &mut self.spark, &mut self.pictures);
            if !cx.app.upscale.desktop() {
                self.sections.mark(ui, Part::Assistant);
                feedback::explain(ui, Level::Info, "Assistant needs the desktop app.", ui.content_region_avail()[0]);
                self.pictures |= self.sections.mark(ui, Part::Pictures);
                form::section(ui, "settings-pictures", "Pictures", "", &mut self.pictures, || {
                    crate::upscale::panel(ui, cx.app, ui.content_region_avail()[0]);
                });
            }
            self.notices |= self.sections.mark(ui, Part::Notices);
            let (standing, ask) = cx.app.notices_stand();
            let button = Button::new("settings-ask", ASK.0, ASK.1);
            // A head has room for a word or two. What stands in the way is a
            // sentence, and goes in the section where it is read whole.
            let allowed = standing == NOTICES_ALLOWED;
            form::Head {
                id: "settings-notices",
                words: "Notifications",
                note: if allowed { standing } else { "" },
                tools_w: if ask { button.natural(ui) + space::icon() } else { 0.0 },
                ..Default::default()
            }.show(ui, &mut self.notices, |_| (), || {
                if button.show(ui) {
                    host_shell::notice::ask();
                }
            }, || {
                if !allowed {
                    feedback::explain(ui, Level::Info, standing, ui.content_region_avail()[0]);
                }
                for kind in KINDS {
                    if let Some(on) = notice(ui, cx.app, *kind) {
                        turned = Some((*kind, on));
                    }
                }
            });
            self.sections.finish(ui);
        });
        if let Some((kind, on)) = turned
            && let Err(why) = cx.app.notices.set(kind, on)
        {
            cx.app.error(format!("The setting was not kept: {why}"));
        }
    }

    fn status(&self, app: &App) -> Status {
        let mut status = Status { hint: self.sections.hint().into(), ..Status::default() };
        if self.sections.selected() == Part::Notices {
            let on = KINDS.iter().filter(|kind| app.notices.is_on(**kind)).count();
            let words = format!("Notifications · {on} of {} on", KINDS.len());
            status.cells.push(Cell { id: "notices", words, does: "Jobs that notify you when they finish", acts: false });
        }
        status
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::{self, BarTarget, menu_bar};
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::script::{Button as Press, Step};

    #[test]
    fn settings_only_counts_notifications_in_their_section() {
        let app = App::new();
        let mut settings = Settings::default();
        assert!(settings.status(&app).cells.is_empty());
        settings.sections.go(Part::Notices);
        assert!(settings.status(&app).cells[0].words.starts_with("Notifications"));
        settings.sections.go(Part::Skills);
        assert!(settings.status(&app).cells.is_empty());
    }

    #[test]
    fn settings_view_and_the_command_pane_share_the_theme() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("settings").unwrap();
        h.frames(&mut app, 3).unwrap();
        let bright = |h: &Headless| h.shot().unwrap().0.chunks_exact(4).filter(|p| p[1] > 200).count();
        let dark = bright(&h);
        h.step(&mut app, &Step::Click("###settings-theme-1".into(), Press::Left)).unwrap();
        h.frames(&mut app, 2).unwrap();
        assert_eq!(theme::choice(), Theme::Light);
        assert!(bright(&h) > dark + 1280 * 800 / 2, "the page itself turns light");

        let rows = commands::command_rows(&app, "/theme", None, || menu_bar::entries(&app), &[], 20, &mut Default::default());
        for theme in Theme::ALL {
            let id = format!("theme-{}", theme.key());
            let row = rows.iter().find(|row| row.id == format!("menu:{id}")).expect("theme in the command pane");
            assert_eq!(row.on, Some(theme == Theme::Light));
            assert!(matches!(&row.target, BarTarget::Method { name, params } if *name == "shell.menu" && params["item"] == id.as_str()));
        }
        h.pick_menu_item(&app, "theme-system", false);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(theme::choice(), Theme::System);
        h.pick_menu_item(&app, "theme-dark", false);
        h.frames(&mut app, 2).unwrap();
        assert_eq!(theme::choice(), Theme::Dark);
        assert!(bright(&h) < dark + 1280 * 800 / 4);
        assert_eq!(app.front_page(), Page::Link(LinkPage::Settings));
    }

    #[test]
    fn a_switch_turns_one_kind_off_and_on_again() {
        let _one = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let mut h = Headless::new([1280.0, 800.0], 1.0).unwrap();
        let mut app = App::new();
        app.open_page("settings").unwrap();
        let frames = |h: &mut Headless, app: &mut App| (0..3).for_each(|_| h.frame(app, 1.0 / 60.0).unwrap());
        frames(&mut h, &mut app);
        h.step(&mut app, &Step::Click("##settings-section-notices".into(), Press::Left)).unwrap();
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
        h.step(&mut app, &Step::Click("##settings-section-assistant".into(), Press::Left)).unwrap();
        frames(&mut h, &mut app);
        for to in [WorksIn::Copy, WorksIn::Live] {
            h.step(&mut app, &Step::Click("##settings-assistant-copy-on".into(), Press::Left)).unwrap();
            frames(&mut h, &mut app);
            assert_eq!(app.assistants.works_in(), to);
        }
        assert_eq!(app.front_page(), Page::Link(LinkPage::Settings));
    }
}
