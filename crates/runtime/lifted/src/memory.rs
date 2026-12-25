//! Compare mapped guest memory with the original at call and return boundaries.
/// Check the exact same guest bytes as the oracle, one page at a time.
/// The common case compares slices. Locate the first differing byte only
/// on failure so a large fixture need not issue millions of word reads.
pub fn assert_memory(mem: &runtime::Guest, base: u32, expected: &[u8], case: &str) {
    let mut page = [0; 4096];
    for (i, chunk) in expected.chunks(page.len()).enumerate() {
        let start = base + (i * page.len()) as u32;
        let actual = &mut page[..chunk.len()];
        mem.read_bytes(start, actual, 1).unwrap();
        if actual != chunk {
            let at = actual.iter().zip(chunk).position(|(a, b)| a != b).unwrap();
            let addr = start + at as u32;
            assert_eq!(actual[at], chunk[at], "{case} at {addr:#x}");
        }
    }
}

/// Capture disjoint image and scratch regions at a call boundary.
pub fn snapshot(regions: &[(u32, usize)], ram: &[u8]) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(regions.iter().map(|&(_, len)| len).sum());
    for &(base, len) in regions {
        bytes.extend_from_slice(&ram[base as usize..][..len]);
    }
    bytes
}

pub fn check_snapshot(regions: &[(u32, usize)], m: &runtime::Guest, mut bytes: &[u8], label: &str) {
    for &(base, len) in regions {
        let (region, rest) = bytes.split_at(len);
        assert_memory(m, base, region, label);
        bytes = rest;
    }
    assert!(bytes.is_empty());
}
