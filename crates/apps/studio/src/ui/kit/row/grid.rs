//! Geometry shared by list rows, tree rows and their headings.

use std::cell::Cell;

use dear_imgui_rs::{Ui, sys};

use super::{size, space};

/// The list decides which columns exist before any clipped rows are visited.
#[derive(Clone, Copy, Default)]
pub(crate) struct Rows {
    rooted: bool,
    actions: bool,
    pub(super) linked: bool,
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

    pub(crate) fn links(mut self) -> Self {
        self.linked = true;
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
        super::tree::scope(ui, draw)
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
    /// Where the row starts.
    pub left: f32,
    /// Its levels stand closer together in a narrow pane.
    pub branch: bool,
    pub arrow: f32,
    pub icon: f32,
    pub name: f32,
    pub value: f32,
    pub action: f32,
    pub end: f32,
}

impl RowGrid {
    pub fn new(_ui: &Ui, left: f32, width: f32, level: usize, action: f32) -> Self {
        Self::at(left, left + width.max(1.0), level, action)
    }

    pub fn at(left: f32, right: f32, level: usize, action: f32) -> Self {
        Self::with_indent(left, right, level, action, size::INDENT)
    }

    pub fn tree(_ui: &Ui, left: f32, width: f32, level: usize, action: f32) -> Self {
        Self::tree_at(left, left + width.max(1.0), level, action)
    }

    fn tree_at(left: f32, right: f32, level: usize, action: f32) -> Self {
        // Keep space for the label and tools in a narrow pane. Past that
        // point, cap the visual indent while the hierarchy keeps its depth.
        let width = right - left;
        let room = (width - 80.0).max(0.0);
        let pitch = ((width - 100.0) / 8.75).clamp(2.0, size::INDENT);
        let preferred = (level.saturating_sub(1) as f32 * pitch).min(room);
        let base = Self::at(left, right, level.min(1), action);
        Self { level, branch: true, arrow: base.arrow + preferred, icon: base.icon + preferred, name: base.name + preferred, ..base }
    }

    /// The columns the same list gives a row at another level.
    pub fn beside(&self, level: usize) -> Self {
        let (right, action) = (self.end + space::WORD, self.end - self.action);
        if self.branch { Self::tree_at(self.left, right, level, action) } else { Self::at(self.left, right, level, action) }
    }

    fn with_indent(left: f32, right: f32, level: usize, action: f32, indent: f32) -> Self {
        let first = left + super::row_inset();
        // An arrow and the space after it lead to the icon.
        let arrow = first + (level as f32 - 1.0) * indent;
        let icon = if level == 0 { first } else { arrow + size::ICON + space::icon() };
        let end = (right - space::WORD).max(left + 1.0);
        let action = (end - action).max(left + 1.0);
        Self {
            level,
            left,
            branch: false,
            arrow,
            icon,
            name: icon + size::ICON + space::icon(),
            value: if action < end { action - space::icon() } else { action },
            action,
            end,
        }
    }

    /// A short value, a count, is kept whole beside a cut name. A longer
    /// one gives way: the name is read first, and the value is cut to what
    /// is left, or left out.
    pub fn fit<'a>(&self, ui: &Ui, name: &str, value: &'a str) -> Fit<'a> {
        let room = (self.value - self.name).max(0.0);
        if !value.is_empty() && !value.contains(['\n', '\r']) {
            let width = ui.calc_text_size(value)[0].ceil();
            let named = ui.calc_text_size(name)[0].ceil();
            let left = room - width - space::WORD;
            if left >= if width <= COUNT { named.min(2.0 * size::ICON) } else { named } {
                return Fit { room: left, value, x: self.value - width, width };
            }
            let width = room - named - space::WORD;
            if width >= COUNT {
                return Fit { room: named, value, x: self.value - width, width };
            }
        }
        Fit { room, value: "", x: self.value, width: 0.0 }
    }
}

/// As wide as a count gets.
const COUNT: f32 = 40.0;

pub(in crate::ui::kit) struct Fit<'a> {
    pub room: f32,
    pub value: &'a str,
    pub x: f32,
    pub width: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn twelve_levels_keep_a_label_and_an_action_in_a_120_point_pane() {
        let grid = RowGrid::tree_at(0.0, 120.0, 13, 22.0);
        let parent = RowGrid::tree_at(0.0, 120.0, 12, 0.0);
        assert!(grid.arrow > parent.arrow);
        assert!(grid.name < grid.value);
        assert_eq!(grid.end, parent.end);
    }
}
