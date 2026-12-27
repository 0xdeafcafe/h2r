//! Taking hold of a piece on its picture: the box round it, and what a drag
//! of that, of a corner or of beside one does. Places are in the pixels of
//! the picture.

use dear_imgui_rs::Ui;
use geometry_edit::mesh_edit::{Constraint, ModalKind, ModalView};

use crate::app::model_view::laid::held::{self, Ends, Map};
use crate::app::model_view::laid::points::Loose;
use crate::ui::kit::easel::{Corners, Lies};
use crate::ui::kit::run::{self, Run, Takes, Went};

/// How far outside a corner a drag turns, in points.
const TURNS: f32 = 26.0;
/// A turn with Shift goes in steps of so many degrees.
const STEP: f32 = 15.0;
/// The least a drag leaves of a side, as a share of it.
const LEAST: f32 = 0.02;

/// What is held: whole pieces, or points with the faces they are on
/// stretching after them.
#[derive(Clone, Copy, Debug)]
pub(super) enum Hold<'a> {
    Pieces(&'a held::Held),
    Loose(&'a Loose),
}

impl<'a> Hold<'a> {
    pub(super) fn of(loose: &'a Option<Loose>, pieces: &'a Option<held::Held>) -> Option<Self> {
        loose.as_ref().map(Self::Loose).or(pieces.as_ref().map(Self::Pieces))
    }

    pub(super) fn ends(self) -> Ends {
        match self {
            Self::Pieces(held) => held.ends,
            Self::Loose(loose) => loose.ends,
        }
    }

    /// There is a box round it to take hold of.
    pub(super) fn has_room(self) -> bool {
        match self {
            Self::Pieces(held) => held.has_room(),
            Self::Loose(loose) => loose.has_room(),
        }
    }

    /// It can be moved: points that lie on one line can too, and none that
    /// is pinned.
    pub(super) fn moves(self) -> bool {
        match self {
            Self::Pieces(held) => held.has_room(),
            Self::Loose(loose) => !loose.fixed,
        }
    }

    /// Why it stays where it is.
    pub(super) fn stays(self) -> Option<&'static str> {
        (!self.moves()).then_some(match self {
            Self::Pieces(_) => "It has no place on the picture yet. Lay it flat first",
            Self::Loose(_) => "It is all pinned, so it stays where it is. Unpin it first",
        })
    }

    /// It is more than one place, so a turn or a size changes it.
    pub(super) fn spreads(self) -> bool {
        let [lo, hi] = self.ends();
        (0..2).any(|i| hi[i] - lo[i] > 0.01)
    }

    /// It where `map` puts it; `round` are the lines round its pieces.
    pub(super) fn moved(self, round: &[[[f32; 2]; 2]], map: &Map) -> Moved {
        match self {
            Self::Pieces(held) => Moved::new(&held.corners, round, held.ends, map),
            Self::Loose(loose) => Moved::loose(loose, map),
        }
    }
}


/// What a drag has hold of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    Move,
    /// One of the eight places round the box ([`handles`]).
    Size(usize),
    Turn,
}

/// The corners of the box and the middles of its sides, from the top left
/// round: the corners are the even ones.
pub(super) fn handles([lo, hi]: Ends) -> [[f32; 2]; 8] {
    let mid = [0, 1].map(|i| (lo[i] + hi[i]) * 0.5);
    [lo, [mid[0], lo[1]], [hi[0], lo[1]], [hi[0], mid[1]], hi, [mid[0], hi[1]], [lo[0], hi[1]], [lo[0], mid[1]]]
}

/// What a press at `at` takes hold of; `on` is over what is picked.
pub(super) fn grip(ends: Ends, lies: &Lies, at: [f32; 2], on: bool) -> Option<Grip> {
    let all = handles(ends);
    // A corner before the middle of a side, where they are close.
    let near = [0, 2, 4, 6, 1, 3, 5, 7].into_iter().find(|n| lies.on_corner(all[*n], at));
    if let Some(n) = near {
        return Some(Grip::Size(n));
    }
    if on {
        return Some(Grip::Move);
    }
    let inside = (0..2).all(|i| (ends[0][i]..=ends[1][i]).contains(&at[i]));
    let beside = [0, 2, 4, 6].into_iter().any(|n| {
        let p = all[n];
        (p[0] - at[0]).hypot(p[1] - at[1]) * lies.zoom <= TURNS
    });
    (beside && !inside).then_some(Grip::Turn)
}

/// The same for all of `hold`. With `first`, where points and edges are
/// picked, what is `there` comes before the box round it.
pub(super) fn grip_of(hold: Hold<'_>, lies: &Lies, at: [f32; 2], on: bool, there: bool, first: bool) -> Option<Grip> {
    match on {
        true if first || !hold.has_room() => Some(Grip::Move),
        false if first && there || !hold.has_room() => None,
        _ => grip(hold.ends(), lies, at, on),
    }
}

/// The box from `a` to `b`, dragged round what is to be picked: its ends,
/// its faces and its sides.
pub(super) struct Boxed {
    pub ends: Ends,
    pub faces: [Corners; 2],
    pub sides: [[[f32; 2]; 2]; 4],
}

impl Boxed {
    pub(super) fn new(a: [f32; 2], b: [f32; 2]) -> Self {
        let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
        let [p, q, r, s] = [lo, [hi[0], lo[1]], hi, [lo[0], hi[1]]];
        Self { ends: [lo, hi], faces: [[p, q, r], [p, r, s]], sides: [[p, q], [q, r], [r, s], [s, p]] }
    }
}

/// The least turn that lays the line from `a` to `b` straight, in degrees.
pub(super) fn straight([a, b]: [[f32; 2]; 2]) -> f32 {
    let leans = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
    (leans / 90.0).round() * 90.0 - leans
}

/// The picture as the pointer moves on it: across, and up it, looked at from
/// the front.
const FLAT: ModalView = ModalView { right: [1.0, 0.0, 0.0], up: [0.0, -1.0, 0.0], toward: [0.0, 0.0, -1.0], units_per_px: 1.0 };
/// A size with Shift goes in steps of so much of it.
const SIZES: f32 = 0.1;

/// `by`, so that the edges of `ends` come to whole pixels, along the way it
/// goes.
fn whole(ends: Ends, by: [f32; 2]) -> Map {
    Map::shift([0, 1].map(|i| if by[i] == 0.0 { 0.0 } else { (ends[0][i] + by[i]).round() - ends[0][i] }))
}

/// A move, turn or size that a key began: it follows the pointer with no
/// button held, and takes a number ([`run`]).
#[derive(Clone, Debug)]
pub(super) struct Grab {
    run: Run,
}

impl Grab {
    pub(super) fn new(kind: ModalKind, ends: Ends) -> Self {
        let [x, y] = [0, 1].map(|i| (ends[0][i] + ends[1][i]) * 0.5);
        Self { run: Run::new(kind, [x, y, 0.0], FLAT.toward, None) }
    }

    /// The keys of one frame: whether it is done, and whether it is taken
    /// back. X is the way across and Y the way down; a turn has one way to
    /// go.
    pub(super) fn keys(&mut self, ui: &Ui) -> (bool, bool) {
        let axes = if self.run.modal.kind == ModalKind::Rotate { 0 } else { 2 };
        let went = self.run.keys(ui, Takes { axes, planes: false, ..Takes::SCENE });
        if let Went::Over(kind) = went {
            self.becomes(kind);
        }
        (went == Went::Kept, went == Went::Back)
    }

    /// Goes over to another of the three. The way it was kept to means
    /// nothing to a turn.
    fn becomes(&mut self, kind: ModalKind) {
        self.run.becomes(kind);
        if kind == ModalKind::Rotate {
            self.run.modal.constraint = Constraint::Free;
        }
    }

    /// The pointer is at `at`.
    pub(super) fn follow(&mut self, at: [f32; 2], shift: bool) {
        let from = self.run.began(at);
        let modal = &mut self.run.modal;
        modal.step = match modal.kind {
            ModalKind::Move => None,
            ModalKind::Rotate => shift.then_some(STEP),
            ModalKind::Scale => shift.then_some(SIZES),
        };
        let [x, y, _] = modal.pivot;
        modal.pointer(&FLAT, [x, y], from, at);
    }

    /// What it does to the box `ends`.
    pub(super) fn map(&self, ends: Ends) -> Map {
        let modal = &self.run.modal;
        let ([x, y, _], typed, rows) = (modal.pivot, modal.typed(), modal.affine().rows);
        match modal.kind {
            ModalKind::Move => {
                let by = [rows[0][3], rows[1][3]];
                if typed.is_some() { Map::shift(by) } else { whole(ends, by) }
            }
            // A number turns it clockwise, as the pane's own does.
            ModalKind::Rotate => Map::turn([x, y], typed.unwrap_or_else(|| rows[1][0].atan2(rows[0][0]).to_degrees())),
            ModalKind::Scale => Map::size([x, y], [rows[0][0], rows[1][1]].map(|v| if typed.is_some() { v } else { v.max(LEAST) })),
        }
    }

    /// What it does, and by how much.
    pub(super) fn words(&self, ends: Ends) -> (String, String) {
        let modal = &self.run.modal;
        let name = run::name(modal.kind);
        let along = match modal.constraint {
            Constraint::Axis(0) => " across",
            Constraint::Axis(_) => " down",
            _ => "",
        };
        let unit = [" dots", "\u{b0}", "\u{d7}"][modal.kind as usize];
        let typed = modal.typed_text();
        if !typed.is_empty() {
            return (format!("{name}{along}"), format!("{typed}{unit}"));
        }
        let [[a, c, x], [b, d, y]] = self.map(ends).0;
        let by = match (modal.kind, modal.constraint) {
            (ModalKind::Move, Constraint::Axis(0)) => format!("{x:.0}"),
            (ModalKind::Move, Constraint::Axis(_)) => format!("{y:.0}"),
            (ModalKind::Move, _) => format!("{x:.0}, {y:.0}"),
            (ModalKind::Rotate, _) => format!("{:.1}", b.atan2(a).to_degrees()),
            (ModalKind::Scale, Constraint::Axis(1)) => format!("{d:.2}"),
            (ModalKind::Scale, _) => format!("{:.2}", a.hypot(c)),
        };
        (format!("{name}{along}"), format!("{by}{unit}"))
    }
}

/// The keys that are held with a drag.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Held {
    pub shift: bool,
    pub alt: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Drag {
    pub grip: Grip,
    pub from: [f32; 2],
}

impl Drag {
    /// What it does to the box `ends` with the pointer at `to`.
    pub(super) fn map(&self, ends: Ends, to: [f32; 2], keys: Held) -> Map {
        let mid = [0, 1].map(|i| (ends[0][i] + ends[1][i]) * 0.5);
        match self.grip {
            Grip::Move => {
                let mut by = [to[0] - self.from[0], to[1] - self.from[1]];
                if keys.shift {
                    by[usize::from(by[0].abs() >= by[1].abs())] = 0.0;
                }
                whole(ends, by)
            }
            Grip::Size(n) => {
                let all = handles(ends);
                let (held, stays) = (all[n], all[(n + 4) % 8]);
                let by = [0, 1].map(|i| {
                    let side = held[i] - stays[i];
                    if side == 0.0 { 1.0 } else { ((held[i] + to[i] - self.from[i] - stays[i]) / side).max(LEAST) }
                });
                let by = match (n % 2 == 0, keys.alt) {
                    (true, false) => {
                        // Along the line through both corners.
                        let d = [0, 1].map(|i| held[i] - stays[i]);
                        let long = d[0] * d[0] + d[1] * d[1];
                        let along = if long > 0.0 { (d[0] * d[0] * by[0] + d[1] * d[1] * by[1]) / long } else { 1.0 };
                        [along; 2]
                    }
                    (false, _) if n % 4 == 1 => [1.0, by[1]],
                    (false, _) => [by[0], 1.0],
                    _ => by,
                };
                Map::size(stays, by)
            }
            Grip::Turn => {
                let angle = |p: [f32; 2]| (p[1] - mid[1]).atan2(p[0] - mid[0]).to_degrees();
                let by = angle(to) - angle(self.from);
                let by = if keys.shift { (by / STEP).round() * STEP } else { by };
                Map::turn(mid, by)
            }
        }
    }
}

/// What is held as it lies while it is dragged.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Moved {
    pub faces: Vec<Corners>,
    pub round: Vec<[[f32; 2]; 2]>,
    /// The box round it, and the places on it to take hold of.
    pub sides: Vec<[[f32; 2]; 2]>,
    pub handles: Vec<[f32; 2]>,
    /// The points that were taken hold of by themselves.
    pub dots: Vec<[f32; 2]>,
}

impl Moved {
    fn loose(loose: &Loose, map: &Map) -> Self {
        let there = |(corners, goes): &(Corners, [bool; 3])| [0, 1, 2].map(|k| if goes[k] { map.at(corners[k]) } else { corners[k] });
        let faces: Vec<Corners> = loose.faces.iter().map(there).collect();
        let dots = faces.iter().zip(&loose.faces).flat_map(|(c, (_, goes))| (0..3).filter(|k| goes[*k]).map(|k| c[k])).collect();
        let round = faces.iter().flat_map(|c| [0, 1, 2].map(|k| [c[k], c[(k + 1) % 3]])).collect();
        let boxed = if loose.has_room() { Self::new(&[], &[], loose.ends, map) } else { Self::default() };
        Self { faces, round, dots, ..boxed }
    }

    pub(super) fn new(faces: &[Corners], round: &[[[f32; 2]; 2]], ends: Ends, map: &Map) -> Self {
        let handles = handles(ends).map(|p| map.at(p));
        Self {
            faces: faces.iter().map(|c| c.map(|p| map.at(p))).collect(),
            round: round.iter().map(|l| l.map(|p| map.at(p))).collect(),
            sides: [0, 2, 4, 6].map(|n| [handles[n], handles[(n + 2) % 8]]).to_vec(),
            handles: handles.to_vec(),
            dots: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOX: Ends = [[10.0, 20.0], [30.0, 60.0]];

    fn near(a: [f32; 2], b: [f32; 2]) -> bool {
        (0..2).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    fn drag(grip: Grip, from: [f32; 2], to: [f32; 2], keys: Held) -> Map {
        Drag { grip, from }.map(BOX, to, keys)
    }

    #[test]
    fn a_move_comes_to_whole_pixels_and_goes_straight_with_shift() {
        let to = drag(Grip::Move, [12.0, 25.0], [15.4, 26.2], Held::default());
        assert!(near(to.at([10.0, 20.0]), [13.0, 21.0]));
        let to = drag(Grip::Move, [12.0, 25.0], [15.4, 26.2], Held { shift: true, alt: false });
        assert!(near(to.at([10.0, 20.0]), [13.0, 20.0]));
    }

    #[test]
    fn a_face_stretches_after_the_points_that_go() {
        let corners = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        let one = Loose { points: vec![0], faces: vec![(corners, [false, true, false])], ends: [[10.0, 0.0]; 2], fixed: false };
        let hold = Hold::Loose(&one);
        assert!(hold.moves() && !hold.has_room() && !hold.spreads(), "a point is moved, and not turned");
        let now = hold.moved(&[], &Map::shift([4.0, -2.0]));
        assert_eq!(now.faces, [[[0.0, 0.0], [14.0, -2.0], [10.0, 10.0]]]);
        assert_eq!((now.dots.as_slice(), now.handles.len()), (&[[14.0, -2.0]][..], 0));
        let pinned = Loose { fixed: true, ..one.clone() };
        assert!(!Hold::Loose(&pinned).moves() && Hold::Loose(&pinned).stays().is_some());
        let line = Loose { ends: [[0.0, 0.0], [10.0, 0.0]], ..one };
        assert!(Hold::Loose(&line).spreads() && !Hold::Loose(&line).has_room(), "an edge that is level can be turned");
    }

    #[test]
    fn a_corner_keeps_the_one_across_and_the_shape() {
        let to = drag(Grip::Size(4), [30.0, 60.0], [40.0, 80.0], Held::default());
        assert!(near(to.at([10.0, 20.0]), [10.0, 20.0]) && near(to.at([30.0, 60.0]), [40.0, 80.0]));
        let free = drag(Grip::Size(4), [30.0, 60.0], [50.0, 60.0], Held { alt: true, shift: false });
        assert!(near(free.at([30.0, 60.0]), [50.0, 60.0]));
        let side = drag(Grip::Size(3), [30.0, 40.0], [20.0, 90.0], Held::default());
        assert!(near(side.at([30.0, 60.0]), [20.0, 60.0]), "a side goes one way alone");
        let foot = drag(Grip::Size(5), [20.0, 60.0], [90.0, 40.0], Held::default());
        assert!(near(foot.at([30.0, 60.0]), [30.0, 40.0]));
        let past = drag(Grip::Size(4), [30.0, 60.0], [-90.0, -90.0], Held::default());
        assert!(past.at([30.0, 60.0])[0] > 10.0, "it never turns inside out");
    }

    #[test]
    fn a_turn_is_about_the_middle_and_in_steps_with_shift() {
        let to = drag(Grip::Turn, [40.0, 40.0], [20.0, 60.0], Held::default());
        assert!(near(to.at([20.0, 40.0]), [20.0, 40.0]));
        assert!(near(to.at([30.0, 40.0]), [20.0, 50.0]), "a quarter, clockwise");
        let to = drag(Grip::Turn, [40.0, 40.0], [40.0, 42.0], Held { shift: true, alt: false });
        assert!(near(to.at([30.0, 60.0]), [30.0, 60.0]), "under half a step is none");
    }

    #[test]
    fn a_line_is_laid_straight_by_the_least_turn() {
        for (to, turn) in [([10.0, 0.0], 0.0), ([10.0, 10.0], -45.0), ([-2.0, 0.0], 0.0), ([0.0, 5.0], 0.0)] {
            let by = straight([[0.0; 2], to]);
            assert!((by.abs() - f32::abs(turn)).abs() < 1e-3, "{to:?} by {by}");
        }
        let side = [[3.0, 4.0], [23.0, 9.0]];
        let turned = side.map(|p| Map::turn([13.0, 6.5], straight(side)).at(p));
        assert!((turned[0][1] - turned[1][1]).abs() < 1e-3, "{turned:?}");
    }

    #[test]
    fn a_box_is_the_same_whichever_way_it_is_dragged() {
        let made = Boxed::new([9.0, 1.0], [2.0, 6.0]);
        assert_eq!(made.ends, [[2.0, 1.0], [9.0, 6.0]]);
        assert_eq!(made.sides, Boxed::new([2.0, 6.0], [9.0, 1.0]).sides);
    }

    fn grab(kind: ModalKind, from: [f32; 2], to: [f32; 2]) -> Grab {
        let mut g = Grab::new(kind, BOX);
        g.follow(from, false);
        g.follow(to, false);
        g
    }

    fn typed(g: &mut Grab, number: &str) {
        number.chars().for_each(|c| {
            g.run.modal.type_char(c);
        });
    }

    #[test]
    fn a_key_moves_it_with_the_pointer_and_by_a_number() {
        let mut g = grab(ModalKind::Move, [0.0; 2], [5.3, 7.0]);
        assert!(near(g.map(BOX).at([10.0, 20.0]), [15.0, 27.0]), "down the picture is down");
        assert_eq!(g.words(BOX), ("Move".to_owned(), "5, 7 dots".to_owned()));
        g.run.modal.axis_key(1, false);
        assert!(near(g.map(BOX).at([10.0, 20.0]), [10.0, 27.0]));
        typed(&mut g, "2.5");
        assert!(near(g.map(BOX).at([10.0, 20.0]), [10.0, 22.5]), "a number is as it is typed");
        assert_eq!(g.words(BOX), ("Move down".to_owned(), "2.5 dots".to_owned()));
        g.run.modal.axis_key(1, false);
        assert!(near(g.map(BOX).at([10.0, 20.0]), [12.5, 20.0]), "freed, a number goes across");
    }

    #[test]
    fn a_turn_goes_the_way_the_pointer_does_and_clockwise_by_a_number() {
        // From the right of the middle to under it.
        let mut g = grab(ModalKind::Move, [40.0, 40.0], [20.0, 60.0]);
        g.run.modal.axis_key(0, false);
        g.becomes(ModalKind::Rotate);
        assert!(near(g.map(BOX).at([30.0, 40.0]), [20.0, 50.0]), "a line means nothing to it");
        assert_eq!(g.words(BOX), ("Turn".to_owned(), "90.0\u{b0}".to_owned()));
        typed(&mut g, "-90");
        assert!(near(g.map(BOX).at([30.0, 40.0]), [20.0, 30.0]));
    }

    #[test]
    fn a_size_is_by_how_far_the_pointer_is_from_the_middle() {
        let mut g = grab(ModalKind::Scale, [30.0, 40.0], [40.0, 40.0]);
        assert!(near(g.map(BOX).at([30.0, 60.0]), [40.0, 80.0]));
        g.run.modal.axis_key(0, false);
        assert!(near(g.map(BOX).at([30.0, 60.0]), [40.0, 60.0]));
        assert_eq!(g.words(BOX), ("Size across".to_owned(), "2.00\u{d7}".to_owned()));
        let gone = grab(ModalKind::Scale, [30.0, 40.0], [20.0, 40.0]);
        assert!(gone.map(BOX).at([30.0, 40.0])[0] > 20.0, "something is left of it");
    }

    #[test]
    fn what_is_held_goes_along() {
        let moved = Moved::new(&[[[10.0, 20.0], [30.0, 20.0], [30.0, 60.0]]], &[[[10.0, 20.0], [30.0, 20.0]]], BOX, &Map::shift([5.0, 0.0]));
        assert_eq!(moved.faces[0][0], [15.0, 20.0]);
        assert_eq!(moved.round[0][1], [35.0, 20.0]);
        assert_eq!((moved.sides.len(), moved.handles.len()), (4, 8));
        assert_eq!(moved.sides[3], [[15.0, 60.0], [15.0, 20.0]]);
    }
}
