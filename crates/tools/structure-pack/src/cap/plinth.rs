//! A structure that stood on a slope or a cliff, made to stand on level
//! ground (docs/tools/building-chunks/building-chunks.md, "The plinth").
//!
//! The ground closed it off where the two met. With the ground gone every
//! such edge is open, and those above the new ground hang in the air. From
//! each a wall goes straight down: a flat upright side of the structure's own
//! stone, laid again beside itself in level courses and cut along the edge.
//! Two edges that share a corner go down along one line, so walls that begin
//! at a closed way round are closed all the way down.

use building_kit::MaterialKind;

use super::*;

/// An edge no longer than this seen from above goes straight up.
const UPRIGHT: f32 = 0.01;
/// How far off a wall's plane another edge of it may be.
const FLAT: f32 = 2e-3;
/// How far down the open foot of a wall is still looked for, seen from
/// where the ground met the wall: this near it, and this much further off
/// for each unit down.
const BELOW: f32 = 0.3;
const LEAN: f32 = 0.1;

/// The walls below a structure.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plinth {
    pub faces: Vec<PatchFace>,
    /// Where they end, at the height that was asked for.
    pub ground: Vec<[Vec3; 2]>,
    /// The edges that stay open above that height.
    pub left: Vec<[Vec3; 2]>,
    pub area: f32,
    /// The highest of them.
    pub high: f32,
}

/// The part of an edge above a height.
fn above([a, b]: [Vec3; 2], to: f32) -> Option<[Vec3; 2]> {
    if a[2].max(b[2]) <= to + THIN {
        return None;
    }
    let cut = |low: Vec3, high: Vec3| {
        let t = (to - low[2]) / (high[2] - low[2]);
        let p = add(low, scale(sub(high, low), t));
        [p[0], p[1], to]
    };
    Some([
        if a[2] < to { cut(a, b) } else { a },
        if b[2] < to { cut(b, a) } else { b },
    ])
}

/// What lies between a line of a wall and `to`, as parts with level foot and
/// top.
fn under([a, b]: [Vec2; 2], to: f32) -> impl Iterator<Item = Slab> {
    let (low, high) = (a[1].min(b[1]), a[1].max(b[1]));
    let lines = [0; 2];
    let square = Slab {
        v: [to, low],
        left: [a[0]; 2],
        right: [b[0]; 2],
        lines,
    };
    let rises = a[1] < b[1];
    let slope = Slab {
        v: [low, high],
        left: if rises { [a[0], b[0]] } else { [a[0]; 2] },
        right: if rises { [b[0]; 2] } else { [b[0], a[0]] },
        lines,
    };
    let is_there = |s: &Slab| s.v[1] - s.v[0] > THIN;
    [square, slope].into_iter().filter(is_there)
}

/// The open edges the ground met or hid. A wall may go on down further than
/// the ground was looked for above an edge, so the open foot of one below
/// where it met the ground is one as well.
fn hems(settled: &Settled) -> Vec<u32> {
    let foot = &settled.foot;
    let is_below = |e: &OpenEdge| {
        let p = scale(add(e.ends[0], e.ends[1]), 0.5);
        foot.line.iter().any(|[a, b]| {
            let run = [b[0] - a[0], b[1] - a[1], 0.0];
            let to = [p[0] - a[0], p[1] - a[1], 0.0];
            let long = dot(run, run);
            let t = if long > 0.0 {
                (dot(run, to) / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let down = a[2] + t * (b[2] - a[2]) - p[2];
            down >= 0.0 && length(sub(to, scale(run, t))) <= BELOW + LEAN * down
        })
    };
    let edges = settled.edges.iter().enumerate();
    edges
        .filter(|(i, e)| {
            foot.grounded.get(*i).copied().unwrap_or(false)
                || (e.across == Across::Open && e.facing[2] < -0.5 && is_below(e))
        })
        .map(|(i, _)| i as u32)
        .collect()
}

/// The walls that carry a structure down to level ground at the height `to`.
/// `None` when nothing of it hangs above that, or it has no flat side to cut
/// them from.
pub fn plinth(
    level: &Level,
    taken: &Taken,
    settled: &Settled,
    words: &Words,
    to: f32,
) -> Option<Plinth> {
    let hems = hems(settled);
    let mut out = Plinth::default();
    let mut straight: Vec<[Vec3; 2]> = Vec::new();
    // The ends of the walls: each closes what is open right below it.
    let mut ends: Vec<Vec3> = Vec::new();
    let mut walls: Vec<(Plane, Vec<[Vec2; 2]>)> = Vec::new();
    for i in &hems {
        let e = &settled.edges[*i as usize];
        let Some([a, b]) = above(e.ends, to) else {
            continue;
        };
        let run = [b[0] - a[0], b[1] - a[1], 0.0];
        if length(run) <= UPRIGHT {
            straight.push([a, b]);
            continue;
        }
        // The top of an upright wall: what would go down is that wall.
        if e.facing[2] > 0.02 && e.normal[2].abs() < 0.1 {
            out.left.push([a, b]);
            continue;
        }
        // The structure is on the left of its edges, so what goes down shows
        // the side that is outside.
        let n = normalize(cross(run, [0.0, 0.0, 1.0]));
        let is_of =
            |p: &Plane| dot(p.n, n) > 0.9999 && [a, b].iter().all(|q| p.off(*q).abs() < FLAT);
        let at = walls.iter().position(|(p, _)| is_of(p)).unwrap_or_else(|| {
            walls.push((Plane::new(n, dot(n, a)), Vec::new()));
            walls.len() - 1
        });
        let (plane, lines) = &mut walls[at];
        lines.push([plane.flat(a), plane.flat(b)]);
        ends.extend([a, b]);
        out.high = out.high.max(a[2].max(b[2]) - to);
    }
    if walls.is_empty() {
        return None;
    }
    let is_closed = |[a, b]: &[Vec3; 2]| {
        let top = a[2].max(b[2]);
        ends.iter().any(|p| {
            length([p[0] - a[0], p[1] - a[1], 0.0]) <= UPRIGHT + WELD && p[2] >= top - WELD
        })
    };
    out.left
        .extend(straight.into_iter().filter(|e| !is_closed(e)));

    // Where each wall begins and ends along itself.
    let spans: Vec<[f32; 2]> = walls
        .iter()
        .map(|(_, lines)| {
            let along = lines.iter().flatten().map(|p| p[0]);
            along.fold([f32::INFINITY, f32::NEG_INFINITY], |[l, h], x| {
                [l.min(x), h.max(x)]
            })
        })
        .collect();
    let widest = spans.iter().map(|[l, h]| h - l).fold(0.0, f32::max);
    let size = [widest, out.high];

    let materials = &level.structure.materials;
    let matters: Vec<Matter> = materials.iter().map(|m| matter(m, words)).collect();
    let sheets = Sheets {
        level,
        matters: &matters,
    };
    let own: BTreeSet<u32> = taken.faces.iter().map(|f| f.from).collect();
    let built = |f: &Face| matters.get(usize::from(f.material)) == Some(&Matter::Built);
    let stone = |f: &Face| {
        let kind = materials.get(usize::from(f.material)).map(|m| m.kind);
        built(f) && kind == Some(MaterialKind::Built)
    };
    let most = sheets.most(taken, &settled.edges, &hems);
    let upright = &walls[0].0;
    let best = |takes: &dyn Fn(&Face) -> bool| {
        sheets.best(upright, size, |i, f| own.contains(&i) && takes(f))
    };
    let sheet = best(&|f| Some(f.material) == most && stone(f))
        .or_else(|| best(&stone))
        .or_else(|| best(&built))?;

    for ((plane, lines), [first, _]) in walls.into_iter().zip(spans) {
        let section = Section::bare(plane);
        let slabs: Vec<Slab> = lines.iter().flat_map(|l| under(*l, to)).collect();
        let (faces, done) = section.laid(level, &sheet, size, [first, to], &slabs);
        let all: f32 = slabs.iter().map(Slab::area).sum();
        // A sliver or two of a wall may be too thin to lay.
        if done < FULL * all - 0.01 {
            return None;
        }
        out.area += done;
        out.faces.extend(faces);
        let feet = lines
            .iter()
            .map(|l| l.map(|p| section.plane.back([p[0], to])));
        out.ground.extend(feet);
    }
    Some(out)
}

#[cfg(test)]
#[path = "plinth_tests.rs"]
mod tests;
