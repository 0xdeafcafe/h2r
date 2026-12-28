//! A line over a picture with one picture at each side of it, and the
//! handle that moves it.

use dear_imgui_rs::{Key, MouseCursor, Ui};

use super::tips::Tip;
use super::tokens as t;
use super::touch::{fill, finish, still, touch};
use crate::theme;

const HANDLE: f32 = 24.0;
const LINE: f32 = 2.0;
/// How near an edge the line comes, and how far an arrow moves it, in
/// shares of the picture.
const EDGE: f32 = 0.02;
const STEP: f32 = 0.02;

/// The hit strip ends at the sides of the visible picture.
fn hit_span(left: f32, right: f32, at: f32) -> [f32; 2] {
    [(at - HANDLE * 0.5).max(left), (at + HANDLE * 0.5).min(right)]
}

/// Draw, and let the user move, the line dividing two pictures.
pub(crate) fn split(ui: &Ui, id: &str, tip: &Tip<'_>, [x, y]: [f32; 2], [w, h]: [f32; 2], line: &mut f32) -> bool {
    if w < 1.0 || h < 1.0 {
        return false;
    }
    let was = *line;
    let at = (x + w * was).round();
    let dl = theme::paint();
    {
        let _clip = dl.clip([x, y], [x + w, y + h]);
        fill(&dl, [at - LINE * 0.5, y], [at + LINE * 0.5, y + h], t::TEXT);
    }
    let [left, right] = hit_span(x, x + w, at);
    let area = [right - left, h];
    ui.set_cursor_screen_pos([left, y]);
    // The full line takes the pointer in its own child, above the picture.
    still(ui, &format!("##{id}-line"), area, || {
        let on = touch(ui, &format!("##{id}"), area, tip);
        let mid = [at, (y + h * 0.5).round()];
        let dl = theme::paint();
        let ink = on.ease(t::TEXT, t::LINK, t::LINK);
        dl.add_circle(mid, HANDLE * 0.5 - 1.0, theme::ink(ink)).filled(true).build();
        for side in [-1.0, 1.0] {
            let back = mid[0] + side * 3.0;
            dl.add_poly(&[[mid[0] + side * 7.0, mid[1]], [back, mid[1] - 4.0], [back, mid[1] + 4.0]], theme::ink(t::WINDOW));
        }
        finish(ui, &dl, mid.map(|p| p - HANDLE * 0.5), mid.map(|p| p + HANDLE * 0.5), on.focused, false);
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        if on.held && !on.pressed && crate::ui::kit::touch::posed().is_none() {
            *line += ui.io().mouse_delta()[0] / w;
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

#[cfg(test)]
mod tests {
    use super::hit_span;

    #[test]
    fn divider_hit_strip_is_centred_and_clipped_to_the_picture() {
        assert_eq!(hit_span(40.0, 140.0, 90.0), [78.0, 102.0]);
        assert_eq!(hit_span(40.0, 140.0, 42.0), [40.0, 54.0]);
        assert_eq!(hit_span(40.0, 140.0, 138.0), [126.0, 140.0]);
        assert_eq!(hit_span(40.0, 50.0, 45.0), [40.0, 50.0]);
    }
}
