//! Tests on invented containers built by [`testing`].

use super::testing::{ChunkSpec, build};
use super::*;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("campaign-evolved-map-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn data(seed: u8, len: usize) -> Vec<u8> {
    (0..len).map(|i| seed.wrapping_add(i as u8)).collect()
}

#[test]
fn opens_and_reads_stored_and_oodle_chunks() {
    let dir = temp_dir("basic");
    let chunks = vec![
        ChunkSpec { id: 0xAAAA_0001, kind: 6, data: data(1, 100), slot: None },
        ChunkSpec { id: 0xAAAA_0002, kind: 1, data: data(2, 300), slot: None },
        ChunkSpec { id: 0xAAAA_0003, kind: 2, data: data(3, 70_000), slot: None },
    ];
    let files = vec![("file0", 1u32), ("file1", 2u32)];
    let utoc = build(&dir, "invented", &chunks, &files);
    let mut c = Container::open(&utoc).unwrap();

    assert_eq!(c.id(), Some(0x1234_5678_9ABC_DEF0));
    assert_eq!(c.mount_point(), "Content");
    assert_eq!(c.packages().len(), 2);
    assert_eq!(c.packages()[0].name, "file0.uasset");
    assert_eq!(c.packages()[0].chunk, 1);
    assert_eq!(c.packages()[0].size, 300);

    assert_eq!(c.read_chunk(0).unwrap(), data(1, 100)); // stored
    assert_eq!(c.read_chunk(1).unwrap(), data(2, 300)); // oodle (stored Kraken)
    assert_eq!(c.read_chunk(2).unwrap(), data(3, 70_000)); // over one 64 KiB
    let missing = c.read_chunk(3);
    assert!(matches!(missing, Err(Error::Format(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn sparse_block_domain_leaves_holes() {
    let dir = temp_dir("sparse");
    let chunks = vec![
        ChunkSpec { id: 0xBBBB_0001, kind: 1, data: data(10, 50), slot: Some(0) },
        ChunkSpec { id: 0xBBBB_0002, kind: 1, data: data(20, 60), slot: Some(3) },
    ];
    let files: Vec<(&str, u32)> = vec![];
    let utoc = build(&dir, "sparse", &chunks, &files);
    let mut c = Container::open(&utoc).unwrap();
    assert_eq!(c.read_chunk(0).unwrap(), data(10, 50));
    assert_eq!(c.read_chunk(1).unwrap(), data(20, 60));
    // Slots 1 and 2 are holes; the block list keeps zero blocks for them.
    assert_eq!(c.toc.blocks.len(), 4);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_bad_magic_and_short_files() {
    let dir = temp_dir("reject");
    std::fs::write(dir.join("junk.utoc"), [0x41u8; 0x90]).unwrap();
    std::fs::write(dir.join("junk.ucas"), b"x").unwrap();
    assert!(matches!(
        Container::open(&dir.join("junk.utoc")),
        Err(Error::Format(_))
    ));
    std::fs::write(dir.join("short.utoc"), b"not a toc at all").unwrap();
    assert!(matches!(
        Container::open(&dir.join("short.utoc")),
        Err(Error::Truncated(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn chunk_kinds_map() {
    let dir = temp_dir("kinds");
    let chunks = vec![ChunkSpec { id: 1, kind: 6, data: vec![9; 8], slot: None }];
    let files: Vec<(&str, u32)> = vec![];
    let utoc = build(&dir, "kinds", &chunks, &files);
    let c = Container::open(&utoc).unwrap();
    assert_eq!(c.toc.chunks[0].kind, ChunkKind::ContainerHeader);
    let _ = std::fs::remove_dir_all(&dir);
}
