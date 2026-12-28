//! The page's conversation: a text in Markdown, a message, the box and its
//! labels, and a change as a card.

use dear_imgui_rs::Ui;

use super::heading;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::talk::{self, Label, Say};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::{markdown, words};

const WIDTH: f32 = 340.0;
const SAID: &str = "## The warthog\nIts weight is its **mass**, and `Turn scale` keeps it from rolling.\n\n- Mass goes to 2600\n- Turn scale goes to 0.65\n\n> It was 1700 on the disc.\n\n| Part | Was | Now |\n|---|---|---|\n| Mass | 1700 | 2600 |\n\n```rules\nwhen spawn { mass = 2600 }\n```\n[How mass works](https://example.com)";

pub(super) struct Speech {
    text: String,
    end: bool,
    left: Vec<(Icon, &'static str, &'static str)>,
}

impl Default for Speech {
    fn default() -> Self {
        let left = vec![
            (Icon::Level, "Coagulation", "Map open: Coagulation"),
            (Icon::Label, "warthog", "Tag in front: warthog"),
            (Icon::Camera, "Camera", "Camera at 1.0, 2.0, 3.0"),
        ];
        Self { text: String::new(), end: false, left }
    }
}

pub(super) fn draw(ui: &Ui, s: &mut Speech) {
    let [x, y] = ui.cursor_screen_pos();
    ui.group(|| {
        heading(ui, "What the owner said");
        talk::yours(ui, "kit-yours", "Make the warthog heavier, and keep it from rolling over when it lands", WIDTH);
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "The box, and what goes along");
        let labels: Vec<Label<'_>> =
            s.left.iter().map(|(icon, words, long)| Label { id: words, icon: *icon, words, tip: Tip::new("Goes along", long).note("Press to leave it out") }).collect();
        let hit = talk::labels(ui, &labels, WIDTH);
        if let Some(n) = hit {
            s.left.remove(n);
        }
        ui.dummy([1.0, space::ICON]);
        let tip = Tip::new("Your message", "Is typed here and goes nowhere").key(Bound::Own("Return"));
        let say = Say { id: "kit-say", tip, hint: "Ask, or say what to change", width: WIDTH, take: false };
        if say.show(ui, &mut s.text, &mut s.end).sent {
            s.text.clear();
        }
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "A change");
        talk::card(ui, WIDTH, t::ACCENT, |w| {
            words::paragraph(ui, "warthog.vehicle", t::TEXT, w);
            talk::change(ui, "Mass", "1700", "2600", None, w);
            talk::change(ui, "Name", "warthog", "", Some("A tag keeps its name"), w);
            Button::new("kit-keep", "Accept", "Keeps the change").tone(Tone::Primary).show(ui);
        });
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "A picture that is still being read");
        talk::picture(ui, "kit-picture", None, WIDTH);
    });
    ui.set_cursor_screen_pos([x + WIDTH + 40.0, y]);
    ui.group(|| {
        heading(ui, "An answer");
        markdown::show(ui, "kit-answer", SAID, WIDTH);
    });
}
