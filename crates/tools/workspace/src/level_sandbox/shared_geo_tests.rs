//! Invented structures with rooms in common.
use super::*;
use level_geo::limits::GeoLimits;
use level_geo::render::{WidePart, WideSection, WideStream};
use level_geo::shared::join;
use level_geo::wgeo::{Error, Root, encode_render};
use map::{CacheType, FourCC};
use tags::geometry::VertexKind;

/// A room of `n` corners, drawn with `material`.
fn room(n: u32, material: u16) -> WideSection {
    WideSection {
        vertex_count: n,
        streams: vec![WideStream {
            slot: 0,
            kind: VertexKind::from_type(1),
            type_id: 1,
            stride: 12,
            data: (0..n * 3).flat_map(|i| (i as f32 * n as f32).to_le_bytes()).collect(),
        }],
        indices: (0..n).collect(),
        parts: vec![WidePart {
            kind: 2,
            flags: 0,
            material,
            first_index: 0,
            index_count: n,
            first_subpart: 0,
            subpart_count: 0,
            raw: vec![material as u8; 5],
        }],
        subparts: Vec::new(),
        opaque_vertices: n,
    }
}

/// A set with one `wgeo` per block.
fn level(blocks: &[Vec<u8>]) -> TagSet {
    let mut set = TagSet::new(CacheType::Campaign, "invented", "invented\\level");
    set.add_group(FourCC(GROUP), None, None);
    for (slot, block) in blocks.iter().enumerate() {
        let raw = set.add_raw(block.clone(), SECTOR);
        let mut root = Root::new(GeoLimits::RETAIL, 2);
        root.render.size = block.len() as u32;
        root.structure = slot as u32;
        let mut root = Block::new(root.encode());
        root.raw(at("render_raw").0, RawRef::Local(raw)).raw(at("shared_raw").0, RawRef::Null);
        set.add_tag(FourCC(GROUP), &format!("invented\\zone_{slot}"), TagPayload::Built(root)).unwrap();
    }
    set
}

/// Each structure's render block, as the game reads it.
fn read(set: &TagSet) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for tag in set.slots.iter().filter_map(|s| s.tag.as_ref()) {
        let TagPayload::Built(block) = &tag.payload else { panic!("a built root") };
        let root = Root::decode(&block.bytes).unwrap();
        let held = |offset| raw_at(block, offset).map(|raw| &set.raw[raw].bytes);
        let render = held(at("render_raw").0).unwrap();
        assert_eq!(root.render.size as usize, render.len());
        let Some(pool) = held(at("shared_raw").0) else {
            out.push(render.clone());
            continue;
        };
        assert_eq!(root.shared.size as usize, pool.len());
        let take = |start: u32, len: u32| Ok::<_, Error>(pool[start as usize..(start + len) as usize].to_vec());
        out.push(join(render, 1 << 30, take).unwrap());
    }
    out
}

fn held(set: &TagSet) -> usize {
    set.raw.iter().map(|r| r.bytes.len()).sum()
}

#[test]
fn a_room_in_three_zones_is_kept_once_and_every_zone_reads_as_it_was() {
    // The big room is in every zone, under another material in the last.
    let blocks = [[room(900, 1), room(30, 2)], [room(900, 1), room(40, 2)], [room(900, 4), room(50, 2)]]
        .map(|rooms| encode_render(&rooms));
    let mut set = level(&blocks);
    let before = held(&set);
    let saved = share(&mut set).unwrap();
    assert!(saved as usize > 2 * 900 * 12, "{saved}");
    assert_eq!(before - held(&set), saved as usize);
    assert_eq!(read(&set), blocks);
    // Done once: a second pass finds the shared block in place.
    assert_eq!(share(&mut set).unwrap(), 0);
    assert_eq!(read(&set), blocks);
}

#[test]
fn zones_with_nothing_in_common_and_a_level_of_one_stay_as_they_are() {
    let apart = [encode_render(&[room(30, 1)]), encode_render(&[room(40, 1)])];
    for blocks in [&apart[..], &apart[..1]] {
        let mut set = level(blocks);
        assert_eq!(share(&mut set).unwrap(), 0);
        assert_eq!(set.raw.len(), blocks.len());
        assert_eq!(read(&set), blocks);
    }
}

#[test]
fn a_block_that_does_not_read_is_an_error() {
    let mut set = level(&[vec![0xff; 64], vec![0xff; 64]]);
    assert!(share(&mut set).unwrap_err().contains("does not read"));
}
