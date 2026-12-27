//! A tree of nothing but planes that divide, for a level put together by
//! merging many solids into it ([`crate::merge`]).
//!
//! A merge hangs a solid's tree in the open leaf it stands in, behind the
//! six planes of its box. Many solids in one leaf hang one below the
//! other: a row of a hundred posts, each beyond the last one's box, is a
//! way down of a hundred. [`scaffold`] parts the space first, so few
//! solids share a leaf and the way to each is as short as the count
//! allows.
//!
//! Its planes lie across an axis, none nearer a solid's own face on that
//! axis than half of [`BOX_MARGIN`]: a walk comes into a solid on the
//! solid's own plane, never on one of these, which names no surface. Its
//! leaves are open and name nothing.

use std::collections::HashMap;

use tags::collision::{Bsp, Child, Leaf, Node3d, Plane};

use crate::merge::BOX_MARGIN;

/// Solids that may share a leaf.
const FEW: usize = 4;
/// How much difference between a node's sides one solid on both is worth:
/// it hangs a copy of its tree in each.
const BOTH_COST: usize = 4;

/// The least and the greatest corner of a solid.
pub type Box3 = [[f32; 3]; 2];

struct Task {
    solids: Vec<usize>,
    parent: Option<(usize, bool)>,
}

/// The tree for merging the solids of `boxes` into; `None` when they are
/// too few to need one, or no plane parts them.
pub fn scaffold(boxes: &[Box3]) -> Option<Bsp> {
    let mut nodes: Vec<Node3d> = Vec::new();
    let mut planes: Vec<Plane> = Vec::new();
    let mut leaves: Vec<Leaf> = Vec::new();
    let mut known: HashMap<(usize, u32), u16> = HashMap::new();
    let mut stack = vec![Task {
        solids: (0..boxes.len()).collect(),
        parent: None,
    }];
    while let Some(task) = stack.pop() {
        let cut = (task.solids.len() > FEW).then(|| part(boxes, &task.solids)).flatten();
        let here = match cut {
            None => {
                leaves.push(Leaf {
                    flags: 0,
                    ref_count: 0,
                    first_ref: 0xffff,
                });
                Child::Leaf(leaves.len() as u32 - 1)
            }
            Some((axis, at)) => {
                let plane = *known.entry((axis, at.to_bits())).or_insert_with(|| {
                    let mut plane = [0.0, 0.0, 0.0, at];
                    plane[axis] = 1.0;
                    planes.push(Plane(plane));
                    planes.len() as u16 - 1
                });
                nodes.push(Node3d {
                    plane,
                    back: Child::None,
                    front: Child::None,
                });
                let node = nodes.len() - 1;
                for front in [false, true] {
                    let solids = task.solids.iter().copied().filter(|&i| on(&boxes[i], axis, at, front)).collect();
                    stack.push(Task {
                        solids,
                        parent: Some((node, front)),
                    });
                }
                Child::Node(node as u32)
            }
        };
        match task.parent {
            Some((node, true)) => nodes[node].front = here,
            Some((node, false)) => nodes[node].back = here,
            None => {}
        }
    }
    (!nodes.is_empty()).then(|| Bsp {
        unknown_00: 0,
        nodes,
        planes,
        leaves,
        refs: Vec::new(),
        nodes_2d: Vec::new(),
        surfaces: Vec::new(),
        edges: Vec::new(),
        vertices: Vec::new(),
    })
}

/// Whether a solid's gate box reaches a side of the plane.
fn on(solid: &Box3, axis: usize, at: f32, front: bool) -> bool {
    if front {
        solid[1][axis] + BOX_MARGIN > at
    } else {
        solid[0][axis] - BOX_MARGIN < at
    }
}

/// The plane that parts `solids` best: the axis and the distance. Each
/// side has fewer than there are here, or there is none.
fn part(boxes: &[Box3], solids: &[usize]) -> Option<(usize, f32)> {
    let mut best: Option<(usize, usize, f32)> = None;
    for axis in 0..3 {
        let mut faces: Vec<f32> = solids.iter().flat_map(|&i| [boxes[i][0][axis], boxes[i][1][axis]]).collect();
        faces.sort_unstable_by(f32::total_cmp);
        faces.dedup();
        // Midway between two faces, and as far from each face as a gate is.
        let between = faces.windows(2).map(|w| (w[0] + w[1]) / 2.0);
        let beside = faces.iter().flat_map(|f| [f - BOX_MARGIN, f + BOX_MARGIN]);
        for at in between.chain(beside) {
            let next = faces.partition_point(|f| *f < at);
            let clear = |f: Option<&f32>| f.is_none_or(|f| (f - at).abs() > BOX_MARGIN / 2.0);
            if !clear(faces.get(next)) || !clear(next.checked_sub(1).and_then(|i| faces.get(i))) {
                continue;
            }
            let count = |front| solids.iter().filter(|&&i| on(&boxes[i], axis, at, front)).count();
            let (front, back) = (count(true), count(false));
            if front.max(back) >= solids.len() || front == 0 || back == 0 {
                continue;
            }
            let both = (front + back).saturating_sub(solids.len());
            let cost = front.abs_diff(back) + BOTH_COST * both;
            if best.is_none_or(|(least, ..)| cost < least) {
                best = Some((cost, axis, at));
            }
        }
    }
    best.map(|(_, axis, at)| (axis, at))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::cube;
    use crate::merge::merge;
    use crate::{MAX_DEPTH, Polygon, build, query, verify};

    fn posts(count: usize) -> Vec<Box3> {
        (0..count).map(|i| [[i as f32 * 2.0, 0.0, 0.0], [i as f32 * 2.0 + 1.0, 1.0, 3.0]]).collect()
    }

    fn merged(mut level: Option<Bsp>, boxes: &[Box3]) -> Bsp {
        for [lo, hi] in boxes {
            let polygons: Vec<Polygon> = cube(*lo, *hi);
            let solid = build(&polygons).unwrap().bsp;
            match level.as_mut() {
                None => level = Some(solid),
                Some(level) => {
                    merge(level, &solid).unwrap();
                }
            }
        }
        level.unwrap()
    }

    #[test]
    fn few_solids_need_none() {
        assert!(scaffold(&posts(FEW)).is_none());
        assert!(scaffold(&[[[0.0; 3], [1.0; 3]]; 40]).is_none(), "nothing parts solids that fill one box");
    }

    #[test]
    fn a_row_of_posts_is_not_a_chain() {
        let boxes = posts(200);
        let level = merged(scaffold(&boxes), &boxes);
        assert_eq!(verify::check(&level, 1), Vec::<String>::new());
        let (long, short) = (merged(None, &boxes).depth().unwrap(), level.depth().unwrap());
        println!("200 posts: {long} levels one by one, {short} on a scaffold");
        assert!(long > MAX_DEPTH, "{long}");
        assert!(short <= 40, "{short}");
        for (i, [lo, hi]) in boxes.iter().enumerate() {
            let middle: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
            assert_eq!(query::locate(&level, middle), None, "post {i} is solid");
            let beside = [hi[0] + 0.5, middle[1], middle[2]];
            assert!(query::locate(&level, beside).is_some(), "beside post {i}");
            let hit = query::vector(&level, beside, middle).hit.unwrap_or_else(|| panic!("post {i} is hit"));
            assert_eq!(hit.surface / 6, i);
        }
    }

    #[test]
    fn solids_that_touch_are_whole_across_the_planes() {
        // A wall of blocks, face to face, two high and four deep.
        let boxes: Vec<Box3> = (0..96)
            .map(|i| {
                let at = [(i % 12) as f32, (i / 12 % 4) as f32, (i / 48) as f32];
                [at, at.map(|c| c + 1.0)]
            })
            .collect();
        let level = merged(scaffold(&boxes), &boxes);
        assert_eq!(verify::check(&level, 1), Vec::<String>::new());
        let mut rng = crate::fixtures::Rng(0x5caf_f01d);
        for i in 0..4_000 {
            let inside = rng.point([0.05; 3], [11.95, 3.95, 1.95]);
            // On a face between two blocks a point is of neither.
            if inside.iter().any(|c| (c - c.round()).abs() < 0.01) {
                continue;
            }
            assert_eq!(query::locate(&level, inside), None, "{i}: {inside:?}");
            let above = [inside[0], inside[1], 5.0];
            assert!(query::locate(&level, above).is_some());
            let hit = query::vector(&level, above, inside).hit.unwrap_or_else(|| panic!("{i}: {inside:?}"));
            let z = 5.0 + (inside[2] - 5.0) * hit.t;
            assert!((z - 2.0).abs() < 1e-3, "{i}: hit at {z}");
        }
    }
}
