//! The web editor under trial (`rules-web`): a disposable copy of the
//! script in the system's web view, laid over this place.

use dear_imgui_rs::Ui;

use crate::app::App;
use crate::theme::Fonts;
use crate::ui::kit::bar::{self, End};
use crate::ui::kit::button::Button;
use crate::ui::kit::code::{frame, paint};
use crate::ui::kit::layout::{Area, Dock};
use crate::ui::kit::tokens::size;
use crate::ui::kit::words;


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
    let why = view.error.as_ref().map(|detail| format!("Loads the script editor again. {detail}"));
    let retry = why.as_deref().map(|why| Button::new("rules-retry", "Retry editor", why));
    let mut dock = Dock::new(ui, Area::here(ui, ui.content_region_avail()));
    dock.top(size::PANE_TOOLS, |tools| {
        bar::pane_bar(ui, "rules-web-tools", tools.width(), retry.map_or(0.0, |button| button.natural(ui)), |end, w| match end {
            End::Left => bar::said(ui, &words::fit(ui, message, w)),
            End::Right => {
                if retry.is_some_and(|button| bar::centred(ui, size::button(), || button.show(ui))) {
                    view.retry_requested = true;
                }
            }
        });
    });
    dock.fill(|stage| {
        let (min, max) = stage.corners();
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
            let count = (stage.height() / line_height).ceil() as usize + 2;
            for (n, line) in view.text.split('\n').skip(first).take(count).enumerate() {
                paint(ui, line, &[], [origin[0], origin[1] + n as f32 * line_height], line_height);
            }
        }
    });
}
