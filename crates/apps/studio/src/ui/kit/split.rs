//! A line over a picture with one picture at each side of it, and the
//! handle that moves it.

use dear_imgui_rs::{Key, MouseCursor, Ui};

use super::tips::Tip;
use super::tokens as t;
use super::touch::{fill, still, touch};
use crate::theme;

const HANDLE: f32 = 24.0;
/// How near an edge the line comes, and how far an arrow moves it, in
/// shares of the picture.
const EDGE: f32 = 0.02;
const STEP: f32 = 0.02;

/// The line `line` of the way over the picture at `at`, `size` big. Whether
/// it moved.
pub(crate) fn split(ui: &Ui, id: &str, tip: &Tip<'_>, [x, y]: [f32; 2], [w, h]: [f32; 2], line: &mut f32) -> bool {
    let was = *line;
    let at = (x + w * *line).round();
    fill(&theme::paint(), [at - 1.0, y], [at + 1.0, y + h], t::TEXT);
    ui.set_cursor_screen_pos([at - HANDLE * 0.5, (y + (h - HANDLE) * 0.5).round()]);
    // A window of its own: a press on it is not one on the picture.
    still(ui, &format!("##{id}-line"), [HANDLE; 2], || {
        let on = touch(ui, &format!("##{id}"), [HANDLE; 2], tip);
        let mid = [(on.min[0] + on.max[0]) * 0.5, (on.min[1] + on.max[1]) * 0.5];
        let dl = theme::paint();
        dl.add_circle(mid, HANDLE * 0.5 - 1.0, theme::ink(on.ease(t::TEXT, t::LINK, t::LINK))).filled(true).build();
        for side in [-1.0, 1.0] {
            let back = mid[0] + side * 3.0;
            dl.add_triangle([mid[0] + side * 7.0, mid[1]], [back, mid[1] - 4.0], [back, mid[1] + 4.0], theme::ink(t::WINDOW)).filled(true).build();
        }
        on.ring(ui, &dl, false);
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if on.held && w > 0.0 && ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left) {
            *line = (ui.io().mouse_pos()[0] - x) / w;
        }
        if on.key(ui, Key::LeftArrow) {
            *line -= STEP;
        }
        if on.key(ui, Key::RightArrow) {
            *line += STEP;
        }
        *line = line.clamp(EDGE, 1.0 - EDGE);
    });
    *line != was
}
