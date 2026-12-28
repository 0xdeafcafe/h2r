//! An unboxed picture with separate focus and membership. The smaller
//! version sits at the end of a named row, including campaign missions.
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::button::{Mark, box_face};
use super::card::picture;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size};
use super::touch::{Touch, cut_to, end_at, fill, label, mid, text, tight, touch};
use crate::theme;

pub(crate) struct Coin<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub art: Option<TextureId>,
    pub selected: bool,
    pub member: bool,
}

const GALLERY_ART: f32 = 112.0;
const GALLERY_TOP: f32 = 8.0;
const CAPTION_GAP: f32 = 4.0;
const CAPTION_LINE: f32 = 18.0;
const CAPTION_INSET: f32 = 6.0;
const INACTIVE: f32 = 0.42;
const COMPACT_COIN: f32 = 17.0;
pub(super) const MISSION_COIN: f32 = 24.0;
pub(crate) const SET_COIN: f32 = 28.0;

fn art_side([w, h]: [f32; 2]) -> f32 {
    GALLERY_ART.min(w).min(h - CAPTION_GAP - 2.0 * CAPTION_LINE).max(0.0)
}

impl Coin<'_> {
    /// Draw in a gallery cell whose outer top padding is supplied by the caller.
    pub(crate) fn show(&self, ui: &Ui, room: [f32; 2]) -> (Touch, bool) {
        self.show_with(ui, room, 0.0)
    }

    /// Draw in a full gallery cell, including its eight-point top inset.
    #[allow(dead_code)] // Callers can supply the full cell instead of padding it.
    pub(crate) fn gallery(&self, ui: &Ui, room: [f32; 2]) -> (Touch, bool) {
        self.show_with(ui, room, GALLERY_TOP)
    }

    fn show_with(&self, ui: &Ui, [w, h]: [f32; 2], top: f32) -> (Touch, bool) {
        if w <= 0.0 || h <= 0.0 { return (Touch::default(), false); }
        let [x, y] = ui.cursor_screen_pos();
        let top = top.min(h);
        let side = art_side([w, h - top]);
        let left = mid(x, w, side).max(x);
        let art_y = y + top;
        let tip = self.tip.key(Bound::Focused("Space"));
        // Overlap the mark with the coin but give the mark first claim on the pointer.
        let width = size::ROW;
        let check = (self.member && side >= width).then(|| {
            ui.set_cursor_screen_pos([left + side - width, art_y + side - width]);
            let tick = Tip::new("Take out", self.tip.name);
            let _plain = ui.push_item_flag(dear_imgui_rs::ItemFlags::NO_NAV, true);
            tight(ui, || touch(ui, &format!("##{}-has", self.id), [width; 2], &tick))
        });
        ui.set_cursor_screen_pos([x, y]);
        let hit = tight(ui, || touch(ui, &label(self.tip.name, self.id), [w, h], &tip));
        let dl = theme::paint();
        let clip = dl.clip(hit.min, hit.max);
        if let Some(texture) = self.art.filter(|_| side > 0.0) {
            let alpha = if self.member { 1.0 } else { INACTIVE };
            dl.image(texture, [left, art_y], [left + side, art_y + side], [0.0; 2], [1.0; 2], theme::faded(theme::IMAGE, alpha));
        }
        let name = self.tip.name;
        let line_width = |line: &str| ui.calc_text_size(line.trim())[0];
        let available = (w - 2.0 * CAPTION_INSET).max(0.0);
        let split = if line_width(name) > available {
            name.match_indices(' ').map(|(at, _)| name.split_at(at))
                .min_by(|(a, b), (c, d)| line_width(a).max(line_width(b)).total_cmp(&line_width(c).max(line_width(d))))
        } else {
            None
        };
        let (first, last) = split.unwrap_or((name, ""));
        let lines = [first, last.trim()].map(|line| super::words::fit(ui, line, available));
        // The hit target's name spans two painted lines. Audit the wider line.
        let widest = lines.iter().max_by(|a, b| line_width(a).total_cmp(&line_width(b))).unwrap();
        cut_to(name, widest);
        for (i, line) in lines.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let wide = (line_width(line).ceil() + 2.0 * CAPTION_INSET).min(w);
            let u = mid(x, w, wide).max(x);
            let v = art_y + side + CAPTION_GAP + i as f32 * CAPTION_LINE;
            if v + CAPTION_LINE > y + h { break; }
            let ink = if self.selected {
                fill(&dl, [u, v], [u + wide, v + CAPTION_LINE], t::SELECTED);
                t::ON_SELECTED
            } else if self.member {
                t::TEXT
            } else {
                t::DIM
            };
            text(ui, &dl, u + CAPTION_INSET, v, CAPTION_LINE, wide - 2.0 * CAPTION_INSET, ink, line);
        }
        drop(clip);
        hit.ring(ui, &dl, false);
        if let Some(check) = check {
            let p = check.min.map(|v| mid(v, width, size::CHECK));
            box_face(&dl, p, Mark::Tick, true, false, check.ease(t::DIM, t::TEXT, t::ACCENT));
            check.ring(ui, &dl, false);
        }
        end_at(ui, [x, y + h]);
        // A pointer pick gives the coin the keys with the ring hidden.
        let space = ui.is_key_chord_pressed(Key::Space.into())
            && super::touch::posed().is_none()
            && !crate::ui::interact::text_active(ui)
            && super::focus::owns(ui, hit.id);
        let flip = check.is_some_and(|on| on.clicked)
            || space
            || hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && !check.is_some_and(|on| on.hovered);
        (hit, flip)
    }
}

/// A short run of member pictures at the right of a single-line row.
pub(crate) fn miniatures(ui: &Ui, at: [f32; 2], width: f32, pictures: &[TextureId]) {
    miniature_strip(ui, at, width, COMPACT_COIN, pictures);
}

/// Member pictures below the name of a saved skull set.
#[allow(dead_code)] // The set list supplies a cell at least SET_COIN tall.
pub(crate) fn set_miniatures(ui: &Ui, at: [f32; 2], [width, height]: [f32; 2], pictures: &[TextureId]) {
    miniature_strip(ui, at, width, SET_COIN.min(height), pictures);
}

pub(super) fn miniature_strip(ui: &Ui, [x, y]: [f32; 2], width: f32, side: f32, pictures: &[TextureId]) {
    if side <= 0.0 { return; }
    let count = pictures.len().min((width / side) as usize);
    for (n, &id) in pictures.iter().take(count).enumerate() {
        let a = x + n as f32 * side;
        picture::part(ui, id, [[a, y], [a + side, y + side]], [[0.0; 2], [1.0; 2]], theme::IMAGE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skull_art_reserves_space_for_two_caption_lines() {
        assert_eq!(art_side([160.0, 164.0 - GALLERY_TOP]), 112.0);
        assert_eq!(art_side([80.0, 164.0 - GALLERY_TOP]), 80.0);
        assert_eq!(art_side([160.0, 56.0]), 16.0);
        assert_eq!(art_side([160.0, 24.0]), 0.0);
    }
}
