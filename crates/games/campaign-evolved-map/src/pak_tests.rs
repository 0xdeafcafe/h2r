//! Tests on invented `.pak` files.

use super::*;

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("campaign-evolved-pak-test-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Builds a pak like the install's stubs: mount `/`, no entries.
fn stub(dir: &std::path::Path) -> std::path::PathBuf {
    let mut index = Vec::new();
    index.extend_from_slice(&2u32.to_le_bytes());
    index.extend_from_slice(b"/\0");
    index.extend_from_slice(&0u32.to_le_bytes()); // entry count
    index.extend_from_slice(&0x1234_5678u64.to_le_bytes()); // path-hash seed
    index.extend_from_slice(&0u32.to_le_bytes()); // no path-hash index
    index.extend_from_slice(&0u32.to_le_bytes()); // no full directory index
    index.extend_from_slice(&0u32.to_le_bytes()); // no encoded entries
    index.extend_from_slice(&0u32.to_le_bytes()); // no non-encoded entries

    let mut pak = index.clone();
    // A 4-byte empty full directory index after the index.
    pak.extend_from_slice(&0u32.to_le_bytes());

    // Footer: 224 bytes.
    pak.extend_from_slice(&[0u8; 16]); // key guid
    pak.extend_from_slice(&0u32.to_le_bytes()); // not encrypted
    pak.extend_from_slice(&0x5A6F_12E1u32.to_le_bytes());
    pak.extend_from_slice(&11u32.to_le_bytes());
    pak.extend_from_slice(&0u64.to_le_bytes()); // index offset (patched below)
    pak.extend_from_slice(&(index.len() as u64).to_le_bytes());
    pak.extend_from_slice(&[0u8; 20]); // index hash
    pak.extend_from_slice(&[0u8; 160]); // methods
    let path = dir.join("stub-Windows.pak");
    std::fs::write(&path, &pak).unwrap();
    path
}

#[test]
fn empty_stub_parses() {
    let dir = temp_dir("stub");
    let path = stub(&dir);
    let pak = Pak::open(&path).unwrap();
    assert_eq!(pak.mount_point(), "/");
    assert_eq!(pak.entries().len(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rejects_a_bad_footer() {
    let dir = temp_dir("bad");
    let path = dir.join("bad.pak");
    std::fs::write(&path, vec![0u8; 224]).unwrap();
    assert!(matches!(Pak::open(&path), Err(Error::Format(_))));
    let _ = std::fs::remove_dir_all(&dir);
}
