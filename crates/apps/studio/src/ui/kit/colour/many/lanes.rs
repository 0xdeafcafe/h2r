//! Dark to light: a gradient for each group of pictures, and one for the
//! colours, so that leaves can turn while the rock behind them stays. A row
//! has what the ticked ones are from dark to light beside what they are to
//! be, and the row last used has how much of them is that dark under it.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};
use key_curves::{Curve, Ease, Key as Stop, Keyed};

use super::changes::{curve, ready, share};
use super::shift::{BRIGHTEST, Ramp, STOPS, Shift, Stuff, luminance};
use super::{Item, Open};
use crate::theme::{self, Paint};
use crate::ui::kit::colour::field::ColourField;
use crate::ui::kit::colour::gradient::{self, Along, Gradient};
use crate::ui::kit::colour::picker::{self, Of};
use crate::ui::kit::colour::stops::{self, Past};
use crate::ui::kit::colour::strip::{Laid, Strip};
use crate::ui::kit::colour::value::{Kept, display};
use crate::ui::kit::colour::wheel::whole;
use crate::ui::kit::icon::{self, Icon};
use crate::ui::kit::form::Property;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{end_at, fill, line, mid, over, text, tight, touch};

/// The lane of what is no picture.
const COLOURS: &str = "Colours";
/// How fine the lightness of a picture is counted.
const HILLS: usize = 32;
/// Less than this share of a picture is no part of its gradient.
const FEW: f32 = 0.004;
/// Stops made out of a picture, at the most.
const MADE: usize = 5;
/// A row, its name, and the hills under the rows.
const ROW: f32 = 24.0;
const NAME_W: f32 = 76.0;
const TEXTURE_NAME_W: f32 = 52.0;
const TEXTURE_LANE_BAR: f32 = 92.0;
const TEXTURE_LANE_H: f32 = 12.0;
const HILLS_H: f32 = 52.0;
const DETAIL_INSET: f32 = 12.0;
const DETAIL_H: f32 = 104.0;
const RAMP_H: f32 = 22.0;
const STOP_SIZE: [f32; 2] = [12.0, 18.0];
const STOP_TIP: f32 = 6.0;
/// How near a stop takes hold, and how far off the strip lets it go.
const STOP_NEAR: f32 = 8.0;
const STOP_OFF: f32 = 36.0;
const LIGHTNESS: Along<'static> = Along { name: "Lightness", ends: [0.0, BRIGHTEST], unit: "%", step: 1.0, decimals: 0, clock: false };
/// Pieces a bar is painted in.
const PIECES: usize = 16;

/// A stop that is dragged: how far from its place it was taken, and whether
/// it has moved.
#[derive(Clone, Copy)]
struct Held {
    off: f32,
    moved: bool,
}

thread_local! {
    static HELD: Cell<Option<Held>> = const { Cell::new(None) };
}

/// A picture's colours by how light they are.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Tones {
    /// How much is that light, all of it 1.
    hills: [f32; HILLS],
    /// That much of the colour there.
    sums: [[f32; 3]; HILLS],
}

impl Tones {
    /// Of a picture's pixels.
    pub(crate) fn of(pixels: impl Iterator<Item = [u8; 3]>) -> Self {
        let (mut out, mut many) = (Self::default(), 0.0f32);
        for p in pixels {
            out.add(p.map(|v| f32::from(v) / 255.0), 1.0);
            many += 1.0;
        }
        if many > 0.0 {
            out.hills.iter_mut().for_each(|h| *h /= many);
            out.sums.iter_mut().flatten().for_each(|s| *s /= many);
        }
        out
    }

    fn add(&mut self, c: [f32; 3], much: f32) {
        let n = ((display(luminance(c)) * HILLS as f32) as usize).min(HILLS - 1);
        self.hills[n] += much;
        for (sum, v) in self.sums[n].iter_mut().zip(c) {
            *sum += v * much;
        }
    }

    fn join(&mut self, other: &Tones) {
        self.hills.iter_mut().zip(other.hills).for_each(|(a, b)| *a += b);
        self.sums.iter_mut().flatten().zip(other.sums.iter().flatten()).for_each(|(a, b)| *a += b);
    }

    /// Its own colours as a gradient; black to white with next to none.
    fn gradient(&self) -> Keyed<[f32; 3]> {
        let all: f32 = self.hills.iter().sum();
        let there: Vec<usize> = (0..HILLS).filter(|n| self.hills[*n] > all * FEW).collect();
        if there.len() < 2 {
            return plain_ramp();
        }
        let mut picks: Vec<usize> = (0..MADE).map(|k| there[k * (there.len() - 1) / (MADE - 1)]).collect();
        picks.dedup();
        let stop = |n: usize| Stop::eased((n as f64 + 0.5) / HILLS as f64 * BRIGHTEST, self.sums[n].map(|s| s / self.hills[n]), Ease::Linear);
        Curve::new(picks.into_iter().map(stop).collect()).map_or_else(|_| plain_ramp(), Keyed::Curve)
    }
}

/// Black to white: laid all the way it is the brightness alone.
pub(super) fn plain_ramp() -> Keyed<[f32; 3]> {
    let keys = [(0.0, [0.0; 3]), (BRIGHTEST, [1.0; 3])].map(|(at, c)| Stop::eased(at, c, Ease::Linear));
    Curve::new(keys.to_vec()).map_or(Keyed::Fixed([1.0; 3]), Keyed::Curve)
}

/// One group's gradient.
#[derive(Clone, Debug)]
pub(super) struct Lane {
    pub name: String,
    stuff: Stuff,
    /// None until one is made: the bar has the group's own colours.
    ramp: Option<Keyed<[f32; 3]>>,
    far: f32,
    detail_stop: usize,
}

impl Lane {
    pub(super) fn clear(&mut self) {
        (self.ramp, self.far) = (None, 0.0);
        self.detail_stop = 0;
    }

    pub(super) fn laid(&self) -> Ramp {
        self.ramp.as_ref().filter(|_| self.far > 0.0).map_or_else(Ramp::default, |k| Ramp::along(k, self.far))
    }

    fn wear(&mut self, ramp: &Ramp) {
        (self.ramp, self.far) = (Some(curve(ramp)), ramp.how_far);
        self.detail_stop = 0;
    }

    fn edit(&mut self, ramp: Keyed<[f32; 3]>) {
        self.ramp = Some(ramp);
        if self.far == 0.0 {
            self.far = 1.0;
        }
    }
}

/// What is done to the ticked ones: the same to all, but for the gradient
/// of each one's lane.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Wear {
    pub shift: Shift,
    ramps: Vec<(String, Ramp)>,
}

impl Wear {
    /// What is done to `item`.
    pub(super) fn of(&self, item: &Item) -> Shift {
        let name = lane_of(item);
        let ramp = self.ramps.iter().find(|(n, _)| n == name).map(|(_, ramp)| ramp.clone()).unwrap_or_default();
        Shift { ramp, ..self.shift.clone() }
    }
}

fn lane_of(item: &Item) -> &str {
    if item.picture { &item.group } else { COLOURS }
}

/// `k` over `a`..`b`.
fn bar(dl: &Paint, a: [f32; 2], b: [f32; 2], k: &Keyed<[f32; 3]>) {
    let part = |n: usize| n as f32 / PIECES as f32;
    let ink = |n: usize| whole(k.at(f64::from(part(n)) * BRIGHTEST));
    let x = |n: usize| a[0] + (b[0] - a[0]) * part(n);
    for n in 0..PIECES {
        dl.add_rect_across([x(n), a[1]], [x(n + 1), b[1]], ink(n), ink(n + 1));
    }
    line(dl, a, b, t::FIELD_LINE);
}

impl Open {
    /// Every group of the sheet has a lane.
    pub(super) fn lanes_follow(&mut self) {
        for item in &self.items {
            let name = lane_of(item);
            if !self.lanes.iter().any(|l| l.name == name) {
                self.lanes.push(Lane { name: name.to_owned(), stuff: item.stuff, ramp: None, far: 0.0, detail_stop: 0 });
            }
        }
        // The new ones do nothing yet: that is not to be told.
        self.last.0 = self.worn();
    }

    /// What is done to them, with ready-made gradients `trying` in place of
    /// theirs.
    pub(super) fn wear(&self, trying: Option<usize>) -> Wear {
        let laid = |l: &Lane| trying.map_or_else(|| l.laid(), |n| ready(n, l.stuff, l.far));
        Wear { shift: self.shift.clone(), ramps: self.lanes.iter().map(|l| (l.name.clone(), laid(l))).collect() }
    }

    /// Every lane gets its own of ready-made `n`.
    pub(super) fn wear_ready(&mut self, n: usize) {
        for lane in &mut self.lanes {
            lane.wear(&ready(n, lane.stuff, lane.far));
        }
    }

    /// The bars set to what a picture was recoloured with.
    pub(super) fn take_up(&mut self, mut kept: Shift) {
        let ramp = std::mem::take(&mut kept.ramp);
        for lane in &mut self.lanes {
            if ramp.stops.is_empty() { lane.clear() } else { lane.wear(&ramp) }
        }
        self.shift = kept;
    }

    /// The colours of the ticked ones in lane `n`; none with none ticked.
    fn lane_tones(&self, n: usize) -> Option<Tones> {
        let name = &self.lanes[n].name;
        let mut out = None;
        for (item, _) in self.items.iter().zip(&self.on).filter(|(i, on)| **on && i.off.is_none() && lane_of(i) == name) {
            let tones = out.get_or_insert_with(Tones::default);
            match &item.tones {
                Some(own) => tones.join(own),
                None => tones.add(item.colour.shown, 1.0),
            }
        }
        out
    }

    /// A new stop in the gradient of the row last used.
    pub(super) fn add_stop(&mut self) {
        if let Some(tones) = self.lanes.get(self.lane).and_then(|_| self.lane_tones(self.lane)) {
            self.lanes[self.lane].add_stop(&tones);
        }
    }

    /// The rows, and the hills under the one last used.
    pub(super) fn gradients(&mut self, ui: &Ui) {
        let [x, y] = ui.cursor_screen_pos();
        let left = x + space::edge();
        let room = ui.content_region_avail()[0];
        let wide = (room - 2.0 * space::edge()).max(1.0);
        let rows: Vec<(usize, Tones)> = (0..self.lanes.len()).filter_map(|n| Some((n, self.lane_tones(n)?))).collect();
        let Some(first) = rows.first().map(|(n, _)| *n) else {
            text(ui, &theme::paint(), left, y, ROW, wide, t::DIM, "Tick something to lay a gradient over it");
            end_at(ui, [x, y + ROW]);
            return;
        };
        if !rows.iter().any(|(n, _)| *n == self.lane) {
            self.lane = first;
        }
        let arrow = size::ICON + 2.0 * space::icon();
        let name_w = if self.textures { TEXTURE_NAME_W } else { NAME_W };
        let long = ((wide - name_w - arrow) * 0.5).floor().max(1.0);
        let long = if self.textures { long.min(TEXTURE_LANE_BAR) } else { long };
        for (i, (n, tones)) in rows.iter().enumerate() {
            let y = y + i as f32 * ROW;
            let selected = self.lane_row(ui, *n, tones, [left, y], long);
            if selected || (ui.is_mouse_clicked(MouseButton::Left) && over(ui, [left, y], [left + wide, y + ROW]) && crate::ui::kit::touch::posed().is_none()) {
                self.lane = *n;
            }
        }
        // The loop can only select a lane with a row.
        let selected = self.lane;
        let Some((_, tones)) = rows.iter().find(|(n, _)| *n == selected) else { return };
        let y = y + rows.len() as f32 * ROW;
        if self.textures {
            let left = x + DETAIL_INSET;
            let top = y + space::EDGE;
            let wide = (room - 2.0 * DETAIL_INSET).max(1.0);
            self.hills(ui, tones, [left, top], wide);
            self.lanes[selected].detail(ui, selected, tones, [left, top + HILLS_H], wide);
            end_at(ui, [x, top + DETAIL_H]);
            self.lanes[selected].stop_colour(ui, tones);
        } else {
            let top = y + space::icon();
            self.hills(ui, tones, [left, top], wide);
            end_at(ui, [x, top + HILLS_H + space::icon()]);
        }
        let lane = &mut self.lanes[selected];
        let mut far = lane.far;
        let name = format!("How far, {}", lane.name);
        share(ui, "colour-many-ramp-far", Tip::new("How far", "From not at all to these colours alone").note(&name), &mut far, 0.0, None);
        if far > 0.0 && lane.ramp.is_none() {
            lane.ramp = Some(tones.gradient());
        }
        lane.far = far;
    }

    /// What lane `n` is, and beside it what it is to be.
    fn lane_row(&mut self, ui: &Ui, n: usize, tones: &Tones, [x, y]: [f32; 2], long: f32) -> bool {
        let on = self.lane == n;
        let name_w = if self.textures { TEXTURE_NAME_W } else { NAME_W };
        let high = if self.textures { TEXTURE_LANE_H } else { ROW - 10.0 };
        let lane = &mut self.lanes[n];
        let own = tones.gradient();
        let dl = theme::paint();
        let bars = x + name_w;
        let does = "What the ticked ones are, from the darkest to the lightest. Press it for how much of them is that dark";
        ui.set_cursor_screen_pos([x, y]);
        let was = tight(ui, || touch(ui, &format!("##colour-many-lane-{n}"), [name_w + long, ROW], &Tip::new(&lane.name, does)));
        text(ui, &dl, x, y, ROW, name_w - space::icon(), if on { t::TEXT } else { was.ease(t::LABEL, t::TEXT, t::TEXT) }, &lane.name);
        let top = mid(y, ROW, high);
        bar(&dl, [bars, top], [bars + long, top + high], &own);
        was.ring(ui, &dl, false);
        icon::draw(ui, Icon::Forward, [bars + long + space::icon(), mid(y, ROW, size::ICON)]);
        ui.set_cursor_screen_pos([bars + long + size::ICON + 2.0 * space::icon(), mid(y, ROW, size::field())]);
        let tip = Tip::new(&lane.name, "What the darkest, the lightest and those between become. Drag it on to another row to give that the same");
        let id = format!("colour-many-gradient-{n}");
        let mut ramp = lane.ramp.clone().unwrap_or(own);
        let changed = (Gradient { along: LIGHTNESS, ..Gradient::new(&id, tip, long) }).show(ui, &mut ramp).changed;
        if changed {
            lane.edit(ramp);
        }
        ui.set_cursor_screen_pos([x, y + ROW]);
        was.clicked || changed
    }

    /// How much of the ticked ones is how light, each place in the colour
    /// it becomes.
    fn hills(&self, ui: &Ui, tones: &Tones, [x, y]: [f32; 2], wide: f32) {
        let lane = &self.lanes[self.lane];
        let own = tones.gradient();
        let ramp = lane.ramp.as_ref().unwrap_or(&own);
        let dl = theme::paint();
        let (a, b) = ([x, y], [x + wide, y + HILLS_H]);
        ui.set_cursor_screen_pos(a);
        let tip = Tip::new(&lane.name, "How much of the ticked ones is how light: dark at the left, light at the right");
        let on = tight(ui, || touch(ui, "##colour-many-hills", [wide, HILLS_H], &tip));
        fill(&dl, a, b, t::WELL);
        let most = tones.hills.iter().copied().fold(0.0, f32::max).max(1e-6);
        let each = wide / HILLS as f32;
        for (n, hill) in tones.hills.iter().enumerate().filter(|(_, h)| **h > 0.0) {
            let left = x + n as f32 * each;
            let tall = ((HILLS_H - 6.0) * hill / most).max(1.0);
            let right = left + each - 1.0_f32.min(each * 0.25);
            let ink = if self.textures { t::DIM } else { whole(ramp.at((n as f64 + 0.5) / HILLS as f64 * BRIGHTEST)) };
            // The darkest would not be seen on the pane.
            fill(&dl, [left, b[1] - tall - 1.0], [right, b[1]], t::DIM);
            fill(&dl, [left, b[1] - tall], [right, b[1]], ink);
        }
        line(&dl, a, b, t::FIELD_LINE);
        on.ring(ui, &dl, false);
    }
}

impl Lane {
    /// Full-width ramp and stop strip in the Textures histogram. Editing
    /// goes through the same stop picker as the compact lane fields.
    fn detail(&mut self, ui: &Ui, n: usize, tones: &Tones, [x, y]: [f32; 2], width: f32) {
        let ramp = self.ramp.clone().unwrap_or_else(|| tones.gradient());
        let mut keys = stops::out_of(&ramp);
        let past = Past::of(&keys, &LIGHTNESS, |at| stops::raw(&ramp.at(at)));
        let laid = Laid { along: LIGHTNESS, kept: Kept::Screen, most: 1.0, sheer: false, fixed: false };
        let name = &self.name;
        let tip = Tip::new(name, "Drag a stop along it, or off it to take it out. Press one for its colour and place").key(Bound::Own("Arrows move the stop, + adds one"));
        ui.set_cursor_screen_pos([x, y]);
        let id = format!("##colour-many-ramp-detail-{n}");
        let on = tight(ui, || touch(ui, &id, [width, DETAIL_H - HILLS_H], &tip));
        let of = Of { id: on.id, name, kept: laid.kept, most: laid.most, sheer: laid.sheer, off: None };
        let list = format!("{id}-picker");
        let mut changed = picker::follow_stops(ui, &of, laid, &mut keys, past.clone());
        let live = crate::ui::kit::touch::posed().is_none();
        let [mx, my] = ui.io().mouse_pos();
        let there = |mx: f32| LIGHTNESS.at(f64::from((mx - x) / width));
        if live && on.pressed {
            self.detail_stop = stops::nearest(&keys, there(mx));
            let off = stops::place(&keys, self.detail_stop).map_or(f32::MAX, |at| mx - x - LIGHTNESS.share(at) * width);
            HELD.set((off.abs() <= STOP_NEAR).then_some(Held { off, moved: false }));
        }
        let mut went = false;
        if on.held {
            if let Some(held) = HELD.get().filter(|_| live && ui.is_mouse_dragging(MouseButton::Left)) {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                let to = there(mx - held.off);
                if stops::place(&keys, self.detail_stop) != Some(to)
                    && let Some(n) = stops::moved(&mut keys, &LIGHTNESS, self.detail_stop, to)
                {
                    (self.detail_stop, changed) = (n, true);
                }
                HELD.set(Some(Held { moved: true, ..held }));
            }
        } else if let Some(held) = HELD.take() {
            went = held.moved;
            let off = my < on.min[1] - STOP_OFF || my > on.max[1] + STOP_OFF;
            if held.moved && off && stops::taken(&mut keys, self.detail_stop) {
                (self.detail_stop, changed) = (self.detail_stop.saturating_sub(1), true);
            }
        }
        let by = f64::from(i8::from(on.key(ui, Key::RightArrow)) - i8::from(on.key(ui, Key::LeftArrow)));
        let by = by * if ui.io().key_shift() { 10.0 } else { 1.0 };
        if by != 0.0
            && let Some(at) = stops::place(&keys, self.detail_stop)
            && let Some(n) = stops::moved(&mut keys, &LIGHTNESS, self.detail_stop, at + by * LIGHTNESS.step)
        {
            (self.detail_stop, changed) = (n, true);
        }
        if live && !went && (on.clicked || picker::passes(ui, on.id)) {
            picker::open_stops(ui, &list, &of, &on, Strip::new(laid, &keys, past.clone(), self.detail_stop));
        }
        changed |= picker::popup_stops(ui, &list, &of, &on, &mut keys);
        self.detail_stop = self.detail_stop.min(stops::count(&keys).saturating_sub(1));
        let dl = theme::paint();
        let b = [x + width, y + RAMP_H];
        gradient::paint(&dl, [x, y], b, &LIGHTNESS, laid.kept, &keys, |at| past.at(&keys, &LIGHTNESS, at));
        line(&dl, [x, y], b, t::FIELD_LINE);
        let order = (0..stops::count(&keys)).filter(|n| *n != self.detail_stop).chain(std::iter::once(self.detail_stop));
        for n in order {
            let Some(at) = stops::place(&keys, n) else { continue };
            let x = x + LIGHTNESS.share(at) * width;
            let y = b[1] + 2.0;
            let half = STOP_SIZE[0] * 0.5;
            let shape = |inset: f32| [
                [x, y + inset],
                [x + half - inset, y + STOP_TIP + inset],
                [x + half - inset, y + STOP_SIZE[1] - inset],
                [x - half + inset, y + STOP_SIZE[1] - inset],
                [x - half + inset, y + STOP_TIP + inset],
            ];
            let selected = n == self.detail_stop;
            dl.add_poly(&shape(0.0), theme::ink(if selected { t::TEXT } else { t::LABEL }));
            let colour = laid.kept.read(stops::value(&keys, n)).ink();
            dl.add_poly(&shape(if selected { 2.0 } else { 1.0 }), theme::value_ink(colour));
        }
        on.ring(ui, &dl, false);
        if changed {
            self.edit(stops::back(&ramp, &keys));
        }
    }

    /// The colour of the stop that is picked.
    fn stop_colour(&mut self, ui: &Ui, tones: &Tones) {
        let ramp = self.ramp.clone().unwrap_or_else(|| tones.gradient());
        let mut keys = stops::out_of(&ramp);
        let [r, g, b, a] = stops::value(&keys, self.detail_stop);
        let mut colour = [r, g, b];
        let tip = Tip::new("Colour", "The colour of the stop that is picked");
        let row = Property { id: "colour-many-stop", tip, fixed: true, ..Property::default() };
        let mut picked = false;
        row.show(ui, |w, _| picked = ColourField::new("colour-many-stop-colour", tip, w, Kept::Screen).show(ui, &mut colour).changed);
        let [r, g, b] = colour;
        if picked && stops::set_value(&mut keys, self.detail_stop, [r, g, b, a]) {
            self.edit(stops::back(&ramp, &keys));
        }
    }

    /// A stop after the one that is picked, in the colour that is there.
    fn add_stop(&mut self, tones: &Tones) {
        let ramp = self.ramp.clone().unwrap_or_else(|| tones.gradient());
        let mut keys = stops::out_of(&ramp);
        if stops::count(&keys) >= STOPS {
            return;
        }
        let at = stops::room_after(&keys, &LIGHTNESS, self.detail_stop);
        if let Some(n) = stops::put(&mut keys, &LIGHTNESS, at, stops::raw(&ramp.at(at))) {
            self.detail_stop = n;
            self.edit(stops::back(&ramp, &keys));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_s_gradient_goes_through_its_own_colours() {
        let (dark, light) = ([20u8, 30, 60], [230u8, 220, 180]);
        let tones = Tones::of((0..400).map(|n| if n < 300 { dark } else { light }));
        assert!((tones.hills.iter().sum::<f32>() - 1.0).abs() < 1e-3);
        let Keyed::Curve(k) = tones.gradient() else { panic!() };
        let ends = [k.keys()[0].value, k.keys()[k.keys().len() - 1].value];
        for (end, want) in ends.into_iter().zip([dark, light]) {
            assert!(end.into_iter().zip(want).all(|(a, b)| (a * 255.0 - f32::from(b)).abs() < 0.5), "{end:?}");
        }
        assert!(k.keys()[0].at < k.keys()[1].at);
        let one = Tones::of(std::iter::repeat_n([90; 3], 9));
        assert_eq!(one.gradient(), plain_ramp(), "one colour is no gradient");
        assert_eq!(Tones::of(std::iter::empty()).gradient(), plain_ramp());
    }

    #[test]
    fn a_lane_does_nothing_until_it_goes_somewhere() {
        let mut lane = Lane { name: "Rock".into(), stuff: Stuff::Rock, ramp: Some(plain_ramp()), far: 0.0, detail_stop: 0 };
        assert_eq!(lane.laid(), Ramp::default());
        lane.wear(&ready(0, lane.stuff, 0.0));
        assert_eq!(lane.laid().stops, ready(0, Stuff::Rock, 0.0).stops);
        lane.clear();
        assert_eq!(lane.laid(), Ramp::default());
        let tones = Tones::default();
        lane.add_stop(&tones);
        assert_eq!((lane.detail_stop, lane.laid().stops.len()), (1, 3), "a stop between the two of black to white");
    }
}
