//! Passive shortcut caps for tooltips, the title bar and binding cells.

use dear_imgui_rs::Ui;

use crate::theme::{self, Paint};

use super::super::{tokens as t, touch, words};

pub(crate) const HEIGHT: f32 = 16.0;
pub(crate) const COMPACT_HEIGHT: f32 = 14.0;

const BORDER: f32 = 1.0;
const INSET: f32 = 4.0 + BORDER;
const COMMAND: &str = "⌘";
const COMMAND_MIN: f32 = 27.5;

/// Width of an outlined cap in points, including its padding and border.
pub(crate) fn width(ui: &Ui, chord: &str) -> f32 {
    outlined_width(chord, || {
        let _caption = words::push_caption(ui);
        let _size = ui.push_font_with_size(None, theme::CAPTION_SIZE);
        label_width(ui, chord)
    })
}

fn outlined_width(chord: &str, advance: impl FnOnce() -> f32) -> f32 {
    match chord {
        "" => 0.0,
        _ if chord.contains(COMMAND) => (advance() + 2.0 * INSET).max(COMMAND_MIN),
        _ => advance() + 2.0 * INSET,
    }
}

/// Paint a centred cap within its allotted rectangle. The caller supplies
/// the width and chooses the compact or standard height.
pub(crate) fn draw(ui: &Ui, dl: &Paint, [a, b]: [[f32; 2]; 2], chord: &str) {
    if chord.is_empty() || b[0] <= a[0] || b[1] <= a[1] {
        return;
    }
    touch::fill(dl, a, b, t::POPUP);
    touch::line(dl, a, b, t::BUTTON_LINE);

    let _caption = words::push_caption(ui);
    let _size = ui.push_font_with_size(None, theme::CAPTION_SIZE);
    let box_width = b[0] - a[0];
    let height = b[1] - a[1];
    let advance = label_width(ui, chord);
    let room = box_width - 2.0 * INSET;
    if advance <= box_width - 2.0 * BORDER {
        let left = a[0] + (box_width - advance) * 0.5;
        label(ui, chord, [left, a[1]], height, |at, run| dl.add_text(at, theme::ink(t::LABEL), run));
    } else if room > 0.0 {
        let _clip = dl.clip([a[0] + BORDER, a[1]], [b[0] - BORDER, b[1]]);
        touch::text(ui, dl, a[0] + INSET, a[1], height, room, t::LABEL, chord);
    }
}

/// The advance in the caller's font, with Command at body size so it
/// reads alongside the caption letters.
pub(super) fn label_width(ui: &Ui, chord: &str) -> f32 {
    runs(ui, chord, |_, _| {})
}

pub(super) fn label(ui: &Ui, chord: &str, [x, y]: [f32; 2], height: f32, mut draw: impl FnMut([f32; 2], &str)) {
    runs(ui, chord, |advance, run| draw([x + advance, words::text_top(ui, y, height)], run));
}

fn runs(ui: &Ui, chord: &str, mut draw: impl FnMut(f32, &str)) -> f32 {
    let mut advance = 0.0;
    let mut run = |text: &str| {
        draw(advance, text);
        advance += ui.calc_text_size(text)[0];
    };
    for (i, text) in chord.split(COMMAND).enumerate() {
        if i != 0 {
            let _command = ui.push_font_with_size(None, theme::FONT_SIZE);
            run(COMMAND);
        }
        if !text.is_empty() {
            run(text);
        }
    }
    advance
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_keep_the_fractional_command_width_and_measure_other_chords() {
        assert_eq!(outlined_width("⌘K", || 15.0), 27.5);
        assert_eq!(outlined_width("⌘S", || 13.0), 27.5);
        assert_eq!(outlined_width("⌘Space", || 36.0), 46.0);
        assert_eq!(outlined_width("Ctrl+K", || 29.0), 39.0);
        assert_eq!(outlined_width("⌥⌘K", || 21.0), 31.0);
        assert_eq!(outlined_width("", || 0.0), 0.0);
    }
}
