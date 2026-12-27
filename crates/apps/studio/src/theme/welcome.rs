//! The level cards of the Games page, the posters that stand in for a
//! missing picture and the section headings
//! (docs/apps/studio/design-standards.md). Every size is in logical points.
use std::cell::Cell;
use std::f32::consts::PI;

use dear_imgui_rs::{DrawFlags, TextureId, Ui};

use super::{
    ACCENT, BOLD_FONT, CAPTION_FONT, CONTAINER_R, CONTROL_BORDER, CONTROL_BORDER_HOVER, DIM, FAINT, Face,
    IMAGE, MEDIUM_FONT, PICTURE_TIP, Paint, Press, RULE, TEXT, black, caption_line, faded,
    card_nav_ring, fit, icon_size, ink, nav_ring, paint, paint_card_face, press_box, rgb, white,
    wrap_lines, BADGE_PAD, EDGE, TIGHT, WINDOW_PADDING,
};

/// A level card: its least width, the most to a row, the gap
/// between cards and the inset of its words. Its picture is 16:9.
pub const CARD_MIN_W: f32 = 184.0;
pub const CARD_MAX_COLUMNS: usize = 6;
pub const CARD_GAP: f32 = EDGE;
pub const CARD_PAD: [f32; 2] = WINDOW_PADDING;
/// A card's picture at rest; under the pointer it is drawn as it is.
pub const CARD_PICTURE_REST: [f32; 4] = [0.86, 0.86, 0.86, 1.0];
/// A poster's name: SemiBold at this size, at most two lines.
pub const POSTER_NAME_SIZE: f32 = 20.0;

/// The letter spacing of an eyebrow and a section heading.
pub const TRACKING: f32 = 1.2;

/// A designed poster's tones: `lit` at its top, `deep` at its foot, and
/// `ink` for its ring, glyph and eyebrow.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Poster {
    pub lit: [f32; 4],
    pub deep: [f32; 4],
    pub ink: [f32; 4],
}

/// One tone a game and mode: cool for a campaign, warm for multiplayer,
/// each game its own hue; slate for anything else.
pub const POSTER_H2_CAMPAIGN: Poster = Poster { lit: rgb(48, 80, 124), deep: rgb(15, 22, 35), ink: ACCENT };
pub const POSTER_H2_MULTIPLAYER: Poster =
    Poster { lit: rgb(120, 86, 46), deep: rgb(34, 24, 15), ink: rgb(228, 191, 153) };
pub const POSTER_H1_CAMPAIGN: Poster = Poster { lit: rgb(40, 94, 84), deep: rgb(13, 30, 28), ink: rgb(130, 208, 199) };
pub const POSTER_H1_MULTIPLAYER: Poster =
    Poster { lit: rgb(88, 94, 50), deep: rgb(26, 28, 15), ink: rgb(206, 210, 146) };
pub const POSTER_H3_CAMPAIGN: Poster = Poster { lit: rgb(78, 62, 122), deep: rgb(23, 19, 38), ink: rgb(195, 173, 235) };
pub const POSTER_H3_MULTIPLAYER: Poster =
    Poster { lit: rgb(116, 58, 78), deep: rgb(34, 17, 24), ink: rgb(236, 170, 188) };
pub const POSTER_OTHER: Poster = Poster { lit: rgb(60, 66, 76), deep: rgb(21, 23, 28), ink: DIM };

/// The tone of a level's poster: its game (`halo1`, `halo2`, `halo3`: the
/// level catalog's tab keys) and mode; [`POSTER_OTHER`] for a shared map,
/// a package or any other game. Every surface that shows a level with no
/// picture draws [`poster`] in this tone: the Games page and
/// the Open level picker's cards (`theme::map_card`).
#[cfg(feature = "native")]
pub fn poster_of(game: &str, mode: level_sources::Mode) -> Poster {
    use level_sources::Mode;
    match (game, mode) {
        (_, Mode::Shared) => POSTER_OTHER,
        ("halo2", Mode::Campaign) => POSTER_H2_CAMPAIGN,
        ("halo2", Mode::Multiplayer) => POSTER_H2_MULTIPLAYER,
        ("halo1", Mode::Campaign) => POSTER_H1_CAMPAIGN,
        ("halo1", Mode::Multiplayer) => POSTER_H1_MULTIPLAYER,
        ("halo3", Mode::Campaign) => POSTER_H3_CAMPAIGN,
        ("halo3", Mode::Multiplayer) => POSTER_H3_MULTIPLAYER,
        _ => POSTER_OTHER,
    }
}

/// The UVs that crop a picture of `size` pixels to fill a box of `room`
/// points: centred, cut on its long side, never stretched.
pub fn cover(size: [u32; 2], room: [f32; 2]) -> ([f32; 2], [f32; 2]) {
    let want = room[0].max(1.0) / room[1].max(1.0);
    let have = size[0].max(1) as f32 / size[1].max(1) as f32;
    if have > want {
        let keep = want / have;
        ([(1.0 - keep) * 0.5, 0.0], [(1.0 + keep) * 0.5, 1.0])
    } else {
        let keep = have / want;
        ([0.0, (1.0 - keep) * 0.5], [1.0, (1.0 + keep) * 0.5])
    }
}

/// How many columns at least `min` wide and `gap` apart fit `width`: one
/// at least, `max` at most.
pub fn columns(width: f32, min: f32, gap: f32, max: usize) -> usize {
    (((width + gap) / (min + gap)).floor().max(0.0) as usize).clamp(1, max.max(1))
}

/// The width of each of `cols` columns `gap` apart across `width`.
pub fn column_w(width: f32, cols: usize, gap: f32) -> f32 {
    let cols = cols.max(1);
    ((width - gap * (cols - 1) as f32) / cols as f32).floor().max(1.0)
}

/// `lines` kept to `max`: the last kept line takes the rest, cut to
/// `width` in the current font.
fn at_most(ui: &Ui, mut lines: Vec<String>, max: usize, width: f32) -> Vec<String> {
    if lines.len() > max && max > 0 {
        let rest = lines.split_off(max - 1).join(" ");
        lines.push(fit(ui, &rest, width));
    }
    lines
}

/// `text`'s width in the current font with [`TRACKING`] between letters.
fn tracked_width(ui: &Ui, text: &str) -> f32 {
    let gaps = text.chars().count().saturating_sub(1) as f32;
    text.chars().map(|c| ui.calc_text_size(c.encode_utf8(&mut [0; 4]))[0]).sum::<f32>() + gaps * TRACKING
}

/// `text` in the current font with [`TRACKING`] between letters.
fn tracked(ui: &Ui, dl: &Paint, at: [f32; 2], colour: [f32; 4], text: &str) {
    let mut x = at[0];
    for c in text.chars() {
        let s = c.encode_utf8(&mut [0; 4]).to_owned();
        dl.add_text([x.round(), at[1]], colour, &s);
        x += ui.calc_text_size(&s)[0] + TRACKING;
    }
}

/// A section heading: its words in tracked faint capitals, then a hairline
/// to the column's right edge, or to `link` at its end: a caption command
/// in the accent, underlined under the pointer. `link` is its whole label
/// (`More levels…###id`). Whether the link was clicked.
pub fn heading(ui: &Ui, text: &str, link: Option<&str>) -> bool {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let line = caption_line(ui);
    let upper = text.to_uppercase();
    let dl = paint();
    let shown = link.map(|label| label.split("##").next().unwrap_or(label));
    // The target is as wide as its words in the body font, as the layout
    // check measures them; they are drawn in the caption font at its right.
    let hit_w = shown.map_or(0.0, |s| ui.calc_text_size(s)[0]);
    let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    tracked(ui, &dl, [x, y], ink(FAINT), &upper);
    let text_w = tracked_width(ui, &upper);
    let mut end = x + w;
    let mut clicked = false;
    if let (Some(label), Some(shown)) = (link, shown) {
        let link_w = ui.calc_text_size(shown)[0];
        let hit_w = hit_w.max(link_w);
        end = x + w - hit_w - 12.0;
        ui.set_cursor_screen_pos([x + w - hit_w, y]);
        let (pressed, hovered, _) = press_box(ui, label, [hit_w, line]);
        clicked = pressed;
        let at = [x + w - link_w, y];
        dl.add_text(at, ink(if hovered { TEXT } else { ACCENT }), shown);
        if hovered {
            dl.add_line([at[0], y + line - 0.5], [at[0] + link_w, y + line - 0.5], ink(TEXT)).build();
        }
        nav_ring(ui);
    }
    let from = x + text_w + 12.0;
    if from < end {
        let mid = (y + line * 0.5).round() + 0.5;
        dl.add_line([from, mid], [end, mid], ink(RULE)).build();
    }
    ui.set_cursor_screen_pos([x, y]);
    ui.dummy([w, line + 4.0]);
    clicked
}

/// A designed poster over `a`..`b`, the one placeholder for a level with no
/// picture wherever a level is shown ([`poster_of`] gives its tone): its
/// tone's wash from lit at the top to deep at the foot, a sheen at the top
/// left, a ring's arc on the horizon and `glyph` faint at the top right.
/// `round_top` rounds the picture at the top of a card. The hero clips
/// the complete composition after painting the scrim and rail.
pub(crate) fn poster(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], p: Poster, glyph: &str, round_top: f32) {
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    if round_top > 0.0 {
        dl.add_rect(a, [b[0], a[1] + round_top * 2.0], ink(p.lit)).rounding(round_top).filled(true).build();
    }
    let top = [a[0], a[1] + round_top];
    dl.add_gradient(top, b, [ink(p.lit), ink(p.lit), ink(p.deep), ink(p.deep)]);
    dl.add_gradient(top, b, [ink(white(0.08)), ink(white(0.0)), ink(white(0.0)), ink(white(0.0))]);
    let _clip = dl.clip(a, b);
    // The ring: a wide arc rising from below the foot, as a horizon.
    let r = w.max(h) * 0.9;
    let centre = [b[0] - w * 0.1, b[1] + r * 0.55];
    dl.add_arc(centre, r, PI, 2.0 * PI, ink(faded(p.ink, 0.30)), 2.0);
    dl.add_arc(centre, r * 0.94, PI, 2.0 * PI, ink(faded(p.ink, 0.12)), 1.0);
    if !glyph.is_empty() {
        let size = (h * 0.42).clamp(24.0, 120.0).round();
        let _icon = icon_size(ui, size);
        let gw = ui.calc_text_size(glyph)[0];
        let inset = (h * 0.1).clamp(8.0, 24.0);
        dl.add_text([(b[0] - inset - gw).round(), (a[1] + inset).round()], ink(faded(p.ink, 0.26)), glyph);
    }
}

/// A poster's name, large, at its foot's left.
fn poster_name(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], name: &str) {
    let _font = ui.push_font_with_size(BOLD_FONT.with(Cell::get), POSTER_NAME_SIZE);
    let pad = 12.0;
    let room = (b[0] - a[0] - 2.0 * pad).max(1.0);
    let lines = at_most(ui, wrap_lines(ui, name, room), 2, room);
    let line = ui.text_line_height();
    let mut y = (b[1] - pad - lines.len() as f32 * line).round();
    for l in &lines {
        dl.add_text([a[0] + pad, y + 1.0], ink(black(0.45)), l);
        dl.add_text([a[0] + pad, y], ink(white(0.96)), l);
        y += line;
    }
}

/// A caption pill whose top right is `corner`: a near-black wash over a
/// picture, its words in `colour`.
fn pill(ui: &Ui, dl: &Paint, corner: [f32; 2], colour: [f32; 4], text: &str) {
    let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
    let (h, pad) = (18.0, BADGE_PAD);
    let w = ui.calc_text_size(text)[0] + 2.0 * pad;
    let a = [(corner[0] - w).round(), corner[1]];
    dl.add_rect(a, [corner[0], corner[1] + h], ink(PICTURE_TIP)).rounding(h * 0.5).filled(true).build();
    dl.add_text([a[0] + pad, a[1] + ((h - ui.text_line_height()) * 0.5).round()], ink(colour), text);
}

/// What a recent level's card shows.
pub struct CardLook<'a> {
    /// Its picture and its size in pixels; None draws its poster.
    pub picture: Option<(TextureId, [u32; 2])>,
    pub poster: Poster,
    /// Optional lettering over the illustration, independent of the caption.
    pub poster_title: Option<&'a str>,
    /// The level kind's glyph, faint on the poster.
    pub glyph: &'a str,
    pub title: &'a str,
    pub line: &'a str,
    /// A caption pill at the picture's top right ("2 h ago"); empty for none.
    pub badge: &'a str,
}

/// A card's picture height at width `w` (16:9).
pub fn card_picture_h(w: f32) -> f32 {
    (w * 9.0 / 16.0).round()
}

/// A card's height at width `w`: its picture, its title and its line.
pub fn card_h(ui: &Ui, w: f32) -> f32 {
    let title = {
        let _medium = MEDIUM_FONT.with(Cell::get).map(|f| ui.push_font(f));
        ui.text_line_height()
    };
    1.0 + card_picture_h(w) + 2.0 * CARD_PAD[1] + title + TIGHT + caption_line(ui) + 1.0
}

/// A recent level's card at the cursor, `w` wide: its picture or poster on
/// top, its name and line under it. `label` is its ID (and what the probe
/// reads). Whether it was clicked.
pub fn level_card(ui: &Ui, label: &str, w: f32, card: &CardLook<'_>) -> bool {
    let h = card_h(ui, w);
    let (clicked, hovered, held) = press_box(ui, label, [w, h]);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_card_face(&dl, [x, y], [x + w, y + h], Face::Well, Press { selected: false, hovered, held });
    let (a, b) = ([x + 1.0, y + 1.0], [x + w - 1.0, y + 1.0 + card_picture_h(w)]);
    let round = (CONTAINER_R - 1.0).max(0.0);
    match card.picture {
        Some((texture, size)) => {
            let (uv0, uv1) = cover(size, [b[0] - a[0], b[1] - a[1]]);
            let tint = if hovered { IMAGE } else { CARD_PICTURE_REST };
            ui.get_window_draw_list().add_image_rounded(texture, a, b, uv0, uv1, ink(tint), round, DrawFlags::ROUND_TOP);
        }
        None => {
            poster(ui, &dl, a, b, card.poster, card.glyph, round);
            if let Some(title) = card.poster_title {
                poster_name(ui, &dl, a, b, title);
            }
        }
    }
    dl.add_line([a[0], b[1] + 0.5], [b[0], b[1] + 0.5], ink(black(0.35))).build();
    if !card.badge.is_empty() {
        pill(ui, &dl, [b[0] - 8.0, a[1] + 8.0], TEXT, card.badge);
    }
    let left = x + CARD_PAD[0];
    let room = (w - 2.0 * CARD_PAD[0]).max(1.0);
    let top = b[1] + CARD_PAD[1];
    let title_h = {
        let _medium = MEDIUM_FONT.with(Cell::get).map(|f| ui.push_font(f));
        dl.add_text([left, top], ink(TEXT), fit(ui, card.title, room));
        ui.text_line_height()
    };
    {
        let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
        dl.add_text([left, top + title_h + TIGHT], ink(DIM), fit(ui, card.line, room));
    }
    let border = if hovered { CONTROL_BORDER_HOVER } else { CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(border)).rounding(CONTAINER_R).build();
    card_nav_ring(ui);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_crops_the_long_side_and_never_stretches() {
        // A square picture in a 2:1 box keeps its middle half of rows.
        assert_eq!(cover([100, 100], [200.0, 100.0]), ([0.0, 0.25], [1.0, 0.75]));
        // A 2:1 picture in a square box keeps its middle half of columns.
        assert_eq!(cover([200, 100], [100.0, 100.0]), ([0.25, 0.0], [0.75, 1.0]));
        // The same shape keeps it all; a zero size is a square.
        assert_eq!(cover([160, 90], [320.0, 180.0]), ([0.0, 0.0], [1.0, 1.0]));
        assert_eq!(cover([0, 0], [10.0, 10.0]), ([0.0, 0.0], [1.0, 1.0]));
    }

    #[test]
    fn columns_fit_the_width_between_one_and_the_most() {
        assert_eq!(columns(852.0, CARD_MIN_W, CARD_GAP, CARD_MAX_COLUMNS), 4);
        assert_eq!(columns(1112.0, CARD_MIN_W, CARD_GAP, CARD_MAX_COLUMNS), 5);
        assert_eq!(columns(4000.0, CARD_MIN_W, CARD_GAP, CARD_MAX_COLUMNS), CARD_MAX_COLUMNS);
        assert_eq!(columns(40.0, CARD_MIN_W, CARD_GAP, CARD_MAX_COLUMNS), 1);
        assert_eq!(column_w(852.0, 4, 12.0), 204.0);
        assert_eq!(column_w(100.0, 0, 12.0), 100.0);
    }

    #[test]
    fn every_poster_keeps_its_name_readable() {
        // White text on the poster's lit top and deep foot keeps 4.5:1.
        let lum = |c: [f32; 4]| {
            let ch = |v: f32| if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * ch(c[0]) + 0.7152 * ch(c[1]) + 0.0722 * ch(c[2])
        };
        for p in [
            POSTER_H2_CAMPAIGN,
            POSTER_H2_MULTIPLAYER,
            POSTER_H1_CAMPAIGN,
            POSTER_H1_MULTIPLAYER,
            POSTER_H3_CAMPAIGN,
            POSTER_H3_MULTIPLAYER,
            POSTER_OTHER,
        ] {
            for c in [p.lit, p.deep] {
                assert!((1.05 / (lum(c) + 0.05)) >= 4.5, "{p:?}");
            }
        }
    }
}
