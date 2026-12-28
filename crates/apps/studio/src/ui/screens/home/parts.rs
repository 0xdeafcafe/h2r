//! What both Homes put down: a pen that goes down a column, and the cards
//! of what can be made.

use dear_imgui_rs::Ui;

use crate::app::guide::{TOPICS, Topic};
use crate::ui::guide;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::card::{Shown, topic};
use crate::ui::kit::start::{self, INSET};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::tight;
use crate::ui::kit::words;

/// How wide the ways in are at the left, and what is said at the right.
/// Under [`WIDE`] the right column goes under the middle one.
pub(super) const LEFT: f32 = size::LEFT.0;
pub(super) const RIGHT: f32 = size::RIGHT.0;
pub(super) const WIDE: f32 = 1000.0;

/// Widths shared by desktop and browser Home.
pub(super) fn columns(width: f32) -> (f32, f32) {
    let right = if width >= WIDE { RIGHT } else { 0.0 };
    ((width - LEFT - right).max(1.0), right)
}

/// Where the next thing of a column goes. Everything on the page is put
/// down with it, one under another.
#[derive(Clone, Copy, Debug)]
pub(in crate::ui::screens) struct Pen {
    pub x: f32,
    pub y: f32,
    pub w: f32,
}

impl Pen {
    /// At the cursor, as wide as what is left.
    pub(in crate::ui::screens) fn here(ui: &Ui) -> Self {
        let [x, y] = ui.cursor_screen_pos();
        Self { x, y, w: ui.content_region_avail()[0].max(1.0) }
    }

    /// The same, kept clear of the two edges.
    pub(in crate::ui::screens) fn inside(self, edge: f32) -> Self {
        Self { x: self.x + edge, w: (self.w - 2.0 * edge).max(1.0), ..self }
    }

    /// Draw something here; the next goes under it.
    pub(in crate::ui::screens) fn put<T>(&mut self, ui: &Ui, draw: impl FnOnce(f32) -> T) -> T {
        ui.set_cursor_screen_pos([self.x, self.y]);
        let out = tight(ui, || draw(self.w));
        self.y = ui.cursor_screen_pos()[1];
        out
    }

    /// Words that go over as many lines as they need.
    pub(in crate::ui::screens) fn tell(&mut self, ui: &Ui, colour: [f32; 4], text: &str) {
        self.put(ui, |w| words::paragraph(ui, text, colour, w));
    }

    /// Buttons side by side, over as many rows as they need. The one
    /// pressed.
    pub(in crate::ui::screens) fn buttons(&mut self, ui: &Ui, all: &[Button<'_>]) -> Option<usize> {
        let mut at = [self.x, self.y];
        let least = size::DIALOG_BUTTON[0];
        let tall = size::dialog_button_height();
        let mut hit = None;
        for (n, button) in all.iter().enumerate() {
            let w = button.natural(ui).max(least);
            if at[0] > self.x && at[0] + w > self.x + self.w {
                at = [self.x, at[1] + tall + space::WORD];
            }
            ui.set_cursor_screen_pos(at);
            if tight(ui, || button.wide(ui).show(ui)) {
                hit = Some(n);
            }
            at[0] += w + space::WORD;
        }
        self.y = at[1] + tall;
        hit
    }

    pub(in crate::ui::screens) fn gap(&mut self, tall: f32) {
        self.y += tall;
    }
}

/// The link of a section that opens Getting started.
pub(super) const OPEN_STEPS: (&str, &str, &str) = ("home-steps-open", "Open", "Opens Getting started: the first steps, and what can be made");

/// What was pressed of the bar of first steps: one of them, or its link.
#[cfg_attr(not(feature = "native"), allow(dead_code))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pressed {
    Step(usize),
    All,
}

/// Getting started in one bar: the steps with how far each is, or where
/// they do not fit how many are done.
#[cfg_attr(not(feature = "native"), allow(dead_code))]
pub(super) fn steps_bar(ui: &Ui, pen: &mut Pen, done: [bool; 4]) -> Option<Pressed> {
    let steps = guide::STEPS.map(|s| (s.name, s.does));
    let link = Button::new(OPEN_STEPS.0, OPEN_STEPS.1, OPEN_STEPS.2).tone(Tone::Link);
    let link_w = link.natural(ui);
    let title = "Getting started";
    let steps_w = start::steps_width(ui, &steps) + 2.0 * INSET;
    let fits = start::title_width(ui, title) + steps_w + link_w + 3.0 * INSET <= pen.w;
    pen.put(ui, |w| {
        if !fits {
            let far = format!("{title}: {} of {} done", done.iter().filter(|d| **d).count(), done.len());
            return start::section_link(ui, &far, &link, w).then_some(Pressed::All);
        }
        start::section(ui, title, w, [steps_w + link_w, size::BUTTON], || {
            let [x, y] = ui.cursor_screen_pos();
            let step = start::steps(ui, "home-step", &steps, &done).map(Pressed::Step);
            ui.set_cursor_screen_pos([x + steps_w, y]);
            let all = link.show(ui);
            all.then_some(Pressed::All).or(step)
        })
    })
}

/// Short captions fit beside the compact pictures. The guide and the
/// card's tip have the longer descriptions.
fn card_words(id: &str) -> (&str, &str) {
    match id {
        "level" => ("Level", "Bases and starts"),
        "building" => ("Building", "Rooms and stairs"),
        "sky" => ("Sky and fog", "Moon and mist"),
        "model" => ("Models", "Parts and wear"),
        "colour" => ("Colour", "Paint textures"),
        "sound" => ("Sound", "Cut and mix"),
        "voice" => ("Voice line", "Words and lips"),
        "cinematic" => ("Cinematic", "Shots and people"),
        "hud" => ("HUD", "Game overlay"),
        "game-type" => ("Game type", "Rules and play"),
        _ => (id, ""),
    }
}

/// The cards of what can be made, with level pictures from the disc where
/// available. The one pressed.
pub(super) fn topics(ui: &Ui, pen: &mut Pen, large: bool, mut picture: impl FnMut(&str) -> Option<Shown>) -> Option<&'static Topic> {
    let ids = TOPICS.each_ref().map(|topic| format!("home-topic-{}", topic.id));
    let cards: Vec<_> = TOPICS.iter().zip(&ids).map(|(guide_topic, id)| {
        let (name, about) = card_words(guide_topic.id);
        let level = guide_topic.picture();
        topic::Topic {
            id,
            tip: Tip::new(name, guide_topic.line),
            about,
            picture: (!level.is_empty()).then(|| picture(level)).flatten(),
            icon: guide::icon(guide_topic.page),
            selected: false,
        }
    }).collect();
    pen.put(ui, |w| topic::show(ui, &cards, w, large)).map(|n| &TOPICS[n])
}

/// The things worth knowing before there is a disc.
pub(super) fn good_to_know(ui: &Ui, pen: &mut Pen, facts: &[&str]) {
    pen.put(ui, |w| start::section_note(ui, "Good to know", "", w));
    let mut inner = pen.inside(INSET);
    inner.gap(space::EDGE);
    for fact in facts {
        inner.tell(ui, t::TEXT, fact);
        inner.gap(space::WORD);
    }
    pen.y = inner.y;
}
