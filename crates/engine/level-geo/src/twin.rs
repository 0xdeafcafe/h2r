//! A map's wide twin (docs/engine/wide-geometry.md, "What the guest keeps"
//! and "Verification", "Render twin"): the same map with each structure's
//! render sections moved into a `wgeo` tag's render block.
//!
//! [`write`] decomposes the map ([`TagSet::from_map`], every tag pinned
//! where it was) and, per scenario structure slot:
//!
//! - decodes each cluster's and instanced definition's section as the disc
//!   `sbsp` has it and widens it ([`WideSection::from_retail`]);
//! - writes the section's raw block again in its own place, cut to its part
//!   table: the `0x48`-byte records with every index and subpart range zero,
//!   and the resources that name a part (visibility); no subparts, indices,
//!   descriptors or vertices. The rest of the old block is zeroed, the block
//!   info and resource table say the new sizes, and the section info's
//!   vertex, triangle and subpart counts are zero;
//! - writes the leaf triangle runs empty: each leaf (`sbsp+0x2c`) keeps its
//!   cluster with a run of no triangles, the surface references (`+0x4c`)
//!   and each definition's leaves and references (`+0xb8`, `+0xc0`) have no
//!   elements;
//! - adds a `wgeo` tag whose root names the slot, its render block every
//!   section, clusters then definitions, under [`GeoLimits::RETAIL`] with
//!   [`GUEST_PARTS`] parts a section.
//!
//! The map is then built again, its checksum with it. A section that does
//! not decode is left out of both: its owner has no geometry in the twin,
//! as the native world builder leaves it out of the source's draws, and the
//! report names it.

use std::io::{Read, Seek};

use map::build::{Block, TagPayload, TagSet};
use map::{FourCC, Map, RawPointer, ResourceFile, TagId};
use tags::geometry::{RawSource, ResourceKind, TagView};
use tags::geometry_write::{SectionData, encode_section};
use tags::structure::{GeometryHeader, STRUCTURE_SECTION, StructureRender};

use crate::limits::GeoLimits;
use crate::render::WideSection;
use crate::store::{Error, GUEST_PARTS, owner_name, scenario_bsps};
use crate::wgeo;

/// File alignment of the render block (local raw resources are at least
/// `0x200`-aligned, docs/formats/map/map-builder.md).
const RAW_ALIGN: u32 = 0x200;
/// The map header's length: the pinned prefix starts after it.
const HEADER: u64 = 0x800;

/// The section fields a cut section drops: subparts, indices and the
/// vertex descriptors (`STRUCTURE_SECTION`).
const DROPPED_BLOCKS: [u16; 3] = [8, 0x20, 0x38];
/// Section info `u16` counts a cut section zeroes: vertices, triangles,
/// shadow-casting triangles, opaque vertices, shadow-casting rigid
/// triangles, subparts (`geometry_edit`'s `Grown::structure_info`).
const ZEROED_INFO: [usize; 6] = [0, 2, 6, 0xc, 0x12, 0x24];
/// Section info `u16` counts an owner with no geometry zeroes too: parts,
/// shadow-casting parts, opaque-and-decal parts.
const ZEROED_INFO_PARTS: [usize; 3] = [4, 8, 0xe];
/// A part element's index and subpart ranges: first index, index count,
/// first subpart, subpart count.
const PART_RANGES: std::ops::Range<usize> = 6..0xe;
/// The section info's length; the block info follows it.
const INFO: usize = 0x28;

/// One structure of the twin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructureTwin {
    /// The scenario structure slot.
    pub slot: usize,
    pub bsp: TagId,
    /// Sections in the render block (clusters plus definitions).
    pub sections: usize,
    pub vertices: u64,
    pub indices: u64,
    pub render_bytes: usize,
    /// Owners whose section did not decode, with why: no geometry in the
    /// twin.
    pub undecoded: Vec<String>,
}

/// A written twin: the map file's bytes and what moved.
#[derive(Clone, Debug)]
pub struct Twin {
    pub bytes: Vec<u8>,
    /// The checksum written at header `+0x2d0`.
    pub checksum: u32,
    pub structures: Vec<StructureTwin>,
}

/// Raw blocks of the map's own file; another map file's are refused.
struct Local<'a, R>(&'a mut Map<R>);

impl<R: Read + Seek> RawSource for Local<'_, R> {
    fn read_raw(&mut self, pointer: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        if pointer.file != ResourceFile::Local {
            return Err(tags::Error::MissingResource(pointer.file));
        }
        Ok(self.0.read_file_range(pointer.offset.into(), size.into())?)
    }
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The tag's bytes, at its address, with checked writes.
struct Payload {
    bytes: Vec<u8>,
    address: u32,
    what: String,
}

impl Payload {
    /// The offset of `address`, `len` bytes of it inside the payload.
    fn at(&self, address: u32, len: usize) -> Result<usize, Error> {
        address
            .checked_sub(self.address)
            .map(|o| o as usize)
            .filter(|o| o.checked_add(len).is_some_and(|end| end <= self.bytes.len()))
            .ok_or_else(|| format!("{}: {len} bytes at {address:#010x} are outside the sbsp", self.what).into())
    }

    fn put16(&mut self, at: usize, v: u16) {
        self.bytes[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }

    fn put32(&mut self, at: usize, v: u32) {
        self.bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// The `index`th element (`stride` bytes) of the block whose count and
    /// pointer are at `field`.
    fn element(&self, field: usize, index: usize, stride: usize) -> Result<usize, Error> {
        let pointer = u32_at(&self.bytes, field + 4);
        let address = pointer
            .checked_add(u32::try_from(index * stride).map_err(|_| "a block past 4 GiB")?)
            .ok_or("a block past 4 GiB")?;
        self.at(address, stride)
    }
}

/// The pinned prefix's bytes at file offset `offset`, `len` of them.
fn prefix<'a>(set: &'a mut TagSet, offset: u64, len: usize, what: &str) -> Result<&'a mut [u8], Error> {
    let file = &mut set.pinned.as_mut().ok_or("the set is not pinned")?.file;
    let Some(start) = offset
        .checked_sub(HEADER)
        .map(|o| o as usize)
        .filter(|o| o.checked_add(len).is_some_and(|end| end <= file.len()))
    else {
        return Err(format!("{what}: {len} bytes at file {offset:#x} are outside the map's prefix").into());
    };
    Ok(&mut file[start..start + len])
}

/// The map's wide twin (module docs). Refused, naming the structure and the
/// section, for a map that already has a `wgeo` tag, a section whose block
/// is in another map file, a section of more than [`GUEST_PARTS`] parts, or
/// a map the builder cannot lay out again.
pub fn write<R: Read + Seek>(map: &mut Map<R>) -> Result<Twin, Error> {
    let name = map.header().name.clone();
    if map.tags().iter().any(|t| t.group.0 == wgeo::GROUP) {
        return Err(format!("map {name} already has a wgeo tag").into());
    }
    let bsps = scenario_bsps(map)?;
    if bsps.is_empty() {
        return Err(format!("map {name} has no structure").into());
    }
    let metadata = map.metadata_space();
    let mut set = TagSet::from_map(map).map_err(|e| format!("map {name}: {e}"))?;
    set.add_group(FourCC(wgeo::GROUP), None, None);
    // A new tag's index entry costs the group table's move, not the entries'.
    set.relocate_groups = true;
    let limits = GeoLimits {
        section_parts: GUEST_PARTS as u32,
        ..GeoLimits::RETAIL
    };
    let mut structures = Vec::with_capacity(bsps.len());
    for (slot, &bsp) in bsps.iter().enumerate() {
        let what = format!("map {name} structure {slot}");
        let tag = map.tag(bsp).map_err(|e| format!("{what}: {e}"))?.clone();
        let location = tag.location.ok_or_else(|| format!("{what}: the sbsp has no payload"))?;
        let mut sbsp = Payload {
            bytes: map.read_tag_bytes(bsp)?,
            address: location.address,
            what: what.clone(),
        };
        let structure = StructureRender::decode(bsp, &TagView::new(&sbsp.bytes, location.address))
            .map_err(|e| format!("{what}: the sbsp does not read ({e})"))?;
        let materials = Some(structure.material_count as usize);
        let clusters = structure.clusters.len();
        let owners: Vec<(usize, &GeometryHeader)> = (0..clusters)
            .map(|i| sbsp.element(0x9c, i, 0xb0))
            .chain((0..structure.instance_definitions.len()).map(|i| sbsp.element(0x138, i, 0xc8)))
            .zip(
                structure
                    .clusters
                    .iter()
                    .map(|c| &c.geometry)
                    .chain(structure.instance_definitions.iter().map(|d| &d.geometry)),
            )
            .map(|(at, header)| at.map(|at| (at, header)))
            .collect::<Result<_, _>>()?;
        let mut out = StructureTwin {
            slot,
            bsp,
            sections: owners.len(),
            vertices: 0,
            indices: 0,
            render_bytes: 0,
            undecoded: Vec::new(),
        };
        let mut wide = Vec::with_capacity(owners.len());
        for (i, (record, header)) in owners.into_iter().enumerate() {
            let owner = format!("{what} {}", owner_name(clusters, i));
            let Some(pointer) = header.block.block else {
                wide.push(WideSection::none());
                continue;
            };
            if pointer.file != ResourceFile::Local {
                return Err(format!("{owner}: its section is in another map file ({:?})", pointer.file).into());
            }
            let section = match header.load(&mut Local(&mut *map), materials) {
                Ok(Some(s)) => s,
                Ok(None) => {
                    wide.push(WideSection::none());
                    continue;
                }
                Err(e) => {
                    out.undecoded.push(format!("{owner}: {e}"));
                    wide.push(WideSection::none());
                    no_geometry(&mut sbsp, record)?;
                    continue;
                }
            };
            if section.parts.len() > GUEST_PARTS {
                return Err(format!(
                    "{owner}: {} parts, past the {GUEST_PARTS} a guest layer item names by a byte",
                    section.parts.len()
                )
                .into());
            }
            let w = WideSection::from_retail(&section);
            w.fits(&limits).map_err(|e| format!("{owner}: {e}"))?;
            out.vertices += u64::from(w.vertex_count);
            out.indices += w.indices.len() as u64;
            wide.push(w);

            // The part table, in its block's place.
            let mut data = SectionData::from_block(section.block());
            data.resources.retain(|r| {
                r.kind != ResourceKind::VertexBuffer
                    && !(r.kind == ResourceKind::Block && DROPPED_BLOCKS.contains(&r.field))
            });
            let stride = usize::from(STRUCTURE_SECTION.part_stride);
            if let Some(parts) = STRUCTURE_SECTION.parts.and_then(|f| data.resource_mut(ResourceKind::Block, f, 0)) {
                for part in parts.chunks_exact_mut(stride) {
                    part[PART_RANGES].fill(0);
                }
            }
            for field in DROPPED_BLOCKS {
                let f = usize::from(field);
                data.section[f..f + 8].fill(0);
            }
            let e = encode_section(&STRUCTURE_SECTION, &data).map_err(|e| format!("{owner}: the part table does not encode ({e})"))?;
            let old = header.block.block_size as usize;
            if e.block.len() > old {
                return Err(format!("{owner}: the part table ({} bytes) is longer than its block ({old})", e.block.len()).into());
            }
            let bytes = prefix(&mut set, pointer.offset.into(), old, &owner)?;
            bytes[..e.block.len()].copy_from_slice(&e.block);
            bytes[e.block.len()..].fill(0);
            let info = record + INFO;
            sbsp.put32(info + 4, e.block.len() as u32);
            sbsp.put32(info + 8, e.section_size);
            sbsp.put32(info + 0xc, e.resource_size);
            let old_entries = header.block.resources.len();
            let table = sbsp.at(u32_at(&sbsp.bytes, info + 0x14), old_entries * 16)?;
            sbsp.put32(info + 0x10, e.resources.len() as u32);
            let entries: Vec<u8> = e.resources.iter().flat_map(|r| r.encode()).collect();
            sbsp.bytes[table..table + old_entries * 16].fill(0);
            sbsp.bytes[table..table + entries.len()].copy_from_slice(&entries);
            for at in ZEROED_INFO {
                sbsp.put16(record + at, 0);
            }
        }
        empty_leaf_runs(&mut sbsp, structure.instance_definitions.len())?;

        // The sbsp's bytes back where they were.
        if Some(location.space) == metadata {
            match set.tag_mut(bsp).map(|t| &mut t.payload) {
                Some(TagPayload::Pinned { bytes, .. }) if bytes.len() == sbsp.bytes.len() => bytes.copy_from_slice(&sbsp.bytes),
                _ => return Err(format!("{what}: the sbsp is not pinned in the metadata").into()),
            }
        } else {
            let at = location.file_offset()?;
            prefix(&mut set, at, sbsp.bytes.len(), &what)?.copy_from_slice(&sbsp.bytes);
        }

        let render = wgeo::encode_render(&wide);
        out.render_bytes = render.len();
        let size = u32::try_from(render.len()).map_err(|_| format!("{what}: the render block is past 4 GiB"))?;
        let raw = set.add_raw(render, RAW_ALIGN);
        let mut root = wgeo::Root::new(limits, wide.len() as u32);
        root.structure = slot as u32;
        root.render = wgeo::RawRef { offset: 0, size };
        let render_raw = wgeo::RAW[0].2 as u32;
        let mut block = Block::new(root.encode());
        block.raw(render_raw, map::build::RawRef::Local(raw));
        let tag_name = tag.name.clone().unwrap_or_else(|| format!("structure_{slot}"));
        set.add_tag(FourCC(wgeo::GROUP), &tag_name, TagPayload::Built(block))
            .map_err(|e| format!("{what}: the wgeo tag: {e}"))?;
        structures.push(out);
    }
    let (bytes, layout) = set.build().map_err(|e| format!("map {name}: the twin does not build ({e})"))?;
    Ok(Twin {
        bytes,
        checksum: layout.checksum,
        structures,
    })
}

/// An owner whose section did not decode: no block, no resources, every
/// section info count zero.
fn no_geometry(sbsp: &mut Payload, record: usize) -> Result<(), Error> {
    let info = record + INFO;
    for at in ZEROED_INFO.into_iter().chain(ZEROED_INFO_PARTS) {
        sbsp.put16(record + at, 0);
    }
    for (at, v) in [(0, u32::MAX), (4, 0), (8, 0), (0xc, 0), (0x10, 0), (0x18, u32::MAX)] {
        sbsp.put32(info + at, v);
    }
    Ok(())
}

/// The leaf triangle runs written empty: every structure leaf (`+0x2c`, 8
/// bytes: cluster, run count, first reference) keeps its cluster, which the
/// listener's ambience reads, with a run of none; the surface references
/// (`+0x4c`) and each definition's leaves (`+0xb8`) and references
/// (`+0xc0`) have no elements. The lightmap sample under an object reads a
/// structure run's count (`sim_lightmap::object::ray`) and a definition's
/// leaf count, so a hit resolves no triangle and reads no section.
fn empty_leaf_runs(sbsp: &mut Payload, definitions: usize) -> Result<(), Error> {
    let leaves = u32_at(&sbsp.bytes, 0x2c) as usize;
    for j in 0..leaves {
        let at = sbsp.element(0x2c, j, 8)?;
        sbsp.bytes[at + 2..at + 8].fill(0);
    }
    sbsp.put32(0x4c, 0);
    for d in 0..definitions {
        let at = sbsp.element(0x138, d, 0xc8)?;
        sbsp.put32(at + 0xb8, 0);
        sbsp.put32(at + 0xc0, 0);
    }
    Ok(())
}

#[cfg(test)]
#[path = "twin_tests.rs"]
mod tests;
