//! Closing what the cut left open (docs/apps/studio/structure-pack.md,
//! "Holes").
//!
//! A hole is closed with pieces of the same level, whole and unchanged, as
//! `building_kit::edge` places them. It counts as closed only when nothing is
//! open round it any more. Any other hole is left as it is and listed, with
//! what was there in the level and why nothing fits.

use std::collections::{BTreeMap, BTreeSet};

use building_kit::edge::{Ask, Had, Target, Want, fits};
use building_kit::{Face, Grade, Library, Part, Piece, PieceId, Transform};
use mesh_edit::math::{Vec2, Vec3, add, dot, length, lerp, lerp2, normalize, scale, sub};

use crate::foot::Foot;
use crate::level::{EMPTY, Level, grow};
use crate::matter::Matter;
use crate::rim::{Across, OpenEdge, Weld, free, shared};
use crate::take::Taken;
use crate::volume::Side;

/// Ends this close are one corner.
const WELD: f32 = 0.02;
/// Past this turn (a cosine, about 40 degrees) an edge ends, as
/// `building_kit` ends one.
const CORNER: f32 = 0.77;
/// How far a piece's edge may lie off the hole's: `building_kit`'s limit for
/// a fit that needs no trim over it.
const NEAR: f32 = 0.08;
/// A shorter open stretch beside a piece is the joint's own width.
const JOINT: f32 = 0.1;
/// The most pieces that close one hole.
const PIECES: usize = 4;
/// The best fits tried at each step.
const TRIED: usize = 16;
/// Each piece must leave this much less open than there was.
const GAINS: f32 = 0.75;
/// How far a piece may stand out of the structure.
const OUT: f32 = 0.15;

/// What was across a hole in the level.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Was {
    /// The structure went on past this side of the recipe's volume.
    Cut(Side),
    /// A placed object that was left behind.
    Object(u32),
    /// A room that was left behind.
    Room(u32),
}

/// An opening the cut made.
#[derive(Clone, Debug, PartialEq)]
pub struct Hole {
    /// Into the open edges.
    pub edges: Vec<u32>,
    pub bounds: [Vec3; 2],
    /// The way round it, as far as it is open.
    pub length: f32,
    pub was: Vec<Was>,
}

/// A face of a piece that closes a hole, in the level's space.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PatchFace {
    pub face: Face,
    /// The level's face it is.
    pub from: u32,
}

/// What closes a hole, or some of it.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// The whole piece it is and where it stands. None for a flat side of
    /// the level, cut to the shape of the hole.
    pub piece: Option<(PieceId, Transform)>,
    pub faces: Vec<PatchFace>,
}

/// Why a hole is still open.
#[derive(Clone, Debug, PartialEq)]
pub enum Unclosed {
    /// No piece's edge runs along it; the nearest one's reason.
    NothingFits(String),
    /// Pieces fit along it and leave as much open as they close.
    LeavesMoreOpen,
    /// It is in a flat side of the cut, and an outline there does not close:
    /// what it ends is this far from the next end.
    Ends(f32),
    /// It is in a flat side of the cut, and its outlines say that something
    /// is solid without end.
    Tangled,
    /// No flat side of the level covers it.
    NothingFlat,
}

impl std::fmt::Display for Unclosed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Unclosed::NothingFits(why) => write!(f, "No piece of the level fits it. {why}"),
            Unclosed::LeavesMoreOpen => {
                f.write_str("The pieces that fit it leave as much open as they close.")
            }
            Unclosed::Ends(far) => {
                let what = "Its outline on the side of the cut does not close";
                write!(f, "{what}: it ends {far:.2} units from the next.")
            }
            Unclosed::Tangled => {
                f.write_str("Its outlines on the side of the cut run through each other.")
            }
            Unclosed::NothingFlat => f.write_str("No flat side of the level can be laid over it."),
        }
    }
}

/// What became of every open edge.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Closed {
    pub closed: Vec<(Hole, Vec<Patch>)>,
    pub left: Vec<(Hole, Unclosed)>,
    /// The doorways that lead out of it, into the level's openings. They
    /// stay open: another room joins there.
    pub doors: Vec<u16>,
    /// The length of edges that ground meets or hides.
    pub grounded: f32,
    /// The length of edges the level itself leaves open.
    pub open: f32,
}

/// A stretch still to close, with all [`building_kit::edge`] asks of one.
#[derive(Clone, Debug)]
struct Gap {
    ends: [Vec3; 2],
    uv: [Vec2; 2],
    normal: Vec3,
    facing: Vec3,
    material: String,
    want: Option<Want>,
    had: Option<Had>,
}

impl Gap {
    fn length(&self) -> f32 {
        length(sub(self.ends[1], self.ends[0]))
    }

    fn part(&self, span: [f32; 2]) -> Gap {
        let far = self.length().max(1e-6);
        let at = |t: f32| lerp(self.ends[0], self.ends[1], t / far);
        let uv = |t: f32| lerp2(self.uv[0], self.uv[1], t / far);
        Gap {
            ends: span.map(at),
            uv: span.map(uv),
            ..self.clone()
        }
    }
}

/// Closes what it can of `taken`'s holes with pieces of `library`, which is
/// the level's own.
pub fn close(
    level: &Level,
    taken: &Taken,
    edges: &[OpenEdge],
    foot: &Foot,
    library: &Library,
) -> Closed {
    let mut out = Closed::default();
    let mut doors = BTreeSet::new();
    let mut open: Vec<u32> = Vec::new();
    for (i, e) in edges.iter().enumerate() {
        let hole = match e.across {
            Across::Cut(_) => true,
            Across::Left { matter, .. } => matter.belongs(),
            Across::Open => false,
        };
        if hole && let Some(door) = e.door {
            doors.insert(door);
        } else if foot.grounded.get(i).copied().unwrap_or(false) {
            out.grounded += e.length();
        } else if hole {
            open.push(i as u32);
        } else {
            out.open += e.length();
        }
    }
    out.doors = doors.into_iter().collect();
    for hole in holes(level, edges, &open) {
        let gaps: Vec<Gap> = hole
            .edges
            .iter()
            .map(|i| gap(level, taken, &edges[*i as usize]))
            .collect();
        match patches(level, taken, gaps, library) {
            Ok(patches) => out.closed.push((hole, patches)),
            Err(why) => out.left.push((hole, why)),
        }
    }
    out
}

/// The open edges that hang together, each lot a hole.
fn holes(level: &Level, edges: &[OpenEdge], open: &[u32]) -> Vec<Hole> {
    let mut weld = Weld::new(WELD);
    let ends: Vec<[usize; 2]> = open
        .iter()
        .map(|i| edges[*i as usize].ends.map(|p| weld.at(p)))
        .collect();
    let mut group: Vec<usize> = (0..weld.points.len()).collect();
    let root = |group: &[usize], mut n: usize| {
        while group[n] != n {
            n = group[n];
        }
        n
    };
    for [a, b] in &ends {
        let (a, b) = (root(&group, *a), root(&group, *b));
        group[a.max(b)] = a.min(b);
    }
    let mut lots: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for (i, [a, _]) in open.iter().zip(&ends) {
        lots.entry(root(&group, *a)).or_default().push(*i);
    }
    let hole = |edges_of| Hole::of(level, edges, edges_of);
    lots.into_values().map(hole).collect()
}

impl Hole {
    /// The hole that these of the open edges go round.
    pub(crate) fn of(level: &Level, edges: &[OpenEdge], edges_of: Vec<u32>) -> Hole {
        let mut bounds = EMPTY;
        let mut was = BTreeSet::new();
        let mut far = 0.0;
        for e in edges_of.iter().map(|i| &edges[*i as usize]) {
            e.ends.iter().for_each(|p| grow(&mut bounds, *p));
            far += e.length();
            match e.across {
                Across::Cut(side) => was.insert(Was::Cut(side)),
                Across::Left { face, .. } => {
                    was.insert(match level.structure.faces[face as usize].part {
                        Part::Object(n) => Was::Object(n),
                        Part::Room(n) => Was::Room(n),
                    })
                }
                Across::Open => false,
            };
        }
        Hole {
            edges: edges_of,
            bounds,
            length: far,
            was: was.into_iter().collect(),
        }
    }
}

/// An open edge as a stretch to close.
fn gap(level: &Level, taken: &Taken, e: &OpenEdge) -> Gap {
    let name = |material: u16| {
        level.structure.materials[usize::from(material)]
            .name
            .clone()
    };
    // The face the level had there says how what closes it should lie.
    let beyond = match e.across {
        Across::Left { face, matter } if matter != Matter::Ground => {
            let f = &level.structure.faces[face as usize];
            let normal = normalize(f.corners.iter().fold([0.0; 3], |n, c| add(n, c.normal)));
            let middle = scale(
                f.corners.iter().fold([0.0; 3], |p, c| add(p, c.position)),
                1.0 / 3.0,
            );
            // From that face out over the edge.
            let way = normalize(sub(e.ends[1], e.ends[0]));
            let out = sub(e.ends[0], middle);
            let out = sub(out, scale(way, dot(out, way)));
            Some((
                Want {
                    facing: normalize(out),
                    normal,
                    strict: false,
                },
                Had {
                    material: name(f.material),
                    piece: None,
                },
            ))
        }
        _ => None,
    };
    let (want, had) = beyond.unzip();
    Gap {
        ends: e.ends,
        uv: e.uv,
        normal: e.normal,
        facing: e.facing,
        material: name(taken.faces[e.face as usize].face.material),
        want,
        had,
    }
}

/// The pieces that close `gaps` and leave nothing open.
fn patches(
    level: &Level,
    taken: &Taken,
    mut gaps: Vec<Gap>,
    library: &Library,
) -> Result<Vec<Patch>, Unclosed> {
    let mut out: Vec<Patch> = Vec::new();
    let ask = Ask {
        roles: Vec::new(),
        whole: true,
    };
    while !gaps.is_empty() {
        if out.len() == PIECES {
            return Err(Unclosed::LeavesMoreOpen);
        }
        let had: f32 = gaps.iter().map(Gap::length).sum();
        let longest = runs(&gaps)
            .into_iter()
            .map(|run| (run.iter().map(|i| gaps[*i].length()).sum::<f32>(), run))
            .reduce(|a, b| if b.0 > a.0 { b } else { a });
        let Some((_, run)) = longest else { break };
        let found = fits(&target(&gaps, &run), library, &ask);
        if found.ranked.is_empty() {
            let why = found
                .nearest
                .map_or_else(String::new, |(_, why)| why.to_string());
            return Err(Unclosed::NothingFits(why));
        }
        // The one that leaves the least open; the better fit of two.
        let best = found
            .ranked
            .iter()
            .filter(|f| f.grade <= Grade::Close)
            .filter_map(|f| Some((library.get(&f.piece)?, f.at)))
            .filter(|(piece, at)| within(piece, at, &taken.bounds))
            .take(TRIED)
            .map(|(piece, at)| {
                let left = after(&gaps, piece, &at);
                (left.iter().map(Gap::length).sum::<f32>(), left, piece, at)
            })
            .reduce(|a, b| if b.0 < a.0 - 1e-3 { b } else { a });
        let Some((_, left, piece, at)) = best.filter(|b| b.0 <= GAINS * had) else {
            return Err(Unclosed::LeavesMoreOpen);
        };
        out.push(patch(level, piece, at));
        gaps = left;
    }
    Ok(out)
}

/// The gaps as edges of one material that turn no corner, in order.
fn runs(gaps: &[Gap]) -> Vec<Vec<usize>> {
    let mut weld = Weld::new(WELD);
    let ends: Vec<[usize; 2]> = gaps.iter().map(|g| g.ends.map(|p| weld.at(p))).collect();
    let mut from: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, [a, _]) in ends.iter().enumerate() {
        from.entry(*a).or_default().push(i);
    }
    let way = |i: usize| normalize(sub(gaps[i].ends[1], gaps[i].ends[0]));
    let mut next: Vec<Option<usize>> = vec![None; gaps.len()];
    let mut follows = vec![false; gaps.len()];
    for i in 0..gaps.len() {
        // Two that go on from one point leave it unsaid which is meant.
        if let Some([n]) = from.get(&ends[i][1]).map(Vec::as_slice)
            && *n != i
            && !follows[*n]
            && gaps[*n].material == gaps[i].material
            && dot(way(i), way(*n)) >= CORNER
        {
            next[i] = Some(*n);
            follows[*n] = true;
        }
    }
    let mut used = vec![false; gaps.len()];
    let mut out = Vec::new();
    // Those nothing leads to first; what is left goes round without a
    // corner.
    let first = (0..gaps.len()).filter(|i| !follows[*i]);
    for start in first.chain(0..gaps.len()) {
        let mut run = Vec::new();
        let mut at = Some(start);
        while let Some(i) = at.filter(|i| !used[*i]) {
            used[i] = true;
            run.push(i);
            at = next[i];
        }
        if !run.is_empty() {
            out.push(run);
        }
    }
    out
}

fn target(gaps: &[Gap], run: &[usize]) -> Target {
    let all = || run.iter().map(move |i| &gaps[*i]);
    let mean = |of: fn(&Gap) -> Vec3| {
        normalize(all().fold([0.0; 3], |sum, g| add(sum, scale(of(g), g.length()))))
    };
    let first = &gaps[run[0]];
    let mut points = vec![first.ends[0]];
    points.extend(all().map(|g| g.ends[1]));
    Target {
        points,
        uvs: all().map(|g| g.uv).collect(),
        facing: mean(|g| g.facing),
        normal: mean(|g| g.normal),
        material: Some(first.material.clone()),
        door: false,
        want: first.want.clone(),
        had: first.had.clone(),
    }
}

/// Whether a piece placed `at` stays with the structure.
fn within(piece: &Piece, at: &Transform, bounds: &[Vec3; 2]) -> bool {
    piece.faces.iter().flat_map(|f| &f.corners).all(|c| {
        let p = at.point(c.position);
        (0..3).all(|k| p[k] >= bounds[0][k] - OUT && p[k] <= bounds[1][k] + OUT)
    })
}

/// What is open once `piece` stands `at`: what it does not close, and what
/// it leaves open itself, but for edges that were open in the level.
fn after(gaps: &[Gap], piece: &Piece, at: &Transform) -> Vec<Gap> {
    let own: Vec<Gap> = (0..piece.edges.len())
        .filter(|i| piece.edges[*i].beyond.is_some())
        .filter_map(|i| Target::of(piece, i, at))
        .flat_map(|t| {
            let material = t.material.clone().unwrap_or_default();
            let gaps: Vec<Gap> = t
                .points
                .windows(2)
                .zip(&t.uvs)
                .map(|(p, uv)| Gap {
                    ends: [p[0], p[1]],
                    uv: *uv,
                    normal: t.normal,
                    facing: t.facing,
                    material: material.clone(),
                    want: t.want.clone(),
                    had: t.had.clone(),
                })
                .collect();
            gaps
        })
        .collect();
    let mut out = without(gaps, &own);
    out.extend(without(&own, gaps));
    out
}

/// What of `a` no stretch of `b` runs along.
fn without(a: &[Gap], b: &[Gap]) -> Vec<Gap> {
    a.iter()
        .flat_map(|g| {
            let covered = b
                .iter()
                .filter_map(|o| shared(g.ends, o.ends, NEAR))
                .collect();
            free(g.length(), covered, JOINT)
                .into_iter()
                .map(|span| g.part(span))
        })
        .collect()
}

fn patch(level: &Level, piece: &Piece, at: Transform) -> Patch {
    let faces = piece.faces.iter().map(|f| {
        let whole = &level.structure.faces[f.source as usize];
        let mut corners = f.corners.map(|c| building_kit::Corner {
            position: at.point(c.position),
            normal: at.vector(c.normal),
            uv: c.uv,
        });
        if at.mirror {
            // A mirror turns the corners' order round.
            corners.swap(1, 2);
        }
        PatchFace {
            face: Face { corners, ..*whole },
            from: f.source,
        }
    });
    Patch {
        piece: Some((piece.id.clone(), at)),
        faces: faces.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{GROUND, STONE, Sketch, recipe};
    use crate::foot::foot;
    use crate::matter::Words;
    use crate::recipe::Volume;
    use crate::rim::rim;
    use crate::take::take;
    use building_kit::{Material, Opening, Settings, Style};

    /// Another stone, which `Sketch` has not.
    const TILE: u16 = 3;

    fn finished(mut s: Sketch, openings: Vec<Opening>, cut: Vec<Volume>) -> (Level, Closed) {
        s.part = Part::Room(0);
        let mut level = s.level();
        level
            .structure
            .materials
            .push(Material::new(r"shaders\human\plain_tile", false));
        level.structure.openings = openings;
        let style = Style::new("invented", "Invented", &["invented"], &[]);
        let library = Library::read(
            &style,
            std::slice::from_ref(&level.structure),
            &Settings::default(),
        );
        let (recipe, words) = (recipe(cut), Words::default());
        let taken = take(&level, &recipe, &words);
        let edges = rim(&level, &taken, &words);
        let foot = foot(&level, &recipe, &taken, &edges, &words);
        let closed = close(&level, &taken, &edges, &foot, &library.unwrap());
        (level, closed)
    }

    fn half() -> Vec<Volume> {
        vec![Volume::Prism {
            prism: vec![[-1.0, -1.0], [4.0, -1.0], [4.0, 5.0], [-1.0, 5.0]],
            from: 2.0,
            to: 9.0,
        }]
    }

    /// Off the ground, so no edge of it is the ground's.
    fn block(s: &mut Sketch, x: [f32; 2], ends: u16) {
        let ([a, b], y, z) = (x, [0.0, 4.0], [5.0, 8.0]);
        let at = |x: f32, i: usize, j: usize| [x, y[i], z[j]];
        s.quad([at(a, 0, 0), at(b, 0, 0), at(b, 0, 1), at(a, 0, 1)], STONE);
        s.quad([at(b, 1, 0), at(a, 1, 0), at(a, 1, 1), at(b, 1, 1)], STONE);
        s.quad([at(a, 0, 1), at(b, 0, 1), at(b, 1, 1), at(a, 1, 1)], STONE);
        s.quad([at(a, 1, 0), at(b, 1, 0), at(b, 0, 0), at(a, 0, 0)], STONE);
        s.quad([at(a, 1, 0), at(a, 0, 0), at(a, 0, 1), at(a, 1, 1)], ends);
        s.quad([at(b, 0, 0), at(b, 1, 0), at(b, 1, 1), at(b, 0, 1)], ends);
    }

    #[test]
    fn a_hole_is_closed_with_the_levels_own_piece() {
        let mut s = Sketch::new();
        block(&mut s, [0.0, 8.0], STONE);
        // Another block, whose ends are pieces of their own.
        block(&mut s, [20.0, 24.0], TILE);
        let (level, out) = finished(s, Vec::new(), half());
        assert!(out.left.is_empty(), "{:?}", out.left);
        let [(hole, patches)] = out.closed.as_slice() else {
            panic!("{:?}", out.closed)
        };
        assert!((hole.length - 14.0).abs() < 0.01, "{}", hole.length);
        assert!(matches!(hole.was[..], [Was::Cut(_)]));
        assert_eq!(patches.len(), 1);
        assert_eq!(patches[0].faces.len(), 2);
        for f in &patches[0].faces {
            assert_eq!(f.face.material, TILE);
            assert_eq!(level.structure.faces[f.from as usize].material, TILE);
            for c in &f.face.corners {
                assert!((c.position[0] - 4.0).abs() < 0.01, "{c:?}");
                assert!(c.normal[0] > 0.99, "it shows its outside: {c:?}");
            }
        }
    }

    #[test]
    fn a_hole_nothing_fits_is_listed_with_what_was_there() {
        let mut s = Sketch::new();
        block(&mut s, [0.0, 8.0], STONE);
        let (_, out) = finished(s, Vec::new(), half());
        assert!(out.closed.is_empty());
        let [(hole, why)] = out.left.as_slice() else {
            panic!("{:?}", out.left)
        };
        assert!((hole.length - 14.0).abs() < 0.01);
        assert!(!why.to_string().is_empty());

        // A room's wall that an object left behind went on from.
        let mut s = Sketch::new();
        s.quad(
            [
                [0.0, 0.0, 5.0],
                [4.0, 0.0, 5.0],
                [4.0, 0.0, 8.0],
                [0.0, 0.0, 8.0],
            ],
            STONE,
        );
        s.part = Part::Object(7);
        s.quad(
            [
                [4.0, 0.0, 5.0],
                [9.0, 0.0, 5.0],
                [9.0, 0.0, 8.0],
                [4.0, 0.0, 8.0],
            ],
            STONE,
        );
        let (_, out) = finished(s, Vec::new(), half());
        let was: Vec<Was> = out.left.iter().flat_map(|(h, _)| h.was.clone()).collect();
        let closed: Vec<Was> = out.closed.iter().flat_map(|(h, _)| h.was.clone()).collect();
        assert_eq!([was, closed].concat(), [Was::Object(7)]);
        assert!(
            (out.open - 11.0).abs() < 0.01,
            "the rest was open: {}",
            out.open
        );
    }

    #[test]
    fn a_doorway_out_stays_open() {
        let mut s = Sketch::new();
        let floor = |x: f32| {
            [
                [x, 0.0, 5.0],
                [x + 4.0, 0.0, 5.0],
                [x + 4.0, 4.0, 5.0],
                [x, 4.0, 5.0],
            ]
        };
        s.quad(floor(0.0), STONE);
        s.part = Part::Room(1);
        s.quad(floor(4.0), STONE);
        let door = Opening {
            points: vec![
                [4.0, 0.0, 5.0],
                [4.0, 4.0, 5.0],
                [4.0, 4.0, 8.0],
                [4.0, 0.0, 8.0],
            ],
        };
        let (_, out) = finished(s, vec![door], vec![Volume::Rooms { rooms: vec![0] }]);
        assert_eq!(out.doors, [0]);
        assert!(out.left.is_empty() && out.closed.is_empty(), "{out:?}");
    }

    #[test]
    fn a_rock_open_underneath_has_no_hole() {
        let mut s = Sketch::new();
        // What the library is made of.
        block(&mut s, [20.0, 24.0], STONE);
        s.part = Part::Object(4);
        let ([a, b], [low, high]) = ([[0.0, 0.0], [2.0, 2.0]], [5.0, 6.0]);
        let corners = [[a[0], a[1]], [b[0], a[1]], [b[0], b[1]], [a[0], b[1]]];
        let at = |i: usize, z: f32| [corners[i % 4][0], corners[i % 4][1], z];
        for i in 0..4 {
            s.quad(
                [at(i, low), at(i + 1, low), at(i + 1, high), at(i, high)],
                GROUND,
            );
        }
        s.quad([at(0, high), at(1, high), at(2, high), at(3, high)], GROUND);
        let level = s.level();
        let library = Library::read(
            &Style::new("invented", "Invented", &["invented"], &[]),
            std::slice::from_ref(&level.structure),
            &Settings::default(),
        );
        let words = Words::default();
        let mut recipe = recipe(Vec::new());
        recipe.placements = Some(vec![4]);
        let taken = take(&level, &recipe, &words);
        let edges = rim(&level, &taken, &words);
        let foot = foot(&level, &recipe, &taken, &edges, &words);
        let out = close(&level, &taken, &edges, &foot, &library.unwrap());
        assert!(out.closed.is_empty() && out.left.is_empty(), "{out:?}");
        assert!((out.open - 8.0).abs() < 0.01, "{}", out.open);
    }

    #[test]
    fn edges_run_on_until_a_corner() {
        let gap = |a: Vec3, b: Vec3| Gap {
            ends: [a, b],
            uv: [[0.0; 2]; 2],
            normal: [0.0, 0.0, 1.0],
            facing: [0.0, -1.0, 0.0],
            material: "stone".into(),
            want: None,
            had: None,
        };
        let (a, b, c, d) = ([0.0; 3], [2.0, 0.0, 0.0], [4.0, 0.2, 0.0], [4.0, 3.0, 0.0]);
        let gaps = [gap(b, c), gap(c, d), gap(a, b)];
        assert_eq!(runs(&gaps), [vec![1], vec![2, 0]]);
        assert_eq!(target(&gaps, &[2, 0]).points, [a, b, c]);
    }
}
