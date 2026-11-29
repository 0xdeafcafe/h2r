//! The three visibility leaves the cull `179730` asks (docs/engine/effects-parts.md):
//! the cluster test `3eb20` and the two seen tests `11c050` and `11c080`. They
//! read the render side's globals and write nothing, so the walk answers them
//! in Rust instead of a guest call.
//!
//! The effect's cluster word is its record's `+20`, the word the seen tests
//! read as `[datum + 1c + 4]`; the cluster test takes it sign-extended.

use guest_layout::memory::{GuestMemory, MemFault};

/// `[4b9ee9]`: the viewer-cluster valid byte.
const VIEWER_VALID: u32 = 0x004b_9ee9;
/// `[4b9eec]`: the viewer's index into the cluster array.
const VIEWER_INDEX: u32 = 0x004b_9eec;
/// `[4686c4]`: a word that is `0xffff` while no marker is set.
const MARKER: u32 = 0x0046_86c4;
/// `[4e0348]`: the record whose `+ac` count and `+b0` word array hold the clusters.
const CLUSTERS: u32 = 0x004e_0348;
/// `[4e6948]`: the visibility record whose bit arrays the seen tests index.
const VISIBILITY: u32 = 0x004e_6948;
/// The bit array's offset in the visibility record for `11c050` and `11c080`.
const SEEN_A_ARRAY: u32 = 0x1178;
const SEEN_B_ARRAY: u32 = 0x1138;

/// `3eb20 (edx: cluster) -> al`: whether the cluster is the viewer's.
///
/// `cluster` is the effect's word, sign-extended as the caller does. A
/// cluster of -1, no viewer, no marker or an empty cluster array answers
/// false.
pub fn cluster_visible(m: &dyn GuestMemory, cluster: u16) -> Result<bool, MemFault> {
    let edx = i32::from(cluster as i16);
    if edx == -1 || m.u8(VIEWER_VALID)? == 0 {
        return Ok(false);
    }
    let index = m.u32(VIEWER_INDEX)?;
    if index == u32::MAX || m.u16(MARKER)? == 0xffff {
        return Ok(false);
    }
    let record = m.u32(CLUSTERS)?;
    if (m.u32(record.wrapping_add(0xac))? as i32) <= 0 {
        return Ok(false);
    }
    let array = m.u32(record.wrapping_add(0xb0))?;
    let word = m.u16(array.wrapping_add(index.wrapping_mul(2)))? as i16;
    Ok(i32::from(word) == edx)
}

/// `11c050` (`second` false) or `11c080` (`second` true), `eax` the datum's
/// `+1c` so the word read is `+20`, the effect's cluster: whether the bit
/// that cluster names is set in the visibility record's array.
pub fn cluster_seen(m: &dyn GuestMemory, cluster: u16, second: bool) -> Result<bool, MemFault> {
    let word = i32::from(cluster as i16);
    let bit = 1u32 << (word & 31);
    let record = m.u32(VISIBILITY)?;
    let array = if second { SEEN_B_ARRAY } else { SEEN_A_ARRAY };
    let at = record.wrapping_add(((word >> 5) as u32).wrapping_mul(4)).wrapping_add(array);
    Ok(m.u32(at)? & bit != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use guest_layout::testing::FakeGuest;

    const RECORD: u32 = 0x0060_0000;
    const ARRAY: u32 = 0x0061_0000;
    const VIS: u32 = 0x0062_0000;

    fn guest() -> FakeGuest {
        let mut g = FakeGuest::new();
        g.map(0x004b_9000, 0x1000).map(0x0046_8000, 0x1000).map(0x004e_0000, 0x1000).map(0x004e_6000, 0x1000);
        g.map(RECORD, 0x1000).map(ARRAY, 0x1000).map(VIS, 0x3000);
        g.put_u8(VIEWER_VALID, 1).put_u32(VIEWER_INDEX, 2).put_u16(MARKER, 0);
        g.put_u32(CLUSTERS, RECORD).put_u32(RECORD + 0xac, 3).put_u32(RECORD + 0xb0, ARRAY);
        g.put_u16(ARRAY + 4, 7);
        g.put_u32(VISIBILITY, VIS);
        g
    }

    #[test]
    fn the_cluster_test_matches_the_viewers_cluster() {
        let g = guest();
        assert!(cluster_visible(&g, 7).unwrap());
        assert!(!cluster_visible(&g, 8).unwrap());
    }

    #[test]
    fn the_cluster_test_answers_false_for_each_early_exit() {
        let mut g = guest();
        assert!(!cluster_visible(&g, 0xffff).unwrap(), "cluster -1");
        g.put_u32(RECORD + 0xac, 0);
        assert!(!cluster_visible(&g, 7).unwrap(), "empty array");
        g.put_u32(RECORD + 0xac, (-1i32) as u32);
        assert!(!cluster_visible(&g, 7).unwrap(), "a negative count is not above zero");
        g.put_u32(RECORD + 0xac, 3).put_u16(MARKER, 0xffff);
        assert!(!cluster_visible(&g, 7).unwrap(), "no marker");
        g.put_u16(MARKER, 0).put_u32(VIEWER_INDEX, u32::MAX);
        assert!(!cluster_visible(&g, 7).unwrap(), "no viewer index");
        g.put_u32(VIEWER_INDEX, 2).put_u8(VIEWER_VALID, 0);
        assert!(!cluster_visible(&g, 7).unwrap(), "viewer invalid");
    }

    #[test]
    fn the_cluster_test_compares_sign_extended_words() {
        let mut g = guest();
        g.put_u16(ARRAY + 4, 0x8001);
        assert!(cluster_visible(&g, 0x8001).unwrap());
    }

    #[test]
    fn the_seen_tests_read_their_own_array() {
        let mut g = guest();
        // Cluster 37: word 1, bit 5.
        g.put_u32(VIS + SEEN_A_ARRAY + 4, 1 << 5);
        assert!(cluster_seen(&g, 37, false).unwrap());
        assert!(!cluster_seen(&g, 37, true).unwrap());
        g.put_u32(VIS + SEEN_B_ARRAY + 4, 1 << 5);
        assert!(cluster_seen(&g, 37, true).unwrap());
        assert!(!cluster_seen(&g, 36, true).unwrap());
    }
}
