//! Picture rows with a caption, chips and a trailing action.

use dear_imgui_rs::{StyleVar, Ui};

use crate::theme;
use crate::ui::kit::button;
use crate::ui::kit::card::{CAPTION_LINE, NAME_LINE, thumb_edge};
use crate::ui::kit::feedback::badge;
use crate::ui::kit::row::row_fill;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, cut_to, end_at, fill, label, mid, text, tight, touch};

/// A picture in the editor. Scope its corners to this item so tiled textures
/// and the game view keep all their pixels.
pub(crate) fn media_image(ui: &Ui, texture: dear_imgui_rs::TextureId, size: [f32; 2]) {
    let _image = ui.push_style_var(StyleVar::ImageRounding(theme::CONTAINER_R));
    let _alpha = ui.push_style_var(StyleVar::Alpha(1.0));
    ui.image(texture, size);
}

/// A [`thumb_row`]'s picture: a texture, or a glyph in its colour on the
/// well where there is none yet.
#[derive(Clone, Copy, Debug)]
pub(crate) enum RowThumb<'a> {
    // The pictures of lines, captures and the picker come with their rows.
    #[allow(dead_code)]
    Image(dear_imgui_rs::TextureId),
    Glyph(&'a str, [f32; 4]),
}

/// A two-line row: an optional 32 pt picture at the left, the title and a
/// dim meta line under it, chips after the meta, and an optional trailing
/// ghost icon (its glyph and tooltip).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ThumbRow<'a> {
    pub thumb: Option<RowThumb<'a>>,
    pub title: &'a str,
    pub meta: &'a str,
    pub chips: &'a [&'a str],
    pub trailing: Option<(&'a str, &'a str)>,
    pub selected: bool,
}

/// What a press on a [`thumb_row`] hit.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ThumbHit {
    pub row: bool,
    pub trailing: bool,
}

/// A thumb row's height.
pub(crate) const THUMB_ROW_H: f32 = super::LAYER;
pub(crate) const THUMB_PICTURE: f32 = super::LAYER_PICTURE;
const UPSCALE_PICTURE: f32 = 36.0;

/// A picture row across the width left at the cursor. The trailing tool
/// has its own pointer and keyboard target.
pub(crate) fn thumb_row(ui: &Ui, id: &str, r: ThumbRow<'_>) -> ThumbHit {
    let tip = Tip::new(
        if r.title.is_empty() { "Picture" } else { r.title },
        if r.selected {
            "It is picked"
        } else {
            "Picks it"
        },
    )
    .note(r.meta)
    .key(Bound::Focused("Return"));
    thumb_row_with(ui, id, r, &tip).0
}

/// A picture row that also offers a context menu. Return the row touch,
/// independent of a trailing action, so the caller can anchor its menu.
pub(crate) fn thumb_row_with(
    ui: &Ui, id: &str, r: ThumbRow<'_>, tip: &Tip<'_>,
) -> (ThumbHit, crate::ui::kit::touch::Touch) {
    picture_row(ui, id, r, tip, THUMB_PICTURE, "")
}

/// An Upscale queue row with its job status in a separate trailing cell.
pub(crate) fn upscale_row(ui: &Ui, id: &str, r: ThumbRow<'_>, tip: &Tip<'_>, status: &str) -> (ThumbHit, Touch) {
    picture_row(ui, id, r, tip, UPSCALE_PICTURE, status)
}

fn picture_row(ui: &Ui, id: &str, r: ThumbRow<'_>, tip: &Tip<'_>, picture: f32, status: &str) -> (ThumbHit, Touch) {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    if width <= 0.0 { return (ThumbHit::default(), Touch::default()); }
    let edge = space::edge();
    let chip_pad = space::icon();
    let b = [x + width, y + THUMB_ROW_H];
    let trailing = r.trailing.filter(|_| width > size::TOOL + 2.0 * edge);
    let trail_x = b[0] - edge - size::TOOL;
    let hit_w = trailing.map_or(width, |_| trail_x - x);
    let on = tight(ui, || {
        touch(ui, &label(r.title, id), [hit_w, THUMB_ROW_H], tip)
    });
    let dl = theme::paint();
    let face = if r.selected {
        t::SELECTED_CARD
    } else {
        row_fill(&on, false, false)
    };
    fill(&dl, on.min, b, face);
    fill(&dl, [x, b[1] - 1.0], b, t::ROW_LINE);

    let mut right = trailing.map_or(b[0], |_| trail_x) - edge;
    let mut left = x + edge;
    if let Some(thumb) = r.thumb.filter(|_| left + picture + edge <= right) {
        let top = mid(y, THUMB_ROW_H, picture);
        let (a, end) = ([left, top], [left + picture, top + picture]);
        fill(&dl, a, end, t::WELL);
        match thumb {
            RowThumb::Image(tex) => dl.image(tex, a, end, [0.0; 2], [1.0; 2], theme::IMAGE),
            RowThumb::Glyph(glyph, colour) => {
                let _icon = crate::ui::kit::icon::font_size(ui, size::ICON);
                let centre = mid(left, picture, ui.calc_text_size(glyph)[0]);
                dl.add_text(
                    [centre, crate::ui::kit::words::text_top(ui, top, picture)],
                    theme::ink(colour),
                    glyph,
                );
            }
        }
        thumb_edge(&dl, a, end, false);
        left += picture + edge;
    }
    let status_width = ui.calc_text_size(status)[0].ceil().min((right - left).max(0.0) * 0.5);
    if status_width > 0.0 {
        let shown = crate::ui::kit::words::fit(ui, status, status_width);
        let x = right - ui.calc_text_size(&shown)[0].ceil();
        text(ui, &dl, x, y, THUMB_ROW_H, right - x, t::DIM, &shown);
        right = x - edge;
    }

    let room = (right - left).max(0.0);
    let top = mid(y, THUMB_ROW_H, NAME_LINE + CAPTION_LINE);
    let title = crate::ui::kit::words::fit_key(ui, r.title, room);
    let clip = dl.clip([left.min(right), y], [right, b[1]]);
    if room > 0.0 {
        dl.add_text(
            [left, crate::ui::kit::words::text_top(ui, top, NAME_LINE)],
            theme::ink(t::TEXT),
            &title,
        );
    }
    cut_to(r.title, &title);
    {
        let _caption = crate::ui::kit::words::push_caption(ui);
        let cy = top + NAME_LINE;
        let meta_w = text(ui, &dl, left, cy, CAPTION_LINE, room, t::DIM, r.meta);
        let mut cx = left + meta_w + edge;
        for chip in r.chips {
            let cw = ui.calc_text_size(chip)[0] + 2.0 * chip_pad;
            if cx + cw > right {
                break;
            }
            badge::face(&dl, [cx, cy], [cx + cw, cy + CAPTION_LINE], Some(theme::ink(t::WELL)), None);
            text(
                ui,
                &dl,
                cx + chip_pad,
                cy,
                CAPTION_LINE,
                cw,
                t::LABEL,
                chip,
            );
            cx += cw + chip_pad;
        }
    }

    drop(clip);
    on.ring(ui, &dl, false);
    let mut hit = ThumbHit {
        row: on.clicked,
        trailing: false,
    };
    if let Some((glyph, tip)) = trailing {
        ui.set_cursor_screen_pos([trail_x, mid(y, THUMB_ROW_H, size::TOOL)]);
        hit.trailing =
            button::icon_button_sized(ui, glyph, &format!("{id}-trailing"), tip, false, size::TOOL);
        end_at(ui, [x, b[1]]);
    }
    hit.row &= !hit.trailing;
    (hit, on)
}
