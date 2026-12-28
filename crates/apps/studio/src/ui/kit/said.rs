//! What a running game says, as lines over the foot of its picture: the
//! newest at the bottom, each as wide as its words, so the picture beside a
//! short one can still be pressed. The one under the pointer is joined to
//! the thing it is about.

use dear_imgui_rs::{Key, Ui};

use super::feedback::Level;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{end_at, fill, label, line, mid, still, text, touch};
use super::{icon, key_strip, words};
use crate::theme;

const HEIGHT: f32 = 20.0;
const PITCH: f32 = HEIGHT + 1.0;
const PAD: f32 = 8.0;
const GAP: f32 = 6.0;
const ICON: f32 = 14.0;
/// Before the key and what it does, on the line under the pointer.
const BEFORE_KEY: f32 = 14.0;
const RETURN: &str = "\u{23ce}";

/// One line.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Line<'a> {
    pub id: &'a str,
    pub level: Level,
    /// What it is about, in bold.
    pub who: &'a str,
    pub words: &'a str,
    /// How often it was said. 1 shows nothing.
    pub times: u32,
    /// How strong it is drawn, 1 while it is new.
    pub strong: f32,
    /// What a press does, for its tooltip. "" for nothing to go to.
    pub does: &'a str,
    /// What Return does while the pointer is on it. "" for nothing.
    pub open: &'a str,
    /// More of it, for the tooltip.
    pub note: &'a str,
}

/// What was done to a line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Hit {
    /// Pressed: go to what it is about.
    Go,
    /// Return: open what it is about.
    Open,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Out {
    pub hit: Option<(usize, Hit)>,
    /// The line under the pointer, and the end a connector leaves it at.
    pub over: Option<(usize, [f32; 2])>,
}

/// How many lines fit in a picture `height` tall and leave most of it.
pub(crate) fn room_for(height: f32) -> usize {
    ((height * 0.4 / PITCH) as usize).min(7)
}

/// How tall `lines` are.
pub(crate) fn height(lines: usize) -> f32 {
    lines as f32 * PITCH
}

fn count(line: &Line<'_>) -> String {
    if line.times > 1 { format!("\u{d7}{}", line.times) } else { String::new() }
}

/// Draws `lines` up from `foot`, their left end at its x, at most `room`
/// wide. `lit` is the line that was under the pointer.
pub(crate) fn lines(ui: &Ui, foot: [f32; 2], room: f32, lines: &[Line<'_>], lit: Option<&str>) -> Out {
    let mut out = Out::default();
    let was = ui.cursor_screen_pos();
    let mut y = foot[1] - height(lines.len()) + 1.0;
    for (n, l) in lines.iter().enumerate() {
        let lit = lit == Some(l.id);
        let count = count(l);
        let part = |words: &str| if words.is_empty() { 0.0 } else { GAP + ui.calc_text_size(words)[0].ceil() };
        let who = if l.who.is_empty() {
            0.0
        } else {
            let _bold = words::push_bold(ui);
            GAP + ui.calc_text_size(l.who)[0].ceil()
        };
        let key = if lit && !l.open.is_empty() { BEFORE_KEY + key_strip::cap_width(ui, RETURN) + part(l.open) } else { 0.0 };
        let full = PAD + ICON + who + part(l.words) + part(&count) + key + PAD;
        let w = full.min(room);
        ui.set_cursor_screen_pos([foot[0], y]);
        still(ui, &format!("##said-{}", l.id), [w, HEIGHT], || {
            let tip = Tip::new(l.words, l.does).note(l.note).key(if l.open.is_empty() { Bound::None } else { Bound::Focused("Return") });
            let on = touch(ui, &label(l.words, &format!("said-{}", l.id)), [w, HEIGHT], &tip);
            let dl = theme::paint();
            let strong = if on.hovered { 1.0 } else { l.strong };
            let ink = |colour| theme::faded(colour, strong);
            fill(&dl, on.min, on.max, if on.hovered { t::SAID_LIT } else { ink(t::SAID) });
            if on.hovered {
                line(&dl, on.min, on.max, t::LINK);
            }
            let [mut x, top] = on.min;
            x += PAD;
            icon::draw_on(ui, &dl, l.level.icon(), [x, mid(top, HEIGHT, ICON)], ICON, strong);
            x += ICON;
            let end = on.max[0] - PAD;
            let mut put = |words: &str, colour| {
                if !words.is_empty() {
                    x += GAP;
                    x += text(ui, &dl, x, top, HEIGHT, end - x + 1.0, ink(colour), words).ceil();
                }
            };
            {
                let _bold = words::push_bold(ui);
                put(l.who, theme::TEXT);
            }
            put(l.words, if l.level == Level::Error { theme::ERROR } else { theme::WARN });
            put(&count, theme::DIM);
            if key > 0.0 && on.hovered {
                x += BEFORE_KEY;
                x += key_strip::cap(ui, &dl, [x, top], RETURN, None, false);
                text(ui, &dl, x + GAP, top, HEIGHT, end - x - GAP + 1.0, theme::TEXT, l.open);
            }
            if on.hovered {
                out.over = Some((n, [on.max[0], (on.min[1] + on.max[1]) * 0.5]));
                if !l.open.is_empty() && !crate::ui::interact::text_active(ui) && ui.is_key_pressed(Key::Enter) {
                    out.hit = Some((n, Hit::Open));
                }
            }
            if on.clicked && !l.does.is_empty() && out.hit.is_none() {
                out.hit = Some((n, Hit::Go));
            }
            on.ring(ui, &dl, false);
        });
        y += PITCH;
    }
    end_at(ui, was);
    out
}

/// The line from `from`, the end of a line of words, to `to`, the thing it
/// is about, inside `min`..`max`.
pub(crate) fn connector(from: [f32; 2], to: [f32; 2], min: [f32; 2], max: [f32; 2]) {
    if (0..2).any(|i| to[i] < min[i] || to[i] > max[i]) || to[0] <= from[0] + space::WORD {
        return;
    }
    let dl = theme::paint();
    let _clip = dl.clip(min, max);
    // Level with the words, then up to the thing at a slope.
    let rise = (from[1] - to[1]).abs();
    let turn = [(to[0] - rise * 0.8).max(from[0]), from[1]];
    for (colour, thick) in [(t::SAID_SHADE, 4.0), (t::KEYFRAME, 1.5)] {
        dl.add_polyline(vec![from, turn, to], theme::ink(colour)).thickness(thick).build();
    }
    dl.add_circle(to, 4.0, theme::ink(t::KEYFRAME)).build();
}

/// The strip at the picture's foot the lines stand clear of.
pub(crate) const CAPTION: f32 = size::TOOL + space::WORD;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_low_picture_has_fewer_lines_and_a_tall_one_no_more_than_seven() {
        assert_eq!(room_for(100.0), 1);
        assert_eq!(room_for(200.0), 3);
        assert_eq!(room_for(2000.0), 7);
        assert_eq!(room_for(20.0), 0);
        assert_eq!(height(7), 147.0);
    }
}
