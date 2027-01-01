//! Where a structure is open, and what was across each open edge in the
//! level.
//!
//! An edge is open where no other face of the structure runs along it. The
//! disc's faces often meet part way along an edge, so edges are compared by
//! the stretch they share and not by their ends.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::Opening;
use mesh_edit::math::{Vec2, Vec3, add, cross, dot, length, lerp, lerp2, newell, normalize, sub};

use crate::level::{EMPTY, Level, grow, points};
use crate::matter::{Matter, Words, matter};
use crate::take::Taken;
use crate::volume::Side;

/// Two edges this close run along each other.
const TOUCH: f32 = 0.004;
/// A shorter open stretch is left out.
const SLIVER: f32 = 0.02;
/// Twice the area of a face too thin to have a side.
const FLAT: f32 = 1e-7;
/// How far off a doorway an edge round it may lie.
const ON_DOORWAY: f32 = 0.12;
const CELL: f32 = 2.0;

/// What was across an open edge.
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Across {
    /// The face went on, and the recipe's volume cut it here.
    Cut(Side),
    /// Another face of the level, left behind: into its faces, and what it
    /// is made of.
    Left { face: u32, matter: Matter },
    /// Nothing: the level is open there itself.
    Open,
}

/// An open stretch of a face's edge, in level space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct OpenEdge {
    /// Into [`Taken::faces`].
    pub face: u32,
    /// The structure is on the left, seen from the side the face shows.
    pub ends: [Vec3; 2],
    pub uv: [Vec2; 2],
    /// The face's normal, on the side it shows.
    pub normal: Vec3,
    /// Level with the face, square to the edge, out of the structure.
    pub facing: Vec3,
    pub across: Across,
    /// The doorway it goes round, into the level's openings.
    pub door: Option<u16>,
}

impl OpenEdge {
    pub fn length(&self) -> f32 {
        length(sub(self.ends[1], self.ends[0]))
    }
}

/// Edges by where they are.
#[derive(Default)]
pub(crate) struct Stretches {
    /// Each with the face it is of.
    list: Vec<([Vec3; 2], u32)>,
    cells: BTreeMap<[i32; 3], Vec<u32>>,
}

impl Stretches {
    /// The cells an edge is in, but for those outside `within`.
    fn cells(ends: [Vec3; 2], within: &[Vec3; 2]) -> impl Iterator<Item = [i32; 3]> + use<> {
        let span = |k: usize| {
            let low = (ends[0][k].min(ends[1][k]) - TOUCH).max(within[0][k]);
            let high = (ends[0][k].max(ends[1][k]) + TOUCH).min(within[1][k]);
            let cell = |x: f32| (x / CELL).floor() as i32;
            // An edge outside has no cells.
            if low <= high {
                cell(low)..cell(high) + 1
            } else {
                0..0
            }
        };
        let (x, y, z) = (span(0), span(1), span(2));
        x.flat_map(move |i| {
            let z = z.clone();
            y.clone()
                .flat_map(move |j| z.clone().map(move |k| [i, j, k]))
        })
    }

    pub fn add(&mut self, ends: [Vec3; 2], face: u32, within: &[Vec3; 2]) {
        let index = self.list.len() as u32;
        for cell in Stretches::cells(ends, within) {
            self.cells.entry(cell).or_default().push(index);
        }
        self.list.push((ends, face));
    }

    /// The stretches of `ends`, in units along it, that edges of faces other
    /// than `but` run along.
    pub fn along(&self, ends: [Vec3; 2], within: &[Vec3; 2], but: u32) -> Vec<([f32; 2], u32)> {
        let mut near: Vec<u32> = Stretches::cells(ends, within)
            .filter_map(|c| self.cells.get(&c))
            .flatten()
            .copied()
            .collect();
        near.sort_unstable();
        near.dedup();
        let line = Line::new(ends);
        near.into_iter()
            .map(|i| &self.list[i as usize])
            .filter(|(_, face)| *face != but)
            .filter_map(|(other, face)| Some((line.shared(*other, TOUCH)?, *face)))
            .collect()
    }
}

/// The stretch of `a`, in units along it, that `b` runs along no further off
/// than `touch`.
pub(crate) fn shared(a: [Vec3; 2], b: [Vec3; 2], touch: f32) -> Option<[f32; 2]> {
    Line::new(a).shared(b, touch)
}

/// An edge that many are held against.
struct Line {
    ends: [Vec3; 2],
    far: f32,
    way: Vec3,
}

impl Line {
    fn new(ends: [Vec3; 2]) -> Line {
        let run = sub(ends[1], ends[0]);
        Line {
            ends,
            far: length(run),
            way: normalize(run),
        }
    }

    /// As [`shared`].
    fn shared(&self, b: [Vec3; 2], touch: f32) -> Option<[f32; 2]> {
        let Line { ends: a, far, way } = *self;
        let [s, e] = b.map(|p| dot(sub(p, a[0]), way));
        if (e - s).abs() < 1e-4 {
            return None;
        }
        let (low, high) = (s.min(e).max(0.0), s.max(e).min(far));
        if high - low < 1e-3 {
            return None;
        }
        let off = |t: f32| {
            let on_a = lerp(a[0], a[1], t / far);
            let on_b = lerp(b[0], b[1], (t - s) / (e - s));
            length(sub(on_a, on_b))
        };
        (off(low) <= touch && off(high) <= touch).then_some([low, high])
    }
}

/// What of `0..far` none of `covered` is over, but for slivers.
pub(crate) fn free(far: f32, mut covered: Vec<[f32; 2]>, sliver: f32) -> Vec<[f32; 2]> {
    covered.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out = Vec::new();
    let mut at = 0.0f32;
    for [low, high] in covered.into_iter().chain([[far, far]]) {
        if low - at > sliver {
            out.push([at, low]);
        }
        at = at.max(high);
    }
    out
}

fn twice_area(p: [Vec3; 3]) -> f32 {
    length(cross(sub(p[1], p[0]), sub(p[2], p[0])))
}

/// Every open edge of `taken`, by face.
pub fn rim(level: &Level, taken: &Taken, words: &Words) -> Vec<OpenEdge> {
    let mut out = Vec::new();
    rim_while(level, taken, words, |edge| {
        out.push(edge);
        true
    });
    out
}

/// The open edges of [`rim`], one at a time, for as long as `more` says so.
pub(crate) fn rim_while(
    level: &Level,
    taken: &Taken,
    words: &Words,
    mut more: impl FnMut(OpenEdge) -> bool,
) {
    if taken.faces.is_empty() {
        return;
    }
    let within = [
        taken.bounds[0].map(|x| x - 0.05),
        taken.bounds[1].map(|x| x + 0.05),
    ];
    let edges = |p: [Vec3; 3]| (0..3).map(move |k| [p[k], p[(k + 1) % 3]]);
    let mut mine = Stretches::default();
    for (i, f) in taken.faces.iter().enumerate() {
        let p = points(&f.face);
        if twice_area(p) > FLAT {
            edges(p).for_each(|e| mine.add(e, i as u32, &within));
        }
    }
    let whole: BTreeSet<u32> = taken
        .faces
        .iter()
        .filter(|f| f.of.is_none())
        .map(|f| f.from)
        .collect();
    let mut theirs = Stretches::default();
    for (i, f) in level.structure.faces.iter().enumerate() {
        let p = points(f);
        let mut bounds = EMPTY;
        p.into_iter().for_each(|p| grow(&mut bounds, p));
        let near = (0..3).all(|k| bounds[0][k] <= within[1][k] && bounds[1][k] >= within[0][k]);
        if near && !whole.contains(&(i as u32)) && twice_area(p) > FLAT {
            edges(p).for_each(|e| theirs.add(e, i as u32, &within));
        }
    }
    let matters: Vec<Matter> = level
        .structure
        .materials
        .iter()
        .map(|m| matter(m, words))
        .collect();
    let made_of = |face: u32| {
        let material = usize::from(level.structure.faces[face as usize].material);
        matters.get(material).copied().unwrap_or(Matter::Unseen)
    };
    let cuts: BTreeMap<(u32, usize), Side> = taken
        .cuts
        .iter()
        .map(|c| ((c.face, usize::from(c.corner)), c.side))
        .collect();

    for (i, f) in taken.faces.iter().enumerate() {
        let p = points(&f.face);
        if twice_area(p) <= FLAT {
            continue;
        }
        // The corners come in either order; their normals say which side
        // shows.
        let shown = f
            .face
            .corners
            .iter()
            .fold([0.0; 3], |n, c| add(n, c.normal));
        let round = normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])));
        let back = dot(round, shown) < 0.0;
        let normal = if back { round.map(|x| -x) } else { round };
        for k in 0..3 {
            let next = (k + 1) % 3;
            let (a, b) = if back { (next, k) } else { (k, next) };
            let whole = [p[a], p[b]];
            let far = length(sub(p[b], p[a]));
            let covered = mine.along(whole, &within, i as u32);
            let covered = covered.into_iter().map(|(span, _)| span).collect();
            for span in free(far, covered, SLIVER) {
                let part = |t: f32| {
                    let t = t / far;
                    let (u, v) = (f.face.corners[a].uv, f.face.corners[b].uv);
                    (lerp(p[a], p[b], t), lerp2(u, v, t))
                };
                let mut keep = |span: [f32; 2], across: Across| {
                    let [(from, uv), (to, uw)] = span.map(part);
                    let ends = [from, to];
                    more(OpenEdge {
                        face: i as u32,
                        ends,
                        uv: [uv, uw],
                        normal,
                        facing: normalize(cross(sub(to, from), normal)),
                        across,
                        door: doorway(&level.structure.openings, ends),
                    })
                };
                if let Some(side) = cuts.get(&(i as u32, k)) {
                    if !keep(span, Across::Cut(*side)) {
                        return;
                    }
                    continue;
                }
                let mut beside = theirs.along(whole, &within, f.from);
                // Ground closes an edge whatever else meets there.
                beside.sort_by_key(|(_, face)| (rank(made_of(*face)), *face));
                for (span, face) in shares(span, &beside) {
                    let across = face.map_or(Across::Open, |face| Across::Left {
                        face,
                        matter: made_of(face),
                    });
                    if !keep(span, across) {
                        return;
                    }
                }
            }
        }
    }
}

fn rank(matter: Matter) -> u8 {
    match matter {
        Matter::Ground => 0,
        m if m.belongs() => 1,
        _ => 2,
    }
}

/// `span` divided by which of `beside` is along it, the first that is.
fn shares(span: [f32; 2], beside: &[([f32; 2], u32)]) -> Vec<([f32; 2], Option<u32>)> {
    let mut stops: Vec<f32> = beside
        .iter()
        .flat_map(|(s, _)| *s)
        .filter(|t| *t > span[0] + SLIVER && *t < span[1] - SLIVER)
        .chain(span)
        .collect();
    stops.sort_by(f32::total_cmp);
    stops.dedup_by(|a, b| *a - *b < SLIVER && *a != span[1]);
    let mut out: Vec<([f32; 2], Option<u32>)> = Vec::new();
    for pair in stops.windows(2) {
        let middle = 0.5 * (pair[0] + pair[1]);
        let on = beside
            .iter()
            .find(|(s, _)| s[0] <= middle && middle <= s[1])
            .map(|(_, face)| *face);
        match out.last_mut() {
            Some((had, face)) if *face == on => had[1] = pair[1],
            _ => out.push(([pair[0], pair[1]], on)),
        }
    }
    out
}

/// The opening both ends lie on.
fn doorway(openings: &[Opening], ends: [Vec3; 2]) -> Option<u16> {
    let on = |o: &Opening| {
        let Some(first) = o.points.first() else {
            return false;
        };
        let normal = normalize(newell(&o.points));
        let mut bounds = EMPTY;
        o.points.iter().for_each(|p| grow(&mut bounds, *p));
        ends.iter().all(|p| {
            dot(normal, sub(*p, *first)).abs() <= ON_DOORWAY
                && (0..3)
                    .all(|k| p[k] >= bounds[0][k] - ON_DOORWAY && p[k] <= bounds[1][k] + ON_DOORWAY)
        })
    };
    openings.iter().position(on).map(|i| i as u16)
}

/// Points that are one point when they are close enough.
pub(crate) struct Weld {
    far: f32,
    pub points: Vec<Vec3>,
    cells: BTreeMap<[i32; 3], Vec<usize>>,
}

impl Weld {
    pub fn new(far: f32) -> Weld {
        Weld {
            far,
            points: Vec::new(),
            cells: BTreeMap::new(),
        }
    }

    /// The number of the point at `p`.
    pub fn at(&mut self, p: Vec3) -> usize {
        let cell = p.map(|x| (x / self.far).floor() as i32);
        for n in 0..27 {
            let near = [
                cell[0] + n % 3 - 1,
                cell[1] + n / 3 % 3 - 1,
                cell[2] + n / 9 - 1,
            ];
            let had = self.cells.get(&near).into_iter().flatten().copied();
            for i in had {
                if length(sub(self.points[i], p)) <= self.far {
                    return i;
                }
            }
        }
        self.points.push(p);
        self.cells
            .entry(cell)
            .or_default()
            .push(self.points.len() - 1);
        self.points.len() - 1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{STONE, Sketch, recipe};
    use crate::recipe::Volume;
    use crate::take::take;
    use building_kit::Part;

    fn half(from: f32, to: f32) -> Vec<Volume> {
        vec![Volume::Prism {
            prism: vec![[from, -9.0], [to, -9.0], [to, 9.0], [from, 9.0]],
            from: -9.0,
            to: 9.0,
        }]
    }

    fn open(level: &Level, cut: Vec<Volume>) -> Vec<OpenEdge> {
        let taken = take(level, &recipe(cut), &Words::default());
        rim(level, &taken, &Words::default())
    }

    #[test]
    fn a_whole_box_is_closed_and_a_cut_one_is_open_where_it_was_cut() {
        let mut s = Sketch::new();
        s.cuboid([0.0; 3], [8.0, 4.0, 3.0], STONE);
        let level = s.level();
        assert!(open(&level, half(-1.0, 9.0)).is_empty());

        let edges = open(&level, half(-1.0, 4.0));
        let all: f32 = edges.iter().map(OpenEdge::length).sum();
        assert!((all - 14.0).abs() < 1e-3, "{all}");
        for e in &edges {
            assert!(matches!(e.across, Across::Cut(_)), "{e:?}");
            assert!(e.ends.iter().all(|p| (p[0] - 4.0).abs() < 1e-4));
            assert!(e.facing[0] > 0.999, "out of the structure: {e:?}");
        }
    }

    #[test]
    fn faces_that_meet_part_way_along_an_edge_leave_nothing_open() {
        let mut s = Sketch::new();
        let wall = |x: [f32; 2], z: [f32; 2]| {
            [
                [x[0], 0.0, z[0]],
                [x[1], 0.0, z[0]],
                [x[1], 0.0, z[1]],
                [x[0], 0.0, z[1]],
            ]
        };
        s.quad(wall([0.0, 4.0], [0.0, 3.0]), STONE);
        s.quad(wall([4.0, 8.0], [0.0, 1.0]), STONE);
        s.quad(wall([4.0, 8.0], [1.0, 3.0]), STONE);
        let edges = open(&s.level(), half(-1.0, 9.0));
        let all: f32 = edges.iter().map(OpenEdge::length).sum();
        // Only the way round all three.
        assert!((all - 22.0).abs() < 1e-3, "{all}");
        assert!(edges.iter().all(|e| e.across == Across::Open));
    }

    #[test]
    fn a_face_left_behind_is_named_and_a_doorway_known() {
        let mut s = Sketch::new();
        let floor = |x: f32| {
            [
                [x, 0.0, 0.0],
                [x + 4.0, 0.0, 0.0],
                [x + 4.0, 4.0, 0.0],
                [x, 4.0, 0.0],
            ]
        };
        s.quad(floor(0.0), STONE);
        s.part = Part::Room(1);
        s.quad(floor(4.0), STONE);
        let mut level = s.level();
        let rooms = || vec![Volume::Rooms { rooms: vec![0] }];
        let across = |level: &Level| -> Vec<OpenEdge> {
            let mut edges = open(level, rooms());
            edges.retain(|e| e.across != Across::Open);
            edges
        };
        let edges = across(&level);
        assert_eq!(edges.len(), 1);
        let Across::Left { face, matter } = edges[0].across else {
            panic!("{edges:?}")
        };
        assert_eq!(level.structure.faces[face as usize].part, Part::Room(1));
        assert_eq!((matter, edges[0].door), (Matter::Built, None));

        level.structure.openings.push(Opening {
            points: vec![
                [4.0, 0.0, 0.0],
                [4.0, 4.0, 0.0],
                [4.0, 4.0, 3.0],
                [4.0, 0.0, 3.0],
            ],
        });
        assert_eq!(across(&level)[0].door, Some(0));
    }

    #[test]
    fn what_is_free_of_what_covers_it() {
        let covered = vec![[4.0, 6.0], [0.0, 1.0], [5.0, 5.5]];
        assert_eq!(free(8.0, covered, 0.1), [[1.0, 4.0], [6.0, 8.0]]);
        assert_eq!(free(8.0, vec![[0.05, 7.95]], 0.1), Vec::<[f32; 2]>::new());
        assert_eq!(free(2.0, Vec::new(), 0.1), [[0.0, 2.0]]);
    }
}
