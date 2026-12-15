//! The paint-in's order (docs/engine/native-render/objects/native-objects-programs.md,
//! "Incursion passage formation"): when the fill reaches each vertex of a
//! destination, in world units from the join.
//!
//! Each piece (an instance or a ground patch) is a box. Growth starts at
//! the join, the floor under the road at the join's line, and spreads over
//! the contact graph of the boxes, shortest first (Dijkstra): from a piece
//! to one it touches costs the straight distance from where the first was
//! entered to the nearest point of the second, which becomes its entry. A
//! piece that touches nothing on the way is reached by a jump that costs
//! more than its distance, so a roof fills from its walls, not through the
//! air. A vertex arrives at the least of its own piece's entry distance
//! plus its distance from that entry, over its piece and every piece it
//! touches whose box holds it, so two patches agree along their seam.

type Point = [f32; 3];

/// Boxes nearer than this touch.
const CONTACT: f32 = 0.6;
/// A piece this near the join starts the growth at its own distance.
const START: f32 = 6.0;
/// A jump between pieces that do not touch: its distance times this, plus
/// the fixed cost.
const JUMP: f32 = 1.75;
const JUMP_COST: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    lo: Point,
    hi: Point,
}

impl Bounds {
    fn of(points: &[Point]) -> Option<Self> {
        let first = *points.first()?;
        let mut b = Self { lo: first, hi: first };
        for p in points {
            for k in 0..3 {
                b.lo[k] = b.lo[k].min(p[k]);
                b.hi[k] = b.hi[k].max(p[k]);
            }
        }
        Some(b)
    }

    fn closest(&self, p: Point) -> Point {
        std::array::from_fn(|k| p[k].clamp(self.lo[k], self.hi[k]))
    }

    fn gap(&self, o: &Self) -> f32 {
        let d: [f32; 3] = std::array::from_fn(|k| (o.lo[k] - self.hi[k]).max(self.lo[k] - o.hi[k]).max(0.0));
        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
    }

    fn holds(&self, p: Point) -> bool {
        (0..3).all(|k| p[k] >= self.lo[k] - CONTACT && p[k] <= self.hi[k] + CONTACT)
    }
}

fn distance(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Where growth starts: the join's line `(x, y)` at the height of the
/// ground there (the lowest ground vertex nearest the line), else of the
/// lowest vertex of anything nearest it.
fn origin(join: [f32; 2], pieces: &[&[Point]], ground: &[bool]) -> Option<Point> {
    let pick = |only_ground: bool| {
        let mut best: Option<(f32, f32)> = None;
        for (points, _) in pieces.iter().zip(ground).filter(|(_, g)| **g || !only_ground) {
            for p in points.iter() {
                let flat = ((p[0] - join[0]).powi(2) + (p[1] - join[1]).powi(2)).sqrt();
                // Nearer by more than half a unit wins; level, the lower.
                best = match best {
                    Some((f, z)) if flat > f + 0.5 || (flat > f - 0.5 && p[2] >= z) => Some((f, z)),
                    _ => Some((flat, p[2])),
                };
            }
        }
        best.map(|(_, z)| [join[0], join[1], z])
    };
    pick(true).or_else(|| pick(false))
}

/// When the fill reaches each vertex of `pieces` (each piece's vertex
/// positions; `ground` says which are patches), in world units from the
/// join's line `join` (x, y), in the pieces' order. The same pieces in the
/// same order always give the same arrivals; the caller sorts them by id.
pub(super) fn arrivals(join: [f32; 2], pieces: &[&[Point]], ground: &[bool]) -> Vec<Vec<f32>> {
    let n = pieces.len();
    let bounds: Vec<Option<Bounds>> = pieces.iter().map(|p| Bounds::of(p)).collect();
    let Some(start) = origin(join, pieces, ground) else {
        return pieces.iter().map(|p| vec![0.0; p.len()]).collect();
    };
    let cost = |r: f32, touching: bool| if touching { r } else { r * JUMP + JUMP_COST };
    let mut reach = vec![f32::INFINITY; n];
    let mut entry = vec![start; n];
    for (i, b) in bounds.iter().enumerate() {
        if let Some(b) = b {
            let e = b.closest(start);
            let r = distance(e, start);
            reach[i] = cost(r, r <= START);
            entry[i] = e;
        }
    }
    // Dense Dijkstra: the destination holds hundreds of pieces at most.
    let mut done = vec![false; n];
    for _ in 0..n {
        let Some(i) = (0..n).filter(|&i| !done[i] && reach[i].is_finite()).min_by(|&a, &b| reach[a].total_cmp(&reach[b]).then(a.cmp(&b))) else {
            break;
        };
        done[i] = true;
        let Some(bi) = bounds[i] else { continue };
        for k in 0..n {
            let Some(bk) = bounds[k].filter(|_| !done[k]) else { continue };
            let e = bk.closest(entry[i]);
            let d = reach[i] + cost(distance(e, entry[i]), bi.gap(&bk) <= CONTACT);
            if d < reach[k] {
                reach[k] = d;
                entry[k] = e;
            }
        }
    }
    let touching: Vec<Vec<usize>> = (0..n)
        .map(|i| {
            let Some(bi) = bounds[i] else { return Vec::new() };
            (0..n).filter(|&k| k != i && bounds[k].is_some_and(|bk| bi.gap(&bk) <= CONTACT)).collect()
        })
        .collect();
    (0..n)
        .map(|i| {
            pieces[i]
                .iter()
                .map(|&v| {
                    std::iter::once(i)
                        .chain(touching[i].iter().copied().filter(|&k| bounds[k].is_some_and(|b| b.holds(v))))
                        .map(|k| reach[k] + distance(v, entry[k]))
                        .fold(f32::INFINITY, f32::min)
                })
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cuboid(lo: Point, hi: Point) -> Vec<Point> {
        (0..8).map(|c| std::array::from_fn(|k| if c >> k & 1 == 0 { lo[k] } else { hi[k] })).collect()
    }

    fn first(arrivals: &[f32]) -> f32 {
        arrivals.iter().copied().fold(f32::INFINITY, f32::min)
    }

    #[test]
    fn growth_climbs_the_wall_to_the_roof_and_jumps_only_at_a_cost() {
        // A floor from the join, a wall along one side, a roof over both,
        // and a slab floating under the roof touching nothing.
        let floor = cuboid([0., -5., 0.], [20., 5., 1.]);
        let wall = cuboid([0., 4., 0.], [20., 5., 12.]);
        let roof = cuboid([0., -5., 12.], [20., 5., 13.]);
        let slab = cuboid([8., -1., 6.], [10., 1., 7.]);
        let a = arrivals([0., 0.], &[&floor, &wall, &roof, &slab], &[true, false, false, false]);
        // Growth starts on the ground at the join's line.
        assert_eq!(first(&a[0]), 5.0, "the floor's corners at the join");
        assert!(first(&a[1]) < first(&a[2]) && first(&a[0]) < first(&a[2]));
        // The roof's far corner over the join is 13 units from the start
        // in a straight line; the fill reaches it up the wall and across.
        let far_corner = a[2][roof.iter().position(|p| *p == [0., -5., 12.]).unwrap()];
        assert!(far_corner > 1.5 * 13.0, "{far_corner}");
        // The slab is 10 units away in a straight line: reached by a jump,
        // which costs more than its distance.
        let slab_first = first(&a[3]);
        assert!(slab_first > 10.0 * JUMP, "{slab_first}");
    }

    #[test]
    fn the_same_pieces_give_the_same_arrivals_and_seams_agree() {
        // Two ground patches sharing the edge x = 32.
        let grid = |x0: f32| -> Vec<Point> {
            (0..=8).flat_map(|r| (0..=8).map(move |c| [x0 + 4. * c as f32, -16. + 4. * r as f32, (x0 + 4. * c as f32) / 16.])).collect()
        };
        let (near, far) = (grid(0.), grid(32.));
        let a = arrivals([0., 0.], &[&near, &far], &[true, true]);
        assert_eq!(a, arrivals([0., 0.], &[&near, &far], &[true, true]));
        for (i, p) in near.iter().enumerate().filter(|(_, p)| p[0] == 32.) {
            let j = far.iter().position(|q| q == p).unwrap();
            assert_eq!(a[0][i], a[1][j], "seam vertex {p:?}");
        }
        // Further from the join along the ground arrives later.
        assert!(first(&a[1]) > first(&a[0]));
        assert_eq!(arrivals([0., 0.], &[], &[]), Vec::<Vec<f32>>::new());
    }
}
