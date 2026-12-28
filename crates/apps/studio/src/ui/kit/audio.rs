//! Interactive audio plots. The caller owns the values, DSP and undo.

mod eq;
pub(crate) mod pencil;
mod space;

pub(crate) use eq::{Equaliser, EqHit};
pub(crate) use space::{DistanceHit, DistanceRings, Variation, VariationHit};

use dear_imgui_rs::{Key, MouseCursor, Ui};

use super::tips::{Bound, Tip};
use super::tokens::{self as t, size};
use super::touch::{Touch, fill, line, text, touch};
use crate::theme::{self, Paint};

const HANDLE: f32 = 12.0;

fn add(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] + b[0], a[1] + b[1]]
}

fn sub(a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    [a[0] - b[0], a[1] - b[1]]
}

fn place(a: [f32; 2], b: [f32; 2], at: [f32; 2]) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * at[0], b[1] - (b[1] - a[1]) * at[1]]
}

fn fraction(a: [f32; 2], b: [f32; 2], at: [f32; 2]) -> [f32; 2] {
    [((at[0] - a[0]) / (b[0] - a[0])).clamp(0.0, 1.0), ((b[1] - at[1]) / (b[1] - a[1])).clamp(0.0, 1.0)]
}

fn handle(ui: &Ui, at: [f32; 2], label: &str, name: &str, note: &str) -> Touch {
    ui.set_cursor_screen_pos(sub(at, [HANDLE * 0.5; 2]));
    let on = touch(ui, label, [HANDLE; 2], &Tip::new(name, note).key(Bound::Focused("Arrow keys")));
    if on.hovered || on.held {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
    }
    on.ring(ui, &theme::paint(), false);
    on
}

fn arrows(ui: &Ui, on: &Touch) -> [f32; 2] {
    let move_by = |a, b| (u8::from(on.key(ui, b)) as f32) - (u8::from(on.key(ui, a)) as f32);
    [move_by(Key::LeftArrow, Key::RightArrow), move_by(Key::DownArrow, Key::UpArrow)]
}

fn horizontal(dl: &Paint, a: [f32; 2], b: [f32; 2], y: f32, ink: [f32; 4]) {
    fill(dl, [a[0], y.round()], [b[0], y.round() + 1.0], ink);
}

fn vertical(dl: &Paint, a: [f32; 2], b: [f32; 2], x: f32, ink: [f32; 4]) {
    fill(dl, [x.round(), a[1]], [x.round() + 1.0, b[1]], ink);
}

fn say(ui: &Ui, dl: &Paint, at: [f32; 2], width: f32, colour: [f32; 4], words: &str) {
    text(ui, dl, at[0], at[1], size::CAPTION_LINE, width, colour, words);
}

/// Peak meter in dBFS. An absent value leaves that reading blank.
pub(crate) fn meter(ui: &Ui, id: &str, room: [f32; 2], level_db: Option<f32>, peak_db: Option<f32>) {
    const FLOOR: f32 = -60.0;
    const GOOD: [f32; 2] = [-18.0, -6.0];
    const RED: f32 = -3.0;
    let on = touch(ui, &format!("##{id}"), room, &Tip::new("How loud", "The current level and the highest measured peak, in dBFS"));
    let (a, b) = (on.min, on.max);
    if room[0] < 2.0 || room[1] < 12.0 {
        return;
    }
    let dl = theme::paint();
    let annotated = room[1] >= 60.0;
    let x = |db: f32| a[0] + room[0] * ((db - FLOOR) / -FLOOR).clamp(0.0, 1.0);
    let top = a[1] + if annotated { 20.0 } else { 2.0 };
    let foot = b[1] - if annotated { 22.0 } else { 2.0 };
    fill(&dl, [a[0], top], [b[0], foot], t::WELL);
    for n in 0..120 {
        let db = FLOOR + n as f32 * 0.5;
        let ink = if db >= RED { t::ERROR } else if db > GOOD[1] { t::WARN } else { t::OK };
        let lit = level_db.is_some_and(|level| db <= level);
        let bar_end = (x(db + 0.5) - 1.0).max(x(db));
        fill(&dl, [x(db), top + 2.0], [bar_end, foot - 2.0], theme::faded(ink, if lit { 1.0 } else { 0.16 }));
    }
    line(&dl, [a[0], top], [b[0], foot], t::LINE);
    vertical(&dl, [a[0], top], [b[0], foot], x(RED), t::ERROR);
    if let Some(peak) = peak_db.filter(|p| p.is_finite()) {
        vertical(&dl, [a[0], top + 2.0], [b[0], foot - 2.0], x(peak).min(b[0] - 2.0), t::MARK);
    }
    if annotated {
        for (range, name, ink) in [(GOOD, "Good", t::OK), ([RED, 0.0], "Too loud", t::ERROR)] {
            let [from, to] = range.map(x);
            horizontal(&dl, [from, a[1]], [to, b[1]], top - 4.0, ink);
            let name_w = ui.calc_text_size(name)[0];
            say(ui, &dl, [((from + to - name_w) * 0.5).clamp(a[0], (b[0] - name_w).max(a[0])), a[1]], name_w + 1.0, ink, name);
        }
        let ticks: &[i32] = if room[0] >= 440.0 { &[-60, -48, -36, -24, -18, -12, -6, -3, 0] } else { &[-60, -36, -18, -6, 0] };
        for db in ticks {
            let words = db.to_string();
            let w = ui.calc_text_size(&words)[0];
            say(ui, &dl, [(x(*db as f32) - w * 0.5).clamp(a[0], (b[0] - w).max(a[0])), foot + 4.0], w + 1.0, t::DIM, &words);
        }
    }
}
