//! A cluster's water: its plane and how deep a point is below it
//! (docs/games/h1/physics.md, "Collision queries").
//!
//! The cluster and water records are the ones the whole segment query's
//! liquid boundary test reads (`liquid()` in `sim-collision-bridge/src/queries/query/clusters.rs`,
//! J at `0x169ad1`): the structure's clusters at `+0xa0` (`0xb0` bytes
//! each, the medium byte at `+0x70`, bit 7 set for water, low 7 bits the
//! water row) and its water rows at `+0x68` (`0x18` bytes each, the
//! material at `+2`, `0xffff` none, the plane at `+4`).
use crate::{Bail, GuestRead};

/// The structure's clusters block pointer.
pub const CLUSTERS: u32 = 0xa0;
pub const CLUSTER_LEN: u32 = 0xb0;
/// A cluster's medium byte: `0xff` none, bit 7 water, bits 0..6 the row.
pub const MEDIUM: u32 = 0x70;
/// The structure's water rows pointer.
pub const WATER: u32 = 0x68;
pub const WATER_LEN: u32 = 0x18;

/// A cluster's water surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Water {
    pub material: u16,
    /// `nx, ny, nz, d`, facing out of the water.
    pub plane: [f32; 4],
}

/// The water of `cluster` in the structure at `structure`, `None` where
/// the cluster holds none.
pub fn water(g: &impl GuestRead, structure: u32, cluster: u32) -> Result<Option<Water>, Bail> {
    let clusters = g.u32(structure.wrapping_add(CLUSTERS))?;
    let medium = g.u8(clusters.wrapping_add(CLUSTER_LEN.wrapping_mul(cluster)).wrapping_add(MEDIUM))?;
    if medium == 0xff || medium & 0x80 == 0 {
        return Ok(None);
    }
    let at = g
        .u32(structure.wrapping_add(WATER))?
        .wrapping_add(u32::from(medium & 0x7f) * WATER_LEN);
    let material = g.u16(at.wrapping_add(2))?;
    if material == u16::MAX {
        return Ok(None);
    }
    let n = g.vec3(at.wrapping_add(4))?;
    let d = g.u32(at.wrapping_add(16))?;
    Ok(Some(Water {
        material,
        plane: [n[0], n[1], n[2], d].map(f32::from_bits),
    }))
}

/// How far `point` is below the water plane of `cluster`:
/// `-(((nz*pz + ny*py) + px*nx) - d)` in Halo 1's order (`0x58020`, 53-bit
/// x87), positive under the surface. `None` where the cluster holds no
/// water.
pub fn depth(
    g: &impl GuestRead,
    structure: u32,
    cluster: u32,
    point: [f32; 3],
) -> Result<Option<f32>, Bail> {
    Ok(water(g, structure, cluster)?.map(|w| depth_below(w.plane, point)))
}

/// [`depth`]'s arithmetic for a known plane.
pub fn depth_below(plane: [f32; 4], point: [f32; 3]) -> f32 {
    let [nx, ny, nz, d] = plane.map(f64::from);
    let [px, py, pz] = point.map(f64::from);
    (-(((nz * pz + ny * py) + px * nx) - d)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::synth::Image;

    #[test]
    fn a_water_cluster_answers_the_depth_below_its_plane() {
        let mut m = Image::new(0, 0x400);
        let (structure, clusters, rows) = (0x0, 0x100, 0x300);
        m.word(structure + CLUSTERS, clusters);
        m.word(structure + WATER, rows);
        m.put(clusters + MEDIUM, &[0xff]);
        m.put(clusters + CLUSTER_LEN + MEDIUM, &[0x80]);
        m.put(rows + 2, &3u16.to_le_bytes());
        for (i, v) in [0.0f32, 0.0, 1.0, 2.5].into_iter().enumerate() {
            m.float(rows + 4 + 4 * i as u32, v);
        }
        assert_eq!(depth(&m, structure, 0, [0.0, 0.0, 0.0]).unwrap(), None);
        assert_eq!(depth(&m, structure, 1, [0.0, 0.0, 1.0]).unwrap(), Some(1.5));
        assert_eq!(water(&m, structure, 1).unwrap().unwrap().material, 3);
    }
}
