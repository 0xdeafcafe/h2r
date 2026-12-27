//! Cutting a piece along its sides, and joining two pieces along the side of
//! the model they both have (docs/apps/studio/design/model.md, "Wrap").

use std::collections::{BTreeMap, BTreeSet, HashSet};

use bitmap_edit::unwrap::{FaceName, Unwrap};

use super::{Corner, Points, ordered};
use crate::app::model_view::laid::Laid;
use crate::app::model_view::laid::held::Map;

/// Two sides that are one edge of the model, their ends in the same order.
type Pair = [[u32; 2]; 2];

/// Where a piece goes, and on which copy of the picture that is.
type Goes = (Map, [f32; 2]);

/// The turn, size and move that lays the first of each of `pairs` nearest to
/// the second, turned over as well when it is `mirrored`.
pub(in crate::app::model_view) fn fit(pairs: &[([f32; 2], [f32; 2])], mirrored: bool) -> Option<Map> {
    let over = if mirrored { -1.0 } else { 1.0 };
    let pairs: Vec<[[f64; 2]; 2]> = pairs.iter().map(|(a, b)| [[f64::from(a[0]) * over, f64::from(a[1])], b.map(f64::from)]).collect();
    let mean = |n: usize| [0, 1].map(|i| pairs.iter().map(|p| p[n][i]).sum::<f64>() / pairs.len().max(1) as f64);
    let (from, to) = (mean(0), mean(1));
    let (mut along, mut across, mut long) = (0.0, 0.0, 0.0);
    for [a, b] in &pairs {
        let (a, b) = ([a[0] - from[0], a[1] - from[1]], [b[0] - to[0], b[1] - to[1]]);
        along += a[0] * b[0] + a[1] * b[1];
        across += a[0] * b[1] - a[1] * b[0];
        long += a[0] * a[0] + a[1] * a[1];
    }
    if long < 1e-9 || along.hypot(across) < 1e-9 {
        return None;
    }
    let (c, s) = (along / long, across / long);
    let at = [to[0] - c * from[0] + s * from[1], to[1] - s * from[0] - c * from[1]];
    Some(Map([[c * over, -s, at[0]], [s * over, c, at[1]]].map(|r| r.map(|v| v as f32))))
}

impl Points {
    /// Whether the face `side` is of goes from its first end to its second.
    fn forward(&self, side: [u32; 2]) -> Option<bool> {
        self.on_face(side).map(|(_, [a, b])| b == (a + 1) % 3)
    }

    /// Whether the face `side` is of has its corners the way round they are
    /// on the model, seen on the picture.
    fn mirrored(&self, side: [u32; 2]) -> Option<bool> {
        let [a, b, c] = self.of(self.on_face(side)?.0)?.map(|p| self.at[p as usize]);
        Some((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]) < 0.0)
    }

    fn piece_copy(&self, side: [u32; 2]) -> [f32; 2] {
        self.copy[side[0] as usize]
    }
}

impl Laid {
    /// The side that is the same edge of the model as `side` and lies
    /// somewhere else: what it can be joined with. Its ends are in the same
    /// order.
    pub fn across(&self, side: [u32; 2]) -> Option<[u32; 2]> {
        let all = self.points();
        let way = all.forward(side)?;
        let key = |p: u32| all.on_key(p);
        let far = |s: &[u32; 2]| (0..2).map(|k| (0..2).map(|i| (all.at[s[k] as usize][i] - all.at[side[k] as usize][i]).powi(2)).sum::<f32>()).sum::<f32>();
        let there = all.edges.get(&ordered(key(side[0]), key(side[1])))?.iter();
        let same = there.filter(|s| ordered(s[0], s[1]) != ordered(side[0], side[1]));
        let turned = same.map(|[a, b]| if key(*a) == key(side[0]) { [*a, *b] } else { [*b, *a] });
        // The faces on two sides of an edge go along it opposite ways: one
        // that goes the same way is the back of this one.
        turned.filter(|s| all.forward(*s) == Some(!way)).min_by(|a, b| far(a).total_cmp(&far(b)))
    }

    /// The sides of `faces` that only one of them has.
    pub fn round(&self, faces: &BTreeSet<u32>) -> BTreeSet<[u32; 2]> {
        let mut times: BTreeMap<[u32; 2], u32> = BTreeMap::new();
        for of in faces.iter().filter_map(|n| self.points().of(*n)) {
            super::sides(of).into_iter().filter(|[a, b]| a != b).for_each(|s| *times.entry(s).or_default() += 1);
        }
        times.into_iter().filter(|(_, n)| *n == 1).map(|(s, _)| s).collect()
    }

    /// Those of `sides` that hold two faces together.
    pub fn holding(&self, sides: &BTreeSet<[u32; 2]>) -> BTreeSet<[u32; 2]> {
        let held = |s: &&[u32; 2]| {
            let of: Vec<(u32, [u8; 2])> = self.points().faces_of(**s).collect();
            of.len() > 1 && !of.iter().any(|(n, side)| self.is_cut(*n, *side))
        };
        sides.iter().filter(held).copied().collect()
    }

    fn is_cut(&self, face: u32, [a, b]: [u8; 2]) -> bool {
        self.cuts.contains(&(face, if b == (a + 1) % 3 { a } else { b }))
    }

    /// Each of `sides` by the faces it is of and where its ends are on the
    /// model.
    pub(in crate::app::model_view) fn sides_at(&self, sides: impl IntoIterator<Item = [u32; 2]>) -> Vec<(u32, [[f32; 3]; 2])> {
        let all = self.points();
        sides.into_iter().flat_map(|s| all.faces_of(s).map(move |(n, _)| (n, s.map(|p| all.on[p as usize])))).collect()
    }

    /// Whether a cut along `sides` makes more pieces of it.
    pub fn parts(&self, sides: &BTreeSet<[u32; 2]>) -> bool {
        let more = sides.iter().flat_map(|s| self.points().faces_of(*s)).map(|(n, [a, b])| (n, if b == (a + 1) % 3 { a } else { b }));
        let cuts: HashSet<(FaceName, u8)> = self.cuts.iter().copied().chain(more).map(|(face, k)| (FaceName { section: 0, face }, k)).collect();
        Unwrap::cut(self.unwrap.faces().to_vec(), &cuts).pieces() > self.unwrap.pieces()
    }

    /// Where the corners go once what is on both sides of `sides` is joined
    /// there: the smaller piece comes to the larger, and where both are one
    /// piece they meet in the middle. None go where a cut moved nothing.
    pub(in crate::app::model_view) fn joined(&self, sides: &BTreeSet<[u32; 2]>) -> Result<Vec<Corner>, String> {
        let all = self.points();
        let piece = |s: [u32; 2]| all.on_face(s).and_then(|(n, _)| self.piece_of(n));
        let mut pairs: Vec<([u32; 2], Pair)> = Vec::new();
        for s in sides {
            let Some(other) = self.across(*s) else { continue };
            // Both sides of it may be picked.
            let twice = ordered(other[0], other[1]);
            if !(sides.contains(&twice) && twice < *s)
                && let (Some(a), Some(b)) = (piece(*s), piece(other))
            {
                pairs.push(([a, b], [*s, other]));
            }
        }
        if pairs.is_empty() {
            let cut = sides.iter().flat_map(|s| all.faces_of(*s)).any(|(n, side)| self.is_cut(n, side));
            return if cut { Ok(Vec::new()) } else { Err("There is nothing else on that edge of the model to join it with".to_owned()) };
        }
        // One with pinned points is the one that stays.
        let pinned: BTreeSet<u32> = self.pins.iter().filter_map(|(n, _)| self.piece_of(*n)).collect();
        let has_pins = |p: u32| pinned.contains(&p);
        let mut goes: BTreeMap<u32, Goes> = BTreeMap::new();
        let mut order: Vec<u32> = Vec::new();
        loop {
            let one = pairs.iter().find(|(of, _)| goes.contains_key(&of[0]) != goes.contains_key(&of[1]));
            if let Some((of, _)) = one {
                let comes = if goes.contains_key(&of[0]) { of[1] } else { of[0] };
                if has_pins(comes) {
                    return Err("Both have pinned points, so neither can come to the other. Unpin one first".to_owned());
                }
                let place = self.comes(&pairs, comes, &goes).ok_or("The edge has no length on the picture, so nothing can be laid along it")?;
                goes.insert(comes, place);
                order.push(comes);
                continue;
            }
            // The largest of those left stays where it is.
            let left = pairs.iter().flat_map(|(of, side)| [(of[0], side[0]), (of[1], side[1])]).filter(|(p, _)| !goes.contains_key(p));
            let Some((stays, side)) = left.max_by_key(|(p, _)| (has_pins(*p), self.faces_in(*p).len(), std::cmp::Reverse(*p))) else { break };
            goes.insert(stays, (Map::NONE, all.piece_copy(side)));
            order.push(stays);
        }
        let mut to: BTreeMap<u32, ([f32; 2], [f32; 2])> = BTreeMap::new();
        for (n, corners) in all.corners.iter().enumerate() {
            let of = corners.first().and_then(|(face, _)| self.piece_of(*face));
            if let Some((map, copy)) = of.and_then(|p| goes.get(&p))
                && (*map != Map::NONE || *copy != all.copy[n])
            {
                to.insert(n as u32, (map.at(all.at[n]), *copy));
            }
        }
        // Both have the very same place there, or they would not hold.
        let rank = |p: u32| order.iter().position(|o| *o == p);
        for ([a, b], side) in &pairs {
            let [first, then] = if rank(*a) <= rank(*b) { *side } else { [side[1], side[0]] };
            for (p, q) in first.into_iter().zip(then) {
                let at = |p: u32, to: &BTreeMap<u32, ([f32; 2], [f32; 2])>| to.get(&p).copied().unwrap_or((all.at[p as usize], all.copy[p as usize]));
                let (mut place, copy) = at(p, &to);
                if a == b {
                    let (other, _) = at(q, &to);
                    place = [0, 1].map(|i| (place[i] + other[i]) * 0.5);
                }
                to.insert(p, (place, copy));
                to.insert(q, (place, copy));
            }
        }
        self.corners_to(to.into_iter().map(|(p, (at, copy))| (p, at, copy)))
    }

    /// Where the piece `comes` goes to lie along those that have a place.
    fn comes(&self, pairs: &[([u32; 2], Pair)], comes: u32, goes: &BTreeMap<u32, Goes>) -> Option<Goes> {
        let all = self.points();
        let mut ends = Vec::new();
        let mut found = None;
        for ([a, b], [s, t]) in pairs {
            let (from, to, stays) = if *a == comes { (s, t, b) } else if *b == comes { (t, s, a) } else { continue };
            let Some((map, copy)) = goes.get(stays) else { continue };
            ends.extend((0..2).map(|k| (all.at[from[k] as usize], map.at(all.at[to[k] as usize]))));
            let [[p, q, _], [r, v, _]] = map.0;
            let turned = p * v - q * r < 0.0;
            found = found.or(Some((all.mirrored(*from)? != (all.mirrored(*to)? != turned), *copy)));
        }
        let (mirrored, copy) = found?;
        Some((fit(&ends, mirrored)?, copy))
    }
}

#[cfg(test)]
#[path = "seams_tests.rs"]
mod tests;
