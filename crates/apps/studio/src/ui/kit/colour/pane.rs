//! A small pane over the window that its title moves: the picker kept
//! open, and the one that changes many colours at once.

use std::cell::Cell;

use dear_imgui_rs::{Condition, FocusedFlags, Key, MouseButton, StyleVar, Ui, WindowFlags};

use super::dropper;
use crate::theme;
use crate::ui::kit::pane::{PaneHit, Title};
use crate::ui::kit::tips::Bound;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, line};

thread_local! {
    /// The title being dragged, and how far the pointer is from its corner.
    static MOVE: Cell<Option<(&'static str, [f32; 2])>> = const { Cell::new(None) };
}

/// Where a pane goes that is wanted at `at`: enough of it stays in a
/// window of `screen` to take hold of.
fn inside(at: [f32; 2], wide: f32, screen: [f32; 2]) -> [f32; 2] {
    [at[0].clamp(0.0, (screen[0] - wide).max(0.0)).round(), at[1].clamp(0.0, (screen[1] - 4.0 * size::PANE_TITLE).max(0.0)).round()]
}

/// The pane `id` called `words`, with `width` of room for `body`, at `at`,
/// which its title moves. Answers what `body` did, and whether the pane is
/// closed: its cross, or Escape while it has the keyboard.
pub(super) fn floating<T>(ui: &Ui, id: &'static str, words: &str, at: &mut [f32; 2], width: f32, body: impl FnOnce() -> T) -> (Option<T>, bool) {
    let pointer = ui.io().mouse_pos();
    if let Some((_, off)) = MOVE.get().filter(|(who, _)| *who == id) {
        *at = [pointer[0] - off[0], pointer[1] - off[1]];
        if !ui.is_mouse_down(MouseButton::Left) {
            MOVE.set(None);
        }
    }
    let wide = width + 2.0 * space::EDGE;
    *at = inside(*at, wide, ui.io().display_size());
    let (mut out, mut shut) = (None, false);
    let style = theme::popup_style(ui);
    let bare = (ui.push_style_var(StyleVar::WindowPadding([0.0; 2])), ui.push_style_var(StyleVar::WindowBorderSize(0.0)));
    let flags = WindowFlags::NO_DECORATION | WindowFlags::ALWAYS_AUTO_RESIZE | WindowFlags::NO_SAVED_SETTINGS | WindowFlags::NO_MOVE;
    ui.window(format!("{words}###{id}-pane")).flags(flags).position(*at, Condition::Always).build(|| {
        let [x, y] = ui.cursor_screen_pos();
        let focused = ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS);
        let title = Title { id, words, focused, pinned: true, closes: true, moves: false, fills: false, key: Bound::None };
        let hit = title.show(ui, wide);
        let bar = [x + wide - 3.0 * size::FIELD, y + size::PANE_TITLE];
        if theme::posed().is_none() && ui.is_window_hovered() && ui.is_mouse_clicked(MouseButton::Left) && ui.is_mouse_hovering_rect([x, y], bar) {
            MOVE.set(Some((id, [pointer[0] - at[0], pointer[1] - at[1]])));
        }
        ui.set_cursor_screen_pos([x + space::EDGE, y + size::PANE_TITLE + space::EDGE]);
        ui.group(|| out = Some(body()));
        let foot = ui.item_rect_max()[1] + space::EDGE;
        line(&theme::paint(), [x, y], [x + wide, foot], t::LINE);
        end_at(ui, [x, foot]);
        let escape = focused && !ui.io().want_text_input() && ui.is_key_pressed(Key::Escape) && !dropper::on();
        shut = escape || matches!(hit, Some(PaneHit::Close | PaneHit::Pin));
    });
    drop(bare);
    drop(style);
    (out, shut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_stays_where_its_title_can_be_reached() {
        let screen = [1000.0, 600.0];
        assert_eq!(inside([-50.0, -9.0], 288.0, screen), [0.0, 0.0]);
        assert_eq!(inside([5000.0, 5000.0], 288.0, screen), [712.0, 504.0]);
        assert_eq!(inside([100.4, 200.6], 288.0, screen), [100.0, 201.0]);
        assert_eq!(inside([10.0, 10.0], 288.0, [100.0, 50.0]), [0.0, 0.0], "a window smaller than it");
    }
}
