//! Ordering keys for visibility regions.

/// A region's signed cluster index.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClusterIndex(pub i16);

/// Whether the left region sorts after the right by cluster.
pub fn cluster_index_after(left: ClusterIndex, right: ClusterIndex) -> bool {
    left.0 > right.0
}
