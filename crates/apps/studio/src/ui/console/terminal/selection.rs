//! ImGui owns the active grid item through a drag. Each backend translates
//! its viewport coordinates into points in its own scrollback buffer.
use super::backend::TerminalBackend;
use dear_imgui_rs::{MouseButton, Ui};

#[derive(Default)]
pub(super) struct Drag {
    pressed: Option<(u16, u16)>,
    last_frame: usize,
}

impl Drag {
    pub(super) fn hidden(&self, ui: &Ui) -> bool {
        self.pressed.is_some() && self.last_frame != ui.frame_count()
    }

    pub(super) fn end(&mut self, backend: &mut dyn TerminalBackend) {
        if self.pressed.take().is_some() {
            backend.end_selection();
        }
    }

    pub(super) fn update(
        &mut self,
        ui: &Ui,
        backend: &mut dyn TerminalBackend,
        [left, top]: [f32; 2],
        cell: [f32; 2],
        rows: u16,
        cols: u16,
    ) {
        self.last_frame = ui.frame_count();
        // The invisible grid button captures the mouse. A different tab,
        // widget or window taking over ends the drag at its last known cell.
        let begin = ui.is_item_activated() && ui.is_mouse_clicked(MouseButton::Left);
        if !ui.is_item_active() && !ui.is_item_deactivated() {
            self.end(backend);
            return;
        }
        if !begin && self.pressed.is_none() {
            return;
        }
        let [x, y] = ui.io().mouse_pos();
        let col = ((x - left) / cell[0]).floor() as u16;
        let row = ((y - top) / cell[1]).floor() as u16;
        let pos = (
            row.min(rows.saturating_sub(1)),
            col.min(cols.saturating_sub(1)),
        );
        if begin {
            backend.begin_selection(pos);
            self.pressed = Some(pos);
        } else if let Some(start) = self.pressed
            && (ui.is_item_active() || ui.is_mouse_released(MouseButton::Left))
            && (start != pos || ui.is_mouse_dragging(MouseButton::Left))
        {
            backend.extend_selection(pos);
        }
        if !ui.is_item_active() {
            self.end(backend);
        }
    }
}
