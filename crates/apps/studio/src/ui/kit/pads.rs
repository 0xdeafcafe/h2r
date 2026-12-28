//! The two hand controllers of a headset, drawn, with what each button does
//! beside it. A button is pressed on its words or on the picture, what it
//! does is carried to another ([`super::drag`]), and it answers by its place
//! in the list the screen gave.

use dear_imgui_rs::Ui;

use super::drag::{self, Cargo, Carried};
use super::icon::Icon;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, mid, past_tab, text, touch};
use crate::theme::{self, Paint};

/// The box a controller is drawn in.
const BOX: [f32; 2] = [100.0, 120.0];
/// The least and the most the words of a button take beside it.
const WORDS_W: f32 = 104.0;
const WORDS_MOST: f32 = 240.0;
/// Which strip an action that is carried belongs to.
pub(crate) const ACTION: &str = "controller-action";
/// Between the words and the controller, where the lines go.
const GAP: f32 = 12.0;

/// A button and what it does.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Pad<'a> {
    /// Which it is: one of [`SHAPES`].
    pub input: &'a str,
    /// What it is called: "Left grip".
    pub name: &'a str,
    /// What it does in the game, beside the picture.
    pub words: &'a str,
    /// What a press on it here does.
    pub does: &'a str,
    pub picked: bool,
    /// The next press on the controller goes here.
    pub waits: bool,
    pub changed: bool,
    /// More than one thing is on it at once.
    pub clash: bool,
    /// What it does, to be carried away: its key and its name.
    pub carries: Option<(&'a str, &'a str)>,
}

/// What was done to the picture: buttons by their place in the list.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct PadHit {
    pub pressed: Option<usize>,
    /// The action of this key was dropped on this button.
    pub dropped: Option<(usize, String)>,
}

/// An action called `name`, on its way to a button.
pub(crate) fn carried(key: &str, name: &str) -> Carried {
    Carried { what: Cargo::Entry { of: ACTION.to_owned(), key: key.to_owned() }, name: name.to_owned(), icon: Icon::Controller, picture: None, count: 1 }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    /// A round button, with its letter.
    Round { r: f32, letter: &'static str },
    /// The stick: a ring round its cap.
    Stick,
    /// A trigger or a grip, this far each way from its middle.
    Long { half: [f32; 2] },
}

/// Each button: whether it is on the left controller, its middle and its
/// shape. All are given as the left one has them; the right is its mirror.
const SHAPES: [(&str, bool, [f32; 2], Shape); 10] = [
    ("left_trigger", true, [50.0, 9.0], Shape::Long { half: [16.0, 6.0] }),
    ("y", true, [66.0, 31.0], Shape::Round { r: 6.5, letter: "Y" }),
    ("left_stick", true, [39.0, 40.0], Shape::Stick),
    ("x", true, [64.0, 49.0], Shape::Round { r: 6.5, letter: "X" }),
    ("left_grip", true, [74.0, 82.0], Shape::Long { half: [5.0, 13.0] }),
    ("right_trigger", false, [50.0, 9.0], Shape::Long { half: [16.0, 6.0] }),
    ("b", false, [66.0, 31.0], Shape::Round { r: 6.5, letter: "B" }),
    ("right_stick", false, [39.0, 40.0], Shape::Stick),
    ("a", false, [64.0, 49.0], Shape::Round { r: 6.5, letter: "A" }),
    ("right_grip", false, [74.0, 82.0], Shape::Long { half: [5.0, 13.0] }),
];

/// Where a controller stands on the screen.
#[derive(Clone, Copy)]
struct Place {
    min: [f32; 2],
    scale: f32,
    left: bool,
}

impl Place {
    fn at(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        let x = if self.left { x } else { BOX[0] - x };
        [self.min[0] + x * self.scale, self.min[1] + y * self.scale]
    }

    /// The corners of the box `half` each way round `at`.
    fn round(&self, at: [f32; 2], half: [f32; 2]) -> [[f32; 2]; 2] {
        let [x, y] = self.at(at);
        let [w, h] = half.map(|v| v * self.scale);
        [[x - w, y - h], [x + w, y + h]]
    }
}

fn half(shape: Shape) -> [f32; 2] {
    match shape {
        Shape::Round { r, .. } => [r; 2],
        Shape::Stick => [13.0; 2],
        Shape::Long { half } => half,
    }
}

/// The controller with nothing on it.
fn body(dl: &Paint, on: &Place) {
    for (colour, out) in [(t::LINE, 1.5), (t::BUTTON, 0.0)] {
        let [a, b] = on.round([58.0, 86.0], [15.0 + out, 32.0 + out]);
        dl.add_rect(a, b, theme::ink(colour)).rounding(14.0 * on.scale).filled(true).build();
        dl.add_circle(on.at([52.0, 41.0]), (30.0 + out) * on.scale, theme::ink(colour)).filled(true).build();
    }
}

fn ink_of(pad: &Pad<'_>, at: &Touch, over: bool) -> [f32; 4] {
    match pad {
        Pad { waits: true, .. } => t::GOLD,
        Pad { picked: true, .. } => t::ACCENT,
        Pad { clash: true, .. } => t::WARN,
        _ if at.hovered || at.focused || over => t::LINK,
        _ => t::LABEL,
    }
}

fn button(ui: &Ui, dl: &Paint, on: &Place, at: [f32; 2], shape: Shape, colour: [f32; 4], lit: bool) {
    let ink = theme::ink(colour);
    let inside = theme::ink(if lit { colour } else { t::WELL });
    let [a, b] = on.round(at, half(shape));
    match shape {
        Shape::Round { r, letter } => {
            dl.add_circle(on.at(at), r * on.scale, inside).filled(true).build();
            dl.add_circle(on.at(at), r * on.scale, ink).filled(false).build();
            let w = ui.calc_text_size(letter)[0];
            let words = if lit { t::WELL } else { colour };
            text(ui, dl, ((a[0] + b[0] - w) * 0.5).round(), a[1], b[1] - a[1], w + 1.0, words, letter);
        }
        Shape::Stick => {
            dl.add_circle(on.at(at), 12.0 * on.scale, theme::ink(t::WELL)).filled(true).build();
            dl.add_circle(on.at(at), 12.0 * on.scale, ink).filled(false).build();
            dl.add_circle(on.at(at), 7.5 * on.scale, inside).filled(true).build();
            dl.add_circle(on.at(at), 7.5 * on.scale, ink).filled(false).build();
        }
        Shape::Long { .. } => {
            dl.add_rect(a, b, inside).rounding(4.0 * on.scale).filled(true).build();
            dl.add_rect(a, b, ink).rounding(4.0 * on.scale).build();
        }
    }
}

/// What a drop of the action `key` on a button does, or why it can't.
pub(crate) type Says<'a> = &'a dyn Fn(usize, &str) -> Result<String, String>;

/// One controller in `w` points and `high`, its words on the outer side.
fn controller(ui: &Ui, id: &str, pads: &[Pad<'_>], left: bool, [w, high]: [f32; 2], says: Says<'_>, hit: &mut PadHit) {
    let [x, y] = ui.cursor_screen_pos();
    let scale = high / BOX[1];
    let wide = BOX[0] * scale;
    let words_w = (w - wide - GAP).max(1.0);
    let place = Place { min: [if left { x + words_w + GAP } else { x }, y], scale, left };
    let words_x = if left { x } else { x + wide + GAP };
    let dl = theme::paint();
    body(&dl, &place);
    let here = SHAPES.iter().filter(|(_, l, ..)| *l == left);
    for (row, (input, _, at, shape)) in here.enumerate() {
        let Some((n, pad)) = pads.iter().enumerate().find(|(_, p)| p.input == *input) else { continue };
        let tip = Tip::new(pad.name, pad.does);
        let [a, b] = place.round(*at, half(*shape));
        ui.set_cursor_screen_pos(a);
        let shown = past_tab(ui, || touch(ui, &format!("##{id}-{input}-part"), [b[0] - a[0], b[1] - a[1]], &tip));
        let top = y + (row as f32 * high / 5.0).round() + mid(0.0, high / 5.0, size::ROW).round();
        ui.set_cursor_screen_pos([words_x, top]);
        let on = touch(ui, &label(pad.words, &format!("{id}-{input}")), [words_w, size::ROW], &tip);
        let colour = ink_of(pad, &on, shown.hovered);
        let lit = pad.picked || pad.waits;
        if let Some((key, name)) = pad.carries {
            drag::carry(ui, &on, || carried(key, name));
            drag::carry(ui, &shown, || carried(key, name));
        }
        for (from, to) in [(on.min, on.max), (a, b)] {
            let takes = |c: &Carried| match &c.what {
                Cargo::Entry { of, key } if of == ACTION => Some(says(n, key)),
                _ => None,
            };
            if let Some(Carried { what: Cargo::Entry { key, .. }, .. }) = drag::land(ui, from, to, takes) {
                hit.dropped = Some((n, key));
            }
        }
        fill(&dl, on.min, on.max, if lit { t::SELECTED_IDLE } else { on.ease(t::FIELD, t::BUTTON_HOVER, t::BUTTON_PRESS) });
        line(&dl, on.min, on.max, if lit || pad.clash { colour } else { t::LINE });
        if pad.changed {
            fill(&dl, on.min, [on.min[0] + 3.0, on.max[1]], t::TEXT);
        }
        let room = words_w - 2.0 * space::WORD;
        text(ui, &dl, on.min[0] + space::WORD, on.min[1], size::ROW, room, if lit { t::TEXT } else { t::LABEL }, &crate::ui::kit::words::fit(ui, pad.words, room));
        on.ring(ui, &dl, false);
        // The line goes from the words to the button's near side.
        let from = [if left { on.max[0] } else { on.min[0] }, (on.min[1] + on.max[1]) * 0.5];
        let to = [if left { a[0] } else { b[0] }, (a[1] + b[1]) * 0.5];
        dl.add_line(from, to, theme::ink(if lit || pad.clash || on.hovered || shown.hovered { colour } else { t::LINE })).build();
        button(ui, &dl, &place, *at, *shape, colour, lit);
        if on.clicked || shown.clicked {
            hit.pressed = Some(n);
        }
    }
    end_at(ui, [x, y + high]);
}

/// How wide a controller is that is `high`, with its words.
fn wide_of(high: f32, words: f32) -> f32 {
    BOX[0] * high / BOX[1] + GAP + words
}

/// Both controllers in the middle of `w` points, each `high`: side by side,
/// or one under the other where they do not fit.
pub(crate) fn show(ui: &Ui, id: &str, pads: &[Pad<'_>], [w, high]: [f32; 2], says: Says<'_>) -> PadHit {
    let [x, y] = ui.cursor_screen_pos();
    let mut hit = PadHit::default();
    let half = ((w - 2.0 * GAP) * 0.5).floor();
    if half >= wide_of(high, WORDS_W) {
        let half = half.min(wide_of(high, WORDS_MOST).floor());
        let from = x + ((w - 2.0 * (half + GAP)) * 0.5).floor();
        ui.set_cursor_screen_pos([from, y]);
        controller(ui, id, pads, true, [half, high], says, &mut hit);
        ui.set_cursor_screen_pos([from + half + 2.0 * GAP, y]);
        controller(ui, id, pads, false, [half, high], says, &mut hit);
        end_at(ui, [x, y + high]);
        return hit;
    }
    let one = w.min(wide_of(high, WORDS_MOST)).floor();
    let from = x + ((w - one) * 0.5).floor();
    ui.set_cursor_screen_pos([from, y]);
    controller(ui, id, pads, true, [one, high], says, &mut hit);
    ui.set_cursor_screen_pos([from, y + high + GAP]);
    controller(ui, id, pads, false, [one, high], says, &mut hit);
    end_at(ui, [x, y + 2.0 * high + GAP]);
    hit
}

/// How tall [`show`] draws each controller in `w` by `h` points, `least` at
/// the least: as tall as both fit.
pub(crate) fn high_in([w, h]: [f32; 2], least: f32) -> f32 {
    let beside = (((w - 2.0 * GAP) * 0.5 - GAP - WORDS_W) * BOX[1] / BOX[0]).min(h);
    let under = ((h - GAP) * 0.5).min((w - GAP - WORDS_W) * BOX[1] / BOX[0]);
    beside.max(under).max(least).floor()
}

#[cfg(test)]
mod tests {
    use super::*;
    use workspace::vr_tuning::Input;

    #[test]
    fn every_input_that_can_be_set_is_on_the_picture() {
        for input in Input::ALL {
            assert_eq!(SHAPES.iter().filter(|s| s.0 == input.id()).count(), 1, "{}", input.id());
        }
        assert_eq!(SHAPES.len(), Input::ALL.len());
    }

    #[test]
    fn the_controllers_are_as_tall_as_both_of_them_fit() {
        let fits = |[w, h]: [f32; 2], high: f32| {
            let beside = high <= h && (w - 2.0 * GAP) * 0.5 >= wide_of(high, WORDS_W);
            beside || 2.0 * high + GAP <= h && w >= wide_of(high, WORDS_W)
        };
        for room in [[1200.0, 700.0], [560.0, 700.0], [900.0, 260.0]] {
            let high = high_in(room, 120.0);
            assert!(high > 120.0 && fits(room, high) && !fits(room, high + 4.0), "{room:?}: {high}");
        }
        assert_eq!(high_in([200.0, 100.0], 120.0), 120.0);
    }

    #[test]
    fn the_right_controller_is_the_left_ones_mirror() {
        let left = Place { min: [0.0; 2], scale: 1.0, left: true };
        let right = Place { left: false, ..left };
        assert_eq!(left.at([39.0, 40.0]), [39.0, 40.0]);
        assert_eq!(right.at([39.0, 40.0]), [61.0, 40.0]);
        assert_eq!(right.round([50.0, 9.0], [16.0, 6.0]), left.round([50.0, 9.0], [16.0, 6.0]));
    }

    #[test]
    fn no_button_lies_over_another() {
        for (n, (name, side, at, shape)) in SHAPES.iter().enumerate() {
            for (other, s, o, os) in &SHAPES[n + 1..] {
                if side != s {
                    continue;
                }
                let (a, b) = (half(*shape), half(*os));
                let apart = (0..2).any(|k| (at[k] - o[k]).abs() >= a[k] + b[k]);
                assert!(apart, "{name} and {other}");
            }
        }
    }
}
