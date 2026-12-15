//! The wide twin over an invented map: one structure in a BSP region with
//! two clusters (the second with no geometry) and one instanced
//! definition, each section a raw block of this map. Every byte is made up
//! here.

use std::io::Cursor;

use map::build::{Block, BspField, FixupKind, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, RawPointer, ResourceFile, TagId};
use tags::geometry::{BlockResource, RawSource, ResourceKind, Section, TagView};
use tags::geometry_write::{ResourceData, SectionData, encode_section};
use tags::structure::{STRUCTURE_SECTION, StructureRender};

use super::write;
use crate::render::WideSection;
use crate::store::{StructureSections, render_block, structure_geo};
use crate::wgeo;

/// Raw blocks of one map file held in memory.
struct Bytes<'a>(&'a [u8]);

impl RawSource for Bytes<'_> {
    fn read_raw(&mut self, pointer: RawPointer, size: u32) -> tags::Result<Vec<u8>> {
        assert_eq!(pointer.file, ResourceFile::Local);
        let at = pointer.offset as usize;
        Ok(self.0[at..at + size as usize].to_vec())
    }
}

fn b16(v: &[u16]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

fn floats(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_le_bytes()).collect()
}

/// A part element: kind 2, a triangle list of material 0, its ranges.
fn part(first: u16, count: u16, first_subpart: u16) -> Vec<u8> {
    let mut p: Vec<u8> = (0..0x48u8).map(|i| i ^ 0x5a).collect();
    for (at, v) in [(0, 2u16), (2, 0xb), (4, 0), (6, first), (8, count), (0xa, first_subpart), (0xc, 1)] {
        p[at..at + 2].copy_from_slice(&v.to_le_bytes());
    }
    p
}

fn resource(kind: ResourceKind, field: u16, secondary: u16, bytes: Vec<u8>) -> ResourceData {
    ResourceData { kind, unknown_1: 2, field, secondary, declared_size: bytes.len() as u32, bytes: Some(bytes) }
}

/// A section of four vertices at `x`: two list parts (two triangles, one
/// triangle), positions and texture coordinates.
fn section(x: f32) -> (Vec<u8>, Vec<u8>) {
    let positions = floats(&[x, 0.0, 0.0, x + 2.0, 0.0, 0.0, x, 2.0, 0.0, x + 2.0, 2.0, 0.0]);
    let uvs = floats(&[0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0]);
    let mut descriptors = vec![0u8; 0x40];
    descriptors[0..2].copy_from_slice(&[0x01, 12]);
    descriptors[0x20..0x22].copy_from_slice(&[0x18, 8]);
    let data = SectionData::new(
        vec![0; STRUCTURE_SECTION.section_size as usize],
        vec![
            resource(ResourceKind::Block, 0, 0x48, [part(0, 6, 0), part(6, 3, 1)].concat()),
            resource(ResourceKind::Block, 8, 8, b16(&[0, 6, 0xffff, 0, 6, 3, 0xffff, 1])),
            resource(ResourceKind::Block, 0x20, 2, b16(&[0, 1, 2, 1, 3, 2, 0, 1, 3])),
            resource(ResourceKind::Block, 0x38, 0x20, descriptors),
            resource(ResourceKind::VertexBuffer, 0x38, 0, positions),
            resource(ResourceKind::VertexBuffer, 0x38, 1, uvs),
        ],
    );
    let e = encode_section(&STRUCTURE_SECTION, &data).unwrap();
    let table = e.resources.iter().flat_map(BlockResource::encode).collect();
    (e.block, table)
}

/// A geometry record (`len` bytes) whose block is raw resource `raw`, or
/// none.
fn geometry(len: usize, owner: TagId, block: Option<(RawRef, usize, Vec<u8>)>) -> Block {
    let mut r = Block::zeroed(len);
    let info = 0x28;
    match block {
        Some((raw, size, table)) => {
            r.put_u16(0, 4).put_u16(2, 3).put_u16(4, 2).put_u16(0xc, 4);
            r.put_u32(info + 4, size as u32)
                .put_u32(info + 8, 0x44)
                .put_u32(info + 0xc, (size - 0x44 - 12) as u32)
                .put_u16(info + 0x1c, 0x24)
                .put_u32(info + 0x20, u32::MAX);
            r.bytes[info + 0x1f] = 1;
            let count = (table.len() / 16) as u32;
            r.raw(info as u32, raw).block(info as u32 + 0x10, count, Block::new(table)).tag_id(info as u32 + 0x18, owner);
        }
        None => {
            r.put_u32(info, u32::MAX).put_u32(info + 0x18, u32::MAX).put_u32(info + 0x20, u32::MAX);
        }
    }
    r
}

/// The invented map, and its structure's tag.
fn invented() -> (Vec<u8>, TagId) {
    let mut set = TagSet::new(CacheType::Multiplayer, "twin", r"invented\twin");
    for g in [b"scnr", b"sbsp"] {
        set.add_group(FourCC(*g), None, None);
    }
    let scenario = set.add_tag(FourCC(*b"scnr"), r"invented\twin", TagPayload::Empty).unwrap();
    set.scenario = scenario;
    let bsp = set.add_tag(FourCC(*b"sbsp"), r"invented\twin_bsp", TagPayload::Empty).unwrap();
    let (a, a_table) = section(0.0);
    let (b, b_table) = section(10.0);
    let (a_len, b_len) = (a.len(), b.len());
    let a = set.add_raw(a, 0x200);
    let b = set.add_raw(b, 0x200);

    let mut root = Block::zeroed(0x200);
    root.put_u32(8, 0x00c0_ffee);
    // Two leaves of cluster 0 with runs of one and two triangles, three
    // surface references.
    let mut leaves = Block::zeroed(16);
    leaves.put_u16(2, 1).put_u32(4, 0).put_u16(10, 2).put_u32(12, 1);
    root.block(0x2c, 2, leaves).block(0x4c, 3, Block::new(vec![0x77; 24]));
    // The first cluster's record and fixups, the second's bytes after them.
    let mut c = geometry(0xb0, bsp, Some((RawRef::Local(a), a_len, a_table)));
    c.bytes.extend(geometry(0xb0, bsp, None).bytes);
    root.block(0x9c, 2, c);
    root.put_u32(0xa4, 1);
    let mut d = geometry(0xc8, bsp, Some((RawRef::Local(b), b_len, b_table)));
    d.block(0xb8, 1, Block::new(vec![0, 0, 1, 0, 0, 0, 0, 0])).block(0xc0, 1, Block::new(vec![0x66; 8]));
    root.block(0x138, 1, d);
    set.tag_mut(bsp).unwrap().payload = TagPayload::Built(root);
    let region = set.add_bsp(bsp, None);

    let mut descriptor = Block::zeroed(0x44);
    for (offset, field) in [(0, BspField::FileOffset), (4, BspField::Size), (8, BspField::Address)] {
        descriptor.fixup(offset, FixupKind::Bsp { section: region, field });
    }
    descriptor.tag_id(0x14, bsp).tag_id(0x1c, TagId::NULL);
    let mut scnr = Block::zeroed(0x3e0);
    scnr.block(0x210, 1, descriptor);
    set.tag_mut(scenario).unwrap().payload = TagPayload::Built(scnr);
    (set.build().unwrap().0, bsp)
}

/// Each owner's section as the map holds it: clusters, then definitions.
fn sections(bytes: &[u8], bsp: TagId) -> Vec<Option<Section>> {
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let s = StructureRender::read(&mut map, bsp).unwrap();
    let mut raw = Bytes(bytes);
    s.clusters
        .iter()
        .map(|c| &c.geometry)
        .chain(s.instance_definitions.iter().map(|d| &d.geometry))
        .map(|h| h.load(&mut raw, Some(1)).unwrap())
        .collect()
}

#[test]
fn the_twin_moves_every_section_into_its_wgeo_tag() {
    let (source, bsp) = invented();
    let before = sections(&source, bsp);
    assert!(before[0].is_some() && before[1].is_none() && before[2].is_some());

    let twin = write(&mut Map::from_reader(Cursor::new(&source[..])).unwrap()).unwrap();
    assert_eq!(twin.structures.len(), 1);
    let s = &twin.structures[0];
    assert_eq!((s.slot, s.bsp, s.sections, s.vertices, s.indices), (0, bsp, 3, 8, 18));
    assert!(s.undecoded.is_empty());

    // The file reads, its checksum holds, and it has one wgeo tag.
    let mut map = Map::from_reader(Cursor::new(&twin.bytes[..])).unwrap();
    map.validate_checksum().unwrap();
    assert_eq!(map.header().checksum, twin.checksum);
    let wgeo_tags: Vec<_> = map.tags().iter().filter(|t| t.group.0 == wgeo::GROUP).cloned().collect();
    assert_eq!(wgeo_tags.len(), 1);
    let loc = wgeo_tags[0].location.unwrap();
    let root_bytes = map.read_tag_bytes(wgeo_tags[0].id).unwrap();
    let root = wgeo::Root::decode(TagView::new(&root_bytes, loc.address).at(0, wgeo::SIZE).unwrap()).unwrap();
    assert_eq!((root.structure, root.section_count, root.limits.section_parts), (0, 3, 256));

    // The wgeo decodes to the source's sections, widened.
    let mut raw = Bytes(&twin.bytes);
    let geo = structure_geo(&mut map, &mut raw, bsp).unwrap().expect("the structure is wide");
    let want: Vec<WideSection> = before
        .iter()
        .map(|s| s.as_ref().map_or_else(WideSection::none, WideSection::from_retail))
        .collect();
    assert_eq!(geo.sections, want);

    // The sbsp keeps each part table, its ranges zero, and no vertices or
    // indices; an owner with no geometry still has none.
    let after = sections(&twin.bytes, bsp);
    assert!(after[1].is_none());
    for (i, (b, a)) in before.iter().zip(&after).enumerate() {
        let (Some(b), Some(a)) = (b, a) else { continue };
        assert_eq!((a.vertex_count(), a.indices.len(), a.subparts.len()), (0, 0, 0), "section {i}");
        assert_eq!(a.parts.len(), b.parts.len(), "section {i}");
        for (p, q) in a.parts.iter().zip(&b.parts) {
            assert_eq!((p.first_index, p.index_count, p.first_subpart, p.subpart_count), (0, 0, 0, 0));
            assert_eq!((p.kind, p.flags, p.material), (q.kind, q.flags, q.material));
            assert_eq!(p.raw[..6], q.raw[..6]);
            assert_eq!(p.raw[0xe..], q.raw[0xe..]);
        }
    }

    // The leaf runs are empty; each leaf keeps its cluster.
    let tag = map.tag(bsp).unwrap().clone();
    let at = tag.location.unwrap().address;
    let b = map.read_tag_bytes(bsp).unwrap();
    let word = |o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
    let off = |address: u32| (address - at) as usize;
    assert_eq!(word(0x2c), 2);
    let leaves = off(word(0x30));
    assert_eq!(b[leaves..leaves + 16], [0; 16]);
    assert_eq!(word(0x4c), 0);
    let d = off(word(0x13c));
    assert_eq!((word(d + 0xb8), word(d + 0xc0)), (0, 0));

    // A reader of the map file takes the store's sections, in retail form.
    let mut raw = Bytes(&twin.bytes);
    let read = StructureSections::read(&mut map, &mut raw, bsp).unwrap();
    let structure = StructureRender::read(&mut map, bsp).unwrap();
    let c = read.cluster(0, &structure.clusters[0].geometry, &mut raw, Some(1)).unwrap().unwrap();
    let first = before[0].as_ref().unwrap();
    assert_eq!((c.indices.clone(), c.vertex_count()), (first.indices.clone(), first.vertex_count()));
    assert!(read.cluster(1, &structure.clusters[1].geometry, &mut raw, Some(1)).unwrap().is_none());
    let d = read.definition(0, &structure.instance_definitions[0].geometry, &mut raw, Some(1)).unwrap().unwrap();
    assert_eq!(d.indices, before[2].as_ref().unwrap().indices);
    // The same reads through a store already held.
    let held = StructureSections::from_wide(geo.clone(), structure.clusters.len());
    let mut nothing = Bytes(&[]);
    let h = held.definition(0, &structure.instance_definitions[0].geometry, &mut nothing, Some(1)).unwrap().unwrap();
    assert_eq!(h.indices, d.indices);
    assert_eq!(read.opaque_vertices(&structure.instance_definitions[0].geometry), None);

    // The twin's structure is wide and names its render block; the source's is not.
    let (pointer, size) = render_block(&mut map, bsp).unwrap().expect("a render block");
    assert_eq!((pointer.file, size > 0), (ResourceFile::Local, true));
    let mut source_map = Map::from_reader(Cursor::new(&source[..])).unwrap();
    assert_eq!(render_block(&mut source_map, bsp).unwrap(), None);
    let retail = StructureSections::read(&mut source_map, &mut Bytes(&source), bsp).unwrap();
    let source_structure = StructureRender::read(&mut source_map, bsp).unwrap();
    let header = &source_structure.instance_definitions[0].geometry;
    assert_eq!(retail.opaque_vertices(header), Some(usize::from(header.info.unknown_0c)));

    // A twin is not twinned again.
    let e = write(&mut map).unwrap_err();
    assert_eq!(e.to_string(), "map twin already has a wgeo tag");
}
