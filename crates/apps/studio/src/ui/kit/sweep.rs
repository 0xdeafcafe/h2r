//! Places one after another in a plane, each facing a way, seen from the
//! side: where a camera stands as the one it follows looks from straight
//! down to straight up. A place is picked and dragged, by the pointer or
//! the keys, and one more mark says where it is now between them. The page
//! gives the places and keeps which is picked; the part keeps only the
//! drag ([`Grip`]).

use dear_imgui_rs::{Key, MouseButton, Ui, sys};

use super::chart::Step;
use super::grid::popup_open;
use super::keys;
use super::plot::{round_step, stepped};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, line, text, touch};
use crate::theme;

/// How near to a place the pointer finds it.
const NEAR: f32 = 8.0;
/// How far a press goes before it drags.
const SLOP: f32 = 4.0;
/// How long the line is that says which way a place faces, and that of
/// where it is now.
const FACES: f32 = 18.0;
const NOW_FACES: f32 = 30.0;
const DOT: f32 = 4.0;
const PICKED: f32 = 5.5;
/// The room round the places, as a share of what they take.
const AIR: f32 = 1.25;
/// About how far apart the lines behind are.
const APART: f32 = 64.0;
/// How tall words on it are.
const WORDS: f32 = 14.0;
/// What an arrow moves a place, as a share of the step between two lines.
const NUDGE: f32 = 0.1;

/// One place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Place {
    /// To the right, and up.
    pub at: [f32; 2],
    /// Which way it faces: radians up from the right.
    pub faces: f32,
    /// Something is wrong with it.
    pub wrong: bool,
}

pub(crate) struct Sweep<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub does: &'a str,
    pub places: &'a [Place],
    /// Where it is now, on its way through them.
    pub now: Option<Place>,
    /// What stands at 0, 0.
    pub middle: &'a str,
    /// What is to the right, and what is up.
    pub ways: &'a str,
    /// A place in words, for its tooltip.
    pub said: &'a dyn Fn(usize) -> String,
}

/// What was done to a [`Sweep`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct SweepHit {
    pub touch: Touch,
    /// This place was picked, or none.
    pub picked: Option<Option<usize>>,
    /// A place was moved to here: every frame of a drag.
    pub moved: Option<(usize, [f32; 2])>,
    /// The move is over, and is one step.
    pub done: bool,
    /// Go this many steps on through them.
    pub turned: f32,
    /// The menu of the place that is picked is asked for.
    pub menu: Option<crate::ui::kit::popup_anchor::Rect>,
    /// It has the keyboard: the ring is on it, or it was pressed last.
    keys: bool,
}

impl SweepHit {
    /// A key pressed while the picture has the keyboard.
    pub(crate) fn key(&self, ui: &Ui, key: Key) -> bool {
        if self.touch.focused { self.touch.key(ui, key) } else { self.keys && ui.is_key_pressed(key) }
    }
}

/// A place held from its press to its release.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Held {
    index: usize,
    press: [f32; 2],
    /// From the pointer to the place, at the press.
    off: [f32; 2],
    /// What was seen at the press: it stays while the place moves, so the
    /// place stays under the pointer.
    view: View,
    moving: bool,
}

/// The place the pointer has hold of, and whether the picture was the last
/// thing pressed. The page keeps it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Grip {
    held: Option<Held>,
    /// Its keys work with no ring on it, until a press somewhere else.
    keys: bool,
}

/// Where the places are on the screen.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    /// The middle of the part, and what is there.
    mid: [f32; 2],
    centre: [f32; 2],
    /// Points of the screen to one of theirs.
    scale: f32,
}

impl View {
    /// All of `places` and 0, 0 between `a` and `b`, as large as they go.
    fn fit(places: &[Place], a: [f32; 2], b: [f32; 2]) -> View {
        let (mut lo, mut hi) = ([0.0f32; 2], [0.0f32; 2]);
        for p in places.iter().filter(|p| p.at.iter().all(|v| v.is_finite())) {
            for i in 0..2 {
                lo[i] = lo[i].min(p.at[i]);
                hi[i] = hi[i].max(p.at[i]);
            }
        }
        let scale = |i: usize| (b[i] - a[i]).max(1.0) / ((hi[i] - lo[i]) * AIR).max(1.0);
        View { mid: [0, 1].map(|i| (a[i] + b[i]) * 0.5), centre: [0, 1].map(|i| (lo[i] + hi[i]) * 0.5), scale: scale(0).min(scale(1)) }
    }

    fn screen(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.mid[0] + (x - self.centre[0]) * self.scale, self.mid[1] - (y - self.centre[1]) * self.scale]
    }

    /// [`Self::screen`]'s inverse.
    fn place(&self, [x, y]: [f32; 2]) -> [f32; 2] {
        [self.centre[0] + (x - self.mid[0]) / self.scale, self.centre[1] - (y - self.mid[1]) / self.scale]
    }

    fn near(&self, places: &[Place], mouse: [f32; 2]) -> Option<usize> {
        let far = |p: &Place| {
            let s = self.screen(p.at);
            (s[0] - mouse[0]).hypot(s[1] - mouse[1])
        };
        let all = places.iter().map(far).enumerate().filter(|(_, d)| *d <= NEAR);
        all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// From one line behind to the next.
    fn step(&self) -> f32 {
        round_step(APART / self.scale, 1.0)
    }
}

impl Held {
    fn new(view: View, places: &[Place], index: usize, mouse: [f32; 2]) -> Held {
        let s = view.screen(places[index].at);
        Held { index, press: mouse, off: [s[0] - mouse[0], s[1] - mouse[1]], view, moving: false }
    }

    /// Where the pointer has it, once it has gone far enough to be a drag.
    fn follow(&mut self, mouse: [f32; 2]) -> Option<[f32; 2]> {
        self.moving |= (mouse[0] - self.press[0]).hypot(mouse[1] - self.press[1]) >= SLOP;
        self.moving.then(|| self.view.place([mouse[0] + self.off[0], mouse[1] + self.off[1]]))
    }
}

impl Sweep<'_> {
    /// Draw it `size` big. `on` is the place picked.
    pub(crate) fn show(&self, ui: &Ui, size: [f32; 2], on: Option<usize>, grip: &mut Grip) -> SweepHit {
        let on = on.filter(|i| *i < self.places.len());
        let a = ui.cursor_screen_pos();
        let b = [a[0] + size[0], a[1] + size[1]];
        let view = grip.held.map_or_else(|| View::fit(self.places, a, b), |held| held.view);
        let mouse = ui.io().mouse_pos();
        let under = view.near(self.places, mouse);
        let said = under.map(|i| (self.said)(i)).unwrap_or_default();
        let tip = Tip::new(self.name, self.does).note(&said).key(Bound::Focused("Left, Right, Up, Down"));
        let part = touch(ui, &format!("##{}", self.id), size, &tip);
        let mut hit = SweepHit { touch: part, ..SweepHit::default() };
        if crate::ui::kit::touch::posed().is_none() {
            self.pointer(ui, &mut hit, view, under, on, grip);
            let free = !keys::steering() && !ui.io().want_text_input() && !popup_open(ui);
            hit.keys = part.focused || (grip.keys && free);
            self.keys(ui, &mut hit, view, on, grip.held.is_some());
        }
        self.paint(ui, view, a, b, on, under.filter(|_| part.hovered));
        part.ring(ui, &theme::paint(), false);
        hit
    }

    fn pointer(&self, ui: &Ui, hit: &mut SweepHit, view: View, under: Option<usize>, on: Option<usize>, grip: &mut Grip) {
        let part = hit.touch;
        let mouse = ui.io().mouse_pos();
        if ui.is_mouse_clicked(MouseButton::Left) && !popup_open(ui) {
            grip.keys = part.hovered;
        }
        let menu = if part.right_click(ui) {
            hit.picked = under.map(Some);
            under
        } else {
            on.filter(|_| part.menu_key(ui))
        };
        hit.menu = menu.map(|i| {
            let at = view.screen(self.places[i].at);
            crate::ui::kit::popup_anchor::Rect { min: at.map(|v| v - NEAR), max: at.map(|v| v + NEAR) }
        });
        if part.pressed {
            hit.picked = Some(under);
            grip.held = under.map(|i| Held::new(view, self.places, i, mouse));
        }
        if let Some(held) = &mut grip.held {
            if part.held && held.index < self.places.len() {
                hit.moved = held.follow(mouse).map(|at| (held.index, at));
            } else {
                hit.done = held.moving;
                grip.held = None;
            }
        }
        if part.hovered {
            // SAFETY: names the wheel's owner on the UI thread's context, so
            // the pane round it does not scroll as well.
            unsafe { sys::igSetKeyOwner(sys::ImGuiKey_MouseWheelY as sys::ImGuiKey, part.id, 0) };
            hit.turned = ui.io().mouse_wheel();
        }
    }

    /// Left and Right go from place to place, Up and Down on through them,
    /// and Shift with an arrow moves the one picked.
    fn keys(&self, ui: &Ui, hit: &mut SweepHit, view: View, on: Option<usize>, held: bool) {
        let shift = ui.io().key_shift();
        for (key, way) in [(Key::LeftArrow, [-1.0, 0.0]), (Key::RightArrow, [1.0, 0.0]), (Key::UpArrow, [0.0, 1.0]), (Key::DownArrow, [0.0, -1.0])] {
            if !hit.key(ui, key) || held {
                continue;
            }
            match on {
                Some(i) if shift => {
                    let by = view.step() * NUDGE;
                    let from = self.places[i].at;
                    hit.moved = Some((i, [from[0] + way[0] * by, from[1] + way[1] * by]));
                    hit.done = true;
                }
                _ if way[1] != 0.0 => hit.turned = way[1],
                _ => hit.picked = stepped(self.places.len(), on, Step::By(way[0] as isize)).map(Some),
            }
        }
        for (key, to) in [(Key::Home, Step::First), (Key::End, Step::Last)] {
            if hit.key(ui, key) && !held {
                hit.picked = stepped(self.places.len(), on, to).map(Some);
            }
        }
    }

    fn paint(&self, ui: &Ui, view: View, a: [f32; 2], b: [f32; 2], on: Option<usize>, under: Option<usize>) {
        let dl = theme::paint();
        fill(&dl, a, b, t::WELL);
        let _in = dl.clip(a, b);
        behind(ui, view, a, b);
        let middle = view.screen([0.0, 0.0]);
        for by in [[6.0, 0.0], [0.0, 6.0]] {
            dl.add_line([middle[0] - by[0], middle[1] - by[1]], [middle[0] + by[0], middle[1] + by[1]], crate::theme::ink(t::WARN)).thickness(2.0).build();
        }
        text(ui, &dl, middle[0] + space::ICON + 4.0, middle[1] + 2.0, WORDS, 200.0, t::DIM, self.middle);

        let ats: Vec<[f32; 2]> = self.places.iter().map(|p| view.screen(p.at)).collect();
        for pair in ats.windows(2) {
            dl.add_line(pair[0], pair[1], crate::theme::ink(t::ACCENT)).thickness(2.0).build();
        }
        let ahead = |at: [f32; 2], faces: f32, long: f32| [at[0] + faces.cos() * long, at[1] - faces.sin() * long];
        for (i, (p, at)) in self.places.iter().zip(&ats).enumerate() {
            let picked = on == Some(i);
            let ink = match (p.wrong, picked, under == Some(i)) {
                (true, ..) => t::ERROR,
                (_, true, _) => t::TEXT,
                (_, _, true) => t::ACCENT_HOVER,
                _ => t::ACCENT,
            };
            dl.add_line(*at, ahead(*at, p.faces, FACES), crate::theme::ink(ink)).thickness(if picked { 2.0 } else { 1.0 }).build();
            dl.add_circle(*at, if picked { PICKED } else { DOT }, crate::theme::ink(ink)).filled(true).build();
            text(ui, &dl, at[0] + 7.0, at[1] - 16.0, WORDS, 40.0, if picked { t::TEXT } else { t::DIM }, &i.to_string());
        }
        if let Some(now) = self.now {
            let at = view.screen(now.at);
            dl.add_line(at, ahead(at, now.faces, NOW_FACES), crate::theme::ink(t::OK)).thickness(2.0).build();
            dl.add_circle(at, DOT, crate::theme::ink(t::OK)).build();
        }
        text(ui, &dl, a[0] + space::EDGE, a[1], size::ROW, b[0] - a[0] - 2.0 * space::EDGE, t::DIM, self.ways);
        line(&dl, a, b, t::LINE);
    }
}

/// Place `i` from the top left of a part `size` big, for a test's pointer.
#[cfg(test)]
pub(crate) fn spot(places: &[Place], size: [f32; 2], i: usize) -> [f32; 2] {
    View::fit(places, [0.0; 2], size).screen(places[i].at)
}

/// The lines behind the places, each with how far it is from 0.
fn behind(ui: &Ui, view: View, a: [f32; 2], b: [f32; 2]) {
    let dl = theme::paint();
    let step = view.step();
    let places = if step >= 1.0 { 0 } else { (-step.log10()).ceil() as usize };
    let (from, to) = (view.place([a[0], b[1]]), view.place([b[0], a[1]]));
    for axis in 0..2 {
        let first = (from[axis] / step).ceil() as i32;
        for n in (first..).take_while(|n| *n as f32 * step <= to[axis]).take(64) {
            let v = n as f32 * step;
            let at = view.screen([v, v])[axis].round();
            let ink = theme::faded(t::LINE, if n == 0 { 1.0 } else { 0.5 });
            let words = crate::ui::kit::number::fixed(v, places);
            if axis == 0 {
                fill(&dl, [at, a[1]], [at + 1.0, b[1]], ink);
                text(ui, &dl, at + space::ICON, b[1] - WORDS - 2.0, WORDS, APART, t::DIM, &words);
            } else {
                fill(&dl, [a[0], at], [b[0], at + 1.0], ink);
                text(ui, &dl, a[0] + space::EDGE, at - WORDS, WORDS, APART, t::DIM, &words);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places() -> Vec<Place> {
        [[0.5, 2.0], [-2.0, 1.0], [0.0, -1.0]].map(|at| Place { at, ..Place::default() }).to_vec()
    }

    fn view() -> View {
        View::fit(&places(), [0.0, 0.0], [400.0, 300.0])
    }

    #[test]
    fn every_place_and_the_middle_are_in_sight_and_come_back() {
        let v = view();
        for at in places().iter().map(|p| p.at).chain([[0.0, 0.0]]) {
            let [x, y] = v.screen(at);
            assert!((0.0..=400.0).contains(&x) && (0.0..=300.0).contains(&y), "{at:?} at {x}, {y}");
            let back = v.place([x, y]);
            assert!((back[0] - at[0]).abs() < 1e-4 && (back[1] - at[1]).abs() < 1e-4);
        }
        assert!(v.screen([0.0, 1.0])[1] < v.screen([0.0, 0.0])[1], "up is up");
        // Nothing to fit, and a value that is no number, still have a view.
        assert!(View::fit(&[], [0.0; 2], [400.0, 300.0]).scale > 0.0);
        let odd = [Place { at: [f32::NAN, 1.0], ..Place::default() }];
        assert!(View::fit(&odd, [0.0; 2], [400.0, 300.0]).scale.is_finite());
    }

    #[test]
    fn the_pointer_finds_the_nearest_place_and_none_far_off() {
        let (v, all) = (view(), places());
        let s = v.screen(all[1].at);
        assert_eq!(v.near(&all, [s[0] + 3.0, s[1]]), Some(1));
        assert_eq!(v.near(&all, [s[0] + 30.0, s[1]]), None);
    }

    #[test]
    fn a_press_drags_only_once_it_has_gone_far_enough() {
        let (v, all) = (view(), places());
        let s = v.screen(all[1].at);
        let mut held = Held::new(v, &all, 1, [s[0] + 2.0, s[1]]);
        assert_eq!(held.follow([s[0] + 4.0, s[1] + 1.0]), None, "a tremble moves nothing");
        let at = held.follow([s[0] + 32.0, s[1] - 10.0]).unwrap();
        let want = v.place([s[0] + 30.0, s[1] - 10.0]);
        assert!((at[0] - want[0]).abs() < 1e-4 && (at[1] - want[1]).abs() < 1e-4, "from where the pointer took it");
        assert!(held.follow([s[0] + 2.0, s[1]]).is_some(), "and it can go back to where it was");
    }
}
