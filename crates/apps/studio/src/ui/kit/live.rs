//! What a pane shows of a running game, in room of its own
//! (docs/apps/studio/component-kit.md, "What follows the running game"). The
//! game answers when it likes, and a row or a button must not move while it
//! is being pressed: a list keeps its height however many rows the game has,
//! and what comes and goes has a place that is empty the rest of the time.

use dear_imgui_rs::Ui;

use super::button::{Button, Tone};
use super::feedback::{self, Level};
use super::icon;
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{aside, cut_to, end_at, label, mid, scroll, text, touch};
use crate::plain;
use crate::theme;

/// How tall the place of a [`note`] is, with words in it or none.
pub(crate) const NOTE: f32 = size::BAND;

/// How bad a message is, the worst the most.
fn weight(level: Level) -> u8 {
    match level {
        Level::Info => 0,
        Level::Done => 1,
        Level::Warning => 2,
        Level::Error => 3,
    }
}

/// The message with the most to say, the first of those that are as bad.
fn worst(said: &[(Level, String)]) -> Option<usize> {
    (0..said.len()).rev().max_by_key(|n| weight(said[*n].0))
}

/// The place of what is said now and then, across the pane: one line, the
/// worst of `said`, with how many more there are. Its tooltip has them all.
/// With nothing to say it is as tall, and empty.
pub(crate) fn note(ui: &Ui, id: &str, said: &[(Level, String)]) {
    note_with(ui, id, said, None);
}

/// [`note`], with the one thing there is to do about it at its right. Whether
/// that was pressed.
pub(crate) fn note_with(ui: &Ui, id: &str, said: &[(Level, String)], act: Option<(&str, &str)>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0];
    let mut pressed = false;
    if let Some(n) = worst(said) {
        let act_id = format!("{id}-act");
        let button = act.map(|(words, does)| Button::new(&act_id, words, does).tone(Tone::Link));
        let act_w = button.as_ref().map_or(0.0, |b| b.natural(ui) + space::WORD);
        let (level, words) = &said[n];
        let shown = plain::shown(words);
        let words = match said.len() {
            1 => shown.into_owned(),
            all => format!("{shown} (and {} more)", all - 1),
        };
        let rest: Vec<_> = said.iter().enumerate().filter(|(m, _)| *m != n).map(|(_, (_, words))| plain::shown(words)).collect();
        let rest = rest.join(". ");
        let tip = Tip::new(&words, "What the running game last said of itself").note(&rest).only_says();
        let wide = (w - 2.0 * space::EDGE - act_w).max(1.0);
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        let on = aside(ui, || touch(ui, &label(&words, id), [wide, NOTE], &tip));
        icon::draw(ui, level.icon(), [on.min[0], mid(y, NOTE, size::ICON)]);
        let at = on.min[0] + size::ICON + space::ICON;
        let fits = crate::ui::kit::words::fit(ui, &words, on.max[0] - at);
        cut_to(&words, &fits);
        text(ui, &theme::paint(), at, y, NOTE, on.max[0] - at, t::TEXT, &words);
        if let Some(button) = button {
            ui.set_cursor_screen_pos([x + w - space::EDGE - act_w + space::WORD, mid(y, NOTE, size::BUTTON)]);
            pressed = button.show(ui);
        }
    }
    end_at(ui, [x, y + NOTE]);
    pressed
}

/// A [`note`] at the top of `room`. The room under it, which is the same
/// with something said and with nothing.
pub(crate) fn above(ui: &Ui, id: &str, said: &[(Level, String)], room: [f32; 2]) -> [f32; 2] {
    note(ui, id, said);
    under(room)
}

/// What a [`note`] at the top of `room` leaves.
pub(crate) fn under([w, h]: [f32; 2]) -> [f32; 2] {
    [w, (h - NOTE).max(1.0)]
}

/// Room `h` tall for what the game may have more of or less: past its foot
/// it scrolls.
pub(crate) fn room(ui: &Ui, id: &str, h: f32, body: impl FnOnce()) {
    scroll(ui, id, [ui.content_region_avail()[0], h], body);
}

/// The `count` rows the game has now, drawn by `body`, in the room of
/// `rows` of them. With none, `none` stands there.
pub(crate) fn list(ui: &Ui, id: &str, rows: usize, count: usize, none: &str, body: impl FnOnce()) {
    room(ui, id, rows as f32 * size::ROW, || {
        if count > 0 {
            return body();
        }
        let [x, y] = ui.cursor_screen_pos();
        let w = ui.content_region_avail()[0] - 2.0 * space::EDGE;
        ui.set_cursor_screen_pos([x + space::EDGE, y]);
        feedback::message(ui, Level::Info, none, w.max(1.0));
        end_at(ui, [x, y + size::ROW]);
    });
}

/// How many rows a list with nothing under it has: what is left of the
/// pane, and `least` where that is less.
pub(crate) fn rest(ui: &Ui, least: usize) -> usize {
    ((ui.content_region_avail()[1] / size::ROW).floor().max(0.0) as usize).max(least)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_note_says_the_worst_and_the_first_of_those() {
        let said = |all: &[Level]| all.iter().enumerate().map(|(n, l)| (*l, n.to_string())).collect::<Vec<_>>();
        assert_eq!(worst(&[]), None);
        assert_eq!(worst(&said(&[Level::Info, Level::Warning, Level::Error, Level::Error])), Some(2));
        assert_eq!(worst(&said(&[Level::Info, Level::Info])), Some(0));
    }
}
