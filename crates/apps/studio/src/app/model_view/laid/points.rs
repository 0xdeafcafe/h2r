//! The points, the sides and the faces of what lies on a picture, each to be
//! picked and moved by itself (docs/apps/studio/design/model.md, "Wrap").
//! Corners in one place of the model and of the picture are one point, as
//! long as they are of one piece. Places are in the pixels of the picture.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use bitmap_edit::unwrap::corner_key;

use super::Laid;
use super::held::{Ends, Map};

pub mod project;
mod seams;

pub(in crate::app::model_view) use self::seams::fit;

/// What a press picks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    Point,
    Edge,
    Face,
    #[default]
    Piece,
}

/// The points of a [`Laid`].
#[derive(Clone, Debug, Default)]
pub struct Points {
    /// Where each lies, on the copy of the picture its piece is on.
    pub at: Vec<[f32; 2]>,
    /// Which copy that is.
    copy: Vec<[f32; 2]>,
    /// Where each is on the model.
    on: Vec<[f32; 3]>,
    /// The corners each is, by their face and where they are in that.
    corners: Vec<Vec<(u32, u8)>>,
    /// The points of each face.
    of: BTreeMap<u32, [u32; 3]>,
    /// The sides, each once, by the points at their ends.
    sides: Vec<[u32; 2]>,
    /// The same by the edge of the model each is.
    edges: HashMap<[OnKey; 2], Vec<[u32; 2]>>,
}

/// A place on the model, as far as two can be told apart.
type OnKey = [i64; 3];

/// A corner of the mesh and where it goes: its face as it is drawn, where it
/// is on the model, and its new place as the mesh has it.
pub(in crate::app::model_view) type Corner = (u32, [f32; 3], [f32; 2]);

fn on_key(at: [f32; 3]) -> OnKey {
    corner_key(at, [0.0; 2]).0
}

fn ordered<T: Ord>(a: T, b: T) -> [T; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

fn sides([a, b, c]: [u32; 3]) -> [[u32; 2]; 3] {
    [ordered(a, b), ordered(b, c), ordered(c, a)]
}

/// How far `p` is from the line from `a` to `b`.
pub(super) fn beside(p: [f32; 2], [a, b]: [[f32; 2]; 2]) -> f32 {
    let (along, to) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
    let long = along[0] * along[0] + along[1] * along[1];
    let t = if long > 0.0 { ((to[0] * along[0] + to[1] * along[1]) / long).clamp(0.0, 1.0) } else { 0.0 };
    (to[0] - along[0] * t).hypot(to[1] - along[1] * t)
}

/// What is picked of it, one by one. What the mode is not about is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picks {
    pub mode: Mode,
    pub points: BTreeSet<u32>,
    pub sides: BTreeSet<[u32; 2]>,
    /// Those of whole pieces with [`Mode::Piece`].
    pub faces: BTreeSet<u32>,
}

impl Picks {
    pub fn is_empty(&self) -> bool {
        self.points.is_empty() && self.sides.is_empty() && self.faces.is_empty()
    }

    /// How many of what the mode is about; pieces count by their faces.
    pub fn len(&self) -> usize {
        self.points.len() + self.sides.len() + self.faces.len()
    }

    /// Takes in what `other` has, or lets it go when all of that is in it.
    pub fn toggle(&mut self, other: &Self) {
        fn swap<T: Ord + Clone>(ours: &mut BTreeSet<T>, theirs: &BTreeSet<T>) {
            if theirs.is_subset(ours) {
                ours.retain(|t| !theirs.contains(t));
            } else {
                ours.extend(theirs.iter().cloned());
            }
        }
        swap(&mut self.points, &other.points);
        swap(&mut self.sides, &other.sides);
        swap(&mut self.faces, &other.faces);
    }
}

/// Points taken hold of together. The faces they are on go with them by
/// those corners alone.
#[derive(Clone, Debug, PartialEq)]
pub struct Loose {
    pub points: Vec<u32>,
    /// Each face one of them is on, and which of its corners go.
    pub faces: Vec<([[f32; 2]; 3], [bool; 3])>,
    pub ends: Ends,
    /// All of them are pinned, so none goes.
    pub fixed: bool,
}

impl Loose {
    /// It has a size, both ways.
    pub fn has_room(&self) -> bool {
        (0..2).all(|i| self.ends[1][i] - self.ends[0][i] > 0.01)
    }
}

/// A point by where it is on the model and lies on the picture, to find it
/// again once it is numbered anew.
pub type Spot = ([f32; 3], [f32; 2]);

impl Points {
    fn new(laid: &Laid) -> Self {
        let size = laid.pixels();
        // A piece is on one copy of the picture, as when it is held.
        let mut boxes: HashMap<u32, Ends> = HashMap::new();
        let all = || laid.unwrap.faces().iter().enumerate().filter_map(|(n, f)| Some((laid.unwrap.piece_of(n)?, f)));
        for (piece, f) in all() {
            let [lo, hi] = boxes.entry(piece).or_insert([f.uv[0]; 2]);
            for p in f.uv {
                (*lo, *hi) = ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]);
            }
        }
        let mut out = Self::default();
        let mut known = HashMap::new();
        let mut every = BTreeSet::new();
        for (piece, f) in all() {
            let [lo, hi] = boxes[&piece];
            let copy = [0, 1].map(|i| ((lo[i] + hi[i]) * 0.5).floor());
            let points = [0, 1, 2].map(|k| {
                let point = *known.entry((piece, corner_key(f.at[k], f.uv[k]))).or_insert_with(|| {
                    out.at.push([0, 1].map(|i| (f.uv[k][i] - copy[i]) * size[i]));
                    out.copy.push(copy);
                    out.on.push(f.at[k]);
                    out.corners.push(Vec::new());
                    out.at.len() as u32 - 1
                });
                out.corners[point as usize].push((f.name.face, k as u8));
                point
            });
            out.of.insert(f.name.face, points);
            every.extend(sides(points).into_iter().filter(|[a, b]| a != b));
        }
        out.sides = every.into_iter().collect();
        for side in &out.sides {
            let [a, b] = side.map(|p| on_key(out.on[p as usize]));
            if a != b {
                out.edges.entry(ordered(a, b)).or_default().push(*side);
            }
        }
        out
    }

    fn on_key(&self, point: u32) -> OnKey {
        on_key(self.on[point as usize])
    }

    pub fn of(&self, face: u32) -> Option<[u32; 3]> {
        self.of.get(&face).copied()
    }

    pub fn side(&self, side: [u32; 2]) -> [[f32; 2]; 2] {
        side.map(|p| self.at[p as usize])
    }

    /// The points within `reach` of `at`, the nearest first.
    pub fn near(&self, at: [f32; 2], reach: f32) -> Vec<u32> {
        let far = |p: &[f32; 2]| (p[0] - at[0]).hypot(p[1] - at[1]);
        let mut out: Vec<(f32, u32)> = self.at.iter().enumerate().map(|(n, p)| (far(p), n as u32)).filter(|(d, _)| *d <= reach).collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out.into_iter().map(|(_, n)| n).collect()
    }

    /// The sides within `reach` of `at`, the nearest first.
    pub fn near_side(&self, at: [f32; 2], reach: f32) -> Vec<[u32; 2]> {
        let mut out: Vec<(f32, [u32; 2])> = self.sides.iter().map(|s| (beside(at, self.side(*s)), *s)).filter(|(d, _)| *d <= reach).collect();
        out.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        out.into_iter().map(|(_, s)| s).collect()
    }

    /// The side of `face` between two of its corners.
    pub fn side_of(&self, face: u32, [a, b]: [u8; 2]) -> Option<[u32; 2]> {
        let of = self.of(face)?;
        Some(ordered(*of.get(usize::from(a))?, *of.get(usize::from(b))?))
    }

    /// A face `side` is of, and which of its corners that is between.
    pub fn on_face(&self, side: [u32; 2]) -> Option<(u32, [u8; 2])> {
        self.faces_of(side).next()
    }

    /// Every such face.
    pub fn faces_of(&self, side: [u32; 2]) -> impl Iterator<Item = (u32, [u8; 2])> {
        let of = move |p: u32| self.corners[p as usize].iter();
        of(side[0]).filter_map(move |(face, a)| of(side[1]).find(|(f, _)| f == face).map(|(_, b)| (*face, [*a, *b])))
    }
}

impl Laid {
    pub fn points(&self) -> &Points {
        self.points.get_or_init(|| Points::new(self))
    }

    /// The points that are pinned.
    pub fn pinned(&self) -> BTreeSet<u32> {
        self.pins.iter().filter_map(|(face, k)| self.points().of(*face)?.get(usize::from(*k)).copied()).collect()
    }

    /// `faces` as what `mode` picks: their points, their sides, themselves,
    /// or all the pieces they are of.
    pub fn picks(&self, mode: Mode, faces: impl IntoIterator<Item = u32>) -> Picks {
        let points = self.points();
        let mut out = Picks { mode, ..Picks::default() };
        for face in faces {
            let Some(of) = points.of(face) else { continue };
            match mode {
                Mode::Point => out.points.extend(of),
                Mode::Edge => out.sides.extend(sides(of).into_iter().filter(|[a, b]| a != b)),
                Mode::Face => {
                    out.faces.insert(face);
                }
                Mode::Piece if !out.faces.contains(&face) => out.faces.extend(self.piece_of(face).into_iter().flat_map(|p| self.faces_in(p))),
                Mode::Piece => {}
            }
        }
        out
    }

    /// The points `picks` is about.
    pub fn points_of(&self, picks: &Picks) -> BTreeSet<u32> {
        let faces = picks.faces.iter().filter_map(|f| self.points().of(*f)).flatten();
        picks.points.iter().copied().chain(picks.sides.iter().flatten().copied()).chain(faces).collect()
    }

    /// The same picked with another `mode`: what all the points of which are
    /// in it, and with points alone whatever has one of them.
    pub fn picked_as(&self, picks: &Picks, mode: Mode) -> Picks {
        let on = self.points_of(picks);
        let points = self.points();
        let mut out = Picks { mode, ..Picks::default() };
        match mode {
            Mode::Point => out.points = on,
            Mode::Edge => out.sides = points.sides.iter().filter(|s| s.iter().all(|p| on.contains(p))).copied().collect(),
            Mode::Face => out.faces = points.of.iter().filter(|(_, of)| of.iter().all(|p| on.contains(p))).map(|(f, _)| *f).collect(),
            Mode::Piece => return self.picks(mode, points.of.iter().filter(|(_, of)| of.iter().any(|p| on.contains(p))).map(|(f, _)| *f)),
        }
        out
    }

    /// What lies whole in the box `ends`.
    pub fn picks_in(&self, mode: Mode, [lo, hi]: Ends) -> Picks {
        let within = |p: &[f32; 2]| (0..2).all(|i| (lo[i]..=hi[i]).contains(&p[i]));
        let on = self.points().at.iter().enumerate().filter(|(_, p)| within(p)).map(|(n, _)| n as u32).collect();
        let all = Picks { mode: Mode::Point, points: on, ..Picks::default() };
        if mode != Mode::Piece {
            return self.picked_as(&all, mode);
        }
        let whole = |p: u32| {
            let faces = self.faces_in(p);
            faces.iter().filter_map(|f| self.points().of(*f)).flatten().all(|n| all.points.contains(&n)).then_some(faces)
        };
        Picks { mode, faces: (0..self.pieces() as u32).filter_map(whole).flatten().collect(), ..Picks::default() }
    }

    /// Takes hold of `points`, without those that are pinned.
    pub fn loose(&self, points: &BTreeSet<u32>) -> Option<Loose> {
        let (all, pinned) = (self.points(), self.pinned());
        let fixed = points.is_subset(&pinned);
        let points: BTreeSet<u32> = points.iter().copied().filter(|p| fixed || !pinned.contains(p)).collect();
        let mut ends: Option<Ends> = None;
        let mut faces = BTreeSet::new();
        for p in &points {
            let at = *all.at.get(*p as usize)?;
            let [lo, hi] = ends.unwrap_or([at; 2]);
            ends = Some([[lo[0].min(at[0]), lo[1].min(at[1])], [hi[0].max(at[0]), hi[1].max(at[1])]]);
            faces.extend(all.corners[*p as usize].iter().map(|(f, _)| *f));
        }
        let face = |f: u32| {
            let of = all.of[&f];
            (of.map(|p| all.at[p as usize]), of.map(|p| points.contains(&p)))
        };
        Some(Loose { points: points.iter().copied().collect(), faces: faces.into_iter().map(face).collect(), ends: ends?, fixed })
    }

    /// Where the corners that are `points` lie once `map` moves those, as the
    /// mesh has them: the face and the place on the model of each.
    pub(in crate::app::model_view) fn corners_at(&self, points: &[u32], map: &Map) -> Result<Vec<Corner>, String> {
        let all = self.points();
        self.corners_to(points.iter().map(|p| (*p, map.at(all.at[*p as usize]), all.copy[*p as usize])))
    }

    /// The same for points that each go to a place of their own, on a copy
    /// of the picture.
    fn corners_to(&self, points: impl Iterator<Item = (u32, [f32; 2], [f32; 2])>) -> Result<Vec<Corner>, String> {
        let all = self.points();
        if self.tile.times.contains(&0.0) {
            return Err("Its material does not lay this picture over it".to_owned());
        }
        let mut out = Vec::new();
        for (p, to, copy) in points {
            let uv = self.own(to, copy);
            out.extend(all.corners[p as usize].iter().map(|(face, _)| (*face, all.on[p as usize], uv)));
        }
        Ok(out)
    }

    /// Where what is picked is, each point, side or face by its corners, once
    /// `map` has moved it.
    pub fn spots(&self, picks: &Picks, map: &Map) -> Vec<Vec<Spot>> {
        let all = self.points();
        let spot = |p: &u32| (all.on[*p as usize], map.at(all.at[*p as usize]));
        let points = picks.points.iter().map(|p| vec![spot(p)]);
        let sides = picks.sides.iter().map(|s| s.iter().map(spot).collect());
        let faces = picks.faces.iter().filter_map(|f| Some(all.of(*f)?.iter().map(spot).collect()));
        points.chain(sides).chain(faces).collect()
    }

    /// What is at `spots` now.
    pub fn at_spots(&self, mode: Mode, spots: &[Vec<Spot>]) -> Picks {
        let all = self.points();
        // Pieces that are apart have points in one place of the model: it is
        // the one all of which lies the nearest.
        fn nearest<T: Copy>(all: &Points, there: &[T], of: impl Fn(T) -> Vec<u32>, spot: &[Spot]) -> Option<T> {
            let far = |t: &T| -> f32 {
                let to = |p: &u32| {
                    let same = spot.iter().filter(|(on, _)| on_key(*on) == all.on_key(*p));
                    same.map(|(_, at)| (all.at[*p as usize][0] - at[0]).hypot(all.at[*p as usize][1] - at[1])).fold(f32::MAX, f32::min)
                };
                of(*t).iter().map(to).sum()
            };
            there.iter().copied().min_by(|a, b| far(a).total_cmp(&far(b)))
        }
        fn by<const N: usize, T: Copy>(all: &Points, every: impl Iterator<Item = (T, [u32; N])>) -> HashMap<[OnKey; N], Vec<T>> {
            let mut out: HashMap<_, Vec<T>> = HashMap::new();
            for (what, points) in every {
                out.entry(in_order(points.map(|p| all.on_key(p)))).or_default().push(what);
            }
            out
        }
        fn at<const N: usize>(spot: &[Spot]) -> Option<[OnKey; N]> {
            let keys: Vec<OnKey> = spot.iter().map(|(on, _)| on_key(*on)).collect();
            Some(in_order(keys.try_into().ok()?))
        }
        let mut out = Picks { mode, ..Picks::default() };
        match mode {
            Mode::Point => {
                let there = by(all, (0..all.at.len() as u32).map(|p| (p, [p])));
                out.points = spots.iter().filter_map(|s| nearest(all, there.get(&at::<1>(s)?)?, |p| vec![p], s)).collect();
            }
            Mode::Edge => {
                let there = by(all, all.sides.iter().map(|s| (*s, *s)));
                out.sides = spots.iter().filter_map(|s| nearest(all, there.get(&at::<2>(s)?)?, |p| p.to_vec(), s)).collect();
            }
            Mode::Face | Mode::Piece => {
                let there = by(all, all.of.iter().map(|(f, of)| (*f, *of)));
                out.faces = spots.iter().filter_map(|s| nearest(all, there.get(&at::<3>(s)?)?, |f| all.of[&f].to_vec(), s)).collect();
            }
        }
        out
    }
}

fn in_order<T: Ord, const N: usize>(mut of: [T; N]) -> [T; N] {
    of.sort_unstable();
    of
}

#[cfg(test)]
#[path = "points_tests.rs"]
mod tests;
