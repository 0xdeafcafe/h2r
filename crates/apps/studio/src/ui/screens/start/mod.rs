//! The Start Page (docs/apps/studio/design/start.md): carry on with the
//! last level, open or make something, and what waits for an answer. While
//! there is no disc it asks for one ([`disc`]).
//!
//! At its left are the ways in and what was open last ([`side`]). The rest
//! is the ring with three tabs over it: the levels ([`levels`]) with what
//! needs an answer beside them ([`waits`]), the guides and what is new
//! ([`learn`]).

mod disc;
mod learn;
mod levels;
mod side;
#[cfg(test)]
mod tests;
mod waits;

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::app::level_catalog::ContentSummary;
use crate::app::shell::{LinkPage, Page};
use crate::theme::{self, Fonts};
use crate::ui::kit::art::Art;
use crate::ui::kit::button::Button;
use crate::ui::kit::card;
use crate::ui::kit::tabs;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, scroll, tight};
use crate::ui::kit::words::{self, Words};
use crate::ui::shell::{Cx, Screen};

/// The left column, and in a window too narrow for that.
const SIDE: [f32; 2] = [304.0, 240.0];
const NARROW: f32 = 1100.0;
/// The ring, and in a window too low for that.
const RING: [f32; 2] = [176.0, 120.0];
const LOW: f32 = 620.0;
/// Round the page, and between its two columns.
const EDGE: f32 = 24.0;
const BETWEEN: f32 = 32.0;
/// The column of what waits, and the least left for the levels beside it.
const WAITS: f32 = 280.0;
const BESIDE: f32 = 520.0;

const TABS: [(&str, &str); 3] = [
    ("Levels", "The level you had open last, those before it, and what needs you"),
    ("Learn", "A guide to each part of ick"),
    ("What's new", "This version, and what changed in it"),
];

#[derive(Default)]
pub(super) struct Start {
    /// Which of [`TABS`] is in front.
    tab: usize,
    disc: disc::Disc,
    /// Why the last Carry on was refused, until the next one.
    refused: Option<String>,
}

/// Where the next thing of a column goes. Everything on the page is put
/// down with it, one under another.
#[derive(Clone, Copy, Debug)]
struct Pen {
    x: f32,
    y: f32,
    w: f32,
}

impl Pen {
    /// Draw something here; the next goes under it.
    fn put<T>(&mut self, ui: &Ui, draw: impl FnOnce(f32) -> T) -> T {
        ui.set_cursor_screen_pos([self.x, self.y]);
        let out = tight(ui, || draw(self.w));
        self.y = ui.cursor_screen_pos()[1];
        out
    }

    /// A line of words.
    fn say(&mut self, ui: &Ui, fonts: &Fonts, style: Words, text: &str) {
        self.put(ui, |_| style.show(ui, fonts, text));
    }

    /// Words that go over as many lines as they need.
    fn tell(&mut self, ui: &Ui, style: Words, text: &str) {
        self.put(ui, |w| words::paragraph(ui, text, style.colour(), w));
    }

    /// Buttons side by side, over as many rows as they need. The one
    /// pressed.
    fn buttons(&mut self, ui: &Ui, all: &[Button<'_>]) -> Option<usize> {
        let mut at = [self.x, self.y];
        let [least, tall] = size::DIALOG_BUTTON;
        let mut hit = None;
        for (n, button) in all.iter().enumerate() {
            let w = button.natural(ui).max(least);
            if at[0] > self.x && at[0] + w > self.x + self.w {
                at = [self.x, at[1] + tall + space::WORD];
            }
            ui.set_cursor_screen_pos(at);
            if tight(ui, || button.dialog(ui).show(ui)) {
                hit = Some(n);
            }
            at[0] += w + space::WORD;
        }
        self.y = at[1] + tall;
        hit
    }

    fn gap(&mut self, tall: f32) {
        self.y += tall;
    }
}

impl Screen for Start {
    fn id(&self) -> &'static str {
        "start"
    }

    fn shows(&self, _app: &App, page: Page) -> bool {
        page == Page::Link(LinkPage::Home)
    }

    fn document(&mut self, cx: &mut Cx<'_, '_>) {
        let ui = cx.ui;
        cx.app.frame.disc_asked = false;
        if std::mem::take(&mut cx.app.frame.home_extract) {
            self.tab = 0;
            self.disc.ask();
        }
        let found = cx.app.content_summary();
        let read = levels::Levels::read(cx.app);
        let [x, y] = ui.cursor_screen_pos();
        let [w, h] = cx.room;
        let side = SIDE[usize::from(w < NARROW)];
        let ring = RING[usize::from(h < LOW)];
        {
            let dl = theme::paint();
            fill(&dl, [x, y], [x + side - 1.0, y + h], t::PANE);
            fill(&dl, [x + side - 1.0, y], [x + side, y + h], t::LINE);
        }
        scroll(ui, "##start-side", [side - 1.0, h], || side::draw(cx, &read, &mut self.refused, h));

        let left = x + side;
        let room = w - side;
        fill(&theme::paint(), [left, y], [x + w, y + ring], t::SPACE);
        if let Some(picture) = Art::Ring.picture() {
            card::cover(ui, picture, [left, y], [x + w, y + ring], [0.5, 0.6]);
        }
        ui.set_cursor_screen_pos([left + EDGE, y + ring - tabs::HEAD]);
        if let Some(n) = tabs::head_tabs(ui, "start-tab", &TABS, self.tab) {
            self.tab = n;
        }
        ui.set_cursor_screen_pos([left, y + ring]);
        scroll(ui, "##start-page", [room, (h - ring).max(1.0)], || {
            let [x, y] = ui.cursor_screen_pos();
            let mut pen = Pen { x: x + EDGE, y: y + EDGE, w: (ui.content_region_avail()[0] - 2.0 * EDGE).max(1.0) };
            match self.tab {
                1 => learn::guides(cx, &mut pen),
                2 => learn::news(cx, &mut pen),
                _ => self.levels(cx, &mut pen, &read, &found),
            }
            end_at(ui, [x, pen.y + EDGE]);
        });
    }
}

impl Start {
    /// The levels, or the question where the disc is, with what waits for
    /// an answer beside them, or under them where there is no room beside.
    fn levels(&mut self, cx: &mut Cx<'_, '_>, pen: &mut Pen, read: &levels::Levels, found: &ContentSummary) {
        let asks = self.disc.shows(cx.app, found);
        let waits = waits::Waits::read(cx.app, cx.studio.dialogs, asks);
        let mut right = Pen { x: pen.x + pen.w - WAITS, y: pen.y, w: WAITS };
        let beside = pen.w >= BESIDE + BETWEEN + WAITS;
        if beside && !waits.is_empty() {
            pen.w -= BETWEEN + WAITS;
        }
        if asks {
            self.disc.draw(cx, pen, read, found);
        } else {
            self.lead(cx, pen, read, found);
        }
        if waits.is_empty() {
            return;
        }
        if !beside {
            right = Pen { y: pen.y + BETWEEN, w: pen.w.min(2.0 * WAITS), ..*pen };
        }
        waits.draw(cx, &mut right);
        pen.y = pen.y.max(right.y);
    }
}

/// Every level, in the dialog the toolbar's Open has.
fn every_level(app: &mut App) {
    // The window has it, so it is never refused here.
    let _ = app.dialog_set("scenarios", true, &serde_json::Value::Null, true);
}
