//! Compact keyboard. The caller supplies the labels and lit keys for the
//! active tool. A cap is a kit touch target with a tooltip and focus ring.
use crate::theme;
use crate::ui::kit::{tips::Tip, tokens as t, touch};
use dear_imgui_rs::Ui;

const TOP: f32 = 12.0;
const SIDES: f32 = 16.0;
const BOTTOM: f32 = 16.0;
const GAP: f32 = 4.0;
const CAP_HEIGHT: f32 = 44.0;
const COMPACT_CAP_HEIGHT: f32 = 20.0;
const BORDER: f32 = 1.0;

const ROWS: &[&[&str]] = &[
    &["Escape", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "Delete"],
    &["`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "Backspace"],
    &["Tab", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "\\"],
    &["Caps", "A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "Enter"],
    &["Shift", "Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "Shift"],
    &["Ctrl", "Alt", "Cmd", "Space", "Cmd", "Alt", "Left", "Up", "Down", "Right"],
];

fn units(key: &str) -> f32 {
    match key {
        "Space" => 5.0,
        "Shift" => 2.4,
        "Enter" => 2.0,
        "Backspace" | "Caps" => 1.8,
        "Escape" | "Tab" | "Cmd" => 1.6,
        "Ctrl" | "Alt" => 1.3,
        "\\" => 1.2,
        _ => 1.0,
    }
}

fn row_spans<'a>(row: &'a [&'static str], width: f32) -> impl Iterator<Item = (f32, f32)> + 'a {
    let gaps = (row.len() - 1) as f32 * GAP;
    let borders = row.len() as f32 * 2.0 * BORDER;
    let unit = (width - 2.0 * SIDES - gaps - borders).max(0.0)
        / row.iter().map(|name| units(name)).sum::<f32>();
    let mut x = SIDES;
    row.iter().map(move |name| {
        let left = x;
        let right = left + 2.0 * BORDER + units(name) * unit;
        x = right + GAP;
        (left, right)
    })
}

fn legend(key: &str) -> &str {
    let apple = host_shell::words::apple_keys();
    match key {
        "Escape" => "Esc",
        "Backspace" if apple => "Delete",
        "Backspace" => "Back",
        "Delete" => "Del",
        "Caps" => "Caps lock",
        "Enter" if apple => "Return",
        "Ctrl" if apple => "Control",
        "Cmd" if apple => "Command",
        "Cmd" => host_shell::words::command(),
        "Alt" => host_shell::words::option(),
        "Up" => "↑",
        "Left" => "←",
        "Right" => "→",
        "Down" => "↓",
        _ => key,
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Light {
    Off,
    On,
    Picked,
    Clash,
}

const INSETS: f32 = TOP + BOTTOM + (ROWS.len() - 1) as f32 * GAP;

const fn grid_height(cap: f32) -> f32 {
    INSETS + cap * ROWS.len() as f32
}

pub(crate) fn height(room: f32) -> f32 {
    let full = grid_height(CAP_HEIGHT);
    if room >= full { full } else { grid_height(COMPACT_CAP_HEIGHT) }
}

/// Keep the tooltip intact even when the key only has room for a short label.
pub(crate) struct Key<'a> {
    pub light: Light,
    pub caption: &'a str,
    pub tip: &'a str,
}

pub(crate) fn show<'a>(
    ui: &Ui,
    room: [f32; 2],
    mut state: impl FnMut(&'static str) -> Key<'a>,
) -> Option<&'static str> {
    let [x, y] = ui.cursor_screen_pos();
    let [width, height] = room;
    let h = ((height - INSETS) / ROWS.len() as f32).clamp(0.0, CAP_HEIGHT);
    let dl = theme::paint();
    let mut hit = None;
    let _body = ui.push_font_with_size(None, theme::FONT_SIZE);
    for (r, row) in ROWS.iter().enumerate() {
        let top = y + TOP + r as f32 * (h + GAP);
        for (c, (&name, (left, right))) in row.iter().zip(row_spans(row, width)).enumerate() {
            let at = x + left.round();
            let w = right.round() - left.round();
            ui.set_cursor_screen_pos([at, top]);
            let Key { light, caption: short, tip } = state(name);
            // Moved arrow caps keep their IDs.
            let (id_row, id_col) = match name {
                "Up" => (4, 12),
                "Down" => (5, 7),
                "Right" => (5, 8),
                _ => (r, c),
            };
            let label = touch::label(legend(name), &format!("keycap-{id_row}-{id_col}"));
            let on = touch::touch(ui, &label, [w, h], &Tip::new(name, tip));
            let (top_face, bottom_face, edge, ink, caption) = match light {
                Light::Off => (t::FIELD, t::WINDOW, t::FIELD_LINE, t::DIM, t::DIM),
                Light::On => (t::VALUE, t::SELECTED_CARD, t::PICKED, t::TEXT, t::LABEL),
                Light::Picked => (t::ACCENT, t::ACCENT, t::LINK, t::ON_SELECTED, t::ON_SELECTED_NOTE),
                Light::Clash => (t::LIMIT_FULL, t::LIMIT_FULL, t::ERROR, t::TEXT, t::TEXT),
            };
            let top_face = on.ease(top_face, t::BUTTON_HOVER, t::BUTTON_PRESS);
            let bottom_face = on.ease(bottom_face, t::BUTTON_HOVER, t::BUTTON_PRESS);
            touch::fill(&dl, [on.min[0], on.max[1]], [on.max[0], on.max[1] + GAP * 0.5], t::SHADE);
            dl.add_rect_down(on.min, on.max, theme::ink(top_face), theme::ink(bottom_face));
            touch::line(&dl, on.min, on.max, edge);
            const LEGEND_LINE: f32 = t::size::BODY_LINE;
            const CAPTION_LINE: f32 = t::size::CAPTION_LINE;
            let second = matches!(light, Light::On | Light::Picked | Light::Clash)
                && h >= LEGEND_LINE + CAPTION_LINE && !short.is_empty();
            let line = if second { LEGEND_LINE } else { h };
            let top = if second { touch::mid(top, h, LEGEND_LINE + CAPTION_LINE) } else { top };
            let draw = |text: &str, y, line, colour| {
                let avail = (w - GAP).max(0.0);
                let centre = ((avail - ui.calc_text_size(text)[0]) * 0.5).max(0.0);
                touch::text(ui, &dl, at + GAP * 0.5 + centre, y, line, avail - centre, colour, text);
            };
            draw(legend(name), top, line, ink);
            if second {
                let _caption = crate::ui::kit::words::push_caption(ui);
                // A narrow document may reduce the cap below the measured
                // caption. Keep the whole word or leave it to the tooltip.
                let avail = w - GAP;
                let measured = ui.calc_text_size(short)[0];
                let _smaller = (measured > avail).then(|| {
                    ui.push_font_with_size(None, (theme::CAPTION_SIZE * avail / measured).floor().max(9.0))
                });
                if ui.calc_text_size(short)[0] <= avail {
                    draw(short, top + line, CAPTION_LINE, caption);
                }
            }
            on.ring(ui, &dl, light == Light::Picked);
            if on.clicked && name != "Caps" {
                hit = Some(name);
            }
        }
    }
    touch::end_at(ui, [x, y + height]);
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn six_rows_keep_the_drawn_insets() {
        assert_eq!(grid_height(CAP_HEIGHT), 312.0);
        assert_eq!(grid_height(COMPACT_CAP_HEIGHT), 168.0);
        assert_eq!(&ROWS[5][6..], &["Left", "Up", "Down", "Right"]);
    }

    #[test]
    fn rows_use_the_width_between_the_insets() {
        for row in ROWS {
            let caps: Vec<_> = row_spans(row, 640.0).collect();
            assert_eq!(caps[0].0, 16.0);
            assert_eq!(caps.last().unwrap().1.round(), 624.0);
            assert!(caps.windows(2).all(|pair| pair[1].0.round() - pair[0].1.round() == 4.0));
        }
        let caps: Vec<_> = row_spans(ROWS[0], 640.0).collect();
        let widths = |i: usize| caps[i].1 - caps[i].0 - 2.0 * BORDER;
        assert!((widths(0) / widths(1) - 1.6).abs() < 0.0001);
    }
}
