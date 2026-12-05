//! Invented maps for the tests: the same container layout as retail, with
//! made-up contents.

use std::io::Write;

use flate2::Compression;
use flate2::write::DeflateEncoder;

pub const TAG_BASE: u32 = 0x8000_0000;
const DEBUG_VADDR: u32 = 0x0010_0000;
const TAG_VADDR: u32 = 0x0020_0000;

/// A page to store in a resource section.
pub struct PageSpec {
    pub data: Vec<u8>,
    pub deflate: bool,
}

/// A page table row for a stored page.
#[derive(Clone, Copy)]
pub struct PageRec {
    pub codec: i8,
    pub shared: i16,
    pub offset: i32,
    pub stored: i32,
    pub size: i32,
}

pub fn pages_blob(pages: &[PageSpec], shared: i16) -> (Vec<u8>, Vec<PageRec>) {
    let mut blob = Vec::new();
    let mut recs = Vec::new();
    for p in pages {
        let stored = if p.deflate {
            let mut e = DeflateEncoder::new(Vec::new(), Compression::default());
            e.write_all(&p.data).unwrap();
            e.finish().unwrap()
        } else {
            p.data.clone()
        };
        recs.push(PageRec {
            codec: if p.deflate { 0 } else { -1 },
            shared,
            offset: blob.len() as i32,
            stored: stored.len() as i32,
            size: p.data.len() as i32,
        });
        blob.extend(&stored);
        while blob.len() % 16 != 0 {
            blob.push(0);
        }
    }
    (blob, recs)
}

fn put32(b: &mut [u8], o: usize, v: u32) {
    b[o..o + 4].copy_from_slice(&v.to_be_bytes());
}

fn put_text(b: &mut [u8], o: usize, s: &str) {
    b[o..o + s.len()].copy_from_slice(s.as_bytes());
}

fn header(map_type: i16, total: usize) -> Vec<u8> {
    let mut h = vec![0u8; 0x3000];
    h[..4].copy_from_slice(b"head");
    h[0x2ffc..0x3000].copy_from_slice(b"foot");
    put32(&mut h, 4, 11);
    put32(&mut h, 8, total as u32);
    put_text(&mut h, 0x11c, "invented.build");
    h[0x13c..0x13e].copy_from_slice(&map_type.to_be_bytes());
    put_text(&mut h, 0x18c, "invented");
    put_text(&mut h, 0x1b0, "levels\\invented\\invented");
    h
}

fn set_section(h: &mut [u8], i: usize, vaddr: u32, size: u32, file_start: usize) {
    put32(h, 0x46c + 4 * i, (file_start as u32).wrapping_sub(vaddr));
    put32(h, 0x47c + 8 * i, vaddr);
    put32(h, 0x480 + 8 * i, size);
}

/// A resource-only map, like `shared.map`.
pub fn shared_map(blob: &[u8]) -> Vec<u8> {
    let total = 0x3000 + blob.len();
    let mut h = header(3, total);
    set_section(&mut h, 1, 0, blob.len() as u32, 0x3000);
    h.extend(blob);
    h
}

fn align(v: &mut Vec<u8>) {
    while v.len() % 16 != 0 {
        v.push(0);
    }
}

fn be(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_be_bytes()).collect()
}

/// A tag-bearing map: one `scnr` tag, a `zone` and a `play` whose page table
/// is `recs`, with `externals` named in `play`, and `blob` as its resources.
pub fn tag_map(blob: &[u8], recs: &[PageRec], externals: &[&str]) -> Vec<u8> {
    let mut mem: Vec<u8> = Vec::new();
    let addr = |mem: &Vec<u8>| TAG_BASE + mem.len() as u32;
    // Tags first.
    let scnr = addr(&mem);
    mem.extend(b"scenario-bytes-here0123456789abcd".iter());
    align(&mut mem);

    // Page, external and segment tables.
    let ext_at = addr(&mem);
    for e in externals {
        let mut row = vec![0u8; 0x108];
        row[..e.len()].copy_from_slice(e.as_bytes());
        mem.extend(row);
    }
    align(&mut mem);
    let pages_at = addr(&mem);
    for r in recs {
        let mut row = vec![0u8; 0x58];
        row[0..2].copy_from_slice(&7u16.to_be_bytes());
        row[2] = 1;
        row[3] = r.codec as u8;
        row[4..6].copy_from_slice(&r.shared.to_be_bytes());
        put32(&mut row, 8, r.offset as u32);
        put32(&mut row, 0xc, r.stored as u32);
        put32(&mut row, 0x10, r.size as u32);
        mem.extend(row);
    }
    align(&mut mem);
    let seg_at = addr(&mem);
    mem.extend([0u8; 16]);
    align(&mut mem);
    let types_at = addr(&mem);
    mem.extend([0xAAu8; 0x1c]);
    align(&mut mem);
    let res_at = addr(&mem);
    let mut row = vec![0u8; 0x40];
    put32(&mut row, 0xc, 0x0001_0000); // parent: salt 1, index 0
    row[0x12] = 0;
    mem.extend(row);
    let mut row = vec![0u8; 0x40];
    row[0x12] = 0xff;
    mem.extend(row);
    align(&mut mem);

    let zone = addr(&mem);
    let mut z = vec![0u8; 0x110];
    put32(&mut z, 4, 1);
    put32(&mut z, 8, types_at);
    put32(&mut z, 0x58, 2);
    put32(&mut z, 0x5c, res_at);
    mem.extend(z);
    align(&mut mem);
    let play = addr(&mem);
    let mut p = vec![0u8; 0x40];
    put32(&mut p, 0xc, externals.len() as u32);
    put32(&mut p, 0x10, ext_at);
    put32(&mut p, 0x18, recs.len() as u32);
    put32(&mut p, 0x1c, pages_at);
    put32(&mut p, 0x30, 1);
    put32(&mut p, 0x34, seg_at);
    mem.extend(p);
    align(&mut mem);

    // Groups: scnr, zone, play.
    let groups_at = addr(&mem);
    for code in [b"scnr", b"zone", b"play"] {
        mem.extend(code);
        mem.extend(be(&[u32::MAX, u32::MAX, 0]));
    }
    let tags_at = addr(&mem);
    for (g, salt, a) in [(0i16, 1u16, scnr), (1, 2, zone), (2, 3, play)] {
        mem.extend(g.to_be_bytes());
        mem.extend(salt.to_be_bytes());
        mem.extend(a.to_be_bytes());
    }
    align(&mut mem);
    let index_at = addr(&mem);
    mem.extend(be(&[3, groups_at, 3, tags_at, 0, 0]));
    align(&mut mem);

    // Debug section: the tag names.
    let names = ["levels\\invented\\invented", "zone-name", ""];
    let mut data = Vec::new();
    let mut index = Vec::new();
    for n in names {
        if n.is_empty() {
            index.extend((-1i32).to_be_bytes());
        } else {
            index.extend((data.len() as i32).to_be_bytes());
            data.extend(n.as_bytes());
            data.push(0);
        }
    }
    let idx_off = 0usize;
    let dat_off = 0x40usize;
    let mut debug = vec![0u8; dat_off + data.len()];
    debug[idx_off..idx_off + index.len()].copy_from_slice(&index);
    debug[dat_off..].copy_from_slice(&data);
    while debug.len() % 16 != 0 {
        debug.push(0);
    }

    let debug_start = 0x3000;
    let res_start = debug_start + debug.len();
    let tag_start = res_start + blob.len();
    let total = tag_start + mem.len();
    let mut h = header(1, total);
    put32(&mut h, 0x10, index_at);
    put32(&mut h, 0x14, TAG_VADDR);
    put32(&mut h, 0x18, mem.len() as u32);
    put32(&mut h, 0x2b4, 3);
    put32(&mut h, 0x2b8, DEBUG_VADDR + dat_off as u32);
    put32(&mut h, 0x2bc, data.len() as u32);
    put32(&mut h, 0x2c0, DEBUG_VADDR + idx_off as u32);
    put32(&mut h, 0x2e8, TAG_BASE);
    set_section(&mut h, 0, DEBUG_VADDR, debug.len() as u32, debug_start);
    set_section(&mut h, 1, 0, blob.len() as u32, res_start);
    set_section(&mut h, 2, TAG_VADDR, mem.len() as u32, tag_start);
    h.extend(&debug);
    h.extend(blob);
    h.extend(&mem);
    h
}
