//! The count before something starts, as a cell for each number: the one it
//! is at is lit, and those that are past are dark.

use dear_imgui_rs::Ui;

use super::layout::{Area, Len, across};
use super::tokens::{self as t, size, space};
use super::touch::{fill, text};
use crate::theme;

/// How wide `from` cells are.
pub(crate) fn width(from: u32) -> f32 {
    from as f32 * size::TOOL + from.saturating_sub(1) as f32 * space::ICON
}

/// The cells from `from` down to 1 in a row at the cursor. `now` is the one
/// that is counted, or none when nothing is.
pub(crate) fn cells(ui: &Ui, from: u32, now: Option<u32>) {
    let parts = vec![Len::Is(size::TOOL); from as usize];
    across(ui, [width(from), size::TOOL], &parts, space::ICON, |n, area| {
        let number = from - n as u32;
        let ink = if now == Some(number) { t::TEXT } else { t::DIM };
        cell(ui, area, now == Some(number), ink, &number.to_string());
    });
}

fn cell(ui: &Ui, area: Area, lit: bool, ink: [f32; 4], words: &str) {
    let dl = theme::paint();
    let (a, b) = area.corners();
    fill(&dl, a, b, if lit { t::DIALOG_DANGER } else { t::WELL });
    let wide = ui.calc_text_size(words)[0];
    text(ui, &dl, a[0] + (area.width() - wide) * 0.5, a[1], area.height(), wide + 1.0, ink, words);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn five_cells_have_four_gaps() {
        assert_eq!(width(5), 5.0 * size::TOOL + 4.0 * space::ICON);
        assert_eq!(width(0), 0.0);
    }
}
