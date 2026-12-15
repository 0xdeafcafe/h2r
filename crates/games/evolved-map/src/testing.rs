//! Invented containers for the tests: the same layout as the install's,
//! with made-up contents. Blocks are stored or hand-built Kraken streams
//! (`4C 06` + verbatim bytes), so no game data is needed.

use std::path::Path;

/// A chunk to store in an invented container.
pub struct ChunkSpec {
    pub id: u64,
    pub kind: u8,
    pub data: Vec<u8>,
    /// Force the chunk into its own block slot `slot` (default: sequence).
    pub slot: Option<u32>,
}

/// Builds a `.utoc`/`.ucas` pair in a temp dir and returns the `.utoc` path.
/// Every chunk becomes one block; chunks that name an explicit slot leave
/// holes in the block-indexed domain.
pub fn build(dir: &Path, name: &str, chunks: &[ChunkSpec], files: &[(&str, u32)]) -> std::path::PathBuf {
    let mut toc = Vec::new();
    let mut ucas = Vec::new();
    let mut blocks = Vec::new();

    // Assign block slots: explicit, else the next free one.
    let mut next_slot = 0u32;
    let mut placements = Vec::new(); // (chunk index, slot)
    for (i, c) in chunks.iter().enumerate() {
        let slot = c.slot.unwrap_or_else(|| {
            let s = next_slot;
            next_slot += 1;
            s
        });
        next_slot = next_slot.max(slot + 1);
        placements.push((i, slot));
    }

    // Store chunks in slot order, aligned to 16 bytes between blocks. The
    // block list is indexed by slot, so empty slots get zero blocks.
    let mut ordered: Vec<(usize, u32)> = placements.clone();
    ordered.sort_by_key(|&(_, slot)| slot);
    blocks.resize_with(next_slot as usize, || (0, 0, 0, 0));
    for (i, slot) in &ordered {
        let c = &chunks[*i as usize];
        while ucas.len() % 16 != 0 {
            ucas.push(0xCD); // padding the reader must skip
        }
        let offset = ucas.len() as u64;
        let stored = if slot % 2 == 0 {
            // Stored blocks for even slots.
            ucas.extend_from_slice(&c.data);
            (c.data.len() as u64, 0u32)
        } else {
            // "Oodle" blocks for odd slots: a stored Kraken stream.
            let mut stream = vec![0x4C, 0x06];
            stream.extend_from_slice(&c.data);
            ucas.extend_from_slice(&stream);
            (stream.len() as u64, 1u32)
        };
        blocks[*slot as usize] = (offset, stored.0, c.data.len() as u64, stored.1);
    }

    toc.extend_from_slice(&super::utoc::MAGIC);
    toc.extend_from_slice(&8u32.to_le_bytes()); // version
    toc.extend_from_slice(&0x90u32.to_le_bytes()); // header size
    toc.extend_from_slice(&(chunks.len() as u32).to_le_bytes());
    toc.extend_from_slice(&(blocks.len() as u32).to_le_bytes());
    toc.extend_from_slice(&12u32.to_le_bytes()); // block entry size
    toc.extend_from_slice(&1u32.to_le_bytes()); // method name count
    toc.extend_from_slice(&32u32.to_le_bytes()); // method name length
    toc.extend_from_slice(&0x10000u32.to_le_bytes()); // block size
    let mut dir_index = directory_index(files);
    toc.extend_from_slice(&(dir_index.len() as u32).to_le_bytes());
    toc.extend_from_slice(&1u32.to_le_bytes()); // partition count
    let container_id: u64 = 0x1234_5678_9ABC_DEF0;
    toc.extend_from_slice(&container_id.to_le_bytes());
    toc.extend_from_slice(&[0u8; 16]); // key guid
    toc.push(9); // flags: compressed | indexed
    toc.push(0); // encryption method
    toc.extend_from_slice(&[0u8; 2]); // reserved
    toc.extend_from_slice(&1u32.to_le_bytes()); // seed count
    toc.extend_from_slice(&u64::MAX.to_le_bytes()); // partition size
    toc.extend_from_slice(&0u32.to_le_bytes()); // without-hash count
    toc.extend_from_slice(&0u32.to_le_bytes()); // reserved
    toc.extend_from_slice(&[0u8; 40]); // five reserved u64s, to 0x90

    // The chunk id table first, then the offset/length table: two separate
    // runs, not interleaved.
    for (i, slot) in &placements {
        let c = &chunks[*i as usize];
        let mut id = c.id.to_le_bytes().to_vec();
        id.extend_from_slice(&0u16.to_le_bytes());
        id.push(0);
        id.push(c.kind);
        assert_eq!(id.len(), 12);
        toc.extend_from_slice(&id);
        let _ = slot;
    }
    fn be5(toc: &mut Vec<u8>, v: u64) {
        toc.push((v >> 32) as u8);
        toc.push((v >> 24) as u8);
        toc.push((v >> 16) as u8);
        toc.push((v >> 8) as u8);
        toc.push(v as u8);
    }
    for (i, slot) in &placements {
        let c = &chunks[*i as usize];
        be5(&mut toc, u64::from(*slot) * 0x10000);
        be5(&mut toc, c.data.len() as u64);
    }
    toc.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes()); // one seed, -1
    fn le_n(toc: &mut Vec<u8>, v: u64, n: usize) {
        for b in v.to_le_bytes().iter().take(n) {
            toc.push(*b);
        }
    }
    for (offset, csize, usize_, method) in &blocks {
        le_n(&mut toc, *offset, 5);
        le_n(&mut toc, *csize, 3);
        le_n(&mut toc, *usize_, 3);
        toc.push(*method as u8);
    }
    let mut method = [0u8; 32];
    method[0..5].copy_from_slice(b"Oodle");
    toc.extend_from_slice(&method);
    toc.append(&mut dir_index);
    for _ in 0..chunks.len() {
        toc.extend_from_slice(&[0u8; 20]); // chunk hash
        toc.extend_from_slice(&[0u8; 4]); // flags + pad
    }

    let utoc = dir.join(format!("{name}.utoc"));
    let ucas_path = dir.join(format!("{name}.ucas"));
    std::fs::write(&utoc, &toc).unwrap();
    std::fs::write(&ucas_path, &ucas).unwrap();
    utoc
}

/// Builds an invented Zen package: a name batch, one import, one export
/// holding `payload`, its bundle entry and one imported package id.
pub fn build_package(package_name: &str, export_name: &str, payload: &[u8]) -> Vec<u8> {
    let mut b = Vec::new();
    let names = [package_name.to_string(), export_name.to_string()];
    // The layout after the summary: name batch, then padding up to the
    // maps. Offsets are filled once the sizes are known; build the
    // regions first.
    let mut batch = Vec::new();
    batch.extend_from_slice(&(names.len() as u32).to_le_bytes());
    batch.extend_from_slice(&0u32.to_le_bytes()); // string byte count
    batch.extend_from_slice(&0u64.to_le_bytes()); // hash version
    for _ in &names {
        batch.extend_from_slice(&0u64.to_le_bytes()); // hash
    }
    for n in &names {
        batch.push((n.len() >> 8) as u8); // 2-byte big-endian header
        batch.push(n.len() as u8);
    }
    for n in &names {
        batch.extend_from_slice(n.as_bytes());
    }
    let hashes_offset = 0x34 + batch.len();
    let import_offset = hashes_offset + 8; // one public export hash
    let export_offset = import_offset + 8; // one import
    let bundle_offset = export_offset + 72; // one export
    let graph_offset = bundle_offset + 8; // one bundle entry
    let header_size = graph_offset + 4 + 8 + 4; // count, one id, no bundles

    b.extend_from_slice(&0u32.to_le_bytes()); // no versioning info
    b.extend_from_slice(&(header_size as u32).to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes()); // name index: the package name
    b.extend_from_slice(&0u32.to_le_bytes()); // name number
    b.extend_from_slice(&0u32.to_le_bytes()); // package flags
    b.extend_from_slice(&(header_size as u32).to_le_bytes()); // cooked header size
    b.extend_from_slice(&(hashes_offset as u32).to_le_bytes());
    b.extend_from_slice(&(import_offset as u32).to_le_bytes());
    b.extend_from_slice(&(export_offset as u32).to_le_bytes());
    b.extend_from_slice(&(bundle_offset as u32).to_le_bytes());
    b.extend_from_slice(&(graph_offset as u32).to_le_bytes()); // dependency headers end
    b.extend_from_slice(&(graph_offset as u32).to_le_bytes()); // dependency entries end
    b.extend_from_slice(&(graph_offset as u32).to_le_bytes()); // graph data
    b.extend_from_slice(&batch);
    while b.len() < hashes_offset {
        b.push(0xEE);
    }
    b.extend_from_slice(&0x1122_3344_5566_7788u64.to_le_bytes()); // export hash
    b.extend_from_slice(&((2u64 << 62) | 0).to_le_bytes()); // import: package 0, hash row 0
    // Export map row.
    b.extend_from_slice(&0u64.to_le_bytes()); // serial offset: right after the header
    b.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    b.extend_from_slice(&1u32.to_le_bytes()); // object name: the export name
    b.extend_from_slice(&0u32.to_le_bytes()); // name number
    b.extend_from_slice(&u64::MAX.to_le_bytes()); // outer
    b.extend_from_slice(&((1u64 << 62) | 0).to_le_bytes()); // class: script import 0
    b.extend_from_slice(&u64::MAX.to_le_bytes()); // super
    b.extend_from_slice(&u64::MAX.to_le_bytes()); // template
    b.extend_from_slice(&0u64.to_le_bytes()); // public export hash
    b.extend_from_slice(&0u32.to_le_bytes()); // object flags
    b.push(0); // filter flags
    b.extend_from_slice(&[0u8; 3]); // pad to 72
    b.extend_from_slice(&0u32.to_le_bytes()); // bundle: local export 0
    b.extend_from_slice(&3u32.to_le_bytes()); // command: serialize
    // Graph data: one imported package id, no bundles.
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&0xABCD_1234_5678_9DEFu64.to_le_bytes());
    b.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(b.len(), header_size);
    b.extend_from_slice(payload);
    b
}

/// Builds an invented tag payload: the lead words, the group code
/// (byte-reversed as the registry writes it), the version, some metadata,
/// the `str*` record, the string table and the `x+zs` end magic.
pub fn build_tag(group: &str, version: u32, strings: &[&str]) -> Vec<u8> {
    let mut b = vec![0u8; 0x24];
    b.extend_from_slice(&1u32.to_le_bytes());
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&u32::MAX.to_le_bytes());
    let mut code = [0u8; 4];
    code.copy_from_slice(group.as_bytes());
    code.reverse();
    b.extend_from_slice(&code);
    b.extend_from_slice(&version.to_le_bytes());
    b.extend_from_slice(&[0u8; 8]); // two metadata words
    b.extend_from_slice(b"*rts");
    b.extend_from_slice(&0u32.to_le_bytes());
    let mut table = Vec::new();
    for s in strings {
        table.extend_from_slice(s.as_bytes());
        table.push(0);
    }
    b.extend_from_slice(&(table.len() as u32).to_le_bytes());
    b.extend_from_slice(&table);
    b.extend_from_slice(b"x+zs");
    b
}

/// Builds a directory index: mount `/Content/`, one directory `Assets`, and
/// the named files pointing at their chunks.
fn directory_index(files: &[(&str, u32)]) -> Vec<u8> {
    let mut names: Vec<String> = Vec::new();
    let mut d = Vec::new();
    d.extend_from_slice(&8u32.to_le_bytes()); // mount point "Content\0"
    d.extend_from_slice(b"Content\0");
    d.extend_from_slice(&1u32.to_le_bytes()); // directory entries
    d.extend_from_slice(&u32::MAX.to_le_bytes()); // root: no name
    d.extend_from_slice(&u32::MAX.to_le_bytes()); // no first child
    d.extend_from_slice(&u32::MAX.to_le_bytes()); // no next sibling
    d.extend_from_slice(&0u32.to_le_bytes()); // first file
    d.extend_from_slice(&(files.len() as u32).to_le_bytes()); // file entries
    for (i, (_, chunk)) in files.iter().enumerate() {
        names.push(format!("file{i}.uasset"));
        d.extend_from_slice(&(names.len() as u32 - 1).to_le_bytes());
        d.extend_from_slice(
            &(if i + 1 < files.len() { i as u32 + 1 } else { u32::MAX }).to_le_bytes(),
        );
        d.extend_from_slice(&chunk.to_le_bytes());
    }
    d.extend_from_slice(&(names.len() as u32).to_le_bytes());
    for n in &names {
        d.extend_from_slice(&((n.len() + 1) as u32).to_le_bytes());
        d.extend_from_slice(n.as_bytes());
        d.push(0);
    }
    d
}
