//! Lakes: the ground that water poured in at one place fills.
//!
//! Water runs along the lines between samples, as the ground's own triangles
//! have them, so a lake ends where the ground that is drawn rises above it.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use ground_edit::Ground;
use ground_edit::sheet::Z_UNITS;

use crate::lay::{Vec2, triangle};

/// A filled basin.
pub(crate) struct Filled {
    /// A flag a sample of the sheet.
    pub wet: Vec<bool>,
    /// The box of the wet samples.
    pub lo: [usize; 2],
    pub hi: [usize; 2],
    /// Where it runs off the edge of the ground.
    pub off: Option<Vec2>,
}

/// The samples a line runs to from one, over ground that is there.
fn joined(ground: &Ground, i: usize) -> impl Iterator<Item = usize> {
    let (columns, rows) = (ground.columns(), ground.rows());
    let (c, r) = ((i % columns) as i64, (i / columns) as i64);
    let there = |c: i64, r: i64| {
        c >= 0 && r >= 0 && c < columns as i64 - 1 && r < rows as i64 - 1 && !ground.bare(c as usize, r as usize)
    };
    let (ne, nw, se, sw) = (there(c, r), there(c - 1, r), there(c, r - 1), there(c - 1, r - 1));
    [
        (ne || se).then_some((1, 0)),
        (nw || sw).then_some((-1, 0)),
        (ne || nw).then_some((0, 1)),
        (se || sw).then_some((0, -1)),
        // Cells are cut from south-west to north-east.
        ne.then_some((1, 1)),
        sw.then_some((-1, -1)),
    ]
    .into_iter()
    .flatten()
    .map(move |(x, y)| ((r + y) * columns as i64 + c + x) as usize)
}

/// The lowest sample of the triangle at a place.
fn start(ground: &Ground, at: Vec2) -> Option<usize> {
    let three = triangle(ground, at)?;
    let low = three.into_iter().min_by_key(|s| ground.height(s[0], s[1]))?;
    Some(low[1] * ground.columns() + low[0])
}

/// What water at `at` fills when it stands at `z`; `None` when the ground
/// there is not under it.
pub(crate) fn fill(ground: &Ground, at: Vec2, z: f32) -> Option<Filled> {
    if ground.at_place(at.map(|v| v as f32))?.z >= z {
        return None;
    }
    let columns = ground.columns();
    let first = start(ground, at)?;
    let mut out = Filled { wet: vec![false; columns * ground.rows()], lo: [usize::MAX; 2], hi: [0; 2], off: None };
    out.wet[first] = true;
    let mut open = vec![first];
    while let Some(i) = open.pop() {
        let p = [i % columns, i / columns];
        for a in 0..2 {
            out.lo[a] = out.lo[a].min(p[a]);
            out.hi[a] = out.hi[a].max(p[a]);
        }
        if out.off.is_none() && edge(ground, p) {
            out.off = Some(ground.place(p[0], p[1]));
        }
        for j in joined(ground, i) {
            if !out.wet[j] && ground.z(j % columns, j / columns) < z {
                out.wet[j] = true;
                open.push(j);
            }
        }
    }
    Some(out)
}

fn edge(ground: &Ground, [c, r]: [usize; 2]) -> bool {
    c == 0 || r == 0 || c + 1 == ground.columns() || r + 1 == ground.rows()
}

/// The heights at which a lake at `at` would run over: into the next hollow,
/// then with that one full into the one after, and last off the edge of the
/// ground. The lowest first; hollows shallower than `least` world units are
/// passed over. A lake may stand at any of them and not run over.
pub fn brims(ground: &Ground, at: [f32; 2], least: f32) -> Vec<f32> {
    let Some(first) = start(ground, at.map(f64::from)) else { return vec![] };
    let columns = ground.columns();
    let height = |i: usize| ground.height(i % columns, i / columns);
    let least = f64::from(least) * Z_UNITS;
    let mut seen = vec![false; columns * ground.rows()];
    seen[first] = true;
    // The lowest ground water can get to goes under first.
    let mut open = BinaryHeap::from([Reverse((height(first), first))]);
    let (mut bottom, mut top) = (height(first), height(first));
    let mut out: Vec<i32> = Vec::new();
    while let Some(Reverse((h, i))) = open.pop() {
        let last = edge(ground, [i % columns, i / columns]);
        top = if last { top.max(h) } else { top };
        if h < bottom || last {
            if f64::from(top - bottom) >= least && top > bottom && out.last().is_none_or(|&was| top > was) {
                out.push(top);
            }
            (bottom, top) = (h, h);
        }
        if last {
            break;
        }
        top = top.max(h);
        for j in joined(ground, i) {
            if !seen[j] {
                seen[j] = true;
                open.push(Reverse((height(j), j)));
            }
        }
    }
    out.into_iter().map(|h| (f64::from(h) / Z_UNITS) as f32).collect()
}
