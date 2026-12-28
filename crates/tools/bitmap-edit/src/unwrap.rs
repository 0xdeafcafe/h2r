//! How a picture lies on what wears it, to look at from either side
//! (docs/tools/bitmap-edit/picture-document.md, "How it lies on a model"):
//! which face is at a place on the picture, the pieces its faces hang
//! together in, the lines of each to draw over the picture, and how far a
//! face stretches it.
//!
//! The caller says what the faces are ([`Face`]). One it has as more than
//! one triangle is several of one name ([`FaceName`]): they are found, and
//! outlined, as one.
//!
//! Places on a picture are 0 to 1 across and down it, and past that where
//! it repeats.

use std::collections::{HashMap, HashSet};

/// Corners are one within this much of a picture.
const SAME_UV: f32 = 4096.0;
/// Corners are one within this much of a world unit.
const SAME_AT: f32 = 8192.0;
/// Squares of [`checker`] along the shorter side of the picture.
const SQUARES: u32 = 16;
/// A stretch of this much, or of one over it, has the strongest colour.
pub(crate) const MOST_STRETCH: f32 = 4.0;

/// What the caller calls a face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FaceName {
    /// The part of the model, or the piece of the level, it is in.
    pub section: u32,
    pub face: u32,
}

/// A triangle of what wears the picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Face {
    pub name: FaceName,
    pub material: u32,
    pub at: [[f32; 3]; 3],
    /// Where its corners lie on the picture.
    pub uv: [[f32; 2]; 3],
}

/// Which lines of it to draw.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lines {
    /// Round every face.
    #[default]
    Faces,
    /// Round each piece only.
    Pieces,
}

/// Where they are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lay {
    /// Each face where its pixels are: a picture that repeats has them all
    /// on the one copy of it.
    #[default]
    OnPicture,
    /// Each face where its corners say, however far past the picture.
    AsItIs,
}

/// A line on a picture.
pub type Line = [[f32; 2]; 2];

/// `lines` in the pixels of a picture of `size`.
pub fn in_pixels(lines: &[Line], size: [u32; 2]) -> Vec<Line> {
    let to = |p: [f32; 2]| [p[0] * size[0] as f32, p[1] * size[1] as f32];
    lines.iter().map(|l| l.map(to)).collect()
}

/// What the faces show, to see how the picture lies on them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Look {
    /// The picture.
    #[default]
    Own,
    /// Squares in its place ([`checker`]).
    Checker,
    /// How far each stretches it ([`stretch_colour`]).
    Stretch,
}

impl Look {
    pub const ALL: [Look; 3] = [Look::Own, Look::Checker, Look::Stretch];

    pub fn id(self) -> &'static str {
        match self {
            Look::Own => "own",
            Look::Checker => "checker",
            Look::Stretch => "stretch",
        }
    }

    pub fn parse(id: &str) -> Option<Look> {
        Self::ALL.into_iter().find(|l| l.id() == id)
    }
}

/// The faces of what wears a picture, laid out.
#[derive(Clone, Debug, Default)]
pub struct Unwrap {
    faces: Vec<Face>,
    /// The piece each face is in.
    pieces: Vec<u32>,
    count: u32,
    first: HashMap<FaceName, usize>,
    /// The sides that hold nothing together.
    cuts: HashSet<(FaceName, u8)>,
}

fn key_uv(p: [f32; 2]) -> [i64; 2] {
    p.map(|v| (f64::from(v) * f64::from(SAME_UV)).round() as i64)
}

fn key_at(p: [f32; 3]) -> [i64; 3] {
    p.map(|v| (f64::from(v) * f64::from(SAME_AT)).round() as i64)
}

/// What tells a corner that is at `at` and lies at `uv` from others: corners
/// closer than can be told apart have one key.
pub fn corner_key(at: [f32; 3], uv: [f32; 2]) -> ([i64; 3], [i64; 2]) {
    (key_at(at), key_uv(uv))
}

fn ordered<K: Ord>(a: K, b: K) -> [K; 2] {
    if a <= b { [a, b] } else { [b, a] }
}

/// The whole pictures between the first copy and the one `uv` lies on.
fn copy_of(uv: &[[f32; 2]; 3]) -> [f32; 2] {
    [0, 1].map(|i| ((uv[0][i] + uv[1][i] + uv[2][i]) / 3.0).floor())
}

fn moved(uv: [[f32; 2]; 3], by: [f32; 2]) -> [[f32; 2]; 3] {
    uv.map(|p| [p[0] - by[0], p[1] - by[1]])
}

fn sound(f: &Face) -> bool {
    let whole = |v: &f32| v.is_finite() && v.abs() < 1e6;
    f.at.iter().flatten().all(whole) && f.uv.iter().flatten().all(whole)
}

fn inside(t: &[[f32; 2]; 3], p: [f32; 2]) -> bool {
    let side =
        |a: [f32; 2], b: [f32; 2]| (b[0] - a[0]) * (p[1] - a[1]) - (b[1] - a[1]) * (p[0] - a[0]);
    let s = [side(t[0], t[1]), side(t[1], t[2]), side(t[2], t[0])];
    // A face with no room on the picture is nowhere on it.
    s.iter().any(|v| *v != 0.0) && (s.iter().all(|v| *v >= 0.0) || s.iter().all(|v| *v <= 0.0))
}

fn root(of: &mut [u32], mut n: u32) -> u32 {
    while of[n as usize] != n {
        of[n as usize] = of[of[n as usize] as usize];
        n = of[n as usize];
    }
    n
}

impl Unwrap {
    /// Lays out `faces`. One whose numbers are not sound is left out.
    pub fn new(faces: Vec<Face>) -> Unwrap {
        Self::cut(faces, &HashSet::new())
    }

    /// The same, with `cuts` between faces that lie side by side: sides that
    /// hold nothing together, each by its face and the corner it starts from.
    /// Both faces beside one are to name it.
    pub fn cut(faces: Vec<Face>, cuts: &HashSet<(FaceName, u8)>) -> Unwrap {
        let faces: Vec<Face> = faces.into_iter().filter(sound).collect();
        let mut of: Vec<u32> = (0..faces.len() as u32).collect();
        let mut first = HashMap::new();
        let mut edges = HashMap::new();
        for (n, f) in faces.iter().enumerate() {
            let n = n as u32;
            let mut join = |with: u32| {
                let (a, b) = (root(&mut of, n), root(&mut of, with));
                of[a.max(b) as usize] = a.min(b);
            };
            join(*first.entry(f.name).or_insert(n as usize) as u32);
            for k in 0..3 {
                if cuts.contains(&(f.name, k as u8)) {
                    continue;
                }
                let end = |i: usize| (key_at(f.at[i]), key_uv(f.uv[i]));
                // One edge of the model that lies in one place on the
                // picture holds the faces beside it together.
                let edge = (f.material, ordered(end(k), end((k + 1) % 3)));
                join(*edges.entry(edge).or_insert(n));
            }
        }
        let mut numbers = HashMap::new();
        let pieces = (0..faces.len() as u32)
            .map(|n| {
                let next = numbers.len() as u32;
                *numbers.entry(root(&mut of, n)).or_insert(next)
            })
            .collect();
        Unwrap {
            count: numbers.len() as u32,
            faces,
            pieces,
            first,
            cuts: cuts.clone(),
        }
    }

    fn is_cut(&self, f: &Face, k: usize) -> bool {
        !self.cuts.is_empty() && self.cuts.contains(&(f.name, k as u8))
    }

    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// How many pieces the faces hang together in.
    pub fn pieces(&self) -> u32 {
        self.count
    }

    /// The first triangle of the face `name`.
    pub fn index_of(&self, name: FaceName) -> Option<usize> {
        self.first.get(&name).copied()
    }

    /// The piece the triangle `face` is in.
    pub fn piece_of(&self, face: usize) -> Option<u32> {
        self.pieces.get(face).copied()
    }

    /// The triangles of the piece `piece`.
    pub fn piece(&self, piece: u32) -> impl Iterator<Item = usize> {
        let numbered = self.pieces.iter().enumerate();
        numbered.filter_map(move |(n, p)| (*p == piece).then_some(n))
    }

    /// Every triangle of `material` that shows the place `uv` of its
    /// picture, on whichever copy of it.
    pub fn all_at(&self, uv: [f32; 2], material: u32) -> impl Iterator<Item = usize> {
        let faces = self.faces.iter().enumerate();
        faces.filter_map(move |(n, f)| (f.material == material && shows(&f.uv, uv)).then_some(n))
    }

    /// The first of [`Unwrap::all_at`].
    pub fn at(&self, uv: [f32; 2], material: u32) -> Option<usize> {
        self.all_at(uv, material).next()
    }

    /// The one of [`Unwrap::all_at`] that comes after `last`, and after the
    /// last of them the first again: a press at one place goes through
    /// every face that lies there. The first when `last` lies elsewhere.
    pub fn next_at(&self, uv: [f32; 2], material: u32, last: Option<usize>) -> Option<usize> {
        let mut there = self.all_at(uv, material);
        let first = there.next()?;
        let mut all = std::iter::once(first).chain(there);
        let after = all.any(|n| Some(n) == last).then(|| all.next()).flatten();
        Some(after.unwrap_or(first))
    }

    /// Where the corners of the triangle `face` lie on the first copy of the
    /// picture ([`Lay::OnPicture`]).
    pub fn on_picture(&self, face: usize) -> Option<[[f32; 2]; 3]> {
        let uv = self.faces.get(face)?.uv;
        Some(moved(uv, copy_of(&uv)))
    }

    /// The lines round `faces` on the model: the sides that only one of
    /// them has.
    pub fn on_model(&self, faces: impl IntoIterator<Item = usize>) -> Vec<[[f32; 3]; 2]> {
        let mut seen: HashMap<[[i64; 3]; 2], (usize, u32)> = HashMap::new();
        let mut lines = Vec::new();
        for f in faces.into_iter().filter_map(|n| self.faces.get(n)) {
            for k in 0..3 {
                let line = [f.at[k], f.at[(k + 1) % 3]];
                let [a, b] = line.map(key_at);
                let of = seen.entry(ordered(a, b)).or_insert_with(|| {
                    lines.push(line);
                    (lines.len() - 1, 0)
                });
                of.1 += 1;
            }
        }
        let mut alone = vec![false; lines.len()];
        for (at, times) in seen.into_values() {
            alone[at] = times == 1;
        }
        let kept = lines.into_iter().zip(alone);
        kept.filter_map(|(l, alone)| alone.then_some(l)).collect()
    }

    /// For each triangle the sides, from corner `k` to the next, that no
    /// other has in the same place of both the model and the picture: where
    /// its piece ends.
    pub fn ends(&self) -> Vec<[bool; 3]> {
        let side = |f: &Face, k: usize| {
            let end = |i: usize| (key_at(f.at[i]), key_uv(f.uv[i]));
            (f.material, ordered(end(k), end((k + 1) % 3)))
        };
        let mut times: HashMap<_, u32> = HashMap::new();
        for f in &self.faces {
            for k in 0..3 {
                *times.entry(side(f, k)).or_insert(0) += 1;
            }
        }
        let alone = |f: &Face| [0, 1, 2].map(|k| times[&side(f, k)] == 1 || self.is_cut(f, k));
        self.faces.iter().map(alone).collect()
    }

    /// The lines of `material` on its picture, each once.
    pub fn outline(&self, material: u32, lines: Lines, lay: Lay) -> Vec<Line> {
        let of = (0..self.faces.len()).filter(|n| self.faces[*n].material == material);
        self.lines(of, lines, lay)
    }

    /// The lines round the face the triangle `face` is of.
    pub fn face_outline(&self, face: usize, lay: Lay) -> Vec<Line> {
        let Some(name) = self.faces.get(face).map(|f| f.name) else {
            return Vec::new();
        };
        let of = (0..self.faces.len()).filter(|n| self.faces[*n].name == name);
        self.lines(of, Lines::Faces, lay)
    }

    /// The lines round the piece `piece`.
    pub fn piece_outline(&self, piece: u32, lay: Lay) -> Vec<Line> {
        self.lines(self.piece(piece), Lines::Pieces, lay)
    }

    fn lines(&self, of: impl Iterator<Item = usize>, lines: Lines, lay: Lay) -> Vec<Line> {
        // What a side is round: a piece, or a face.
        let round = |n: usize| match lines {
            Lines::Faces => (0, Some(self.faces[n].name)),
            Lines::Pieces => (self.pieces[n], None),
        };
        let side = |uv: &[[f32; 2]; 3], k: usize| ordered(key_uv(uv[k]), key_uv(uv[(k + 1) % 3]));
        let of: Vec<usize> = of.collect();
        // Two triangles of it have the sides inside it. That goes by where
        // the corners say they are: on the picture itself, two that meet at
        // the end of a copy lie at both ends of it.
        let mut times: HashMap<_, u32> = HashMap::new();
        let mut laid = HashSet::new();
        for &n in &of {
            let uv = &self.faces[n].uv;
            // The halves of a mirrored model lie in the same place: once is
            // enough.
            let mut same = uv.map(key_uv);
            same.sort_unstable();
            if laid.insert((round(n), same)) {
                (0..3).for_each(|k| *times.entry((round(n), side(uv, k))).or_insert(0) += 1);
            }
        }
        let mut drawn = HashSet::new();
        let mut all = Vec::new();
        for n in of {
            let uv = self.faces[n].uv;
            let to = match lay {
                Lay::OnPicture => moved(uv, copy_of(&uv)),
                Lay::AsItIs => uv,
            };
            for k in 0..3 {
                // A cut shows, though it goes no further than into a piece.
                let ends = times[&(round(n), side(&uv, k))] == 1 || self.is_cut(&self.faces[n], k);
                if ends && drawn.insert(side(&to, k)) {
                    all.push([to[k], to[(k + 1) % 3]]);
                }
            }
        }
        all
    }

    /// How far each triangle of `material` stretches its picture of `size`
    /// pixels, beside the usual for them: 1 is as usual, 2 has its pixels
    /// twice as wide one way, a half has them half as wide. One with no
    /// room on the model or the picture is left out.
    pub fn stretches(&self, material: u32, size: [u32; 2]) -> Vec<(usize, f32)> {
        let size = size.map(|v| f64::from(v.max(1)));
        let mut rows = Vec::new();
        let (mut pixels, mut room) = (0.0, 0.0);
        for (n, f) in self.faces.iter().enumerate() {
            if f.material != material {
                continue;
            }
            if let Some((ways, area)) = ways(f, size) {
                pixels += ways[0] * ways[1] * area;
                room += area;
                rows.push((n, ways));
            }
        }
        if rows.is_empty() {
            return Vec::new();
        }
        let usual = (pixels / room).sqrt();
        let each = rows.into_iter().map(|(n, [most, least])| {
            // Pixels to a world unit, the most and the least any way: the
            // fewer there are, the wider each is.
            let (wide, narrow) = (usual / least, usual / most);
            let worst = if wide * narrow >= 1.0 { wide } else { narrow };
            (n, worst as f32)
        });
        each.collect()
    }
}

/// Whether the face `uv` shows the place `at` on some copy of the picture.
fn shows(uv: &[[f32; 2]; 3], at: [f32; 2]) -> bool {
    /// Copies looked at each way: a face over more is over all of it.
    const MOST: i32 = 64;
    let mut span = [(0, 0); 2];
    for i in 0..2 {
        let least = uv[0][i].min(uv[1][i]).min(uv[2][i]);
        let most = uv[0][i].max(uv[1][i]).max(uv[2][i]);
        // The whole numbers k with at + k between the two.
        let (from, to) = ((least - at[i]).ceil() as i32, (most - at[i]).floor() as i32);
        if to < from {
            return false;
        }
        span[i] = (from, to.min(from.saturating_add(MOST)));
    }
    (span[0].0..=span[0].1)
        .any(|x| (span[1].0..=span[1].1).any(|y| inside(uv, [at[0] + x as f32, at[1] + y as f32])))
}

/// How many pixels go to a world unit on `f`, the way there are the most
/// and the way there are the least, and its room on the model.
fn ways(f: &Face, size: [f64; 2]) -> Option<([f64; 2], f64)> {
    let sub = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|i| f64::from(a[i]) - f64::from(b[i]));
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (e1, e2) = (sub(f.at[1], f.at[0]), sub(f.at[2], f.at[0]));
    let along = dot(e1, e1).sqrt();
    if along <= 0.0 {
        return None;
    }
    // Flat, the corners are at (0, 0), (along, 0) and (x, y).
    let x = dot(e2, e1) / along;
    let y = (dot(e2, e2) - x * x).max(0.0).sqrt();
    if y <= along * 1e-6 {
        return None;
    }
    let uv = |k: usize| [0, 1].map(|i| (f64::from(f.uv[k][i]) - f64::from(f.uv[0][i])) * size[i]);
    let (u1, u2) = (uv(1), uv(2));
    let dx = u1.map(|v| v / along);
    let dy = [0, 1].map(|i| (u2[i] - dx[i] * x) / y);
    let (a, b, c) = (
        dx[0] * dx[0] + dx[1] * dx[1],
        dx[0] * dy[0] + dx[1] * dy[1],
        dy[0] * dy[0] + dy[1] * dy[1],
    );
    let half = ((a - c) * (a - c) / 4.0 + b * b).sqrt();
    let most = ((a + c) / 2.0 + half).sqrt();
    let least = ((dx[0] * dy[1] - dx[1] * dy[0]).abs()) / most;
    (least > 0.0 && least.is_finite()).then_some(([most, least], along * y / 2.0))
}

/// A picture of squares in two greys, as wide as they are high, to see how
/// a picture of `w` by `h` lies: RGBA.
pub fn checker(w: u32, h: u32) -> Vec<u8> {
    checker_each(w, h, (w.min(h) / SQUARES).max(1))
}

/// A checker picture with squares of `side` pixels.
pub fn checker_each(w: u32, h: u32, side: u32) -> Vec<u8> {
    let side = side.max(1);
    let mut out = Vec::with_capacity(w as usize * h as usize * 4);
    for y in 0..h {
        for x in 0..w {
            let v = if (x / side + y / side).is_multiple_of(2) {
                208
            } else {
                96
            };
            out.extend_from_slice(&[v, v, v, 255]);
        }
    }
    out
}

/// The colour of a stretch ([`Unwrap::stretches`]): grey as usual, red as
/// pixels are wider, blue as they are narrower.
pub fn stretch_colour(stretch: f32) -> [u8; 3] {
    const USUAL: [f32; 3] = [150.0, 150.0, 150.0];
    const WIDE: [f32; 3] = [226.0, 62.0, 40.0];
    const NARROW: [f32; 3] = [48.0, 104.0, 226.0];
    let k = (stretch.max(1e-6).log2() / MOST_STRETCH.log2()).clamp(-1.0, 1.0);
    let to = if k > 0.0 { WIDE } else { NARROW };
    [0, 1, 2].map(|i| (USUAL[i] + (to[i] - USUAL[i]) * k.abs()).round() as u8)
}

#[cfg(test)]
#[path = "unwrap_tests.rs"]
mod tests;
