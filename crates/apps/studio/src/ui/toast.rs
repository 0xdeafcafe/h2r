//! A short notice at the bottom of the window: "Copied" after a click on a
//! message. `push` queues one from anywhere in a frame; `draw` shows the
//! newest for [`LIFE`] and drops it.
use std::cell::RefCell;
use std::time::Duration;

use dear_imgui_rs::{StyleColor, Ui, WindowFlags};
use timeline::host_clock::Instant;

use crate::theme;

/// How long a notice stays up.
const LIFE: Duration = Duration::from_millis(1600);
/// How long one stays up for somebody who was not looking.
const STAYS: Duration = Duration::from_secs(8);

thread_local! {
    static NOTICE: RefCell<Option<(String, Instant, Duration)>> = const { RefCell::new(None) };
}

/// Show `text` for a moment; a newer one replaces it.
pub fn push(text: impl Into<String>) {
    put(text.into(), LIFE);
}

/// Show `text` long enough for somebody who comes back to the window.
pub fn stay(text: impl Into<String>) {
    put(text.into(), STAYS);
}

fn put(text: String, life: Duration) {
    NOTICE.with(|n| *n.borrow_mut() = Some((text, Instant::now(), life)));
}

/// The notice on show, once a frame.
pub fn draw(ui: &Ui) {
    let Some(text) = NOTICE.with(|n| {
        let mut n = n.borrow_mut();
        if n.as_ref().is_some_and(|(_, at, life)| at.elapsed() > *life) {
            *n = None;
        }
        n.as_ref().map(|(t, ..)| t.clone())
    }) else {
        return;
    };
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_INPUTS
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let _fill = ui.push_style_color(StyleColor::WindowBg, theme::look_colour(theme::POPUP));
    let _radius = ui.push_style_var(dear_imgui_rs::StyleVar::WindowRounding(theme::CONTAINER_R));
    crate::ui::kit::anchored::toast_window(ui, "##studio-toast", flags)
        .build(|| {
            let _face = crate::ui::kit::pane::window::face(ui);
            crate::ui::kit::words::body(ui, &text);
        });
}
