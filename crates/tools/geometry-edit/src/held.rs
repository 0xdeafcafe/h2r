//! How much of a saved patch is the disc's own geometry, given literally
//! (docs/tools/mesh-edit/modeling-targets.md, "The disc's shape in a save").
//!
//! A patch copies most of the edited map from the disc's by reference, and
//! gives the rest itself. [`held`] takes the ranges of the edited map it
//! gives (`content::patch::Patch::literals`) and reads what lies there:
//! corners, planes and faces of render sections, collision BSPs, portals and
//! pathfinding. Each that the disc's map has too is counted, wherever the
//! disc has it: a corner by its place, a plane by its equation, a face by its
//! corners.
//!
//! The disc's side is the same tags as the disc has them, and the tags the
//! caller names: the ones the edits read. A shape that came from a tag nobody
//! named is not found. Visibility code (MOPP) and the BSPs' trees are not
//! counted.
//!
//! What is counted and is in the disc's map byte for byte is in
//! [`Held::known`], with where: a patch can copy it instead
//! (`content::patch::Bps::copying`). What only a file the map shares has, or
//! what was packed again in another box, is not.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Cursor;
use std::ops::Range;

use map::{FourCC, Map, RawPointer, ResourceFile, Tag, TagId};
use tags::bytes::u32_at;
use tags::collision::{BSP_STRIDES, Bsp, COLL};
use tags::geometry::{GeometryBlockInfo, RawSource, ResourceKind, Section, SectionLayout, VertexKind};
use tags::model::{MODEL_SECTION, RenderModelGeometry};
use tags::records::ModeGeometryHeader;
use tags::structure::{STRUCTURE_SECTION, StructureRender};
use tags::wire::BinaryRecord;

use crate::coll_target::CollSource;
use crate::level_collision::{BlockAt, COLLISION_FIELD};
use crate::level_rebuild;
use crate::session::{Error, MODEL_BLOCK_INFO, MODEL_SECTION_RECORD};

type Vec3 = [f32; 3];
type Bytes<'a> = Map<Cursor<&'a [u8]>>;

const MODE: FourCC = FourCC(*b"mode");
const SBSP: FourCC = FourCC(*b"sbsp");
/// The collision blocks with geometry in them, by their place in a BSP.
const PLANES: usize = 1;
const SURFACES: usize = 5;
const EDGES: usize = 6;
const VERTICES: usize = 7;
/// Pathfinding's corners among [`level_rebuild::PathSource::blocks`].
const PATH_VERTICES: usize = 4;

/// Bytes of the disc's geometry a patch may give before it is taken to hold
/// it: some ten corners, more than match by chance.
pub const LIMIT: u64 = 128;
/// How far two corners lie apart, in world units, and still are one.
const NEAR: f32 = 1e-4;

/// Some corners, planes or faces, and the bytes the patch gives of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub count: usize,
    pub bytes: u64,
}

/// Bytes of the edited map that the disc's map has too.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    /// Where they are in the edited map.
    pub at: Range<u64>,
    /// Where they start in the disc's.
    pub from: u64,
}

/// What a patch holds of the disc's geometry.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Held {
    pub vertices: Tally,
    pub planes: Tally,
    /// Bytes of a section's index list, or of a BSP's surfaces and edges.
    pub faces: Tally,
    /// Bytes of geometry the patch gives in all, the disc's or not.
    pub given: u64,
    /// Where the disc's map has what was counted, of what it has byte for
    /// byte: rows and corners by where they are in the edited map.
    pub known: Vec<Known>,
}

impl Held {
    /// Bytes of the disc's geometry.
    pub fn bytes(&self) -> u64 {
        self.vertices.bytes + self.planes.bytes + self.faces.bytes
    }

    /// Whether it is over [`LIMIT`]: what holds the patch is built from the
    /// disc.
    pub fn is_the_discs(&self) -> bool {
        self.bytes() > LIMIT
    }
}

impl fmt::Display for Held {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Held { vertices: v, planes: p, faces: s, given, .. } = self;
        write!(
            f,
            "{} of its {given} bytes of geometry are the disc's own: {} corners ({} bytes), {} planes ({}), {} faces ({})",
            self.bytes(),
            v.count,
            v.bytes,
            p.count,
            p.bytes,
            s.count,
            s.bytes
        )
    }
}

/// The ranges a patch gives, in order and apart.
struct Literal(Vec<Range<u64>>);

impl Literal {
    fn new(ranges: impl IntoIterator<Item = Range<u64>>) -> Self {
        let mut all: Vec<_> = ranges.into_iter().filter(|r| r.start < r.end).collect();
        all.sort_unstable_by_key(|r| r.start);
        let mut out: Vec<Range<u64>> = Vec::new();
        for r in all {
            match out.last_mut() {
                Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
                _ => out.push(r),
            }
        }
        Self(out)
    }

    /// How many bytes of `r` the patch gives.
    fn within(&self, r: &Range<u64>) -> u64 {
        let first = self.0.partition_point(|l| l.end <= r.start);
        self.0[first..]
            .iter()
            .take_while(|l| l.start < r.end)
            .map(|l| l.end.min(r.end) - l.start.max(r.start))
            .sum()
    }

    fn hits(&self, r: &Range<u64>) -> bool {
        self.within(r) > 0
    }

    /// The bytes given of `ranges`, one that is in two of them once.
    fn of(&self, ranges: Vec<Range<u64>>) -> u64 {
        Literal::new(ranges).0.iter().map(|r| self.within(r)).sum()
    }
}

/// Raw data of a map in memory, and of the files it shares.
struct Raw<'a> {
    map: &'a [u8],
    away: &'a mut dyn RawSource,
}

impl RawSource for Raw<'_> {
    fn read_raw(&mut self, p: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if p.file != ResourceFile::Local {
            return self.away.read_raw(p, size);
        }
        let at = p.offset as usize;
        self.map
            .get(at..at.saturating_add(size as usize))
            .map(<[u8]>::to_vec)
            .ok_or(tags::Error::Invalid("raw data past the map's end"))
    }
}

/// A section, a BSP or a polygon: its geometry, and where in the map's file
/// each piece of it lies.
#[derive(Default)]
struct Piece {
    /// In the map itself, not in a file it shares.
    here: bool,
    /// How far apart two values next to each other are, where they are packed
    /// in a box.
    step: f32,
    points: Vec<(Vec3, Range<u64>)>,
    planes: Vec<([f32; 4], Range<u64>)>,
    /// The corners of each, and the row or indices that say it.
    faces: Vec<(Vec<usize>, Range<u64>)>,
    /// Edge rows by their ends.
    sides: Vec<([usize; 2], Range<u64>)>,
}

impl Piece {
    fn ranges(&self) -> impl Iterator<Item = &Range<u64>> {
        let points = self.points.iter().map(|p| &p.1);
        points
            .chain(self.planes.iter().map(|p| &p.1))
            .chain(self.faces.iter().map(|f| &f.1))
            .chain(self.sides.iter().map(|s| &s.1))
    }

    /// Corners in rows of 12 bytes from `at` on.
    fn polygon(points: impl Iterator<Item = Vec3>, at: u64) -> Self {
        let points = points.zip(0u64..).map(|(p, i)| (p, row(at, i, 12, 12))).collect();
        Self { here: true, points, ..Self::default() }
    }

    fn section(s: &Section, info: &GeometryBlockInfo, layout: &SectionLayout, positions: &[Vec3], step: f32) -> Option<Self> {
        let block = info.block?;
        let start = u64::from(block.offset);
        let stream = s.position_stream()?;
        let size = if stream.kind == VertexKind::Position { 12 } else { 6 };
        let first = start + s.place(stream).start as u64;
        let points = positions
            .iter()
            .zip(0u64..)
            .map(|(&p, i)| (p, row(first, i, u64::from(stream.stride), size)))
            .collect();
        let indices = info
            .resources
            .iter()
            .find(|r| r.kind == ResourceKind::Block && Some(r.field_offset) == layout.indices)
            .and_then(|r| r.offset)
            .map(|o| start + 8 + u64::from(info.section_size) + u64::from(o));
        let mut faces = Vec::new();
        for part in s.parts.iter().filter(|_| indices.is_some()) {
            let from = indices.unwrap_or_default() + 2 * part.index_range().start as u64;
            // A strip's faces share their indices.
            let skip = if part.is_triangle_list() { 3 } else { 1 };
            for (three, i) in s.part_indices(part).windows(3).zip(0u64..).step_by(skip) {
                faces.push((three.iter().map(|&v| usize::from(v)).collect(), row(from, i, 2, 6)));
            }
        }
        Some(Self { here: block.file == ResourceFile::Local, step, points, faces, ..Self::default() })
    }

    /// `at` is where each of the eight blocks starts.
    fn bsp(bsp: &Bsp, at: [u64; 8]) -> Self {
        let rows = |k: usize, i: usize, size: u64| row(at[k], i as u64, BSP_STRIDES[k] as u64, size);
        Self {
            here: true,
            step: 0.0,
            points: bsp.vertices.iter().enumerate().map(|(i, v)| (v.point, rows(VERTICES, i, 12))).collect(),
            planes: bsp.planes.iter().enumerate().map(|(i, p)| (p.0, rows(PLANES, i, 16))).collect(),
            faces: (0..bsp.surfaces.len()).map(|i| (bsp.surface_ring(i), rows(SURFACES, i, 8))).collect(),
            sides: bsp
                .edges
                .iter()
                .enumerate()
                .map(|(i, e)| ([e.start_vertex, e.end_vertex].map(usize::from), rows(EDGES, i, 12)))
                .collect(),
        }
    }
}

fn row(at: u64, i: u64, stride: u64, size: u64) -> Range<u64> {
    let start = at + i * stride;
    start..start + size
}

/// Where a tag's block is in the file.
fn place(map: &Bytes<'_>, block: &BlockAt, stride: usize) -> Result<u64, Error> {
    if block.count == 0 {
        return Ok(0);
    }
    let space = block.space.or(map.metadata_space()).ok_or(map::Error::NoTagData)?;
    let len = u32::try_from(block.count as usize * stride).map_err(|_| map::Error::Limit)?;
    Ok(space.translate(block.address, len)?)
}

fn places(map: &Bytes<'_>, blocks: &[BlockAt; 8]) -> Result<[u64; 8], Error> {
    let mut out = [0; 8];
    for (k, block) in blocks.iter().enumerate() {
        out[k] = place(map, block, BSP_STRIDES[k])?;
    }
    Ok(out)
}

/// The geometry of a model, a structure or a collision model.
fn pieces(map: &mut Bytes<'_>, raw: &mut dyn RawSource, tag: &Tag) -> Result<Vec<Piece>, Error> {
    let mut out = Vec::new();
    if tag.group == COLL {
        let source = CollSource::read(map, tag.id)?;
        for (site, bsp) in source.sites.iter().zip(source.collision.bsps()) {
            out.push(Piece::bsp(bsp, places(map, &site.blocks)?));
        }
    } else if tag.group == MODE {
        let model = RenderModelGeometry::read(map, tag.id, raw)?;
        let step = model.compression.as_ref().map_or(0.0, |c| {
            let b = &c.position_bounds;
            [0, 2, 4].map(|i| b[i + 1] - b[i]).into_iter().fold(0.0, f32::max) / 65535.0
        });
        for s in &model.sections {
            out.extend(Piece::section(&s.geometry, &s.block, &MODEL_SECTION, &s.vertices.positions, step));
        }
    } else if tag.group == SBSP {
        let render = StructureRender::read(map, tag.id)?;
        let materials = Some(render.material_count as usize);
        let clusters = render.clusters.iter().map(|c| &c.geometry);
        for g in clusters.chain(render.instance_definitions.iter().map(|d| &d.geometry)) {
            if let Some(s) = g.load(raw, materials)? {
                let positions = s.vertices(None)?.positions;
                out.extend(Piece::section(&s, &g.block, &STRUCTURE_SECTION, &positions, 0.0));
            }
        }
        // One with no collision has no level to read.
        let root = map.read_tag_bytes(tag.id)?;
        if root.len() >= COLLISION_FIELD + 4 && u32_at(&root, COLLISION_FIELD) == 1 {
            let level = level_rebuild::read(map, tag.id)?;
            out.push(Piece::bsp(&level.level.level.bsp, places(map, &level.level.blocks)?));
            for p in &level.portals {
                out.push(Piece::polygon(p.points.iter().copied(), place(map, &p.vertices, 12)?));
            }
            if let Some((block, bytes)) = level.pathfinding.as_ref().and_then(|p| p.blocks.get(PATH_VERTICES)) {
                let points = bytes.chunks_exact(12).map(|b| [0, 4, 8].map(|o| f32::from_bits(u32_at(b, o))));
                out.push(Piece::polygon(points, place(map, block, 12)?));
            }
        }
    }
    Ok(out)
}

/// Whether the patch gives a byte of `tag`'s payload, or of one of a model's
/// sections in the map itself.
fn touched(map: &mut Bytes<'_>, tag: &Tag, literal: &Literal) -> Result<bool, Error> {
    let Some(at) = tag.location else { return Ok(false) };
    let payload = at.file_offset()?;
    if literal.hits(&(payload..payload + u64::from(at.size))) {
        return Ok(true);
    }
    if tag.group != MODE || (at.size as usize) < ModeGeometryHeader::SIZE {
        return Ok(false);
    }
    let sections = ModeGeometryHeader::decode(&map.read_file_range(payload, ModeGeometryHeader::SIZE as u64)?)?.sections;
    if sections.count == 0 {
        return Ok(false);
    }
    let len = sections.count as usize * MODEL_SECTION_RECORD;
    let from = at.space.translate(sections.address, u32::try_from(len).map_err(|_| map::Error::Limit)?)?;
    let records = map.read_file_range(from, len as u64)?;
    Ok(records.chunks_exact(MODEL_SECTION_RECORD).any(|r| {
        let block = RawPointer::decode(u32_at(r, MODEL_BLOCK_INFO)).filter(|p| p.file == ResourceFile::Local);
        let size = u64::from(u32_at(r, MODEL_BLOCK_INFO + 4));
        block.is_some_and(|p| literal.hits(&(u64::from(p.offset)..u64::from(p.offset) + size)))
    }))
}

/// The disc's geometry, to be looked up in.
struct Disc {
    near: f32,
    grid: HashMap<[i64; 3], Vec<u32>>,
    points: Vec<Vec3>,
    /// The corners of each face, in order of their numbers.
    faces: HashSet<Vec<u32>>,
    sides: HashSet<[u32; 2]>,
    /// By their distance.
    planes: Vec<[f32; 4]>,
}

impl Disc {
    fn new(pieces: &[Piece], near: f32) -> Self {
        let mut out = Self {
            near,
            grid: HashMap::new(),
            points: Vec::new(),
            faces: HashSet::new(),
            sides: HashSet::new(),
            planes: Vec::new(),
        };
        for piece in pieces {
            let ids: Vec<_> = piece.points.iter().map(|p| out.keep(p.0)).collect();
            for (ring, _) in &piece.faces {
                let Some(around) = named(ring, &ids) else { continue };
                for (i, &a) in around.iter().enumerate() {
                    out.sides.insert(pair(a, around[(i + 1) % around.len()]));
                }
                out.faces.extend(corners(around));
            }
            out.planes.extend(piece.planes.iter().map(|p| p.0).filter(|p| p.iter().all(|c| c.is_finite())));
        }
        out.planes.sort_unstable_by(|a, b| a[3].total_cmp(&b[3]));
        out
    }

    fn cell(&self, p: Vec3) -> [i64; 3] {
        p.map(|c| (f64::from(c) / (2.0 * f64::from(self.near))).floor() as i64)
    }

    fn find(&self, p: Vec3) -> Option<u32> {
        let [x, y, z] = self.cell(p);
        let close = |id: &&u32| (0..3).all(|k| (self.points[**id as usize][k] - p[k]).abs() <= self.near);
        (0..27)
            .filter_map(|n| self.grid.get(&[x + n % 3 - 1, y + n / 3 % 3 - 1, z + n / 9 - 1]))
            .find_map(|ids| ids.iter().find(close))
            .copied()
    }

    /// `p`'s number: the one of a corner in the same place, or its own.
    fn keep(&mut self, p: Vec3) -> Option<u32> {
        if !p.iter().all(|c| c.is_finite()) {
            return None;
        }
        if let Some(id) = self.find(p) {
            return Some(id);
        }
        let id = u32::try_from(self.points.len()).ok()?;
        self.points.push(p);
        self.grid.entry(self.cell(p)).or_default().push(id);
        Some(id)
    }

    /// Whether the disc has the plane, from either side.
    fn has_plane(&self, p: [f32; 4]) -> bool {
        [p, p.map(|c| -c)].into_iter().any(|p| {
            // A distance is as exact as a coordinate, further out less.
            let slack = NEAR.max(p[3].abs() * 1e-6);
            let first = self.planes.partition_point(|q| q[3] < p[3] - slack);
            self.planes[first..]
                .iter()
                .take_while(|q| q[3] <= p[3] + slack)
                .any(|q| (0..3).all(|k| (q[k] - p[k]).abs() <= NEAR))
        })
    }
}

/// The disc's numbers of a face's corners, when it has them all.
fn named(ring: &[usize], ids: &[Option<u32>]) -> Option<Vec<u32>> {
    ring.iter().map(|&v| ids.get(v).copied().flatten()).collect()
}

/// A face by its corners, whichever is first; none for one with no area.
fn corners(mut ring: Vec<u32>) -> Option<Vec<u32>> {
    ring.sort_unstable();
    ring.dedup();
    (ring.len() > 2).then_some(ring)
}

fn pair(a: u32, b: u32) -> [u32; 2] {
    [a.min(b), a.max(b)]
}

/// Where `base` has the bytes of `edited` in each of `ranges`: one of the
/// `rows` of its geometry, whichever kind of row that is.
fn known<'a>(base: &'a [u8], edited: &'a [u8], rows: impl Iterator<Item = &'a Range<u64>>, mut ranges: Vec<Range<u64>>) -> Vec<Known> {
    fn bytes<'a>(map: &'a [u8], r: &Range<u64>) -> Option<&'a [u8]> {
        map.get(usize::try_from(r.start).ok()?..usize::try_from(r.end).ok()?)
    }
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut places: HashMap<&[u8], u64> = HashMap::new();
    for r in rows {
        if let Some(b) = bytes(base, r) {
            places.entry(b).or_insert(r.start);
        }
    }
    ranges.sort_unstable_by_key(|r| (r.start, r.end));
    ranges.dedup();
    let place = |r: &Range<u64>| places.get(bytes(edited, r)?).copied();
    ranges.into_iter().filter_map(|at| Some(Known { from: place(&at)?, at })).collect()
}

/// How much of the disc's geometry a patch from `base` to `edited` gives
/// itself, `literal` being the ranges of `edited` it gives. `away` reads the
/// files the map shares. `also` are more tags of the disc's to look in: the
/// ones the edits read. An error is a tag the patch writes to that does not
/// read: nothing is known of such a patch.
pub fn held(
    base: &[u8],
    edited: &[u8],
    away: &mut dyn RawSource,
    literal: &[Range<u64>],
    also: &[TagId],
) -> Result<Held, Error> {
    let literal = Literal::new(literal.iter().cloned());
    let mut now = Map::from_reader(Cursor::new(edited))?;
    let tags: Vec<Tag> = now.tags().iter().filter(|t| [MODE, SBSP, COLL].contains(&t.group)).cloned().collect();
    let (mut from, mut given) = (also.to_vec(), Vec::new());
    for t in tags.iter().filter(|t| t.location.is_some()) {
        let written = touched(&mut now, t, &literal)?;
        // A structure's blocks can lie outside its payload, so each is read;
        // one that nothing is written to need not.
        if !written && t.group != SBSP {
            continue;
        }
        let read = match pieces(&mut now, &mut Raw { map: edited, away: &mut *away }, t) {
            Err(e) if written => return Err(e),
            read => read.unwrap_or_default(),
        };
        let before = given.len();
        given.extend(read.into_iter().filter(|p| p.here && p.ranges().any(|r| literal.hits(r))));
        if given.len() > before {
            from.push(t.id);
        }
    }
    if given.is_empty() {
        return Ok(Held::default());
    }

    let mut was = Map::from_reader(Cursor::new(base))?;
    let mut had = Vec::new();
    for t in was.tags().to_vec().iter().filter(|t| t.location.is_some() && from.contains(&t.id)) {
        had.extend(pieces(&mut was, &mut Raw { map: base, away: &mut *away }, t)?);
    }
    // Each is up to half a step from what it was packed from.
    let step = |of: &[Piece]| of.iter().map(|p| p.step).fold(0.0, f32::max);
    let disc = Disc::new(&had, NEAR.max(step(&had) + step(&given)));

    let mut out = Held { given: literal.of(given.iter().flat_map(Piece::ranges).cloned().collect()), ..Held::default() };
    let (mut vertices, mut planes, mut faces, mut sides) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for piece in &given {
        let ids: Vec<_> = piece.points.iter().map(|p| disc.find(p.0)).collect();
        vertices.extend(piece.points.iter().zip(&ids).filter(|(p, id)| id.is_some() && literal.hits(&p.1)).map(|(p, _)| p.1.clone()));
        planes.extend(piece.planes.iter().filter(|p| literal.hits(&p.1) && disc.has_plane(p.0)).map(|p| p.1.clone()));
        let is_face = |ring: &[usize]| named(ring, &ids).and_then(corners).is_some_and(|c| disc.faces.contains(&c));
        faces.extend(piece.faces.iter().filter(|f| literal.hits(&f.1) && is_face(&f.0)).map(|f| f.1.clone()));
        let is_side = |ends: &[usize; 2]| named(ends, &ids).is_some_and(|c| disc.sides.contains(&pair(c[0], c[1])));
        sides.extend(piece.sides.iter().filter(|s| literal.hits(&s.1) && is_side(&s.0)).map(|s| s.1.clone()));
    }
    let counted = [&vertices, &planes, &faces, &sides].into_iter().flatten().cloned().collect();
    out.known = known(base, edited, had.iter().filter(|p| p.here).flat_map(Piece::ranges), counted);
    out.vertices = Tally { count: vertices.len(), bytes: literal.of(vertices) };
    out.planes = Tally { count: planes.len(), bytes: literal.of(planes) };
    out.faces = Tally { count: faces.len(), bytes: literal.of([faces, sides].concat()) };
    Ok(out)
}

#[cfg(test)]
#[path = "held_tests.rs"]
mod tests;
