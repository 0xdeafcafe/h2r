//! A picture's backing and frame. The caller supplies its bounds and crop.

use dear_imgui_rs::{DrawListMut, TextureId, Ui};

use super::{Shown, cover_uv};
use crate::theme::{self, Paint};
use crate::ui::kit::game_art::GameArt;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tokens::size;
use crate::ui::kit::tile::media_image;

/// A photo fills its frame at full strength. Control styling applies to
/// the caption and frame, while the pixels remain readable.
pub(super) fn cover_on(dl: &Paint, (texture, size): Shown, a: [f32; 2], b: [f32; 2], focus: [f32; 2]) {
    let (from, to) = cover_uv(size, [b[0] - a[0], b[1] - a[1]], focus);
    dl.image(texture, a, b, from, to, theme::IMAGE);
}

/// A card's face while there is no picture: its own ground, with the
/// kind's icon at its usual size in the middle.
pub(super) fn plain(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], icon: Icon) {
    dl.add_rect(a, b, theme::look_colour(super::THUMB)).filled(true).build();
    let _clip = dl.clip(a, b);
    let at = [0, 1].map(|k| ((a[k] + b[k] - size::ICON) * 0.5).round());
    icon::draw_at(ui, icon, at, size::ICON, 1.0);
}

/// A card-sized picture. A kind that never has one of its own shows the
/// game's ([`GameArt::of`]), and any other its icon on the plain face.
pub(crate) fn preview(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], shown: Option<Shown>, icon: Icon) {
    match shown.or_else(|| GameArt::of(icon).and_then(GameArt::picture)) {
        Some(shown) => {
            dl.add_rect(a, b, theme::look_colour(super::THUMB)).filled(true).build();
            cover_on(dl, shown, a, b, [0.5; 2]);
        }
        None => plain(ui, dl, a, b, icon),
    }
}

/// The square backing of a picture, with an optional one-point edge.
pub(crate) fn frame(ui: &Ui, bounds: [[f32; 2]; 2], backing: [f32; 4], edge: Option<[f32; 4]>) {
    frame_on(&ui.get_window_draw_list(), bounds, backing, edge);
}

/// A frame on a list already borrowed, for example within a picture clip.
pub(crate) fn frame_on(draw: &DrawListMut<'_>, [a, b]: [[f32; 2]; 2], backing: [f32; 4], edge: Option<[f32; 4]>) {
    draw.add_rect(a, b, theme::look_colour(backing)).filled(true).build();
    if let Some(edge) = edge {
        draw.add_rect(a.map(|v| v + 0.5), b.map(|v| v - 0.5), theme::look_colour(edge)).build();
    }
}

/// A texture between two corners, with an explicit UV crop and tint.
pub(crate) fn part(ui: &Ui, texture: TextureId, bounds: [[f32; 2]; 2], uv: [[f32; 2]; 2], tint: [f32; 4]) {
    part_on(&ui.get_window_draw_list(), texture, bounds, uv, tint);
}

/// A texture on a list already borrowed. The caller's clip stays in force.
pub(crate) fn part_on(
    draw: &DrawListMut<'_>, texture: TextureId, [a, b]: [[f32; 2]; 2], [from, to]: [[f32; 2]; 2], tint: [f32; 4],
) {
    draw.add_image(texture, a, b, from, to, tint);
}

/// The whole texture fitted to its room, centred to the nearest point.
pub(crate) fn fitted(
    ui: &Ui, texture: TextureId, pixels: [f32; 2], [[x, y], [w, h]]: [[f32; 2]; 2], zoom_limit: f32, tint: [f32; 4],
) {
    let [pw, ph] = fit_size(pixels, [w, h], zoom_limit);
    let at = [(x + (w - pw) * 0.5).round(), (y + (h - ph) * 0.5).round()];
    part(ui, texture, [at, [at[0] + pw, at[1] + ph]], [[0.0; 2], [1.0; 2]], tint);
}

fn fit_size([pw, ph]: [f32; 2], [w, h]: [f32; 2], zoom_limit: f32) -> [f32; 2] {
    let fit = (w / pw.max(1.0)).min(h / ph.max(1.0)).min(zoom_limit);
    [pw * fit, ph * fit]
}

/// A passive picture centred inside a fixed-height well.
pub(crate) fn in_well(ui: &Ui, height: f32, pixels: [f32; 2], texture: TextureId) {
    let [[x, y], [width, height]] = well(ui, height, theme::STAGE);
    let [w, h] = fit_size(pixels, [width, height], f32::INFINITY);
    ui.set_cursor_screen_pos([x + (width - w) * 0.5, y + (height - h) * 0.5]);
    media_image(ui, texture, [w, h]);
    end_well(ui, [x, y], [width, height]);
}

/// The well while its picture is read.
pub(crate) fn loading(ui: &Ui, height: f32) {
    let [[x, y], [width, height]] = well(ui, height, theme::WELL);
    let words = "Loading preview\u{2026}";
    let [w, h] = ui.calc_text_size(words);
    ui.set_cursor_screen_pos([x + (width - w) * 0.5, y + (height - h) * 0.5]);
    ui.text_disabled(words);
    end_well(ui, [x, y], [width, height]);
}

/// The well with no picture, with its title and the reason in it.
pub(crate) fn unavailable(ui: &Ui, height: f32, title: &str, hint: &str) {
    let [origin, size] = well(ui, height, theme::WELL);
    crate::ui::kit::feedback::empty_state_in(ui, theme::icon::PACKAGE, title, hint, height);
    end_well(ui, origin, size);
}

fn well(ui: &Ui, height: f32, backing: [f32; 4]) -> [[f32; 2]; 2] {
    let [x, y] = ui.cursor_screen_pos();
    let width = ui.content_region_avail()[0];
    frame(ui, [[x, y], [x + width, y + height]], backing, Some(theme::RULE));
    [[x, y], [width, height]]
}

fn end_well(ui: &Ui, [x, y]: [f32; 2], [w, h]: [f32; 2]) {
    ui.set_cursor_screen_pos([x, y + h]);
    ui.dummy([w, 0.0]);
}

/// The compact failure state of a fading preview, at its existing bounds.
pub(crate) fn unavailable_at(ui: &Ui, [a, b]: [[f32; 2]; 2], alpha: f32, title: &str, hint: &str) {
    use crate::ui::kit::tokens::space;
    let draw = ui.get_window_draw_list();
    frame_on(&draw, [a, b], theme::faded(theme::WELL, alpha), None);
    const HINT_GAP: f32 = 2.0;
    let line = ui.text_line_height();
    let mid = ((a[1] + b[1]) * 0.5 - line).round();
    let left = a[0] + space::word();
    let room = b[0] - a[0] - 2.0 * space::word();
    draw.add_text([left, mid], theme::faded(theme::look_colour(theme::DIM), alpha), title);
    draw.add_text([left, mid + line + HINT_GAP], theme::faded(theme::look_colour(theme::FAINT), alpha), crate::ui::kit::words::fit(ui, hint, room));
}

/// A preview's skeleton over `a`..`b`: the input well with the kind's
/// `glyph` in its middle, faint while `pending` (the picture is on its
/// way), in its own colour when the glyph is all there is.
pub(crate) fn preview_skeleton(ui: &Ui, dl: &theme::Paint, a: [f32; 2], b: [f32; 2], glyph: (&str, [f32; 4]), pending: bool) {
    dl.add_rect(a, b, theme::ink(theme::INPUT)).rounding(theme::CONTAINER_R).filled(true).build();
    let _icon = crate::ui::kit::icon::font_size(ui, 28.0);
    let size = ui.calc_text_size(glyph.0);
    let at = [((a[0] + b[0] - size[0]) * 0.5).round(), ((a[1] + b[1] - size[1]) * 0.5).round()];
    let colour = if pending { theme::faded(glyph.1, 0.3) } else { glyph.1 };
    dl.add_text(at, theme::ink(colour), glyph.0);
}

/// The alpha a preview's picture draws at on `key`: 0 until it is
/// `ready`, then up to 1 over [`theme::ANIM_PREVIEW`]. A picture ready the first
/// time its slot is drawn (a card scrolled back into view, a cached
/// picture) shows at once.
pub(crate) fn preview_alpha(ui: &Ui, key: u32, ready: bool) -> f32 {
    if ready && !theme::motion::known(key) {
        return theme::motion::fade_ui(ui, key, true, 0.0, 0.0);
    }
    theme::motion::fade_ui(ui, key, ready, theme::ANIM_PREVIEW, 0.0)
}

/// A preview's place, `size` at the cursor, laid out at its final size
/// from the first frame so the card or row around it never changes shape
/// (docs/apps/studio/design-standards.md, "Motion"): the skeleton
/// ([`preview_skeleton`], the glyph faint) until `ready`, then `draw`
/// paints the picture into the rectangle at the alpha it is given,
/// fading in over [`theme::ANIM_PREVIEW`] with no change of size. `id` keys the
/// fade in the current ID scope.
pub(crate) fn preview_slot(
    ui: &Ui,
    id: &str,
    size: [f32; 2],
    glyph: (&str, [f32; 4]),
    ready: bool,
    draw: impl FnOnce([f32; 2], [f32; 2], f32),
) {
    let a = ui.cursor_screen_pos();
    let b = [a[0] + size[0], a[1] + size[1]];
    ui.dummy(size);
    let alpha = preview_alpha(ui, ui.get_id(id).raw(), ready);
    if alpha < 1.0 {
        preview_skeleton(ui, &theme::paint(), a, b, glyph, true);
    }
    if ready {
        draw(a, b, alpha);
    }
}
