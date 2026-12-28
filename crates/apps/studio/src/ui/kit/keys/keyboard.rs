//! Compact keyboard. The caller supplies the labels and lit keys for the
//! active tool. A cap is a kit touch target with a tooltip and focus ring.
use crate::theme;
use crate::ui::kit::{tips::Tip, tokens as t, touch};
use dear_imgui_rs::Ui;

const ROWS: &[&[&str]] = &[
    &["Escape", "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12", "Delete"],
    &["`", "1", "2", "3", "4", "5", "6", "7", "8", "9", "0", "-", "=", "Backspace"],
    &["Tab", "Q", "W", "E", "R", "T", "Y", "U", "I", "O", "P", "[", "]", "\\"],
    &["Caps", "A", "S", "D", "F", "G", "H", "J", "K", "L", ";", "'", "Enter"],
    &["Shift", "Z", "X", "C", "V", "B", "N", "M", ",", ".", "/", "Shift", "Up"],
    &["Ctrl", "Alt", "Cmd", "Space", "Cmd", "Alt", "Left", "Down", "Right"],
];

fn units(key: &str) -> f32 {
    match key {
        "Space" => 5.5,
        "Backspace" | "Shift" | "Enter" => 2.0,
        "Caps" => 1.75,
        "Tab" | "Cmd" => 1.5,
        _ => 1.0,
    }
}

fn legend(key: &str) -> &str {
    if key == "Cmd" { return host_shell::words::command() }
    if key == "Alt" { return host_shell::words::option() }
    match key {
        "Escape" => "Esc",
        "Backspace" => "Back",
        "Delete" => "Del",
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

pub(crate) fn height(room: f32) -> f32 {
    let line = t::size::row();
    let cap = if room >= line * 26.0 { line * 2.0 } else { line + 4.0 };
    cap * ROWS.len() as f32 + 4.0
}

pub(crate) fn show<'a>(
    ui: &Ui,
    room: [f32; 2],
    mut state: impl FnMut(&'static str) -> (Light, &'a str),
) -> Option<&'static str> {
    let [x, y] = ui.cursor_screen_pos();
    let [width, height] = room;
    let pitch = (height - 4.0) / ROWS.len() as f32;
    let dl = theme::paint();
    let mut hit = None;
    for (r, row) in ROWS.iter().enumerate() {
        let scale = (width - 4.0) / row.iter().map(|name| units(name)).sum::<f32>();
        let mut start = 0.0_f32;
        for (c, &name) in row.iter().enumerate() {
            let at = x + 4.0 + start.round();
            start += units(name) * scale;
            let w = (x + start.round() - at).max(1.0);
            let top = y + 4.0 + r as f32 * pitch;
            let h = pitch - 4.0;
            ui.set_cursor_screen_pos([at, top]);
            let (light, does) = state(name);
            let label = touch::label(legend(name), &format!("keycap-{r}-{c}"));
            let on = touch::touch(ui, &label, [w, h], &Tip::new(name, does));
            let (face, edge, ink) = match light {
                Light::Off => (t::FIELD, t::LINE, t::DIM),
                Light::On => (t::SELECTED_CARD, t::VALUE, t::TEXT),
                Light::Picked => (t::SELECTED, t::LINK, t::ON_SELECTED),
                Light::Clash => (t::FIELD, t::ERROR, t::ERROR),
            };
            touch::fill(&dl, on.min, on.max, on.ease(face, t::BUTTON_HOVER, t::BUTTON_PRESS));
            touch::line(&dl, on.min, on.max, edge);
            let second = light != Light::Off && h >= t::size::row() * 1.5 && !does.is_empty();
            let line = if second { h * 0.5 } else { h };
            let draw = |text: &str, y, colour| {
                let avail = (w - 4.0).max(0.0);
                let centre = ((avail - ui.calc_text_size(text)[0]) * 0.5).max(0.0).floor();
                touch::text(ui, &dl, at + 2.0 + centre, y, line, avail, colour, text);
            };
            draw(legend(name), top, ink);
            if second {
                let short = does.split([' ', ':', ',']).next().unwrap_or(does);
                if ui.calc_text_size(short)[0] <= w - 4.0 {
                    draw(short, top + line, ink);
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
