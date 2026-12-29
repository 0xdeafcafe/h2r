//! A Halo 3 level past one retail section per cluster, written wide
//! (docs/games/h3/geometry.md, "Wide levels"; docs/engine/wide-geometry.md,
//! "What the guest keeps").
//!
//! | Piece | Written |
//! |---|---|
//! | a cluster's retail sections ([`pieces`]) | one [`WideSection`]: the sections' streams end to end, `u32` indices and ranges ([`cluster`]) |
//! | the cluster's parts, those past what a guest layer item can name joined with others of their material ([`parts`]) | the `sbsp` cluster's guest part table: each part's record with its index and subpart ranges zero, the visibility code and reorder table over the parts' boxes, no subparts, indices or vertices ([`cut`]) |
//! | the cluster's section info | the writer's, from [`Cluster::proxy`]: part counts and kinds, bounds, predicted shaders; then the vertex, triangle and subpart counts zero ([`apply`]) |
//! | the leaf triangle runs | each leaf keeps its cluster with no run; no surface references (`+0x4c`) ([`apply`]) |
//! | every cluster, then every instanced definition | one section each of a `wgeo` tag naming the scenario structure slot, a definition's none ([`add_tag`]) |
//!
//! A level whose clusters each fit one section is not written here: it
//! stays in retail form ([`super::Converted::overflow`] empty).
//!
//! The Halo 1 writer ([`h1_convert::structure::Structure::write`]) writes
//! the `sbsp` from each cluster's [`Cluster::proxy`]: one box of eight
//! corners per part, so the cluster info, bounds, predicted resources and
//! the visibility code come out as the parts' own, with no section past
//! retail's counts. The proxy is never drawn: its block is replaced by the
//! cut part table before the tag is laid out.

pub mod parts;

use h1_convert::structure::{
    self as h1s, CLUSTER, PART_KIND, PART_KIND_DECAL, Part, RAW_FRAME, SECTION, Section, Vertex,
};
use level_geo::store::GUEST_PARTS;
use level_geo::render::WideSubpart;
use level_geo::{GeoLimits, WideSection, wgeo};
use map::build::{Block, FixupKind, RawRef, TagPayload, TagSet};
use map::{FourCC, RawPointer, ResourceFile, TagId};
use tags::geometry::{BlockResource, GeometryBlockInfo, LoadedBlock, ResourceKind, decode_section};
use tags::geometry_write::{EncodedSection, SectionData, encode_section};
use tags::structure::STRUCTURE_SECTION;

/// File alignment of the render block (local raw resources are at least
/// `0x200`-aligned, docs/formats/map/map-builder.md).
pub const RAW_ALIGN: u32 = 0x200;
/// A part record's index and subpart ranges: first index, index count,
/// first subpart, subpart count (`tags::geometry::Part`).
const PART_RANGES: std::ops::Range<usize> = 6..0xe;
/// A part record's sphere centre, sphere radius and box
/// ([`h1s::part_sphere`]).
const PART_CENTRE: std::ops::Range<usize> = 0x10..0x1c;
const PART_RADIUS: std::ops::Range<usize> = 0x2c..0x30;
const PART_BOX: std::ops::Range<usize> = 0x30..0x48;
/// The section fields a guest part table drops: subparts, indices and the
/// vertex descriptors (`STRUCTURE_SECTION`).
const DROPPED_BLOCKS: [u16; 3] = [8, 0x20, 0x38];
/// Section info `u16` counts a guest part table zeroes: vertices,
/// triangles, shadow-casting triangles, opaque vertices, shadow-casting
/// rigid triangles, subparts. The part counts (`+4`, `+8`, `+0xe`) stay.
const ZEROED_INFO: [usize; 6] = [0, 2, 6, 0xc, 0x12, 0x24];
/// Cluster element fields: raw block, its sizes, its resource table.
const CLUSTER_RAW: usize = 0x28;
const CLUSTER_BLOCK_SIZE: usize = 0x2c;
const CLUSTER_SECTION_SIZE: usize = 0x30;
const CLUSTER_RESOURCE_SIZE: usize = 0x34;
const CLUSTER_RESOURCES: usize = 0x38;
/// `sbsp` root fields: the clusters, the leaves (8 bytes each: `i16`
/// cluster, `i16` run count, `u32` first entry) and the leaf surface
/// references.
const SBSP_CLUSTERS: u32 = 0x9c;
const SBSP_LEAVES: u32 = 0x2c;
const SBSP_LEAF_REFERENCES: u32 = 0x4c;
/// A box's twelve triangles over its corners (bit 0 x, bit 1 y, bit 2 z).
const BOX_TRIANGLES: [u16; 36] = [
    0, 1, 3, 0, 3, 2, 4, 6, 7, 4, 7, 5, 0, 4, 5, 0, 5, 1, 2, 3, 7, 2, 7, 6, 0, 2, 6, 0, 6, 4, 1, 5,
    7, 1, 7, 3,
];

/// One cluster of a wide level.
#[derive(Debug, Clone, PartialEq)]
pub struct Cluster {
    /// What the `sbsp` writer is given for the cluster: its parts, each a
    /// box of eight corners over the part's own box, on the pieces' page.
    pub proxy: Section,
    /// What the cluster draws.
    pub wide: WideSection,
}

/// Cluster `c`'s retail sections: `first`, then its `overflow` pieces in
/// pack order; those with no triangles left out.
pub fn pieces<'a>(first: &'a Section, overflow: &'a [(u16, Section)], c: usize) -> Vec<&'a Section> {
    std::iter::once(first)
        .chain(overflow.iter().filter(|(k, _)| usize::from(*k) == c).map(|(_, s)| s))
        .filter(|s| !s.indices.is_empty())
        .collect()
}

/// One cluster's pieces as one wide section and its proxy. `kind` gives a
/// part's kind from its material. Past the [`GUEST_PARTS`] parts a guest
/// layer item names by a byte, parts of one material are joined
/// ([`parts::groups`]). Refused: a cluster still past it, which draws more
/// materials than that, and pieces on two lightmap pages.
pub fn cluster(pieces: &[&Section], kind: impl Fn(u16) -> u16) -> Result<Cluster, String> {
    let Some(first) = pieces.first() else {
        return Ok(Cluster {
            proxy: Section::default(),
            wide: WideSection::none(),
        });
    };
    if let Some(other) = pieces.iter().find(|s| s.page != first.page) {
        return Err(format!(
            "its sections name lightmap pages {:?} and {:?}",
            first.page, other.page
        ));
    }
    let mut wide: Option<WideSection> = None;
    let mut opaque = 0u32;
    let mut drawn = Vec::new();
    for s in pieces {
        let (block, table) = h1s::raw_block(s, &kind);
        let loaded = loaded(block, &table).map_err(|e| format!("a retail section does not read ({e})"))?;
        let section = decode_section(loaded, &STRUCTURE_SECTION, Some(s.vertices.len()))
            .map_err(|e| format!("a retail section does not decode ({e})"))?;
        let w = WideSection::from_retail(&section);
        wide = Some(match wide {
            None => w,
            Some(mut out) => {
                join(&mut out, w)?;
                out
            }
        });
        opaque += opaque_vertices(s, &kind);
        drawn.extend(s.parts.iter().map(|p| parts::Drawn {
            material: p.material,
            kind: kind(p.material),
            bounds: h1s::part_sphere(s, p).2,
        }));
    }
    let mut wide = wide.expect("at least one piece");
    if drawn.len() > GUEST_PARTS {
        let groups = parts::groups(&drawn, GUEST_PARTS).map_err(|left| {
            format!("it draws {left} different materials, and the game can draw at most {GUEST_PARTS} in one part of a level")
        })?;
        let points: Vec<[f32; 3]> = pieces.iter().flat_map(|s| s.vertices.iter().map(|v| v.position)).collect();
        drawn = join_parts(&mut wide, &drawn, &groups, &points);
    }
    let mut proxy = Section {
        page: first.page,
        ..Section::default()
    };
    for d in &drawn {
        let b = d.bounds;
        let base = proxy.vertices.len() as u16;
        let first = proxy.indices.len() as u16;
        proxy.vertices.extend((0..8).map(|k| Vertex {
            position: [b[k & 1], b[2 + (k >> 1 & 1)], b[4 + (k >> 2 & 1)]],
            frame: [0; 3],
            texcoord: [0.0; 2],
            lightmap: [0.0; 2],
            incident: 0,
        }));
        proxy.indices.extend(BOX_TRIANGLES.iter().map(|&i| base + i));
        proxy.parts.push(Part {
            material: d.material,
            first,
            count: BOX_TRIANGLES.len() as u16,
        });
    }
    // The `u32` fields carry the ranges; the retail records' `u16` copies
    // would name each piece's own.
    for p in &mut wide.parts {
        if let Some(r) = p.raw.get_mut(PART_RANGES) {
            r.fill(0);
        }
    }
    Ok(Cluster {
        proxy,
        wide: wide.with_opaque_vertices(opaque),
    })
}

/// Appends `w` to `out`: its streams after `out`'s, its indices, parts and
/// subparts rebased.
fn join(out: &mut WideSection, w: WideSection) -> Result<(), String> {
    let same = out.streams.len() == w.streams.len()
        && out
            .streams
            .iter()
            .zip(&w.streams)
            .all(|(a, b)| (a.slot, a.type_id, a.stride) == (b.slot, b.type_id, b.stride));
    if !same {
        return Err("its sections' vertex streams differ".into());
    }
    let (vertices, indices, subparts, parts) = (
        out.vertex_count,
        out.indices.len() as u32,
        out.subparts.len() as u32,
        out.parts.len() as u32,
    );
    for (a, b) in out.streams.iter_mut().zip(w.streams) {
        a.data.extend(b.data);
    }
    out.indices.extend(w.indices.into_iter().map(|i| i + vertices));
    out.parts.extend(w.parts.into_iter().map(|mut p| {
        p.first_index += indices;
        p.first_subpart += subparts;
        p
    }));
    out.subparts.extend(w.subparts.into_iter().map(|mut s| {
        s.first_index += indices;
        s.part += parts;
        s
    }));
    out.vertex_count += w.vertex_count;
    Ok(())
}

/// Writes `wide`'s parts again, one for each of `groups`: its members'
/// triangles end to end in their order, one subpart, and in its record the
/// sphere and box of them all. `drawn` is what the parts were and `points`
/// the section's vertices; returns what the parts are now. A part joined
/// with none keeps its record.
fn join_parts(wide: &mut WideSection, drawn: &[parts::Drawn], groups: &[Vec<usize>], points: &[[f32; 3]]) -> Vec<parts::Drawn> {
    let old = std::mem::take(&mut wide.parts);
    let subparts = std::mem::take(&mut wide.subparts);
    let indices = std::mem::take(&mut wide.indices);
    let mut out = Vec::with_capacity(groups.len());
    for (n, group) in groups.iter().enumerate() {
        let first_index = wide.indices.len() as u32;
        for &i in group {
            let p = &old[i];
            wide.indices.extend_from_slice(&indices[p.first_index as usize..(p.first_index + p.index_count) as usize]);
        }
        let index_count = wide.indices.len() as u32 - first_index;
        let mut part = old[group[0]].clone();
        wide.subparts.push(WideSubpart {
            first_index,
            index_count,
            part: n as u32,
            ..subparts[part.first_subpart as usize]
        });
        part.first_index = first_index;
        part.index_count = index_count;
        part.first_subpart = n as u32;
        part.subpart_count = 1;
        let mut whole = drawn[group[0]];
        if group.len() > 1 {
            whole.bounds = group.iter().map(|&i| drawn[i].bounds).reduce(|a, b| parts::around(&a, &b)).expect("a part");
            put_sphere(&mut part.raw, &whole.bounds, wide.indices[first_index as usize..].iter().map(|&i| points[i as usize]));
        }
        wide.parts.push(part);
        out.push(whole);
    }
    out
}

/// Puts the box `bounds` of `points` in a part record, with the sphere
/// about its centre that holds them, as [`h1s::part_sphere`] measures it.
fn put_sphere(record: &mut [u8], bounds: &[f32; 6], points: impl Iterator<Item = [f32; 3]>) {
    let centre: [f32; 3] = std::array::from_fn(|k| (bounds[2 * k] + bounds[2 * k + 1]) / 2.0);
    let radius = points
        .map(|p| (0..3).map(|k| (p[k] - centre[k]).powi(2)).sum::<f32>().sqrt())
        .fold(0.001f32, f32::max);
    let bytes = |v: &[f32]| v.iter().flat_map(|f| f.to_le_bytes()).collect::<Vec<u8>>();
    record[PART_CENTRE].copy_from_slice(&bytes(&centre));
    record[PART_RADIUS].copy_from_slice(&bytes(&[radius]));
    record[PART_BOX].copy_from_slice(&bytes(bounds));
}

/// A section's opaque vertices, as the writer counts them (section info
/// `+0xc`): every vertex when every part is opaque (kind 2 or 3), else
/// those the opaque parts index.
fn opaque_vertices(s: &Section, kind: impl Fn(u16) -> u16) -> u32 {
    let opaque = |p: &&Part| [PART_KIND, PART_KIND_DECAL].contains(&kind(p.material));
    if s.parts.iter().filter(opaque).count() == s.parts.len() {
        return s.vertices.len() as u32;
    }
    let mut v: Vec<u16> = s
        .parts
        .iter()
        .filter(opaque)
        .flat_map(|p| {
            let first = usize::from(p.first);
            s.indices[first..first + usize::from(p.count)].iter().copied()
        })
        .collect();
    v.sort_unstable();
    v.dedup();
    v.len() as u32
}

/// A block [`h1s::raw_block`] wrote, with its resource table, as the
/// engine loads it.
fn loaded(block: Vec<u8>, table: &[[u8; 16]]) -> tags::Result<LoadedBlock> {
    let u16_at = |e: &[u8; 16], at: usize| u16::from_le_bytes([e[at], e[at + 1]]);
    let u32_at = |e: &[u8; 16], at: usize| u32::from_le_bytes(e[at..at + 4].try_into().expect("4"));
    let resources = table
        .iter()
        .map(|e| {
            let kind = match e[0] {
                0 => ResourceKind::Block,
                1 => ResourceKind::Data,
                _ => ResourceKind::VertexBuffer,
            };
            BlockResource {
                kind,
                unknown_1: e[1],
                unknown_2: u16_at(e, 2),
                field_offset: u16_at(e, 4),
                secondary: u16_at(e, 6),
                size: u32_at(e, 8),
                offset: Some(u32_at(e, 0xc)),
            }
        })
        .collect();
    let info = GeometryBlockInfo {
        block: Some(RawPointer {
            file: ResourceFile::Local,
            offset: 0,
        }),
        block_size: block.len() as u32,
        section_size: SECTION as u32,
        resource_size: (block.len() - RAW_FRAME - SECTION) as u32,
        resources,
        owner: TagId::NULL,
        runtime_block_offset: GeometryBlockInfo::SIZE as i16,
        runtime_loaded: 0,
        unknown_1f: 1,
        runtime_cache_handle: u32::MAX,
    };
    LoadedBlock::parse(&info, block)
}

/// The guest part table of a cluster: `proxy`'s block as the writer lays
/// it out, its part records replaced by `wide`'s with every range zero,
/// its subparts, indices, descriptors and vertices dropped; the visibility
/// code and reorder table kept (they key parts by their boxes, the
/// proxy's and the wide section's alike). `None` for a cluster with no
/// parts, whose block is already empty.
pub fn cut(proxy: &Section, wide: &WideSection, kind: impl Fn(u16) -> u16) -> Result<Option<EncodedSection>, String> {
    if proxy.parts.is_empty() {
        return Ok(None);
    }
    let (block, table) = h1s::raw_block(proxy, kind);
    let loaded = loaded(block, &table).map_err(|e| format!("the part table does not read ({e})"))?;
    let mut data = SectionData::from_block(&loaded);
    data.resources.retain(|r| {
        r.kind != ResourceKind::VertexBuffer
            && !(r.kind == ResourceKind::Block && DROPPED_BLOCKS.contains(&r.field))
    });
    let stride = usize::from(STRUCTURE_SECTION.part_stride);
    let records = STRUCTURE_SECTION
        .parts
        .and_then(|f| data.resource_mut(ResourceKind::Block, f, 0))
        .ok_or("the part table has no parts")?;
    if records.len() != stride * wide.parts.len() || wide.parts.iter().any(|p| p.raw.len() != stride) {
        return Err(format!(
            "the part table holds {} bytes of parts, the wide section {} parts",
            records.len(),
            wide.parts.len()
        ));
    }
    for (record, p) in records.chunks_exact_mut(stride).zip(&wide.parts) {
        record.copy_from_slice(&p.raw);
        record[PART_RANGES].fill(0);
    }
    for field in DROPPED_BLOCKS {
        let f = usize::from(field);
        data.section[f..f + 8].fill(0);
    }
    encode_section(&STRUCTURE_SECTION, &data)
        .map(Some)
        .map_err(|e| format!("the part table does not encode ({e})"))
}

/// Puts each cluster's guest part table (`cuts`, by cluster) in place of
/// the proxy block the writer gave it in `root` (the `sbsp`) and `set`'s
/// raw resources, zeroes the cluster's vertex, triangle and subpart
/// counts, and empties the leaf triangle runs (module docs).
pub fn apply(set: &mut TagSet, root: &mut Block, cuts: &[Option<EncodedSection>]) -> Result<(), String> {
    let clusters = child_mut(root, SBSP_CLUSTERS).ok_or("the sbsp has no clusters")?;
    for (c, cut) in cuts.iter().enumerate() {
        let Some(e) = cut else { continue };
        let at = CLUSTER * c;
        if clusters.bytes.len() < at + CLUSTER {
            return Err(format!("the sbsp has no cluster {c}"));
        }
        let raw = clusters.fixups.iter().find_map(|f| match &f.kind {
            FixupKind::Raw(RawRef::Local(id)) if f.offset as usize == at + CLUSTER_RAW => Some(*id),
            _ => None,
        });
        let blob = raw
            .and_then(|id| set.raw.get_mut(id.0))
            .ok_or_else(|| format!("cluster {c} has no raw block"))?;
        blob.bytes = e.block.clone();
        clusters.put_u32(at + CLUSTER_BLOCK_SIZE, e.block.len() as u32);
        clusters.put_u32(at + CLUSTER_SECTION_SIZE, e.section_size);
        clusters.put_u32(at + CLUSTER_RESOURCE_SIZE, e.resource_size);
        let entries: Vec<u8> = e.resources.iter().flat_map(|r| r.encode()).collect();
        clusters.fixups.retain(|f| f.offset as usize != at + CLUSTER_RESOURCES);
        clusters.bytes[at + CLUSTER_RESOURCES..at + CLUSTER_RESOURCES + 8].fill(0);
        if !entries.is_empty() {
            clusters.block((at + CLUSTER_RESOURCES) as u32, e.resources.len() as u32, Block::new(entries));
        }
        for o in ZEROED_INFO {
            clusters.put_u16(at + o, 0);
        }
    }
    if let Some(leaves) = child_mut(root, SBSP_LEAVES) {
        for leaf in leaves.bytes.chunks_exact_mut(8) {
            leaf[2..].fill(0);
        }
    }
    root.fixups.retain(|f| f.offset != SBSP_LEAF_REFERENCES);
    let at = SBSP_LEAF_REFERENCES as usize;
    root.bytes[at..at + 8].fill(0);
    Ok(())
}

/// The child of `block`'s tag block field at `offset`.
fn child_mut(block: &mut Block, offset: u32) -> Option<&mut Block> {
    block.fixups.iter_mut().find_map(|f| match &mut f.kind {
        FixupKind::Block { child, .. } if f.offset == offset => Some(child),
        _ => None,
    })
}

/// The limits a level's wide sections are held to: retail's, with the
/// vertices and indices a section may have raised as far as the largest
/// needs, and [`GUEST_PARTS`] parts a section.
pub fn limits(sections: &[WideSection]) -> GeoLimits {
    let r = GeoLimits::RETAIL;
    GeoLimits {
        section_vertices: sections.iter().map(|s| s.vertex_count).fold(r.section_vertices, u32::max),
        section_indices: sections
            .iter()
            .map(|s| s.indices.len() as u32)
            .fold(r.section_indices, u32::max),
        section_parts: GUEST_PARTS as u32,
        ..r
    }
}

/// Adds the `wgeo` tag `name` to `set`: the render block of `sections`
/// (every cluster's, then a none per instanced definition) under
/// [`limits`], naming scenario structure `slot`, with no collision or
/// path refs block (the guest keeps the structure's collision).
pub fn add_tag(set: &mut TagSet, name: &str, slot: u32, sections: &[WideSection]) -> Result<TagId, String> {
    let limits = limits(sections);
    for (i, s) in sections.iter().enumerate() {
        s.fits(&limits).map_err(|e| format!("section {i}: {e}"))?;
    }
    let render = wgeo::encode_render(sections);
    let size = u32::try_from(render.len()).map_err(|_| "the render block is past 4 GiB".to_string())?;
    let raw = set.add_raw(render, RAW_ALIGN);
    let mut root = wgeo::Root::new(limits, sections.len() as u32);
    root.structure = slot;
    root.render = wgeo::RawRef { offset: 0, size };
    let mut block = Block::new(root.encode());
    block.raw(wgeo::RAW[0].2 as u32, RawRef::Local(raw));
    set.add_group(FourCC(wgeo::GROUP), None, None);
    set.add_tag(FourCC(wgeo::GROUP), name, TagPayload::Built(block))
        .map_err(|e| format!("the wgeo tag: {e}"))
}

#[cfg(test)]
#[path = "wide_tests.rs"]
mod tests;
