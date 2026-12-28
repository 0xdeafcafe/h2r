//! Where the screens lie: areas from left to right by how far they are from
//! the start of the game, and inside an area its screens the same way.

use std::collections::{BTreeMap, BTreeSet};

/// A node to lay out.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Boxed {
    pub id: u32,
    pub area: usize,
    /// How far from the start; none for one nothing comes to.
    pub depth: Option<usize>,
    pub size: [f32; 2],
}

/// Between two columns of an area, and between two nodes of one.
const GAP: [f32; 2] = [72.0, 28.0];
/// Between two areas.
const APART: [f32; 2] = [120.0, 72.0];
/// How tall a column of an area gets before the next one starts.
const TALL: f32 = 1500.0;
/// Nodes lie on whole steps of this, as a drag leaves them.
const SNAP: f32 = 8.0;

/// The place of each of `nodes`. Areas nothing comes to lie under the start.
pub fn lay(nodes: &[Boxed]) -> BTreeMap<u32, [f32; 2]> {
    let mut areas: BTreeMap<usize, Vec<Boxed>> = BTreeMap::new();
    for n in nodes {
        areas.entry(n.area).or_default().push(*n);
    }
    let near = |nodes: &[Boxed]| nodes.iter().filter_map(|n| n.depth).min();
    let depths: BTreeSet<usize> = areas.values().filter_map(|a| near(a)).collect();
    let mut columns: Vec<Vec<usize>> = vec![Vec::new(); depths.len().max(1)];
    for (area, nodes) in &areas {
        let column = near(nodes).and_then(|d| depths.iter().position(|o| *o == d)).unwrap_or(0);
        columns[column].push(*area);
    }
    // In the first column what is reached is over what is not.
    columns[0].sort_by_key(|a| (near(&areas[a]).is_none(), *a));
    let (mut out, mut x) = (BTreeMap::new(), 0.0);
    for column in columns {
        let (mut y, mut wide) = (0.0, 0.0f32);
        for area in column {
            let (places, size) = inside(&areas[&area]);
            out.extend(places.into_iter().map(|(id, p)| (id, [x + p[0], y + p[1]])));
            y += size[1] + APART[1];
            wide = wide.max(size[0]);
        }
        x += wide + APART[0];
    }
    out.values_mut().for_each(|p| *p = p.map(|v| (v / SNAP).round() * SNAP));
    out
}

/// The places of one area's nodes from its corner, and the room they take.
fn inside(nodes: &[Boxed]) -> (Vec<(u32, [f32; 2])>, [f32; 2]) {
    let mut by: BTreeMap<usize, Vec<Boxed>> = BTreeMap::new();
    for n in nodes {
        by.entry(n.depth.unwrap_or(usize::MAX)).or_default().push(*n);
    }
    let (mut out, mut x, mut tall) = (Vec::new(), 0.0, 0.0f32);
    for column in by.values() {
        let (mut y, mut wide) = (0.0, 0.0f32);
        for n in column {
            if y > 0.0 && y + n.size[1] > TALL {
                x += wide + GAP[0];
                (y, wide) = (0.0, 0.0);
            }
            out.push((n.id, [x, y]));
            y += n.size[1] + GAP[1];
            wide = wide.max(n.size[0]);
            tall = tall.max(y - GAP[1]);
        }
        x += wide + GAP[0];
    }
    (out, [x - GAP[0], tall])
}
