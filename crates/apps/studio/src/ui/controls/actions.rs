//! A horizontal row of actions that wraps at the pane's edge.
//!
//! [`action_group`] only places items: each one keeps its own label, id,
//! disabled reason and result. The gap is the current item spacing and the
//! edge is the content region's at the group's start. Nothing is emitted
//! after the last item, so the next widget starts on the next line.

use dear_imgui_rs::Ui;

use crate::theme::{self, ButtonKind};
use crate::ui::kit::tips;

/// The row being laid out ([`action_group`]).
pub struct ActionGroup<'ui> {
    ui: &'ui Ui,
    /// The right edge items must end at, in screen space.
    edge: f32,
    /// Where the item before this one ended.
    end: Option<f32>,
}

/// Lay out the items `body` adds side by side, wrapping each that would
/// cross the pane's right edge.
pub fn action_group<R>(ui: &Ui, body: impl FnOnce(&mut ActionGroup<'_>) -> R) -> R {
    let edge = ui.cursor_screen_pos()[0] + ui.content_region_avail()[0];
    body(&mut ActionGroup {
        ui,
        edge,
        end: None,
    })
}

impl<'ui> ActionGroup<'ui> {
    /// The frame, to measure an item or tooltip the last one.
    pub fn ui(&self) -> &'ui Ui {
        self.ui
    }

    /// Place a `width`-wide item that `draw` draws. `draw` must draw an
    /// item; skip the call for one that is not there.
    pub fn item<R>(&mut self, width: f32, draw: impl FnOnce(&Ui) -> R) -> R {
        let gap = self.ui.clone_style().item_spacing()[0];
        if self.end.is_some_and(|end| fits(end, gap, width, self.edge)) {
            self.ui.same_line();
        }
        let out = draw(self.ui);
        self.end = Some(self.ui.item_rect_max()[0]);
        out
    }

    /// A label and its bar wrap together. The width includes the label,
    /// which stays outside the drag target and its fill.
    pub fn labelled_bar(&mut self, id: &str, value: &mut f32, width: f32, bar: theme::ValueBar<'_>, shown: Option<&str>) -> bool {
        let label_w = self.ui.calc_text_size(bar.label)[0] + 4.0;
        self.item(width, |ui| {
            ui.align_text_to_frame_padding();
            super::readout(ui, bar.label, None);
            ui.same_line_with_spacing(0.0, 4.0);
            let changed = theme::value_bar_shown(ui, id, value, width - label_w, theme::ValueBar { label: "", ..bar }, shown);
            tips::called(bar.label);
            changed
        })
    }

    /// A [`theme::button`].
    pub fn button(&mut self, label: &str, kind: ButtonKind) -> bool {
        let width = action_width(self.ui, label, kind);
        self.item(width, |ui| theme::button(ui, label, kind))
    }

    /// A [`super::action_off`].
    pub fn action_off(&mut self, text: &str, id: &str, off: Option<&str>) -> bool {
        let width = action_width(self.ui, text, ButtonKind::Secondary);
        self.item(width, |ui| super::action_off(ui, text, id, off))
    }

    pub fn primary_action_off(&mut self, text: &str, id: &str, off: Option<&str>) -> bool {
        let width = action_width(self.ui, text, ButtonKind::Primary);
        self.item(width, |ui| super::primary_action_off(ui, text, id, off))
    }

    /// A [`super::ghost`].
    pub fn ghost(&mut self, text: &str, id: &str) -> bool {
        let width = action_width(self.ui, text, ButtonKind::Ghost);
        self.item(width, |ui| super::ghost(ui, text, id))
    }
}

pub use crate::theme::action_width;

/// Whether an item `width` wide fits after one that ended at `end`.
fn fits(end: f32, gap: f32, width: f32, edge: f32) -> bool {
    end + gap + width <= edge
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_item_fits_up_to_the_edge_and_wraps_past_it() {
        assert!(fits(50.0, 6.0, 44.0, 100.0));
        assert!(!fits(50.0, 6.0, 44.5, 100.0));
    }

    /// Skipped without a wgpu adapter.
    #[test]
    fn a_group_wraps_and_leaves_no_line_after_it() {
        let _turn = crate::headless::ONE_CONTEXT
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = crate::headless::Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        h.draw(|ui| {
            let window = ui
                .window("Actions###actions-test")
                .size([220.0, 400.0], dear_imgui_rs::Condition::Always);
            window.build(|| {
                let gap = ui.clone_style().item_spacing();
                let primary = "Key node###key-measure";
                let width = action_width(ui, primary, ButtonKind::Primary);
                action_group(ui, |row| {
                    row.button(primary, ButtonKind::Primary);
                    assert_eq!(ui.item_rect_size()[0], width);
                    row.item(320.0, |ui| {
                        ui.invisible_button("oversize", [320., 20.]);
                        assert_eq!(
                            ui.item_rect_min()[0],
                            ui.window_pos()[0] + ui.clone_style().window_padding()[0]
                        );
                    });
                });
                let rects = action_group(ui, |row| {
                    ["a", "b", "c"].map(|id| {
                        row.item(80.0, |ui| {
                            ui.invisible_button(id, [80.0, 20.0]);
                            (ui.item_rect_min(), ui.item_rect_max())
                        })
                    })
                });
                let [a, b, c] = rects;
                assert_eq!(b.0[1], a.0[1], "the second shares the line");
                assert_eq!(b.0[0], a.1[0] + gap[0]);
                assert_eq!(c.0[0], a.0[0], "the third wraps to the left edge");
                assert_eq!(c.0[1], a.1[1] + gap[1]);
                assert_eq!(ui.cursor_screen_pos(), [a.0[0], c.1[1] + gap[1]]);
            });
        })
        .unwrap();
    }
}
