//! `0x00245aa0` on a wide BSP: the vertex, edge and face records the
//! volume search's lists make (docs/engine/sim-collision/collision-queries.md,
//! "Volume records").
//!
//! The lifted body reads the guest BSP's surface, edge and vertex blocks
//! by the listed ids, which a wide BSP does not have. This writes the
//! same records from the wide BSP's own arrays, in the lifted order (every
//! vertex `0x245400`, then every edge `0x245540`, then every surface
//! `0x245850`), with each float operation the lifted code's, operand for
//! operand, and an optional placement matrix (`esi` in the body, 0 for
//! the structure BSP).
//!
//! The block: `u16` counts at `+0` (vertices), `+2` (edges), `+4`
//! (faces), each capped at 256; vertex records at `+8` (`0x20` each),
//! edge records at `+0x2008` (`0x2c`), face records at `+0x4c08`
//! (`0x6c`). A record's id at `+8` is a 32-bit word, so a wide id fits.
//!
//! Named gaps, each logged once with nothing written: a height above 0
//! (the extra records `0x244ca0`, `0x244de0` and `0x245270` add, which no
//! caller asks for: the sphere contact passes 0), a face ring past the
//! body's eight points, an edge or vertex whose surface is none, an id
//! out of range, a projection row the image's table does not name, and an
//! operand off the float model.
use crate::glue::{Memory, sub_flags};
use runtime::{CpuAbi, GuestFault};
use sim_collision::bsp::volume::dominant_axis;
use sim_collision::bsp::{Bsp, NONE};
use sim_collision::layout;
use sim_collision::wide_level::WideEdges;
use sim_core::det::Fp;
use std::cmp::Ordering;

const VERTEX_COUNT: u32 = 0;
const EDGE_COUNT: u32 = 2;
const FACE_COUNT: u32 = 4;
const VERTICES: u32 = 8;
const VERTEX_SIZE: u32 = 0x20;
const EDGES: u32 = 0x2008;
const EDGE_SIZE: u32 = 0x2c;
const FACES: u32 = 0x4c08;
const FACE_SIZE: u32 = 0x6c;
/// `cmp count, 100h; jge`, signed 16-bit.
const CAP: i16 = 0x100;
/// The face body's point buffer: `0x1ddda0` writes the whole ring into
/// eight points of its frame.
const MAX_POINTS: usize = 8;
/// The edge test's thresholds: the planes' flips equal, then differing.
const SAME_FLIP: u32 = 0x0045_ddfc;
const OTHER_FLIP: u32 = 0x0045_dbdc;
/// Where the volume search's lists lie in its result.
const RESULT_SURFACES: u32 = 4;
const RESULT_EDGES: u32 = 0x408;
const RESULT_VERTICES: u32 = 0x80c;

/// `0x245aa0`'s arguments: the BSP is given apart, the lists as read.
pub(crate) struct Args {
    /// The placement matrix (`m0` scale, `m1..m9` the axes, `m10..m12`
    /// the translation), 0 for none.
    pub matrix: u32,
    /// Arg 2: the height the records grow by.
    pub height: u32,
    /// Arg 3: the float each record keeps (`+0x1c`, `+0x28`, `+0x20`).
    pub value: u32,
    /// Args 4 and 5: the words at `+0` and `+4` of every record.
    pub first: u32,
    pub second: u32,
    pub block: u32,
}

/// The volume search's three id lists, as its result holds them.
pub(crate) struct Lists<'a> {
    pub surfaces: &'a [u32],
    pub edges: &'a [u32],
    pub vertices: &'a [u32],
}

/// Reads the result's lists at `result` (counts at `+0`, `+0x404`,
/// `+0x808`).
pub(crate) fn read_lists(g: &impl Memory, result: u32) -> Result<[Vec<u32>; 3], GuestFault> {
    let list = |at: u32| -> Result<Vec<u32>, GuestFault> {
        let count = (g.u32(result.wrapping_add(at - 4))? as i32).clamp(0, 256) as u32;
        (0..count).map(|i| g.u32(result.wrapping_add(at + 4 * i))).collect()
    };
    Ok([list(RESULT_SURFACES)?, list(RESULT_EDGES)?, list(RESULT_VERTICES)?])
}

enum Gap {
    Height,
    Ring(u32),
    NoSurface(&'static str, u32),
    Id(&'static str, u32),
    Projection(usize),
    Float,
}

impl std::fmt::Debug for Gap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Height => f.write_str("Height"),
            Self::Ring(surface) => f.debug_tuple("Ring").field(surface).finish(),
            Self::NoSurface(kind, id) => f.debug_tuple("NoSurface").field(kind).field(id).finish(),
            Self::Id(kind, id) => f.debug_tuple("Id").field(kind).field(id).finish(),
            Self::Projection(row) => f.debug_tuple("Projection").field(row).finish(),
            Self::Float => f.write_str("Float"),
        }
    }
}

struct Record {
    count: u32,
    base: u32,
    size: u32,
    bytes: Vec<u8>,
}

fn put(bytes: &mut [u8], at: usize, word: u32) {
    bytes[at..at + 4].copy_from_slice(&word.to_le_bytes());
}

/// The words every record starts with: the two arguments, the surface
/// id and that surface's flags, breakable index and material.
fn header(size: u32, a: &Args, surface: u32, bsp: &Bsp) -> Result<Vec<u8>, Gap> {
    let s = bsp.surfaces.get(surface as usize).ok_or(Gap::Id("surface", surface))?;
    let mut b = vec![0; size as usize];
    put(&mut b, 0, a.first);
    put(&mut b, 4, a.second);
    put(&mut b, 8, surface);
    b[0xc] = s.flags;
    b[0xd] = s.breakable;
    b[0xe..0x10].copy_from_slice(&s.material.to_le_bytes());
    Ok(b)
}

struct Writer<'a> {
    bsp: &'a Bsp,
    topology: &'a WideEdges,
    fp: Fp,
    /// The matrix words, when there is one.
    m: Option<[u32; 13]>,
    one: u32,
    same_flip: u32,
    other_flip: u32,
    projection: [[i16; 3]; 6],
}

impl Writer<'_> {
    fn mul(&mut self, a: u32, b: u32) -> u32 {
        self.fp.mul(a, b)
    }

    fn add(&mut self, a: u32, b: u32) -> u32 {
        self.fp.add(a, b)
    }

    /// `((p0 + p1) + p2) + t`, each product `dst * src` as the body
    /// orders it.
    fn row(&mut self, p: [(u32, u32); 3], t: Option<u32>) -> u32 {
        let a = self.mul(p[0].0, p[0].1);
        let b = self.mul(p[1].0, p[1].1);
        let s = self.add(a, b);
        let c = self.mul(p[2].0, p[2].1);
        let s = self.add(s, c);
        match t {
            Some(t) => self.add(s, t),
            None => s,
        }
    }

    /// `ucomiss scale, [45DBC0h]; jnp`: scaled unless equal and ordered.
    fn scaled(&mut self, m: &[u32; 13], v: [u32; 3]) -> [u32; 3] {
        if self.fp.ucomiss(m[0], self.one) == Some(Ordering::Equal) {
            return v;
        }
        v.map(|c| self.fp.mul(m[0], c))
    }

    fn point(&self, vertex: u32) -> Result<[u32; 3], Gap> {
        self.topology
            .vertices
            .get(vertex as usize)
            .map(|v| v.point)
            .ok_or(Gap::Id("vertex", vertex))
    }

    /// `0x245400` and `0x244ca0`: the vertex, and the left surface of the
    /// edge it names.
    fn vertex(&mut self, a: &Args, id: u32) -> Result<Record, Gap> {
        let v = *self.topology.vertices.get(id as usize).ok_or(Gap::Id("vertex", id))?;
        let e = *self.topology.edges.get(v.edge as usize).ok_or(Gap::Id("edge", v.edge))?;
        if e.surface[0] == NONE {
            return Err(Gap::NoSurface("vertex", id));
        }
        let mut p = v.point;
        if let Some(m) = self.m {
            let [x, y, z] = self.scaled(&m, p);
            p = [
                self.row([(m[7], z), (m[4], y), (m[1], x)], Some(m[10])),
                self.row([(m[8], z), (m[5], y), (m[2], x)], Some(m[11])),
                self.row([(m[9], z), (m[6], y), (m[3], x)], Some(m[12])),
            ];
        }
        let mut b = header(VERTEX_SIZE, a, e.surface[0], self.bsp)?;
        for (k, w) in p.into_iter().enumerate() {
            put(&mut b, 0x10 + 4 * k, w);
        }
        put(&mut b, 0x1c, a.value);
        Ok(Record { count: VERTEX_COUNT, base: VERTICES, size: VERTEX_SIZE, bytes: b })
    }

    /// `0x245540` and `0x244de0`: an edge between two surfaces on
    /// different plane words, when the planes' crossing agrees with its
    /// direction.
    fn edge(&mut self, a: &Args, id: u32) -> Result<Option<Record>, Gap> {
        let e = *self.topology.edges.get(id as usize).ok_or(Gap::Id("edge", id))?;
        let [left, right] = e.surface;
        if left == NONE || right == NONE {
            return Err(Gap::NoSurface("edge", id));
        }
        let surface = |s: u32| self.bsp.surfaces.get(s as usize).copied().ok_or(Gap::Id("surface", s));
        let (l, r) = (surface(left)?, surface(right)?);
        if (l.plane, l.flipped()) == (r.plane, r.flipped()) {
            return Ok(None);
        }
        let start = self.point(e.vertex[0])?;
        let end = self.point(e.vertex[1])?;
        let delta: [u32; 3] = std::array::from_fn(|k| self.fp.sub(end[k], start[k]));
        if l.plane != r.plane {
            let plane = |p: u32| self.bsp.planes.get(p as usize).copied().ok_or(Gap::Id("plane", p));
            let (lp, rp) = (plane(l.plane)?, plane(r.plane)?);
            let [lx, ly, lz, _] = lp;
            let [rx, ry, rz, _] = rp;
            let t1 = self.mul(rz, ly);
            let t6 = self.mul(rx, ly);
            let t0 = self.mul(lz, ry);
            let t2 = self.mul(lz, rx);
            let cx = self.fp.sub(t1, t0);
            let t3 = self.mul(rz, lx);
            let cy = self.fp.sub(t2, t3);
            let t4 = self.mul(ry, lx);
            let cz = self.fp.sub(t4, t6);
            let dot = self.row([(cz, delta[2]), (cy, delta[1]), (cx, delta[0])], None);
            let keep = if l.flipped() == r.flipped() {
                self.fp.comiss(dot, self.same_flip) == Some(Ordering::Greater)
            } else {
                self.fp.comiss(self.other_flip, dot) == Some(Ordering::Greater)
            };
            if !keep {
                return Ok(None);
            }
        }
        let (mut origin, mut d) = (start, delta);
        if let Some(m) = self.m {
            let [dx, dy, dz] = self.scaled(&m, delta);
            d = [
                self.row([(m[1], dx), (m[4], dy), (m[7], dz)], None),
                self.row([(m[8], dz), (dx, m[2]), (m[5], dy)], None),
                self.row([(m[3], dx), (m[6], dy), (m[9], dz)], None),
            ];
            let [x, y, z] = self.scaled(&m, start);
            origin = [
                self.row([(m[1], x), (m[7], z), (m[4], y)], Some(m[10])),
                self.row([(x, m[2]), (m[8], z), (m[5], y)], Some(m[11])),
                self.row([(m[3], x), (m[9], z), (m[6], y)], Some(m[12])),
            ];
        }
        let mut b = header(EDGE_SIZE, a, left, self.bsp)?;
        for k in 0..3 {
            put(&mut b, 0x10 + 4 * k, origin[k]);
            put(&mut b, 0x1c + 4 * k, d[k]);
        }
        put(&mut b, 0x28, a.value);
        Ok(Some(Record { count: EDGE_COUNT, base: EDGES, size: EDGE_SIZE, bytes: b }))
    }

    /// `0x245850` and `0x245270`: the surface's ring and plane (flipped
    /// by `0 - word`, `0x14a300`), placed, then projected by the plane's
    /// dominant axis and sign.
    fn face(&mut self, a: &Args, surface: u32) -> Result<Record, Gap> {
        let s = *self.bsp.surfaces.get(surface as usize).ok_or(Gap::Id("surface", surface))?;
        use sim_collision::bsp::WideEdge;
        use sim_collision::surface_polygon::{Incident, Links, SurfaceRing, surface_polygon};

        struct Face<'a, 'b> {
            writer: &'a Writer<'b>,
            surface: u32,
            first: u32,
            points: &'a mut Vec<[u32; 3]>,
        }

        impl SurfaceRing for Face<'_, '_> {
            type Edge = WideEdge;
            type Error = Gap;

            fn incident(&mut self, index: u32, _: u32) -> Result<Incident<WideEdge>, Gap> {
                let edge = *self.writer.topology.edges.get(index as usize).ok_or(Gap::Id("edge", index))?;
                Ok(Incident { edge, surface: self.surface, right_surface: edge.surface[1] })
            }

            fn emit(&mut self, edge: WideEdge, side: usize, _: i16) -> Result<Links, Gap> {
                self.points.push(self.writer.point(edge.vertex[side])?);
                if self.points.len() > MAX_POINTS {
                    return Err(Gap::Ring(self.surface));
                }
                Ok(Links { next: edge.edge[side], first: self.first })
            }
        }

        let mut points = Vec::new();
        surface_polygon(s.first_edge, Face { writer: self, surface, first: s.first_edge, points: &mut points })?;
        let mut plane = *self.bsp.planes.get(s.plane as usize).ok_or(Gap::Id("plane", s.plane))?;
        if s.flipped() {
            plane = plane.map(|w| self.fp.sub(0, w));
        }
        if let Some(m) = self.m {
            for p in &mut points {
                let [x, y, z] = self.scaled(&m, *p);
                *p = [
                    self.row([(m[7], z), (m[4], y), (x, m[1])], Some(m[10])),
                    self.row([(m[2], x), (m[8], z), (m[5], y)], Some(m[11])),
                    self.row([(m[3], x), (m[9], z), (m[6], y)], Some(m[12])),
                ];
            }
            let [nx, ny, nz, d] = plane;
            let x = self.row([(m[1], nx), (m[7], nz), (m[4], ny)], None);
            let y = self.row([(m[2], nx), (m[8], nz), (m[5], ny)], None);
            let z = self.row([(m[6], ny), (m[3], nx), (m[9], nz)], None);
            let a3 = self.mul(m[12], z);
            let a2 = self.mul(m[11], y);
            let a1 = self.mul(m[10], x);
            let a0 = self.mul(m[0], d);
            let w = self.add(a3, a2);
            let w = self.add(w, a1);
            plane = [x, y, z, self.add(w, a0)];
        }
        let axis = dominant_axis([plane[0], plane[1], plane[2]]);
        let positive = self.fp.comiss(plane[axis], 0) == Some(Ordering::Greater);
        let row = 2 * axis + usize::from(positive);
        let [u, v, _] = self.projection[row];
        let (u, v) = match (usize::try_from(u), usize::try_from(v)) {
            (Ok(u @ 0..=2), Ok(v @ 0..=2)) => (u, v),
            _ => return Err(Gap::Projection(row)),
        };
        let mut b = header(FACE_SIZE, a, surface, self.bsp)?;
        for (k, w) in plane.into_iter().enumerate() {
            put(&mut b, 0x10 + 4 * k, w);
        }
        put(&mut b, 0x20, a.value);
        b[0x24..0x26].copy_from_slice(&(axis as u16).to_le_bytes());
        b[0x26] = u8::from(positive);
        put(&mut b, 0x28, points.len() as u32);
        for (i, p) in points.iter().enumerate() {
            put(&mut b, 0x2c + 8 * i, p[u]);
            put(&mut b, 0x30 + 8 * i, p[v]);
        }
        Ok(Record { count: FACE_COUNT, base: FACES, size: FACE_SIZE, bytes: b })
    }
}

fn plan(
    c: &CpuAbi,
    g: &impl Memory,
    bsp: &Bsp,
    topology: &WideEdges,
    lists: &Lists,
    a: &Args,
) -> Result<Result<(Vec<Record>, Fp), Gap>, GuestFault> {
    let m = if a.matrix == 0 {
        None
    } else {
        let mut m = [0; 13];
        for (k, w) in m.iter_mut().enumerate() {
            *w = g.u32(a.matrix.wrapping_add(4 * k as u32))?;
        }
        Some(m)
    };
    let mut projection = [[0i16; 3]; 6];
    for (row, axes) in projection.iter_mut().enumerate() {
        for (k, axis) in axes.iter_mut().enumerate() {
            *axis = g.u16(layout::PROJECTION + 6 * row as u32 + 2 * k as u32)? as i16;
        }
    }
    let mut w = Writer {
        bsp,
        topology,
        fp: Fp::for_guest(c.mxcsr),
        m,
        one: g.u32(layout::ONE)?,
        same_flip: g.u32(SAME_FLIP)?,
        other_flip: g.u32(OTHER_FLIP)?,
        projection,
    };
    let records = records(&mut w, lists, a);
    Ok(records.map(|r| (r, w.fp)))
}

/// Every record in the body's order: the vertices, the edges, the faces.
fn records(w: &mut Writer<'_>, lists: &Lists<'_>, a: &Args) -> Result<Vec<Record>, Gap> {
    if w.fp.comiss(a.height, 0) == Some(Ordering::Greater) {
        return Err(Gap::Height);
    }
    let mut out = Vec::new();
    for &id in lists.vertices {
        out.push(w.vertex(a, id)?);
    }
    for &id in lists.edges {
        out.extend(w.edge(a, id)?);
    }
    for &id in lists.surfaces {
        out.push(w.face(a, id)?);
    }
    if !w.fp.exact() {
        return Err(Gap::Float);
    }
    Ok(out)
}

/// Writes the records `0x245aa0` makes for `lists` on the wide `bsp` and
/// leaves EAX, EDX, the flags and MXCSR as its body does: EAX the count
/// of the last of the vertex, edge and surface lists that is not empty,
/// EDX past that list's last id in the result at `result`. A named gap
/// writes nothing.
pub(crate) fn write(
    c: &mut CpuAbi,
    g: &mut impl Memory,
    bsp: &Bsp,
    topology: &WideEdges,
    lists: &Lists,
    result: u32,
    a: &Args,
) -> Result<(), GuestFault> {
    match plan(c, g, bsp, topology, lists, a)? {
        Ok((records, fp)) => {
            for r in records {
                let at = a.block.wrapping_add(r.count);
                let count = g.u16(at)? as i16;
                if count >= CAP {
                    continue;
                }
                g.set_u16(at, count.wrapping_add(1) as u16)?;
                let base = a.block.wrapping_add(r.base).wrapping_add((count as i32 as u32).wrapping_mul(r.size));
                g.write_bytes(base, &r.bytes, 1)?;
            }
            c.mxcsr = fp.mxcsr().unwrap_or(c.mxcsr);
        }
        Err(gap) => logging::gap!(
            (),
            "collision: volume records: the wide BSP at {:#x} has no record for {:?}; none are written",
            bsp.addr(),
            gap
        ),
    }
    let last = [
        (lists.vertices.len(), RESULT_VERTICES),
        (lists.edges.len(), RESULT_EDGES),
        (lists.surfaces.len(), RESULT_SURFACES),
    ]
    .into_iter()
    .rfind(|&(n, _)| n > 0);
    match last {
        Some((n, at)) => {
            c.eax = n as u32;
            c.edx = result.wrapping_add(at).wrapping_add(4 * n as u32);
        }
        None => c.eax = 0,
    }
    sub_flags(c, c.eax, c.eax, 32);
    Ok(())
}
