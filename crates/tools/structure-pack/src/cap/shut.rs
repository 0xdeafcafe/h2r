//! A joint that nothing is to stand against, closed off
//! (docs/tools/building-chunks/building-chunks.md, "Closed off").
//!
//! The open edges of a joint go round a way through, or round what is solid
//! beside one. All of it is covered: a flat side of the level is laid over
//! the widest of its outlines, with whatever is in it.

use super::*;

/// How far apart the feet of a joint may be: ground or a floor lies between
/// them.
const REACH: f32 = 10.0;

/// What closes a joint.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lid {
    pub faces: Vec<PatchFace>,
    /// The open edges it closes, into [`Settled::edges`].
    pub edges: Vec<u32>,
}

/// Closes one joint of a structure. `None` when its outlines do not close or
/// no flat side of the level can be laid over them.
pub fn shut(
    level: &Level,
    taken: &Taken,
    settled: &Settled,
    words: &Words,
    joint: &Joint,
) -> Option<Lid> {
    let bits = |ends: &[Vec3; 2]| {
        let mut ends = ends.map(|p| p.map(f32::to_bits));
        ends.sort_unstable();
        ends
    };
    let own: BTreeSet<_> = joint.edges.iter().map(bits).collect();
    let all = settled.edges.iter().enumerate();
    let on: Vec<u32> = all
        .filter(|(_, e)| own.contains(&bits(&e.ends)))
        .map(|(i, _)| i as u32)
        .collect();
    let plane = Plane::new(joint.out, dot(joint.out, joint.at));
    let is_off = |i: &u32| {
        let ends = settled.edges[*i as usize].ends;
        ends.iter().any(|p| plane.off(*p).abs() > ON)
    };
    if on.is_empty() || on.iter().any(is_off) {
        return None;
    }
    let (nodes, mut lines) = outlines(&plane, &on, &settled.edges);
    join(&plane, &nodes, &mut lines, &[], &Foot::default(), REACH).ok()?;

    // Each outline with its inside on the left, whatever is solid there.
    let mut round: Vec<([Vec2; 2], Vec<Line>)> = hanging(nodes.len(), &lines)
        .into_iter()
        .map(|lot| {
            let mut own: Vec<Line> = lot.into_iter().map(|i| lines[i]).collect();
            let twice = own.iter().map(|l| {
                let [a, b] = l.ends.map(|n| nodes[n]);
                a[0] * b[1] - b[0] * a[1]
            });
            if twice.sum::<f32>() < 0.0 {
                own.iter_mut().for_each(|l| l.ends.reverse());
            }
            (around(&nodes, own.iter()), own)
        })
        .collect();
    let size = |[low, high]: &[Vec2; 2]| (high[0] - low[0]) * (high[1] - low[1]);
    round.sort_by(|a, b| size(&b.0).total_cmp(&size(&a.0)));
    let mut section = Section::bare(plane);
    let mut widest: Vec<[Vec2; 2]> = Vec::new();
    let mut within: Vec<Line> = Vec::new();
    for (bounds, own) in round {
        let has = |r: &[Vec2; 2]| {
            (0..2).all(|k| r[0][k] <= bounds[0][k] + WELD && bounds[1][k] <= r[1][k] + WELD)
        };
        if widest.iter().any(has) {
            within.extend(own);
            continue;
        }
        let lot = widest.len();
        let of: Vec<usize> = (0..own.len()).collect();
        let slabs = fill(&nodes, &own, &of)?;
        section.slabs.extend(slabs.into_iter().map(|s| (s, lot)));
        widest.push(bounds);
    }
    // One beside an outline and not in it would stay open.
    let is_covered = |l: &Line| {
        let [a, b] = l.ends.map(|n| nodes[n]);
        let middle = [0, 1].map(|k| 0.5 * (a[k] + b[k]));
        section.slabs.iter().any(|(s, _)| s.has(middle))
    };
    if !within.iter().all(is_covered) {
        return None;
    }

    let materials = &level.structure.materials;
    let matters: Vec<Matter> = materials.iter().map(|m| matter(m, words)).collect();
    let sheets = Sheets {
        level,
        matters: &matters,
    };
    let most = sheets.most(taken, &settled.edges, &on);
    let mut faces = Vec::new();
    for lot in 0..widest.len() {
        if section.slabs.iter().any(|(_, l)| *l == lot) {
            faces.extend(section.cover(lot, &sheets, most, None)?);
        }
    }
    (!faces.is_empty()).then_some(Lid { faces, edges: on })
}

#[cfg(test)]
#[path = "shut_tests.rs"]
mod tests;
