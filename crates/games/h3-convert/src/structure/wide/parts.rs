//! Fewer parts for a cluster that has more than a guest layer item can name
//! (docs/games/h3/geometry.md, "Joined parts").
//!
//! An instance baked into a cluster brings a part for each of its
//! materials, so a cluster with many instances has many parts of the same
//! material. Two such parts draw the same as one. [`groups`] says which to
//! join: no more than it must, the closest first, so each part's box stays
//! small and the visibility test still hides most of what is out of sight.
//! No triangle is left out.
//!
//! | Pass | Joins | Why in this order |
//! |---|---|---|
//! | 1 | opaque parts | the depth test decides what is in front, whatever the order |
//! | 2 | decals, then see-through parts, that pass over nothing | the order seen is the same |
//! | 3 | the other decals, then the other see-through parts | only when the first two are not enough |

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use h1_convert::structure::{PART_KIND, PART_KIND_DECAL};

/// What joining reads of a part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Drawn {
    pub material: u16,
    pub kind: u16,
    /// `[x min, x max, y min, y max, z min, z max]`.
    pub bounds: [f32; 6],
}

/// Parts joined so far, held at the place of the first of them.
struct Group {
    members: Vec<usize>,
    drawn: Drawn,
    /// How often it has grown: a pair measured before that is out of date.
    grown: u32,
}

/// Two groups of one material and how large their joined box is.
#[derive(PartialEq, Eq, PartialOrd, Ord)]
struct Pair {
    /// The box's squared diagonal as bits, which order as the numbers do.
    size: u32,
    first: usize,
    second: usize,
    grown: [u32; 2],
}

/// One sweep over the parts `takes` picks.
struct Pass {
    takes: fn(u16) -> bool,
    /// Leave a pair alone when joining it would move a part past another
    /// one it overlaps.
    keeps_order: bool,
}

const PASSES: [Pass; 5] = [
    Pass { takes: opaque, keeps_order: false },
    Pass { takes: decal, keeps_order: true },
    Pass { takes: see_through, keeps_order: true },
    Pass { takes: decal, keeps_order: false },
    Pass { takes: see_through, keeps_order: false },
];

fn opaque(kind: u16) -> bool {
    kind == PART_KIND
}

fn decal(kind: u16) -> bool {
    kind == PART_KIND_DECAL
}

fn see_through(kind: u16) -> bool {
    !opaque(kind) && !decal(kind)
}

/// The parts of `parts` each written part draws, at most `limit` of them:
/// every index once, a group's in order, the groups in the order of their
/// first. `Err` gives how many are left when no two share a material any
/// more.
pub fn groups(parts: &[Drawn], limit: usize) -> Result<Vec<Vec<usize>>, usize> {
    let mut held: Vec<Option<Group>> =
        parts.iter().enumerate().map(|(i, &drawn)| Some(Group { members: vec![i], drawn, grown: 0 })).collect();
    let mut left = parts.len();
    for pass in &PASSES {
        left = run(&mut held, left, limit, pass);
    }
    if left > limit {
        return Err(left);
    }
    Ok(held
        .into_iter()
        .flatten()
        .map(|mut g| {
            g.members.sort_unstable();
            g.members
        })
        .collect())
}

/// Joins the closest pairs `pass` allows until `limit` groups are left, and
/// returns how many are.
fn run(held: &mut [Option<Group>], mut left: usize, limit: usize, pass: &Pass) -> usize {
    if left <= limit {
        return left;
    }
    let picked: Vec<usize> =
        (0..held.len()).filter(|&i| held[i].as_ref().is_some_and(|g| (pass.takes)(g.drawn.kind))).collect();
    let mut pairs = BinaryHeap::new();
    for (n, &a) in picked.iter().enumerate() {
        pairs.extend(picked[n + 1..].iter().filter_map(|&b| pair(held, a, b)).map(Reverse));
    }
    while left > limit {
        let Some(Reverse(p)) = pairs.pop() else { break };
        let (Some(a), Some(b)) = (&held[p.first], &held[p.second]) else { continue };
        if [a.grown, b.grown] != p.grown {
            continue;
        }
        if pass.keeps_order && passes_over(held, p.first, p.second) {
            continue;
        }
        let Some(b) = held[p.second].take() else { continue };
        let Some(a) = held[p.first].as_mut() else { continue };
        a.members.extend(b.members);
        a.drawn.bounds = around(&a.drawn.bounds, &b.drawn.bounds);
        a.grown += 1;
        left -= 1;
        pairs.extend(picked.iter().filter_map(|&c| pair(held, p.first.min(c), p.first.max(c))).map(Reverse));
    }
    left
}

/// The pair of the groups at `first` and `second`, when both are there and
/// draw alike.
fn pair(held: &[Option<Group>], first: usize, second: usize) -> Option<Pair> {
    if first == second {
        return None;
    }
    let (a, b) = (held[first].as_ref()?, held[second].as_ref()?);
    if (a.drawn.material, a.drawn.kind) != (b.drawn.material, b.drawn.kind) {
        return None;
    }
    let box_ = around(&a.drawn.bounds, &b.drawn.bounds);
    let size: f32 = (0..3).map(|k| (box_[2 * k + 1] - box_[2 * k]).powi(2)).sum();
    Some(Pair { size: size.to_bits(), first, second, grown: [a.grown, b.grown] })
}

/// Whether moving the group at `second` up to `first` takes it past a decal
/// or see-through group it overlaps.
fn passes_over(held: &[Option<Group>], first: usize, second: usize) -> bool {
    let Some(moved) = &held[second] else { return false };
    held[first + 1..second]
        .iter()
        .flatten()
        .any(|g| !opaque(g.drawn.kind) && overlap(&g.drawn.bounds, &moved.drawn.bounds))
}

fn overlap(a: &[f32; 6], b: &[f32; 6]) -> bool {
    (0..3).all(|k| a[2 * k] <= b[2 * k + 1] && b[2 * k] <= a[2 * k + 1])
}

/// The box around two boxes.
pub fn around(a: &[f32; 6], b: &[f32; 6]) -> [f32; 6] {
    std::array::from_fn(|k| if k % 2 == 0 { a[k].min(b[k]) } else { a[k].max(b[k]) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use h1_convert::structure::PART_KIND_TRANSPARENT;

    /// A unit box at `x`.
    fn at(x: f32, material: u16, kind: u16) -> Drawn {
        Drawn { material, kind, bounds: [x, x + 1.0, 0.0, 1.0, 0.0, 1.0] }
    }

    #[test]
    fn parts_that_fit_are_left_as_they_are() {
        let parts = [at(0.0, 0, PART_KIND), at(1.0, 0, PART_KIND)];
        assert_eq!(groups(&parts, 2), Ok(vec![vec![0], vec![1]]));
    }

    #[test]
    fn the_closest_parts_of_a_material_join_and_no_more_than_needed() {
        let parts = [
            at(0.0, 0, PART_KIND),
            at(100.0, 0, PART_KIND),
            at(2.0, 1, PART_KIND),
            at(103.0, 0, PART_KIND),
            at(50.0, 0, PART_KIND),
        ];
        assert_eq!(groups(&parts, 4), Ok(vec![vec![0], vec![1, 3], vec![2], vec![4]]));
        assert_eq!(groups(&parts, 2), Ok(vec![vec![0, 1, 3, 4], vec![2]]));
    }

    #[test]
    fn too_many_materials_are_counted() {
        let parts = [at(0.0, 0, PART_KIND), at(1.0, 1, PART_KIND), at(2.0, 2, PART_KIND), at(3.0, 2, PART_KIND)];
        assert_eq!(groups(&parts, 2), Err(3));
    }

    #[test]
    fn opaque_parts_join_before_any_see_through_one() {
        let glass = |x| at(x, 1, PART_KIND_TRANSPARENT);
        let parts = [glass(0.0), glass(0.5), at(0.0, 0, PART_KIND), at(500.0, 0, PART_KIND)];
        assert_eq!(groups(&parts, 3), Ok(vec![vec![0], vec![1], vec![2, 3]]));
        assert_eq!(groups(&parts, 2), Ok(vec![vec![0, 1], vec![2, 3]]));
    }

    #[test]
    fn a_decal_is_not_moved_under_one_it_lies_on_while_others_can_join() {
        let decal = |x, m| at(x, m, PART_KIND_DECAL);
        // Part 2 lies on part 1; joined with part 0 it would go under it.
        let parts = [decal(9.0, 0), decal(10.0, 1), decal(10.0, 0), decal(400.0, 0)];
        assert_eq!(groups(&parts, 3), Ok(vec![vec![0], vec![1], vec![2, 3]]));
        // Only when nothing else is left.
        let parts = [decal(9.0, 0), decal(10.0, 1), decal(10.0, 0)];
        assert_eq!(groups(&parts, 2), Ok(vec![vec![0, 2], vec![1]]));
    }

    #[test]
    fn every_part_is_drawn_once() {
        let parts: Vec<Drawn> = (0..900)
            .map(|i| at((i * 37 % 251) as f32, i % 150, [PART_KIND, PART_KIND_DECAL, PART_KIND_TRANSPARENT][usize::from(i % 3)]))
            .collect();
        let got = groups(&parts, 256).unwrap();
        assert_eq!(got.len(), 256);
        assert!(got.is_sorted_by_key(|g| g[0]));
        for g in &got {
            assert!(g.is_sorted() && g.iter().all(|&i| parts[i].material == parts[g[0]].material));
        }
        let mut all: Vec<usize> = got.into_iter().flatten().collect();
        all.sort_unstable();
        assert_eq!(all, (0..900).collect::<Vec<_>>());
    }
}
