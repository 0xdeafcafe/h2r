//! What is done to the ticked ones: a wheel with all of them on it, and
//! under it ready-made gradients, one for each group from dark to light
//! ([`super::lanes`]), what moves them all, what pulls them together, and
//! what is left alone.

use std::cell::Cell;

use dear_imgui_rs::{Key, MouseCursor, Ui};
use key_curves::{Curve, Ease, Key as Stop, Keyed};

use super::lanes::plain_ramp;
use super::shift::{BRIGHTEST, READY, Ramp, Stuff, Toward, ink};
use super::{Open, Own, Told, with};
use crate::theme;
use crate::ui::kit::bar;
use crate::ui::kit::button::{Button, Tone, tick};
use crate::ui::kit::colour::field::ColourField;
use crate::ui::kit::colour::value::{Colour, Kept, from_hsv, to_hsv};
use crate::ui::kit::colour::wheel;
use crate::ui::kit::field::{Change, Number};
use crate::ui::kit::form::{Property, Settings, band, band_with};
use crate::ui::kit::layout::{Area, Dock, Edge, Len, Pad, Stick, column};
use crate::ui::kit::tokens::size::TOOL;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{fill, line, text, tight, touch};
use crate::ui::kit::words::paragraph;

/// The floating window's height for it.
pub(super) const FLOATS: f32 = 420.0;
/// The wheel, and the room round it.
const RADIUS: f32 = 80.0;
const ROUND: f32 = 12.0;
/// How near a dot the pointer takes hold of it.
const NEAR: f32 = 7.0;
/// How far a gradient or a colour goes once one is picked.
const FAR: f32 = 0.6;
/// The gradients' names before their bars.
const NAME_W: f32 = 88.0;
/// The five looks in the colour pane and the six for textures, by their
/// existing preset IDs. The others are in the band's settings.
const SHOWN: [usize; 5] = [1, 4, 7, 8, 9];
const TEXTURES_SHOWN: [usize; 6] = [0, 2, 3, 6, 10, 11];

/// What the pointer has hold of on the wheel.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hand {
    /// All of them, from this hue and richness, with the bars as they were.
    All { from: [f32; 2], hue: f32, saturation: f32 },
    /// One, which goes alone.
    One(usize),
    /// The place they are pulled towards.
    Towards,
}

thread_local! {
    static HAND: Cell<Option<Hand>> = const { Cell::new(None) };
}

/// What is done to them, over the room a screen's pane has.
pub(crate) fn changes(ui: &Ui, room: [f32; 2]) {
    with(ui, |ui, o| o.changes(ui, room, false));
}

/// Ready-made gradient `n` for pictures of `stuff`, laid `how_far`, or far
/// enough to see.
pub(super) fn ready(n: usize, stuff: Stuff, how_far: f32) -> Ramp {
    let stops = READY.get(n).map_or(&[][..], |ready| ready.on(stuff));
    let stops = stops.iter().map(|(at, c)| ((at / BRIGHTEST) as f32, ink(*c))).collect();
    Ramp { stops, how_far: if how_far > 0.0 { how_far } else { FAR } }
}

/// `ramp` as its field edits it.
pub(super) fn curve(ramp: &Ramp) -> Keyed<[f32; 3]> {
    let keys: Vec<_> = ramp.stops.iter().map(|(at, c)| Stop::eased(f64::from(*at) * BRIGHTEST, *c, Ease::Linear)).collect();
    Curve::new(keys).map_or_else(|_| plain_ramp(), Keyed::Curve)
}

/// How far to turn and to enrich for a pull on the wheel from `from` to
/// `to`: the short way round.
fn pull(from: [f32; 2], to: [f32; 2]) -> [f32; 2] {
    let turn = (to[0] - from[0] + 0.5).rem_euclid(1.0) - 0.5;
    [turn * 360.0, to[1] - from[1]]
}

/// A bar of the form, with its mark. `usual` is where it does nothing.
#[allow(clippy::too_many_arguments)]
fn number(ui: &Ui, id: &str, tip: Tip<'_>, usual: f32, value: &mut f32, ends: [f32; 2], decimals: usize, unit: &str, off: Option<&str>) {
    let change = if *value == usual { Change::None } else { Change::Everywhere };
    let was = format!("{usual:.decimals$}{unit}");
    let row = Property { id, tip, change, was: &was, off, ..Property::default() };
    let hit = row.show(ui, |w, _| {
        // The middle is neutral even on an asymmetric scale such as Strength.
        let meter = if usual > ends[0] && usual < ends[1] {
            let half = if *value < usual { usual - ends[0] } else { ends[1] - usual };
            [usual - half, usual + half]
        } else {
            ends
        };
        Number::new(id, tip, w).ends(ends).step((ends[1] - ends[0]) / 200.0, decimals).unit(unit).off(off).show_meter(ui, value, Some(meter));
    });
    if hit.reset {
        *value = usual;
    }
}

/// [`number`] for a share, said in hundredths.
pub(super) fn share(ui: &Ui, id: &str, tip: Tip<'_>, value: &mut f32, least: f32, off: Option<&str>) {
    let mut hundredths = (*value * 100.0).round();
    let was = hundredths;
    number(ui, id, tip, 0.0, &mut hundredths, [least, 100.0], 0, "%", off);
    if hundredths != was {
        *value = hundredths / 100.0;
    }
}

/// A box of the form with its name before it, and what it means after.
fn flag(ui: &Ui, id: &str, tip: Tip<'_>, says: &str, on: &mut bool) {
    Property { id, tip, fixed: true, ..Property::default() }.show(ui, |w, _| {
        let [x, y] = ui.cursor_screen_pos();
        tick(ui, id, &tip, on, None);
        let left = size::CHECK + space::tab();
        text(ui, &theme::paint(), x + left, y, size::field(), (w - left).max(0.0), t::DIM, says);
    });
}

/// The colour they are pulled to, and how far, by these `names`.
fn toward(ui: &Ui, names: [&str; 2], toward: &mut Toward) {
    let tip = Tip::new(names[0], "The colour they are pulled to. A picture keeps its lights and darks");
    let change = if toward.how_far > 0.0 { Change::Everywhere } else { Change::None };
    let row = Property { id: "colour-many-towards", tip, change, was: "none", ..Property::default() };
    let mut picked = false;
    let hit = row.show(ui, |w, _| picked = ColourField::new("colour-many-toward", tip, w, Kept::Screen).show(ui, &mut toward.colour).changed);
    if picked && toward.how_far == 0.0 {
        toward.how_far = FAR;
    }
    if hit.reset {
        toward.how_far = 0.0;
    }
    share(ui, "colour-many-far", Tip::new(names[1], "From not at all to all the way"), &mut toward.how_far, 0.0, None);
}

fn keep_brightness(ui: &Ui, toward: &mut Toward) {
    let tip = Tip::new("Keep brightness", "Each stays as light as it was and only takes the colour");
    flag(ui, "colour-many-keeps", tip, "", &mut toward.keep_brightness);
}

impl Open {
    /// Answers what was pressed at the foot, if anything was.
    pub(super) fn changes(&mut self, ui: &Ui, room: [f32; 2], floating: bool) -> Option<Told> {
        let mut told = None;
        self.trying = None;
        let mut dock = Dock::new(ui, Area::here(ui, room));
        let foot_height = size::BUTTON + 2.0 * space::EDGE;
        // A floating window or Recolour keeps its actions in view while scrolling.
        let fixed_foot = (self.textures || floating).then(|| dock.cut(Edge::Bottom, Len::Is(foot_height)));
        dock.rest().scroll(ui, "##colour-many-changes", |body| {
            body.put(|_| {
                if !self.textures {
                    self.wheel_panel(ui);
                }
                self.bands(ui);
                if self.textures && self.band(ui, 6, "colour-many-wheel-fold", "Colour wheel") {
                    self.wheel_panel(ui);
                }
            });
            if fixed_foot.is_none() {
                body.band(foot_height, |area| told = self.foot(ui, area.pad(Pad::all(space::EDGE))));
            }
        });
        if let Some(foot) = fixed_foot {
            foot.pad(Pad::all(space::EDGE)).draw(ui, |area| told = self.foot(ui, area));
        }
        told
    }

    fn foot(&mut self, ui: &Ui, area: Area) -> Option<Told> {
        let mut told = None;
        let moved = self.moved();
        let off = (moved == 0).then_some("Nothing is changed");
        let noun = match (self.textures, moved) {
            (true, 1) => "copy", (true, _) => "copies", (false, 1) => "change", _ => "changes",
        };
        let words = format!("Keep {moved} {noun}");
        let back = Button::new("colour-many-back", "Put back", "Every one as it was").key(Bound::Own("Esc")).off(off);
        let keep = Button::new("colour-many-keep", &words, "Keeps the changes, as one step of Undo").tone(Tone::Primary).key(Bound::Own("Return")).off(off);
        let width = back.natural(ui) + space::WORD + keep.natural(ui);
        area.stick(Stick::Right, [width, size::BUTTON]).draw(ui, |_| {
            bar::action_group_spaced(ui, space::WORD, |row| {
                if row.show(back) {
                    self.put_back();
                }
                if row.show(keep) {
                    told = Some(Told::Keep);
                }
            });
        });
        told
    }

    fn wheel_panel(&mut self, ui: &Ui) {
        let side = 2.0 * RADIUS;
        column(ui, |body| body.inset(Pad { top: ROUND, bottom: space::EDGE, ..Pad::default() }, |body| {
            body.band(side, |area| area.stick(Stick::Top, [side; 2]).draw(ui, |wheel| self.wheel(ui, wheel.width())));
        }));
    }

    /// The wheel: a dot for each ticked one, with a line from where it was.
    fn wheel(&mut self, ui: &Ui, side: f32) {
        let tip = Tip::new("Every ticked colour", "Drag to turn them all. Drag a dot to move that one alone. With Shift they are pulled towards that place")
            .key(Bound::Own("Left, Right turn the hue. Up, Down lighter, darker"));
        let on = tight(ui, || touch(ui, "##colour-many-wheel", [side; 2], &tip));
        let radius = side * 0.5;
        let centre = [on.min[0] + radius, on.min[1] + radius];
        let r = (radius - 1.0).max(1.0);
        let wear = self.last.0.clone();
        let at = |c: Colour| {
            let [h, s, _] = to_hsv(c.shown);
            wheel::place(centre, r, [h, s])
        };
        let dots: Vec<_> = (0..self.items.len())
            .filter(|n| self.on[*n] || self.own[*n] != Own::With)
            .map(|n| (n, at(self.was(n)), self.to_be(n, &wear)))
            .collect();
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
        }
        let live = crate::ui::kit::touch::posed().is_none();
        let pointer = ui.io().mouse_pos();
        let here = wheel::of([pointer[0] - centre[0], pointer[1] - centre[1]], r, 0.0);
        if live && on.pressed {
            let far = |p: [f32; 2]| (p[0] - pointer[0]).hypot(p[1] - pointer[1]);
            // A picture is many colours: its dot goes with the others.
            let own = dots.iter().filter(|(n, ..)| !self.items[*n].picture && self.items[*n].off.is_none());
            let near = own.map(|(n, _, now)| (*n, far(at(*now)))).filter(|(_, d)| *d <= NEAR).min_by(|a, b| a.1.total_cmp(&b.1));
            HAND.set(Some(match near {
                _ if ui.io().key_shift() => Hand::Towards,
                Some((n, _)) => Hand::One(n),
                None => Hand::All { from: here, hue: self.shift.hue, saturation: self.shift.saturation },
            }));
        }
        if !on.held {
            HAND.set(None);
        } else if live && let Some(hand) = HAND.get() {
            self.steer(ui, hand, here);
        }
        self.arrows(ui, |key| on.key(ui, key));

        let dl = theme::paint();
        wheel::face(&dl, centre, r, 1.0);
        if matches!(HAND.get(), Some(Hand::Towards)) {
            let to = at(Colour::plain(wear.shift.toward.colour));
            dl.add_arc(to, 9.0, 0.0, std::f32::consts::TAU, crate::theme::ink(t::MARK_EDGE), 2.0);
        }
        for (n, from, now) in &dots {
            let to = at(*now);
            dl.add_line(*from, to, crate::theme::ink(t::MARK_EDGE)).thickness(1.5).build();
            dl.add_circle(*from, 3.0, wheel::whole(self.was(*n).shown)).build();
            dl.add_circle(*from, 3.0, crate::theme::ink(t::MARK_EDGE)).filled(false).build();
        }
        for (n, _, now) in &dots {
            let to = at(*now);
            wheel::spot(&dl, to, now.shown);
            if self.picked == Some(*n) {
                dl.add_arc(to, 8.0, 0.0, std::f32::consts::TAU, crate::theme::ink(t::ACCENT), 2.0);
            }
        }
        on.ring(ui, &dl, false);
    }

    /// The arrows: across turns the hue, up and down goes lighter and darker,
    /// with Shift a tenth as far.
    pub(super) fn arrows(&mut self, ui: &Ui, pressed: impl Fn(Key) -> bool) {
        let by = |more, less| f32::from(i8::from(pressed(more)) - i8::from(pressed(less))) * if ui.io().key_shift() { 0.1 } else { 1.0 };
        let (turn, light) = (by(Key::RightArrow, Key::LeftArrow), by(Key::UpArrow, Key::DownArrow));
        if turn != 0.0 {
            self.shift.hue = turned(self.shift.hue + 5.0 * turn);
        }
        if light != 0.0 {
            self.shift.brightness = (self.shift.brightness + 0.05 * light).clamp(-1.0, 1.0);
        }
    }

    fn steer(&mut self, ui: &Ui, hand: Hand, here: [f32; 2]) {
        match hand {
            Hand::All { from, hue, saturation } => {
                if !ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left) {
                    return;
                }
                let [turn, richer] = pull(from, here);
                (self.shift.hue, self.shift.saturation) = (turned(hue + turn).round(), (saturation + richer).clamp(-1.0, 1.0));
            }
            Hand::One(n) => {
                if !ui.is_mouse_dragging(dear_imgui_rs::MouseButton::Left) {
                    return;
                }
                let now = self.to_be(n, &self.wear(None));
                let [_, _, v] = to_hsv(now.shown);
                self.own[n] = Own::Colour(Colour { shown: from_hsv([here[0], here[1], v]), ..now });
            }
            Hand::Towards => {
                self.shift.toward.colour = from_hsv([here[0], here[1], 1.0]);
                if self.shift.toward.how_far == 0.0 {
                    self.shift.toward.how_far = FAR;
                }
            }
        }
    }

    fn band(&mut self, ui: &Ui, n: usize, id: &str, words: &str) -> bool {
        band(ui, id, words, "", &mut self.bands[n]);
        self.bands[n]
    }

    fn bands(&mut self, ui: &Ui) {
        if self.textures {
            self.ready_band(ui, &TEXTURES_SHOWN, false);
            self.ramps(ui);
            self.movement(ui);
            self.copies_band(ui);
        } else {
            self.pull_together(ui);
            self.movement(ui);
        }
        if self.band(ui, 3, "colour-many-leave", "Leave alone") {
            let left: Vec<&str> = self.items.iter().filter(|i| i.team).map(|i| i.name.as_str()).collect();
            let left = if left.is_empty() { "None of these is a team's".to_owned() } else { format!("These: {}", left.join(", ")) };
            let [greys, teams] = &mut self.leave;
            flag(ui, "colour-many-greys", Tip::new("Greys", "Leaves what has next to no colour as it is"), "", greys);
            let tip = Tip::new("Team colours", "Leaves what has red or blue in its name as it is: it tells the teams apart").note(&left);
            flag(ui, "colour-many-teams", tip, "red and blue stay", teams);
        }
        if !self.textures {
            self.ready_band(ui, &SHOWN, true);
            self.copies_band(ui);
        }
    }

    /// `shown` of the gradients, and the others in the band's settings.
    fn ready_band(&mut self, ui: &Ui, shown: &[usize], ramps: bool) {
        let mut open = self.bands[4];
        band_with(ui, "colour-many-ready", "Ready-made", "", &mut open, TOOL, || {
            Settings::popup(ui, "colour-many-more-gradients", || {
                for n in (0..READY.len()).filter(|n| !shown.contains(n)) {
                    self.ready(ui, n);
                }
                if ramps {
                    self.ramps(ui);
                }
            });
        });
        self.bands[4] = open;
        if open {
            column(ui, |body| {
                for n in shown {
                    body.put(|_| self.ready(ui, *n));
                }
                body.space(space::ICON);
            });
        }
    }

    fn copies_band(&mut self, ui: &Ui) {
        if let Some(words) = self.copies.clone().or_else(|| self.textures.then(|| "This level gets its own copies. Other levels keep their pictures.".to_owned()))
            && self.band(ui, 5, "colour-many-copies", "Copies")
        {
            ui.indent_by(space::EDGE);
            paragraph(ui, &words, t::LABEL, ui.content_region_avail()[0] - space::EDGE);
            ui.unindent_by(space::EDGE);
        }
    }

    fn ramps(&mut self, ui: &Ui) {
        if self.band(ui, 2, "colour-many-ramp", "Dark to light") {
            self.gradients(ui);
        }
    }

    fn movement(&mut self, ui: &Ui) {
        let ticked = |of: &dyn Fn(&super::Item) -> bool| self.items.iter().zip(&self.on).any(|(i, on)| *on && of(i));
        let colours = ticked(&|i| !i.picture);
        let strong = ticked(&|i| i.most > 1.0);
        let mut open = self.bands[1];
        band_with(ui, "colour-many-move", "Move them all", "", &mut open, TOOL, || {
            Settings::popup(ui, "colour-many-move-options", || {
                if self.textures {
                    keep_brightness(ui, &mut self.shift.toward);
                    return;
                }
                let off = (!colours).then_some("A picture is made warmer with Towards");
                share(ui, "colour-many-warm", Tip::new("Warmth", "Cooler as a clear sky, or warmer as a candle. Pictures take a colour from Towards"), &mut self.shift.warmth, -100.0, off);
            });
        });
        self.bands[1] = open;
        if open {
            let s = &mut self.shift;
            number(ui, "colour-many-hue", Tip::new("Hue", "Turns every one by the same, round the wheel"), 0.0, &mut s.hue, [-180.0, 180.0], 0, "\u{b0}", None);
            share(ui, "colour-many-rich", Tip::new("Rich", "Nearer to grey, or to the plain colour"), &mut s.saturation, -100.0, None);
            share(ui, "colour-many-light", Tip::new("Light", "Up to four times darker or lighter"), &mut s.brightness, -100.0, None);
            if self.textures {
                share(ui, "colour-many-contrast", Tip::new("Contrast", "The darks and the lights nearer to one grey, or further apart"), &mut s.contrast, -100.0, None);
                toward(ui, ["Tint", "Tint, how far"], &mut s.toward);
            } else {
                let off = (!strong).then_some("Tick a light: a painted colour stops at white");
                number(ui, "colour-many-strong", Tip::new("Strength", "How many times as strong the lights are"), 1.0, &mut s.strength, [0.0, 4.0], 2, "\u{d7}", off);
            }
        }
    }

    fn pull_together(&mut self, ui: &Ui) {
        if self.band(ui, 0, "colour-many-together", "Pull together") {
            toward(ui, ["Towards", "How far"], &mut self.shift.toward);
            keep_brightness(ui, &mut self.shift.toward);
        }
    }

    /// Under the pointer the level wears it; a press keeps it on.
    fn ready(&mut self, ui: &Ui, n: usize) {
        let (name, stops) = (READY[n].name, READY[n].all);
        let area = Area::here(ui, [ui.content_region_avail()[0], size::BAND]);
        let ([x, y], _) = area.corners();
        let w = area.width();
        let tip = Tip::new(name, "Sets the gradient of every group: leaves have one of their own. The ticked ones wear them while the pointer is here");
        let on = tight(ui, || touch(ui, &format!("##colour-many-ready-{n}"), [w, size::BAND], &tip));
        let dl = theme::paint();
        fill(&dl, on.min, on.max, on.ease(theme::FLAT_BUTTON, t::POPUP_HOVER, t::BUTTON_PRESS));
        text(ui, &dl, x + space::edge(), y, size::BAND, NAME_W, t::LABEL, name);
        let (a, b) = ([x + space::edge() + NAME_W + space::WORD, y + 5.0], [x + w - space::edge(), y + size::BAND - 5.0]);
        let place = |at: f64| a[0] + (b[0] - a[0]) * (at / BRIGHTEST) as f32;
        for pair in stops.windows(2) {
            dl.add_rect_across([place(pair[0].0), a[1]], [place(pair[1].0), b[1]], wheel::whole(ink(pair[0].1)), wheel::whole(ink(pair[1].1)));
        }
        line(&dl, a, b, t::FIELD_LINE);
        on.ring(ui, &dl, false);
        if on.clicked {
            self.wear_ready(n);
        } else if on.hovered && crate::ui::kit::touch::posed().is_none() && !ui.is_mouse_down(dear_imgui_rs::MouseButton::Left) {
            self.trying = Some(n);
        }
    }
}

/// Degrees from a half turn back to a half turn on.
fn turned(hue: f32) -> f32 {
    if (-180.0..=180.0).contains(&hue) { hue } else { (hue + 180.0).rem_euclid(360.0) - 180.0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pull_goes_the_short_way_round() {
        let [turn, richer] = pull([0.95, 0.2], [0.05, 0.7]);
        assert!((turn - 36.0).abs() < 1e-3 && (richer - 0.5).abs() < 1e-6);
        assert!((pull([0.05, 0.5], [0.95, 0.5])[0] + 36.0).abs() < 1e-3);
        assert_eq!((turned(180.0), turned(190.0), turned(-200.0)), (180.0, -170.0, 160.0));
    }

    /// The field gives back the stops it was given.
    #[test]
    fn a_ready_made_gradient_goes_into_the_field_and_out_the_same() {
        for n in 0..READY.len() {
            let ramp = ready(n, Stuff::Leaves, 0.0);
            assert_eq!(ramp.how_far, FAR);
            let back = Ramp::along(&curve(&ramp), FAR);
            assert_eq!(back.stops.len(), ramp.stops.len());
            assert!(back.stops.iter().zip(&ramp.stops).all(|(a, b)| (a.0 - b.0).abs() < 1e-6 && a.1 == b.1));
        }
        assert_eq!(ready(0, Stuff::Rock, 0.3).how_far, 0.3, "as far as it was set to go");
    }
}
