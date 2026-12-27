//! Faces laid out by how they are seen, and not by how they hang together:
//! from ahead, each from the side it looks to, or round them as a label goes
//! round a tin (docs/apps/studio/design/model.md, "Wrap").

use std::collections::{BTreeMap, HashMap};
use std::f64::consts::{PI, TAU};

use super::{Corner, OnKey, on_key, ordered};
use crate::app::model_view::laid::Laid;
use crate::app::model_view::laid::held::{GAP, shelves};

/// Where it is looked from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Ahead,
    Sides,
    Round,
}

type V = [f64; 3];

fn less(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V, b: V) -> V {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn add(to: &mut V, by: V) {
    (0..3).for_each(|i| to[i] += by[i]);
}

/// `a` with a length of one, when it has any.
fn unit(a: V) -> Option<V> {
    let long = dot(a, a).sqrt();
    (long > 1e-12).then(|| a.map(|v| v / long))
}

/// Across and up as somebody sees them whom `to` points at.
fn seen(to: V) -> [V; 2] {
    let up = if to[2].abs() > 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 0.0, 1.0] };
    let up = unit(less(up, to.map(|v| v * dot(up, to)))).unwrap_or([0.0, 1.0, 0.0]);
    [cross(up, to), up]
}

/// A triangle by what is called a face of the mesh, its number, and where it
/// is.
struct Of {
    face: u32,
    whole: u32,
    at: [V; 3],
    /// Which way it looks, as long as it is large.
    looks: V,
}

/// A triangle and where its corners lie, a world unit to one, down is more.
type Flat = (u32, [[f64; 2]; 3]);

fn ahead(faces: &[&Of]) -> Option<Vec<Flat>> {
    let mut all = [0.0; 3];
    faces.iter().for_each(|f| add(&mut all, f.looks));
    Some(from(faces, unit(all)?))
}

fn from(faces: &[&Of], to: V) -> Vec<Flat> {
    let [across, up] = seen(to);
    faces.iter().map(|f| (f.face, f.at.map(|p| [dot(p, across), -dot(p, up)]))).collect()
}

/// By the side each face looks to, and of those what hangs together.
fn sides(faces: &[Of]) -> Vec<Vec<Flat>> {
    let mut looks: HashMap<u32, V> = HashMap::new();
    faces.iter().for_each(|f| add(looks.entry(f.whole).or_default(), f.looks));
    let side = |f: &Of| {
        let to = looks[&f.whole];
        let way = (0..3).max_by(|a, b| to[*a].abs().total_cmp(&to[*b].abs())).unwrap_or(0);
        (way, to[way] < 0.0)
    };
    let mut of: Vec<usize> = (0..faces.len()).collect();
    fn root(of: &mut [usize], mut n: usize) -> usize {
        while of[n] != n {
            of[n] = of[of[n]];
            n = of[n];
        }
        n
    }
    let mut edges: HashMap<((usize, bool), [OnKey; 2]), usize> = HashMap::new();
    for (n, f) in faces.iter().enumerate() {
        let at = f.at.map(|p| on_key(p.map(|v| v as f32)));
        for k in 0..3 {
            let other = *edges.entry((side(f), ordered(at[k], at[(k + 1) % 3]))).or_insert(n);
            let (a, b) = (root(&mut of, n), root(&mut of, other));
            of[a.max(b)] = a.min(b);
        }
    }
    let mut out: BTreeMap<usize, Vec<&Of>> = BTreeMap::new();
    for (n, f) in faces.iter().enumerate() {
        out.entry(root(&mut of, n)).or_default().push(f);
    }
    let laid = |of: Vec<&Of>| {
        let (way, back) = side(of[0]);
        let mut to = [0.0; 3];
        to[way] = if back { -1.0 } else { 1.0 };
        from(&of, to)
    };
    out.into_values().map(laid).collect()
}

/// The line that the faces look the least along: what they go round.
fn axis(faces: &[Of]) -> V {
    let mut rows = [[0.0f64; 3]; 3];
    for f in faces {
        let Some(to) = unit(f.looks) else { continue };
        let much = dot(f.looks, f.looks).sqrt();
        (0..3).for_each(|i| (0..3).for_each(|k| rows[i][k] -= much * to[i] * to[k]));
    }
    let all = -(rows[0][0] + rows[1][1] + rows[2][2]);
    (0..3).for_each(|i| rows[i][i] += all);
    let mut to = [0.36, 0.48, 0.8];
    for _ in 0..128 {
        to = unit(rows.map(|r| dot(r, to))).unwrap_or(to);
    }
    // It has two ways to go: the one that is more up, or else ahead.
    let first = [2, 0, 1].into_iter().find(|i| to[*i].abs() > 0.1).unwrap_or(2);
    if to[first] < 0.0 { to.map(|v| -v) } else { to }
}

fn round(faces: &[Of]) -> Vec<Flat> {
    let up = axis(faces);
    let [across, ahead] = seen(up);
    let flat = |p: V| [dot(p, across), dot(p, ahead)];
    let (mut lo, mut hi) = ([f64::MAX; 2], [f64::MIN; 2]);
    for p in faces.iter().flat_map(|f| f.at).map(flat) {
        (0..2).for_each(|i| (lo[i], hi[i]) = (lo[i].min(p[i]), hi[i].max(p[i])));
    }
    let middle = [0, 1].map(|i| (lo[i] + hi[i]) * 0.5);
    let out = |p: V| {
        let [x, y] = flat(p);
        [x - middle[0], y - middle[1]]
    };
    let far: f64 = faces.iter().flat_map(|f| f.at).map(|p| out(p)[0].hypot(out(p)[1])).sum::<f64>() / (faces.len().max(1) * 3) as f64;
    // Which way each face lies, all of its triangles as one.
    let mut ways: BTreeMap<u32, [f64; 2]> = BTreeMap::new();
    for f in faces {
        let way = ways.entry(f.whole).or_default();
        for p in f.at.map(out) {
            let long = p[0].hypot(p[1]).max(1e-12);
            (0..2).for_each(|i| way[i] += p[i] / long);
        }
    }
    let ways: BTreeMap<u32, f64> = ways.into_iter().map(|(n, [x, y])| (n, y.atan2(x))).collect();
    // It is cut open where the room between two faces is the widest.
    let mut all: Vec<f64> = ways.values().copied().collect();
    all.sort_by(f64::total_cmp);
    let after = |n: usize| if n + 1 < all.len() { all[n + 1] } else { all[0] + TAU };
    let widest = (0..all.len()).max_by(|a, b| (after(*a) - all[*a]).total_cmp(&(after(*b) - all[*b]))).unwrap_or(0);
    let cut = all.get(widest).map_or(-PI, |v| (v + after(widest)) * 0.5);
    let lay = |f: &Of| {
        let middle = cut + (ways[&f.whole] - cut).rem_euclid(TAU);
        let corner = |p: V| {
            let [x, y] = out(p);
            // In the middle every way is as good.
            let way = if x.hypot(y) < far * 1e-3 { middle } else { y.atan2(x) };
            let way = way + ((middle - way) / TAU).round() * TAU;
            [way * far, -dot(p, up)]
        };
        (f.face, f.at.map(corner))
    };
    faces.iter().map(lay).collect()
}

impl Laid {
    /// Where the corners of `faces` go when they are laid out as `seen`, as
    /// sharp as the rest and where there is room. `whole` is what face of
    /// the mesh each is of.
    pub(in crate::app::model_view) fn projected(&self, faces: &[u32], seen: Seen, whole: impl Fn(u32) -> u32) -> Result<Vec<Corner>, String> {
        let size = self.pixels();
        if self.tile.times.contains(&0.0) {
            return Err("Its material does not lay this picture over it".to_owned());
        }
        let triangle = |n: &u32| {
            let at = self.unwrap.faces()[self.index(*n)?].at.map(|p| p.map(f64::from));
            Some(Of { face: *n, whole: whole(*n), at, looks: cross(less(at[1], at[0]), less(at[2], at[0])).map(|v| v * 0.5) })
        };
        let of: Vec<Of> = faces.iter().filter_map(triangle).collect();
        if of.is_empty() {
            return Err("Pick a face first".to_owned());
        }
        let charts = match seen {
            Seen::Ahead => vec![ahead(&of.iter().collect::<Vec<_>>()).ok_or("They look every way at once, so there is no ahead. Take From six sides")?],
            Seen::Sides => sides(&of),
            Seen::Round => vec![round(&of)],
        };
        let boxes: Vec<[[f64; 2]; 2]> = charts
            .iter()
            .map(|c| {
                let points = || c.iter().flat_map(|(_, p)| p);
                [f64::min as fn(f64, f64) -> f64, f64::max].map(|of| [0, 1].map(|i| points().map(|p| p[i]).reduce(of).unwrap_or(0.0)))
            })
            .collect();
        // How many pixels there are to a world unit.
        let usual = f64::from(self.survey().usual * size[0] * size[1]).sqrt();
        let widest = boxes.iter().flat_map(|[lo, hi]| [hi[0] - lo[0], hi[1] - lo[1]]).fold(1e-9, f64::max);
        let sharp = if usual > 0.0 { usual } else { f64::from(size[0].min(size[1])) * 0.5 / widest };
        let sizes: Vec<[f32; 2]> = boxes.iter().map(|[lo, hi]| [0, 1].map(|i| ((hi[i] - lo[i]) * sharp) as f32)).collect();
        let (scale, at) = shelves(&sizes, size, GAP).ok_or("There are more pieces than the picture has room for")?;
        let ends = [0, 1].map(|i| at.iter().zip(&sizes).map(|(at, of)| at[i] + of[i] * scale).fold(0.0, f32::max) - GAP);
        let room = self.room_without(faces).find([0, 1].map(|i| ends[i] / size[i]), size.map(|v| GAP / v));
        let lies = || self.hold(faces).map(|h| h.ends[0]);
        let from = room.map(|at| [0, 1].map(|i| at[i] * size[i])).or_else(lies).unwrap_or([GAP; 2]);
        let from = [0, 1].map(|i| from[i].min(size[i] - ends[i]).max(0.0).floor() - GAP);
        let mut out = Vec::new();
        for ((chart, [lo, _]), at) in charts.iter().zip(&boxes).zip(&at) {
            for (face, corners) in chart {
                let Some(on) = self.index(*face).map(|n| self.unwrap.faces()[n].at) else { continue };
                for (corner, on) in corners.iter().zip(on) {
                    let to = [0, 1].map(|i| from[i] + at[i] + ((corner[i] - lo[i]) * sharp) as f32 * scale);
                    out.push((*face, on, self.own(to, [0.0; 2])));
                }
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
#[path = "project_tests.rs"]
mod tests;
