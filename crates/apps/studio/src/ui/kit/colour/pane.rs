//! A small window over the page that its title moves: the picker, and the
//! one that changes many colours at once where no screen has room for it.

use std::cell::Cell;

use dear_imgui_rs::{Condition, FocusedFlags, Key, MouseButton, StyleVar, Ui, WindowFlags};

use super::dropper;
use crate::theme;
use crate::ui::kit::layout::{Area, Pad, column_wide};
use crate::ui::kit::pane::{PaneHit, Pin, Title};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::line;

thread_local! {
    /// The title being dragged, and how far the pointer is from its corner.
    static MOVE: Cell<Option<(&'static str, [f32; 2])>> = const { Cell::new(None) };
}

/// Where a window `wide` across and `tall` goes that is wanted at `at`: all
/// of it stays on a `screen` that has the room, and its title on any.
pub(super) fn inside(at: [f32; 2], [wide, tall]: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    let tall = tall.max(4.0 * size::PANE_TITLE);
    [at[0].clamp(0.0, (screen[0] - wide).max(0.0)).round(), at[1].clamp(0.0, (screen[1] - tall).max(0.0)).round()]
}

/// The pointer moves the window `id` by its title: `at` follows it.
pub(super) fn moved(ui: &Ui, id: &str, at: &mut [f32; 2]) -> bool {
    let pointer = ui.io().mouse_pos();
    let Some((_, off)) = MOVE.get().filter(|(who, _)| *who == id) else { return false };
    *at = [pointer[0] - off[0], pointer[1] - off[1]];
    if !ui.is_mouse_down(MouseButton::Left) {
        MOVE.set(None);
    }
    true
}

/// A window begun at `at`: its title and frame, and `body` in it with
/// `width` of room. What `body` did, what was done to the title, and how
/// tall it came to.
pub(super) fn face<T>(ui: &Ui, id: &'static str, words: &str, pin: Pin, at: [f32; 2], width: f32, body: impl FnOnce() -> T) -> (T, Option<PaneHit>, f32) {
    let wide = width + 2.0 * space::edge();
    let (a, _) = Area::here(ui, [wide, 0.0]).corners();
    let pointer = ui.io().mouse_pos();
    let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
    let title = Title { id, words, focused, pin, menu: false, closes: true, moves: false, fills: false, key: Bound::None };
    let tools = if pin == Pin::None { 2.0 } else { 3.0 } * size::field();
    let (out, hit) = column_wide(ui, wide, |frame| {
        let hit = frame.band(size::PANE_TITLE, |area| {
            let hit = title.show(ui, area.width());
            let (a, b) = area.pad(Pad { right: tools, ..Pad::default() }).corners();
            if crate::ui::kit::touch::posed().is_none() && ui.is_window_hovered() && ui.is_mouse_clicked(MouseButton::Left) && ui.is_mouse_hovering_rect(a, b) {
                MOVE.set(Some((id, [pointer[0] - at[0], pointer[1] - at[1]])));
            }
            hit
        }).flatten();
        let out = frame.inset(Pad::all(space::EDGE), |inner| inner.put(|_| body()));
        (out, hit)
    });
    let (_, b) = Area::here(ui, [wide, 0.0]).corners();
    line(&theme::paint(), a, b, if focused { t::ACCENT } else { t::LINE });
    (out, hit, b[1] - a[1])
}

/// The window `id` called `words`, with `width` of room for `body`, at `at`,
/// which its title moves. Answers what `body` did, and whether the window is
/// closed: its cross, or Escape while it has the keyboard.
pub(super) fn floating<T>(ui: &Ui, id: &'static str, words: &str, at: &mut [f32; 2], width: f32, body: impl FnOnce() -> T) -> (Option<T>, bool) {
    moved(ui, id, at);
    // It grows as it is used: its title alone is kept on the screen.
    *at = inside(*at, [width + 2.0 * space::edge(), 0.0], ui.io().display_size());
    let (mut out, mut shut) = (None, false);
    let style = crate::ui::kit::popup_anchor::style(ui);
    // Each is its own name: a pair lets go of its first before its second,
    // and Dear ImGui stops ick when a style is not let go of last first.
    let flush = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
    let plain = ui.push_style_var(StyleVar::WindowBorderSize(0.0));
    let flags = WindowFlags::NO_DECORATION | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_MOVE;
    ui.window(format!("{words}###{id}-pane")).flags(flags).position(*at, Condition::Always).build(|| {
        let (done, hit, _) = face(ui, id, words, Pin::None, *at, width, body);
        out = Some(done);
        let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        let escape = focused && !ui.io().want_text_input() && ui.is_key_pressed(Key::Escape) && !dropper::on();
        shut = escape || hit == Some(PaneHit::Close);
    });
    drop(plain);
    drop(flush);
    drop(style);
    (out, shut)
}

/// A window `size` big that belongs to a field at `field` (its top left and
/// its bottom right) in a window at `root`: at its left with its body level
/// with the field, at its right with no room there, and under the field when
/// there is none at either side.
pub(super) fn beside(root: [[f32; 2]; 2], field: [[f32; 2]; 2], size: [f32; 2], screen: [f32; 2]) -> [f32; 2] {
    const GAP: f32 = 4.0;
    let ([a, b], [w, h]) = (root, size);
    let (left, right) = (a[0] - GAP - w, b[0] + GAP);
    let level = (field[0][1] + field[1][1] - h) * 0.5;
    if left >= 0.0 {
        return inside([left, level], size, screen);
    }
    if right + w <= screen[0] {
        return inside([right, level], size, screen);
    }
    let field_left = field[0][0] - GAP - w;
    if field_left >= 0.0 {
        return inside([field_left, level], size, screen);
    }
    let under = field[1][1] + GAP;
    let y = if under + h <= screen[1] { under } else { field[0][1] - GAP - h };
    inside([field[0][0], y], size, screen)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: [f32; 2] = [1000.0, 600.0];

    #[test]
    fn a_window_stays_where_its_title_can_be_reached() {
        let wide = [288.0, 0.0];
        assert_eq!(inside([-50.0, -9.0], wide, SCREEN), [0.0, 0.0]);
        assert_eq!(inside([5000.0, 5000.0], wide, SCREEN), [712.0, 504.0]);
        assert_eq!(inside([100.4, 200.6], wide, SCREEN), [100.0, 201.0]);
        assert_eq!(inside([5000.0, 5000.0], [288.0, 500.0], SCREEN), [712.0, 100.0], "all of it, when its height is known");
        assert_eq!(inside([10.0, 10.0], wide, [100.0, 50.0]), [0.0, 0.0], "a screen smaller than it");
    }

    #[test]
    fn a_window_stands_beside_the_pane_its_field_is_in() {
        let size = [336.0, 400.0];
        let right = [[700.0, 50.0], [1000.0, 600.0]];
        assert_eq!(beside(right, [[760.0, 124.0], [980.0, 144.0]], size, SCREEN), [360.0, 0.0]);
        let left = [[0.0, 50.0], [300.0, 600.0]];
        assert_eq!(beside(left, [[60.0, 124.0], [280.0, 144.0]], size, SCREEN), [304.0, 0.0]);
        let all = [[0.0, 0.0], [1000.0, 600.0]];
        assert_eq!(beside(all, [[760.0, 300.0], [980.0, 320.0]], size, SCREEN), [420.0, 110.0], "beside a field inside the document window");
        assert_eq!(beside(all, [[60.0, 100.0], [280.0, 120.0]], size, SCREEN), [60.0, 124.0], "under the field");
        assert_eq!(beside(all, [[60.0, 500.0], [280.0, 520.0]], size, SCREEN), [60.0, 96.0], "over it, near the foot");
        assert_eq!(beside(right, [[760.0, 580.0], [980.0, 600.0]], size, SCREEN), [360.0, 200.0], "never off the screen");
    }
}
