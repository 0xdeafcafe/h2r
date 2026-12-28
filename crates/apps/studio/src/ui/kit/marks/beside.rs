//! Two pictures of one thing with a line between them that is dragged, and
//! what their colours say.

use dear_imgui_rs::Ui;

use super::Over;
use crate::theme;
use crate::ui::kit::bar::plate;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, mid, text};

/// How near the pointer takes the line.
const LINE_HIT: f32 = 7.0;
const LINE_W: f32 = 3.0;
/// The knob on it, and how far down it stands.
const KNOB: f32 = 7.0;
const KNOB_AT: f32 = 0.72;
/// How far in the knob of a level line stands, in points, after the name of
/// what is under it.
const KNOB_IN: f32 = 14.0;
const VEHICLE_SCALE: f32 = 128.0;
const WEAPON_SCALE: f32 = 110.0;
const SCALE_H: f32 = 10.0;

impl Over {
    /// Whether the pointer takes the line that stands `along` the picture.
    pub(crate) fn on_line(&self, along: f32, p: [f32; 2]) -> bool {
        let inside = (0..2).all(|i| (self.min[i]..=self.max[i]).contains(&p[i]));
        inside && (p[0] - self.at([along, 0.0])[0]).abs() <= LINE_HIT
    }

    /// How far along the picture `p` is, 0 to 1.
    pub(crate) fn along(&self, p: [f32; 2]) -> f32 {
        ((p[0] - self.min[0]) / (self.max[0] - self.min[0]).max(1.0)).clamp(0.0, 1.0)
    }

    /// The line `along` the picture, and the name of what is on either side
    /// of it.
    pub(crate) fn divide(&self, ui: &Ui, along: f32, [left, right]: [&str; 2], hot: bool) {
        {
            let dl = theme::paint();
            let _clip = dl.clip(self.min, self.max);
            let x = self.at([along, 0.0])[0].round();
            let ink = if hot { t::KEYFRAME } else { t::MARK };
            fill(&dl, [x - LINE_W * 0.5, self.min[1]], [x + LINE_W * 0.5, self.max[1]], ink);
            let knob = [x, self.at([0.0, KNOB_AT])[1]];
            dl.add_circle(knob, KNOB + 1.0, theme::ink(t::MARK_EDGE)).build();
            dl.add_circle(knob, KNOB, theme::ink(ink)).build();
            for (out, tip) in [(-1.0, -1.0), (1.0, 1.0)] {
                let at = knob[0] + out * 2.0;
                dl.add_poly(&[[at + tip * 3.0, knob[1]], [at, knob[1] - 3.0], [at, knob[1] + 3.0]], theme::ink(t::DOCUMENT));
            }
        }
        self.comparison_labels(ui, [left, right]);
    }

    /// Two labels, inset equally from the top corners of a comparison.
    pub(crate) fn comparison_labels(&self, ui: &Ui, words: [&str; 2]) {
        let room = self.max[0] - self.min[0] - 3.0 * space::WORD;
        if room <= 4.0 * space::WORD || self.max[1] - self.min[1] < size::TOOL + 2.0 * space::WORD {
            return;
        }
        let [a, b] = words.map(|w| ui.calc_text_size(w)[0].ceil() + 2.0 * space::WORD);
        let left = a.min(room - b.min(room * 0.5));
        let right = b.min(room - left);
        let y = self.min[1] + space::WORD;
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        for (x, width, words) in [
            (self.min[0] + space::WORD, left, words[0]),
            (self.max[0] - space::WORD - right, right, words[1]),
        ] {
            crate::ui::kit::touch::plate(&dl, [x, y], [x + width, y + size::TOOL]);
            text(ui, &dl, x + space::WORD, y, size::TOOL, (width - 2.0 * space::WORD).max(0.0), t::TEXT, words);
        }
    }

    /// Whether the pointer takes the level line that lies `down` the picture.
    pub(crate) fn on_level(&self, down: f32, p: [f32; 2]) -> bool {
        let inside = (0..2).all(|i| (self.min[i]..=self.max[i]).contains(&p[i]));
        inside && (p[1] - self.at([0.0, down])[1]).abs() <= LINE_HIT
    }

    /// How far down the picture `p` is, 0 to 1.
    pub(crate) fn down(&self, p: [f32; 2]) -> f32 {
        ((p[1] - self.min[1]) / (self.max[1] - self.min[1]).max(1.0)).clamp(0.0, 1.0)
    }

    /// The level line `down` the picture, with the name of what is under it
    /// on it at the left.
    pub(crate) fn level(&self, ui: &Ui, down: f32, under: &str, hot: bool) {
        let ink = if hot { t::KEYFRAME } else { t::MARK };
        let y = self.at([0.0, down])[1].round();
        let left = self.min[0] + space::WORD + ui.calc_text_size(under)[0].ceil() + 2.0 * space::WORD;
        {
            let dl = theme::paint();
            let _clip = dl.clip(self.min, self.max);
            fill(&dl, [self.min[0], y - LINE_W * 0.5], [self.max[0], y + LINE_W * 0.5], ink);
            let knob = [left + KNOB_IN, y];
            dl.add_circle(knob, KNOB + 1.0, theme::ink(t::MARK_EDGE)).build();
            dl.add_circle(knob, KNOB, theme::ink(ink)).build();
            for out in [-1.0, 1.0] {
                let at = knob[1] + out * 2.0;
                dl.add_poly(&[[knob[0], at + out * 3.0], [knob[0] - 3.0, at], [knob[0] + 3.0, at]], theme::ink(t::DOCUMENT));
            }
        }
        self.chip(ui, [self.min[0] + space::WORD, y - size::TOOL * 0.5], under, t::TEXT);
    }

    /// Vehicle-width colour scale in a chip at the foot on the left. How far
    /// along the colours the pointer is, 0 to 1, while it is on them.
    pub(crate) fn scale(&self, ui: &Ui, labels: [&str; 2], inks: &[[f32; 4]]) -> Option<f32> {
        self.draw_scale(ui, labels, inks, VEHICLE_SCALE)
    }

    /// Colour scale for stacked weapon views.
    pub(crate) fn weapon_scale(&self, ui: &Ui, labels: [&str; 2], inks: &[[f32; 4]]) -> Option<f32> {
        self.draw_scale(ui, labels, inks, WEAPON_SCALE)
    }

    fn draw_scale(&self, ui: &Ui, [from, to]: [&str; 2], inks: &[[f32; 4]], ideal: f32) -> Option<f32> {
        let [a, b] = [from, to].map(|w| ui.calc_text_size(w)[0].ceil());
        let room = self.max[0] - self.min[0] - a - b - 6.0 * space::WORD;
        if room < 2.0 || self.max[1] - self.min[1] < size::TOOL + 2.0 * space::WORD {
            return None;
        }
        let ramp = room.min(ideal);
        let w = a + b + ramp + 4.0 * space::WORD;
        let [x, y] = [self.min[0] + space::WORD, self.max[1] - space::WORD - size::TOOL];
        let dl = theme::paint();
        let _clip = dl.clip(self.min, self.max);
        crate::ui::kit::touch::plate(&dl, [x, y], [x + w, y + size::TOOL]);
        text(ui, &dl, x + space::WORD, y, size::TOOL, a + 1.0, t::LABEL, from);
        let left = x + a + 2.0 * space::WORD;
        let top = mid(y, size::TOOL, SCALE_H);
        if let [ink] = inks {
            fill(&dl, [left, top], [left + ramp, top + SCALE_H], *ink);
        }
        let steps = inks.len().saturating_sub(1).max(1) as f32;
        for (n, pair) in inks.windows(2).enumerate() {
            let edge = |n: usize| left + ramp * n as f32 / steps;
            dl.add_rect_across([edge(n), top], [edge(n + 1), top + SCALE_H], theme::ink(pair[0]), theme::ink(pair[1]));
        }
        if !inks.is_empty() {
            line(&dl, [left, top], [left + ramp, top + SCALE_H], t::MARK_EDGE);
        }
        text(ui, &dl, left + ramp + space::WORD, y, size::TOOL, b + 1.0, t::LABEL, to);
        let on = ui.is_window_hovered() && ui.is_mouse_hovering_rect([left, y], [left + ramp, y + size::TOOL]);
        on.then(|| (ui.io().mouse_pos()[0] - left) / ramp)
    }

    /// The chip at its foot on the left: a line about what is picked, after
    /// an icon.
    pub(crate) fn said(&self, ui: &Ui, icon: Icon, words: &str) {
        let room = self.max[0] - self.min[0] - 2.0 * space::WORD;
        let lead = space::WORD + size::ICON + space::ICON;
        let w = (lead + ui.calc_text_size(words)[0].ceil() + space::WORD).min(room);
        let [x, y] = [self.min[0] + space::WORD, self.max[1] - space::WORD - size::TOOL];
        ui.set_cursor_screen_pos([x, y]);
        plate(ui, [w, size::TOOL]);
        icon::draw(ui, icon, [x + space::WORD, mid(y, size::TOOL, size::ICON)]);
        text(ui, &theme::paint(), x + lead, y, size::TOOL, w - lead - space::WORD + 1.0, t::TEXT, words);
    }

    /// The chip at its top on the left: what it is a picture of.
    pub(crate) fn title(&self, ui: &Ui, name: &str, facts: &str) {
        let room = self.max[0] - self.min[0] - 2.0 * space::WORD;
        super::bar::facts(ui, [self.min[0] + space::WORD, self.min[1] + space::WORD + size::TOOL], room, name, facts);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_is_taken_beside_it_and_goes_where_the_pointer_is() {
        let over = Over::new([100.0, 50.0], [200.0, 100.0]);
        assert!(over.on_line(0.5, [204.0, 60.0]) && !over.on_line(0.5, [210.0, 60.0]));
        assert!(!over.on_line(0.5, [200.0, 160.0]), "under the picture");
        assert_eq!(over.along([150.0, 0.0]), 0.25);
        assert_eq!((over.along([0.0, 0.0]), over.along([900.0, 0.0])), (0.0, 1.0));
        assert!(over.on_level(0.5, [120.0, 104.0]) && !over.on_level(0.5, [120.0, 110.0]));
        assert!(!over.on_level(0.5, [90.0, 100.0]), "beside the picture");
        assert_eq!((over.down([0.0, 75.0]), over.down([0.0, 900.0])), (0.25, 1.0));
    }
}
