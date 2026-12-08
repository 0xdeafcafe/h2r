//! A short notice at the bottom of the window: "Copied" after a click on a
//! message. `push` queues one from anywhere in a frame; `draw` shows the
//! newest for [`LIFE`] and drops it.
use std::cell::RefCell;
use std::time::{Duration, Instant};

use dear_imgui_rs::{Condition, StyleColor, Ui, WindowFlags};

use crate::theme;

/// How long a notice stays up.
const LIFE: Duration = Duration::from_millis(1600);

thread_local! {
    static NOTICE: RefCell<Option<(String, Instant)>> = const { RefCell::new(None) };
}

/// Show `text` for a moment; a newer one replaces it.
pub fn push(text: impl Into<String>) {
    NOTICE.with(|n| *n.borrow_mut() = Some((text.into(), Instant::now())));
}

/// The notice on show, once a frame.
pub fn draw(ui: &Ui) {
    let Some(text) = NOTICE.with(|n| {
        let mut n = n.borrow_mut();
        if n.as_ref().is_some_and(|(_, at)| at.elapsed() > LIFE) {
            *n = None;
        }
        n.as_ref().map(|(t, _)| t.clone())
    }) else {
        return;
    };
    let vp = ui.main_viewport();
    let (pos, size) = (vp.work_pos(), vp.work_size());
    let width = ui.calc_text_size(&text)[0] + 2.0 * ui.clone_style().window_padding()[0];
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_DOCKING
        | WindowFlags::NO_INPUTS
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_FOCUS_ON_APPEARING
        | WindowFlags::NO_NAV
        | WindowFlags::ALWAYS_AUTO_RESIZE;
    let _fill = ui.push_style_color(StyleColor::WindowBg, theme::POPUP);
    ui.window("##studio-toast")
        .flags(flags)
        .position([pos[0] + (size[0] - width).max(0.0) * 0.5, pos[1] + size[1] - 72.0], Condition::Always)
        .build(|| ui.text(&text));
}
