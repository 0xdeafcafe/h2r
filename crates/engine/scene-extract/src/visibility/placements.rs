//! Each BSP cluster references rigid placements by index. Placements can
//! span portals. A placement that meets any of a cluster's windows is
//! visible through that cluster.
use super::{Decline, frusta::WindowFrusta, graph, read::*};
use crate::GuestRead;
use std::collections::BTreeSet;

// The cluster list stores full u16 instance indices. The 11-bit selector
// in a lighting record is a different field and can be absent on a draw.
const MAX_PLACEMENTS: u32 = u16::MAX as u32 + 1;

#[derive(Debug)]
pub(super) struct Index {
    clusters: Vec<Vec<u16>>,
    spheres: Vec<([f32; 3], f32)>,
}

impl Index {
    pub fn read(m: &dyn GuestRead, bsp: u32) -> Result<Self, Decline> {
        let field = |base, offset| at(base, offset).ok_or_else(|| Decline::layout());
        let count = required!(u32_at, m, field(bsp, 0x140)?)?;
        let n = required!(u32_at, m, field(bsp, graph::layout::CLUSTER_COUNT)?)?;
        if count > MAX_PLACEMENTS || n as usize > graph::MAX_CLUSTERS { return Err(Decline::layout()); }
        let mut spheres = Vec::with_capacity(count as usize);
        if count > 0 {
            let base = required!(ptr_at, m, field(bsp, 0x144)?)?;
            for i in 0..count {
                let placement = field(base, i * 0x58)?;
                let centre = required!(vec3_at, m, field(placement, 0x3c)?)?;
                let radius = required!(f32_at, m, field(placement, 0x48)?)?;
                if !centre.into_iter().all(f32::is_finite) || !radius.is_finite() || radius < 0. { return Err(Decline::layout()); }
                spheres.push((centre, radius));
            }
        }
        let base = required!(ptr_at, m, field(bsp, graph::layout::CLUSTERS)?)?;
        let mut clusters = Vec::with_capacity(n as usize);
        for i in 0..n {
            let cluster = field(base, i * graph::layout::CLUSTER_STRIDE)?;
            let refs = required!(u32_at, m, field(cluster, 0x98)?)?;
            if refs > MAX_PLACEMENTS { return Err(Decline::layout()); }
            let mut indices = Vec::with_capacity(refs as usize);
            if refs > 0 {
                let indices_at = required!(ptr_at, m, field(cluster, 0x9c)?)?;
                for j in 0..refs {
                    let id = required!(u16_at, m, field(indices_at, j * 2)?)?;
                    if u32::from(id) >= count { return Err(Decline::layout()); }
                    indices.push(id);
                }
            }
            clusters.push(indices);
        }
        Ok(Self { clusters, spheres })
    }

    pub(super) fn visible(&self, windows: &WindowFrusta) -> BTreeSet<u16> {
        let mut ids = BTreeSet::new();
        for &(cluster, ref frustum) in &windows.0 {
            for &id in self.clusters.get(usize::from(cluster)).into_iter().flatten() {
                let (centre, radius) = self.spheres[usize::from(id)];
                if frustum.admits(centre, radius) { ids.insert(id); }
            }
        }
        ids
    }

    /// Every placement the `clusters` reference, for the views that have no
    /// portal windows (the sphere and the potentially visible set).
    pub(super) fn in_clusters(&self, clusters: &[u16]) -> BTreeSet<u16> {
        clusters
            .iter()
            .flat_map(|&cluster| self.clusters.get(usize::from(cluster)).into_iter().flatten().copied())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::visibility::frusta::Frustum;

    #[test]
    fn joined_structure_visibility_keeps_indices_above_the_lightmap_selector() {
        let mut m = crate::testing::Mem::default();
        let (bsp, cluster, instances, refs) = (0x1000, 0x2000, 0x4000, 0x3000);
        let count = 2438;
        m.w(bsp + 0x140, count);
        m.w(bsp + 0x144, instances);
        for i in 0..count {
            for (o, v) in [(0x3c, 1.), (0x40, 2.), (0x44, 3.), (0x48, 0.5)] {
                m.f(instances + 0x58 * i + o, v);
            }
        }
        m.w(bsp + graph::layout::CLUSTER_COUNT, 1);
        m.w(bsp + graph::layout::CLUSTERS, cluster);
        m.w(cluster + 0x98, 2);
        m.w(cluster + 0x9c, refs);
        m.w(refs, 0x7ff | ((count - 1) << 16));
        let index = Index::read(&m, bsp).unwrap();
        assert_eq!(index.in_clusters(&[0]), BTreeSet::from([2047, 2437]));
        m.w(refs, count);
        assert_eq!(Index::read(&m, bsp).unwrap_err(), Decline::layout());
        m.w(bsp + 0x140, MAX_PLACEMENTS + 1);
        assert_eq!(Index::read(&m, bsp).unwrap_err(), Decline::layout());
    }

    #[test]
    fn references_are_halfwords() {
        let mut m = crate::testing::Mem::default();
        let (bsp, cluster, instances, refs) = (0x1000, 0x2000, 0x3000, 0x4000);
        m.w(bsp + 0x140, 2);
        m.w(bsp + 0x144, instances);
        for i in 0..2 {
            for (o, v) in [(0x3c, 1.), (0x40, 2.), (0x44, 3.), (0x48, 0.5)] {
                m.f(instances + 0x58*i + o, v);
            }
        }
        m.w(bsp + graph::layout::CLUSTER_COUNT, 1);
        m.w(bsp + graph::layout::CLUSTERS, cluster);
        m.w(cluster + 0x98, 2);
        m.w(cluster + 0x9c, refs);
        m.w(refs, 1);
        assert_eq!(Index::read(&m, bsp).unwrap().clusters, [vec![1, 0]]);
        m.w(refs, 2 << 16);
        assert_eq!(Index::read(&m, bsp).unwrap_err(), Decline::layout());
        m.0.remove(&refs);
        assert_eq!(Index::read(&m, bsp).unwrap_err(), Decline::Unread(crate::visibility::ReadSite::Address(refs)));
    }

    #[test]
    fn a_placement_shared_between_clusters_is_admitted_once_through_any_open_window() {
        let window = |width: f32| Frustum {
            bounds: [-width, width, -1., 1., -1., 1.],
            planes: [[0., 0., 0., 0.]; 6],
        };
        let index = Index {
            clusters: vec![vec![0, 1, 2], vec![1, 1, 2, 3]],
            spheres: vec![([0., 0., 0.], 0.1), ([1.6, 0., 0.], 0.1), ([2., 0., 0.], 0.1), ([5., 0., 0.], 0.1)],
        };
        let narrow = WindowFrusta(vec![(0, window(1.))]);
        let wide = WindowFrusta(vec![(0, window(2.)), (1, window(2.))]);
        // Placement 2 is in both clusters and, shared, is listed once.
        let mut kept: BTreeSet<u16> = [2].into();
        kept.extend(index.visible(&narrow));
        let extra: Vec<u16> = index.visible(&wide).difference(&kept).copied().collect();
        assert_eq!(extra, [1]);
    }

    #[test]
    fn without_windows_every_placement_a_cluster_references_is_visible() {
        let index = Index {
            clusters: vec![vec![0, 1], vec![1, 2], vec![3]],
            spheres: vec![([0., 0., 0.], 0.1); 4],
        };
        assert_eq!(index.in_clusters(&[0, 1]), [0, 1, 2].into());
        assert!(index.in_clusters(&[9]).is_empty(), "a cluster outside the table");
    }
}
