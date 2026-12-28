//! The page on a computer: the ways in, the list and what needs the user,
//! put beside one another.

use dear_imgui_rs::{Key, PopupQueryFlags};

use super::levels::Levels;
use super::parts::{LEFT, Pen, Pressed, RIGHT, WIDE};
use super::{disc, left, parts, waits, was};
use crate::app::App;
use crate::app::guide::START;
use crate::app::level_catalog::ContentSummary;
use crate::app::shell::{LinkPage, Page};
use crate::theme;
use crate::ui::guide;
use crate::ui::interact;
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::touch::{end_at, fill, scroll};
use crate::ui::kit::{keys as kit_keys, start};
use crate::ui::screens::game_type::New;
use crate::ui::shell::{Cell, Cx, Screen, Status};

const PUT_BACK: &str = "home-put-back";

/// Whether the keyboard is the page's.
pub(in crate::ui) fn has_keys(app: &App) -> bool {
    app.home_front() && interact::focused() != Some(interact::Panel::Library)
}

#[derive(Default)]
pub(in crate::ui::screens) struct Home {
    disc: disc::Disc,
    was: was::Was,
    /// The list of game types a new one starts from.
    new: New,
    /// All that needs the user, not the first few.
    all_waits: bool,
    /// The page asks for the disc.
    asks: bool,
}

/// What the page's keys asked for this frame.
#[derive(Clone, Copy, Default)]
struct Keys {
    /// They are the page's: nothing is typed in and nothing is over it.
    free: bool,
}

impl Screen for Home {
    fn id(&self) -> &'static str {
        "home"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Home)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        interact::panel(ui, interact::Panel::Page);
        if std::mem::take(&mut cx.studio.more_asked.find) {
            interact::find(interact::Panel::Page);
        }
        cx.app.frame.disc_asked = false;
        if std::mem::take(&mut cx.app.frame.home_extract) {
            self.disc.ask();
        }
        let found = cx.app.content_summary();
        let read = Levels::read(cx.app);
        self.asks = self.disc.shows(cx.app, &found);
        let first = self.asks && self.disc.first(&found);
        let keys = self.keys(cx, first);

        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        let beside = w >= WIDE;
        let right = if beside { RIGHT } else { 0.0 };
        let middle = (w - LEFT - right).max(1.0);
        {
            let dl = theme::paint();
            fill(&dl, [x, y], [x + LEFT - 1.0, y + h], t::PANE);
            fill(&dl, [x + LEFT - 1.0, y], [x + LEFT, y + h], t::LINE);
            if beside {
                fill(&dl, [x + w - right, y], [x + w, y + h], t::PANE);
                fill(&dl, [x + w - right, y], [x + w - right + 1.0, y + h], t::LINE);
            }
        }
        scroll(ui, "##home-ways", [LEFT - 1.0, h], || left::draw(cx, &read, &mut self.new, first, h));
        ui.set_cursor_screen_pos([x + LEFT, y]);
        scroll(ui, "##home-page", [middle, h], || {
            interact::panel(ui, interact::Panel::Page);
            let mut pen = Pen::here(ui);
            let left = pen.x;
            self.page(cx, &mut pen, &read, &found, keys);
            if !beside {
                self.side(cx, &mut pen, first);
            }
            end_at(ui, [left, pen.y]);
        });
        if beside {
            ui.set_cursor_screen_pos([x + w - right + 1.0, y]);
            scroll(ui, "##home-side", [right - 1.0, h], || {
                let mut pen = Pen::here(ui);
                let left = pen.x;
                self.side(cx, &mut pen, first);
                end_at(ui, [left, pen.y]);
            });
        }
        self.new.show(cx);
    }

    fn status(&self, app: &App) -> Status {
        let hint = if self.asks { "Drop your disc on the window, or press Return to choose it." } else { "Up and down go through the list. Return opens it." };
        let cells =
            app.work_taken_off().map(|name| Cell { id: PUT_BACK, words: format!("{name} is off the list. Put it back"), does: "Puts it back where it was", acts: true });
        Status { hint: hint.to_owned(), cells: cells.into_iter().collect() }
    }

    fn pressed(&mut self, id: &str, cx: &mut Cx<'_, '_>) {
        if id == PUT_BACK {
            cx.app.work_put_back();
        }
    }
}

impl Home {
    /// The page's own keys (`app::shortcuts`, "Home"). Those of the list
    /// are its own ([`was::Was`]).
    fn keys(&mut self, cx: &mut Cx<'_, '_>, first: bool) -> Keys {
        let ui = cx.ui;
        let io = ui.io();
        let over = ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP) || cx.app.pairing.input.captured() || cx.studio.viewport.modal.is_some();
        if over || !has_keys(cx.app) || io.key_alt() || io.key_shift() {
            return Keys::default();
        }
        let once = |key| ui.is_key_pressed_with_repeat(key, false);
        if io.key_super() || io.key_ctrl() {
            if once(Key::O) {
                every_level(cx.app);
            }
            if once(Key::N) {
                cx.app.dialogs.new_map.get_or_insert_default();
            }
            return Keys::default();
        }
        if io.want_text_input() || ui.is_any_item_active() {
            return Keys::default();
        }
        if self.asks {
            if (once(Key::Enter) || once(Key::KeypadEnter)) && !kit_keys::steering() && cx.app.workspace.extraction().is_none() {
                self.disc.choose(cx, false, first);
            }
            return Keys::default();
        }
        Keys { free: true }
    }

    /// The middle: where the user was, or the question where the disc is,
    /// and what can be made.
    fn page(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &Levels, found: &ContentSummary, keys: Keys) {
        let ui = cx.ui;
        let mut pressed = None;
        if self.asks {
            if self.disc.draw(cx, pen, read, found) {
                pressed = Some(Pressed::All);
            }
            if self.disc.first(found) {
                let (title, note) = ("Then, what do you want to make?", "You can read these now. They open once your disc is in.");
                if start::title_width(ui, title) + ui.calc_text_size(note)[0] + 3.0 * start::INSET <= pen.w {
                    pen.put(ui, |w| start::section_note(ui, title, note, w));
                } else {
                    pen.put(ui, |w| start::section_note(ui, title, "", w));
                    let mut under = pen.inside(start::INSET);
                    under.gap(space::WORD);
                    under.tell(ui, t::DIM, note);
                    pen.y = under.y;
                }
            }
        } else {
            if self.was.draw(cx, pen, read, found, keys.free) {
                self.disc.ask();
            }
            let done = cx.app.first_steps(read.halo2() > 0 || cx.app.source().is_some());
            pressed = parts::steps_bar(ui, pen, done);
        }
        if !self.asks || self.disc.first(found) {
            let topic = parts::topics(ui, pen, |level| read.named(level)?.shown(cx));
            if let Some(topic) = topic {
                guide::show_topic(cx.app, topic);
            }
        }
        match pressed {
            Some(Pressed::All) => guide::show(cx.app, START),
            Some(Pressed::Step(0)) => self.disc.ask(),
            // Something is changed, and played, in a level.
            Some(Pressed::Step(n)) if n > 1 && cx.app.session.is_open() => {
                if let Err(why) = cx.app.open_page("world") {
                    cx.app.error(why);
                }
            }
            Some(Pressed::Step(_)) => every_level(cx.app),
            None => {}
        }
    }

    /// What needs the user, what runs and what is new.
    fn side(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, first: bool) {
        let waits = waits::Waits::read(cx.app, cx.studio.dialogs, self.asks, first);
        waits.draw(cx, pen, &mut self.disc, &mut self.all_waits);
    }
}

/// Every level, in the dialog the toolbar's Open has.
pub(in crate::ui::screens) fn every_level(app: &mut App) {
    // The window has it, so it is never refused here.
    let _ = app.dialog_set("scenarios", true, &serde_json::Value::Null, true);
}
