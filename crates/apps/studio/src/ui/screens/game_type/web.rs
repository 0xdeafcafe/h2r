//! The web editor under trial (`rules-web`): a disposable copy of the
//! script in the system's web view, laid over this place.

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::theme::Fonts;
use crate::ui::kit::bar;
use crate::ui::kit::button::Button;
use crate::ui::kit::code::{frame, paint};


/// The spike has a separate, disposable model. Only its last confirmed text is
/// painted here. The native script's file watcher never sees these edits.
pub(super) fn draw(ui: &Ui, app: &mut App, fonts: &Fonts) {
    let view = &mut app.rules_view;
    let message = if view.error.is_some() {
        "The script editor could not open"
    } else if view.model_ready() {
        "Temporary script. Save records this copy only"
    } else {
        "Opening the temporary script"
    };
    bar::action_group(ui, |row| {
        row.item(ui.calc_text_size(message)[0], |ui| crate::ui::kit::words::muted(ui, message));
        if let Some(detail) = &view.error {
            let why = format!("Loads the script editor again. {detail}");
            if row.show(Button::new("rules-retry", "Retry editor", &why)) {
                view.retry_requested = true;
            }
        }
    });
    let size = ui.content_region_avail();
    if size[0] < 1.0 || size[1] < 1.0 {
        return;
    }
    ui.dummy(size);
    let (min, max) = (ui.item_rect_min(), ui.item_rect_max());
    crate::ui::rules_slot::reserve(ui, min, max);
    frame(ui, min, max);
    if view.painter_valid {
        let _font = ui.push_font(fonts.code);
        let _clip = ui.push_clip_rect(min, max, true);
        let line_height = view.line_height.max(1.0);
        let origin = [
            min[0] + view.content_left - view.scroll_left as f32,
            min[1] + view.first_line_top,
        ];
        // Only submit the visible lines. Scroll and line height are in CSS
        // pixels, which map to the host's logical points at page zoom 1.
        let first = view.first_line.saturating_sub(1) as usize;
        let count = (size[1] / line_height).ceil() as usize + 2;
        let mut lines = view.text.split('\n').skip(first);
        for n in 0..count {
            let Some(line) = lines.next() else { break };
            paint(ui, line, &[], [origin[0], origin[1] + n as f32 * line_height], line_height);
        }
    }
}
