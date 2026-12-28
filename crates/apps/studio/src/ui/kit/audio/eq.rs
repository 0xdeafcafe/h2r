//! A log-frequency equaliser graph with focusable control points.

use dear_imgui_rs::{Key, MouseButton, Ui};

use super::{HANDLE, add, arrows, fraction, handle, horizontal, place, say, vertical};
use crate::theme::{self, Paint};
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::plot::Stroke;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, touch};

pub(crate) struct Equaliser<'a> {
    pub id: &'a str,
    pub range_hz: [f64; 2],
    pub range_db: [f64; 2],
    pub points: &'a [[f64; 2]],
    pub response: &'a [[f64; 2]],
    /// Before and after input spectra, in dBFS from -90 to 0.
    pub spectra: Option<[&'a [[f64; 2]]; 2]>,
    pub selected: Option<usize>,
    pub off: Option<&'a str>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EqHit {
    Pick(usize),
    Move(usize, [f64; 2]),
    Add([f64; 2]),
    Remove(usize),
}

impl Equaliser<'_> {
    fn normal(&self, [hz, db]: [f64; 2]) -> [f32; 2] {
        let [first, last] = self.range_hz.map(f64::ln);
        let [low, high] = self.range_db;
        [((hz.ln() - first) / (last - first)) as f32, ((db - low) / (high - low)) as f32]
    }

    fn frequency_gain(&self, [x, y]: [f32; 2]) -> [f64; 2] {
        let [first, last] = self.range_hz.map(f64::ln);
        let [low, high] = self.range_db;
        [(first + (last - first) * f64::from(x)).exp(), low + (high - low) * f64::from(y)]
    }

    pub(crate) fn show(&self, ui: &Ui, area: Area) -> Option<EqHit> {
        if area.width() < 52.0 || area.height() < 40.0 {
            return None;
        }
        let (outer, end) = area.corners();
        let (a, b) = area.pad(Pad { left: HANDLE * 0.5, right: HANDLE * 0.5, top: HANDLE * 0.5, bottom: size::CAPTION_LINE + 2.0 }).corners();
        let dl = theme::paint();
        fill(&dl, outer, end, t::DOCUMENT);
        let at = |data| place(a, b, self.normal(data).map(|p| p.clamp(0.0, 1.0)));
        self.grid(ui, &dl, a, b);
        ui.with_clip_rect(a, b, true, || {
            if let Some(spectra) = self.spectra {
                for (points, ink) in spectra.into_iter().zip([t::DIM, t::POSTER_H1_MULTIPLAYER.ink]) {
                    let points: Vec<_> = points.iter().map(|&[hz, db]| {
                        let x = self.normal([hz, 0.0])[0].clamp(0.0, 1.0);
                        place(a, b, [x, ((db + 90.0) / 90.0).clamp(0.0, 1.0) as f32])
                    }).collect();
                    for pair in points.windows(2) {
                        dl.add_poly(&[pair[0], pair[1], [pair[1][0], b[1]], [pair[0][0], b[1]]], theme::ink(theme::faded(ink, 0.23)));
                    }
                    Stroke::Joined.draw(&dl, &points, ink, 1.0);
                }
            }
            let response: Vec<_> = self.response.iter().map(|&p| at(p)).collect();
            Stroke::Joined.draw(&dl, &response, t::WELL, 5.0);
            Stroke::Joined.draw(&dl, &response, t::LINK, 2.5);
        });
        let result = area.draw(ui, |_| {
            let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
            let mut answer = None;
            let within = |v: [f32; 2]| self.frequency_gain(v.map(|p| p.clamp(0.0, 1.0)));
            for (n, &point) in self.points.iter().enumerate() {
                let centre = at(point);
                let name = format!("Point {}", n + 1);
                let id = format!("##{}-point-{n}", self.id);
                let on = handle(ui, centre, &id, &name, "Drag to change frequency and gain. Delete removes the point");
                let picked = self.selected == Some(n);
                let radius = if picked || on.held { 9.0 } else { 8.0 };
                dl.add_circle(centre, radius, theme::ink(if picked { t::MARK } else { t::WELL })).filled(true).build();
                dl.add_circle(centre, radius, theme::ink(t::LINK)).thickness(2.0).build();
                let words = (n + 1).to_string();
                let w = ui.calc_text_size(&words)[0].ceil();
                say(ui, &dl, [centre[0] - w * 0.5, centre[1] - size::CAPTION_LINE * 0.5], w + 1.0, if picked { t::WELL } else { t::TEXT }, &words);
                let keys = arrows(ui, &on);
                let drag = ui.is_mouse_dragging(MouseButton::Left);
                if on.held && drag {
                    answer = Some(EqHit::Move(n, within(fraction(a, b, ui.io().mouse_pos()))));
                } else if keys != [0.0; 2] {
                    let step = if ui.io().key_shift() { 0.0025 } else { 0.0125 };
                    answer = Some(EqHit::Move(n, within(add(self.normal(point), keys.map(|p| p * step)))));
                } else if on.key(ui, Key::Delete) || on.key(ui, Key::Backspace) {
                    answer = Some(EqHit::Remove(n));
                } else if on.pressed || on.clicked {
                    answer = Some(EqHit::Pick(n));
                }
            }
            ui.set_cursor_screen_pos(a);
            let on = touch(ui, &format!("##{}-curve", self.id), [b[0] - a[0], b[1] - a[1]], &Tip::new("EQ", "Double-click to add a point. Press Insert to add at the centre").key(Bound::Focused("Insert")));
            if answer.is_none() {
                if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                    answer = Some(EqHit::Add(within(fraction(a, b, ui.io().mouse_pos()))));
                } else if on.key(ui, Key::Insert) {
                    answer = Some(EqHit::Add(within([0.5; 2])));
                }
            }
            on.ring(ui, &dl, false);
            answer
        }).flatten();
        line(&dl, outer, end, t::LINE);
        result
    }

    fn grid(&self, ui: &Ui, dl: &Paint, a: [f32; 2], b: [f32; 2]) {
        for (hz, words) in [(50.0, "50 Hz"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1_000.0, "1 kHz"), (2_000.0, "2"), (5_000.0, "5"), (10_000.0, "10"), (20_000.0, "20")] {
            if hz <= self.range_hz[0] || hz >= self.range_hz[1] {
                continue;
            }
            let x = place(a, b, self.normal([hz, 0.0]))[0];
            vertical(dl, a, b, x, t::LINE);
            say(ui, dl, [x + 3.0, b[1]], (b[0] - x).min(46.0), t::DIM, words);
        }
        for db in [-24.0, -18.0, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0, 24.0] {
            if db <= self.range_db[0] || db >= self.range_db[1] {
                continue;
            }
            let y = place(a, b, self.normal([self.range_hz[0], db]))[1];
            let ink = if db == 0.0 { t::FIELD_LINE } else { t::LINE };
            horizontal(dl, a, b, y, ink);
            let words = format!("{db:+.0} dB");
            let w = ui.calc_text_size(&words)[0].ceil() + 1.0;
            say(ui, dl, [b[0] - w - space::WORD, (y - size::CAPTION_LINE).max(a[1])], w, t::DIM, &words);
        }
        if self.spectra.is_some() {
            for (n, (words, ink)) in [("Before", t::DIM), ("After", t::POSTER_H1_MULTIPLAYER.ink)].into_iter().enumerate() {
                let x = a[0] + space::WORD + n as f32 * 58.0;
                horizontal(dl, [x, a[1]], [x + 12.0, b[1]], a[1] + 8.0, ink);
                say(ui, dl, [x + 16.0, a[1]], 42.0, t::LABEL, words);
            }
        }
    }
}
