//! The World's one line while it has no picture: a level opening, or the
//! live view on its way (docs/apps/studio/loading.md, "The World while a
//! level loads").

use dear_imgui_rs::Ui;

use crate::theme::{self, ButtonKind};
use crate::ui::states;

/// The **Cancel** button's id.
const CANCEL_ID: &str = "world-load-cancel";

/// The space either side of the line, and between its parts.
const PAD: f32 = 16.0;
const GAP: f32 = 8.0;

/// The line while the scenario reads.
pub(crate) fn opening(level: &str) -> String {
    format!("Opening {level}\u{2026}")
}

/// One dim line centred in `[x, y, w, h]`. `cancel` is for the scenario
/// read, which can stop: it turns a small spinner before the line and puts
/// **Cancel** after it. Whether **Cancel** was pressed.
pub(crate) fn draw(ui: &Ui, [x, y, w, h]: [f32; 4], text: &str, cancel: bool) -> bool {
    let line = ui.text_line_height();
    let spin_w = if cancel { line + GAP } else { 0.0 };
    let cancel_w = if cancel { theme::action_width(ui, "Cancel", ButtonKind::Ghost) } else { 0.0 };
    let cancel_room = if cancel { cancel_w + GAP } else { 0.0 };
    let text = theme::fit(ui, text, (w - 2.0 * PAD - spin_w - cancel_room).max(1.0));
    let [tw, _] = ui.calc_text_size(&text);
    let row = if cancel { theme::control_h().max(line) } else { line };
    let left = (x + (w - spin_w - tw - cancel_room).max(0.0) * 0.5).round();
    let top = (y + (h - row).max(0.0) * 0.45).round();
    let text_at = [left + spin_w, (top + (row - line) * 0.5).round()];
    if cancel {
        states::spinner_at(ui, [left, text_at[1]], theme::DIM);
    }
    ui.get_window_draw_list().add_text(text_at, theme::DIM, &text);
    crate::ui::controls::record_overlay(&text, text_at, [tw, line]);
    if !cancel {
        return false;
    }
    ui.set_cursor_screen_pos([text_at[0] + tw + GAP, top]);
    crate::ui::controls::ghost(ui, "Cancel", CANCEL_ID)
}

#[cfg(test)]
mod tests {
    use dear_imgui_rs::Condition;

    use crate::headless::{Headless, ONE_CONTEXT};

    /// The read's line carries **Cancel**; the line for the game on its way
    /// is text alone. Skipped without a wgpu adapter.
    #[test]
    fn only_the_scenario_read_offers_cancel() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else {
            return;
        };
        for (text, cancel) in [(super::opening("Ascension"), true), ("Preparing the live view".to_owned(), false)] {
            for _ in 0..2 {
                h.draw(|ui| {
                    ui.window("World###world-line")
                        .size([600.0, 400.0], Condition::Always)
                        .position([0.0, 0.0], Condition::Always)
                        .build(|| {
                            super::draw(ui, [0.0, 40.0, 600.0, 360.0], &text, cancel);
                        });
                })
                .unwrap();
            }
            let drawn: Vec<_> = h.overlay.iter().map(|o| o.text.as_str()).collect();
            assert_eq!(drawn, [text.as_str()]);
            assert_eq!(h.scene.find("Cancel###world-load-cancel").is_ok(), cancel);
        }
    }
}
