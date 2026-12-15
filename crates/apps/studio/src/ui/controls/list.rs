//! A list row owns its whole pitch, including the pointer target.
//! Section headers and virtualised rows use the same pitch.
use dear_imgui_rs::{StyleColor, StyleVar, Ui};

use crate::theme;

/// A full-width, single-line choice. Keeps the last item available for
/// hover, context menus, scrolling and drag sources.
pub fn list_row(ui: &Ui, label: &str, selected: bool) -> bool {
    ListRow::new(label, selected).draw(ui)
}

/// A menu or combo sizes itself from the full option text. Keep its
/// natural width while using the same pitch and alignment as a list.
/// Unlike truncated label text, the submitted ID never depends on width.
pub fn option_row(ui: &Ui, label: impl AsRef<str>, selected: bool) -> bool {
    let text = label.as_ref();
    let clicked = ListRow::new(text, selected).draw_with_width(ui, 0.0);
    if ui.is_item_hovered() {
        let name = super::visible(text);
        let width = ui.item_rect_max()[0] - ui.item_rect_min()[0] - 2.0 * row_inset();
        if ui.calc_text_size(name)[0] > width {
            ui.set_item_tooltip(name);
        }
    }
    clicked
}

pub struct ListRow<'a> {
    label: &'a str,
    selected: bool,
    height: f32,
    close: bool,
    double: bool,
}

impl<'a> ListRow<'a> {
    pub fn new(label: &'a str, selected: bool) -> Self {
        Self {
            label,
            selected,
            height: theme::row_h(),
            close: true,
            double: false,
        }
    }

    /// Use the same height as the clipper when a row contains a picture.
    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn keep_open(mut self) -> Self {
        self.close = false;
        self
    }

    pub fn double_click(mut self) -> Self {
        self.double = true;
        self
    }

    pub fn draw(self, ui: &Ui) -> bool {
        self.draw_with_width(ui, ui.content_region_avail()[0].max(1.0))
    }

    fn draw_with_width(self, ui: &Ui, width: f32) -> bool {
        // Selectable extends its hit box by half the item spacing on each
        // side. These rows already fill the column and include the gap.
        let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        // The label keeps the control inset from the fill's edge on every
        // state: the selectable's own text (flush with its fill) is hidden
        // and the label painted [`row_inset`] in, on the row's centre line.
        // The label, its ID and what the probe reads stay the selectable's.
        let shown = super::visible(self.label);
        let inset = row_inset();
        let ink = ui.style_color(StyleColor::Text);
        let clicked = {
            let _hide = ui.push_style_color(StyleColor::Text, [0.0; 4]);
            ui.selectable_config(self.label)
                .size([width, self.height])
                .selected(self.selected)
                .close_popups(self.close)
                .allow_double_click(self.double)
                .build()
        };
        let [x, y] = ui.item_rect_min();
        if width <= 0.0 {
            // A natural-width option fills its menu (width 0) and gives the
            // menu its text's width plus the inset on both sides.
            natural_room(x + ui.calc_text_size(shown)[0] + 2.0 * inset);
        }
        if !shown.is_empty() && ui.is_item_visible() {
            let room = ui.item_rect_size()[0];
            let text = theme::fit(ui, shown, (room - 2.0 * inset).max(0.0));
            let top = y + ((self.height - ui.text_line_height()) * 0.5).round();
            ui.get_window_draw_list().add_text([x + inset, top], theme::faded(ink, ui.clone_style().alpha()), &*text);
        }
        clicked
    }
}

/// Widen the current window's content to screen x `right`, as an item that
/// wide would (a menu sizes itself from its content).
fn natural_room(right: f32) {
    // SAFETY: the current window on the UI thread inside a frame; null
    // outside one.
    unsafe {
        let window = dear_imgui_rs::sys::igGetCurrentWindow();
        if !window.is_null() {
            let max = &mut (*window).DC.CursorMaxPos;
            max.x = max.x.max(right);
        }
    }
}

/// How far a list row's label sits in from its fill's left edge: the
/// density's control inset, as a field's or a button's text.
pub fn row_inset() -> f32 {
    theme::space().frame_padding[0]
}

/// Reserve a non-interactive row for a section label in a clipped list.
pub fn list_heading_space(ui: &Ui) {
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
    ui.dummy([ui.content_region_avail()[0].max(1.0), theme::row_h()]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::{Headless, ONE_CONTEXT};
    use crate::theme::Density;

    #[test]
    fn panel_columns_and_bodies_inset_controls_even_in_a_flush_host() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        let mut checked = 0;
        h.draw(|ui| {
            for (i, density) in [Density::Comfortable, Density::Compact].into_iter().enumerate() {
                let _density = theme::density(ui, density);
                let _flush = ui.push_style_var(StyleVar::WindowPadding([0.0; 2]));
                ui.window(format!("Host###insets-{i}"))
                    .position([10.0, 10.0 + 300.0 * i as f32], dear_imgui_rs::Condition::Always)
                    .size([640.0, 280.0], dear_imgui_rs::Condition::Always)
                    .build(|| {
                        let mut check = || {
                            let [x, y] = ui.window_pos();
                            let [w, h] = ui.window_size();
                            let [px, py] = density.space().window_padding;
                            assert_eq!(ui.cursor_screen_pos(), [x + px, y + py]);
                            assert_eq!(ui.content_region_avail(), [w - 2.0 * px, h - 2.0 * py]);
                            list_row(ui, "Select", false);
                            assert_eq!(ui.item_rect_min(), [x + px, y + py]);
                            assert_eq!(ui.item_rect_max()[0], x + w - px);
                            checked += 1;
                        };
                        theme::panel_pane(ui, "##column", 290.0, dear_imgui_rs::WindowFlags::empty(), &mut check);
                        ui.same_line();
                        theme::panel_body(ui, "##body", &mut check);
                    });
            }
        })
        .unwrap();
        assert_eq!(checked, 4);
    }

    #[test]
    fn inset_panes_keep_headers_and_targets_on_one_pitch_in_both_densities() {
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut h) = Headless::new([800.0, 700.0], 1.0) else {
            return;
        };
        h.draw(|ui| {
            ui.window("Rows###rows-test")
                .size([450.0, 520.0], dear_imgui_rs::Condition::Always)
                .build(|| {
                    for density in [Density::Compact, Density::Comfortable] {
                        let _density = theme::density(ui, density);
                        let start = ui.cursor_screen_pos();
                        let [px, py] = density.space().window_padding;
                        let pitch = density.space().row_h;
                        let gap = ui.clone_style().item_spacing();
                        theme::inset_pane(ui, &format!("rows-{density:?}"), [360., 180.], || {
                            let [x, y] = ui.cursor_screen_pos();
                            assert_eq!([x, y], [start[0] + px, start[1] + py]);
                            list_heading_space(ui);
                            for (i, label) in ["First", "Second"].iter().enumerate() {
                                list_row(ui, label, i == 1);
                                let top = y + (i + 1) as f32 * pitch;
                                assert_eq!(ui.item_rect_min(), [x, top]);
                                assert_eq!(ui.item_rect_max(), [start[0] + 360. - px, top + pitch]);
                                assert_eq!(ui.cursor_screen_pos(), [x, top + pitch]);
                                assert_eq!(ui.clone_style().item_spacing(), gap);
                            }
                        });
                    }
                });
        })
        .unwrap();
    }
}
