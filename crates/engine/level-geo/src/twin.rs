//! A map's wide twin (docs/engine/wide-geometry.md, "What the guest keeps"
//! and "The twin"): the same map with each structure's render sections moved
//! into a `wgeo` tag's render block.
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
//!   section, clusters then definitions, each with its owner's
//!   opaque-vertex count, under [`GeoLimits::RETAIL`] with [`GUEST_PARTS`]
//!   parts a section.
//!
//! Given a [`CollisionWriter`] (this crate has no collision codec:
//! `sim-collision` depends on it; `h2 maps widen` passes
//! `sim_collision_bridge::wide_twin`), the twin carries the structure's
//! collision as well:
//!
//! - the `wgeo` collision block: the structure BSP and each instanced
//!   definition's, as the writer encodes them from the source `sbsp`;
//! - the `wgeo` path refs block: each structure surface's pathfinding ref,
//!   read from the `sbsp`'s pathfinding block ([`paths::retail_refs`]);
//!   none when the structure has no pathfinding block;
//! - the guest's collision emptied: the structure BSP's header (the one
//!   element of `sbsp+0x14`) and each definition's (`+0x70`) keep their
//!   place with every block count and pointer zero, so each address still
//!   names its wide BSP; the old MOPP (`+0x1e0`) and the second program
//!   (`+0x204`) are none. The arrays the headers and the old program named
//!   are zeroed;
//! - the writer's MOPP over the collidables keyed type 7, placed in those
//!   freed bytes (16-byte aligned, the smallest run it fits) and named by
//!   `+0x1e0`.
//!
//! The map is then built again, its checksum with it. A section that does
//! not decode is left out of both: its owner has no geometry in the twin,
//! as the native world builder leaves it out of the source's draws, and the
//! report names it.

use std::io::{Read, Seek};
use std::ops::Range;

use map::build::{Block, TagPayload, TagSet};
use map::{FourCC, Map, RawPointer, ResourceFile, TagId};
use tags::geometry::{RawSource, ResourceKind, TagView};
use tags::geometry_write::{SectionData, encode_section};
use tags::structure::{GeometryHeader, STRUCTURE_SECTION, StructureRender};

use crate::limits::GeoLimits;
use crate::paths;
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

/// In the `sbsp`: the collision BSP block (count; the pointer follows), one
/// header of [`BSP_HEADER`] bytes per element.
const COLLISION_BSPS: usize = 0x14;
/// A collision BSP header: eight blocks, each a count and a pointer, with
/// the strides `tags::collision::BSP_STRIDES`.
const BSP_HEADER: usize = 0x40;
/// The instanced geometry definitions (count; pointer), `0xc8` bytes each,
/// the definition's collision BSP header at `+0x70`.
const DEFINITIONS: usize = 0x138;
const DEFINITION: usize = 0xc8;
const DEFINITION_BSP: usize = 0x70;
/// The MOPP block (count in bytes; pointer), docs/formats/mopp/mopp.md.
const MOPP: usize = 0x1e0;
/// The second program (count; pointer), skipped when its count is not
/// above 0 (docs/formats/mopp/mopp.md, "Where it lives").
const SECOND_MOPP: usize = 0x204;
/// The alignment of the MOPP code object in guest memory.
const MOPP_ALIGN: usize = 16;

/// One structure's collision as the twin carries it, from a
/// [`CollisionWriter`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Collision {
    /// The `wgeo` collision block: the structure BSP, then each instanced
    /// definition's in index order (`sim_collision::bsp::wide::encode_collision`).
    pub block: Vec<u8>,
    /// The `sbsp+0x1e0` block: a MOPP code object over the structure's
    /// collidables, each keyed type 7 in `physics::order`
    /// (`mopp::build` over `StructureGeo::keyed_polygons`).
    pub mopp: Vec<u8>,
    /// Surfaces of the structure BSP (the block's BSP 0): the path refs
    /// block holds one ref each.
    pub surfaces: u32,
    /// Collidables in key order, and those with a polygon, which the MOPP
    /// keys.
    pub collidables: u32,
    pub keyed: u32,
    /// Surfaces whose breakable flag the writer cleared: a wide BSP holds
    /// no breakable surface (`Bsp::from_wide`), so they are solid.
    pub breakable: u32,
    /// Surfaces whose ring the guest decode could not read: in the block
    /// with no ring, keyed by no polygon.
    pub ringless: u32,
}

/// What writes a structure's collision for the twin. This crate has no
/// collision codec (`sim-collision` depends on it), so the caller hands
/// one in: `sim_collision_bridge::wide_twin` through `h2 maps widen`.
pub trait CollisionWriter {
    /// The collision of the structure whose `sbsp` payload is `sbsp`,
    /// starting at guest address `address`, under the twin's `limits`. An
    /// error names what was refused.
    fn write(&self, sbsp: &[u8], address: u32, limits: &GeoLimits) -> Result<Collision, Error>;
}

/// What the twin did with one structure's collision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CollisionTwin {
    pub block_bytes: usize,
    pub mopp_bytes: usize,
    /// The MOPP's guest address in the `sbsp`.
    pub mopp_address: u32,
    pub surfaces: u32,
    pub collidables: u32,
    pub keyed: u32,
    pub breakable: u32,
    pub ringless: u32,
    /// Refs in the path refs block; none when the structure has no
    /// pathfinding block and the twin writes no block.
    pub path_refs: Option<usize>,
}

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
    /// The collision the twin carries; none for a render twin (no
    /// [`CollisionWriter`]).
    pub collision: Option<CollisionTwin>,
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

/// The map's wide twin (module docs), with each structure's collision when
/// `collision` is given. Refused, naming the structure and the section, for
/// a map that already has a `wgeo` tag, a section whose block is in another
/// map file, a section of more than [`GUEST_PARTS`] parts, or a map the
/// builder cannot lay out again; with `collision`, for a collision the
/// writer refuses, an `sbsp` with other than one structure collision BSP,
/// a pathfinding or collision array outside the `sbsp`, or a MOPP the freed
/// bytes cannot hold.
pub fn write<R: Read + Seek>(map: &mut Map<R>, collision: Option<&dyn CollisionWriter>) -> Result<Twin, Error> {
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
        // From the source's bytes, before the twin cuts anything.
        let written = match collision {
            Some(w) => Some(
                w.write(&sbsp.bytes, location.address, &limits)
                    .map_err(|e| format!("{what}: the collision: {e}"))?,
            ),
            None => None,
        };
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
            collision: None,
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
            let w = WideSection::from_retail(&section).with_opaque_vertices(header.info.unknown_0c.into());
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

        // The collision: the path refs read, then the guest's emptied and the
        // type 7 program put in the bytes it freed.
        let refs = match &written {
            Some(c) => {
                let refs = paths::retail_refs(&sbsp.bytes, location.address, c.surfaces).map_err(|e| format!("{what}: {e}"))?;
                let mopp_address = empty_guest_collision(&mut sbsp, structure.instance_definitions.len(), &c.mopp)?;
                out.collision = Some(CollisionTwin {
                    block_bytes: c.block.len(),
                    mopp_bytes: c.mopp.len(),
                    mopp_address,
                    surfaces: c.surfaces,
                    collidables: c.collidables,
                    keyed: c.keyed,
                    breakable: c.breakable,
                    ringless: c.ringless,
                    path_refs: refs.as_ref().map(Vec::len),
                });
                refs
            }
            None => None,
        };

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
        let mut placed = vec![(wgeo::RAW[0].2, raw)];
        if let Some(c) = written {
            let size = u32::try_from(c.block.len()).map_err(|_| format!("{what}: the collision block is past 4 GiB"))?;
            placed.push((wgeo::RAW[1].2, set.add_raw(c.block, RAW_ALIGN)));
            root.collision = wgeo::RawRef { offset: 0, size };
            if let Some(refs) = &refs {
                let bytes = paths::encode(refs);
                let size = u32::try_from(bytes.len()).map_err(|_| format!("{what}: the path refs block is past 4 GiB"))?;
                placed.push((wgeo::RAW[2].2, set.add_raw(bytes, RAW_ALIGN)));
                root.path_refs = wgeo::RawRef { offset: 0, size };
            }
        }
        let mut block = Block::new(root.encode());
        for (at, raw) in placed {
            block.raw(at as u32, map::build::RawRef::Local(raw));
        }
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

/// The guest's collision emptied and `mopp` put in the bytes it freed
/// (module docs); the program's guest address. The structure's one
/// collision BSP header (`+0x14`) and each of the `definitions`' (`+0x70`)
/// keep their place with every block count and pointer zero; the old
/// program (`+0x1e0`) and the second (`+0x204`) are none. Every array the
/// headers and the old program named is zeroed, and `mopp` goes in the
/// smallest run of those bytes that holds it on a [`MOPP_ALIGN`] guest
/// address. Refused, naming it, for other than one structure collision BSP,
/// an array outside the `sbsp`, or a program no run holds.
fn empty_guest_collision(sbsp: &mut Payload, definitions: usize, mopp: &[u8]) -> Result<u32, Error> {
    let what = sbsp.what.clone();
    let count = u32_at(&sbsp.bytes, COLLISION_BSPS);
    if count != 1 {
        return Err(format!("{what}: the sbsp has {count} structure collision BSPs; a twin's collision block holds one").into());
    }
    let mut headers = vec![sbsp.element(COLLISION_BSPS, 0, BSP_HEADER)?];
    for d in 0..definitions {
        headers.push(sbsp.element(DEFINITIONS, d, DEFINITION)? + DEFINITION_BSP);
    }
    let mut freed: Vec<Range<usize>> = Vec::new();
    let mut free = |sbsp: &mut Payload, field: usize, stride: usize, name: &str| -> Result<(), Error> {
        let n = u32_at(&sbsp.bytes, field) as usize;
        if n > 0 {
            let len = n
                .checked_mul(stride)
                .ok_or_else(|| format!("{what}: {name}: {n} elements are past 4 GiB"))?;
            let at = sbsp.at(u32_at(&sbsp.bytes, field + 4), len)?;
            freed.push(at..at + len);
        }
        sbsp.put32(field, 0);
        sbsp.put32(field + 4, 0);
        Ok(())
    };
    for (i, &h) in headers.iter().enumerate() {
        let name = match i {
            0 => "the structure collision BSP".to_owned(),
            d => format!("instanced definition {}'s collision BSP", d - 1),
        };
        for (k, &stride) in tags::collision::BSP_STRIDES.iter().enumerate() {
            free(sbsp, h + 8 * k, stride, &name)?;
        }
    }
    free(sbsp, MOPP, 1, "the MOPP")?;
    // The second program's bytes stay: only its reference goes.
    sbsp.put32(SECOND_MOPP, 0);
    sbsp.put32(SECOND_MOPP + 4, 0);
    for r in &freed {
        sbsp.bytes[r.clone()].fill(0);
    }
    freed.sort_by_key(|r| r.start);
    let mut runs: Vec<Range<usize>> = Vec::new();
    for r in freed {
        match runs.last_mut() {
            Some(last) if r.start <= last.end => last.end = last.end.max(r.end),
            _ => runs.push(r),
        }
    }
    let base = sbsp.address as usize;
    let need = mopp.len();
    let best = runs
        .iter()
        .filter_map(|r| {
            let start = (base + r.start).next_multiple_of(MOPP_ALIGN) - base;
            (start.checked_add(need)? <= r.end).then_some((r.end - r.start, start))
        })
        .min();
    let Some((_, start)) = best else {
        let total: usize = runs.iter().map(|r| r.len()).sum();
        let longest = runs.iter().map(|r| r.len()).max().unwrap_or(0);
        return Err(format!(
            "{what}: the type 7 MOPP ({need} bytes) has no room in the sbsp: the freed collision arrays and old program are {total} bytes, the longest run {longest}"
        )
        .into());
    };
    sbsp.bytes[start..start + need].copy_from_slice(mopp);
    let address = sbsp.address + start as u32;
    sbsp.put32(MOPP, need as u32);
    sbsp.put32(MOPP + 4, address);
    Ok(address)
}

#[cfg(test)]
#[path = "twin_tests.rs"]
mod tests;
