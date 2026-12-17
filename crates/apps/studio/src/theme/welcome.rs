//! Home's welcome surfaces (docs/apps/studio/home.md, "Home";
//! docs/apps/studio/design-standards.md, "Home"): the hero, the
//! recent levels' cards and the posters that stand in for a missing
//! picture, the start tiles and the section headings. The page lays them
//! out (`ui/workspace/get_started.rs`); every size here is in logical
//! points.
use std::cell::Cell;
use std::f32::consts::PI;

use dear_imgui_rs::{DrawFlags, TextureId, Ui};

use super::{
    ACCENT, BOLD_FONT, CAPTION_FONT, CONTROL_BORDER, CONTROL_BORDER_HOVER, CONTROL_R, Chevron, DIM, FAINT, Face,
    IMAGE, MEDIUM_FONT, PICTURE_TIP, Paint, Press, RULE, TEXT, black, caption_line, chevron_on, control_h, faded,
    card_nav_ring, container_r, fit, icon_size, ink, nav_ring, paint, paint_card_face, pill_r, press_box, rgb, white,
    wrap_lines,
};

/// Home's column: the work area less [`HOME_MARGIN`] each side, at most
/// [`HOME_MAX_W`], centred.
pub const HOME_MAX_W: f32 = 1400.0;
pub const HOME_MARGIN: f32 = 24.0;
/// The room between Home's blocks: the notices, the hero and each section;
/// [`HOME_GAP_TALL`] on a tall page ([`tallness`]).
pub const HOME_GAP: f32 = 28.0;
pub const HOME_GAP_TALL: f32 = 52.0;
/// The page heights over which Home goes from its least room to its most
/// ([`tallness`]): the gaps and the hero grow, so a tall window is not
/// left half empty.
pub const HOME_TALL: [f32; 2] = [720.0, 1000.0];

/// The hero's inset; [`HERO_PAD_NARROW`] under [`HERO_NARROW`] wide.
pub const HERO_PAD: f32 = 28.0;
pub const HERO_PAD_NARROW: f32 = 20.0;
/// Leave the Start row in view below a short page's open level.
pub const RETURN_COMPACT_H: f32 = 108.0;
const RETURN_COMPACT_PAD: f32 = 12.0;
pub const HERO_NARROW: f32 = 640.0;
/// The hero's least height: [`HERO_MIN_SHARE`] of its width, between
/// these; on a tall page up to [`HERO_MIN_SHARE_TALL`] and
/// [`HERO_MIN_H_TALL`]. Its words can make it taller.
pub const HERO_MIN_H: [f32; 2] = [196.0, 260.0];
pub const HERO_MIN_SHARE: f32 = 0.22;
pub const HERO_MIN_H_TALL: f32 = 340.0;
pub const HERO_MIN_SHARE_TALL: f32 = 0.26;
/// The hero's title: SemiBold at this size, at most two lines.
pub const HERO_TITLE_SIZE: f32 = 34.0;
/// The most the hero's words span, so a line stays readable.
pub const HERO_TEXT_MAX: f32 = 560.0;
/// The framed picture at the hero's right: from this hero width, a third
/// of it between these widths, at 16:10, and never taller than the
/// hero's least height leaves inside its inset.
pub const HERO_FRAME_FROM: f32 = 720.0;
pub const HERO_FRAME_W: [f32; 2] = [220.0, 400.0];
/// The rail in the poster's ink at the hero's left edge.
pub const HERO_RAIL: f32 = 3.0;
/// The scrim over the hero's picture: black at each corner (top left, top
/// right, bottom right, bottom left), dark where the words are.
pub const HERO_SCRIM: [f32; 4] = [0.92, 0.50, 0.66, 0.95];
/// The hero's backdrop picture: a step darker than as it is, and softened
/// across this many points ([`backdrop`]), so a small picture stretched
/// full bleed shows no pixels.
pub const HERO_BACKDROP: [f32; 4] = [0.66, 0.66, 0.66, 1.0];
pub const HERO_BLUR: f32 = 16.0;

/// A recent level card: its least width, the most to a row, the gap
/// between cards and the inset of its words. Its picture is 16:9.
pub const CARD_MIN_W: f32 = 184.0;
pub const CARD_MAX_COLUMNS: usize = 6;
/// The most rows of recent levels; the rest are in the level picker.
pub const CARD_MAX_ROWS: usize = 2;
pub const CARD_GAP: f32 = 12.0;
pub const CARD_PAD: f32 = 10.0;
/// A card's picture at rest; under the pointer it is drawn as it is.
pub const CARD_PICTURE_REST: [f32; 4] = [0.86, 0.86, 0.86, 1.0];
/// A poster's name: SemiBold at this size, at most two lines.
pub const POSTER_NAME_SIZE: f32 = 20.0;

/// A start tile: its least width, the most to a row, its inset, its icon
/// badge (side, corner) and the icon in it.
pub const TILE_MIN_W: f32 = 184.0;
pub const TILE_MAX_COLUMNS: usize = 7;
pub const TILE_PAD: f32 = 14.0;
pub const TILE_BADGE: f32 = 34.0;
pub const TILE_BADGE_R: f32 = 6.0;
pub const TILE_ICON: f32 = 18.0;

/// The letter spacing of an eyebrow and a section heading.
pub const TRACKING: f32 = 1.2;

/// A designed poster's tones: `lit` at its top, `deep` at its foot, and
/// `ink` for its ring, glyph, eyebrow and the hero's rail.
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
/// picture draws [`poster`] in this tone: Home's hero and cards and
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

/// The columns for `n` tiles when `fit` fit across: the rows as even as
/// they can be (six at four across are two rows of three, not four and
/// two).
pub fn balanced(n: usize, fit: usize) -> usize {
    let fit = fit.max(1);
    if n == 0 {
        return fit;
    }
    n.div_ceil(n.div_ceil(fit))
}

/// How many of `n` cards to show `cols` to a row: all of one row, else
/// whole rows only, at most `max_rows` of them, so no card sits alone.
pub fn whole_rows(n: usize, cols: usize, max_rows: usize) -> usize {
    let cols = cols.max(1);
    if n <= cols { n } else { cols * (n / cols).min(max_rows.max(1)) }
}

/// The width of each of `cols` columns `gap` apart across `width`.
pub fn column_w(width: f32, cols: usize, gap: f32) -> f32 {
    let cols = cols.max(1);
    ((width - gap * (cols - 1) as f32) / cols as f32).floor().max(1.0)
}

/// How tall Home's page of `height` points is, from 0 (at most
/// [`HOME_TALL`]'s first) to 1 (at least its second).
pub fn tallness(height: f32) -> f32 {
    ((height - HOME_TALL[0]) / (HOME_TALL[1] - HOME_TALL[0])).clamp(0.0, 1.0)
}

/// The room between Home's blocks on a page of [`tallness`] `tall`.
pub fn home_gap(tall: f32) -> f32 {
    lerp(HOME_GAP, HOME_GAP_TALL, tall).round()
}

fn lerp(from: f32, to: f32, t: f32) -> f32 {
    from + (to - from) * t.clamp(0.0, 1.0)
}

/// The backdrop's taps on the unit disc, the centre first: six on a ring
/// at half the radius, ten on its edge.
fn blur_taps() -> impl Iterator<Item = [f32; 2]> {
    let ring = |n: usize, r: f32, turn: f32| {
        (0..n).map(move |k| {
            let a = (k as f32 + turn) * 2.0 * PI / n as f32;
            [a.cos() * r, a.sin() * r]
        })
    };
    std::iter::once([0.0, 0.0]).chain(ring(6, 0.5, 0.0)).chain(ring(10, 1.0, 0.5))
}

/// The hero's backdrop over `a`..`b`: the picture of `size` pixels cropped
/// to cover it ([`cover`]), in [`HERO_BACKDROP`]'s tone and softened
/// across [`HERO_BLUR`] points: drawn once per tap ([`blur_taps`]), each
/// over the last at the share that leaves their average. The crop is
/// drawn in from the picture's edges by the blur and a texel, so no tap
/// reaches an edge texel a sampler would wrap or that a thumbnail pads.
fn backdrop(ui: &Ui, a: [f32; 2], b: [f32; 2], texture: TextureId, size: [u32; 2]) {
    let (w, h) = ((b[0] - a[0]).max(1.0), (b[1] - a[1]).max(1.0));
    let (pw, ph) = (size[0].max(1) as f32, size[1].max(1) as f32);
    let (uv0, uv1) = cover(size, [w, h]);
    // The crop in texels, and the blur's radius in them.
    let (cw, ch) = (((uv1[0] - uv0[0]) * pw).max(1.0), ((uv1[1] - uv0[1]) * ph).max(1.0));
    let r = (HERO_BLUR * cw / w).max(1.0);
    let keep = (1.0 - 2.0 * (r + 1.0) / cw).min(1.0 - 2.0 * (r + 1.0) / ch).clamp(0.5, 1.0);
    let mid = [(uv0[0] + uv1[0]) * 0.5, (uv0[1] + uv1[1]) * 0.5];
    let half = [(uv1[0] - uv0[0]) * 0.5 * keep, (uv1[1] - uv0[1]) * 0.5 * keep];
    for (i, [dx, dy]) in blur_taps().enumerate() {
        let (ox, oy) = (mid[0] + dx * r / pw, mid[1] + dy * r / ph);
        let mut tone = HERO_BACKDROP;
        tone[3] = 1.0 / (i + 1) as f32;
        ui.get_window_draw_list().add_image(
            texture,
            a,
            b,
            [ox - half[0], oy - half[1]],
            [ox + half[0], oy + half[1]],
            ink(tone),
        );
    }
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
    let (h, pad) = (18.0, 7.0);
    let w = ui.calc_text_size(text)[0] + 2.0 * pad;
    let a = [(corner[0] - w).round(), corner[1]];
    dl.add_rect(a, [corner[0], corner[1] + h], ink(PICTURE_TIP)).rounding(h * 0.5).filled(true).build();
    dl.add_text([a[0] + pad, a[1] + ((h - ui.text_line_height()) * 0.5).round()], ink(colour), text);
}

/// One status line under the hero's title: a glyph in its state's colour
/// (none for a plain line) and the words.
pub struct HeroLine<'a> {
    pub glyph: &'a str,
    pub tone: [f32; 4],
    pub text: &'a str,
}

/// A level keeps its own art. Cortana occupies the right side of an
/// otherwise empty banner, or sits beside the name in the heading.
#[derive(Clone, Copy)]
pub enum HeroArt {
    Level(TextureId, [u32; 2]),
    Portrait(TextureId),
    Poster,
}

const BRAND_H: f32 = 48.0;
const PORTRAIT_INK: [f32; 4] = rgb(155, 201, 248);

/// Hang the portrait from the top of the banner by the neck, leaning
/// toward the text. Keep its original leftward glance when inverted.
fn portrait_point([x, y]: [f32; 2], w: f32, h: f32, [u, v]: [f32; 2]) -> [f32; 2] {
    let side = (h * 1.22).min(w * 0.46);
    let (sin, cos) = 10.0_f32.to_radians().sin_cos();
    let (dx, dy) = (u - 0.56, 0.815 - v);
    [x + w * 0.78 + side * (dx * cos - dy * sin), y + side * (dx * sin + dy * cos)]
}

/// The wordmark and the kit's name share a line. Drop the description
/// first on a narrow page, keeping the name and portrait together.
pub fn masthead(ui: &Ui, picture: Option<(TextureId, [u32; 2])>, portrait: Option<TextureId>) -> HeroArt {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let art = match (picture, portrait) {
        (Some((texture, size)), _) => HeroArt::Level(texture, size),
        (_, Some(texture)) if w >= HERO_NARROW => HeroArt::Portrait(texture),
        _ => HeroArt::Poster,
    };
    let dl = paint();
    let mut left = x;
    if let Some(texture) = portrait.filter(|_| !matches!(art, HeroArt::Portrait(_))) {
        let a = [x, y - 6.0];
        let b = [x + 62.0, y + 56.0];
        ui.get_window_draw_list().add_image(texture, a, b, [0.0; 2], [1.0; 2], ink(IMAGE));
        let clear = ink(faded(super::CANVAS, 0.0));
        let base = ink(super::CANVAS);
        dl.add_gradient([x, y + 34.0], b, [clear, clear, base, base]);
        left += 66.0;
    }
    let mid = y + BRAND_H * 0.5;
    let end = super::wordmark(ui, [left, mid]);
    {
        let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
        let label = "HALO 2 EDITING KIT";
        if end + 32.0 + tracked_width(ui, label) <= x + w {
            let rule = end.round() + 15.5;
            dl.add_line([rule, mid - 9.0], [rule, mid + 9.0], ink(CONTROL_BORDER)).build();
            tracked(ui, &dl, [end + 32.0, (mid - ui.text_line_height() * 0.5 + 1.0).round()], ink(DIM), label);
        }
    }
    ui.dummy([w, BRAND_H]);
    art
}

/// The blue of the hologram gathers at the right. Keep the left dark
/// across the full height of the text and actions.
fn portrait_banner(ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2], texture: TextureId) {
    let (w, h) = (b[0] - a[0], b[1] - a[1]);
    let _clip = dl.clip(a, b);
    let dark = ink(rgb(12, 19, 32));
    let lit = ink(rgb(38, 65, 98));
    let deep = ink(rgb(14, 26, 44));
    dl.add_gradient(a, b, [deep, lit, deep, dark]);
    {
        let radius = w * 0.78;
        let centre = [a[0] + w * 1.05, b[1] + radius * 0.66];
        for (r, alpha) in [(radius, 0.20), (radius * 0.965, 0.09)] {
            dl.add_arc(centre, r, PI, 2.0 * PI, ink(faded(PORTRAIT_INK, alpha)), 1.0);
        }
    }
    let uv = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];
    let [p, q, r, s] = uv.map(|point| portrait_point(a, w, h, point));
    ui.get_window_draw_list().add_image_quad(texture, p, q, r, s, uv[0], uv[1], uv[2], uv[3], ink(faded(IMAGE, 0.92)));
    let (clear, shade) = (ink(black(0.0)), ink(black(0.32)));
    dl.add_gradient(a, [b[0], a[1] + 16.0], [shade, shade, clear, clear]);
}

/// What the hero shows.
pub struct HeroLook<'a> {
    pub art: HeroArt,
    pub poster: Poster,
    /// The poster's glyph, faint at its top right.
    pub glyph: &'a str,
    /// Tracked capitals over the title, in the poster's ink.
    pub eyebrow: &'a str,
    pub title: &'a str,
    /// At most two lines under the title (the level's own description).
    pub about: &'a str,
    pub lines: &'a [HeroLine<'a>],
    /// The page's [`tallness`]: a taller page, a taller hero.
    pub tall: f32,
    /// Just the open level and its return action on a short page.
    pub compact: bool,
}

/// Where the hero was drawn, and where its row of actions goes.
pub struct HeroRoom {
    at: [f32; 2],
    size: [f32; 2],
    pub actions: [f32; 2],
}

/// The hero at the cursor, the column's width: the picture full bleed
/// under a scrim (else the poster), the rail, the words, and the room for
/// the caller's actions under them ([`HeroRoom::actions`]). The caller
/// draws its buttons there, then [`hero_end`].
pub fn hero(ui: &Ui, look: &HeroLook<'_>) -> HeroRoom {
    let [x, y] = ui.cursor_screen_pos();
    let w = ui.content_region_avail()[0].max(1.0);
    let pad = if look.compact { RETURN_COMPACT_PAD } else if w < HERO_NARROW { HERO_PAD_NARROW } else { HERO_PAD };
    let share = lerp(HERO_MIN_SHARE, HERO_MIN_SHARE_TALL, look.tall);
    let least = if look.compact {
        RETURN_COMPACT_H
    } else {
        (w * share).clamp(HERO_MIN_H[0], lerp(HERO_MIN_H[1], HERO_MIN_H_TALL, look.tall)).round()
    };
    let frame = if let HeroArt::Level(texture, size) = look.art && w >= HERO_FRAME_FROM {
        let fw = (w * 0.34).clamp(HERO_FRAME_W[0], HERO_FRAME_W[1]).min((least - 2.0 * pad) * 1.6).round();
        Some((texture, size, fw, (fw * 10.0 / 16.0).round()))
    } else {
        None
    };
    let portrait = matches!(look.art, HeroArt::Portrait(_));
    let accent = if portrait { PORTRAIT_INK } else { look.poster.ink };
    let reserve = if portrait { w * 0.44 } else { frame.map_or(0.0, |f| f.2 + pad) };
    let text_w = (w - 2.0 * pad - reserve).clamp(1.0, HERO_TEXT_MAX);
    let cap = caption_line(ui);
    let line = ui.text_line_height();
    let (titles, title_line) = {
        let _font = ui.push_font_with_size(BOLD_FONT.with(Cell::get), HERO_TITLE_SIZE);
        (at_most(ui, wrap_lines(ui, look.title, text_w), 2, text_w), ui.text_line_height())
    };
    let about = if look.about.is_empty() { Vec::new() } else { at_most(ui, wrap_lines(ui, look.about, text_w), 2, text_w) };
    let glyph_w = |g: &str| if g.is_empty() { 0.0 } else { ui.calc_text_size(g)[0] + 6.0 };
    let status: Vec<(&HeroLine<'_>, Vec<String>)> =
        look.lines.iter().map(|l| (l, wrap_lines(ui, l.text, (text_w - glyph_w(l.glyph)).max(1.0)))).collect();
    let status_h = status.iter().map(|(_, ls)| ls.len() as f32 * line).sum::<f32>() + 3.0 * status.len().saturating_sub(1) as f32;
    let mut text_h = cap + 8.0 + titles.len() as f32 * title_line;
    if !about.is_empty() {
        text_h += 6.0 + about.len() as f32 * line;
    }
    if !status.is_empty() {
        text_h += 12.0 + status_h;
    }
    let action_gap = if look.compact { 8.0 } else { 20.0 };
    text_h += action_gap + control_h();
    let h = (text_h + 2.0 * pad).max(least).max(frame.map_or(0.0, |f| f.3 + 2.0 * pad)).round();
    let (a, b) = ([x, y], [x + w, y + h]);
    let dl = paint();
    {
        match look.art {
            HeroArt::Level(texture, size) => {
                let _clip = dl.clip(a, b);
                backdrop(ui, a, b, texture, size);
                dl.add_gradient(a, b, HERO_SCRIM.map(|alpha| ink(black(alpha))));
            }
            HeroArt::Portrait(texture) => portrait_banner(ui, &dl, a, b, texture),
            HeroArt::Poster => {
                poster(ui, &dl, a, b, look.poster, look.glyph, 0.0);
                // Narrow banners wrap the copy across the ring. Leave
                // the glyph visible but keep the horizon behind the text dark.
                let deep = ink(look.poster.deep);
                let tint = ink(faded(look.poster.deep, 0.55));
                let split = x + w * 0.58;
                dl.add_rect(a, [split, b[1]], deep).filled(true).build();
                dl.add_gradient([split, y], b, [deep, tint, tint, deep]);
            }
        }
        dl.add_rect(a, [x + HERO_RAIL, b[1]], ink(accent)).filled(true).build();
        // The gradients and portrait quad have no corner flags. Cover only
        // the outside of each corner with the surrounding page colour.
        let r = container_r(0.0).min(w * 0.5).min(h * 0.5);
        if r > 0.0 {
            let _clip = dl.clip(a, b);
            let (left, right, top, bottom) = (x + r, b[0] - r, y + r, b[1] - r);
            let centres = [[right, bottom], [left, bottom], [left, top], [right, top]];
            for (i, centre) in centres.into_iter().enumerate() {
                let from = i as f32 * PI * 0.5;
                dl.add_arc(centre, 1.5 * r, from, from + PI * 0.5, ink(super::CANVAS), r);
            }
        }
    }
    if let Some((texture, size, fw, fh)) = frame {
        let at = [x + w - pad - fw, (y + (h - fh) * 0.5).round()];
        let end = [at[0] + fw, at[1] + fh];
        let radius = container_r(CONTROL_R);
        dl.add_rect([at[0] + 2.0, at[1] + 6.0], [end[0] + 2.0, end[1] + 6.0], ink(black(0.45)))
            .rounding(radius)
            .filled(true)
            .build();
        let (uv0, uv1) = cover(size, [fw, fh]);
        ui.get_window_draw_list().add_image_rounded(texture, at, end, uv0, uv1, ink(IMAGE), radius, DrawFlags::ROUND_ALL);
        dl.add_rect([at[0] + 0.5, at[1] + 0.5], [end[0] - 0.5, end[1] - 0.5], ink(white(0.18))).rounding(radius).build();
    }
    let tx = x + pad;
    let mut ty = (y + (h - text_h) * 0.5).round();
    {
        let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
        tracked(ui, &dl, [tx, ty], ink(accent), &look.eyebrow.to_uppercase());
    }
    ty += cap + 8.0;
    {
        let _font = ui.push_font_with_size(BOLD_FONT.with(Cell::get), HERO_TITLE_SIZE);
        for t in &titles {
            dl.add_text([tx, ty + 1.0], ink(black(0.4)), t);
            dl.add_text([tx, ty], ink(TEXT), t);
            ty += title_line;
        }
    }
    if !about.is_empty() {
        ty += 6.0;
        for l in &about {
            dl.add_text([tx, ty], ink(DIM), l);
            ty += line;
        }
    }
    if !status.is_empty() {
        ty += 12.0;
        for (i, (l, lines)) in status.iter().enumerate() {
            if i > 0 {
                ty += 3.0;
            }
            if !l.glyph.is_empty() {
                dl.add_text([tx, ty], ink(l.tone), l.glyph);
            }
            let lx = tx + glyph_w(l.glyph);
            let colour = if l.glyph.is_empty() { l.tone } else { TEXT };
            for t in lines {
                dl.add_text([lx, ty], ink(colour), t);
                ty += line;
            }
        }
    }
    ty += action_gap;
    HeroRoom { at: a, size: [w, h], actions: [tx, ty] }
}

/// Claim the hero's room once its actions are drawn, so what follows
/// starts under it.
pub fn hero_end(ui: &Ui, room: &HeroRoom) {
    ui.set_cursor_screen_pos(room.at);
    ui.dummy(room.size);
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
    card_picture_h(w) + CARD_PAD + title + 3.0 + caption_line(ui) + CARD_PAD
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
    let round = (container_r(0.0) - 1.0).max(0.0);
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
    let left = x + CARD_PAD;
    let room = (w - 2.0 * CARD_PAD).max(1.0);
    let top = b[1] + CARD_PAD;
    let title_h = {
        let _medium = MEDIUM_FONT.with(Cell::get).map(|f| ui.push_font(f));
        dl.add_text([left, top], ink(TEXT), fit(ui, card.title, room));
        ui.text_line_height()
    };
    {
        let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
        dl.add_text([left, top + title_h + 3.0], ink(DIM), fit(ui, card.line, room));
    }
    let border = if hovered { CONTROL_BORDER_HOVER } else { CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(border)).rounding(container_r(0.0)).build();
    card_nav_ring(ui);
    clicked
}

/// What a start tile shows: its icon in its tint on a badge, its title and
/// what it opens.
pub struct TileLook<'a> {
    pub glyph: &'a str,
    pub tint: [f32; 4],
    pub title: &'a str,
    pub about: &'a str,
}

/// A tile's height at width `w` for `about`: its badge row, then its words.
pub fn tile_h(ui: &Ui, w: f32, about: &str) -> f32 {
    let lines = {
        let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
        wrap_lines(ui, about, (w - 2.0 * TILE_PAD).max(1.0)).len()
    };
    (TILE_PAD + TILE_BADGE + 10.0 + lines as f32 * caption_line(ui) + TILE_PAD).round()
}

/// A start tile at the cursor, `size` big: a card with
/// its icon badge and title, a chevron, and what
/// it opens under them. `label` is its ID. Whether it was clicked.
pub fn start_tile(ui: &Ui, label: &str, size: [f32; 2], tile: &TileLook<'_>) -> bool {
    let [w, h] = size;
    let (clicked, hovered, held) = press_box(ui, label, size);
    let [x, y] = ui.item_rect_min();
    let dl = paint();
    paint_card_face(&dl, [x, y], [x + w, y + h], Face::Well, Press { selected: false, hovered, held });
    let (bx, by) = (x + TILE_PAD, y + TILE_PAD);
    let badge_radius = pill_r(TILE_BADGE_R, TILE_BADGE);
    dl.add_rect([bx, by], [bx + TILE_BADGE, by + TILE_BADGE], ink(faded(tile.tint, 0.16)))
        .rounding(badge_radius)
        .filled(true)
        .build();
    dl.add_rect([bx + 0.5, by + 0.5], [bx + TILE_BADGE - 0.5, by + TILE_BADGE - 0.5], ink(faded(tile.tint, 0.35)))
        .rounding(badge_radius)
        .build();
    {
        let _icon = icon_size(ui, TILE_ICON);
        let [gw, gh] = ui.calc_text_size(tile.glyph);
        let at = [(bx + (TILE_BADGE - gw) * 0.5).round(), (by + (TILE_BADGE - gh) * 0.5).round()];
        dl.add_text(at, ink(tile.tint), tile.glyph);
    }
    let chevron_room = 18.0;
    let title_x = bx + TILE_BADGE + 12.0;
    {
        let _medium = MEDIUM_FONT.with(Cell::get).map(|f| ui.push_font(f));
        let room = (x + w - TILE_PAD - chevron_room - title_x).max(1.0);
        let ty = (by + (TILE_BADGE - ui.text_line_height()) * 0.5).round();
        dl.add_text([title_x, ty], ink(TEXT), fit(ui, tile.title, room));
    }
    chevron_on(&dl, [x + w - TILE_PAD - 4.0, by + TILE_BADGE * 0.5], Chevron::Right, 8.0, if hovered { TEXT } else { FAINT });
    {
        let _caption = CAPTION_FONT.with(Cell::get).map(|f| ui.push_font(f));
        let line = ui.text_line_height();
        let mut ty = by + TILE_BADGE + 10.0;
        // A tile is sized to its words ([`tile_h`], rounded to a point);
        // one given less room ends its last line with an ellipsis rather
        // than spill past its foot.
        let room = (w - 2.0 * TILE_PAD).max(1.0);
        let fits = (((y + h - TILE_PAD - ty) / line + 0.1).floor().max(1.0)) as usize;
        for l in at_most(ui, wrap_lines(ui, tile.about, room), fits, room) {
            dl.add_text([bx, ty], ink(DIM), &l);
            ty += line;
        }
    }
    let border = if hovered || held { CONTROL_BORDER_HOVER } else { CONTROL_BORDER };
    dl.add_rect([x + 0.5, y + 0.5], [x + w - 0.5, y + h - 0.5], ink(border)).rounding(container_r(0.0)).build();
    card_nav_ring(ui);
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_hangs_from_the_top_clear_of_the_words() {
        for w in [HERO_NARROW, 720.0, 900.0, HOME_MAX_W] {
            for h in [196.0, 260.0, 340.0, 520.0] {
                let at = |uv| portrait_point([0.0; 2], w, h, uv);
                let text_end = HERO_PAD + (w * 0.56 - 2.0 * HERO_PAD).min(HERO_TEXT_MAX);
                assert!(at([1.0, 0.91])[1] < 0.0);
                for uv in [[0.29, 0.38], [0.53, 0.12], [0.75, 0.62], [0.44, 0.68]] {
                    let [x, y] = at(uv);
                    assert!(x > text_end && x < w && y > 0.0 && y < h);
                }
            }
        }
    }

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
    fn recent_levels_show_whole_rows_only() {
        // Six at five across: one row of five, not five and one.
        assert_eq!(whole_rows(6, 5, CARD_MAX_ROWS), 5);
        assert_eq!(whole_rows(6, 6, CARD_MAX_ROWS), 6);
        assert_eq!(whole_rows(6, 4, CARD_MAX_ROWS), 4);
        assert_eq!(whole_rows(6, 3, CARD_MAX_ROWS), 6);
        assert_eq!(whole_rows(7, 2, CARD_MAX_ROWS), 4);
        // Fewer than a row show as they are.
        assert_eq!(whole_rows(2, 5, CARD_MAX_ROWS), 2);
        assert_eq!(whole_rows(0, 5, CARD_MAX_ROWS), 0);
        assert_eq!(whole_rows(3, 0, CARD_MAX_ROWS), 2);
    }

    #[test]
    fn a_tall_page_spreads_out() {
        assert_eq!(tallness(640.0), 0.0);
        assert_eq!(tallness(HOME_TALL[0]), 0.0);
        assert_eq!(tallness(1200.0), 1.0);
        assert_eq!(home_gap(0.0), HOME_GAP);
        assert_eq!(home_gap(1.0), HOME_GAP_TALL);
        // The backdrop's taps: its centre first, all within the radius.
        let taps: Vec<_> = blur_taps().collect();
        assert_eq!((taps.len(), taps[0]), (17, [0.0, 0.0]));
        assert!(taps.iter().all(|[x, y]| x * x + y * y <= 1.0 + 1e-5));
    }

    #[test]
    fn tiles_balance_their_rows() {
        assert_eq!(balanced(6, 4), 3);
        assert_eq!(balanced(7, 4), 4);
        assert_eq!(balanced(7, 3), 3);
        assert_eq!(balanced(5, 4), 3);
        assert_eq!(balanced(3, 4), 3);
        assert_eq!(balanced(0, 4), 4);
        assert_eq!(balanced(4, 0), 1);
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
