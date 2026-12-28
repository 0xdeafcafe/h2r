//! The stand-in picture shared by Studio's level cards.
use std::f32::consts::PI;

use dear_imgui_rs::Ui;

use crate::theme::{self, ACCENT, DIM, Paint, ink, rgb, white};
use crate::ui::kit::icon::font_size;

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
/// the Open level picker's cards (`crate::ui::kit::card::level::map_card`).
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
    let ring = theme::look_colour(p.ink);
    dl.add_arc(centre, r, PI, 2.0 * PI, theme::value_ink(theme::faded(ring, 0.30)), 2.0);
    dl.add_arc(centre, r * 0.94, PI, 2.0 * PI, theme::value_ink(theme::faded(ring, 0.12)), 1.0);
    if !glyph.is_empty() {
        let size = (h * 0.42).clamp(24.0, 120.0).round();
        let _icon = font_size(ui, size);
        let gw = ui.calc_text_size(glyph)[0];
        let inset = (h * 0.1).clamp(8.0, 24.0);
        dl.add_text([(b[0] - inset - gw).round(), (a[1] + inset).round()], theme::value_ink(theme::faded(ring, 0.26)), glyph);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
