//! Paint game feedback over the viewport without placing interactive widgets.

use std::time::Instant;

use dear_imgui_rs::Ui;

use crate::play::Play;
use crate::theme;

pub(super) fn draw(ui: &Ui, play: &Play, [x, y, w, h]: [f32; 4]) {
    let margin = 8.0;
    let pad = 6.0;
    let width = (w - 2.0 * (margin + pad)).min(390.0);
    let mut notices = play.toasts(Instant::now()).peekable();
    if width < 32.0 || notices.peek().is_none() {
        return;
    }
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);
    let right = x + w - margin;
    let mut top = y + margin;
    let space = ui.calc_text_size(" ")[0];
    for (text, problem) in notices {
        if top >= y + h - margin {
            break;
        }
        let mut lines = String::new();
        let mut line_width = 0.0;
        for word in text.split_whitespace() {
            let word_width = ui.calc_text_size(word)[0];
            if line_width > 0.0 {
                if line_width + space + word_width > width {
                    lines.push('\n');
                    line_width = 0.0;
                } else {
                    lines.push(' ');
                    line_width += space;
                }
            }
            lines.push_str(word);
            line_width += word_width;
        }
        let [tw, th] = ui.calc_text_size(&lines);
        let left = right - tw.min(width) - 2.0 * pad;
        let bottom = top + th + 2.0 * pad;
        list.add_rect([left, top], [right, bottom], theme::BAR_BG)
            .filled(true)
            .rounding(3.0)
            .build();
        let stripe = if problem { theme::ERROR } else { theme::OK };
        list.add_rect([left, top], [left + 2.0, bottom], stripe).filled(true).build();
        let _text_clip = list.push_clip_rect([left, top], [right, bottom], true);
        list.add_text([left + pad, top + pad], theme::TEXT, &lines);
        top = bottom + 4.0;
    }
}

/// The small pill at the canvas's bottom left while a game for this level
/// is on its way in: a spinner and `text`, over Studio's own frame
/// (docs/apps/studio/game-view.md, "No loading screens").
pub(super) fn loading(ui: &Ui, [x, y, w, h]: [f32; 4], text: &str) {
    const SPOKES: usize = 8;
    let margin = 8.0;
    let pad = 6.0;
    let [tw, th] = ui.calc_text_size(text);
    let size = th;
    let width = size + pad + tw + 2.0 * pad;
    let height = th + 2.0 * pad;
    if width + 2.0 * margin > w || height + 2.0 * margin > h {
        return;
    }
    let list = ui.get_window_draw_list();
    let _clip = list.push_clip_rect([x, y], [x + w, y + h], true);
    let left = x + margin;
    let bottom = y + h - margin;
    let top = bottom - height;
    list.add_rect([left, top], [left + width, bottom], theme::BAR_BG)
        .filled(true)
        .rounding(3.0)
        .build();
    // Eight steps a second, as the panels' own spinner turns.
    let turn = (ui.time() * 8.0) as usize;
    let centre = [left + pad + size * 0.5, top + pad + size * 0.5];
    for i in 0..SPOKES {
        let angle = i as f32 / SPOKES as f32 * std::f32::consts::TAU;
        let age = (turn + SPOKES - i) % SPOKES;
        let alpha = 1.0 - age as f32 / SPOKES as f32;
        let at = [centre[0] + angle.cos() * size * 0.36, centre[1] + angle.sin() * size * 0.36];
        list.add_circle(at, size * 0.08, theme::faded(theme::ACCENT, alpha))
            .filled(true)
            .build();
    }
    list.add_text([left + pad + size + pad, top + pad], theme::TEXT, text);
}
