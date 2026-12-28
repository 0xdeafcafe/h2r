//! Fewer triangles with the same look: edges are folded away, the flattest
//! first (Garland and Heckbert's error of planes). A corner only ever moves
//! onto another one, so every corner left is one of the file's own, with its
//! place on the paint.

use std::cmp::Ordering;
use std::collections::{BinaryHeap, HashMap, HashSet};

/// The error of the planes round a corner: the upper half of a 4 by 4.
#[derive(Clone, Copy, Default)]
struct Planes([f64; 10]);

impl Planes {
    fn of([a, b, c]: [f64; 3], d: f64, weight: f64) -> Self {
        Self([a * a, a * b, a * c, a * d, b * b, b * c, b * d, c * c, c * d, d * d].map(|v| v * weight))
    }

    fn add(&mut self, other: &Self) {
        for (a, b) in self.0.iter_mut().zip(other.0) {
            *a += b;
        }
    }

    fn at(&self, [x, y, z]: [f64; 3]) -> f64 {
        let q = &self.0;
        q[0] * x * x + 2.0 * (q[1] * x * y + q[2] * x * z + q[3] * x) + q[4] * y * y + 2.0 * (q[5] * y * z + q[6] * y) + q[7] * z * z + 2.0 * q[8] * z + q[9]
    }
}

/// One edge that could go: `from` folded onto `to`.
struct Fold {
    cost: f64,
    from: u32,
    to: u32,
    /// How often each end had changed when it was priced.
    when: [u32; 2],
}

impl PartialEq for Fold {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}
impl Eq for Fold {}
impl PartialOrd for Fold {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Fold {
    // The heap gives the greatest: that is the cheapest, and then the lowest
    // corners, so the same file is always cut the same way.
    fn cmp(&self, other: &Self) -> Ordering {
        other.cost.total_cmp(&self.cost).then_with(|| (other.from, other.to).cmp(&(self.from, self.to)))
    }
}

fn sub(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|n| a[n] - b[n])
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn length(a: [f64; 3]) -> f64 {
    dot(a, a).sqrt()
}

/// Which corners are at one place, and where each place is.
fn places(points: &[[f32; 3]]) -> (Vec<u32>, Vec<[f64; 3]>) {
    let mut place: HashMap<[u32; 3], u32> = HashMap::new();
    let mut at: Vec<[f64; 3]> = Vec::new();
    let mut one = Vec::with_capacity(points.len());
    for p in points {
        // `+ 0.0` makes the two zeros one.
        let next = at.len() as u32;
        let n = *place.entry(p.map(|v| (v + 0.0).to_bits())).or_insert(next);
        if n == next {
            at.push(p.map(f64::from));
        }
        one.push(n);
    }
    (one, at)
}

fn face(at: &[[f64; 3]], [a, b, c]: [u32; 3]) -> [f64; 3] {
    cross(sub(at[b as usize], at[a as usize]), sub(at[c as usize], at[a as usize]))
}

/// The triangles left of `triangles` when there are to be `most`, and which
/// one each was. It stops above `most` when nothing more can go without
/// turning a face over.
pub fn cut(points: &[[f32; 3]], triangles: &[[u32; 3]], most: usize) -> Vec<(usize, [u32; 3])> {
    // Corners at one place fold as one.
    let (one, at) = places(points);
    let ends = |t: &[u32; 3]| t.map(|v| one[v as usize]);
    let mut left: Vec<Option<[u32; 3]>> = triangles
        .iter()
        .map(|t| {
            let [a, b, c] = ends(t);
            (a != b && b != c && c != a).then_some(*t)
        })
        .collect();
    let mut count = left.iter().flatten().count();

    let mut round: Vec<Vec<usize>> = vec![Vec::new(); at.len()];
    let mut planes = vec![Planes::default(); at.len()];
    let mut sides: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (n, t) in left.iter().enumerate() {
        let Some(t) = t else { continue };
        let e = ends(t);
        let normal = face(&at, e);
        let size = length(normal);
        for v in e {
            round[v as usize].push(n);
        }
        for (a, b) in [(e[0], e[1]), (e[1], e[2]), (e[2], e[0])] {
            sides.entry((a.min(b), a.max(b))).or_default().push(n);
        }
        if size > 0.0 {
            let unit = normal.map(|v| v / size);
            let plane = Planes::of(unit, -dot(unit, at[e[0] as usize]), size);
            e.into_iter().for_each(|v| planes[v as usize].add(&plane));
        }
    }
    // In order, so the sums come out the same every time.
    let mut edges: Vec<((u32, u32), Vec<usize>)> = sides.into_iter().collect();
    edges.sort_unstable();
    // An open edge is held where it is by a plane that stands on it.
    for ((a, b), on) in &edges {
        let [n] = on[..] else { continue };
        let Some(t) = &left[n] else { continue };
        let along = sub(at[*b as usize], at[*a as usize]);
        let wall = cross(along, face(&at, ends(t)));
        let size = length(wall);
        if size > 0.0 {
            let unit = wall.map(|v| v / size);
            let plane = Planes::of(unit, -dot(unit, at[*a as usize]), 10.0 * dot(along, along));
            [a, b].into_iter().for_each(|v| planes[*v as usize].add(&plane));
        }
    }

    let mut when = vec![0u32; at.len()];
    let mut heap = BinaryHeap::new();
    let price = |planes: &[Planes], when: &[u32], from: u32, to: u32| {
        let mut both = planes[from as usize];
        both.add(&planes[to as usize]);
        // Length breaks ties on a flat face: short ones go first.
        let long = length(sub(at[from as usize], at[to as usize]));
        Fold { cost: both.at(at[to as usize]).max(0.0) + 1e-9 * long, from, to, when: [when[from as usize], when[to as usize]] }
    };
    for ((a, b), _) in &edges {
        heap.push(price(&planes, &when, *a, *b));
        heap.push(price(&planes, &when, *b, *a));
    }

    while count > most {
        let Some(fold) = heap.pop() else { break };
        let (from, to) = (fold.from as usize, fold.to as usize);
        if fold.when != [when[from], when[to]] {
            continue;
        }
        let mine: Vec<usize> = round[from].iter().copied().filter(|n| left[*n].is_some()).collect();
        let (gone, stay): (Vec<usize>, Vec<usize>) = mine.into_iter().partition(|n| left[*n].as_ref().is_some_and(|t| ends(t).contains(&fold.to)));
        if gone.is_empty() {
            continue;
        }
        let turns_over = stay.iter().any(|n| {
            let Some(t) = &left[*n] else { return false };
            let was = ends(t);
            let now = was.map(|v| if v == fold.from { fold.to } else { v });
            let (a, b) = (face(&at, was), face(&at, now));
            dot(a, b) <= 0.2 * length(a) * length(b)
        });
        // Two sheets that would meet along more than this edge stay apart.
        let near = |v: usize| -> HashSet<u32> {
            let faces = round[v].iter().filter_map(|n| left[*n].as_ref());
            faces.flat_map(&ends).filter(|e| *e != fold.from && *e != fold.to).collect()
        };
        if turns_over || near(from).intersection(&near(to)).count() > gone.len() {
            continue;
        }
        // Each corner of the file's at `from` goes to the one it shares a
        // face with at `to`: that is on the same piece of the paint.
        let mut onto: HashMap<u32, u32> = HashMap::new();
        let mut any = None;
        for n in &gone {
            if let Some(t) = left[*n].take() {
                count -= 1;
                let corner = |v: u32| t.into_iter().find(|c| one[*c as usize] == v);
                if let (Some(a), Some(b)) = (corner(fold.from), corner(fold.to)) {
                    onto.insert(a, b);
                    any = Some(b);
                }
            }
        }
        for n in stay {
            if let (Some(t), Some(any)) = (left[n].as_mut(), any) {
                for c in t.iter_mut().filter(|c| one[**c as usize] == fold.from) {
                    *c = onto.get(c).copied().unwrap_or(any);
                }
            }
            round[to].push(n);
        }
        let folded = planes[from];
        planes[to].add(&folded);
        round[from].clear();
        when[from] += 1;
        when[to] += 1;
        let mut beside: Vec<u32> = round[to].iter().filter_map(|n| left[*n].as_ref()).flat_map(&ends).filter(|v| *v != fold.to).collect();
        beside.sort_unstable();
        beside.dedup();
        for v in beside {
            heap.push(price(&planes, &when, v, fold.to));
            heap.push(price(&planes, &when, fold.to, v));
        }
    }
    left.into_iter().enumerate().filter_map(|(n, t)| Some((n, t?))).collect()
}

fn top(up: &mut [usize], mut v: usize) -> usize {
    while up[v] != v {
        up[v] = up[up[v]];
        v = up[v];
    }
    v
}

/// The pieces of `triangles` that touch nothing of each other, the largest
/// first, each by the places of its triangles.
pub fn loose(points: &[[f32; 3]], triangles: &[[u32; 3]]) -> Vec<Vec<usize>> {
    let (one, at) = places(points);
    let mut up: Vec<usize> = (0..at.len()).collect();
    for t in triangles {
        let first = one[t[0] as usize] as usize;
        for v in &t[1..] {
            let (a, b) = (top(&mut up, first), top(&mut up, one[*v as usize] as usize));
            up[b] = a;
        }
    }
    let mut by: HashMap<usize, Vec<usize>> = HashMap::new();
    for (n, t) in triangles.iter().enumerate() {
        by.entry(top(&mut up, one[t[0] as usize] as usize)).or_default().push(n);
    }
    let mut out: Vec<Vec<usize>> = by.into_values().collect();
    out.sort_by_key(|p| (std::cmp::Reverse(p.len()), p[0]));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A flat square of `n` by `n`, and one like it standing 5 higher.
    fn sheets(n: u32) -> (Vec<[f32; 3]>, Vec<[u32; 3]>) {
        let (mut points, mut triangles) = (Vec::new(), Vec::new());
        for z in [0.0, 5.0] {
            let base = points.len() as u32;
            for y in 0..=n {
                for x in 0..=n {
                    points.push([x as f32, y as f32, z]);
                }
            }
            for y in 0..n {
                for x in 0..n {
                    let a = base + y * (n + 1) + x;
                    triangles.extend([[a, a + 1, a + n + 2], [a, a + n + 2, a + n + 1]]);
                }
            }
        }
        (points, triangles)
    }

    #[test]
    fn a_flat_square_keeps_its_shape_with_a_few_triangles() {
        let (points, triangles) = sheets(12);
        let left = cut(&points, &triangles, 12);
        assert!(left.len() <= 12, "{}", left.len());
        let (one, at) = places(&points);
        let all: f64 = left.iter().map(|(_, t)| length(face(&at, t.map(|v| one[v as usize]))) / 2.0).sum();
        assert!((all - 2.0 * 144.0).abs() < 1e-3, "{all}");
        assert_eq!(cut(&points, &triangles, usize::MAX).len(), triangles.len());
        assert_eq!(left, cut(&points, &triangles, 12));
    }

    #[test]
    fn what_does_not_touch_is_apart() {
        let (points, mut triangles) = sheets(3);
        triangles.truncate(20);
        let parts = loose(&points, &triangles);
        assert_eq!(parts.iter().map(Vec::len).collect::<Vec<_>>(), [18, 2]);
        assert_eq!(parts[1], [18, 19]);
    }
}
