//! The wide twin over an invented map: one structure in a BSP region with
//! two clusters (the second with no geometry) and one instanced
//! definition, each section a raw block of this map, with a structure
//! collision BSP header, a definition's, a pathfinding block, a MOPP and a
//! second program. Every byte is made up here; the collision writer is a
//! stand-in (the real one, `sim_collision_bridge::wide_twin`, is tested
//! there and on the disc).

use std::io::Cursor;

use map::build::{Block, BspField, FixupKind, RawRef, TagPayload, TagSet};
use map::{CacheType, FourCC, Map, RawPointer, ResourceFile, TagId};
use tags::geometry::{BlockResource, RawSource, ResourceKind, Section, TagView};
use tags::geometry_write::{ResourceData, SectionData, encode_section};
use tags::structure::{STRUCTURE_SECTION, StructureRender};

use super::{Collision, CollisionTwin, CollisionWriter, write};
use crate::limits::GeoLimits;
use crate::paths;
use crate::render::WideSection;
use crate::store::{Error, StructureSections, render_block, structure_geo};
use crate::wgeo;
use crate::wide_bsp::{WideBsp, WidePlacement};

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

    let mut root = Block::zeroed(0x290);
    root.put_u32(8, 0x00c0_ffee);
    // The structure collision BSP: three surfaces, four edges, six vertices
    // (header blocks 5, 6, 7); the other blocks empty.
    let mut header = Block::zeroed(0x40);
    header
        .block(8 * 5, 3, Block::new(vec![0x11; 3 * 8]))
        .block(8 * 6, 4, Block::new(vec![0x22; 4 * 12]))
        .block(8 * 7, 6, Block::new(vec![0x33; 6 * 16]));
    root.block(0x14, 1, header);
    // The pathfinding block: refs for the first two of the three surfaces.
    let mut pf = Block::zeroed(0x48);
    pf.block(0x10, 2, Block::new([9u32, 0x8000_0001].iter().flat_map(|r| r.to_le_bytes()).collect()));
    root.block(0xc4, 1, pf);
    // The old program and the second.
    root.block(0x1e0, 0x20, Block::new(vec![0x55; 0x20]));
    root.block(0x204, 0x10, Block::new(vec![0x99; 0x10]));
    // Two leaves of cluster 0 with runs of one and two triangles, three
    // surface references (first index, triangle word, no node: the BSP
    // has no nodes).
    let entries = |e: &[(u16, u16)]| -> Vec<u8> {
        e.iter().flat_map(|&(first, word)| [first.to_le_bytes(), word.to_le_bytes()].concat().into_iter().chain(u32::MAX.to_le_bytes())).collect()
    };
    let mut leaves = Block::zeroed(16);
    leaves.put_u16(2, 1).put_u32(4, 0).put_u16(10, 2).put_u32(12, 1);
    root.block(0x2c, 2, leaves).block(0x4c, 3, Block::new(entries(&[(0, 1), (3, 2), (6, 3)])));
    // The first cluster's record and fixups, the second's bytes after them.
    let mut c = geometry(0xb0, bsp, Some((RawRef::Local(a), a_len, a_table)));
    c.bytes.extend(geometry(0xb0, bsp, None).bytes);
    root.block(0x9c, 2, c);
    root.put_u32(0xa4, 1);
    let mut d = geometry(0xc8, bsp, Some((RawRef::Local(b), b_len, b_table)));
    d.block(0xb8, 1, Block::new(vec![0, 0, 1, 0, 0, 0, 0, 0])).block(0xc0, 1, Block::new(entries(&[(0, 5)])));
    // The definition's collision BSP: one surface.
    d.block(0x70 + 8 * 5, 1, Block::new(vec![0x44; 8]));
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

    let twin = write(&mut Map::from_reader(Cursor::new(&source[..])).unwrap(), None).unwrap();
    assert_eq!(twin.structures.len(), 1);
    let s = &twin.structures[0];
    assert_eq!((s.slot, s.bsp, s.sections, s.vertices, s.indices), (0, bsp, 3, 8, 18));
    assert!(s.undecoded.is_empty());
    assert_eq!(s.collision, None, "a render twin");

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
    assert_eq!((root.collision, root.path_refs), (wgeo::RawRef::NONE, wgeo::RawRef::NONE));

    // The wgeo decodes to the source's sections, widened, each with its
    // owner's opaque-vertex count (the invented info's 4).
    let mut raw = Bytes(&twin.bytes);
    let geo = structure_geo(&mut map, &mut raw, bsp).unwrap().expect("the structure is wide");
    let want: Vec<WideSection> = before
        .iter()
        .map(|s| s.as_ref().map_or_else(WideSection::none, |s| WideSection::from_retail(s).with_opaque_vertices(4)))
        .collect();
    assert_eq!(geo.sections, want);
    assert_eq!(geo.sections.iter().map(|s| s.opaque_vertices).collect::<Vec<_>>(), [4, 0, 4]);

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
    // The twin's sbsp keeps the count zero; the store answers the source's.
    let twin_header = &structure.instance_definitions[0].geometry;
    assert_eq!(twin_header.info.unknown_0c, 0);
    assert_eq!(read.opaque_vertices(0, twin_header), Some(4));
    assert_eq!(read.opaque_vertices(1, twin_header), None, "no such definition");
    // A render twin leaves the guest's collision as it was.
    assert_ne!(word(0x14), 0);
    let header = off(word(0x18));
    assert_eq!(word(header + 8 * 5), 3);

    // The twin's structure is wide and names its render block; the source's is not.
    let (pointer, size) = render_block(&mut map, bsp).unwrap().expect("a render block");
    assert_eq!((pointer.file, size > 0), (ResourceFile::Local, true));
    let mut source_map = Map::from_reader(Cursor::new(&source[..])).unwrap();
    assert_eq!(render_block(&mut source_map, bsp).unwrap(), None);
    let retail = StructureSections::read(&mut source_map, &mut Bytes(&source), bsp).unwrap();
    let source_structure = StructureRender::read(&mut source_map, bsp).unwrap();
    let header = &source_structure.instance_definitions[0].geometry;
    assert_eq!(retail.opaque_vertices(0, header), Some(usize::from(header.info.unknown_0c)));
    assert_eq!(header.info.unknown_0c, 4);

    // A twin is not twinned again.
    let e = write(&mut map, None).unwrap_err();
    assert_eq!(e.to_string(), "map twin already has a wgeo tag");
}

/// A stand-in collision writer: a block of invented bytes and a program of
/// `mopp` bytes, for a structure of three surfaces.
struct Stand {
    mopp: usize,
}

impl CollisionWriter for Stand {
    fn write(&self, bsps: &[WideBsp], placements: &[WidePlacement], limits: &GeoLimits) -> Result<Collision, Error> {
        assert_eq!(limits.section_parts, 256);
        // The writer sees the source's collision in the neutral form: the
        // structure BSP's three surfaces, four edges and six vertices, the
        // definition's one surface, no placement.
        let counts: Vec<_> = bsps.iter().map(|b| (b.surfaces.len(), b.edges.len(), b.vertices.len())).collect();
        assert_eq!(counts, [(3, 4, 6), (1, 0, 0)]);
        assert!(placements.is_empty());
        Ok(Collision {
            block: (0..100u8).collect(),
            mopp: vec![0xe7; self.mopp],
            surfaces: 3,
            collidables: 4,
            keyed: 4,
            breakable: 1,
            ringless: 0,
        })
    }
}

/// A writer that refuses.
struct Refuses;

impl CollisionWriter for Refuses {
    fn write(&self, _: &[WideBsp], _: &[WidePlacement], _: &GeoLimits) -> Result<Collision, Error> {
        Err("geo: surface: packed ring 2".into())
    }
}

/// The `sbsp`'s payload in the map file `bytes`, and its guest address.
fn sbsp_bytes(bytes: &[u8], bsp: TagId) -> (Vec<u8>, u32) {
    let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
    let at = map.tag(bsp).unwrap().location.unwrap().address;
    (map.read_tag_bytes(bsp).unwrap(), at)
}

fn u32_of(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

#[test]
fn the_twin_carries_the_collision_block_the_path_refs_and_the_type_7_program() {
    let (source, bsp) = invented();
    let twin = write(&mut Map::from_reader(Cursor::new(&source[..])).unwrap(), Some(&Stand { mopp: 0x30 })).unwrap();
    let s = &twin.structures[0];
    let c = s.collision.clone().expect("the twin carries the collision");
    assert_eq!(
        c,
        CollisionTwin {
            block_bytes: 100,
            mopp_bytes: 0x30,
            mopp_address: c.mopp_address,
            surfaces: 3,
            collidables: 4,
            keyed: 4,
            breakable: 1,
            ringless: 0,
            path_refs: Some(3),
            lit_bytes: c.lit_bytes,
        }
    );
    assert_eq!(c.mopp_address % 16, 0, "the program is 16-byte aligned");

    // The wgeo root places the collision and path refs blocks, which hold
    // the writer's bytes and the pathfinding block's refs.
    let mut map = Map::from_reader(Cursor::new(&twin.bytes[..])).unwrap();
    map.validate_checksum().unwrap();
    let tag = map.tags().iter().find(|t| t.group.0 == wgeo::GROUP).cloned().unwrap();
    let root_bytes = map.read_tag_bytes(tag.id).unwrap();
    let root = wgeo::Root::decode(TagView::new(&root_bytes, tag.location.unwrap().address).at(0, wgeo::SIZE).unwrap()).unwrap();
    let read = |r: wgeo::RawRef| {
        let p = RawPointer::decode(r.offset).expect("a placed block");
        Bytes(&twin.bytes).read_raw(p, r.size).unwrap()
    };
    assert_eq!(read(root.collision), (0..100u8).collect::<Vec<_>>());
    let refs = paths::decode(&read(root.path_refs), &root.limits).unwrap();
    assert_eq!(refs, [9, 0x8000_0001, paths::NONE], "each surface's ref; none past the array");
    // The render block is as a render twin's; the loader refuses the tag
    // until the build reads a collision block (admission).
    assert_eq!(wgeo::decode_render(&read(root.render), &root.limits).unwrap().len(), 3);
    let mut raw = Bytes(&twin.bytes);
    let e = structure_geo(&mut map, &mut raw, bsp).unwrap_err();
    assert_eq!(
        e.to_string(),
        "map twin: the wgeo tag of structure 0 is refused (wgeo: the collision block has no reader in this build)"
    );

    // The sbsp: every collision header keeps its place with no block; the
    // arrays they named are zero; the program is the writer's, in them.
    let (before, at) = sbsp_bytes(&source, bsp);
    let (after, at2) = sbsp_bytes(&twin.bytes, bsp);
    assert_eq!(at, at2);
    // The lit block: the source's leaf runs, each entry's node resolved
    // to its plane through the source BSP, one owner per collision BSP.
    let source_bsps = crate::wide_bsp::read_sbsp(&before, at).unwrap().bsps;
    let plane = |o: usize, n: u32| Some(source_bsps.get(o)?.nodes.get(n as usize)?.plane);
    let want = crate::lit::retail(&before, at, &plane).unwrap();
    assert_eq!(want.owners.len(), source_bsps.len());
    assert_eq!(c.lit_bytes, Some(root.lit.size as usize));
    assert_eq!(c.lit_bytes, Some(want.encoded_len()));
    assert_eq!(crate::lit::decode(&read(root.lit), &root.limits), Ok(want));
    let off = |a: u32| (a - at) as usize;
    let header = off(u32_of(&before, 0x18));
    assert_eq!(u32_of(&after, 0x14), 1, "the header is still there");
    assert_eq!(u32_of(&after, 0x18), u32_of(&before, 0x18), "at the same address");
    assert_eq!(after[header..header + 0x40], [0; 0x40]);
    let d = off(u32_of(&before, 0x13c)) + 0x70;
    assert_eq!(after[d..d + 0x40], [0; 0x40]);
    assert_eq!((u32_of(&after, 0x1e0), u32_of(&after, 0x1e4)), (0x30, c.mopp_address));
    assert_eq!((u32_of(&after, 0x204), u32_of(&after, 0x208)), (0, 0), "no second program");
    let program = off(c.mopp_address)..off(c.mopp_address) + 0x30;
    assert_eq!(after[program.clone()], [0xe7; 0x30]);
    let freed: Vec<std::ops::Range<usize>> = [
        (header + 8 * 5, 8),
        (header + 8 * 6, 12),
        (header + 8 * 7, 16),
        (d + 8 * 5, 8),
    ]
    .into_iter()
    .map(|(field, stride)| (u32_of(&before, field + 4), u32_of(&before, field) as usize * stride))
    .chain([(u32_of(&before, 0x1e4), 0x20)])
    .map(|(pointer, len)| off(pointer)..off(pointer) + len)
    .collect();
    for r in &freed {
        assert!(before[r.clone()].iter().all(|&b| b != 0), "the source's array at {:#x} has bytes", at + r.start as u32);
        for i in r.clone().filter(|i| !program.contains(i)) {
            assert_eq!(after[i], 0, "the freed byte at {:#x}", at + i as u32);
        }
    }
    // Every byte of the program was one of the freed arrays'.
    for i in program.clone() {
        assert!(freed.iter().any(|r| r.contains(&i)), "the program's byte at {:#x} was not freed", at + i as u32);
    }
    // The second program's bytes stay; only its reference goes.
    let second = off(u32_of(&before, 0x208));
    assert_eq!(after[second..second + 0x10], [0x99; 0x10]);
    // The pathfinding block is the guest's still.
    assert_eq!(u32_of(&after, 0xc4), 1);
}

#[test]
fn a_collision_the_twin_cannot_carry_is_refused_by_name() {
    let (source, _) = invented();
    let map = || Map::from_reader(Cursor::new(&source[..])).unwrap();
    let e = write(&mut map(), Some(&Refuses)).unwrap_err();
    assert_eq!(e.to_string(), "map twin structure 0: the collision: geo: surface: packed ring 2");
    // A program larger than every byte the guest collision frees.
    let e = write(&mut map(), Some(&Stand { mopp: 0x1000 })).unwrap_err();
    assert!(
        e.to_string().starts_with("map twin structure 0: the type 7 MOPP (4096 bytes) has no room in the sbsp: "),
        "{e}"
    );
}
