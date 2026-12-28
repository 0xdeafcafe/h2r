//! Geometry shared by list rows, tree rows and their headings.

use std::cell::Cell;

use dear_imgui_rs::{Ui, sys};

use super::{size, space};

/// The list decides which columns exist before any clipped rows are visited.
#[derive(Clone, Copy, Default)]
pub(crate) struct Rows {
    rooted: bool,
    actions: bool,
    table_level: usize,
    table_width: Option<f32>,
}

thread_local! {
    static LIST: Cell<Option<(u32, Rows)>> = const { Cell::new(None) };
}

fn window(_ui: &Ui) -> u32 {
    // SAFETY: the current frame owns this window. Only copy its ID.
    unsafe { (*sys::igGetCurrentWindow()).ID }
}

impl Rows {
    /// A single, non-folding root. Its icon starts at the pane edge and
    /// the first child's arrow sits directly under it.
    pub(crate) fn rooted(mut self) -> Self {
        self.rooted = true;
        self
    }

    pub(crate) fn actions(mut self) -> Self {
        self.actions = true;
        self
    }

    pub(crate) fn table(mut self, width: f32) -> Self {
        self.table_width = Some(width);
        self
    }

    /// The table's first column starts one level below its folding groups.
    pub(crate) fn grouped(mut self) -> Self {
        self.table_level = self.level(1, false);
        self
    }

    pub(crate) fn scroll(self, ui: &Ui, id: &str, room: [f32; 2], draw: impl FnOnce()) {
        super::super::touch::scroll(ui, id, room, || self.within(ui, draw));
    }

    /// The same columns for a fixed heading outside the scrolling child.
    pub(crate) fn within<T>(self, ui: &Ui, draw: impl FnOnce() -> T) -> T {
        struct Restore(Option<(u32, Rows)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                LIST.set(self.0);
            }
        }
        let _restore = Restore(LIST.replace(Some((window(ui), self))));
        draw()
    }

    pub(super) fn table_grid(self, ui: &Ui) -> RowGrid {
        let available = ui.content_region_avail()[0];
        let width = self.table_width.unwrap_or(available).min(available);
        RowGrid::new(ui, ui.cursor_screen_pos()[0], width, self.table_level, self.action_width())
    }

    pub(in crate::ui::kit) fn here(ui: &Ui) -> Option<Self> {
        LIST.get().filter(|(id, _)| *id == window(ui)).map(|(_, rows)| rows)
    }

    pub(super) fn level(self, depth: usize, flat: bool) -> usize {
        if flat { 0 } else { depth + usize::from(!self.rooted) }
    }

    pub(in crate::ui::kit) fn action_width(self) -> f32 {
        if self.actions { size::row() } else { 0.0 }
    }
}

/// Horizontal positions in screen points. A level is one square. The
/// arrow lives in the preceding square, even on a leaf. Only names flex.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::ui::kit) struct RowGrid {
    pub level: usize,
    pub arrow: f32,
    pub icon: f32,
    pub name: f32,
    pub value: f32,
    pub action: f32,
    pub end: f32,
}

impl RowGrid {
    /// ImGui already subtracts a visible scrollbar. Clamp to the same
    /// edge when it is absent without charging narrower subcolumns twice.
    pub fn width(_ui: &Ui, left: f32, width: f32) -> f32 {
        // SAFETY: read the current window and style inside its UI frame.
        let limit = unsafe {
            let win = &*sys::igGetCurrentWindow();
            win.Pos.x + win.Size.x - win.WindowPadding.x - (*sys::igGetStyle()).ScrollbarSize
        };
        width.min(limit - left).max(1.0)
    }

    pub fn new(ui: &Ui, left: f32, width: f32, level: usize, action: f32) -> Self {
        Self::at(left, left + Self::width(ui, left, width), level, action)
    }

    pub fn at(left: f32, right: f32, level: usize, action: f32) -> Self {
        let icon = left + level as f32 * size::INDENT;
        let end = (right - space::icon()).max(left + 1.0);
        let action = (end - action).max(left + 1.0);
        Self {
            level,
            arrow: icon - size::INDENT,
            icon,
            name: icon + size::ICON + space::icon(),
            value: if action < end { action - space::icon() } else { action },
            action,
            end,
        }
    }

    /// The complete value or nothing. Leave at least one short word of a
    /// long name, or just its measured width when the name is shorter.
    pub fn fit<'a>(&self, ui: &Ui, name: &str, value: &'a str) -> Fit<'a> {
        let room = (self.value - self.name).max(0.0);
        if !value.is_empty() && !value.contains(['\n', '\r']) {
            let width = ui.calc_text_size(value)[0].ceil();
            let left = room - width - space::icon();
            if left >= ui.calc_text_size(name)[0].min(2.0 * size::ICON) {
                return Fit { room: left, value, x: self.value - width, width };
            }
        }
        Fit { room, value: "", x: self.value, width: 0.0 }
    }
}

pub(in crate::ui::kit) struct Fit<'a> {
    pub room: f32,
    pub value: &'a str,
    pub x: f32,
    pub width: f32,
}
