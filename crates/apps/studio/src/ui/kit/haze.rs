//! Fog as a curve: how much of a thing is hidden, by how far off it is, over
//! the colour it is hidden in. Each ramp of it has a handle where it starts,
//! at the foot, and one where it is full, which goes up and down too. The
//! screen has the fog; this draws it and answers what a handle was dragged to.
//!
//! ```text
//!  all │            ___o───   the second ramp is full
//!      │       o───/          the first one is
//!      │      /
//! none └──o──o─────────────   they start
//!      0         far
//! ```

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseCursor, Ui};

use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, finish, line, text, tight, touch};
use crate::theme;

const HIGH: f32 = 98.0;
/// Room over the most that can be hidden, for a handle there.
const HEAD: f32 = 7.0;
const HANDLE: f32 = 4.5;
/// How near a handle the pointer takes it.
const NEAR: f32 = 12.0;
/// The curve is worked out every so many points.
const EACH: f32 = 3.0;
/// What a press of an arrow key goes by, of the whole.
const STEP: f32 = 0.01;

/// One ramp: where it starts, where it is full, and how much it hides there.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Slope {
    pub starts: f32,
    pub full: f32,
    pub thickest: f32,
}

pub(crate) struct HazeLine<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub width: f32,
    /// The distance at its right end. It stays the same during a drag.
    pub far: f32,
    /// The ramps, the first of them the near one.
    pub slopes: &'a [Slope],
    /// How much all of them hide at a distance, 0 to 1.
    pub hides: &'a dyn Fn(f32) -> f32,
    /// The colour there, as a display shows it.
    pub colour: &'a dyn Fn(f32) -> [f32; 3],
    /// A distance to mark: how far one sees. Its line drags, and the screen
    /// moves all of the fog with it.
    pub mark: Option<f32>,
    pub off: Option<&'a str>,
}

/// What was done to a [`HazeLine`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Hazed {
    /// The ramp that was changed, and what it is.
    pub slope: Option<(usize, Slope)>,
    /// The distance the mark was dragged to.
    pub mark: Option<f32>,
    /// The distance under the pointer.
    pub over: Option<f32>,
}

/// A handle: of ramp `slope`, where it is full or where it starts. The mark is
/// that of no ramp.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Grip {
    slope: usize,
    full: bool,
}

const MARK: Grip = Grip { slope: usize::MAX, full: false };
/// How near the mark's line the pointer takes it.
const BY: f32 = 5.0;

thread_local! {
    /// The handle in hand, and whose.
    static HAND: Cell<Option<(u32, Grip)>> = const { Cell::new(None) };
}

impl HazeLine<'_> {
    pub(crate) fn show(&self, ui: &Ui) -> Hazed {
        let _off = crate::ui::kit::touch::disabled::off(ui, self.off);
        let [x, y] = ui.cursor_screen_pos();
        let tip = self.tip.key(Bound::Own("Left Right Up Down"));
        let on = tight(ui, || touch(ui, &format!("##{}", self.id), [self.width, HIGH], &tip));
        let grip = HAND.get().filter(|(id, g)| *id == on.id && (*g == MARK || g.slope < self.slopes.len())).map(|(_, g)| g);
        let mut out = Hazed::default();
        if self.off.is_none() && crate::ui::kit::touch::posed().is_none() {
            let far = self.at(&on, ui.io().mouse_pos())[0];
            out.over = (on.hovered || on.held).then_some(far);
            if grip == Some(MARK) && on.held && !on.pressed {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                out.mark = Some(far.max(self.far * 0.01)).filter(|far| ui.io().mouse_delta()[0] != 0.0 && self.mark != Some(*far));
            } else {
                out.slope = self.steer(ui, &on, grip.filter(|g| *g != MARK));
            }
        }
        self.paint(ui, &on, HAND.get().filter(|(id, _)| *id == on.id).map(|(_, g)| g));
        finish(ui, &theme::paint(), on.min, on.max, on.focused, false);
        end_at(ui, [x, y + HIGH + size::ROW]);
        out.slope = out.slope.filter(|(n, slope)| self.slopes.get(*n) != Some(slope));
        out
    }

    fn place(&self, on: &Touch, far: f32, hides: f32) -> [f32; 2] {
        let wide = on.max[0] - on.min[0];
        let share = (far / self.far.max(0.01)).clamp(0.0, 1.0);
        [on.min[0] + share * wide, on.max[1] - hides.clamp(0.0, 1.0) * (HIGH - HEAD)]
    }

    /// The distance and the share at a place of the window.
    fn at(&self, on: &Touch, [x, y]: [f32; 2]) -> [f32; 2] {
        let wide = (on.max[0] - on.min[0]).max(1.0);
        [((x - on.min[0]) / wide).clamp(0.0, 1.0) * self.far, ((on.max[1] - y) / (HIGH - HEAD)).clamp(0.0, 1.0)]
    }

    fn steer(&self, ui: &Ui, on: &Touch, mut grip: Option<Grip>) -> Option<(usize, Slope)> {
        let mouse = ui.io().mouse_pos();
        let places: Vec<(Grip, [f32; 2])> = self.grips().map(|(g, far, up)| (g, self.place(on, far, up))).collect();
        // A handle on the line of the mark is the handle.
        let line = self.mark.map(|mark| self.place(on, mark, 0.0)[0]).is_some_and(|x| (x - mouse[0]).abs() <= BY);
        let near = nearest(&places, mouse).or(line.then_some(MARK));
        if on.hovered && near == Some(MARK) {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        } else if on.hovered && near.is_some() || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
        }
        if on.pressed {
            HAND.set(near.map(|g| (on.id, g)));
            // Taken where it stands, it does not jump to the pointer.
            return None;
        }
        // The keys have the first one until another was taken.
        grip = grip.or_else(|| (!self.slopes.is_empty()).then_some(Grip { slope: 0, full: true }));
        let grip = grip?;
        let slope = self.slopes[grip.slope];
        if on.held && !on.focused {
            HAND.get().filter(|(id, _)| *id == on.id)?;
            if ui.io().mouse_delta() == [0.0; 2] {
                return None;
            }
            return Some((grip.slope, dragged(slope, grip.full, self.at(on, mouse))));
        }
        let by = STEP * if ui.io().key_shift() { 0.1 } else { 1.0 };
        let keys = [(Key::LeftArrow, [-by * self.far, 0.0]), (Key::RightArrow, [by * self.far, 0.0]), (Key::UpArrow, [0.0, by]), (Key::DownArrow, [0.0, -by])];
        let [far, up] = keys.into_iter().find(|(key, _)| on.key(ui, *key))?.1;
        let was = if grip.full { [slope.full, slope.thickest] } else { [slope.starts, 0.0] };
        Some((grip.slope, dragged(slope, grip.full, [was[0] + far, was[1] + up])))
    }

    /// Each handle, how far off it stands and how high.
    fn grips(&self) -> impl Iterator<Item = (Grip, f32, f32)> + '_ {
        self.slopes.iter().enumerate().flat_map(|(slope, s)| {
            [(Grip { slope, full: false }, s.starts, 0.0), (Grip { slope, full: true }, s.full, s.thickest)]
        })
    }

    fn paint(&self, ui: &Ui, on: &Touch, held: Option<Grip>) {
        let dl = theme::paint();
        let (a, b) = (on.min, on.max);
        fill(&dl, a, b, if on.hovered { t::FIELD_HOVER } else { t::FIELD });
        let wide = b[0] - a[0];
        let steps = (wide / EACH).ceil().max(1.0) as usize;
        let far = |n: usize| n as f32 / steps as f32 * self.far;
        let mut top = Vec::with_capacity(steps + 1);
        for n in 0..=steps {
            let p = self.place(on, far(n), (self.hides)(far(n)));
            if let Some(was) = top.last().copied() {
                let [r, g, blue] = (self.colour)(far(n));
                dl.add_poly(&[was, p, [p[0], b[1]], [was[0], b[1]]], theme::value_ink([r, g, blue, 1.0]));
            }
            top.push(p);
        }
        dl.add_polyline(top, theme::ink(t::TEXT)).thickness(1.5).build();
        if let Some(mark) = self.mark {
            let [x, _] = self.place(on, mark, 0.0);
            let lit = held == Some(MARK);
            // Dashed: it is no part of the curve.
            let mut y = a[1];
            while y < b[1] {
                fill(&dl, [x, y], [(x + if lit { 2.0 } else { 1.0 }).min(b[0]), (y + 4.0).min(b[1])], t::LINK);
                y += 7.0;
            }
            let words = format!("you see {mark:.0}");
            let w = ui.calc_text_size(&words)[0].ceil();
            let at = (x - w - space::FIELD).max(a[0] + space::FIELD);
            let bottom = b[1] - size::CAPTION_LINE - space::FIELD;
            let _font = super::words::push_caption(ui);
            text(ui, &dl, at, bottom, size::CAPTION_LINE, (b[0] - at).max(0.0), t::LINK, &words);
        }
        for (grip, far, up) in self.grips() {
            let at = self.place(on, far, up);
            let edge = HANDLE.min(wide * 0.5);
            let at = [at[0].clamp(a[0] + edge, b[0] - edge), at[1].min(b[1] - HANDLE)];
            let ink = if held == Some(grip) { t::LINK } else { t::TEXT };
            dl.add_circle(at, HANDLE + 1.5, theme::ink(t::WINDOW)).filled(true).build();
            dl.add_circle(at, HANDLE, theme::ink(ink)).filled(true).build();
        }
        line(&dl, a, b, t::LINE);
        let _font = super::words::push_caption(ui);
        text(ui, &dl, a[0] + space::FIELD, a[1] + space::FIELD, size::CAPTION_LINE, wide, t::DIM, "all hidden");
        for part in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let words = format!("{:.0}", self.far * part);
            let w = ui.calc_text_size(&words)[0].ceil();
            let x = (a[0] + part * wide - w * 0.5).clamp(a[0], (b[0] - w).max(a[0]));
            text(ui, &dl, x, b[1], size::ROW, w + 1.0, t::DIM, &words);
        }
    }
}

fn nearest(places: &[(Grip, [f32; 2])], to: [f32; 2]) -> Option<Grip> {
    let far = |p: &[f32; 2]| (p[0] - to[0]).hypot(p[1] - to[1]);
    // Of two in one place, the one over the other.
    let best = places.iter().rev().min_by(|a, b| far(&a.1).total_cmp(&far(&b.1)))?;
    (far(&best.1) <= NEAR).then_some(best.0)
}

/// `slope` with a handle at a distance and a share. The other one stays, and
/// where it is full stays past where it starts.
fn dragged(slope: Slope, full: bool, [far, up]: [f32; 2]) -> Slope {
    let least = 0.01f32.max(slope.full * 1e-3);
    if full {
        Slope { full: far.max(slope.starts + least), thickest: up.clamp(0.0, 1.0), ..slope }
    } else {
        Slope { starts: far.min(slope.full - least).max(0.0), ..slope }
    }
}

/// A round distance that has `most` and some more in it: where a curve ends.
pub(crate) fn round_past(most: f32) -> f32 {
    let want = if most.is_finite() { (most * 1.2).max(1.0) } else { 1.0 };
    let ten = 10f32.powf(want.log10().floor());
    [1.0, 1.5, 2.0, 3.0, 4.0, 5.0, 7.5, 10.0].into_iter().map(|n| n * ten).find(|n| *n >= want).unwrap_or(ten * 10.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: Slope = Slope { starts: 10.0, full: 100.0, thickest: 0.5 };

    #[test]
    fn a_handle_moves_its_own_end_and_never_past_the_other() {
        assert_eq!(dragged(S, true, [80.0, 0.7]), Slope { starts: 10.0, full: 80.0, thickest: 0.7 });
        assert_eq!(dragged(S, false, [40.0, 0.9]), Slope { starts: 40.0, ..S }, "its foot has no height");
        let (a, b) = (dragged(S, true, [2.0, 2.0]), dragged(S, false, [500.0, 0.0]));
        assert!(a.full > a.starts && a.thickest == 1.0 && b.starts < b.full && b.full == 100.0);
    }

    #[test]
    fn the_nearest_handle_is_taken_and_none_from_afar() {
        let grips = [Grip { slope: 0, full: false }, Grip { slope: 0, full: true }, Grip { slope: 1, full: false }];
        let places = [(grips[0], [0.0, 80.0]), (grips[1], [50.0, 40.0]), (grips[2], [50.0, 40.0])];
        assert_eq!(nearest(&places, [3.0, 78.0]), Some(grips[0]));
        assert_eq!(nearest(&places, [52.0, 41.0]), Some(grips[2]), "the one drawn over the other");
        assert_eq!(nearest(&places, [25.0, 60.0]), None);
    }

    #[test]
    fn a_curve_ends_at_a_round_distance_past_its_fog() {
        assert_eq!([700.0, 28.0, 190.0].map(round_past), [1000.0, 40.0, 300.0]);
        assert!(round_past(f32::NAN) >= 1.0);
    }
}
