//! The page's conversation: a text in Markdown, a message, the box and its
//! labels, what works and its steps, and a change as a card.

use dear_imgui_rs::Ui;

use super::heading;
use crate::ui::kit::button::{Button, Tone};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::motion::Swap;
use crate::ui::kit::talk::states::{self, Act, Chat, Choose, Live, Mark};
use crate::ui::kit::talk::{self, Gist, Go, Label, Say, Work};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, space};
use crate::ui::kit::markdown;

const WIDTH: f32 = 340.0;
const SAID: &str = "## The warthog\nIts weight is its **mass**, and `Turn scale` keeps it from rolling.\n\n- Mass goes to 2600\n- Turn scale goes to 0.65\n\n> It was 1700 on the disc.\n\n| Part | Was | Now |\n|---|---|---|\n| Mass | 1700 | 2600 |\n\n```rules\nwhen spawn { mass = 2600 }\n```\n[How mass works](https://example.com)";

pub(super) struct Speech {
    text: String,
    end: bool,
    works: bool,
    open: bool,
    line: Swap,
    left: Vec<(Icon, &'static str, &'static str)>,
}

impl Default for Speech {
    fn default() -> Self {
        let left = vec![
            (Icon::Level, "Coagulation", "Map open: Coagulation"),
            (Icon::Label, "warthog", "Tag in front: warthog"),
            (Icon::Camera, "Camera", "Camera at 1.0, 2.0, 3.0"),
        ];
        Self { text: String::new(), end: false, works: false, open: true, line: Swap::default(), left }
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
            s.left.iter().map(|(icon, words, long)| Label { id: words, icon: *icon, words, tip: Tip::new("Goes along", long).note("Press to leave it out"), picture: None }).collect();
        let mut hit = None;
        let sent = talk::composer(ui, WIDTH, s.works, |width| {
            hit = talk::labels(ui, &labels, width);
            let tip = Tip::new("Your message", "Is typed here and goes nowhere").key(Bound::Own("Return"));
            let sent = Say { id: "kit-say", tip, hint: "Ask, or say what to change", width, take: false }.show(ui, &mut s.text, &mut s.end).sent;
            let [go, does] = if s.works { ["kit-stop", "Stops it"] } else { ["kit-send", "Begins to work"] };
            let what = if s.works { Go::Stop } else { Go::Send };
            if talk::go(ui, what, go, does, Bound::None, None) {
                s.works = !s.works;
            }
            sent
        });
        if let Some(n) = hit {
            s.left.remove(n);
        }
        if sent {
            s.text.clear();
        }
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "What works, what is over, and its steps");
        Work { id: "kit-work", words: "Moving it: the doorway was blocked", note: "8 s" }.show(ui, &mut s.line, WIDTH);
        let live = [
            Live { words: "Measured the way in from the gulch", came: "41 m", bad: false },
            Live { words: "Tried a rock by the doorway", came: "Blocked", bad: true },
        ];
        states::live(ui, &live, WIDTH);
        states::waits(ui, "kit-waits", "Then play it with four bots", "Next", "Is sent when the answer under way is done", WIDTH);
        let line = Gist { id: "kit-gist", mark: Icon::Tick, of: None, words: "Looked at 3 things, tried 2 places", note: "9 s", open: s.open, does: "Shows each step" };
        if line.show(ui, WIDTH).clicked {
            s.open = !s.open;
        }
        if s.open {
            talk::steps(ui, || {
                talk::step(ui, "kit-step-1", "Looked at Red base", "3 things", false, WIDTH);
                talk::raw(ui, "kit-raw", "The request", "world.trace\nfrom  12.4, -86.0, 1.1", WIDTH);
                talk::step(ui, "kit-step-2", "Tried a rock by the doorway", "Blocked the door", true, WIDTH);
            });
        }
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "What can be done with an answer");
        let act = |id, icon, words, off| Act { id, icon, words, does: "Does nothing here", off };
        states::acts(ui, &[act("kit-copy", Icon::Copy, "Copy", None), act("kit-again", Icon::Refresh, "Ask again", None), act("kit-back", Icon::Undo, "Take back", Some("This answer changed nothing"))], WIDTH);
        states::newest(ui, "kit-newest", "2 new answers");
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "A question, the list, and who can answer");
        for (n, words) in ["The front door", "The roof"].into_iter().enumerate() {
            let id = ["kit-choice-1", "kit-choice-2"][n];
            Choose { id, words, means: "", number: n + 1, of: 2, on: n == 0, several: false }.show(ui, WIDTH);
        }
        let chat = |id, more, mark, name, line, here| Chat { id, more, mark, name, line, note: "2 min", here };
        chat("kit-chat-1", "kit-more-1", Mark::Dot(t::GOLD), "Cover at red base", "Wants to start a game with four bots", true).show(ui, WIDTH);
        chat("kit-chat-2", "kit-more-2", Mark::Ring, "Evening sky", "Working: baking the light round the bases", false).show(ui, WIDTH);
        chat("kit-chat-3", "kit-more-3", Mark::None, "Sea wall lights", "Six lamps moved, all kept", false).show(ui, WIDTH);
        states::who(ui, "Codex", "Not on this computer", &Button::new("kit-who", "Get it", "Does nothing here"), WIDTH);
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "A change");
        talk::change_card(ui, WIDTH, t::ACCENT, || {
            talk::head(ui, "kit-head", Icon::Rock, "Red base", "3 rocks added", WIDTH);
            talk::foot(ui, WIDTH, |foot| {
                let keep = Button::new("kit-keep", "Keep", "Keeps the change").tone(Tone::Primary);
                let more = Button::new("kit-more", "3 changes", "Shows each").tone(Tone::Link);
                talk::actions(ui, foot.width(), None, &[keep], &[more]);
            });
        });
        ui.dummy([1.0, space::EDGE]);
        talk::card(ui, WIDTH, t::GOLD, |w| {
            talk::asks(ui, "Start a game with four bots?", w);
            talk::says(ui, "It plays coagulation with your draft.", t::DIM, w);
            talk::change(ui, "Mass", "1700", "2600", None, w);
            talk::change(ui, "Name", "warthog", "", Some("A tag keeps its name"), w);
        });
        ui.dummy([1.0, space::EDGE]);
        heading(ui, "Before anything is said");
        talk::welcome(ui, "What shall we change?", "", 1.0, WIDTH);
        talk::suggestion(ui, "kit-suggestion", "Give Red base more cover", 1.0, WIDTH);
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
