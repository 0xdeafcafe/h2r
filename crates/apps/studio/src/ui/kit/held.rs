//! The four steps past a stop, on the bar of a script editor
//! (docs/apps/studio/component-kit.md, "Steps past a stop"). The page says
//! why they are off and does the one that is pressed.

use dear_imgui_rs::Ui;

use super::bar;
use super::button::{Button, Tone};
use super::tips::Bound;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Past {
    On,
    Over,
    In,
    Out,
}

/// A step: the end of its id, its words, its key as the table of keys says
/// it, and what it does.
const STEPS: [(Past, &str, &str, &str, &str); 4] = [
    (Past::On, "carry-on", "Carry on", "Let the held script carry on, or play", "Lets the held script and the game go on"),
    (Past::Over, "step", "Step", "Step to the next call", "Runs this call and holds at the next one"),
    (Past::In, "step-in", "Step in", "Step into the script it calls", "Goes into the script this call runs, and holds there"),
    (Past::Out, "step-out", "Step out", "Step out to the script that called it", "Runs to the end of this script and holds where it was called"),
];

/// Draws them, their ids starting with `id`. The one that was pressed.
pub(crate) fn steps(ui: &Ui, id: &str, off: Option<&str>) -> Option<Past> {
    let mut pressed = None;
    for (n, (past, end, words, key, does)) in STEPS.into_iter().enumerate() {
        if n > 0 {
            bar::next(ui);
        }
        let tone = if past == Past::On && off.is_none() { Tone::Primary } else { Tone::Plain };
        if Button::new(&format!("{id}-{end}"), words, does).tone(tone).key(Bound::Panel(key)).off(off).show(ui) {
            pressed = Some(past);
        }
    }
    pressed
}
