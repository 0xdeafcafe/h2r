use map::{RawPointer, ResourceFile};
use tags::repo::{Body, LooseTag, Node, Origin, RawRes, Region, TagKey, Tree, Value};

use super::loose_gestalt;
use crate::sounds::gestalt::{ChunkPointer, UGH, blocks};

fn raw(origin: Origin, len: u32, fill: u8) -> RawRes {
    RawRes {
        origin,
        len,
        hash: tags::repo::sha256(&vec![fill; len as usize]),
    }
}

/// A `ugh!` as the repository holds it reads as a gestalt whose chunk
/// resources and import names are handles, and a resource in a shared cache
/// keeps its stored pointer word.
#[test]
fn a_gestalt_the_repository_holds_reads_with_handles() {
    let shared = ResourceFile::Shared;
    let mut header = vec![0u8; 0x58];
    // One import name, two chunks (one local, one in shared.map).
    header[blocks::IMPORT_NAMES * 8..][..4].copy_from_slice(&1u32.to_le_bytes());
    header[blocks::CHUNKS * 8..][..4].copy_from_slice(&2u32.to_le_bytes());
    let mut chunks = vec![0u8; 24];
    chunks[4..8].copy_from_slice(&0x8000_0010u32.to_le_bytes());
    chunks[16..20].copy_from_slice(&0x20u32.to_le_bytes());
    let tag = LooseTag {
        key: TagKey::new(UGH, "invented\\gestalt"),
        body: Body::Tree(Tree {
            region: Region::Metadata,
            format: Default::default(),
            nodes: vec![
                Node {
                    bytes: header,
                    count: 1,
                    size: 0x58,
                    align: 4,
                    fields: vec![
                        ((blocks::IMPORT_NAMES * 8) as u32, Value::Block(1)),
                        ((blocks::CHUNKS * 8) as u32, Value::Block(2)),
                    ],
                },
                Node {
                    bytes: vec![0; 4],
                    count: 1,
                    size: 4,
                    align: 4,
                    fields: vec![(0, Value::String("boom".into()))],
                },
                Node {
                    bytes: chunks,
                    count: 2,
                    size: 12,
                    align: 4,
                    fields: vec![(0, Value::Raw(0)), (12, Value::Raw(1))],
                },
            ],
            raws: vec![
                raw(Origin::Local, 0x10, 1),
                raw(
                    Origin::External {
                        file: shared,
                        offset: 0x1000,
                    },
                    0x20,
                    2,
                ),
            ],
            losses: Vec::new(),
        }),
    };
    let loose = loose_gestalt(&tag).unwrap();
    assert_eq!(loose.strings, ["boom"]);
    assert_eq!(loose.raws.len(), 1, "only the local resource is a handle");
    assert_eq!(loose.gestalt.chunks.len(), 2);
    assert_eq!(loose.gestalt.chunks[0].pointer, ChunkPointer::Stored(0));
    assert_eq!(loose.gestalt.chunks[0].size, 0x8000_0010);
    let word = RawPointer {
        file: shared,
        offset: 0x1000,
    }
    .encode();
    assert_eq!(loose.gestalt.chunks[1].pointer, ChunkPointer::Stored(word));
    assert_eq!(loose.gestalt.chunks[1].size, 0x20);
    assert_eq!(loose.gestalt.flat[blocks::IMPORT_NAMES], 0u32.to_le_bytes());
}
