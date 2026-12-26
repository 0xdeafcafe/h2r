//! What the pointer and the keys do to a component this frame, in one
//! place, so every component has the same states: at rest, under the
//! pointer, held, and focused by the keyboard. Selected, changed and off
//! are the component's own.

use dear_imgui_rs::{Key, StyleVar, Ui};

use crate::theme::{self, Paint, motion};

/// One component's state this frame, and where it lies.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Touch {
    /// Pressed and let go on it, or Enter or Space while it is focused.
    pub clicked: bool,
    pub hovered: bool,
    pub held: bool,
    /// It has the keyboard, and the keyboard is steering.
    pub focused: bool,
    pub min: [f32; 2],
    pub max: [f32; 2],
}

/// An item of `size` at the cursor. `label` is its Dear ImGui label:
/// `word###id`, or `##id` for one with no word.
pub(crate) fn touch(ui: &Ui, label: &str, size: [f32; 2]) -> Touch {
    let (clicked, hovered, held) = theme::press_box(ui, label, size);
    Touch { clicked, hovered, held, focused: theme::keyboard_focus(ui), min: ui.item_rect_min(), max: ui.item_rect_max() }
}

impl Touch {
    /// A colour eased between its three states.
    pub(crate) fn ease(&self, rest: [f32; 4], hover: [f32; 4], held: [f32; 4]) -> [f32; 4] {
        let (h, p) = motion::item_states(self.hovered, self.held);
        motion::blend(motion::blend(rest, hover, h), held, p)
    }

    /// A key pressed while it has the keyboard.
    pub(crate) fn key(&self, ui: &Ui, key: Key) -> bool {
        self.focused && theme::posed().is_none() && ui.is_key_pressed(key)
    }

    /// The keyboard's ring, inside its edge. On the accent it is white.
    pub(crate) fn ring(&self, dl: &Paint, on_accent: bool) {
        if self.focused {
            line(dl, self.min, self.max, if on_accent { super::tokens::ON_SELECTED } else { super::tokens::LINK });
        }
    }
}

/// `a`..`b` filled.
pub(crate) fn fill(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    if colour[3] > 0.0 {
        dl.add_rect(a, b, theme::ink(colour)).filled(true).build();
    }
}

/// A one point line just inside `a`..`b`.
pub(crate) fn line(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    if colour[3] > 0.0 {
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::ink(colour)).build();
    }
}

/// A bar's gradient over `a`..`b` ([`super::tokens::wash`]).
pub(crate) fn wash(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    let (top, foot) = super::tokens::wash(colour);
    dl.add_rect_down(a, b, theme::ink(top), theme::ink(foot));
}

/// One line of text, centred down a row `h` tall from `y`, cut to `room`
/// with an ellipsis. Answers its width.
pub(crate) fn text(ui: &Ui, dl: &Paint, x: f32, y: f32, h: f32, room: f32, colour: [f32; 4], words: &str) -> f32 {
    if words.is_empty() || room <= 0.0 {
        return 0.0;
    }
    let shown = theme::fit(ui, words, room);
    dl.add_text([x, theme::text_top(ui, y, h)], theme::ink(colour), &shown);
    ui.calc_text_size(&shown)[0]
}

/// A label whose id does not move with its words.
pub(crate) fn label(words: &str, id: &str) -> String {
    format!("{words}###{id}")
}

/// Leave the cursor at `at`, on an item, with no space added after it: a
/// component that drew parts at places of its own ends here.
pub(crate) fn end_at(ui: &Ui, at: [f32; 2]) {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    ui.set_cursor_screen_pos(at);
    ui.dummy([0.0, 0.0]);
}

/// Items one under another with no gap: rows.
pub(crate) fn tight<T>(ui: &Ui, body: impl FnOnce() -> T) -> T {
    let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0, 0.0]));
    body()
}

/// Whether the pointer is over `a`..`b` in this window, or the kit's page
/// holds the component as if it were.
pub(crate) fn over(ui: &Ui, a: [f32; 2], b: [f32; 2]) -> bool {
    match theme::posed() {
        Some(pose) => pose == theme::Pose::Hovered,
        None => ui.is_window_hovered() && ui.is_mouse_hovering_rect(a, b),
    }
}
