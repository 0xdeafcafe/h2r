//! Spatial sound handles over a level and an input range for two measures.

use std::cell::Cell;

use dear_imgui_rs::{MouseButton, MouseCursor, Ui};

use super::{HANDLE, add, arrows, fraction, handle, horizontal, place, say, sub, vertical};
use crate::theme::{self, Paint};
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::layout::{Area, Pad};
use crate::ui::kit::tips::Tip;
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, touch};

pub(crate) struct DistanceRings<'a> {
    pub id: &'a str,
    /// Pixels relative to the top left of the level.
    pub source: [f32; 2],
    pub listener: [f32; 2],
    pub reach: [f32; 2],
    pub units_per_pixel: f32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum DistanceHit {
    Reach([f32; 2]),
    Listener([f32; 2]),
}

thread_local! {
    /// Only one rim can be in hand, even if the pointer leaves it once held.
    static RIM: Cell<Option<(u32, usize)>> = const { Cell::new(None) };
}

impl DistanceRings<'_> {
    pub(crate) fn show(&self, ui: &Ui, area: Area) -> Option<DistanceHit> {
        if area.width() < 32.0 || area.height() < 32.0 || !self.units_per_pixel.is_finite() || self.units_per_pixel <= 0.0 {
            return None;
        }
        let (origin, end) = area.corners();
        let size = area.size();
        let source = add(origin, self.source);
        let listener = add(origin, self.listener);
        let [near, far] = self.reach.map(|r| (r / self.units_per_pixel).min(1.0e6));
        let positions = [add(source, [-near, 0.0]), add(source, [far * 0.94, far * 0.34]), listener];
        let keep = |p: [f32; 2]| std::array::from_fn(|n| p[n].clamp(origin[n] + HANDLE * 0.5, end[n] - HANDLE * 0.5));
        let positions = positions.map(keep);
        let dl = theme::paint();
        let mut result = None;
        let length = |[x, y]: [f32; 2]| x.hypot(y);
        let names = ["Full to", "Silent from", "You"];
        ui.with_clip_rect(origin, end, true, || {
            for (r, ink, opacity) in [(far, t::STAGE_LINK, 0.20), (near, t::MARK, 0.16)] {
                if r > 0.0 {
                    dl.add_circle(source, r, theme::ink(theme::faded(t::STAGE_LINK, opacity))).filled(true).build();
                    dl.add_circle(source, r, theme::ink(ink)).thickness(2.0).build();
                }
            }
            dl.add_line(source, listener, theme::ink(t::MARK_EDGE)).thickness(4.0).build();
            dl.add_line(source, listener, theme::ink(t::MARK_PART)).thickness(1.5).build();
            pin(ui, &dl, source, Icon::Sound, t::WELL);
            pin(ui, &dl, listener, Icon::Headset, t::SELECTED);
            for (index, (position, name)) in positions.into_iter().zip(names).enumerate() {
                let key = format!("##{}-{index}", self.id);
                let note = if index == 2 { "Drag to move the listener on the level" } else { "Drag towards or away from the sound to change this distance" };
                let on = handle(ui, position, &key, name, note);
                let keys = arrows(ui, &on);
                let drag = on.held && ui.is_mouse_dragging(MouseButton::Left);
                if index == 2 {
                    let relative = if drag {
                        sub(ui.io().mouse_pos(), origin)
                    } else {
                        add(self.listener, [keys[0] / self.units_per_pixel, -keys[1] / self.units_per_pixel])
                    };
                    if drag || keys != [0.0; 2] {
                        result = Some(DistanceHit::Listener(std::array::from_fn(|n| relative[n].clamp(0.0, size[n]))));
                    }
                } else {
                    grip(&dl, position, on.focused || on.hovered);
                    let distance = if drag {
                        length(sub(ui.io().mouse_pos(), source)) * self.units_per_pixel
                    } else {
                        self.reach[index] + keys[0] + keys[1]
                    };
                    if drag || keys != [0.0; 2] {
                        result = Some(self.move_ring(index, distance));
                    }
                }

                let distance = self.reach.get(index).copied().unwrap_or_else(|| length(sub(self.listener, self.source)) * self.units_per_pixel);
                let words = format!("{name} {distance:.1} units");
                let w = ui.calc_text_size(&words)[0].ceil() + 2.0 * space::WORD;
                let x = if index == 0 { position[0] - w - HANDLE } else { position[0] + HANDLE };
                let x = x.clamp(origin[0], (end[0] - w).max(origin[0]));
                let y = (position[1] - size::CAPTION_LINE - 6.0).clamp(origin[1], end[1] - size::CAPTION_LINE);
                fill(&dl, [x, y], [x + w, y + size::CAPTION_LINE + 4.0], t::FIELD);
                line(&dl, [x, y], [x + w, y + size::CAPTION_LINE + 4.0], t::FIELD_LINE);
                say(ui, &dl, [x + space::WORD, y + 2.0], w - space::WORD, t::TEXT, &words);
            }
        });
        if !ui.is_mouse_down(MouseButton::Left) {
            RIM.set(None);
        }
        let rim_label = format!("##{}-rim", self.id);
        let rim_id = ui.get_id(&rim_label).raw();
        let distance = length(sub(ui.io().mouse_pos(), source));
        let picked = RIM.get().and_then(|(id, ring)| (id == rim_id).then_some(ring));
        let under = [near, far].into_iter().enumerate()
            .filter(|&(_, radius)| radius >= HANDLE && (radius - distance).abs() <= 5.0)
            .min_by(|(_, a), (_, b)| (a - distance).abs().total_cmp(&(b - distance).abs()))
            .map(|(n, _)| n);
        if let Some(index) = picked.or(under) {
            area.overlay(ui, |_| {
                let name = names[index];
                let tip = Tip::new(name, "Drag the ring in or out to set the distance");
                let hit = touch(ui, &rim_label, size, &tip);
                if hit.hovered || hit.held {
                    ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
                }
                if hit.pressed {
                    RIM.set(Some((rim_id, index)));
                }
                if picked.is_some() && hit.held && ui.is_mouse_dragging(MouseButton::Left) {
                    result = Some(self.move_ring(index, distance * self.units_per_pixel));
                }
            });
        }
        result
    }

    fn move_ring(&self, index: usize, distance: f32) -> DistanceHit {
        let mut reach = self.reach;
        reach[index] = if index == 0 { distance.clamp(0.0, reach[1]) } else { distance.max(reach[0]) };
        DistanceHit::Reach(reach)
    }
}

fn pin(ui: &Ui, dl: &Paint, centre: [f32; 2], icon: Icon, ink: [f32; 4]) {
    let radius = 13.0;
    dl.add_circle(centre, radius, theme::ink(ink)).filled(true).build();
    dl.add_circle(centre, radius, theme::ink(t::MARK)).thickness(2.0).build();
    icon::draw_at(ui, icon, sub(centre, [size::ICON * 0.5; 2]), size::ICON, 1.0);
}

fn grip(dl: &Paint, centre: [f32; 2], active: bool) {
    let a = sub(centre, [4.0; 2]);
    let b = add(centre, [4.0; 2]);
    fill(dl, a, b, if active { t::STAGE_LINK } else { t::MARK });
    line(dl, a, b, t::MARK_EDGE);
}

pub(crate) struct Variation<'a> {
    pub id: &'a str,
    pub pitch: [f32; 2],
    pub loudness: [f32; 2],
    pub pitch_extent: f32,
    pub loudness_extent: f32,
    pub samples: &'a [[f32; 2]],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum VariationHit {
    Pitch([f32; 2]),
    Loudness([f32; 2]),
}

impl Variation<'_> {
    pub(crate) fn show(&self, ui: &Ui, width: f32) -> Option<VariationHit> {
        if width < 40.0 || self.pitch_extent <= 0.0 || self.loudness_extent <= 0.0 {
            return None;
        }
        let area = Area::here(ui, [width, 116.0]);
        let (outer, end) = area.corners();
        let (a, b) = area.pad(Pad::all(HANDLE * 0.5)).corners();
        let dl = theme::paint();
        let extents = [self.pitch_extent, self.loudness_extent];
        let at = |values: [f32; 2]| place(a, b, std::array::from_fn(|n| (0.5 + 0.5 * values[n] / extents[n]).clamp(0.0, 1.0)));
        let [x, bottom] = at([self.pitch[0], self.loudness[0]]);
        let [right, y] = at([self.pitch[1], self.loudness[1]]);
        let mid = [(x + right) * 0.5, (y + bottom) * 0.5];
        let positions = [[x, mid[1]], [right, mid[1]], [mid[0], bottom], [mid[0], y]];
        fill(&dl, outer, end, t::DOCUMENT);
        for n in 1..8 {
            let frac = n as f32 / 8.0;
            let [x, y] = place(a, b, [frac; 2]);
            let ink = if n == 4 { t::FIELD_LINE } else { t::LINE };
            vertical(&dl, a, b, x, ink);
            if n % 2 == 0 {
                horizontal(&dl, a, b, y, ink);
            }
        }
        fill(&dl, [x, y], [right, bottom], theme::faded(t::LINK, 0.23));
        line(&dl, [x, y], [right, bottom], t::LINK);
        let zero = at([0.0; 2]);
        let higher = ui.calc_text_size("Higher")[0].ceil();
        for (words, coord) in [("Lower", [a[0], zero[1] - size::CAPTION_LINE]), ("Higher", [b[0] - higher, zero[1] - size::CAPTION_LINE]), ("Louder", [zero[0] + 4.0, a[1]]), ("Quieter", [zero[0] + 4.0, b[1] - size::CAPTION_LINE])] {
            say(ui, &dl, coord, (b[0] - coord[0]).min(64.0), t::DIM, words);
        }
        for (n, &sample) in self.samples.iter().enumerate() {
            let ink = if n == 0 { t::GOLD } else { t::POSTER_H1_MULTIPLAYER.ink };
            dl.add_circle(at(sample), 3.0, theme::ink(ink)).filled(true).build();
        }
        let result = area.draw(ui, |_| {
            let mut answer = None;
            let (on_a_pitch, on_loudness) = (self.pitch, self.loudness);
            for (n, (position, name)) in positions.into_iter().zip(["Lowest pitch", "Highest pitch", "Quietest", "Loudest"]).enumerate() {
                let id = format!("##{}-{n}", self.id);
                let on = handle(ui, position, &id, name, "Drag to change the bounds of the random variation");
                grip(&dl, position, on.focused || on.hovered);
                let axis = n / 2;
                let side = n % 2;
                let keys = arrows(ui, &on);
                let drag = on.held && ui.is_mouse_dragging(MouseButton::Left);
                let key = keys[axis] + keys[1 - axis];
                if drag || key != 0.0 {
                    let mut range = if axis == 0 { on_a_pitch } else { on_loudness };
                    let extent = extents[axis];
                    let value = if drag { (fraction(a, b, ui.io().mouse_pos())[axis] * 2.0 - 1.0) * extent } else { range[side] + key * 0.1 };
                    range[side] = if side == 0 { value.clamp(-extent, range[1]) } else { value.clamp(range[0], extent) };
                    answer = Some(if axis == 0 { VariationHit::Pitch(range) } else { VariationHit::Loudness(range) });
                }
            }
            answer
        }).flatten();
        line(&dl, outer, end, t::LINE);
        result
    }
}
