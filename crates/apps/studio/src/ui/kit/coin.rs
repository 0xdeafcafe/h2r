//! An unboxed picture with separate focus and membership. The smaller
//! version sits at the end of a named row, including campaign missions.
use dear_imgui_rs::{Key, MouseButton, TextureId, Ui};

use super::button::{Mark, box_face};
use super::card::picture;
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, cut_to, end_at, fill, label, mid, text, tight, touch};
use crate::theme;

pub(crate) struct Coin<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub art: Option<TextureId>,
    pub selected: bool,
    pub member: bool,
}

impl Coin<'_> {
    pub(crate) fn show(&self, ui: &Ui, [w, h]: [f32; 2]) -> (Touch, bool) {
        let [x, y] = ui.cursor_screen_pos();
        let side = (h - 2.0 * size::ROW).min(w - space::EDGE).max(1.0);
        let left = mid(x, w, side);
        let tip = self.tip.key(Bound::Focused("Space"));
        // Give the smaller hit target first claim on the pointer. The
        // coin already handles Space, so its tick needs no second tab stop.
        let width = size::ROW;
        ui.set_cursor_screen_pos([left + side - width, y + side - width]);
        let tick = Tip::new(if self.member { "Take out" } else { "Add to set" }, self.tip.name);
        let check = {
            let _plain = ui.push_item_flag(dear_imgui_rs::ItemFlags::NO_NAV, true);
            tight(ui, || touch(ui, &format!("##{}-has", self.id), [width; 2], &tick))
        };
        ui.set_cursor_screen_pos([x, y]);
        let hit = tight(ui, || touch(ui, &label(self.tip.name, self.id), [w, h], &tip));
        let dl = theme::paint();
        if let Some(texture) = self.art {
            dl.image(texture, [left, y], [left + side, y + side], [0.0; 2], [1.0; 2], theme::IMAGE);
        }
        let name = self.tip.name;
        let line_width = |line: &str| ui.calc_text_size(line.trim())[0];
        let split = if line_width(name) > w - 8.0 {
            name.match_indices(' ').map(|(at, _)| name.split_at(at))
                .min_by(|(a, b), (c, d)| line_width(a).max(line_width(b)).total_cmp(&line_width(c).max(line_width(d))))
        } else {
            None
        };
        let (first, last) = split.unwrap_or((name, ""));
        let lines = [first, last.trim()].map(|line| super::words::fit(ui, line, (w - 8.0).max(1.0)));
        // The hit target's name spans two painted lines. Audit the wider line.
        let widest = lines.iter().max_by(|a, b| line_width(a).total_cmp(&line_width(b))).unwrap();
        cut_to(name, widest);
        for (i, line) in lines.iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let wide = (ui.calc_text_size(line)[0].ceil() + 8.0).min(w);
            let u = mid(x, w, wide);
            let v = y + side + i as f32 * size::ROW;
            let ink = if self.selected {
                fill(&dl, [u, v], [u + wide, v + size::ROW], t::SELECTED);
                t::ON_SELECTED
            } else { t::TEXT };
            text(ui, &dl, u + 4.0, v, size::ROW, (wide - 6.0).max(1.0), ink, line);
        }
        hit.ring(ui, &dl, false);
        let p = check.min.map(|v| mid(v, width, size::CHECK));
        box_face(&dl, p, Mark::Tick, self.member, false, check.ease(t::DIM, t::TEXT, t::ACCENT));
        check.ring(ui, &dl, false);
        end_at(ui, [x, y + h]);
        let flip = check.clicked || hit.key(ui, Key::Space) && ui.is_key_pressed_with_repeat(Key::Space, false)
            || hit.hovered && ui.is_mouse_double_clicked(MouseButton::Left) && !check.hovered;
        (hit, flip)
    }
}

/// A short run of member pictures at the right of a single-line row.
pub(crate) fn miniatures(ui: &Ui, at: [f32; 2], width: f32, pictures: &[TextureId]) {
    let count = pictures.len().min((width / 17.0) as usize);
    let [x, y] = at;
    for (n, &id) in pictures.iter().take(count).enumerate() {
        let a = x + n as f32 * 17.0;
        picture::part(ui, id, [[a, y], [a + 17.0, y + 17.0]], [[0.0; 2], [1.0; 2]], theme::IMAGE);
    }
}
