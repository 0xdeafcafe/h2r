//! Underline tabs with a status dot and count after their words.

use dear_imgui_rs::Ui;

use crate::theme;
use crate::ui::kit::feedback::badge::dot;
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, touch};

const DOT: f32 = 6.0;

pub(crate) struct Tab<'a> {
    pub id: &'a str,
    pub words: &'a str,
    pub tip: Tip<'a>,
    pub mark: Option<([f32; 4], Option<usize>)>,
}

/// Tabs at the document's left inset, over its full-width band. A tab
/// retains its original item label when its count changes.
pub(crate) fn row(ui: &Ui, [inset, y]: [f32; 2], height: f32, tabs: &[Tab<'_>], selected: &str) -> Option<usize> {
    let [left, top] = ui.window_pos();
    let y = y + top;
    let dl = theme::paint();
    fill(&dl, [left, y], [left + ui.window_size()[0], y + height], theme::HEADER);
    let text_y = (y + (height - ui.text_line_height()) * 0.5).round();
    let gap = 2.0 * space::word();
    let icon_gap = space::icon();
    let mut x = left + inset;
    let mut picked = None;
    for (n, tab) in tabs.iter().enumerate() {
        let on = tab.id == selected;
        let words = ui.calc_text_size(tab.words)[0];
        let count = tab.mark.and_then(|(_, n)| n).map(|n| n.to_string());
        let count_w = count.as_ref().map_or(0.0, |count| ui.calc_text_size(count)[0] + icon_gap);
        let mark_w = tab.mark.map_or(0.0, |_| icon_gap + DOT + count_w);
        let width = words + mark_w;
        ui.set_cursor_screen_pos([x - gap * 0.5, y]);
        let hit = touch(ui, &format!("##tag-tab-{}", tab.id), [width + gap, height], &tab.tip.taken(on));
        let words_ink = if on || hit.hovered || hit.held { t::TEXT } else { t::DIM };
        dl.add_text([x, text_y], theme::ink(words_ink), tab.words);
        if let Some((ink, _)) = tab.mark {
            let left = x + words + icon_gap;
            dot(&dl, [left + DOT * 0.5, y + height * 0.5], DOT * 0.5, theme::ink(ink), true);
            if let Some(count) = count {
                dl.add_text([left + DOT + icon_gap, text_y], theme::ink(t::DIM), &count);
            }
        }
        if on {
            fill(&dl, [x, y + height - size::TAB_LINE], [x + width, y + height], t::ACCENT);
        }
        hit.ring(ui, &dl, false);
        if hit.clicked && !on {
            picked = Some(n);
        }
        x += width + gap;
    }
    picked
}
