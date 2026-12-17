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
            let text = theme::fit_key(ui, shown, (room - 2.0 * inset).max(0.0));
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

/// A picture in the editor. Scope its corners to this item so tiled textures
/// and the game view keep all their pixels.
pub(crate) fn media_image(ui: &Ui, texture: dear_imgui_rs::TextureId, size: [f32; 2]) {
    let _image = ui.push_style_var(StyleVar::ImageRounding(theme::container_r(0.0)));
    ui.image(texture, size);
}

/// A [`thumb_row`]'s picture: a texture, or a glyph in its colour on the
/// well where there is none yet.
#[derive(Clone, Copy, Debug)]
pub enum RowThumb<'a> {
    // The pictures of lines, captures and the picker come with their rows.
    #[allow(dead_code)]
    Image(dear_imgui_rs::TextureId),
    Glyph(&'a str, [f32; 4]),
}

/// A two-line row: an optional 36 pt picture at the left, the title and a
/// dim meta line under it, chips after the meta, and an optional trailing
/// ghost icon (its glyph and tooltip).
#[derive(Clone, Copy, Debug)]
pub struct ThumbRow<'a> {
    pub thumb: Option<RowThumb<'a>>,
    pub title: &'a str,
    pub meta: &'a str,
    pub chips: &'a [&'a str],
    pub trailing: Option<(&'a str, &'a str)>,
    pub selected: bool,
}

/// What a press on a [`thumb_row`] hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ThumbHit {
    pub row: bool,
    pub trailing: bool,
}

/// A thumb row's height.
pub const THUMB_ROW_H: f32 = 44.0;
const THUMB: f32 = 36.0;

/// A [`ThumbRow`] across the width left at the cursor.
pub fn thumb_row(ui: &Ui, id: &str, r: ThumbRow<'_>) -> ThumbHit {
    let width = ui.content_region_avail()[0].max(1.0);
    let [x, y] = ui.cursor_screen_pos();
    let inset = row_inset();
    let trail = theme::control_h();
    let mut hit = ThumbHit::default();
    hit.row = ListRow::new(&format!("###{id}"), r.selected).height(THUMB_ROW_H).draw_with_width(ui, width);
    let after = ui.cursor_screen_pos();
    let dl = theme::paint();
    let mut left = x + inset;
    if let Some(t) = r.thumb {
        let top = y + ((THUMB_ROW_H - THUMB) * 0.5).round();
        let (a, b) = ([left, top], [left + THUMB, top + THUMB]);
        match t {
            RowThumb::Image(tex) => ui.get_window_draw_list().add_image_rounded(tex, a, b, [0.0; 2], [1.0; 2], theme::IMAGE, theme::container_r(0.0), dear_imgui_rs::DrawFlags::ROUND_ALL),
            RowThumb::Glyph(glyph, colour) => {
                dl.add_rect(a, b, theme::WELL).filled(true).rounding(theme::container_r(theme::CONTROL_R)).build();
                let _icon = theme::icon_size(ui, theme::ICON_BUTTON_SIZE);
                let [gw, gh] = ui.calc_text_size(glyph);
                dl.add_text([(left + (THUMB - gw) * 0.5).round(), (top + (THUMB - gh) * 0.5).round()], colour, glyph);
            }
        }
        dl.add_rect([a[0] + 0.5, a[1] + 0.5], [b[0] - 0.5, b[1] - 0.5], theme::LINE_STRONG).rounding(theme::container_r(theme::CONTROL_R)).build();
        left += THUMB + theme::GAP;
    }
    let right = x + width - inset - if r.trailing.is_some() { trail + theme::GAP } else { 0.0 };
    let room = (right - left).max(1.0);
    let line = ui.text_line_height();
    let top = y + ((THUMB_ROW_H - 2.0 * line - theme::TIGHT) * 0.5).round();
    dl.add_text([left, top], theme::TEXT, &theme::fit_key(ui, r.title, room));
    let meta = theme::fit(ui, r.meta, room);
    dl.add_text([left, top + line + theme::TIGHT], theme::DIM, &meta);
    let mut cx = left + ui.calc_text_size(&meta)[0] + 8.0;
    for chip in r.chips {
        let cw = theme::caption_width(ui, chip) + 2.0 * theme::BADGE_PAD;
        if cx + cw > right {
            break;
        }
        let cy = top + line + theme::TIGHT;
        dl.add_rect([cx, cy], [cx + cw, cy + line], theme::WELL).filled(true).rounding(theme::pill_r(theme::CONTROL_R, line)).build();
        theme::caption_text(ui, &dl, [cx + theme::BADGE_PAD, cy + ((line - theme::CAPTION_SIZE) * 0.5).round() - 1.0], theme::FAINT, chip);
        cx += cw + 4.0;
    }
    drop(dl);
    if let Some((glyph, tip)) = r.trailing {
        ui.set_cursor_screen_pos([x + width - inset - trail, y + ((THUMB_ROW_H - trail) * 0.5).round()]);
        hit.trailing = theme::icon_button(ui, glyph, &format!("{id}-trailing"), tip, false);
        if hit.trailing {
            hit.row = false;
        }
        let _flush = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        ui.set_cursor_screen_pos(after);
        ui.dummy([0.0, 0.0]);
    }
    hit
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
                            let [px, py] = theme::WINDOW_PADDING;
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
                        let [px, py] = theme::WINDOW_PADDING;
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
