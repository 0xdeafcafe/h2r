//! Faces taken hold of together on the picture: the box they lie in, what a
//! move, a turn or a size of it does to their corners, and the room there is
//! for them somewhere else (docs/apps/studio/design/model.md, "Wrap").
//! Places are in the pixels of the picture.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::Laid;
use super::pieces::{CELLS, Row, cells, room_on_model};

/// Two opposite corners of a box.
pub type Ends = [[f32; 2]; 2];

/// Where a place on the picture goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Map(pub [[f32; 3]; 2]);

impl Map {
    pub const NONE: Self = Self([[1.0, 0.0, 0.0], [0.0, 1.0, 0.0]]);

    pub fn shift([x, y]: [f32; 2]) -> Self {
        Self([[1.0, 0.0, x], [0.0, 1.0, y]])
    }

    /// `rows` with `at` staying where it is.
    fn about([x, y]: [f32; 2], rows: [[f32; 2]; 2]) -> Self {
        Self([[rows[0][0], rows[0][1], x - rows[0][0] * x - rows[0][1] * y], [rows[1][0], rows[1][1], y - rows[1][0] * x - rows[1][1] * y]])
    }

    /// Clockwise as it is seen, in degrees.
    pub fn turn(at: [f32; 2], degrees: f32) -> Self {
        let (s, c) = degrees.to_radians().sin_cos();
        Self::about(at, [[c, -s], [s, c]])
    }

    pub fn size(at: [f32; 2], [x, y]: [f32; 2]) -> Self {
        Self::about(at, [[x, 0.0], [0.0, y]])
    }

    pub fn at(&self, p: [f32; 2]) -> [f32; 2] {
        self.0.map(|r| r[0] * p[0] + r[1] * p[1] + r[2])
    }

    /// It leaves faces with room, somewhere.
    fn sound(&self) -> bool {
        let [[a, b, _], [c, d, _]] = self.0;
        self.0.iter().flatten().all(|v| v.is_finite()) && (a * d - b * c).abs() > 1e-6
    }
}

/// Those of the held faces that lie on one copy of the picture together.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub faces: Vec<u32>,
    copy: [f32; 2],
}

/// Faces taken hold of together.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub parts: Vec<Part>,
    /// Where they lie: each piece whole, on the copy most of it is on.
    pub corners: Vec<[[f32; 2]; 3]>,
    pub ends: Ends,
}

impl Held {
    pub fn middle(&self) -> [f32; 2] {
        [0, 1].map(|i| (self.ends[0][i] + self.ends[1][i]) * 0.5)
    }

    pub fn size(&self) -> [f32; 2] {
        [0, 1].map(|i| self.ends[1][i] - self.ends[0][i])
    }

    /// There is a box to take hold of.
    pub fn has_room(&self) -> bool {
        self.size().iter().all(|v| *v > 0.01)
    }

    /// How far the longest side round them leans from the picture's own
    /// lines, in degrees: 45 at the most.
    pub fn leans(&self) -> Option<f32> {
        let mut sides: HashMap<[[i64; 2]; 2], ([[f32; 2]; 2], u32)> = HashMap::new();
        for c in &self.corners {
            for k in 0..3 {
                let side = [c[k], c[(k + 1) % 3]];
                let mut ends = side.map(|p| p.map(|v| (f64::from(v) * 256.0).round() as i64));
                ends.sort_unstable();
                sides.entry(ends).or_insert((side, 0)).1 += 1;
            }
        }
        let round = sides.into_iter().filter(|(_, (_, times))| *times == 1);
        let long = |[a, b]: [[f32; 2]; 2]| (b[0] - a[0]).hypot(b[1] - a[1]);
        let (_, ([a, b], _)) = round.max_by(|(k, (a, _)), (l, (b, _))| long(*a).total_cmp(&long(*b)).then(l.cmp(k)))?;
        let angle = (b[1] - a[1]).atan2(b[0] - a[0]).to_degrees();
        Some(angle - (angle / 90.0).round() * 90.0)
    }
}

/// What of the picture is in use, a cell at a time.
pub struct Room {
    /// How many cells left of and over each corner are.
    used: Vec<u32>,
}

const ACROSS: usize = CELLS as usize;

/// Whether each cell is one of `cells`.
fn grid(cells: &HashSet<u32>) -> Vec<bool> {
    let mut out = vec![false; ACROSS * ACROSS];
    for n in cells {
        if let Some(cell) = out.get_mut(*n as usize) {
            *cell = true;
        }
    }
    out
}

impl Room {
    /// With the cells of [`grid`] that are in use.
    fn new(cells: &[bool]) -> Self {
        let wide = ACROSS + 1;
        let mut used = vec![0u32; wide * wide];
        for y in 0..ACROSS {
            let mut row = 0;
            for x in 0..ACROSS {
                row += u32::from(cells[y * ACROSS + x]);
                used[(y + 1) * wide + x + 1] = used[y * wide + x + 1] + row;
            }
        }
        Self { used }
    }

    fn empty(&self, [x, y]: [usize; 2], [w, h]: [usize; 2]) -> bool {
        let at = |x: usize, y: usize| self.used[y * (ACROSS + 1) + x];
        at(x + w, y + h) + at(x, y) == at(x + w, y) + at(x, y + h)
    }

    /// Where a box of `size`, a share of the picture each way, has room with
    /// `gap` of it round it: the first such place from the top left.
    pub fn find(&self, size: [f32; 2], gap: [f32; 2]) -> Option<[f32; 2]> {
        let cells = |v: f32| (v.max(0.0) * CELLS as f32).ceil() as usize;
        // A cell counts as used when its middle is, so one more is kept.
        let gap = gap.map(|v| cells(v) + 1);
        let need = [0, 1].map(|i| cells(size[i]).max(1) + 2 * gap[i]);
        if need.iter().any(|n| *n > ACROSS) {
            return None;
        }
        let rows = 0..=ACROSS - need[1];
        let at = rows.flat_map(|y| (0..=ACROSS - need[0]).map(move |x| [x, y])).find(|at| self.empty(*at, need))?;
        Some([0, 1].map(|i| (at[i] + gap[i]) as f32 / CELLS as f32))
    }
}

/// Which of the boxes `of` such sizes is put down when: the tallest first.
fn tallest(of: &[[f32; 2]]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..of.len()).collect();
    order.sort_by(|a, b| of[*b][1].total_cmp(&of[*a][1]).then(a.cmp(b)));
    order
}

/// Where `put` has all boxes stand at the largest scale it finds room at,
/// 1 being the most.
fn largest(put: impl Fn(f32) -> Option<Vec<[f32; 2]>>) -> Option<(f32, Vec<[f32; 2]>)> {
    if let Some(at) = put(1.0) {
        return Some((1.0, at));
    }
    let (mut lo, mut hi, mut best) = (0.0f32, 1.0f32, None);
    for _ in 0..24 {
        let mid = (lo + hi) * 0.5;
        match put(mid) {
            Some(at) => (lo, best) = (mid, Some((mid, at))),
            None => hi = mid,
        }
    }
    best.filter(|(scale, _)| *scale > 1e-3)
}

/// Puts boxes `of` such sizes on a picture of `size` with `gap` round each,
/// on shelves, the tallest first: how much smaller they all are, and where
/// each stands.
pub fn shelves(of: &[[f32; 2]], size: [f32; 2], gap: f32) -> Option<(f32, Vec<[f32; 2]>)> {
    let order = tallest(of);
    let put = |scale: f32| {
        let mut at = vec![[0.0; 2]; of.len()];
        let (mut x, mut y, mut tall) = (gap, gap, 0.0f32);
        for &n in &order {
            // Each starts on a whole pixel.
            let [w, h] = of[n].map(|v| (v * scale).ceil());
            if x + w + gap > size[0] && x > gap {
                (x, y, tall) = (gap, y + tall + gap, 0.0);
            }
            if x + w + gap > size[0] || y + h + gap > size[1] {
                return None;
            }
            at[n] = [x, y];
            x += w + gap;
            tall = tall.max(h);
        }
        Some(at)
    };
    largest(put)
}

/// The same on a picture that others lie on, at `taken`: each box stands in
/// the first place that has room for it.
fn between(taken: &HashSet<u32>, of: &[[f32; 2]], size: [f32; 2], gap: f32) -> Option<(f32, Vec<[f32; 2]>)> {
    let (order, taken) = (tallest(of), grid(taken));
    let share = |v: [f32; 2]| [0, 1].map(|i| v[i] / size[i].max(1.0));
    let put = |scale: f32| {
        let (mut at, mut used) = (vec![[0.0; 2]; of.len()], taken.clone());
        for &n in &order {
            let wide = of[n].map(|v| (v * scale).ceil());
            let to = Room::new(&used).find(share(wide), share([gap; 2]))?;
            // Each starts on a whole pixel.
            at[n] = [0, 1].map(|i| (to[i] * size[i]).ceil());
            let from = share(at[n]).map(|v| (v * CELLS as f32) as usize);
            let end = share([0, 1].map(|i| at[n][i] + wide[i])).map(|v| ((v * CELLS as f32).ceil() as usize).min(ACROSS));
            for y in from[1]..end[1] {
                used[y * ACROSS + from[0].min(end[0])..y * ACROSS + end[0]].fill(true);
            }
        }
        Some(at)
    };
    largest(put)
}

/// Evening out makes a piece no more times as large or as small than this,
/// and leaves one that is this near alone.
const MOST_EVEN: f32 = 64.0;
const NEARLY: f32 = 0.02;
/// The room between two pieces, in pixels.
pub const GAP: f32 = 4.0;

impl Laid {
    pub(super) fn pixels(&self) -> [f32; 2] {
        self.size.map(|v| v as f32)
    }

    /// Takes hold of `faces`. Nothing when none of them is of the material.
    pub fn hold(&self, faces: &[u32]) -> Option<Held> {
        let mut by: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
        for n in faces {
            by.entry(self.piece_of(*n)?).or_default().push(*n);
        }
        let size = self.pixels();
        let (mut parts, mut corners, mut ends) = (Vec::new(), Vec::new(), None::<Ends>);
        let grow = |of: &mut Option<Ends>, p: [f32; 2]| {
            let [lo, hi] = of.get_or_insert([p, p]);
            for i in 0..2 {
                (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i]));
            }
        };
        for faces in by.into_values() {
            let all: Vec<[[f32; 2]; 3]> = faces.iter().filter_map(|n| Some(self.unwrap.faces()[self.index(*n)?].uv)).collect();
            let mut own = None;
            all.iter().flatten().for_each(|p| grow(&mut own, *p));
            let own: Ends = own?;
            let copy = [0, 1].map(|i| ((own[0][i] + own[1][i]) * 0.5).floor());
            for c in all {
                let c = c.map(|p| [0, 1].map(|i| (p[i] - copy[i]) * size[i]));
                c.iter().for_each(|p| grow(&mut ends, *p));
                corners.push(c);
            }
            parts.push(Part { faces, copy });
        }
        Some(Held { parts, corners, ends: ends? })
    }

    /// What `map` is to the corners of `part` as the mesh has them: before
    /// its material repeats the picture and wherever past it they lie.
    pub fn of_corners(&self, map: &Map, part: &Part) -> [[f32; 3]; 2] {
        let size = self.pixels();
        // A pixel is `by` times the corner's own number, and `off`.
        let by = [0, 1].map(|i| size[i] * self.tile.times[i]);
        let off = [0, 1].map(|i| size[i] * (self.tile.from[i] - part.copy[i]));
        [0, 1].map(|i| {
            let [a, b, t] = map.0[i];
            if by[i] == 0.0 {
                return if i == 0 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
            }
            [a * by[0] / by[i], b * by[1] / by[i], (a * off[0] + b * off[1] + t - off[i]) / by[i]]
        })
    }

    /// The room on the picture with `faces` taken off it. What others of the
    /// model lie on has none.
    pub fn room_without(&self, faces: &[u32]) -> Room {
        let gone: HashSet<u32> = faces.iter().copied().collect();
        let mut used = self.others().clone();
        for (n, f) in self.unwrap.faces().iter().enumerate().filter(|(_, f)| !gone.contains(&f.name.face)) {
            if f.uv != [f.uv[0]; 3]
                && let Some(uv) = self.unwrap.on_picture(n)
            {
                cells(&uv, &mut used);
            }
        }
        Room::new(&grid(&used))
    }

    /// Where `held` would have a place of its own, as a move of it.
    pub fn own_place(&self, held: &Held) -> Option<Map> {
        let (size, faces) = (self.pixels(), held.parts.iter().flat_map(|p| p.faces.iter().copied()).collect::<Vec<_>>());
        let share = |v: [f32; 2]| [0, 1].map(|i| v[i] / size[i].max(1.0));
        // Those that wear its place stay on it.
        let to = self.room_without(&faces).find(share(held.size()), share([GAP; 2]))?;
        Some(Map::shift([0, 1].map(|i| (to[i] * size[i]).ceil() - held.ends[0][i])))
    }

    /// How wide a square, in pixels, `held` gets when it is laid out again
    /// from the model as sharp as the rest, with `fills` of that covered, and
    /// where that stands: where it lies, else where there is room.
    pub fn flat_place(&self, held: &Held, fills: f32) -> (f32, [f32; 2]) {
        let size = self.pixels();
        let faces = held.parts.iter().flat_map(|p| &p.faces);
        let model: f32 = faces.filter_map(|n| self.index(*n)).map(|n| room_on_model(&self.unwrap.faces()[n].at)).sum();
        let least = size[0].min(size[1]);
        let usual = self.survey().usual * size[0] * size[1];
        // Nothing to go by, as on a model whose faces all lack a place: a
        // half of the picture's side.
        let square = if usual > 0.0 { (usual * model / fills).sqrt() } else { least * 0.5 };
        let square = square.clamp(1.0, least);
        let all: Vec<u32> = held.parts.iter().flat_map(|p| p.faces.iter().copied()).collect();
        let share = |v: f32| size.map(|s| v / s.max(1.0));
        let free = || self.room_without(&all).find(share(square), share(GAP)).map(|at| [0, 1].map(|i| at[i] * size[i]));
        let at = if held.has_room() { Some(held.ends[0]) } else { free() }.unwrap_or(held.ends[0]);
        (square, [0, 1].map(|i| at[i].min(size[i] - square).max(0.0).floor()))
    }

    /// What puts corners that lie in a square from 0 to 1 into one `square`
    /// pixels wide at `at`.
    pub fn from_square(&self, square: f32, at: [f32; 2]) -> [[f32; 3]; 2] {
        let size = self.pixels();
        let row = |i: usize| {
            let by = size[i] * self.tile.times[i];
            if by == 0.0 { (1.0, 0.0) } else { (square / by, (at[i] - size[i] * self.tile.from[i]) / by) }
        };
        let ((x, left), (y, top)) = (row(0), row(1));
        [[x, 0.0, left], [0.0, y, top]]
    }

    /// Where every piece goes to lie on the picture beside the others and
    /// what else of the model is there: those that share a place still do.
    pub fn packed(&self) -> Result<Vec<(Held, Map)>, String> {
        self.arranged(|_| 1.0)
    }

    /// The same, with the pieces `faces` are of made `sharp` times as sharp
    /// as usual here, or all of them when there are none.
    pub fn evened(&self, faces: &[u32], sharp: f32) -> Result<Vec<(Held, Map)>, String> {
        let of: HashSet<u32> = faces.iter().filter_map(|n| self.piece_of(*n)).collect();
        let to = |row: &Row| {
            let picked = of.is_empty() || of.contains(&row.piece);
            if picked && row.sharp.is_finite() && row.sharp > 0.0 { (sharp / row.sharp).clamp(1.0 / MOST_EVEN, MOST_EVEN) } else { 1.0 }
        };
        if self.survey().rows.iter().all(|r| (to(r) - 1.0).abs() < NEARLY) {
            return Err(match (of.is_empty(), (sharp - 1.0).abs() < NEARLY) {
                (true, true) => "They are all as sharp as each other already".to_owned(),
                (false, true) => "It is as sharp as usual here already".to_owned(),
                (true, false) => format!("They are all {sharp:.1}× the usual already"),
                (false, false) => format!("It is {sharp:.1}× the usual already"),
            });
        }
        self.arranged(to)
    }

    /// Every place on the picture beside the others, each as many times as
    /// large as `sized` says of its pieces.
    fn arranged(&self, sized: impl Fn(&Row) -> f32) -> Result<Vec<(Held, Map)>, String> {
        if self.tile.times != [1.0; 2] {
            return Err("Its picture repeats, so nothing has to fit in it".to_owned());
        }
        let survey = self.survey();
        let mut places: BTreeMap<u32, (f32, Vec<u32>)> = BTreeMap::new();
        for row in &survey.rows {
            // Of those that share it, one that changes says for all.
            let own = sized(row);
            let (by, faces) = places.entry(row.place).or_insert((own, Vec::new()));
            if *by == 1.0 {
                *by = own;
            }
            faces.extend(self.faces_in(row.piece));
        }
        let held: Vec<(Held, f32)> = places.into_values().filter_map(|(by, faces)| Some((self.hold(&faces)?, by))).collect();
        let sizes: Vec<[f32; 2]> = held.iter().map(|(h, by)| h.size().map(|v| v * by)).collect();
        let (all, at) = if self.others().is_empty() {
            shelves(&sizes, self.pixels(), GAP).ok_or("There are more pieces than the picture has room for")?
        } else {
            between(self.others(), &sizes, self.pixels(), GAP).ok_or("There is no room for them, as other faces of the model lie on the rest of the picture")?
        };
        let to = |(held, by): (Held, f32), at: [f32; 2]| {
            let scale = all * by;
            let map = Map([[scale, 0.0, at[0] - scale * held.ends[0][0]], [0.0, scale, at[1] - scale * held.ends[0][1]]]);
            (held, map)
        };
        Ok(held.into_iter().zip(at).map(|(h, at)| to(h, at)).collect())
    }
}

/// `map`, or why it is not one to use.
pub fn sound(map: Map) -> Result<Map, String> {
    if map.sound() { Ok(map) } else { Err("That would leave the faces with no place on the picture".to_owned()) }
}
