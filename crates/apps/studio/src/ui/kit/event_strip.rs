//! A short sequence of events. Each stop links to its source in the log.
//! The figures identify participants, not positions in the level.

use dear_imgui_rs::{Key, Ui};

use super::tips::{Bound, Tip};
use super::tokens::{self as t, space};
use super::touch::{end_at, fill, text, touch};
use crate::theme;

#[derive(Clone, Copy)]
pub(crate) enum Mark {
    Player(u8),
    Object,
    Zone,
    Points(i32),
}

pub(crate) struct Event {
    pub tick: u32,
    pub name: &'static str,
    pub detail: String,
    pub left: (Mark, Option<u8>),
    pub right: (Mark, Option<u8>),
}

fn mark(ui: &Ui, [x, y]: [f32; 2], (mark, team): (Mark, Option<u8>)) {
    let dl = theme::paint();
    let ink = team.map_or_else(|| theme::look_colour(t::DIM), |id| {
        let [r, g, b] = theme::team_color(i64::from(id)).map(|c| f32::from(c) / 255.0);
        [r, g, b, 1.0]
    });
    let label = |words: String| {
        let w = ui.calc_text_size(&words)[0].ceil();
        text(ui, &dl, x - (w * 0.5).floor(), y - 10.0, 20.0, w + 1.0, t::TEXT, &words);
    };
    match mark {
        Mark::Player(player) => {
            dl.add_circle([x, y], 11.0, theme::value_ink(ink)).thickness(2.0).build();
            label(player.to_string());
        }
        Mark::Points(n) => label(format!("{n:+}")),
        Mark::Zone => {
            dl.add_circle([x, y], 10.0, theme::value_ink(ink)).thickness(1.5).build();
            dl.add_circle([x, y], 4.0, theme::value_ink(ink)).filled(true).build();
        }
        Mark::Object => {
            super::touch::fill_value(&dl, [x - 6.0, y - 6.0], [x + 6.0, y + 6.0], ink);
        }
    }
}

/// A press returns the index, leaving the page to reveal the corresponding
/// line. This strip shares one row of space, regardless of the labels.
pub(crate) fn show(ui: &Ui, id: &str, room: [f32; 2], events: &[Event], picked: Option<usize>) -> Option<usize> {
    let [x, y] = ui.cursor_screen_pos();
    let [width, h] = room;
    let gap = space::ICON;
    let step = (width + gap) / events.len().max(1) as f32;
    let w = step - gap;
    if w < 88.0 || h < 54.0 {
        return None;
    }
    let mut pressed = None;
    for (n, event) in events.iter().enumerate() {
        let l = x + n as f32 * step;
        ui.set_cursor_screen_pos([l, y]);
        let tip = Tip::new(event.name, "Shows this event in the trace").note(&event.detail).key(Bound::Focused("Return"));
        let hit = touch(ui, &format!("##{id}-{n}"), [w, h], &tip);
        if hit.clicked || hit.key(ui, Key::Enter) {
            pressed = Some(n);
        }
        let dl = theme::paint();
        let active = picked == Some(n);
        fill(&dl, hit.min, hit.max, hit.ease(if active { t::SELECTED_IDLE } else { t::FIELD }, t::ROW_HOVER, t::SELECTED_CARD));
        let middle = l + (w * 0.5).floor();
        let line = y + ((h - 18.0) * 0.5).floor();
        let aside = (w * 0.28).min(35.0).floor();
        mark(ui, [middle - aside, line], event.left);
        mark(ui, [middle + aside, line], event.right);
        let point = middle + aside - 15.0;
        dl.add_line([middle - aside + 15.0, line], [point, line], theme::ink(t::DIM)).build();
        for dy in [-3.0, 3.0] {
            dl.add_line([point - 3.0, line + dy], [point, line], theme::ink(t::DIM)).build();
        }
        let words = format!("{} · {}", event.tick, event.name);
        let start = ((w - ui.calc_text_size(&words)[0]) * 0.5).floor().max(2.0);
        text(ui, &dl, l + start, y + h - 20.0, 18.0, w - start, t::TEXT, &words);
        if active {
            fill(&dl, [l, y + h - 2.0], [l + w, y + h], t::LINK);
        }
        hit.ring(ui, &dl, active);
    }
    end_at(ui, [x, y + h]);
    pressed
}
