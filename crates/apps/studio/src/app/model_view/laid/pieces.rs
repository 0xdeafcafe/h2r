//! The pieces of a wrap, one by one: how much of the picture each covers,
//! how sharp it is beside the rest, which of them lie on the same place,
//! and the faces something is wrong with
//! (docs/apps/studio/design/model.md, "Wrap").

use std::collections::{BTreeSet, HashMap, HashSet};

use bitmap_edit::unwrap::Line;

use super::Laid;

/// The cells across and down that say how much of a picture is used.
pub(super) const CELLS: i64 = 256;
/// Two pieces lie on the same place when this much of each is over the
/// other.
const SAME: f32 = 0.6;
/// A cell with more pieces than this is not looked at for pairs.
const CROWD: usize = 24;
/// A piece less sharp than the first is coarse, and one sharper than the
/// second is sharp, the usual being 1.
pub const EVEN: [f32; 2] = [0.8, 1.25];
/// A face whose pixels are over twice as wide or as narrow as usual is
/// stretched far off: this many doublings of its room on the picture.
const FAR_OFF: f64 = 2.0;
/// A face with no more room than this on the picture, which is 1 by 1, has
/// no place on it, and one with no more than this on the model is not
/// looked at.
const NO_PLACE: f32 = 0.5e-9;
const NO_FACE: f32 = 0.5e-7;
/// How far past the picture's edge a corner may lie, in pixels, before it is
/// said.
const PAST: f32 = 0.5;
/// A piece that goes past the edge by no more of the picture than this was
/// meant to stay on it. One that goes further goes round.
const MEANT: f32 = 1.0 / 16.0;

/// Faces that hang together on the picture.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    /// Its number in the wrap.
    pub piece: u32,
    pub faces: usize,
    /// How much of the picture it is over, 0 to 1. A place it is over twice
    /// counts once.
    pub covers: f32,
    /// How often it goes over its own place.
    pub round: u32,
    /// The pixels on a length of the model, beside the usual here.
    pub sharp: f32,
    /// The box it lies in, in pixels.
    pub ends: [[f32; 2]; 2],
    /// The place it lies on, and how many pieces do.
    pub place: u32,
    pub there: usize,
}

/// All that is known of a wrap.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Survey {
    /// The one that covers the most comes first.
    pub rows: Vec<Row>,
    /// How many places they lie on.
    pub places: usize,
    /// How much of the picture nothing of the model lies on.
    pub free: f32,
    /// How much of the picture there usually is for a square world unit of
    /// the model. Nought when no face has a place.
    pub usual: f32,
    /// Faces stretched far off, and faces with no place on the picture.
    pub far: Vec<u32>,
    pub nowhere: Vec<u32>,
    /// The pieces a little over the picture's edge, and by how many pixels,
    /// the farthest first.
    pub over: Vec<(u32, f32)>,
    /// The faces of the pieces that go past it far enough to be meant to:
    /// the picture goes round there.
    pub outside: Vec<u32>,
    /// The places that the left of the model and the right of it share: one
    /// half is painted and both show it.
    pub sides: BTreeSet<u32>,
}

/// How far the middle of what is on both sides of a model can be from its
/// middle, beside how wide it is.
const OFF_MIDDLE: f32 = 0.02;

/// How far a piece whose corners lie in the box `ends` goes past the edge of
/// the copy of the picture it is on, as a share of it each way; under 0 for
/// one inside. Nothing for one that has no room on one copy.
fn past(ends: [[f32; 2]; 2]) -> Option<[f32; 2]> {
    let mut out = [0.0; 2];
    for (i, by) in out.iter_mut().enumerate() {
        let (lo, hi) = (ends[0][i], ends[1][i]);
        let copy = ((lo + hi) * 0.5).floor();
        if hi - lo > 1.0 + 2.0 * MEANT {
            return None;
        }
        *by = (copy - lo).max(hi - copy - 1.0);
    }
    Some(out)
}

impl Survey {
    pub fn row(&self, piece: u32) -> Option<(usize, &Row)> {
        self.rows.iter().enumerate().find(|(_, r)| r.piece == piece)
    }

    /// The pieces on the place `piece` lies on, it among them.
    pub fn there(&self, piece: u32) -> Vec<u32> {
        let place = self.row(piece).map(|(_, r)| r.place);
        self.rows.iter().filter(|r| Some(r.place) == place).map(|r| r.piece).collect()
    }
}

type Uv = [[f32; 2]; 3];

fn key(uv: &Uv) -> [[i64; 2]; 3] {
    let mut key = uv.map(|p| p.map(|v| (f64::from(v) * 65_536.0).round() as i64));
    key.sort_unstable();
    key
}

fn room(uv: &Uv) -> f32 {
    ((uv[1][0] - uv[0][0]) * (uv[2][1] - uv[0][1]) - (uv[1][1] - uv[0][1]) * (uv[2][0] - uv[0][0])).abs() * 0.5
}

pub(super) fn room_on_model(at: &[[f32; 3]; 3]) -> f32 {
    let d = |n: usize| [0, 1, 2].map(|k| at[n][k] - at[0][k]);
    let (a, b) = (d(1), d(2));
    let c = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    c.iter().map(|v| v * v).sum::<f32>().sqrt() * 0.5
}

/// The cells whose middle `uv` lies over. A picture goes on past its edge.
pub(super) fn cells(uv: &Uv, into: &mut HashSet<u32>) {
    let p = uv.map(|p| p.map(|v| f64::from(v) * CELLS as f64));
    let span = |i: usize| {
        let (lo, hi) = (p[0][i].min(p[1][i]).min(p[2][i]), p[0][i].max(p[1][i]).max(p[2][i]));
        (lo.floor() as i64, hi.ceil() as i64)
    };
    let ((left, right), (top, foot)) = (span(0), span(1));
    if right - left > 8 * CELLS || foot - top > 8 * CELLS {
        // One over that many copies is over all of the picture.
        into.extend(0..(CELLS * CELLS) as u32);
        return;
    }
    let side = |a: [f64; 2], b: [f64; 2], at: [f64; 2]| (b[0] - a[0]) * (at[1] - a[1]) - (b[1] - a[1]) * (at[0] - a[0]);
    for y in top..foot {
        for x in left..right {
            let at = [x as f64 + 0.5, y as f64 + 0.5];
            let s = [side(p[0], p[1], at), side(p[1], p[2], at), side(p[2], p[0], at)];
            if s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0) {
                into.insert((y.rem_euclid(CELLS) * CELLS + x.rem_euclid(CELLS)) as u32);
            }
        }
    }
}

fn root(of: &mut [usize], mut n: usize) -> usize {
    while of[n] != n {
        of[n] = of[of[n]];
        n = of[n];
    }
    n
}

/// What is added up of a piece.
#[derive(Default)]
struct Sum {
    faces: HashSet<u32>,
    laid: f32,
    once: f32,
    model: f32,
    keys: HashSet<[[i64; 2]; 3]>,
    cells: HashSet<u32>,
    ends: Option<[[f32; 2]; 2]>,
    /// The box its corners lie in as they are, on whichever copy.
    own: Option<[[f32; 2]; 2]>,
}

fn grow(ends: &mut Option<[[f32; 2]; 2]>, p: [f32; 2]) {
    let [lo, hi] = ends.get_or_insert([p, p]);
    (*lo, *hi) = ([lo[0].min(p[0]), lo[1].min(p[1])], [hi[0].max(p[0]), hi[1].max(p[1])]);
}

impl Laid {
    /// Looks the whole wrap over.
    pub fn survey(&self) -> Survey {
        let count = self.unwrap.pieces() as usize;
        let mut sums: Vec<Sum> = (0..count).map(|_| Sum::default()).collect();
        let size = self.size.map(|v| v as f32);
        let mut out = Survey::default();
        // How much of the picture each face has for its size, in doublings.
        let mut dense: Vec<(u32, f64)> = Vec::new();
        let (mut doublings, mut looked) = (0.0, 0.0);
        for (n, f) in self.unwrap.faces().iter().enumerate() {
            let (Some(piece), Some(uv)) = (self.unwrap.piece_of(n), self.unwrap.on_picture(n)) else { continue };
            let sum = &mut sums[piece as usize];
            let (here, there) = (room(&uv), room_on_model(&f.at));
            sum.faces.insert(f.name.face);
            sum.laid += here;

            sum.model += there;
            if sum.keys.insert(key(&uv)) {
                sum.once += here;
                cells(&uv, &mut sum.cells);
            }
            for p in uv {
                grow(&mut sum.ends, [p[0] * size[0], p[1] * size[1]]);
            }
            for p in f.uv {
                grow(&mut sum.own, p);
            }
            if there <= NO_FACE {
                continue;
            }
            if here <= NO_PLACE {
                out.nowhere.push(f.name.face);
                continue;
            }
            let (much, area) = ((f64::from(here) / f64::from(there)).log2(), f64::from(there));
            dense.push((f.name.face, much));
            (doublings, looked) = (doublings + much * area, looked + area);
        }
        // The mean of the doublings, which a few very sharp faces do not
        // pull up as they would the mean of the rooms.
        let usual = if looked > 0.0 { doublings / looked } else { 0.0 };
        out.far.extend(dense.iter().filter(|(_, much)| (much - usual).abs() > FAR_OFF).map(|(face, _)| *face));
        for (n, sum) in sums.iter().enumerate() {
            let Some(own) = sum.own else { continue };
            let by = past(own);
            let dots = by.map(|by| (by[0] * size[0]).max(by[1] * size[1]));
            if dots.is_some_and(|d| d < PAST) {
                continue;
            }
            // A picture that repeats has no edge to stay in.
            let meant = by.is_none_or(|by| self.tile.times != [1.0; 2] || by.iter().any(|v| *v > MEANT));
            match dots.filter(|_| !meant) {
                Some(dots) => out.over.push((n as u32, dots)),
                None => out.outside.extend(sum.faces.iter().copied()),
            }
        }
        out.over.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));

        for list in [&mut out.far, &mut out.outside, &mut out.nowhere] {
            list.sort_unstable();
            list.dedup();
        }

        let places = places(&sums);
        let mut there: HashMap<usize, usize> = HashMap::new();
        for p in &places {
            *there.entry(*p).or_default() += 1;
        }
        out.places = there.len();
        let used: HashSet<u32> = sums.iter().flat_map(|s| s.cells.iter()).chain(self.others()).copied().collect();
        out.free = 1.0 - used.len() as f32 / (CELLS * CELLS) as f32;
        let usual = if looked > 0.0 { usual.exp2() as f32 } else { 0.0 };
        out.usual = usual;
        out.rows = sums
            .iter()
            .enumerate()
            .map(|(n, s)| Row {
                piece: n as u32,
                faces: s.faces.len(),
                covers: s.once.min(1.0),
                round: if s.once > 0.0 { (s.laid / s.once).round().max(1.0) as u32 } else { 1 },
                sharp: if s.model > 0.0 && usual > 0.0 { (s.laid / s.model / usual).sqrt() } else { 0.0 },
                ends: s.ends.unwrap_or_default(),
                place: places[n] as u32,
                there: there[&places[n]],
            })
            .collect();
        out.sides = self.sides(&out.rows, &places);
        out.rows.sort_by(|a, b| b.covers.total_cmp(&a.covers).then(a.piece.cmp(&b.piece)));
        out
    }

    /// The places that two alike lie on, one as far left of the middle of
    /// the model as the other is right of it. A model looks along its first
    /// way, so its second goes from side to side.
    fn sides(&self, rows: &[Row], places: &[usize]) -> BTreeSet<u32> {
        let mut times: HashMap<u32, u32> = HashMap::new();
        rows.iter().for_each(|r| *times.entry(r.place).or_default() += r.round);
        times.retain(|_, n| *n == 2);
        let mut across: HashMap<u32, [f32; 2]> = HashMap::new();
        for (n, f) in self.unwrap.faces().iter().enumerate() {
            let Some(place) = self.unwrap.piece_of(n).map(|p| places[p as usize] as u32).filter(|p| times.contains_key(p)) else { continue };
            let [lo, hi] = across.entry(place).or_insert([f32::MAX, f32::MIN]);
            for at in f.at {
                (*lo, *hi) = (lo.min(at[1]), hi.max(at[1]));
            }
        }
        let both = |[lo, hi]: [f32; 2]| lo < 0.0 && hi > 0.0 && (lo + hi).abs() * 0.5 < (hi - lo) * OFF_MIDDLE;
        across.into_iter().filter(|(_, ends)| both(*ends)).map(|(place, _)| place).collect()
    }

    /// The piece `face` is in.
    pub fn piece_of(&self, face: u32) -> Option<u32> {
        self.unwrap.piece_of(self.index(face)?)
    }

    /// The faces of the piece `piece`, each once.
    pub fn faces_in(&self, piece: u32) -> Vec<u32> {
        let mut out: Vec<u32> = self.unwrap.piece(piece).map(|n| self.unwrap.faces()[n].name.face).collect();
        out.dedup();
        out
    }

    /// The other faces that lie where one of `faces` does, corner on corner.
    pub fn sharing(&self, faces: &[u32]) -> Vec<u32> {
        let ours: HashSet<u32> = faces.iter().copied().collect();
        let places: HashSet<_> = faces.iter().filter_map(|n| self.unwrap.on_picture(self.index(*n)?)).map(|uv| key(&uv)).collect();
        let all = self.unwrap.faces().iter().enumerate();
        let lies = |n: usize| self.unwrap.on_picture(n).is_some_and(|uv| places.contains(&key(&uv)));
        all.filter(|(n, f)| !ours.contains(&f.name.face) && lies(*n)).map(|(_, f)| f.name.face).collect()
    }

    /// The lines round `faces` on the picture, in pixels: the sides only one
    /// of them has. Faces that lie on each other count as one.
    pub fn rim_of(&self, faces: &[u32]) -> Vec<Line> {
        let mut laid = HashSet::new();
        let mut seen: HashMap<[[i64; 2]; 2], (usize, u32)> = HashMap::new();
        let mut sides = Vec::new();
        for uv in faces.iter().filter_map(|n| self.unwrap.on_picture(self.index(*n)?)) {
            if !laid.insert(key(&uv)) {
                continue;
            }
            for k in 0..3 {
                let side = [uv[k], uv[(k + 1) % 3]];
                let mut ends = side.map(|p| p.map(|v| (f64::from(v) * 65_536.0).round() as i64));
                ends.sort_unstable();
                let of = seen.entry(ends).or_insert_with(|| {
                    sides.push(side);
                    (sides.len() - 1, 0)
                });
                of.1 += 1;
            }
        }
        let mut alone: Vec<usize> = seen.into_values().filter_map(|(at, times)| (times == 1).then_some(at)).collect();
        alone.sort_unstable();
        let lines: Vec<Line> = alone.into_iter().map(|at| sides[at]).collect();
        bitmap_edit::unwrap::in_pixels(&lines, self.size)
    }
}

/// The place each piece lies on: a number that those on the same one share.
fn places(sums: &[Sum]) -> Vec<usize> {
    let mut of: Vec<usize> = (0..sums.len()).collect();
    let mut join = |a: usize, b: usize| {
        let (a, b) = (root(&mut of, a), root(&mut of, b));
        of[a.max(b)] = a.min(b);
    };
    let mut first = HashMap::new();
    let mut over: HashMap<u32, Vec<usize>> = HashMap::new();
    for (n, s) in sums.iter().enumerate() {
        for k in &s.keys {
            join(*first.entry(*k).or_insert(n), n);
        }
        for c in &s.cells {
            over.entry(*c).or_default().push(n);
        }
    }
    let mut both: HashMap<(usize, usize), usize> = HashMap::new();
    for on in over.values().filter(|on| (2..=CROWD).contains(&on.len())) {
        for (i, a) in on.iter().enumerate() {
            for b in &on[i + 1..] {
                *both.entry((*a, *b)).or_default() += 1;
            }
        }
    }
    for ((a, b), n) in both {
        if [a, b].iter().all(|p| n as f32 >= sums[*p].cells.len() as f32 * SAME) {
            join(a, b);
        }
    }
    (0..sums.len()).map(|n| root(&mut of, n)).collect()
}
