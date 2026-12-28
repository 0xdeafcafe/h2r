//! What a press picks on the Wrap bench: points, edges, faces or whole
//! pieces, one or several (docs/apps/studio/design/model.md, "Wrap").

use std::collections::BTreeSet;

use dear_imgui_rs::Key;

use super::{DEEP, Lay, Shows, What, pressed};
use crate::app::frame::plural;
use crate::app::model_view::laid::held::Ends;
use crate::app::model_view::laid::points::{Mode, Picks};
use crate::app::model_view::laid::{Laid, Met};

/// What a press picks, by the names and keys on the switch.
pub(super) const MODES: [(&str, &str, Mode, Key); 4] = [
    ("Point", "A press picks a point where faces meet. Shift and a press adds one, a drag beside them goes round some", Mode::Point, Key::Key1),
    ("Edge", "A press picks the edge between two points. Shift and a press adds one", Mode::Edge, Key::Key2),
    ("Face", "A press picks a face. Double-click for its whole piece. Shift and a press adds one", Mode::Face, Key::Key3),
    ("Piece", "A press picks all that hangs together there. Shift and a press adds one", Mode::Piece, Key::Key4),
];
/// How near a press takes a point or an edge, in points of the screen.
const REACH: f32 = 10.0;
/// Two that are this near each other, in pixels, lie in one place.
const SAME: f32 = 0.01;

/// What is picked one by one, and the pieces that is of.
#[derive(Default)]
pub(super) struct Several {
    pub picks: Picks,
    pub pieces: BTreeSet<u32>,
}

impl Several {
    pub(super) fn new(laid: &Laid, picks: Picks) -> Self {
        let points: Vec<u32> = picks.points.iter().copied().chain(picks.sides.iter().map(|s| s[0])).collect();
        let on = points.into_iter().filter_map(|p| Some(laid.points().on_face([p, p])?.0));
        let pieces = picks.faces.iter().copied().chain(on).filter_map(|n| laid.piece_of(n)).collect();
        Self { picks, pieces }
    }

    /// Whether some of it is under the pointer.
    pub(super) fn has(&self, under: &Under) -> bool {
        match self.picks.mode {
            Mode::Point => under.points.iter().any(|p| self.picks.points.contains(p)),
            Mode::Edge => under.sides.iter().any(|s| self.picks.sides.contains(s)),
            Mode::Face | Mode::Piece => under.faces.iter().any(|n| self.picks.faces.contains(n)),
        }
    }

    pub(super) fn words(&self) -> String {
        match self.picks.mode {
            Mode::Point => plural(self.picks.len(), "point", "points"),
            Mode::Edge => plural(self.picks.len(), "edge", "edges"),
            Mode::Face => plural(self.picks.len(), "face", "faces"),
            Mode::Piece => plural(self.pieces.len(), "piece", "pieces"),
        }
    }

    /// What it is when it is one thing.
    fn one(&self, laid: &Laid) -> Option<What> {
        fn only<T: Copy + Ord>(of: &BTreeSet<T>) -> Option<T> {
            of.first().copied().filter(|_| of.len() == 1)
        }
        match self.picks.mode {
            Mode::Point => only(&self.picks.points).map(What::Point),
            Mode::Edge => only(&self.picks.sides).map(What::Edge),
            Mode::Face | Mode::Piece => {
                let piece = only(&self.pieces)?;
                let whole = laid.faces_in(piece).len() == self.picks.faces.len();
                if whole { Some(What::Piece(piece)) } else { only(&self.picks.faces).map(What::Face) }
            }
        }
    }
}

/// What the pointer is on, on the picture or on the model.
#[derive(Debug, Default)]
pub(super) struct Under {
    pub faces: Vec<u32>,
    pub points: Vec<u32>,
    pub sides: Vec<[u32; 2]>,
}

impl Under {
    /// At `at` on the picture, which shows `zoom` times as large.
    pub(super) fn on_picture(laid: &Laid, mode: Mode, at: [f32; 2], zoom: f32) -> Self {
        let mut out = Self { faces: laid.all_at([0, 1].map(|i| at[i] / laid.size[i].max(1) as f32), DEEP), ..Self::default() };
        let (reach, all) = (REACH / zoom.max(1e-3), || laid.points());
        // Of those in reach the nearest, with all that lie just there.
        match mode {
            Mode::Point => {
                let place = |p: u32| all().at[p as usize];
                out.points = all().near(at, reach);
                if let Some(first) = out.points.first().map(|p| place(*p)) {
                    out.points.retain(|p| (0..2).all(|i| (place(*p)[i] - first[i]).abs() <= SAME));
                }
            }
            Mode::Edge => {
                // A side may lie the other way round in another piece.
                let place = |s: [u32; 2]| {
                    let [a, b] = all().side(s);
                    if a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).is_le() { [a, b] } else { [b, a] }
                };
                out.sides = all().near_side(at, reach);
                if let Some(first) = out.sides.first().map(|s| place(*s)) {
                    out.sides.retain(|s| place(*s).iter().zip(first).all(|(p, q)| (0..2).all(|i| (p[i] - q[i]).abs() <= SAME)));
                }
            }
            Mode::Face | Mode::Piece => {}
        }
        out
    }

    pub(super) fn on_model(laid: &Laid, met: Met) -> Self {
        let of = laid.points().of(met.face);
        Self {
            faces: vec![met.face],
            points: of.map(|p| p[usize::from(met.corner)]).into_iter().collect(),
            sides: laid.points().side_of(met.face, met.side).into_iter().collect(),
        }
    }

    /// Whether it is on `what`.
    pub(super) fn has(&self, what: What, laid: &Laid) -> bool {
        match what {
            What::Point(p) => self.points.contains(&p),
            What::Edge(s) => self.sides.contains(&s),
            What::Face(n) => self.faces.contains(&n),
            What::Piece(p) => self.faces.iter().any(|n| laid.piece_of(*n) == Some(p)),
            _ => false,
        }
    }

    /// What `mode` picks of it.
    pub(super) fn first(&self, laid: &Laid, mode: Mode) -> Option<What> {
        match mode {
            Mode::Point => self.points.first().copied().map(What::Point),
            Mode::Edge => self.sides.first().copied().map(What::Edge),
            Mode::Face => self.faces.first().copied().map(What::Face),
            Mode::Piece => self.faces.iter().find_map(|n| laid.piece_of(*n)).map(What::Piece),
        }
    }
}

/// The one of `there` after `was`, round the end, or the first.
fn next_there<T: Copy + PartialEq>(was: Option<T>, there: &[T]) -> Option<T> {
    let at = was.and_then(|w| there.iter().position(|t| *t == w));
    there.get(at.map_or(0, |n| (n + 1) % there.len())).copied()
}

/// What a press on what is `under` the pointer picks after `was`: with
/// another press at the same place, the next thing there.
fn taken(was: Option<What>, under: &Under, mode: Mode, laid: &Laid) -> Option<What> {
    match mode {
        Mode::Point => next_there(if let Some(What::Point(p)) = was { Some(p) } else { None }, &under.points).map(What::Point),
        Mode::Edge => next_there(if let Some(What::Edge(s)) = was { Some(s) } else { None }, &under.sides).map(What::Edge),
        Mode::Face => pressed(was, &under.faces, |n| laid.piece_of(n)),
        Mode::Piece => {
            let mut there: Vec<u32> = Vec::new();
            for piece in under.faces.iter().filter_map(|n| laid.piece_of(*n)) {
                if !there.contains(&piece) {
                    there.push(piece);
                }
            }
            next_there(if let Some(What::Piece(p)) = was { Some(p) } else { None }, &there).map(What::Piece)
        }
    }
}

impl Shows {
    /// `what` as `mode` has it, one by one.
    fn picks(&self, mode: Mode, what: What) -> Picks {
        let one = |points: &[u32], sides: &[[u32; 2]]| {
            let of = if points.is_empty() { Mode::Edge } else { Mode::Point };
            let picks = Picks { mode: of, points: points.iter().copied().collect(), sides: sides.iter().copied().collect(), ..Picks::default() };
            if of == mode { picks } else { self.laid.picked_as(&picks, mode) }
        };
        match what {
            What::Point(p) => one(&[p], &[]),
            What::Edge(s) => one(&[], &[s]),
            What::Several(_) if self.several.picks.mode == mode => self.several.picks.clone(),
            What::Several(_) => self.laid.picked_as(&self.several.picks, mode),
            _ => self.laid.picks(mode, self.faces(what)),
        }
    }
}

impl Lay {
    /// What is picked when it is one thing.
    pub(super) fn alone(&self) -> Option<What> {
        let shows = self.shows.as_ref()?;
        match self.picked? {
            What::Several(_) => shows.several.one(&shows.laid),
            what => Some(what),
        }
    }

    /// A press on what is `under` the pointer. With `adds` it comes to what
    /// is picked, or goes from it.
    pub(super) fn take(&mut self, under: &Under, adds: bool) {
        let Some(laid) = self.shows.as_ref().map(|s| s.laid.clone()) else { return };
        if std::mem::take(&mut self.twice) && !adds {
            // Keep the first click's layer when pieces overlap.
            let piece = match self.alone().filter(|w| under.has(*w, &laid)) {
                Some(What::Face(n)) => laid.piece_of(n),
                Some(What::Piece(n)) => Some(n),
                _ => None,
            };
            if let Some(piece) = piece.or_else(|| under.faces.iter().find_map(|n| laid.piece_of(*n))) {
                self.picked = Some(What::Piece(piece));
                return;
            }
        }
        let was = if adds { None } else { self.alone() };
        let now = taken(was, under, self.mode, &laid);
        // One beside everything lets go, but not of what is being gathered.
        if now.is_some() || !adds {
            self.pick(now, adds);
        }
    }

    /// Picks `what`, beside what is picked already when it `adds`.
    pub(super) fn pick(&mut self, what: Option<What>, adds: bool) {
        let (Some(what), Some(shows)) = (what, &self.shows) else {
            self.picked = None;
            return;
        };
        if self.mode == Mode::Piece && !adds {
            self.picked = Some(what);
            return;
        }
        let now = shows.picks(self.mode, what);
        self.have(now, adds);
    }

    pub(super) fn have(&mut self, now: Picks, adds: bool) {
        let (mode, was) = (self.mode, self.picked.filter(|_| adds));
        let Some(shows) = &mut self.shows else { return };
        let all = match was.map(|w| shows.picks(mode, w)) {
            Some(mut all) => {
                all.toggle(&now);
                all
            }
            None => now,
        };
        self.count = self.count.wrapping_add(1);
        self.picked = (!all.is_empty()).then_some(What::Several(self.count));
        shows.several = Several::new(&shows.laid, all);
    }

    /// All that lies whole in the box `ends`.
    pub(super) fn pick_in(&mut self, ends: Ends, adds: bool) {
        let Some(now) = self.shows.as_ref().map(|s| s.laid.picks_in(self.mode, ends)) else { return };
        if !now.is_empty() || !adds {
            self.have(now, adds);
        }
    }

    /// A press picks as `mode` says from here on, and what is picked is as it
    /// has it.
    pub(super) fn go_to(&mut self, mode: Mode) {
        if self.mode == mode {
            return;
        }
        let now = self.picked.and_then(|w| Some(self.shows.as_ref()?.picks(mode, w)));
        self.mode = mode;
        (self.press, self.drag, self.grab, self.boxed) = (None, None, None, None);
        if let Some(now) = now {
            self.have(now, false);
            if mode == Mode::Piece
                && let Some(one) = self.alone()
            {
                self.picked = Some(one);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::OnceCell;
    use std::sync::Arc;

    use super::super::Flat;
    use super::*;
    use crate::app::model_view::laid::Tile;
    use crate::app::model_view::laid::tests::piece;

    /// A bench that shows an invented square of two faces, over all of its
    /// picture of 64 by 32.
    fn bench(mode: Mode) -> (Lay, Arc<Laid>) {
        let laid = Arc::new(Laid::new(&piece(), 0, Tile::default(), [64, 32]));
        let shows = Shows {
            material: 0,
            tile: Tile::default(),
            flat: Flat { bitmap: None, rev: 0, picture: Err("none".to_owned()), usual: 1.0, solid: None },
            under: None,
            laid: laid.clone(),
            survey: OnceCell::new(),
            cards: OnceCell::new(),
            several: Several::default(),
        };
        (Lay { mode, shows: Some(shows), ..Lay::default() }, laid)
    }

    fn words(lay: &Lay) -> String {
        lay.shows.as_ref().unwrap().several.words()
    }

    #[test]
    fn a_press_picks_what_the_switch_says_and_shift_adds_to_it() {
        for (mode, at, [one, two]) in [
            (Mode::Point, [[1.0, 1.0], [63.0, 31.0]], ["1 point", "2 points"]),
            (Mode::Edge, [[32.0, 0.5], [0.5, 16.0]], ["1 edge", "2 edges"]),
            (Mode::Face, [[40.0, 4.0], [20.0, 28.0]], ["1 face", "2 faces"]),
        ] {
            let (mut lay, laid) = bench(mode);
            let [first, then] = at.map(|at| Under::on_picture(&laid, mode, at, 4.0));
            lay.take(&first, false);
            assert_eq!(words(&lay), one, "{mode:?}");
            assert!(lay.shows.as_ref().unwrap().several.has(&first));
            lay.take(&then, true);
            assert_eq!(words(&lay), two, "{mode:?}");
            lay.take(&then, true);
            assert_eq!(words(&lay), one, "again takes it away");
            lay.take(&Under::default(), true);
            assert!(lay.picked.is_some(), "one beside it all adds nothing");
            lay.take(&Under::default(), false);
            assert_eq!(lay.picked, None, "and without Shift lets go");
        }
    }

    #[test]
    fn double_click_takes_the_whole_piece_even_when_the_first_press_picked_it() {
        for mode in [Mode::Point, Mode::Edge, Mode::Face, Mode::Piece] {
            let (mut lay, laid) = bench(mode);
            let there = Under::on_picture(&laid, mode, [40.0, 4.0], 1.0);
            lay.take(&there, false);
            lay.take(&there, false);
            lay.twice = true;
            lay.take(&there, false);
            assert_eq!(lay.alone(), Some(What::Piece(0)), "{mode:?}");
            assert_eq!(lay.mode, mode);
        }
    }

    #[test]
    fn a_face_is_moved_alone_and_its_piece_whole() {
        let (mut lay, laid) = bench(Mode::Face);
        let there = Under::on_picture(&laid, Mode::Face, [40.0, 4.0], 1.0);
        lay.take(&there, false);
        lay.refresh();
        assert_eq!(lay.loose.as_ref().map(|l| l.points.len()), Some(3));
        lay.take(&there, false);
        assert_eq!(lay.alone(), Some(What::Piece(0)), "again takes its piece");
        lay.refresh();
        assert!(lay.loose.is_none() && lay.held.is_some());
    }

    #[test]
    fn a_model_double_click_can_pick_the_whole_piece_in_face_mode() {
        let (mut lay, laid) = bench(Mode::Face);
        let met = Met { face: laid.faces_in(0)[0], material: 0, corner: 0, side: [0, 1] };
        lay.take_on_model(&laid, met, false, false);
        assert_eq!(words(&lay), "1 face");
        lay.take_on_model(&laid, met, false, true);
        assert_eq!(words(&lay), "2 faces");
        assert!(lay.frame_selection());
        assert!(lay.near && lay.frame_sheet);
    }

    #[test]
    fn what_is_picked_goes_along_with_the_switch() {
        let (mut lay, laid) = bench(Mode::Piece);
        lay.take(&Under::on_picture(&laid, Mode::Piece, [40.0, 4.0], 1.0), false);
        assert_eq!(lay.picked, Some(What::Piece(0)));
        for (mode, all) in [(Mode::Point, "4 points"), (Mode::Edge, "5 edges"), (Mode::Face, "2 faces")] {
            lay.go_to(mode);
            assert_eq!(words(&lay), all);
        }
        lay.go_to(Mode::Piece);
        assert_eq!(lay.picked, Some(What::Piece(0)));
        lay.go_to(Mode::Point);
        lay.pick_in([[-1.0, -1.0], [1.0, 40.0]], false);
        assert_eq!(words(&lay), "2 points");
    }

    #[test]
    fn a_press_again_goes_to_the_next_that_lies_there() {
        assert_eq!(next_there(None, &[3, 5]), Some(3));
        assert_eq!(next_there(Some(3), &[3, 5]), Some(5));
        assert_eq!(next_there(Some(5), &[3, 5]), Some(3), "round the end");
        assert_eq!(next_there(Some(9), &[3, 5]), Some(3), "from elsewhere");
        assert_eq!(next_there(Some(3), &[]), None::<u32>);
    }
}
