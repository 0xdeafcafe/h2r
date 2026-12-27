//! A list row owns its whole pitch, including the pointer target.
//! Section headers and virtualised rows use the same pitch.
use dear_imgui_rs::{StyleColor, StyleVar, Ui};

use crate::theme;
use crate::ui::kit::tips::{self, Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{cut_to, end_at, fill, label, line, mid, text, tight, touch};

/// A full-width, single-line choice. Keeps the last item available for
/// hover, context menus, scrolling and drag sources.
pub fn list_row(ui: &Ui, label: &str, selected: bool) -> bool {
    ListRow::new(label, selected).draw(ui)
}

/// A menu or combo sizes itself from the full option text. Keep its
/// natural width and use the kit's menu pitch.
/// Unlike truncated label text, the submitted ID never depends on width.
pub fn option_row(ui: &Ui, label: impl AsRef<str>, selected: bool) -> bool {
    ListRow::new(label.as_ref(), selected)
        .height(size::MENU_ROW)
        .draw_with_width(ui, 0.0)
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
        let left = if width > 0.0 {
            row_inset()
        } else {
            space::WORD
        };
        let right = space::WORD;
        let focused = ui.is_window_focused();
        let [rest, hover, pressed] = row_colours(self.selected, focused);
        let _rest = ui.push_style_color(StyleColor::Header, rest);
        let _hover = ui.push_style_color(StyleColor::HeaderHovered, hover);
        let _pressed = ui.push_style_color(StyleColor::HeaderActive, pressed);
        let _ring = ui.push_style_color(
            StyleColor::NavCursor,
            if self.selected && focused {
                t::ON_SELECTED
            } else {
                t::LINK
            },
        );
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
            natural_room(x + ui.calc_text_size(shown)[0] + left + right);
        }
        if !shown.is_empty() && ink[3] > 0.0 && ui.is_item_visible() {
            let room = ui.item_rect_size()[0];
            let text = theme::fit_key(ui, shown, (room - left - right).max(0.0));
            let selected = self.selected && focused || ui.is_item_active();
            let ink = theme::on_select(selected, ink);
            let top = theme::text_top(ui, y, self.height);
            theme::paint().add_text([x + left, top], theme::ink(ink), &text);
            cut_to(shown, &text);
        }
        // Its whole name, which the row may have cut. A caller that has
        // more to say of it says it after.
        tips::drawn(self.label);
        tips::says(
            ui,
            if self.selected {
                "It is picked"
            } else {
                "Picks it"
            },
        );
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

/// A list or tree row's left inset; it leaves a word's inset at its right.
pub fn row_inset() -> f32 {
    space::ICON
}

/// The rest, hover and pressed fills of an Ick list row.
pub(super) fn row_colours(selected: bool, focused: bool) -> [[f32; 4]; 3] {
    const HOVER: [f32; 4] = [47.0 / 255.0, 47.0 / 255.0, 51.0 / 255.0, 1.0];
    match (selected, focused) {
        (true, true) => [t::SELECTED; 3],
        (true, false) => [t::SELECTED_IDLE, t::SELECTED_IDLE, t::SELECTED],
        (false, _) => [theme::FLAT_BUTTON, HOVER, t::SELECTED],
    }
}

/// Reserve a non-interactive row for a section label in a clipped list.
pub fn list_heading_space(ui: &Ui) {
    let _spacing = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
    ui.dummy([ui.content_region_avail()[0].max(1.0), theme::row_h()]);
}

/// A picture in the editor. Scope its corners to this item so tiled textures
/// and the game view keep all their pixels.
pub(crate) fn media_image(ui: &Ui, texture: dear_imgui_rs::TextureId, size: [f32; 2]) {
    let _image = ui.push_style_var(StyleVar::ImageRounding(theme::CONTAINER_R));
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

/// A two-line row: an optional 32 pt picture at the left, the title and a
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
pub(crate) const THUMB_PICTURE: f32 = 32.0;
const TITLE_LINE: f32 = 16.0;
const CAPTION_LINE: f32 = 14.0;

/// Ick's thumbnail edge. A selected tile gains one extra point outside it.
pub(super) fn thumbnail_frame(dl: &theme::Paint, a: [f32; 2], b: [f32; 2], selected: bool, hovered: bool) {
    line(dl, a, b, if selected { t::LINK } else if hovered { t::BUTTON_LINE } else { t::LINE });
    if selected {
        line(dl, a.map(|p| p - 1.0), b.map(|p| p + 1.0), t::LINK);
    }
}

/// A picture row across the width left at the cursor. The trailing tool
/// has its own pointer and keyboard target.
pub fn thumb_row(ui: &Ui, id: &str, r: ThumbRow<'_>) -> ThumbHit {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0].max(1.0);
    let b = [x + width, y + THUMB_ROW_H];
    let trailing = r
        .trailing
        .filter(|_| width > size::TOOL + 2.0 * space::EDGE);
    let trail_x = b[0] - space::EDGE - size::TOOL;
    let hit_w = trailing.map_or(width, |_| trail_x - x);
    let tip = Tip::new(
        r.title,
        if r.selected {
            "It is picked"
        } else {
            "Picks it"
        },
    )
    .note(r.meta)
    .key(Bound::Focused("Return"));
    let on = tight(ui, || {
        touch(ui, &label(r.title, id), [hit_w, THUMB_ROW_H], &tip)
    });
    let dl = theme::paint();
    let [rest, hover, pressed] = row_colours(false, false);
    let face = if r.selected {
        t::SELECTED_CARD
    } else {
        on.ease(rest, hover, pressed)
    };
    fill(&dl, on.min, b, face);
    fill(&dl, [x, b[1] - 1.0], b, t::ROW_LINE);

    let right = trailing.map_or(b[0], |_| trail_x) - space::EDGE;
    let mut left = x + space::EDGE;
    if let Some(thumb) = r.thumb.filter(|_| left + THUMB_PICTURE <= right) {
        let top = mid(y, THUMB_ROW_H, THUMB_PICTURE);
        let (a, end) = ([left, top], [left + THUMB_PICTURE, top + THUMB_PICTURE]);
        fill(&dl, a, end, t::WELL);
        match thumb {
            RowThumb::Image(tex) => ui.get_window_draw_list().add_image(
                tex,
                a,
                end,
                [0.0; 2],
                [1.0; 2],
                theme::ink(theme::IMAGE),
            ),
            RowThumb::Glyph(glyph, colour) => {
                let _icon = theme::icon_size(ui, size::ICON);
                let centre = mid(left, THUMB_PICTURE, ui.calc_text_size(glyph)[0]);
                dl.add_text(
                    [centre, theme::text_top(ui, top, THUMB_PICTURE)],
                    theme::ink(colour),
                    glyph,
                );
            }
        }
        thumbnail_frame(&dl, a, end, false, false);
        left += THUMB_PICTURE + space::EDGE;
    }

    let room = (right - left).max(0.0);
    let top = mid(y, THUMB_ROW_H, TITLE_LINE + CAPTION_LINE);
    let title = theme::fit_key(ui, r.title, room);
    dl.add_text(
        [left, theme::text_top(ui, top, TITLE_LINE)],
        theme::ink(t::TEXT),
        &title,
    );
    cut_to(r.title, &title);
    {
        let _caption = theme::push_caption(ui);
        let cy = top + TITLE_LINE;
        let meta_w = text(ui, &dl, left, cy, CAPTION_LINE, room, t::DIM, r.meta);
        let mut cx = left + meta_w + space::EDGE;
        for chip in r.chips {
            let cw = ui.calc_text_size(chip)[0] + 2.0 * space::ICON;
            if cx + cw > right {
                break;
            }
            fill(&dl, [cx, cy], [cx + cw, cy + CAPTION_LINE], t::WELL);
            text(
                ui,
                &dl,
                cx + space::ICON,
                cy,
                CAPTION_LINE,
                cw,
                t::LABEL,
                chip,
            );
            cx += cw + space::ICON;
        }
    }

    on.ring(ui, &dl, false);
    let mut hit = ThumbHit {
        row: on.clicked,
        trailing: false,
    };
    if let Some((glyph, tip)) = trailing {
        ui.set_cursor_screen_pos([trail_x, mid(y, THUMB_ROW_H, size::TOOL)]);
        hit.trailing =
            theme::icon_button_sized(ui, glyph, &format!("{id}-trailing"), tip, false, size::TOOL);
        end_at(ui, [x, b[1]]);
    }
    hit.row &= !hit.trailing;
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
