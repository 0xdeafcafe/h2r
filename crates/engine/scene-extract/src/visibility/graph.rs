//! The structure's portal graph and potentially visible set, decoded from
//! its tag data into Rust-owned arrays once per structure
//! (docs/engine/native-render/world/native-visibility.md, "The graph"). Nothing here is read
//! per frame: the flood and the object set work on these arrays.

use super::read::required;
use super::Decline;
use super::read::{at, f32_at, ptr_at, u8_at, u16_at, u32_at, vec3_at};
use crate::GuestRead;

/// Clusters a structure may have: the flood's cluster ids and the
/// object reference heads are bounded at 512.
pub const MAX_CLUSTERS: usize = 512;
/// Portals a structure may have: the flood's per-path portal set is 16
/// words (`node + 0x2c`), so a portal index of 512 or more would write past it.
pub const MAX_PORTALS: usize = 512;
/// Vertices a portal may have: the projection transforms them into a
/// 64-entry frame array (`0x00173520`).
pub const MAX_PORTAL_VERTICES: usize = 64;

/// Structure tag offsets (docs/formats/tags/structure-bsp.md; the reads of
/// `0x00172840`, `0x00173520` and `0x0016de20`).
pub mod layout {
    /// The structure's own collision BSP header; its plane block is at `+8`
    /// (count) and `+0xc` (pointer), 16-byte planes.
    pub const COLLISION_BSP: u32 = 0x18;
    pub const BSP_PLANE_COUNT: u32 = 0x8;
    pub const BSP_PLANES: u32 = 0xc;
    /// The potentially visible set's byte size (`+0x54`) and data
    /// (`+0x58`): a bit row of `(clusters + 31) / 32` words per cluster,
    /// and, when the size holds more than one table, a second table of the
    /// same shape that `0x0016e150` reads for a computed row.
    pub const PVS_SIZE: u32 = 0x54;
    pub const PVS: u32 = 0x58;
    pub const PORTAL_COUNT: u32 = 0x5c;
    pub const PORTALS: u32 = 0x60;
    pub const CLUSTER_COUNT: u32 = 0x9c;
    pub const CLUSTERS: u32 = 0xa0;
    pub const CLUSTER_STRIDE: u32 = 0xb0;
    /// A cluster's flags byte; bit 1 makes `0x0016de20` compute the row
    /// instead of copying it.
    pub const CLUSTER_FLAGS: u32 = 0x80;
    /// A cluster's bounds: min x, max x, min y, max y, min z, max z.
    pub const CLUSTER_BOUNDS: u32 = 0x54;
    pub const CLUSTER_PORTAL_COUNT: u32 = 0x8c;
    pub const CLUSTER_PORTALS: u32 = 0x90;
    /// A portal: `+0` and `+2` its two clusters, `+4` its plane index,
    /// `+8` its bounding sphere, `+0x18` its flags, `+0x1c` the vertex
    /// count, `+0x20` the vertices (12-byte points).
    pub const PORTAL_STRIDE: u32 = 36;
    pub const PORTAL_PLANE: u32 = 0x4;
    pub const PORTAL_SPHERE: u32 = 0x8;
    pub const PORTAL_FLAGS: u32 = 0x18;
    pub const PORTAL_VERTEX_COUNT: u32 = 0x1c;
    pub const PORTAL_VERTICES: u32 = 0x20;
}

/// Portal flag bits the flood reads.
pub mod portal_flags {
    /// Closed to a camera on the plane's negative side.
    pub const CLOSED_FROM_BACK: u32 = 0x2;
    /// Closed to a camera on the plane's positive side.
    pub const CLOSED_FROM_FRONT: u32 = 0x10;
    /// A computed visible set crosses it (`0x0016de20`'s test of bit 2).
    pub const JOINS_COMPUTED_PVS: u32 = 0x4;
}

/// One portal between two clusters.
#[derive(Clone, Debug, PartialEq)]
pub struct Portal {
    /// The cluster behind the plane (`+0`) and the one in front (`+2`).
    pub clusters: [u16; 2],
    /// `nx, ny, nz, d`: a point `p` is in front when `n · p - d > 0`.
    pub plane: [f32; 4],
    pub flags: u32,
    /// The bounding sphere: centre and radius (`+8`), which the sphere
    /// flood tests first.
    pub sphere: [f32; 4],
    /// The polygon, world space.
    pub vertices: Vec<[f32; 3]>,
}

impl Portal {
    /// The cluster on the other side from `cluster`: the second when the
    /// first is `cluster`, else the first (the guest's comparison).
    pub fn across(&self, cluster: u16) -> u16 {
        if self.clusters[0] == cluster {
            self.clusters[1]
        } else {
            self.clusters[0]
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cluster {
    /// Indices into [`PortalGraph::portals`], in the tag's order.
    pub portals: Vec<u16>,
    /// Its flags byte's bit 1: the potentially visible set is computed at
    /// run time, which is not ported.
    pub computed_pvs: bool,
    /// Its bounds as min x, max x, min y, max y, min z, max z; `None` when
    /// the tag's bounds do not read.
    pub bounds: Option<[f32; 6]>,
}

/// The cluster whose bounds are nearest `eye` (distance to the box, zero
/// inside it), the lowest index among equals; `None` when no cluster has
/// bounds. It reads nothing but its arguments, so the same eye gives the
/// same cluster whatever the camera was before.
pub fn nearest_cluster(
    bounds: impl IntoIterator<Item = Option<[f32; 6]>>,
    eye: [f32; 3],
) -> Option<u16> {
    let mut best: Option<(f32, u16)> = None;
    for (i, b) in bounds.into_iter().enumerate() {
        let (Some(b), Ok(i)) = (b, u16::try_from(i)) else { continue };
        let d: f32 = (0..3)
            .map(|k| {
                let gap = (b[2 * k] - eye[k]).max(eye[k] - b[2 * k + 1]).max(0.0);
                gap * gap
            })
            .sum();
        if d.is_finite() && best.is_none_or(|(bd, _)| d < bd) {
            best = Some((d, i));
        }
    }
    best.map(|(_, i)| i)
}

/// Whether the box `b` (min x, max x, min y, max y, min z, max z) meets the
/// lens's frustum: conservative, it fails only when all eight corners lie
/// outside one plane (behind the eye, past the far distance, or off a side).
pub fn box_in_view(lens: &super::flood::Lens, b: [f32; 6]) -> bool {
    // An orthonormal frame from the eye, built here: the lens's own `up`
    // is the camera's as given, which need not be perpendicular to the
    // aim (a pitched camera with a world-up vector), and the tangent
    // window assumes a true frame. Only `right` and `forward` are used as
    // they come: `right` is `up x behind`, so perpendicular to both.
    let [right, _, forward] = lens.axes();
    let behind = forward.map(|c| 0.0 - c);
    let up = [
        behind[1] * right[2] - behind[2] * right[1],
        behind[2] * right[0] - behind[0] * right[2],
        behind[0] * right[1] - behind[1] * right[0],
    ];
    let dot = |a: [f32; 3], v: [f32; 3]| a[0] * v[0] + a[1] * v[1] + a[2] * v[2];
    let corners: Vec<[f32; 3]> = (0..8)
        .map(|i| {
            let p = [b[i & 1], b[2 + (i >> 1 & 1)], b[4 + (i >> 2 & 1)]];
            let d = [p[0] - lens.position[0], p[1] - lens.position[1], p[2] - lens.position[2]];
            // View x, y and depth (along the aim).
            [dot(d, right), dot(d, up), dot(d, forward)]
        })
        .collect();
    let [min_x, max_x, min_y, max_y] = lens.window;
    let far = lens.far;
    let planes: [&dyn Fn(&[f32; 3]) -> f32; 6] = [
        &|c| -c[2],
        &|c| c[2] - far,
        &|c| c[0] - max_x * c[2],
        &|c| min_x * c[2] - c[0],
        &|c| c[1] - max_y * c[2],
        &|c| min_y * c[2] - c[1],
    ];
    !planes.iter().any(|f| corners.iter().all(|c| f(c) > 0.0))
}

/// A cluster's bounds from its tag record at `cluster`.
pub fn read_bounds(mem: &dyn GuestRead, cluster: u32) -> Option<[f32; 6]> {
    let mut b = [0.0; 6];
    for (k, v) in b.iter_mut().enumerate() {
        *v = f32_at(mem, at(cluster, layout::CLUSTER_BOUNDS + 4 * k as u32)?)?;
    }
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// A structure's clusters, portals and potentially visible set.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PortalGraph {
    pub clusters: Vec<Cluster>,
    pub portals: Vec<Portal>,
    /// Words per row of [`Self::pvs`]: `(clusters + 31) / 32`.
    pub pvs_words: usize,
    /// One bit row per cluster; empty when the structure has none.
    pub pvs: Vec<u32>,
    /// The second table of the same shape, where a computed row starts
    /// (`0x0016e150`); empty when the set's size holds only the first.
    pub pvs_alt: Vec<u32>,
}

impl PortalGraph {
    /// Whether `to` is in `from`'s potentially visible set. `None` when the
    /// structure has no set or either cluster is out of range.
    pub fn potentially_visible(&self, from: u16, to: u16) -> Option<bool> {
        let (from, to) = (usize::from(from), usize::from(to));
        if from >= self.clusters.len() || to >= self.clusters.len() {
            return None;
        }
        let word = self.pvs.get(from * self.pvs_words + to / 32)?;
        Some(word & (1u32 << (to % 32)) != 0)
    }

    /// Cluster `from`'s row of the first table.
    pub fn pvs_row(&self, from: u16) -> Option<&[u32]> {
        let at = usize::from(from).checked_mul(self.pvs_words)?;
        self.pvs.get(at..at + self.pvs_words)
    }

    /// Cluster `from`'s row as `0x0016e150` picks it: the second table's
    /// when the structure has one, else the first's.
    pub fn pvs_alt_row(&self, from: u16) -> Option<&[u32]> {
        if self.pvs_alt.is_empty() {
            return self.pvs_row(from);
        }
        let at = usize::from(from).checked_mul(self.pvs_words)?;
        self.pvs_alt.get(at..at + self.pvs_words)
    }

    /// The graph's identity for the cache: what a new structure at the same
    /// address would change.
    pub fn shape(&self) -> (usize, usize) {
        (self.clusters.len(), self.portals.len())
    }
}

/// Decodes the structure tag at `structure`.
pub fn read(mem: &dyn GuestRead, structure: u32) -> Result<PortalGraph, Decline> {
    use layout::*;

    let cluster_count =
        required!(u32_at, mem, at(structure, CLUSTER_COUNT).ok_or_else(|| Decline::layout())?)? as usize;
    let portal_count =
        required!(u32_at, mem, at(structure, PORTAL_COUNT).ok_or_else(|| Decline::layout())?)? as usize;
    if cluster_count > MAX_CLUSTERS || portal_count > MAX_PORTALS {
        return Err(Decline::layout());
    }
    let bsp = required!(ptr_at, mem, at(structure, COLLISION_BSP).ok_or_else(|| Decline::layout())?)?;
    let plane_count = required!(u32_at, mem, at(bsp, BSP_PLANE_COUNT).ok_or_else(|| Decline::layout())?)?;
    let planes = if portal_count == 0 {
        0
    } else {
        required!(ptr_at, mem, at(bsp, BSP_PLANES).ok_or_else(|| Decline::layout())?)?
    };
    let mut portals = Vec::with_capacity(portal_count);
    if portal_count != 0 {
        let base = required!(ptr_at, mem, at(structure, PORTALS).ok_or_else(|| Decline::layout())?)?;
        for i in 0..portal_count as u32 {
            let p = at(base, i.checked_mul(PORTAL_STRIDE).ok_or_else(|| Decline::layout())?).ok_or_else(|| Decline::layout())?;
            let clusters = [
                required!(u16_at, mem, p)?,
                required!(u16_at, mem, at(p, 2).ok_or_else(|| Decline::layout())?)?,
            ];
            if clusters.iter().any(|&c| usize::from(c) >= cluster_count) {
                return Err(Decline::layout());
            }
            let plane_index = required!(u32_at, mem, at(p, PORTAL_PLANE).ok_or_else(|| Decline::layout())?)?;
            if plane_index >= plane_count {
                return Err(Decline::layout());
            }
            let plane_at =
                at(planes, plane_index.checked_mul(16).ok_or_else(|| Decline::layout())?).ok_or_else(|| Decline::layout())?;
            let [nx, ny, nz] = required!(vec3_at, mem, plane_at)?;
            let d = required!(f32_at, mem, at(plane_at, 12).ok_or_else(|| Decline::layout())?)?;
            let [sx, sy, sz] = required!(vec3_at, mem, at(p, PORTAL_SPHERE).ok_or_else(|| Decline::layout())?)?;
            let sr = required!(f32_at, mem, at(p, PORTAL_SPHERE + 12).ok_or_else(|| Decline::layout())?)?;
            let flags = required!(u32_at, mem, at(p, PORTAL_FLAGS).ok_or_else(|| Decline::layout())?)?;
            let count =
                required!(u32_at, mem, at(p, PORTAL_VERTEX_COUNT).ok_or_else(|| Decline::layout())?)? as usize;
            if count > MAX_PORTAL_VERTICES {
                return Err(Decline::layout());
            }
            let mut vertices = Vec::with_capacity(count);
            if count != 0 {
                let v = required!(ptr_at, mem, at(p, PORTAL_VERTICES).ok_or_else(|| Decline::layout())?)?;
                for k in 0..count as u32 {
                    vertices.push(required!(vec3_at, mem, at(v, 12 * k).ok_or_else(|| Decline::layout())?)?);
                }
            }
            portals.push(Portal {
                clusters,
                plane: [nx, ny, nz, d],
                flags,
                sphere: [sx, sy, sz, sr],
                vertices,
            });
        }
    }
    let mut clusters = Vec::with_capacity(cluster_count);
    if cluster_count != 0 {
        let base = required!(ptr_at, mem, at(structure, CLUSTERS).ok_or_else(|| Decline::layout())?)?;
        for i in 0..cluster_count as u32 {
            let c = at(base, i * CLUSTER_STRIDE).ok_or_else(|| Decline::layout())?;
            let flags = required!(u8_at, mem, at(c, CLUSTER_FLAGS).ok_or_else(|| Decline::layout())?)?;
            let count =
                required!(u32_at, mem, at(c, CLUSTER_PORTAL_COUNT).ok_or_else(|| Decline::layout())?)? as i32;
            let mut list = Vec::new();
            if count > 0 {
                if count as usize > MAX_PORTALS {
                    return Err(Decline::layout());
                }
                let indices = required!(ptr_at, mem, at(c, CLUSTER_PORTALS).ok_or_else(|| Decline::layout())?)?;
                for k in 0..count as u32 {
                    let index = required!(u16_at, mem, at(indices, 2 * k).ok_or_else(|| Decline::layout())?)?;
                    if usize::from(index) >= portal_count {
                        return Err(Decline::layout());
                    }
                    list.push(index);
                }
            }
            clusters.push(Cluster {
                portals: list,
                computed_pvs: flags & 2 != 0,
                bounds: read_bounds(mem, c),
            });
        }
    }
    let pvs_words = cluster_count.div_ceil(32);
    let table = (cluster_count * pvs_words) as u32;
    let rows = |first: u32| -> Result<Vec<u32>, Decline> {
        let data = required!(ptr_at, mem, at(structure, PVS).ok_or_else(|| Decline::layout())?)?;
        (first..first + table)
            .map(|w| u32_at(mem, at(data, 4 * w)?))
            .collect::<Option<Vec<u32>>>()
            .ok_or(Decline::field("PVS row"))
    };
    let (mut pvs, mut pvs_alt) = (Vec::new(), Vec::new());
    if cluster_count != 0 && ptr_at(mem, at(structure, PVS).ok_or_else(|| Decline::layout())?).is_some() {
        pvs = rows(0)?;
        // `0x0016e150` reads the second table when the size is above one
        // table's bytes; a size short of two tables would read past it.
        let size = required!(u32_at, mem, at(structure, PVS_SIZE).ok_or_else(|| Decline::layout())?)?;
        if size > 4 * table {
            if size < 8 * table {
                return Err(Decline::layout());
            }
            pvs_alt = rows(table)?;
        }
    }
    Ok(PortalGraph {
        clusters,
        portals,
        pvs_words,
        pvs,
        pvs_alt,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testing::Mem;

    /// Two clusters joined by one square portal in the plane x = 4, a PVS
    /// that sees both from 0 and only itself from 1.
    pub(crate) fn two_rooms(m: &mut Mem, structure: u32) {
        let (bsp, planes, portals, vertices, clusters, links, pvs) =
            (0x9000, 0x9100, 0x9200, 0x9300, 0x9400, 0x9600, 0x9700);
        m.w(structure + layout::COLLISION_BSP, bsp);
        m.w(bsp + layout::BSP_PLANE_COUNT, 2);
        m.w(bsp + layout::BSP_PLANES, planes);
        // Plane 1: x = 4.
        for (i, v) in [1.0, 0.0, 0.0, 4.0].into_iter().enumerate() {
            m.f(planes + 16 + 4 * i as u32, v);
        }
        m.w(structure + layout::PORTAL_COUNT, 1);
        m.w(structure + layout::PORTALS, portals);
        m.w(portals, 1 << 16); // back 0, front 1
        m.w(portals + layout::PORTAL_PLANE, 1);
        // Its bounding sphere: the square's centre, radius sqrt 2.
        for (i, v) in [4.0, 0.0, 0.0, std::f32::consts::SQRT_2].into_iter().enumerate() {
            m.f(portals + layout::PORTAL_SPHERE + 4 * i as u32, v);
        }
        m.w(portals + layout::PORTAL_FLAGS, 0x10);
        m.w(portals + layout::PORTAL_VERTEX_COUNT, 4);
        m.w(portals + layout::PORTAL_VERTICES, vertices);
        for (k, [y, z]) in [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
            .into_iter()
            .enumerate()
        {
            m.f(vertices + 12 * k as u32, 4.0);
            m.f(vertices + 12 * k as u32 + 4, y);
            m.f(vertices + 12 * k as u32 + 8, z);
        }
        m.w(structure + layout::CLUSTER_COUNT, 2);
        m.w(structure + layout::CLUSTERS, clusters);
        for c in 0..2 {
            let at = clusters + c * layout::CLUSTER_STRIDE;
            m.w(at + layout::CLUSTER_FLAGS, if c == 1 { 2 } else { 0 });
            m.w(at + layout::CLUSTER_PORTAL_COUNT, 1);
            m.w(at + layout::CLUSTER_PORTALS, links);
        }
        m.w(links, 0);
        m.w(structure + layout::PVS, pvs);
        m.w(structure + layout::PVS_SIZE, 8);
        m.w(pvs, 0b11);
        m.w(pvs + 4, 0b10);
    }

    #[test]
    fn a_structure_decodes_into_clusters_portals_and_its_visible_set() {
        let mut m = Mem::default();
        two_rooms(&mut m, 0x8000);
        let g = read(&m, 0x8000).unwrap();
        assert_eq!(g.shape(), (2, 1));
        let p = &g.portals[0];
        assert_eq!(p.clusters, [0, 1]);
        assert_eq!(p.plane, [1.0, 0.0, 0.0, 4.0]);
        assert_eq!(p.flags, portal_flags::CLOSED_FROM_FRONT);
        assert_eq!(p.vertices.len(), 4);
        assert_eq!((p.across(0), p.across(1)), (1, 0));
        assert_eq!(g.clusters[0].portals, [0]);
        assert!(!g.clusters[0].computed_pvs && g.clusters[1].computed_pvs);
        assert_eq!(g.potentially_visible(0, 1), Some(true));
        assert_eq!(g.potentially_visible(1, 0), Some(false));
        assert_eq!(g.potentially_visible(2, 0), None);
        assert_eq!(p.sphere, [4.0, 0.0, 0.0, std::f32::consts::SQRT_2]);
        assert!(g.pvs_alt.is_empty(), "the size holds one table");
        assert_eq!(g.pvs_alt_row(1), Some(&[0b10][..]), "the first table's row");
    }

    #[test]
    fn a_second_table_is_read_when_the_size_holds_two_and_declines_when_it_is_short() {
        let mut m = Mem::default();
        two_rooms(&mut m, 0x8000);
        m.w(0x8000 + layout::PVS_SIZE, 16);
        m.w(0x9708, 0b01);
        m.w(0x970c, 0b11);
        let g = read(&m, 0x8000).unwrap();
        assert_eq!(g.pvs_alt, [0b01, 0b11]);
        assert_eq!((g.pvs_row(1), g.pvs_alt_row(1)), (Some(&[0b10][..]), Some(&[0b11][..])));
        m.w(0x8000 + layout::PVS_SIZE, 12);
        assert_eq!(read(&m, 0x8000), Err(Decline::layout()));
    }

    #[test]
    fn out_of_range_links_and_planes_decline_and_missing_memory_is_unread() {
        let mut m = Mem::default();
        two_rooms(&mut m, 0x8000);
        m.w(0x9200 + layout::PORTAL_PLANE, 2);
        assert_eq!(read(&m, 0x8000), Err(Decline::layout()));
        two_rooms(&mut m, 0x8000);
        m.w(0x9200, 2 << 16);
        assert_eq!(
            read(&m, 0x8000),
            Err(Decline::layout()),
            "a portal to cluster 2 of 2"
        );
        two_rooms(&mut m, 0x8000);
        m.w(0x9600, 1);
        assert_eq!(
            read(&m, 0x8000),
            Err(Decline::layout()),
            "a cluster names portal 1 of 1"
        );
        two_rooms(&mut m, 0x8000);
        m.w(0x8000 + layout::PORTAL_COUNT, MAX_PORTALS as u32 + 1);
        assert_eq!(read(&m, 0x8000), Err(Decline::layout()));
        assert_eq!(read(&m, 0x1_0000), Err(Decline::Unread(super::super::ReadSite::Address(0x1_0000 + layout::CLUSTER_COUNT))));
    }
}
