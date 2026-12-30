//! The pieces of a building where they stand, and the edges nothing closes.
//!
//! An edge of a piece is one of its joins: all it shared with one neighbour
//! in the level. It is closed where the edge of another piece runs back
//! along it, within what trim covers (`building_kit::LIMITS`), and where it
//! meets the ground. What is left is open.

use std::fmt;

use building_kit::fit::{LIMITS, Target, moved};
use building_kit::geom::{EMPTY, Transform, Vec3, add, dot, grow, length, normalize, scale, sub};
use building_kit::modules::{Across, Join, Module, Segment};
use building_kit::{Library, ModuleId};

use crate::doc::{Building, Placed};
use crate::{Error, Result};

/// A place this near to another edge is closed by it.
const NEAR: f32 = LIMITS[2].worst;
/// An edge is looked at this often.
const STEP: f32 = 0.25;
/// Less of an edge than this is a crack, and is let be.
const CRACK: f32 = 0.3;
/// The ground closes an edge no higher than this.
const GROUND: f32 = 0.5;

/// One edge of a building: a piece, and which of its joins.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EdgeKey {
    pub piece: u32,
    pub join: usize,
}

/// Written as `12.3`: piece 12, its join 3.
impl fmt::Display for EdgeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.piece, self.join)
    }
}

impl std::str::FromStr for EdgeKey {
    type Err = Error;

    fn from_str(text: &str) -> Result<EdgeKey> {
        let (piece, join) = text.split_once('.').ok_or(Error::NoEdge)?;
        let piece = piece.parse().map_err(|_| Error::NoEdge)?;
        let join = join.parse().map_err(|_| Error::NoEdge)?;
        Ok(EdgeKey { piece, join })
    }
}

/// The way out over an edge. +y is north.
#[derive(Copy, Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    North,
    East,
    South,
    West,
    Roof,
    Foot,
}

impl Side {
    pub fn name(self) -> &'static str {
        match self {
            Side::North => "north",
            Side::East => "east",
            Side::South => "south",
            Side::West => "west",
            Side::Roof => "roof",
            Side::Foot => "foot",
        }
    }

    fn of(way: Vec3) -> Side {
        let level = way[0].abs().max(way[1].abs());
        if way[2].abs() > level {
            return if way[2] > 0.0 { Side::Roof } else { Side::Foot };
        }
        if way[0].abs() > way[1].abs() {
            return if way[0] > 0.0 { Side::East } else { Side::West };
        }
        if way[1] > 0.0 { Side::North } else { Side::South }
    }
}

/// An edge nothing closes.
#[derive(Clone, Debug, PartialEq)]
pub struct OpenEdge {
    pub key: EdgeKey,
    pub room: Option<u32>,
    pub side: Side,
    /// As the tree lists it: `great_hall, east`, and `east 2` for the
    /// second there.
    pub name: String,
    /// What is open of it, where it stands.
    pub segments: Vec<Segment>,
    pub length: f32,
    pub middle: Vec3,
}

impl OpenEdge {
    /// Its corners, each once: where the line has its dots.
    pub fn corners(&self) -> Vec<Vec3> {
        let mut out: Vec<Vec3> = Vec::new();
        for p in self.segments.iter().flat_map(|s| s.ends) {
            if out.iter().all(|o| length(sub(*o, p)) > 0.02) {
                out.push(p);
            }
        }
        out
    }
}

struct Edge {
    segments: Vec<Segment>,
    /// Places along it nothing closes: which segment, where, and its share
    /// of the segment's length.
    open: Vec<(usize, Vec3, f32)>,
    /// All of those places, closed or not.
    places: Vec<(usize, Vec3, f32)>,
    bounds: [Vec3; 2],
}

/// A place along a piece's edge, and which pieces close it.
pub(crate) struct Held {
    /// Into [`Stood::stands`], as `by` is.
    pub of: usize,
    pub length: f32,
    /// What would go on there stands on top, as over a wall.
    pub is_top: bool,
    /// None: it is open.
    pub by: Vec<usize>,
}

/// One piece where it stands.
pub struct Stand {
    pub id: u32,
    pub room: Option<u32>,
    pub at: Transform,
    /// Into [`Library::modules`].
    pub module: usize,
    pub bounds: [Vec3; 2],
    /// Each counter-clockwise from the side it shows.
    pub faces: Vec<[Vec3; 3]>,
    edges: Vec<Edge>,
}

/// Whether two boxes come within `gap` of each other.
pub(crate) fn is_near(a: &[Vec3; 2], b: &[Vec3; 2], gap: f32) -> bool {
    (0..3).all(|k| a[0][k] <= b[1][k] + gap && b[0][k] <= a[1][k] + gap)
}

fn around(points: impl Iterator<Item = Vec3>) -> [Vec3; 2] {
    let mut out = EMPTY;
    points.for_each(|p| grow(&mut out, p));
    out
}

/// A module's faces, where it stands.
pub(crate) fn faces(module: &Module, at: &Transform) -> Vec<[Vec3; 3]> {
    let own = module.faces.iter().map(|f| f.corners.map(|c| at.point(c.position)));
    own.map(|[a, b, c]| if at.mirror { [a, c, b] } else { [a, b, c] })
        .collect()
}

/// Whether a segment runs back past a place of another, beside it.
fn closes(s: &Segment, p: Vec3, way: Vec3) -> bool {
    let d = sub(s.ends[1], s.ends[0]);
    let long2 = dot(d, d);
    if long2 <= 0.0 || dot(d, way) > -0.5 * long2.sqrt() {
        return false;
    }
    let t = (dot(sub(p, s.ends[0]), d) / long2).clamp(0.0, 1.0);
    length(sub(p, add(s.ends[0], scale(d, t)))) <= NEAR
}

impl Edge {
    fn new(join: &Join, at: &Transform) -> Edge {
        let segments: Vec<Segment> = join.segments.iter().map(|s| moved(s, at)).collect();
        let mut open = Vec::new();
        for (i, s) in segments.iter().enumerate() {
            let [a, b] = s.ends;
            let d = sub(b, a);
            let count = ((length(d) / STEP).ceil() as usize).max(1);
            for k in 0..count {
                let place = add(a, scale(d, (k as f32 + 0.5) / count as f32));
                let is_ground = join.across == Across::Ground && place[2] <= GROUND;
                if join.across != Across::Open && !is_ground {
                    open.push((i, place, 1.0 / count as f32));
                }
            }
        }
        Edge {
            places: open.clone(),
            open,
            bounds: around(segments.iter().flat_map(|s| s.ends)),
            segments,
        }
    }

    fn close(&mut self, by: &[Segment]) {
        let own = &self.segments;
        self.open.retain(|(i, place, _)| {
            let [a, b] = own[*i].ends;
            let way = normalize(sub(b, a));
            !by.iter().any(|s| closes(s, *place, way))
        });
    }

    /// The segments that are open for half their length or more.
    fn left(&self) -> Vec<Segment> {
        let mut share = vec![0.0f32; self.segments.len()];
        self.open.iter().for_each(|(i, _, own)| share[*i] += own);
        let left = self.segments.iter().zip(share).filter(|(_, share)| *share >= 0.5);
        left.map(|(s, _)| *s).collect()
    }
}

impl Stand {
    fn new(library: &Library, module: usize, placed: &Placed) -> Stand {
        Stand {
            id: placed.id,
            room: placed.room,
            ..Stand::of(library, module, &placed.at)
        }
    }

    /// The piece by itself, in no building yet.
    fn of(library: &Library, module: usize, at: &Transform) -> Stand {
        let own = &library.modules[module];
        let faces = faces(own, at);
        Stand {
            id: 0,
            room: None,
            at: *at,
            module,
            bounds: around(faces.iter().flatten().copied()),
            faces,
            edges: own.joins.iter().map(|j| Edge::new(j, at)).collect(),
        }
    }

    fn close(&mut self, by: &Stand) {
        if !is_near(&self.bounds, &by.bounds, NEAR) {
            return;
        }
        for edge in self.edges.iter_mut().filter(|e| !e.open.is_empty()) {
            let reach = edge.bounds;
            for other in by.edges.iter().filter(|o| is_near(&reach, &o.bounds, NEAR)) {
                edge.close(&other.segments);
            }
        }
    }

    /// How much of its edges is open, and how much of them is closed, by
    /// length.
    pub fn open_and_closed(&self) -> [f32; 2] {
        let (mut open, mut whole) = (0.0, 0.0);
        for edge in &self.edges {
            let long = |i: usize| length(sub(edge.segments[i].ends[1], edge.segments[i].ends[0]));
            open += edge.open.iter().map(|(i, _, share)| long(*i) * share).sum::<f32>();
            whole += (0..edge.segments.len()).map(long).sum::<f32>();
        }
        [open, (whole - open).max(0.0)]
    }

    pub fn middle(&self) -> Vec3 {
        scale(add(self.bounds[0], self.bounds[1]), 0.5)
    }
}

/// Every piece of a building where it stands.
#[derive(Default)]
pub struct Stood {
    pub stands: Vec<Stand>,
}

/// A module's place in a library.
pub fn place_of(library: &Library, id: &ModuleId) -> Result<usize> {
    let found = library.module(id).and_then(|m| {
        library.modules.iter().position(|own| std::ptr::eq(own, m))
    });
    found.ok_or_else(|| Error::Missing(id.0.clone()))
}

impl Stood {
    pub fn new(building: &Building, library: &Library) -> Result<Stood> {
        let mut out = Stood::default();
        for placed in &building.pieces {
            out.add(library, placed)?;
        }
        Ok(out)
    }

    /// Stands one more piece there.
    pub fn add(&mut self, library: &Library, placed: &Placed) -> Result<()> {
        let mut new = Stand::new(library, place_of(library, &placed.module)?, placed);
        for old in &mut self.stands {
            old.close(&new);
            new.close(old);
        }
        self.stands.push(new);
        Ok(())
    }

    /// The share of its edges a piece would leave open there, from 0 to 1.
    pub(crate) fn would_leave(&self, library: &Library, module: usize, at: &Transform) -> f32 {
        let mut new = Stand::of(library, module, at);
        self.stands.iter().for_each(|s| new.close(s));
        let [open, closed] = new.open_and_closed();
        if open + closed > 0.0 { open / (open + closed) } else { 0.0 }
    }

    /// Every place along the edges, with what closes it.
    pub(crate) fn held(&self) -> Vec<Held> {
        let mut out = Vec::new();
        for (of, stand) in self.stands.iter().enumerate() {
            let near = |s: &Stand| is_near(&stand.bounds, &s.bounds, NEAR);
            let others = self.stands.iter().enumerate().filter(|(i, s)| *i != of && near(s));
            let others: Vec<(usize, &Stand)> = others.collect();
            for edge in &stand.edges {
                for (i, place, share) in &edge.places {
                    let [a, b] = edge.segments[*i].ends;
                    let way = normalize(sub(b, a));
                    let is_by = |s: &Stand| {
                        let near = s.edges.iter().filter(|e| is_near(&edge.bounds, &e.bounds, NEAR));
                        near.flat_map(|e| &e.segments).any(|s| closes(s, *place, way))
                    };
                    let by = others.iter().filter(|(_, s)| is_by(s)).map(|(i, _)| *i);
                    out.push(Held {
                        of,
                        length: length(sub(b, a)) * share,
                        is_top: Side::of(edge.segments[*i].facing()) == Side::Roof,
                        by: by.collect(),
                    });
                }
            }
        }
        out
    }

    pub fn stand(&self, id: u32) -> Option<&Stand> {
        self.stands.iter().find(|s| s.id == id)
    }

    /// The triangles of all of it.
    pub fn faces(&self) -> usize {
        self.stands.iter().map(|s| s.faces.len()).sum()
    }

    /// The open edges, by room as the building lists them, by side, and from
    /// the lowest up.
    pub fn open(&self, building: &Building) -> Vec<OpenEdge> {
        let mut out = Vec::new();
        for stand in &self.stands {
            for (join, edge) in stand.edges.iter().enumerate() {
                let segments = edge.left();
                let measured = Join::new(segments, Across::LeftOut);
                if measured.length < CRACK {
                    continue;
                }
                let way = measured.segments.iter().fold([0.0; 3], |sum, s| {
                    add(sum, scale(s.facing(), length(sub(s.ends[1], s.ends[0]))))
                });
                out.push(OpenEdge {
                    key: EdgeKey {
                        piece: stand.id,
                        join,
                    },
                    room: stand.room,
                    side: Side::of(way),
                    name: String::new(),
                    length: measured.length,
                    middle: measured.middle,
                    segments: measured.segments,
                });
            }
        }
        let place = |room: Option<u32>| {
            let found = building.rooms.iter().position(|r| Some(r.id) == room);
            found.unwrap_or(building.rooms.len())
        };
        out.sort_by(|a, b| {
            let by = |e: &OpenEdge| (place(e.room), e.side);
            by(a)
                .cmp(&by(b))
                .then(a.middle[2].total_cmp(&b.middle[2]))
                .then(a.key.cmp(&b.key))
        });
        let mut alike = (None, Side::North, 0);
        for edge in &mut out {
            let is_same = alike.2 > 0 && (alike.0, alike.1) == (edge.room, edge.side);
            alike = (edge.room, edge.side, if is_same { alike.2 + 1 } else { 1 });
            edge.name = format!("{}, {}", building.called(edge.room), edge.side.name());
            if alike.2 > 1 {
                edge.name += &format!(" {}", alike.2);
            }
        }
        out
    }

    /// What is open of an edge, to be closed.
    pub fn target(&self, library: &Library, key: EdgeKey) -> Result<Target> {
        let stand = self.stand(key.piece).ok_or(Error::NoEdge)?;
        let edge = stand.edges.get(key.join).ok_or(Error::NoEdge)?;
        let left = edge.left();
        if left.is_empty() {
            return Err(Error::NoEdge);
        }
        let module = &library.modules[stand.module];
        let whole = Target::of(module, key.join, &stand.at).ok_or(Error::NoEdge)?;
        let name = |s: &Segment| module.materials[usize::from(s.material)].name.clone();
        Ok(Target {
            materials: left.iter().map(name).collect(),
            join: Join::new(left, whole.join.across),
            ..whole
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{begun, had, library};

    #[test]
    fn a_piece_by_itself_is_open_where_its_neighbours_were() {
        let library = library();
        let building = begun(&library);
        let stood = Stood::new(&building, &library).unwrap();
        let open = stood.open(&building);
        assert!(!open.is_empty());
        assert!(open.iter().all(|e| e.name.starts_with("room_1, ")), "{open:?}");
        let mut names: Vec<&str> = open.iter().map(|e| e.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), open.len(), "two edges have one name");
        assert!(open.iter().all(|e| e.corners().len() >= 2));
    }

    #[test]
    fn its_own_neighbour_closes_an_edge() {
        let library = library();
        let mut building = begun(&library);
        let mut stood = Stood::new(&building, &library).unwrap();
        let first = stood.open(&building)[0].key;
        let target = stood.target(&library, first).unwrap();
        let (module, at) = had(&target);
        let id = building.number();
        let placed = Placed {
            id,
            module,
            at,
            room: building.pieces[0].room,
            grade: None,
            filled: false,
            twin: None,
        };
        stood.add(&library, &placed).unwrap();
        building.pieces.push(placed);
        assert!(stood.open(&building).iter().all(|e| e.key != first));
        assert_eq!(stood.target(&library, first), Err(Error::NoEdge));
        // Put there at once or one after the other is the same.
        let again = Stood::new(&building, &library).unwrap();
        assert_eq!(again.open(&building), stood.open(&building));
    }

    #[test]
    fn an_edge_reads_as_it_is_written() {
        let key = EdgeKey { piece: 12, join: 3 };
        assert_eq!(key.to_string().parse(), Ok(key));
        for text in ["", "12", "a.1", "1.b", "1.2.3"] {
            assert_eq!(text.parse::<EdgeKey>(), Err(Error::NoEdge), "{text}");
        }
    }

    #[test]
    fn a_way_out_has_one_side() {
        assert_eq!(Side::of([0.9, 0.1, 0.2]), Side::East);
        assert_eq!(Side::of([-0.9, 0.1, 0.2]), Side::West);
        assert_eq!(Side::of([0.1, 0.5, 0.2]), Side::North);
        assert_eq!(Side::of([0.1, -0.5, 0.2]), Side::South);
        assert_eq!(Side::of([0.1, -0.5, 0.8]), Side::Roof);
        assert_eq!(Side::of([0.1, -0.5, -0.8]), Side::Foot);
    }
}
