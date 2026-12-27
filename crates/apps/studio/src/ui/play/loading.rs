//! The World's one line until the live view arrives. The footer handles
//! the scenario read (docs/apps/studio/loading.md, "The World while a
//! level loads").

use crate::theme;
use dear_imgui_rs::Ui;

pub(crate) fn draw(ui: &Ui, [x, y, w, h]: [f32; 4], text: &str) {
    let line = ui.text_line_height();
    let text = theme::fit(ui, text, (w - 32.0).max(1.0));
    let [tw, _] = ui.calc_text_size(&text);
    let at = [
        (x + (w - tw).max(0.0) * 0.5).round(),
        (y + (h - line).max(0.0) * 0.45).round(),
    ];
    ui.get_window_draw_list().add_text(at, theme::DIM, &text);
    crate::ui::kit::overlay::record_overlay(&text, at, [tw, line]);
}

#[cfg(test)]
mod tests {
    use crate::headless::{Headless, ONE_CONTEXT};
    use dear_imgui_rs::Condition;

    #[test]
    fn the_world_waits_for_the_live_view_without_the_reads_cancel_button() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([640.0, 480.0], 1.0) else { return };
        let text = "Preparing the live view";
        for _ in 0..2 {
            h.draw(|ui| {
                ui.window("World###world-line")
                    .size([600.0, 400.0], Condition::Always)
                    .position([0.0, 0.0], Condition::Always)
                    .build(|| {
                        super::draw(ui, [0.0, 40.0, 600.0, 360.0], text);
                    });
            }).unwrap();
        }
        let drawn: Vec<_> = h.overlay.iter().map(|o| o.text.as_str()).collect();
        assert_eq!(drawn, [text]);
        assert!(h.scene.find("Cancel###world-load-cancel").is_err());
    }
}
