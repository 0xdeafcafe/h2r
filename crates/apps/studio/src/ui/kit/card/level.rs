//! The level picker's card with a picture or a level poster.

use dear_imgui_rs::{DrawFlags, TextureId, Ui};

use super::poster;
use crate::theme::{self, Face, Press};
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{finish, touch};

/// The place for a level's picture, name and mode.
pub(crate) struct MapCardLook<'a> {
    pub picture: Option<(TextureId, [f32; 2], [f32; 2])>,
    /// A level with no picture has a poster. A source has only a glyph.
    pub poster: Option<poster::Poster>,
    pub glyph: (&'a str, [f32; 4]),
    pub title: &'a str,
    pub line: &'a str,
    pub current: bool,
}

fn height(ui: &Ui) -> f32 {
    let body = ui.text_line_height();
    let _font = crate::ui::kit::words::push_caption(ui);
    size::LEVEL_PICTURE + 2.0 * space::word() + body + space::FIELD + ui.text_line_height()
}

/// A level card with the exact label the picker uses to identify it.
pub(crate) fn map_card(ui: &Ui, label: &str, card: &MapCardLook<'_>) -> bool {
    let w = size::LEVEL_CARD;
    let h = height(ui);
    let name = if card.title.is_empty() { "Level" } else { card.title };
    let tip = Tip::new(name, "Opens it").note(card.line).key(Bound::Focused("Return")).taken(card.current);
    let on = touch(ui, label, [w, h], &tip);
    if on.id == 0 {
        return false;
    }
    let [x, y] = on.min;
    let dl = theme::paint();
    let press = Press { selected: card.current, hovered: on.hovered, held: on.held };
    crate::ui::kit::touch::paint_card_face(&dl, on.min, on.max, Face::Well, press);
    let (a, b) = ([x + space::FIELD, y + space::FIELD], [on.max[0] - space::FIELD, y + size::LEVEL_PICTURE]);
    // The picture can arrive while the card is on screen. Keep the same
    // rectangle and fade it in over the poster or glyph.
    let alpha = crate::ui::kit::card::picture::preview_alpha(ui, theme::motion::salted(on.id, 4), card.picture.is_some());
    if card.picture.is_none() || alpha < 1.0 {
        match card.poster {
            Some(poster) => poster::poster(ui, &dl, a, b, poster, card.glyph.0, theme::CONTAINER_R),
            None => crate::ui::kit::card::picture::preview_skeleton(ui, &dl, a, b, card.glyph, false),
        }
    }
    if let Some((texture, uv0, uv1)) = card.picture {
        let tint = theme::faded(theme::IMAGE, alpha);
        let dl = ui.get_window_draw_list();
        if theme::CONTAINER_R > 0.0 {
            dl.add_image_rounded(texture, a, b, uv0, uv1, tint, theme::CONTAINER_R, DrawFlags::ROUND_ALL);
        } else {
            dl.add_image(texture, a, b, uv0, uv1, tint);
        }
    }
    let left = x + space::LEVEL_CARD_INSET;
    let room = w - 2.0 * space::LEVEL_CARD_INSET;
    let top = y + size::LEVEL_PICTURE + space::word();
    dl.add_text([left, top], theme::ink(t::TEXT), crate::ui::kit::words::fit(ui, card.title, room));
    crate::ui::kit::words::caption_text(
        ui,
        &dl,
        [left, top + ui.text_line_height() + space::FIELD],
        theme::ink(theme::on_select(card.current, t::DIM)),
        &crate::ui::kit::words::fit_caption(ui, card.line, room),
    );
    crate::ui::kit::focus::card_nav_ring(ui);
    finish(ui, &dl, on.min, on.max, false, false);
    on.clicked
}
