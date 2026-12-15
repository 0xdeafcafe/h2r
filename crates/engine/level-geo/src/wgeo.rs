//! The `wgeo` tag: a structure BSP's wide geometry (docs/engine/wide-geometry.md,
//! "The `wgeo` tag"). The definition file
//! (`tag-defs-data/defs/wgeo.txt`) is the root's layout for the tag tools
//! and Studio; `the_definition_is_the_layout` holds the two together.
//!
//! The root is small: a version, the level's [`GeoLimits`], the section
//! count, one raw-resource reference per block and the scenario structure
//! slot the tag is for. Each block is a raw resource of explicit
//! little-endian fields with offsets from its own start, so it reads the
//! same wherever the map puts it. The `render`, `collision`, `path_refs`
//! and `lit` blocks are defined; the last reference is reserved and none.
//! [`Root::admit`] refuses a root that places a block the build has no
//! reader for: [`GeoCaps::BUILT`] reads `render`, refuses `collision` until
//! its hit readers, its physics and its guest plane readers are on and
//! `path_refs` until its hit
//! readers are, `lit` until its hit readers and its `lit` cap are, and no
//! build reads the reserved one. The `collision` block's
//! codec is `sim_collision::bsp::wide` (`encode_collision`,
//! `decode_collision`): `sim-collision` depends on this crate, not the
//! other way round. The `path_refs` block's is [`crate::paths`], the
//! `lit` block's [`crate::lit`].

use std::fmt;

use tags::geometry::VertexKind;

use crate::ids::{Narrow, check};
use crate::limits::{GeoCaps, GeoLimits};
use crate::render::{WidePart, WideSection, WideStream, WideSubpart};

/// The group's tag word, `wgeo`.
pub const GROUP: [u8; 4] = *b"wgeo";

/// The root's size in bytes.
pub const SIZE: usize = 0x5c;

/// The root and block format this code writes and reads: 2, the render
/// block's section table holding each section's opaque-vertex count.
pub const VERSION: u32 = 2;

/// Every `u32` of the root by its field name, at its offset: the version,
/// the [`GeoLimits`] fields in their order, the section count; then, past
/// the raw references, the structure slot.
pub const LAYOUT: &[(&str, usize)] = &[
    ("version", 0x0),
    ("section_vertices", 0x4),
    ("section_indices", 0x8),
    ("section_parts", 0xc),
    ("surfaces", 0x10),
    ("planes", 0x14),
    ("edges", 0x18),
    ("vertices", 0x1c),
    ("clusters", 0x20),
    ("portals", 0x24),
    ("visible_clusters", 0x28),
    ("section_count", 0x2c),
    ("structure", 0x58),
];

/// Each block's raw-resource reference: the pointer's name, the size's
/// name, the pointer's offset (the size follows it).
pub const RAW: &[(&str, &str, usize)] = &[
    ("render_raw", "render_size", 0x30),
    ("collision_raw", "collision_size", 0x38),
    ("path_refs_raw", "path_refs_size", 0x40),
    ("lit_raw", "lit_size", 0x48),
    ("reserved_3_raw", "reserved_3_size", 0x50),
];

/// A raw resource: where the map put its bytes and how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RawRef {
    pub offset: u32,
    pub size: u32,
}

impl RawRef {
    /// No resource (the pointer `-1`, no bytes).
    pub const NONE: Self = Self {
        offset: u32::MAX,
        size: 0,
    };
}

/// The root of a `wgeo` tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Root {
    pub version: u32,
    pub limits: GeoLimits,
    /// Sections the render block holds.
    pub section_count: u32,
    /// The render block ([`encode_render`]).
    pub render: RawRef,
    /// The collision block: the structure BSP and each instanced geometry
    /// definition's, in `sim_collision::Bsp`'s decoded layout
    /// (`sim_collision::bsp::wide::encode_collision`).
    pub collision: RawRef,
    /// The path refs block: each surface of the structure BSP mapped to
    /// its pathfinding ref ([`crate::paths`]).
    pub path_refs: RawRef,
    /// The lit block: each collision leaf's run of lightmap triangles
    /// ([`crate::lit`]).
    pub lit: RawRef,
    /// Room for a later block; none until it is defined.
    pub reserved: [RawRef; 1],
    /// The scenario's structure slot (`scnr+0x210`, the element index) whose
    /// BSP this geometry is: a map with several structures has one tag per
    /// slot, matched by this field and not by the tag's name.
    pub structure: u32,
}

impl Root {
    /// A root at [`VERSION`] for structure slot 0, with no blocks placed yet.
    pub fn new(limits: GeoLimits, section_count: u32) -> Self {
        Self {
            version: VERSION,
            limits,
            section_count,
            render: RawRef::NONE,
            collision: RawRef::NONE,
            path_refs: RawRef::NONE,
            lit: RawRef::NONE,
            reserved: [RawRef::NONE; 1],
            structure: 0,
        }
    }

    /// The root's [`SIZE`] bytes.
    pub fn encode(&self) -> Vec<u8> {
        let l = &self.limits;
        let words = [
            self.version,
            l.section_vertices,
            l.section_indices,
            l.section_parts,
            l.surfaces,
            l.planes,
            l.edges,
            l.vertices,
            l.clusters,
            l.portals,
            l.visible_clusters,
            self.section_count,
        ];
        let mut out = Vec::with_capacity(SIZE);
        for w in words {
            out.extend_from_slice(&w.to_le_bytes());
        }
        for r in [&self.render, &self.collision, &self.path_refs, &self.lit].into_iter().chain(&self.reserved) {
            out.extend_from_slice(&r.offset.to_le_bytes());
            out.extend_from_slice(&r.size.to_le_bytes());
        }
        out.extend_from_slice(&self.structure.to_le_bytes());
        debug_assert_eq!(out.len(), SIZE);
        out
    }

    /// A root from its bytes; refused when short or of another version.
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() < SIZE {
            return Err(Error::Truncated {
                what: "root",
                need: SIZE as u64,
                len: bytes.len() as u64,
            });
        }
        let w = |at: usize| u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        let version = w(0);
        if version != VERSION {
            return Err(Error::Version(version));
        }
        let raw = |at: usize| RawRef {
            offset: w(at),
            size: w(at + 4),
        };
        Ok(Self {
            version,
            limits: GeoLimits {
                section_vertices: w(0x4),
                section_indices: w(0x8),
                section_parts: w(0xc),
                surfaces: w(0x10),
                planes: w(0x14),
                edges: w(0x18),
                vertices: w(0x1c),
                clusters: w(0x20),
                portals: w(0x24),
                visible_clusters: w(0x28),
            },
            section_count: w(0x2c),
            render: raw(0x30),
            collision: raw(0x38),
            path_refs: raw(0x40),
            lit: raw(0x48),
            reserved: [raw(0x50)],
            structure: w(0x58),
        })
    }

    /// Whether a build with `caps` reads every block this root places
    /// (docs/engine/wide-geometry.md, "Admission"): the `render` block needs
    /// [`GeoCaps::render`], the `collision` block [`GeoCaps::collision`],
    /// [`GeoCaps::hit_readers`], [`GeoCaps::physics`] and
    /// [`GeoCaps::guest_planes`], the `path_refs`
    /// block [`GeoCaps::collision`] and [`GeoCaps::hit_readers`] (its reader
    /// is the sector of a wide hit), the `lit` block [`GeoCaps::collision`],
    /// [`GeoCaps::hit_readers`] and [`GeoCaps::lit`] (its reader is the
    /// structure hit of a wide hit); the reserved reference has no block
    /// defined, so no build reads it when it is not none.
    pub fn admit(&self, caps: &GeoCaps) -> Result<(), Error> {
        if self.render != RawRef::NONE && !caps.render {
            return Err(Error::Unread("render"));
        }
        if self.collision != RawRef::NONE && !(caps.collision && caps.hit_readers && caps.physics && caps.guest_planes) {
            return Err(Error::Unread("collision"));
        }
        if self.path_refs != RawRef::NONE && !(caps.collision && caps.hit_readers) {
            return Err(Error::Unread("path_refs"));
        }
        if self.lit != RawRef::NONE && !(caps.collision && caps.hit_readers && caps.lit) {
            return Err(Error::Unread("lit"));
        }
        match RAW[4..]
            .iter()
            .zip(&self.reserved)
            .find(|(_, r)| **r != RawRef::NONE)
        {
            Some((&(name, ..), _)) => Err(Error::Unread(name)),
            None => Ok(()),
        }
    }
}

/// Why a root or block does not read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The bytes end before `what` does: it needs `need` bytes from the
    /// block's start, the block has `len`.
    Truncated { what: &'static str, need: u64, len: u64 },
    /// A section's offset is past the block's end.
    Offset { section: u32, offset: u32, len: u64 },
    /// A value that disagrees with the rest of the block.
    Bad { what: &'static str, value: u64 },
    /// A count past the level's limits.
    Limit(Narrow),
    /// A root of another format.
    Version(u32),
    /// The root places a block this build has no reader for
    /// ([`Root::admit`]).
    Unread(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Truncated { what, need, len } => {
                write!(f, "wgeo: {what} needs {need} bytes, the block has {len}")
            }
            Self::Offset { section, offset, len } => write!(
                f,
                "wgeo: section {section} at {offset:#x} is past the block's {len} bytes"
            ),
            Self::Bad { what, value } => write!(f, "wgeo: bad {what} {value}"),
            Self::Limit(n) => write!(f, "wgeo: {n}"),
            Self::Version(v) => write!(f, "wgeo: version {v}, this code reads {VERSION}"),
            Self::Unread(block) => write!(f, "wgeo: the {block} block has no reader in this build"),
        }
    }
}

impl std::error::Error for Error {}

impl From<Narrow> for Error {
    fn from(n: Narrow) -> Self {
        Self::Limit(n)
    }
}

// The render block, every field little-endian, every offset from the
// block's start:
//
//   u32 section count
//   per section, a table entry of `ENTRY` bytes:
//     u32 offset, vertex count, index count, part count, subpart count,
//     stream count, opaque-vertex count (the section info's `+0xc`)
//   per section, at its offset:
//     parts: u16 kind, flags, material, 0; u32 first index, index count,
//       first subpart, subpart count, raw length; the raw bytes, padded to 4
//     subparts: u32 first index, index count; u16 unknown_4, 0; u32 part
//     indices: u32 each
//     streams: u32 slot; u8 type, stride; u16 0; u32 byte length; the bytes
//       (vertex count × stride), padded to 4

/// Bytes of one section's table entry.
const ENTRY: usize = 28;
/// Bytes of a part before its raw bytes.
const PART: usize = 0x1c;
/// Bytes of a subpart.
const SUBPART: usize = 16;
/// Bytes of a stream before its data.
const STREAM: usize = 12;

fn pad4(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn put32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn put16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

/// A count or length as a `u32` field; past `u32::MAX` nothing in a level
/// is meant to go, so it saturates and the reader refuses it.
fn n32(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// One section's body: its parts, subparts, indices and streams.
fn encode_section(s: &WideSection, out: &mut Vec<u8>) {
    for p in &s.parts {
        put16(out, p.kind);
        put16(out, p.flags);
        put16(out, p.material);
        put16(out, 0);
        put32(out, p.first_index);
        put32(out, p.index_count);
        put32(out, p.first_subpart);
        put32(out, p.subpart_count);
        put32(out, n32(p.raw.len()));
        out.extend_from_slice(&p.raw);
        pad4(out);
    }
    for sp in &s.subparts {
        put32(out, sp.first_index);
        put32(out, sp.index_count);
        put16(out, sp.unknown_4);
        put16(out, 0);
        put32(out, sp.part);
    }
    for &i in &s.indices {
        put32(out, i);
    }
    for st in &s.streams {
        put32(out, n32(st.slot));
        out.push(st.type_id);
        out.push(st.stride);
        put16(out, 0);
        put32(out, n32(st.data.len()));
        out.extend_from_slice(&st.data);
        pad4(out);
    }
}

/// The render block for these sections ([`decode_render`] reads it back).
pub fn encode_render(sections: &[WideSection]) -> Vec<u8> {
    let mut out = Vec::new();
    put32(&mut out, n32(sections.len()));
    let table = out.len();
    out.resize(table + ENTRY * sections.len(), 0);
    for (i, s) in sections.iter().enumerate() {
        let offset = n32(out.len());
        encode_section(s, &mut out);
        let entry = [
            offset,
            s.vertex_count,
            n32(s.indices.len()),
            n32(s.parts.len()),
            n32(s.subparts.len()),
            n32(s.streams.len()),
            s.opaque_vertices,
        ];
        let at = table + ENTRY * i;
        for (k, w) in entry.into_iter().enumerate() {
            out[at + 4 * k..at + 4 * k + 4].copy_from_slice(&w.to_le_bytes());
        }
    }
    out
}

/// A bounds-checked cursor over a block.
struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    /// The next `n` bytes, or [`Error::Truncated`] naming `what`.
    fn take(&mut self, what: &'static str, n: u64) -> Result<&'a [u8], Error> {
        let len = self.bytes.len() as u64;
        let end = (self.at as u64).saturating_add(n);
        if end > len {
            return Err(Error::Truncated {
                what,
                need: end,
                len,
            });
        }
        let s = &self.bytes[self.at..end as usize];
        self.at = end as usize;
        Ok(s)
    }

    fn u32(&mut self, what: &'static str) -> Result<u32, Error> {
        let b = self.take(what, 4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    /// Skip to the next multiple of 4.
    fn align4(&mut self, what: &'static str) -> Result<(), Error> {
        let pad = (4 - self.at % 4) % 4;
        self.take(what, pad as u64).map(|_| ())
    }
}

fn u16_at(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The checks against the limits that need only the table entry.
fn check_entry(vertex_count: u32, part_count: u32, opaque: u32, limits: &GeoLimits) -> Result<(), Error> {
    check(
        "section",
        "vertices",
        vertex_count.into(),
        limits.section_vertices.into(),
    )?;
    check(
        "section",
        "opaque vertices",
        opaque.into(),
        limits.section_vertices.into(),
    )?;
    check(
        "section",
        "parts",
        part_count.into(),
        limits.section_parts.into(),
    )?;
    Ok(())
}

/// A range `first..first + count` within `len`, as a [`Error::Bad`] if not.
fn within(what: &'static str, first: u32, count: u32, len: usize) -> Result<(), Error> {
    let end = u64::from(first) + u64::from(count);
    if end > len as u64 {
        return Err(Error::Bad { what, value: end });
    }
    Ok(())
}

/// One section at `r`'s position, with the counts of its table entry.
fn decode_section(
    r: &mut Reader<'_>,
    [vertex_count, index_count, part_count, subpart_count, stream_count, opaque_vertices]: [u32; 6],
    limits: &GeoLimits,
) -> Result<WideSection, Error> {
    let indices_max = u64::from(limits.section_indices);

    let mut parts = Vec::new();
    for _ in 0..part_count {
        let b = r.take("part", PART as u64)?;
        let raw_len = u32_at(b, 0x18);
        let raw = r.take("part raw", raw_len.into())?.to_vec();
        r.align4("part raw")?;
        let p = WidePart {
            kind: u16_at(b, 0),
            flags: u16_at(b, 2),
            material: u16_at(b, 4),
            first_index: u32_at(b, 8),
            index_count: u32_at(b, 0xc),
            first_subpart: u32_at(b, 0x10),
            subpart_count: u32_at(b, 0x14),
            raw,
        };
        check("part", "first index", p.first_index.into(), indices_max)?;
        check("part", "index count", p.index_count.into(), indices_max)?;
        within("part index range", p.first_index, p.index_count, index_count as usize)?;
        within(
            "part subpart range",
            p.first_subpart,
            p.subpart_count,
            subpart_count as usize,
        )?;
        parts.push(p);
    }

    let b = r.take("subparts", u64::from(subpart_count) * SUBPART as u64)?;
    let mut subparts = Vec::new();
    for e in b.chunks_exact(SUBPART) {
        let s = WideSubpart {
            first_index: u32_at(e, 0),
            index_count: u32_at(e, 4),
            unknown_4: u16_at(e, 8),
            part: u32_at(e, 0xc),
        };
        check("subpart", "first index", s.first_index.into(), indices_max)?;
        check("subpart", "index count", s.index_count.into(), indices_max)?;
        within("subpart index range", s.first_index, s.index_count, index_count as usize)?;
        if s.part >= part_count {
            return Err(Error::Bad {
                what: "subpart part",
                value: s.part.into(),
            });
        }
        subparts.push(s);
    }

    let b = r.take("indices", u64::from(index_count) * 4)?;
    let mut indices = Vec::new();
    for e in b.chunks_exact(4) {
        let i = u32_at(e, 0);
        if i >= vertex_count {
            return Err(Error::Bad {
                what: "index",
                value: i.into(),
            });
        }
        indices.push(i);
    }

    let mut streams = Vec::new();
    for _ in 0..stream_count {
        let b = r.take("stream", STREAM as u64)?;
        let slot = u32_at(b, 0);
        let (type_id, stride) = (b[4], b[5]);
        let byte_len = u32_at(b, 8);
        let kind = VertexKind::from_type(type_id);
        if stride == 0 || kind.expected_stride().is_some_and(|s| s != stride) {
            return Err(Error::Bad {
                what: "stream stride",
                value: stride.into(),
            });
        }
        if u64::from(byte_len) != u64::from(vertex_count) * u64::from(stride) {
            return Err(Error::Bad {
                what: "stream length",
                value: byte_len.into(),
            });
        }
        let data = r.take("stream data", byte_len.into())?.to_vec();
        r.align4("stream data")?;
        streams.push(WideStream {
            slot: slot as usize,
            kind,
            type_id,
            stride,
            data,
        });
    }

    Ok(WideSection {
        vertex_count,
        streams,
        indices,
        parts,
        subparts,
        opaque_vertices,
    })
}

/// The sections of a render block, every offset and count checked against
/// the block's length and every count and range against `limits`.
pub fn decode_render(bytes: &[u8], limits: &GeoLimits) -> Result<Vec<WideSection>, Error> {
    let len = bytes.len() as u64;
    let mut r = Reader { bytes, at: 0 };
    let count = r.u32("section count")?;
    let table = r.take("section table", u64::from(count) * ENTRY as u64)?;
    let mut sections = Vec::new();
    for (i, e) in table.chunks_exact(ENTRY).enumerate() {
        let w = |k: usize| u32_at(e, 4 * k);
        let offset = w(0);
        let counts = [w(1), w(2), w(3), w(4), w(5), w(6)];
        if u64::from(offset) > len {
            return Err(Error::Offset {
                section: i as u32,
                offset,
                len,
            });
        }
        check_entry(counts[0], counts[2], counts[5], limits)?;
        let mut at = Reader {
            bytes,
            at: offset as usize,
        };
        sections.push(decode_section(&mut at, counts, limits)?);
    }
    Ok(sections)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_definition_is_the_layout() {
        use tags::defs::{Defs, Kind, parse_fourcc};
        let def = Defs::builtin()
            .group(parse_fourcc("wgeo").unwrap())
            .expect("a wgeo definition");
        assert_eq!(def.size as usize, SIZE);
        let mut words = Vec::new();
        let mut raws = Vec::new();
        let mut sizes = Vec::new();
        for f in &def.fields {
            let at = f.offset as usize;
            match &f.kind {
                Kind::Int {
                    bytes: 4,
                    signed: false,
                    count: 1,
                } => words.push((f.name.clone(), at)),
                Kind::Raw => raws.push((f.name.clone(), at)),
                Kind::RawSize { of } => sizes.push((f.name.clone(), at, *of as usize)),
                other => panic!("{}: a wgeo root field is a u32 or a raw reference, not {other:?}", f.name),
            }
        }
        let layout: Vec<(String, usize)> = LAYOUT.iter().map(|(n, at)| ((*n).to_owned(), *at)).collect();
        assert_eq!(words, layout);
        let raw: Vec<(String, usize)> = RAW.iter().map(|(n, _, at)| ((*n).to_owned(), *at)).collect();
        assert_eq!(raws, raw);
        let size: Vec<(String, usize, usize)> = RAW
            .iter()
            .map(|(_, n, at)| ((*n).to_owned(), *at + 4, *at))
            .collect();
        assert_eq!(sizes, size);
        // The limits are `GeoLimits`' fields, in its order.
        let mut root = Root::new(GeoLimits::RETAIL, 3);
        root.structure = 5;
        let bytes = root.encode();
        assert_eq!(bytes.len(), SIZE);
        let l = GeoLimits::RETAIL;
        for (name, value) in [
            ("version", VERSION),
            ("section_vertices", l.section_vertices),
            ("section_indices", l.section_indices),
            ("section_parts", l.section_parts),
            ("surfaces", l.surfaces),
            ("planes", l.planes),
            ("edges", l.edges),
            ("vertices", l.vertices),
            ("clusters", l.clusters),
            ("portals", l.portals),
            ("visible_clusters", l.visible_clusters),
            ("section_count", 3),
            ("structure", 5),
        ] {
            let at = LAYOUT.iter().find(|(n, _)| *n == name).unwrap().1;
            assert_eq!(u32_at(&bytes, at), value, "{name}");
        }
    }

    #[test]
    fn a_root_round_trips_and_refuses_short_or_other_bytes() {
        let mut root = Root::new(GeoLimits::RETAIL, 2);
        root.render = RawRef {
            offset: 0x4000_0000,
            size: 0x1234,
        };
        root.collision = RawRef {
            offset: 0x4000_2000,
            size: 0x80,
        };
        root.path_refs = RawRef {
            offset: 0x4000_3000,
            size: 0x14,
        };
        root.structure = 1;
        assert_eq!(Root::decode(&root.encode()), Ok(root));
        let bytes = root.encode();
        assert_eq!((u32_at(&bytes, 0x38), u32_at(&bytes, 0x3c)), (0x4000_2000, 0x80));
        assert_eq!((u32_at(&bytes, 0x40), u32_at(&bytes, 0x44)), (0x4000_3000, 0x14));
        assert_eq!((u32_at(&bytes, 0x48), u32_at(&bytes, 0x54)), (u32::MAX, 0));
        // A root without a lit block reads as before it was defined; one
        // with it places it at 0x48.
        assert_eq!(Root::decode(&bytes).unwrap().lit, RawRef::NONE);
        root.lit = RawRef {
            offset: 0x4000_4000,
            size: 0x40,
        };
        let bytes = root.encode();
        assert_eq!((u32_at(&bytes, 0x48), u32_at(&bytes, 0x4c)), (0x4000_4000, 0x40));
        assert_eq!((u32_at(&bytes, 0x50), u32_at(&bytes, 0x54)), (u32::MAX, 0));
        assert_eq!(Root::decode(&bytes), Ok(root));
        let e = Root::decode(&root.encode()[..SIZE - 1]).unwrap_err();
        assert!(matches!(e, Error::Truncated { what: "root", .. }), "{e}");
        let mut other = root.encode();
        other[0] = 1;
        assert_eq!(Root::decode(&other), Err(Error::Version(1)));
    }

    #[test]
    fn a_root_placing_a_block_with_no_reader_is_refused() {
        let mut root = Root::new(GeoLimits::RETAIL, 1);
        root.render = RawRef {
            offset: 0x40,
            size: 0x100,
        };
        assert_eq!(root.admit(&GeoCaps::BUILT), Ok(()));
        let none = GeoCaps {
            render: false,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&none), Err(Error::Unread("render")));
        // A reserved block has no reader, whatever the build has.
        root.reserved[0] = RawRef {
            offset: 0x200,
            size: 8,
        };
        let all = GeoCaps {
            render: true,
            collision: true,
            hit_readers: true,
            physics: true,
            guest_planes: true,
            decals: true,
            lit: true,
        };
        let e = root.admit(&all).unwrap_err();
        assert_eq!(e, Error::Unread("reserved_3_raw"));
        assert_eq!(
            e.to_string(),
            "wgeo: the reserved_3_raw block has no reader in this build"
        );
        // A root with no block placed is admitted by any build.
        assert_eq!(Root::new(GeoLimits::RETAIL, 0).admit(&none), Ok(()));
    }

    #[test]
    fn a_collision_block_is_refused_until_its_hit_readers_and_physics_are_on() {
        assert!(GeoCaps::BUILT.collision && !GeoCaps::BUILT.hit_readers && !GeoCaps::BUILT.physics);
        let mut root = Root::new(GeoLimits::RETAIL, 1);
        root.render = RawRef {
            offset: 0x40,
            size: 0x100,
        };
        root.collision = RawRef {
            offset: 0x140,
            size: 0x200,
        };
        let e = root.admit(&GeoCaps::BUILT).unwrap_err();
        assert_eq!(e, Error::Unread("collision"));
        assert_eq!(
            e.to_string(),
            "wgeo: the collision block has no reader in this build"
        );
        // Readers without the queries, the queries and readers without the
        // physics, or the physics alone are refused alike; all three admit it.
        let readers_only = GeoCaps {
            collision: false,
            hit_readers: true,
            physics: true,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&readers_only), Err(Error::Unread("collision")));
        let no_physics = GeoCaps {
            collision: true,
            hit_readers: true,
            physics: false,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&no_physics), Err(Error::Unread("collision")));
        let physics_only = GeoCaps {
            collision: true,
            hit_readers: false,
            physics: true,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&physics_only), Err(Error::Unread("collision")));
        let with = GeoCaps {
            collision: true,
            hit_readers: true,
            physics: true,
            guest_planes: true,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&with), Ok(()));
        // The portal sphere test without its wide arm refuses it too.
        let no_planes = GeoCaps {
            guest_planes: false,
            ..with
        };
        assert_eq!(root.admit(&no_planes), Err(Error::Unread("collision")));
        // The same root through its bytes, as the loader reads it.
        let read = Root::decode(&root.encode()).unwrap();
        assert_eq!(read.admit(&GeoCaps::BUILT), Err(Error::Unread("collision")));
        assert_eq!(read.admit(&with), Ok(()));
        // A root with no collision block needs neither.
        root.collision = RawRef::NONE;
        assert_eq!(root.admit(&GeoCaps::BUILT), Ok(()));
    }

    #[test]
    fn a_path_refs_block_is_refused_until_its_hit_readers_are_on() {
        let mut root = Root::new(GeoLimits::RETAIL, 1);
        root.path_refs = RawRef {
            offset: 0x400,
            size: 0x10,
        };
        let e = root.admit(&GeoCaps::BUILT).unwrap_err();
        assert_eq!(e, Error::Unread("path_refs"));
        assert_eq!(e.to_string(), "wgeo: the path_refs block has no reader in this build");
        let readers = GeoCaps {
            hit_readers: true,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&readers), Ok(()));
        let no_queries = GeoCaps {
            collision: false,
            ..readers
        };
        assert_eq!(root.admit(&no_queries), Err(Error::Unread("path_refs")));
        let read = Root::decode(&root.encode()).unwrap();
        assert_eq!(read.path_refs, root.path_refs);
        assert_eq!(read.admit(&GeoCaps::BUILT), Err(Error::Unread("path_refs")));
    }

    #[test]
    fn a_lit_block_is_refused_while_its_cap_is_off() {
        assert!(!GeoCaps::BUILT.lit);
        let mut root = Root::new(GeoLimits::RETAIL, 1);
        root.lit = RawRef {
            offset: 0x800,
            size: 0x40,
        };
        let e = root.admit(&GeoCaps::BUILT).unwrap_err();
        assert_eq!(e, Error::Unread("lit"));
        assert_eq!(e.to_string(), "wgeo: the lit block has no reader in this build");
        let with = GeoCaps {
            hit_readers: true,
            lit: true,
            ..GeoCaps::BUILT
        };
        assert_eq!(root.admit(&with), Ok(()));
        // The cap alone is not enough: the block is read under a wide hit.
        let no_readers = GeoCaps {
            hit_readers: false,
            ..with
        };
        assert_eq!(root.admit(&no_readers), Err(Error::Unread("lit")));
        let read = Root::decode(&root.encode()).unwrap();
        assert_eq!(read.lit, root.lit);
        assert_eq!(read.admit(&GeoCaps::BUILT), Err(Error::Unread("lit")));
    }

    /// A limit wide enough for `big`.
    fn wide() -> GeoLimits {
        GeoLimits {
            section_vertices: 0x10_0000,
            section_indices: 0x10_0000,
            ..GeoLimits::RETAIL
        }
    }

    /// An invented section with f32 positions: `n` vertices, `n` indices
    /// (one list part over all of them, one subpart).
    fn section(n: u32) -> WideSection {
        let position = 0x01;
        let positions: Vec<u8> = (0..n)
            .flat_map(|i| [i as f32, (i % 7) as f32, 0.5])
            .flat_map(f32::to_le_bytes)
            .collect();
        let texcoord = 0x1f;
        let lightmap: Vec<u8> = (0..n).flat_map(u32::to_le_bytes).collect();
        WideSection {
            vertex_count: n,
            streams: vec![
                WideStream {
                    slot: 0,
                    kind: VertexKind::from_type(position),
                    type_id: position,
                    stride: 12,
                    data: positions,
                },
                WideStream {
                    slot: 5,
                    kind: VertexKind::from_type(texcoord),
                    type_id: texcoord,
                    stride: 4,
                    data: lightmap,
                },
            ],
            indices: (0..n).rev().collect(),
            parts: vec![WidePart {
                kind: 2,
                flags: 0xb,
                material: 7,
                first_index: 0,
                index_count: n,
                first_subpart: 0,
                subpart_count: 1,
                // An odd length, to cover the padding.
                raw: vec![0xa5; 0x47],
            }],
            subparts: vec![WideSubpart {
                first_index: 0,
                index_count: n,
                unknown_4: 0xffff,
                part: 0,
            }],
            // Past retail's u16 when `n` is.
            opaque_vertices: n - 1,
        }
    }

    #[test]
    fn render_sections_round_trip_past_retail() {
        let big = section(70_000);
        assert!(big.vertex_count > 0xffff && big.indices.len() > 0xffff);
        let sections = vec![section(6), big];
        let block = encode_render(&sections);
        assert_eq!(decode_render(&block, &wide()), Ok(sections.clone()));
        // The block is position-independent: the same bytes elsewhere in a
        // file read the same.
        let mut file = vec![0xcc; 13];
        file.extend_from_slice(&block);
        assert_eq!(decode_render(&file[13..], &wide()), Ok(sections));
        assert_eq!(decode_render(&encode_render(&[]), &GeoLimits::RETAIL), Ok(Vec::new()));
    }

    #[test]
    fn a_truncated_block_is_refused() {
        let block = encode_render(&[section(6), section(9)]);
        for cut in [0, 3, 4, 20, block.len() / 2, block.len() - 1] {
            let e = decode_render(&block[..cut], &wide()).unwrap_err();
            assert!(matches!(e, Error::Truncated { .. }), "cut at {cut}: {e}");
        }
    }

    #[test]
    fn an_offset_past_the_end_is_refused() {
        let mut block = encode_render(&[section(6), section(9)]);
        let len = block.len() as u32;
        // The second section's offset, in its table entry.
        let at = 4 + ENTRY;
        block[at..at + 4].copy_from_slice(&(len + 0x100).to_le_bytes());
        let e = decode_render(&block, &wide()).unwrap_err();
        assert_eq!(
            e,
            Error::Offset {
                section: 1,
                offset: len + 0x100,
                len: len.into(),
            }
        );
        // At the end exactly there is nothing to read.
        block[at..at + 4].copy_from_slice(&len.to_le_bytes());
        let e = decode_render(&block, &wide()).unwrap_err();
        assert!(matches!(e, Error::Truncated { .. }), "{e}");
        // A count that runs past the end, with no huge allocation first.
        let mut huge = encode_render(&[section(6)]);
        huge[0..4].copy_from_slice(&u32::MAX.to_le_bytes());
        let e = decode_render(&huge, &wide()).unwrap_err();
        assert!(matches!(e, Error::Truncated { what: "section table", .. }), "{e}");
    }

    #[test]
    fn a_section_past_the_limits_is_refused() {
        let block = encode_render(&[section(6), section(70_000)]);
        let e = decode_render(&block, &GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "wgeo: geo: section: vertices 70000");
        assert_eq!(
            e,
            Error::Limit(Narrow {
                record: "section",
                field: "vertices",
                value: 70_000,
            })
        );
        // Parts' ranges are held to the index limit too.
        let mut long = section(6);
        long.parts[0].index_count = 0x1_0000;
        let e = decode_render(&encode_render(&[long]), &GeoLimits::RETAIL).unwrap_err();
        assert_eq!(e.to_string(), "wgeo: geo: part: index count 65536");
    }

    #[test]
    fn bad_bytes_never_panic() {
        let block = encode_render(&[section(6), section(9)]);
        for i in 0..block.len() {
            for v in [0x00, 0x7f, 0xff] {
                let mut b = block.clone();
                b[i] = v;
                let _ = decode_render(&b, &wide());
            }
        }
    }
}
